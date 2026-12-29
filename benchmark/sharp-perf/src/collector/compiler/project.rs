//! A real project, counted in place of the generated ones: a working copy of it beside it, brought to the release of the
//! sharp that counts it as a user upgrades once, then each scenario on that copy. `<folder>-prepared-<key>` keeps the
//! prepared copy, so a round resets its working copy from it and counts only the compile, since the preparation,
//! `sharp format` above all, took 187 s of a round on a project of 105,079 files. The preparation runs in steps that each
//! leave a marker, so a run stopped at its time limit goes on from the last step the next run.

use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use regex::Regex;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;

use super::GROWTH;
use super::MEMORY_GROWTH;
use super::STANDARD_LIBRARY;
use super::add_laws;
use super::count;
use super::counted_run;
use super::edited_code;
use super::laws_of;
use super::log_of;
use super::say;
use super::shown;
use super::timed;
use super::with_heap_stats;
use crate::collector::run;
use crate::result::Counted;
use crate::result::grouped;

/// The package that held the compiler before a release shipped it as `bin/sharp`, which a release's project does not
/// require.
const OLD_COMPILER: &str = "heyjordanparker/mago-sharp";

/// The locks a run holds until it ends, so no other run deletes the copy it reads or works in the copy it works in.
#[derive(Default)]
struct Held(Vec<File>);

#[allow(clippy::too_many_arguments)]
pub fn measure(
    sharp: &Path,
    folder: &Path,
    edit: &str,
    root: &Path,
    scenarios: &[String],
    refused: u32,
    counted: &mut Counted,
) -> Result<()> {
    if !folder.is_dir() {
        bail!("{} is no project folder", folder.display());
    }
    if on_virtiofs(folder) {
        bail!(
            "{} is on a virtiofs mount, where a lock taken on macOS does not hold, so two runs can work in one copy. Run \
             sharp-perf on macOS itself.",
            folder.display()
        );
    }
    let folder = std::fs::canonicalize(folder)?;
    let key = preparation_key(sharp, &counted.commit)?;
    let mut held = Held::default();
    let project = working_copy(&folder, &key, &mut held)?;
    let cache = root.join("cache");
    let environment: Vec<(&'static str, OsString)> = vec![("XDG_CACHE_HOME", cache.clone().into_os_string())];
    let prepared = prepared_copy(sharp, &key, &folder, &project, &environment, &mut held)?;
    let started = Instant::now();
    rsync(&prepared, &project)?;
    say(format!(
        "reset of {} from {}: {:.1} s",
        name_of(&project),
        name_of(&prepared),
        started.elapsed().as_secs_f64()
    ))?;
    remove_tree(&project.join(".sharp"))?;
    remove_tree(&cache)?;

    let started = Instant::now();
    let log = log_of(sharp, &["build"], &project, &environment)?;
    let found = Regex::new(r"(\d+) PHP# files? (?:was|were) refused")?
        .captures(&log)
        .map_or(Ok(0), |found| found[1].parse::<u32>())?;
    if found > refused {
        bail!(
            "The cold compile of {} refused {found} PHP# files, and the project's own count is {refused}, as --refused \
             names it. The copy was prepared wrong, or the project has new errors.",
            folder.display()
        );
    }
    let laws = laws_of(&log);
    if laws.is_empty() {
        bail!("The cold compile of {} logged no law:\n{log}", folder.display());
    }
    let heartbeats = laws.values().map(|law| law.heartbeats).sum::<u64>();
    say(format!(
        "cold compile: {} laws, {} thousand heartbeats, {:.1} s",
        laws.len(),
        grouped(heartbeats as f64),
        started.elapsed().as_secs_f64()
    ))?;
    add_laws(counted, &laws, heartbeats);

    let file = project.join(edit);
    if !file.is_file() {
        bail!("{} holds no {edit} to edit, once brought to this release's shape.", folder.display());
    }
    let chosen = |name: &str| scenarios.iter().any(|scenario| scenario == name);
    if chosen("no-change") {
        let started = Instant::now();
        let run = counted_run(sharp, &["--threads", "1", "build"], &project, &environment)?;
        say(format!(
            "no-change compile: {} instructions, {:.1} s",
            grouped(run.instructions as f64),
            started.elapsed().as_secs_f64()
        ))?;
        count(counted, "no_change_instructions", run.instructions as f64, GROWTH);
    }
    if chosen("edit") {
        append_newline(&file)?;
        let started = Instant::now();
        let run = counted_run(sharp, &["--threads", "1", "build"], &project, &with_heap_stats(&environment))?;
        say(format!(
            "edit of {edit}: {} instructions, {} CPU-s, {} MiB peak footprint, {} peak RSS bytes, {:.1} s",
            grouped(run.instructions as f64),
            run.cpu_s.map_or_else(|| "no".to_owned(), |seconds| seconds.to_string()),
            run.peak_mib.map_or_else(|| "no".to_owned(), |mib| mib.to_string()),
            grouped(run.peak_rss_bytes.unwrap_or(0) as f64),
            started.elapsed().as_secs_f64()
        ))?;
        count(counted, "edit_instructions", run.instructions as f64, GROWTH);
        if let Some(seconds) = run.cpu_s {
            shown(counted, "edit_cpu_s", seconds);
        }
        if let Some(mib) = run.peak_mib {
            shown(counted, "edit_peak_mib", mib);
        }
        if let Some(bytes) = run.peak_rss_bytes {
            count(counted, "peak_rss_bytes", bytes as f64, MEMORY_GROWTH);
        }
        counted.functions = run.profile.costliest();
    }
    for kind in ["method", "constructor"] {
        if chosen(kind) {
            code_edit(sharp, kind, &file, &project, &environment, counted)?;
        }
    }
    if chosen("feedback") {
        let seconds = feedback(sharp, &file, &project, &environment)?;
        shown(counted, "feedback_wall_s", seconds);
    }
    drop(held);
    Ok(())
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

fn append_newline(file: &Path) -> Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(file)?.write_all(b"\n")?;
    Ok(())
}

fn remove_tree(path: &Path) -> Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path).with_context(|| format!("sharp-perf can't delete {}", path.display()))?;
    }
    Ok(())
}

fn rsync(from: &Path, to: &Path) -> Result<()> {
    run(Command::new("rsync")
        .args(["-a", "--chmod=u+w", "--delete"])
        .arg(format!("{}/", from.display()))
        .arg(format!("{}/", to.display())))
}

/// Changes the code of the file five times, and after each runs `sharp build` as a user does, on every thread, under the
/// platform's instruction counter. Prints and counts the medians of the wall seconds, the instructions and the peak
/// memory in MiB.
fn code_edit(
    sharp: &Path,
    kind: &str,
    file: &Path,
    project: &Path,
    environment: &[(&'static str, OsString)],
    counted: &mut Counted,
) -> Result<()> {
    let stats = if cfg!(target_os = "linux") { with_heap_stats(environment) } else { environment.to_vec() };
    let (mut walls, mut instructions, mut peaks) = (Vec::new(), Vec::new(), Vec::new());
    for round in 1..=5 {
        let Some(code) = edited_code(&std::fs::read_to_string(file)?, kind, round) else {
            bail!("The file --edit names has no {kind} for the {kind} edit.");
        };
        std::fs::write(file, code)?;
        let started = Instant::now();
        let run = counted_run(sharp, &["build"], project, &stats)?;
        walls.push(started.elapsed().as_secs_f64());
        instructions.push(run.instructions as f64);
        peaks.push(run.peak_mib.unwrap_or_else(|| run.peak_rss_bytes.unwrap_or(0) as f64 / 1_048_576.0));
    }
    let middle = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[2]
    };
    let (wall, instruction, peak) = (middle(&mut walls), middle(&mut instructions), middle(&mut peaks));
    say(format!(
        "{kind} edit: {wall:.2} s, {} instructions, {peak:.1} MiB peak, the medians of 5 compiles, at {}",
        grouped(instruction),
        load(project)
    ))?;
    count(counted, &format!("{kind}_instructions"), instruction, GROWTH);
    shown(counted, &format!("{kind}_wall_s"), (wall * 100.0).round() / 100.0);
    shown(counted, &format!("{kind}_peak_mib"), (peak * 10.0).round() / 10.0);
    Ok(())
}

/// The edit to feedback of the project: five times, appends a newline to the file and times a `sharp build` as a user
/// runs it, and gives the median of their seconds, which it prints beside the load.
fn feedback(sharp: &Path, file: &Path, project: &Path, environment: &[(&'static str, OsString)]) -> Result<f64> {
    let mut rounds = Vec::new();
    for _ in 0..5 {
        append_newline(file)?;
        rounds.push(timed(sharp, &["build"], project, environment)?);
    }
    rounds.sort_by(f64::total_cmp);
    let wall = (rounds[2] * 100.0).round() / 100.0;
    say(format!("edit to feedback: {wall:.2} s, the median of 5 compiles, at {}", load(project)))?;
    Ok(wall)
}

/// What `uptime` prints, which says how loaded the machine was.
fn load(folder: &Path) -> String {
    Command::new("uptime")
        .current_dir(folder)
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// Whether `sharp` is a build of a checkout, which sharp/bin/build-mago writes under its `sharp/build` folder and CI's
/// SPEED job downloads there, and not a release Composer installed.
fn checkout_build(sharp: &Path) -> bool {
    sharp.to_string_lossy().contains("/sharp/build/")
}

/// The key of the copy of a project prepared for `sharp`: its binary and, for a build of this checkout, the commit its
/// library comes from.
fn preparation_key(sharp: &Path, commit: &str) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut binary = File::open(sharp)?;
    let mut chunk = vec![0; 1 << 20];
    loop {
        let read = binary.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        hasher.update(&chunk[..read]);
    }
    if checkout_build(sharp) {
        hasher.update(commit.as_bytes());
    }
    Ok(hasher.finalize().iter().take(6).map(|byte| format!("{byte:02x}")).collect())
}

/// The release `sharp --version` prints.
fn release_of(sharp: &Path, project: &Path) -> Result<String> {
    let output = mago_database::process::output(Command::new(sharp).arg("--version").current_dir(project))?;
    let printed = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok(printed.strip_prefix("sharp ").unwrap_or(&printed).to_owned())
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_str(&std::fs::read_to_string(path)?).with_context(|| format!("{} holds no JSON", path.display()))
}

fn write_json(path: &Path, json: &Value) -> Result<()> {
    std::fs::write(path, serde_json::to_string_pretty(json)? + "\n")?;
    Ok(())
}

/// Brings the working copy of the project to what `sharp` accepts. A release ships its standard library compiled in
/// `bin/library-code` and so has no compile step: Composer installs the release's library in the copy. A build of this
/// checkout gets this checkout's library in its place, compiled by that `sharp`, so any local build is counted as CI
/// counts a release. Either way Composer updates the library with the old compiler, so a lock that pins another library
/// than the project requires never stops the update, and takes the old compiler out.
fn bring_to_release(sharp: &Path, project: &Path, environment: &[(&'static str, OsString)]) -> Result<()> {
    let local = checkout_build(sharp);
    let release = release_of(sharp, project)?;
    let manifest = project.join("composer.json");
    let mut required = read_json(&manifest)?;
    for list in ["require", "require-dev"] {
        if let Some(packages) = required.get_mut(list).and_then(Value::as_object_mut) {
            if !local && packages.contains_key(STANDARD_LIBRARY) {
                packages.insert(STANDARD_LIBRARY.to_owned(), Value::String(release.clone()));
            }
            packages.remove(OLD_COMPILER);
        }
    }
    write_json(&manifest, &required)?;
    let mut update = Command::new("composer");
    update
        .args(["update", STANDARD_LIBRARY, OLD_COMPILER])
        .args(["--no-interaction", "--no-plugins", "--no-scripts", "--no-progress", "--with-dependencies"])
        .current_dir(project);
    run(&mut update)?;
    if local {
        install_this_library(project)?;
        log_of(sharp, &["build"], &project.join("vendor").join(STANDARD_LIBRARY), environment)?;
    }
    Ok(())
}

/// Puts this checkout's `sharp/composer` in place of the standard library package the project installed, as a Composer
/// path repository installs it: the package's files, without a `.sharp` folder an earlier compile left, and its
/// `installed.json` and `composer.lock` entries at a dev version, which names no release, so sharp's check of its
/// library's release and its check of the release the lock pins both pass.
fn install_this_library(project: &Path) -> Result<()> {
    let package = project.join("vendor").join(STANDARD_LIBRARY);
    remove_tree(&package)?;
    let source = std::fs::canonicalize("sharp/composer").context("sharp-perf must run from the checkout's root")?;
    run(Command::new("cp").arg("-R").arg(&source).arg(&package))?;
    remove_tree(&package.join(".sharp"))?;
    for (listing, lists) in [
        (project.join("vendor/composer/installed.json"), &["packages"][..]),
        (project.join("composer.lock"), &["packages", "packages-dev"][..]),
    ] {
        if !listing.is_file() {
            continue;
        }
        let mut installed = read_json(&listing)?;
        for list in lists {
            for entry in installed.get_mut(*list).and_then(Value::as_array_mut).into_iter().flatten() {
                if entry.get("name").and_then(Value::as_str) == Some(STANDARD_LIBRARY) {
                    entry["version"] = Value::String("dev-master".to_owned());
                    entry["version_normalized"] = Value::String("dev-master".to_owned());
                }
            }
        }
        write_json(&listing, &installed)?;
    }
    Ok(())
}

/// Runs `sharp format` on the project once, as the upgrade notes tell a user to: it moves the copy's `mago.toml` into its
/// `composer.json`, drops each key the release no longer reads, and makes each change the project shape's refusals name.
fn format_release(sharp: &Path, project: &Path, environment: &[(&'static str, OsString)]) -> Result<()> {
    let release = if checkout_build(sharp) { "this checkout".to_owned() } else { release_of(sharp, project)? };
    let started = Instant::now();
    let mut command = Command::new(sharp);
    command.args(["--no-version-check", "--colors", "never", "format"]).current_dir(project);
    for (name, value) in environment {
        command.env(name, value);
    }
    let output = mago_database::process::output(&mut command)?;
    say(format!("format: {:.1} s", started.elapsed().as_secs_f64()))?;
    let moved = String::from_utf8_lossy(&output.stdout).lines().filter(|line| line.starts_with("Moved ")).count();
    run(Command::new("composer")
        .args(["dump-autoload", "--no-interaction", "--no-plugins", "--no-scripts"])
        .current_dir(project))?;
    say(format!("project shape of release {release}: {moved} files moved"))
}

/// Pins the standard library in the copy's `composer.json` and `composer.lock` at the release `sharp --version` prints,
/// which sharp compares with its own before it compiles. `sharp format` and Composer leave the newest published release
/// there, so a build of this checkout, which prints 0.0.0, refused the copy it prepared.
fn pin_release(sharp: &Path, project: &Path) -> Result<()> {
    let release = release_of(sharp, project)?;
    let manifest = project.join("composer.json");
    let mut required = read_json(&manifest)?;
    for list in ["require", "require-dev"] {
        if let Some(packages) = required.get_mut(list).and_then(Value::as_object_mut)
            && packages.contains_key(STANDARD_LIBRARY)
        {
            packages.insert(STANDARD_LIBRARY.to_owned(), Value::String(release.clone()));
        }
    }
    write_json(&manifest, &required)?;
    let lock = project.join("composer.lock");
    let mut locked = read_json(&lock)?;
    for list in ["packages", "packages-dev"] {
        for entry in locked.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten() {
            if entry.get("name").and_then(Value::as_str) == Some(STANDARD_LIBRARY) {
                entry["version"] = Value::String(format!("v{release}"));
            }
        }
    }
    write_json(&lock, &locked)
}

/// The copy of the project brought to the release of `sharp`, kept beside it as `<folder>-prepared-<key>`. The
/// preparation runs in `project`, the working copy, in steps that each leave a marker named for the working copy in
/// `<prepared>.steps`: the reset from the folder, the release's library, `sharp format`, and the copy to the prepared
/// folder, which rsync resumes and a rename ends. No marker sits in a copy, where an rsync would carry it to another
/// key's copy. `<project>.preparing` beside the working copy names the key whose steps last changed it, and a key that
/// finds another's name there starts again from the reset.
fn prepared_copy(
    sharp: &Path,
    key: &str,
    folder: &Path,
    project: &Path,
    environment: &[(&'static str, OsString)],
    held: &mut Held,
) -> Result<PathBuf> {
    let prepared = sibling(folder, &format!("-prepared-{key}"));
    hold_copy(&prepared, held)?;
    if prepared.is_dir() {
        say(format!("prepared copy {}: reused", name_of(&prepared)))?;
        return Ok(prepared);
    }
    let steps = sibling(&prepared, ".steps");
    std::fs::create_dir_all(&steps)?;
    let step = |name: &str| steps.join(format!("{}-{name}", name_of(project)));
    let preparing = sibling(project, ".preparing");
    if std::fs::read_to_string(&preparing).ok().as_deref() != Some(key) {
        for name in ["reset", "library", "format"] {
            let _ = std::fs::remove_file(step(name));
        }
        std::fs::write(&preparing, key)?;
    }
    if !step("reset").is_file() {
        let started = Instant::now();
        rsync(folder, project)?;
        say(format!("reset of {}: {:.1} s", name_of(project), started.elapsed().as_secs_f64()))?;
        remove_tree(&project.join(".sharp"))?;
        std::fs::write(step("reset"), "")?;
    }
    if !step("library").is_file() {
        bring_to_release(sharp, project, environment)?;
        std::fs::write(step("library"), "")?;
    }
    if !step("format").is_file() {
        format_release(sharp, project, environment)?;
        pin_release(sharp, project)?;
        remove_tree(&project.join(".sharp"))?;
        std::fs::write(step("format"), "")?;
    }
    let started = Instant::now();
    let building = sibling(&prepared, ".building");
    rsync(project, &building)?;
    std::fs::rename(&building, &prepared)?;
    say(format!("prepared copy {}: {:.1} s", name_of(&prepared), started.elapsed().as_secs_f64()))?;
    delete_old_copies(folder, &prepared)?;
    Ok(prepared)
}

/// `path` with `suffix` after its last part.
fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Whether the mount that holds the folder is a virtiofs one, as Docker on a Mac shares its folders.
fn on_virtiofs(folder: &Path) -> bool {
    let Ok(mounts) = std::fs::read_to_string("/proc/mounts") else { return false };
    let Ok(path) = std::fs::canonicalize(folder) else { return false };
    let path = format!("{}/", path.display());
    let mut longest = 0;
    let mut kind = "";
    for line in mounts.lines() {
        let mut parts = line.split(' ');
        let (Some(_), Some(point), Some(found)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let point = format!("{}/", point.trim_end_matches('/'));
        if point.len() >= longest && path.starts_with(&point) {
            longest = point.len();
            kind = found;
        }
    }
    kind == "virtiofs"
}

/// Holds a shared lock on the prepared copy's `<prepared>.lock` until the run ends, so no other run deletes the copy
/// while this one reads it, and touches the lock file, whose modification time is when the copy was last used.
fn hold_copy(prepared: &Path, held: &mut Held) -> Result<()> {
    let path = sibling(prepared, ".lock");
    let file = File::options().create(true).truncate(false).write(true).open(&path)?;
    file.lock_shared().with_context(|| format!("sharp-perf can't lock {}", path.display()))?;
    file.set_modified(std::time::SystemTime::now())?;
    held.0.push(file);
    Ok(())
}

/// Keeps the prepared copy and the two other prepared copies of the folder that were used last, two being enough to
/// compare a change with its base, and deletes each older one that no run holds, with its `.steps` folder. A copy is
/// renamed to `<prepared>.deleting` first, so a run stopped while it deletes leaves no half copy that a later one would
/// take for a whole one, and the next deletion ends it.
fn delete_old_copies(folder: &Path, prepared: &Path) -> Result<()> {
    let parent = folder.parent().context("the project has no folder around it")?;
    let own = format!("{}-prepared-", name_of(folder));
    let pattern = Regex::new(&format!("^{}[0-9a-f]{{12}}(\\.deleting)?$", regex::escape(&own)))?;
    let mut used: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut unfinished: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(parent)? {
        let path = entry?.path();
        let name = name_of(&path);
        if !pattern.is_match(&name) || path == prepared {
            continue;
        }
        if let Some(whole) = name.strip_suffix(".deleting") {
            unfinished.push(parent.join(whole));
        } else {
            let modified = std::fs::metadata(sibling(&path, ".lock")).and_then(|meta| meta.modified());
            used.push((modified.unwrap_or(std::time::UNIX_EPOCH), path));
        }
    }
    used.sort_by_key(|used| std::cmp::Reverse(used.0));
    let mut old: Vec<PathBuf> = used.into_iter().skip(2).map(|(_, path)| path).collect();
    for path in unfinished {
        if !old.contains(&path) {
            old.push(path);
        }
    }
    for path in old {
        let lock = File::options().create(true).truncate(false).write(true).open(sibling(&path, ".lock"))?;
        if lock.try_lock().is_err() {
            continue;
        }
        let started = Instant::now();
        let deleting = sibling(&path, ".deleting");
        remove_tree(&deleting)?;
        if path.is_dir() {
            std::fs::rename(&path, &deleting)?;
            remove_tree(&deleting)?;
        }
        remove_tree(&sibling(&path, ".steps"))?;
        say(format!("deleted the old prepared copy {}: {:.1} s", name_of(&path), started.elapsed().as_secs_f64()))?;
    }
    Ok(())
}

/// A working copy of the project beside it, `<folder>-speed-<n>` from 1, whose `<copy>.lock` this run can lock, held
/// until the run ends, so two runs never share a copy. A copy that the key's preparation reset, and whose `.preparing`
/// still names the key, comes first, so a preparation a run stopped goes on in the copy that holds its finished steps,
/// then the first copy free. A copy that doesn't exist yet is cloned from the folder.
fn working_copy(folder: &Path, key: &str, held: &mut Held) -> Result<PathBuf> {
    let copy = |number: u32| sibling(folder, &format!("-speed-{number}"));
    let mut take = |copy: &Path| -> Result<bool> {
        let file = File::options().create(true).truncate(false).write(true).open(sibling(copy, ".lock"))?;
        if file.try_lock().is_err() {
            return Ok(false);
        }
        held.0.push(file);
        Ok(true)
    };
    let steps = sibling(&sibling(folder, &format!("-prepared-{key}")), ".steps");
    let mut number = 1;
    while copy(number).is_dir() {
        let started = steps.join(format!("{}-reset", name_of(&copy(number)))).is_file();
        let preparing = std::fs::read_to_string(sibling(&copy(number), ".preparing")).ok();
        if started && preparing.as_deref() == Some(key) && take(&copy(number))? {
            return Ok(copy(number));
        }
        number += 1;
    }
    number = 1;
    while !take(&copy(number))? {
        number += 1;
    }
    let path = copy(number);
    if !path.is_dir() {
        let mut clone = Command::new("cp");
        if cfg!(target_os = "macos") {
            clone.arg("-cR");
        } else {
            clone.args(["-R", "--reflink=auto"]);
        }
        run(clone.arg(folder).arg(&path))?;
    }
    Ok(path)
}

//! A project that mixes PHP# and PHP files, with a PHP# package in `vendor/`, and `sharp build` on it, as the tests of
//! `tests/compile.rs` and `tests/laws.rs` both run it.

use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use mago_database::process;
use mago_objects::Kind;
use mago_objects::Objects;
use mago_objects::read_ref;
use mago_objects::write_ref;
use mago_sharp_bridge::unit;
use mago_sharp_bridge::unit::COMPILED_FOLDER;

pub const ORDER: &str = "namespace App;\n\npublic class Order\n{\n    public int total(int extra)\n    {\n        return extra + 1;\n    }\n}\n";
pub const MONEY: &str =
    "namespace Acme;\n\npublic class Money\n{\n    public int cents()\n    {\n        return 100;\n    }\n}\n";
pub const LEGACY: &str = "<?php\n\nnamespace App;\n\nfinal class Legacy {}\n";
pub const MONEY_PATH: &str = "vendor/acme/money/src/Money.sharp";
pub const LIBRARY: &str = "{\"type\": \"library\"}\n";

/// A library with `app/Order.sharp`, `app/Legacy.php` and the package file `vendor/acme/money/src/Money.sharp`. It is
/// a library so that spec section 5's strict rules, which run on a project, stay out of the tests about something else.
pub fn project(order: &str, money: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "composer.json", LIBRARY);
    write(root, "composer.lock", "{}\n");
    write(root, "app/Order.sharp", order);
    write(root, "app/Legacy.php", LEGACY);
    write(root, MONEY_PATH, money);
    directory
}

pub fn write(root: &Path, name: &str, contents: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Sets `extra.sharp` of `root`'s `composer.json` to `sharp`, the PHP# settings, keeping the file's other keys, or
/// writes the file with that key alone.
pub fn sharp_settings(root: &Path, sharp: &str) {
    let path = root.join("composer.json");
    let mut manifest: serde_json::Value = std::fs::read(&path)
        .map(|bytes| serde_json::from_slice(&bytes).unwrap())
        .unwrap_or_else(|_| serde_json::json!({}));
    manifest["extra"]["sharp"] = serde_json::from_str(sharp).unwrap();
    write(root, "composer.json", &manifest.to_string());
}

/// `sharp build` in `root`, which prints its issues in the medium format wherever it runs: sharp would pick another
/// one under GitHub Actions or GitLab CI.
pub fn command(root: &Path, colors: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sharp"));
    command
        .args(["--no-version-check", "--colors", colors, "build"])
        .env("MAGO_LOG", "info")
        .env("MAGO_REPORTING_FORMAT", "medium")
        .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
        .current_dir(root);
    command
}

pub fn compile(root: &Path) -> Output {
    without_build_table(process::output(&mut command(root, "never")).unwrap())
}

/// `output` of a `sharp build`, without the table of its time that ends its standard error, which differs from one
/// build to the next. A build that doesn't end with the table fails the test.
pub fn without_build_table(mut output: Output) -> Output {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let lines: Vec<&str> = stderr.split_inclusive('\n').collect();
    match lines.as_slice() {
        [before @ .., columns, row]
            if columns.trim_start().starts_with("all cores") && row.starts_with("sharp build, on 8 cores ") =>
        {
            output.stderr = before.concat().into_bytes();
        }
        _ => panic!("the build doesn't end with the table of its time:\n{stderr}"),
    }

    output
}

/// A copy of the `sharp` under test with the standard library beside it, in a temporary folder, so a test changes
/// the library a `sharp` ships with in the copy alone.
pub struct CopiedInstall {
    _folder: tempfile::TempDir,
    pub sharp: PathBuf,
    pub library: PathBuf,
}

pub fn copied_install() -> CopiedInstall {
    let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let built = Path::new(env!("CARGO_BIN_EXE_sharp"));
    let sharp = folder.path().join("sharp");
    std::fs::hard_link(built, &sharp).unwrap();
    let library = folder.path().join("library");
    let copied =
        process::status(Command::new("cp").arg("-R").arg(built.with_file_name("library")).arg(&library)).unwrap();
    assert!(copied.success(), "cp -R of the library beside {} failed", built.display());
    copy_code_beside(built, &sharp);

    CopiedInstall { _folder: folder, sharp, library }
}

/// Links the library's and the analysis SDK's compiled code that sit beside `built` to beside `copy`, where the engine
/// of `copy` reads them.
fn copy_code_beside(built: &Path, copy: &Path) {
    for folder in ["library-code", "analysis-code"] {
        std::os::unix::fs::symlink(built.with_file_name(folder), copy.with_file_name(folder)).unwrap();
    }
}

/// A copy of the `sharp` under test laid out as a release's archive lays it out: `bin/sharp`, the standard library in
/// `libexec/sharp/library`, and `bin/library` linking to it.
pub fn linked_install() -> CopiedInstall {
    let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let built = Path::new(env!("CARGO_BIN_EXE_sharp"));
    std::fs::create_dir_all(folder.path().join("bin")).unwrap();
    std::fs::create_dir_all(folder.path().join("libexec/sharp")).unwrap();
    let sharp = folder.path().join("bin/sharp");
    std::fs::hard_link(built, &sharp).unwrap();
    let library = folder.path().join("libexec/sharp/library");
    let copied =
        process::status(Command::new("cp").arg("-R").arg(built.with_file_name("library")).arg(&library)).unwrap();
    assert!(copied.success(), "cp -R of the library beside {} failed", built.display());
    std::os::unix::fs::symlink("../libexec/sharp/library", folder.path().join("bin/library")).unwrap();
    copy_code_beside(built, &sharp);

    CopiedInstall { _folder: folder, sharp, library }
}

/// `sharp build` of `root` with the copy `install`, which reads the library beside it.
pub fn compile_with(install: &CopiedInstall, root: &Path) -> Output {
    without_build_table(process::output(&mut command_with(install, root)).unwrap())
}

/// [`command`] that runs the `sharp` of `install`.
pub fn command_with(install: &CopiedInstall, root: &Path) -> Command {
    let command = command(root, "never");
    let arguments: Vec<_> = command.get_args().map(ToOwned::to_owned).collect();
    let mut copied = Command::new(&install.sharp);
    copied.args(arguments).current_dir(root);
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            copied.env(key, value);
        }
    }

    copied
}

/// Compiles the standard library's package at `package`, its `library/` folder, as PHP# compiles the library at its
/// release, so a project that installs it there reads its compiled files and codex.
pub fn release_library(package: &Path) {
    let path = package.join("composer.json");
    let mut manifest: serde_json::Value = std::fs::read(&path)
        .map(|bytes| serde_json::from_slice(&bytes).unwrap())
        .unwrap_or_else(|_| serde_json::json!({"name": "heyjordanparker/php-sharp-composer"}));
    manifest["autoload"] = serde_json::json!({"classmap": ["library/"]});
    manifest["config"] = serde_json::json!({"vendor-dir": "vendor"});
    write(package, "composer.json", &manifest.to_string());
    write_psr_interfaces(package);
    compile_succeeds(package);
}

/// Writes the interfaces of psr/container and psr/event-dispatcher into the vendor folder of the standard library's
/// package at `package`, since its PSR adapters implement them, so its compile reads them there.
pub fn write_psr_interfaces(package: &Path) {
    let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/Psr");
    for (folder, psr) in [("Container", "container"), ("EventDispatcher", "event-dispatcher")] {
        let files = files_under(&harness.join(folder));
        assert!(!files.is_empty(), "{} holds no PHP files", harness.join(folder).display());
        for file in files {
            let source = std::fs::read_to_string(harness.join(folder).join(&file)).unwrap();
            write(package, &format!("vendor/psr/{psr}/src/{}", file.display()), &source);
        }
    }
}

/// Compiles `root`, and fails the test with the printed output unless the compile succeeds.
pub fn compile_succeeds(root: &Path) {
    let output = compile(root);
    assert!(output.status.success(), "{}", printed(&output));
}

pub fn printed(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// Every file under `folder`, relative to it, in path order. A generation of a `.sharp` folder is one ref file under
/// `generations`, whose files [`generation_files`] lists.
pub fn files_under(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path.strip_prefix(folder).unwrap().to_path_buf());
            }
        }
    }
    files.sort();
    files
}

/// Every file of the `.sharp` folder of `root`, relative to it, in path order, but the objects of its stores, which their
/// hashes name, with each file of its newest generation under `generations` in place of the generation's ref, so the
/// files of two projects compare whatever number each compile reached.
pub fn sharp_folder_files(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = files_under(&root.join(".sharp"))
        .into_iter()
        .filter(|path| !path.starts_with("objects") && !path.starts_with("generations"))
        .chain(
            generation_files(&newest_generation(root)).into_iter().map(|(name, _)| Path::new("generations").join(name)),
        )
        .map(|path| {
            match ["sources", "runs"].iter().find_map(|folder| Some((folder, path.strip_prefix(folder).ok()?))) {
                Some((folder, inside)) => {
                    Path::new(folder).join("*").join(inside.components().skip(1).collect::<PathBuf>())
                }
                None => path,
            }
        })
        .collect();
    files.sort();
    files
}

/// Where the compiled file of the source `name` of `root` is in the newest generation of its `.sharp` folder, which
/// [`generation_file`] reads.
pub fn compiled(root: &Path, name: &str) -> PathBuf {
    newest_generation(root).join(name).with_extension("sharpc")
}

/// The ref of the newest generation of the `.sharp` folder of `root`, which every reader reads.
pub fn newest_generation(root: &Path) -> PathBuf {
    mago_sharp_bridge::unit::newest_generation(&root.join(COMPILED_FOLDER))
}

/// The ref of the generation of a `.sharp` folder that `path` names a file of, and the file's path under it.
fn in_generation(path: &Path) -> (&Path, &Path) {
    let generation = path
        .ancestors()
        .skip(1)
        .find(|generation| {
            generation.parent().is_some_and(|generations| {
                generations.ends_with(Path::new(COMPILED_FOLDER).join(mago_sharp_bridge::unit::GENERATIONS))
            })
        })
        .unwrap_or_else(|| panic!("{} is no file of a generation", path.display()));

    (generation, path.strip_prefix(generation).unwrap())
}

/// The bytes of the file at `path` in a generation of a `.sharp` folder, as [`compiled`] or [`newest_generation`]
/// give such a path, read as the engine reads them, or none when the generation holds no such file.
pub fn generation_file(path: &Path) -> Option<Vec<u8>> {
    generation_file_with_code(path).map(without_code)
}

/// [`generation_file`] with the engine's code as the compile wrote it, for a test of what the code holds.
pub fn generation_file_with_code(path: &Path) -> Option<Vec<u8>> {
    let (generation, relative) = in_generation(path);

    sharp::generation_file(generation, relative).unwrap()
}

/// The bytes of a compiled file with the engine's code set to zero, which two compiles of one file give in different
/// bytes, and any other bytes as they are.
pub fn without_code(bytes: Vec<u8>) -> Vec<u8> {
    unit::with_code_zeroed(&bytes).unwrap_or(bytes)
}

/// Every file of the generation whose ref is `generation`, by its path under it, with its bytes, in path order.
pub fn generation_files(generation: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let objects = Objects::at(generation.parent().unwrap().parent().unwrap().join(sharp::OBJECTS));
    let mut files = Vec::new();
    let mut trees: Vec<(PathBuf, _)> = read_ref(generation).map(|root| (PathBuf::new(), root)).into_iter().collect();
    while let Some((folder, tree)) = trees.pop() {
        for (name, kind, id) in objects.read_tree(tree).unwrap().iter() {
            let path = folder.join(String::from_utf8_lossy(name).as_ref());
            match kind {
                Kind::Blob => files.push((path, without_code(objects.read_blob(id).unwrap()))),
                Kind::Tree => trees.push((path, id)),
            }
        }
    }
    files.sort();
    files
}

/// Gives the file at `path` in a generation of a `.sharp` folder the bytes `bytes`, as a file damaged or swapped in
/// after the compile finds it: the generation's ref names a new tree that holds them in its place.
pub fn replace_generation_file(path: &Path, bytes: &[u8]) {
    let (generation, relative) = in_generation(path);
    let objects = Objects::at(generation.parent().unwrap().parent().unwrap().join(sharp::OBJECTS));
    let names: Vec<Vec<u8>> = relative.iter().map(|name| name.as_encoded_bytes().to_vec()).collect();
    let mut trees = vec![objects.read_tree(read_ref(generation).unwrap()).unwrap()];
    for name in &names[..names.len() - 1] {
        let (_, id) = trees.last().unwrap().get(name).unwrap();
        trees.push(objects.read_tree(id).unwrap());
    }
    let (mut kind, mut id) = (Kind::Blob, objects.write_blob(bytes).unwrap());
    for (tree, name) in trees.iter_mut().zip(&names).rev() {
        tree.insert(name.clone(), kind, id);
        (kind, id) = (Kind::Tree, objects.write_tree(tree).unwrap());
    }
    write_ref(generation, id).unwrap();
}

pub fn read(root: &Path, name: &str) -> String {
    std::fs::read_to_string(root.join(name)).unwrap()
}

/// Spec section 28.1's `app/Shared/Money.sharp`, whose law holds over its pure `add`.
pub const LAWFUL_MONEY: &str = "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }, public string currency { get; }) { }\n    public Money add(Money other) => new Money(this.amount + other.amount, this.currency);\n\n    law addKeepsCurrency(Money a, Money b) => a.add(b).currency == a.currency;\n}\n";

/// `app/Shop/Module.sharp`, the folder's module, with one law.
pub const SHOP_MODULE: &str = "namespace App.Shop;\n\nmodule\n{\n    law same(int a) => a == a;\n}\n";

/// The `.lean` files of the project outside `.sharp/`. A law is proven from its `.sharp` file alone, so the compile
/// writes none.
pub fn source_lean_files(root: &Path) -> Vec<PathBuf> {
    files_under(root)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "lean") && !path.starts_with(".sharp"))
        .collect()
}

/// A library whose `composer.json` maps `App\` to `app/`, holding `files`.
pub fn lawful_project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        root,
        "composer.json",
        "{\n    \"type\": \"library\",\n    \"autoload\": {\n        \"psr-4\": {\n            \"App\\\\\": \"app/\"\n        }\n    }\n}\n",
    );
    write(root, "composer.lock", "{}\n");
    for (name, contents) in files {
        write(root, name, contents);
    }
    directory
}

/// `Money` with a second class `Wallet` of the same shape, each with its law in its own file.
pub fn money_and_wallet() -> tempfile::TempDir {
    lawful_project(&[
        ("app/Shared/Money.sharp", LAWFUL_MONEY),
        ("app/Shared/Wallet.sharp", &LAWFUL_MONEY.replace("Money", "Wallet")),
    ])
}

/// `sharp build` with each issue on one line, as `file:line:column:level - code: message`.
pub fn compile_lines(root: &Path) -> Output {
    process::output(command(root, "never").env("MAGO_REPORTING_FORMAT", "emacs")).unwrap()
}

/// Each issue line `sharp build` printed, in its order.
pub fn issue_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains(":error - "))
        .map(str::to_owned)
        .collect()
}

/// `sharp build` of the whole project in `root`, with every issue on one line.
pub fn analyze(root: &Path) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "build"])
            .env("MAGO_REPORTING_FORMAT", "medium")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap()
}

/// A cache folder whose `mago` is a file, so Mago cannot unpack the law checker into it.
fn unwritable_cache() -> PathBuf {
    let cache = Path::new(env!("CARGO_TARGET_TMPDIR")).join("unwritable-cache");
    write(&cache, "mago", "");
    cache
}

/// `sharp build` with no program on the `PATH` and a cache folder Mago cannot unpack the law checker into.
pub fn compile_without_lean(root: &Path) -> Output {
    let empty = tempfile::tempdir().unwrap();
    process::output(
        command(root, "never")
            .env("MAGO_REPORTING_FORMAT", "emacs")
            .env("PATH", empty.path())
            .env("XDG_CACHE_HOME", unwritable_cache()),
    )
    .unwrap()
}

/// A cache folder in `folder` whose law checker build is the tests' own, with a runner that runs the shell commands
/// `script` in its place, which `$real` names the tests' runner in. Every other file of the build is a link to the
/// tests' build, so a compile with this cache builds nothing.
#[cfg(unix)]
pub fn cache_with_runner(folder: &Path, script: &str) -> PathBuf {
    compile_succeeds(lawful_project(&[("app/Shared/Money.sharp", LAWFUL_MONEY)]).path());
    let builds = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache/mago/lean");
    let runner = Path::new(".lake/build/bin/sharp-lean");
    let built = std::fs::read_dir(&builds)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|build| build.join(runner).is_file())
        .unwrap();
    let cache = folder.join("cache");
    let library = cache.join("mago/lean").join(built.file_name().unwrap());
    let mut parts = runner.ancestors().skip(1).collect::<Vec<_>>();
    parts.reverse();
    for part in parts {
        std::fs::create_dir_all(library.join(part)).unwrap();
        for entry in std::fs::read_dir(built.join(part)).unwrap() {
            let name = Path::new(part).join(entry.unwrap().file_name());
            if !runner.starts_with(&name) {
                std::os::unix::fs::symlink(built.join(&name), library.join(&name)).unwrap();
            }
        }
    }
    let real = built.join(runner);
    crate::common::script(&library.join(runner), &format!("real='{}'\n{script}\n", real.display()));

    cache
}

/// A cache folder in `folder` whose runner runs the tests' runner, and leaves a file in `started` in `folder` for each
/// runner it starts, which holds the runner's request.
#[cfg(unix)]
pub fn counting_cache(folder: &Path) -> PathBuf {
    let started = folder.join("started");
    std::fs::create_dir_all(&started).unwrap();

    cache_with_runner(folder, &format!("tee '{}/'$$ | \"$real\" \"$@\"", started.display()))
}

/// One edit of a project: each file it writes, by its name, and its new code, or none to delete the file.
pub type Edit = Vec<(&'static str, Option<String>)>;

/// A project by its files, and its edits in order.
pub type Project = (Vec<(&'static str, String)>, Vec<Edit>);

/// Builds each of `projects`, all at the same time. After each edit, a build over the last
/// build's answers must give the errors and the compiled files of a first build, byte for byte.
pub fn each_edit_builds_as_a_first_build(projects: &[Project]) {
    std::thread::scope(|scope| {
        for (files, edits) in projects {
            scope.spawn(move || {
                let given: Vec<(&str, &str)> = files.iter().map(|(name, code)| (*name, code.as_str())).collect();
                let directory = lawful_project(&given);
                let root = directory.path();
                let build = || {
                    let output = process::output(command(root, "never").env("MAGO_REPORTING_FORMAT", "emacs")).unwrap();
                    // The extension list's scan records the status of each folder, which differs between two compiles.
                    let mut compiled = generation_files(&newest_generation(root));
                    compiled.retain(|(name, _)| name != Path::new("extension-scan"));

                    (issue_lines(&output), compiled)
                };
                build();

                for edit in edits {
                    for (name, contents) in edit {
                        match contents {
                            Some(contents) => write(root, name, contents),
                            None => std::fs::remove_file(root.join(name)).unwrap(),
                        }
                    }
                    let name = edit[0].0;
                    let (errors, compiled) = build();
                    // The next edit is saved over this build's answers, not over the first build's.
                    std::fs::rename(root.join(".sharp"), root.join(".sharp-saved")).unwrap();
                    let (expected_errors, expected_files) = build();
                    std::fs::remove_dir_all(root.join(".sharp")).unwrap();
                    std::fs::rename(root.join(".sharp-saved"), root.join(".sharp")).unwrap();

                    assert_eq!(errors, expected_errors, "the errors after an edit of {name}");
                    assert!(compiled == expected_files, "the compiled files after an edit of {name}");
                }
            });
        }
    });
}

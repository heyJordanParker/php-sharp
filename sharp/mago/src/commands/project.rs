//! The commands that make and run a project in PHP#'s one shape, spec section 35: `sharp new web` and `sharp new
//! console` write a project from the templates in `sharp/mago/templates/`, `sharp migrations add` writes a migration, and
//! `sharp test` builds the project and runs its tests.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use clap::ColorChoice;
use clap::Parser;
use clap::Subcommand;

use mago_analyzer::reach::TestHash;
use mago_database::process;

use crate::commands::build::BuildCommand;
use crate::commands::restore::Install;
use crate::commands::run::run_generated;
use crate::commands::test_store::Passed;
use crate::commands::test_store::project_key;
use crate::config::Configuration;
use crate::error::Error;

/// The files `sharp new web` writes, each as its path in the project and its template's bytes.
pub const WEB: &[(&str, &[u8])] = &[
    (".env.example", include_bytes!("../../templates/web/.env.example")),
    (".gitignore", include_bytes!("../../templates/web/.gitignore")),
    ("app/Commands.sharp", include_bytes!("../../templates/web/app/Commands.sharp")),
    ("app/Home/HomePage.sharphtml", include_bytes!("../../templates/web/app/Home/HomePage.sharphtml")),
    ("app/Home/HomeRoute.sharp", include_bytes!("../../templates/web/app/Home/HomeRoute.sharp")),
    ("app/Home/HomeRoutes.sharp", include_bytes!("../../templates/web/app/Home/HomeRoutes.sharp")),
    ("app/Module.sharp", include_bytes!("../../templates/web/app/Module.sharp")),
    ("app/Web.sharp", include_bytes!("../../templates/web/app/Web.sharp")),
    ("public/favicon.ico", include_bytes!("../../templates/web/public/favicon.ico")),
    ("sharp.toml", include_bytes!("../../templates/web/sharp.toml")),
    ("tests/Home/HomeTests.sharp", include_bytes!("../../templates/web/tests/Home/HomeTests.sharp")),
];

/// The files `sharp new console` writes, each as its path in the project and its template's bytes.
pub const CONSOLE: &[(&str, &[u8])] = &[
    (".env.example", include_bytes!("../../templates/console/.env.example")),
    (".gitignore", include_bytes!("../../templates/console/.gitignore")),
    ("app/Commands.sharp", include_bytes!("../../templates/console/app/Commands.sharp")),
    ("app/Module.sharp", include_bytes!("../../templates/console/app/Module.sharp")),
    ("sharp.toml", include_bytes!("../../templates/console/sharp.toml")),
    ("tests/CommandsTests.sharp", include_bytes!("../../templates/console/tests/CommandsTests.sharp")),
];

/// Creates a project in a folder of the name it is given.
#[derive(Parser, Debug)]
pub struct NewProjectCommand {
    /// The project's name, which is its folder's and its Composer package's name under `app/`: lowercase letters,
    /// digits, `-`, `_` and `.`.
    pub name: String,
}

impl NewProjectCommand {
    /// Writes the project of `files` into the folder `name` of `workspace`, or exits 1 and writes nothing when the name
    /// is no package name or a file or folder of that name is there.
    pub fn execute(&self, files: &[(&str, &[u8])], workspace: &Path) -> ExitCode {
        if !is_package_name(&self.name) {
            eprintln!(
                "error: {} is no project name. Use lowercase letters, digits, `-`, `_` and `.`, starting with a letter or digit.",
                self.name
            );

            return ExitCode::FAILURE;
        }

        let root = workspace.join(&self.name);
        if root.symlink_metadata().is_ok() {
            eprintln!("error: {} already exists.", self.name);

            return ExitCode::FAILURE;
        }

        match write_project(files, &root, &self.name).and_then(|()| join_the_workspace(&root)) {
            Ok(()) => {
                println!("Created {}.", self.name);

                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {} could not be written: {error}.", self.name);

                ExitCode::FAILURE
            }
        }
    }
}

/// Writes `root` in the new project's `sharp.toml` when it is inside a workspace.
fn join_the_workspace(project: &Path) -> std::io::Result<()> {
    let project = std::path::absolute(project)?;
    let workspace = project.ancestors().skip(1).find(|folder| {
        mago_database::workspace::settings(folder).ok().flatten().is_some_and(|settings| {
            settings.table.get("workspace").and_then(|workspace| workspace.get("members")).is_some()
        })
    });
    let Some(workspace) = workspace else {
        return Ok(());
    };
    let file = project.join(mago_database::project::FILE);
    let root = mago_database::workspace::relative(&project, workspace);
    let text = std::fs::read_to_string(&file)?;

    std::fs::write(&file, text.replacen("[workspace]\n", &format!("[workspace]\nroot = \"{root}\"\n"), 1))
}

/// Whether `name` is a Composer package name's second half that is also a folder's name.
fn is_package_name(name: &str) -> bool {
    let mut characters = name.chars();

    characters.next().is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit())
        && characters.all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || matches!(character, '-' | '_' | '.')
        })
}

/// Writes each of `files` under `root`, a text file with `{{name}}` filled in.
fn write_project(files: &[(&str, &[u8])], root: &Path, name: &str) -> std::io::Result<()> {
    for (path, bytes) in files {
        let target = root.join(path);
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder)?;
        }
        match std::str::from_utf8(bytes) {
            Ok(text) => std::fs::write(&target, text.replace("{{name}}", name))?,
            Err(_) => std::fs::write(&target, bytes)?,
        }
    }

    Ok(())
}

/// Changes to a project's database schema.
#[derive(Parser, Debug)]
pub struct MigrationsCommand {
    #[command(subcommand)]
    pub command: MigrationsSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum MigrationsSubcommand {
    /// Write an empty migration, `app/Migrations/M<UTC yyyyMMddHHmmss>_<Name>.sharp`.
    #[command(name = "add")]
    Add(AddMigrationCommand),
}

/// Writes a migration of the name it is given into `app/Migrations/`.
#[derive(Parser, Debug)]
pub struct AddMigrationCommand {
    /// The migration's name: letters, digits and `_`, starting with a letter.
    pub name: String,
}

/// The class `sharp migrations add` compiles into the app for the one run when the app declares a `DbContext`, in the
/// compiled folder, which every project's `.gitignore` lists.
const MIGRATIONS_ADD_FILE: &str = ".sharp/migrations-add/SharpMigrationsAdd.sharp";

impl AddMigrationCommand {
    /// Whether the project at `workspace` declares a `DbContext`, whose entities the migration is scaffolded from.
    #[must_use]
    pub fn scaffolds_from_a_model(&self, workspace: &Path) -> bool {
        is_migration_name(&self.name) && !declared_contexts(workspace).is_empty()
    }

    /// Builds the project, then scaffolds the migration from the entities its contexts declare: a migration whose `up`
    /// makes what changed since `app/Migrations/ModelSnapshot.sharp`, and the snapshot of the model it leaves, as
    /// `dotnet ef migrations add` does. It prints a line and writes nothing when the model has not changed.
    pub fn execute_from_the_model(
        &self,
        configuration: Configuration,
        color_choice: ColorChoice,
        now: SystemTime,
    ) -> Result<ExitCode, Error> {
        let root = configuration.source.workspace.clone();
        let seconds = now.duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
        let source = scaffold_source(
            &self.name,
            &stamp_after_newest(&root.join("app/Migrations"), seconds),
            &declared_contexts(&root),
            root.join("app/Migrations/ModelSnapshot.sharp").is_file(),
        );

        run_generated(configuration, color_choice, MIGRATIONS_ADD_FILE, &source)
    }

    /// Writes the migration into the project at `workspace`, stamped with `now`.
    pub fn execute(&self, workspace: &Path, now: SystemTime) -> ExitCode {
        if !is_migration_name(&self.name) {
            eprintln!(
                "error: {} is no migration name. Use letters, digits and `_`, starting with a letter.",
                self.name
            );

            return ExitCode::FAILURE;
        }

        let seconds = now.duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs());
        let folder = workspace.join("app/Migrations");
        let id = format!("M{}_{}", stamp_after_newest(&folder, seconds), self.name);
        let file = folder.join(format!("{id}.sharp"));
        if file.exists() {
            eprintln!("error: app/Migrations/{id}.sharp already exists.");

            return ExitCode::FAILURE;
        }

        let written = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, migration(&id)));
        match written {
            Ok(()) => {
                println!("Created app/Migrations/{id}.sharp.");

                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: app/Migrations/{id}.sharp could not be written: {error}.");

                ExitCode::FAILURE
            }
        }
    }
}

/// The program that scaffolds the migration `name` stamped `stamp` from the `contexts`, each a class name with its
/// namespace, with the snapshot's `build` when the app has one.
fn scaffold_source(name: &str, stamp: &str, contexts: &[String], has_snapshot: bool) -> String {
    let mut imports: Vec<String> = contexts.to_vec();
    imports.extend(
        [
            "Sharp.Data.MigrationBuilder",
            "Sharp.Data.MigrationsScaffolder",
            "Sharp.IO.Console",
            "Sharp.IO.Files",
            "Sharp.System.ExitCode",
        ]
        .map(str::to_owned),
    );
    if has_snapshot {
        imports.push("App.Migrations.ModelSnapshot".to_owned());
    }
    imports.sort();
    imports.dedup();
    let imports: String = imports.iter().map(|import| format!("import {import};\n")).collect();
    let types: Vec<String> =
        contexts.iter().map(|context| format!("typeof({})", context.rsplit('.').next().unwrap_or(context))).collect();
    let snapshot =
        if has_snapshot { ", snapshot: (MigrationBuilder schema) => new ModelSnapshot().build(schema)" } else { "" };

    format!(
        "namespace App;\n\n{imports}\npublic class SharpMigrationsAdd\n{{\n    public SharpMigrationsAdd(private Files files, private Console console) {{}}\n\n    public async ExitCode main() => await new MigrationsScaffolder(this.files, this.console).add(\"{name}\", \"{stamp}\", [{}]{snapshot});\n}}\n",
        types.join(", ")
    )
}

/// The classes of the project's `app/` folder that extend `DbContext`, each as its namespace and name, as
/// `App.Data.AppData`, in the order of their files.
fn declared_contexts(workspace: &Path) -> Vec<String> {
    let mut files = Vec::new();
    collect_sharp_files(&workspace.join("app"), &mut files);
    files.sort();

    files.iter().filter_map(|file| std::fs::read_to_string(file).ok()).flat_map(|text| contexts_of(&text)).collect()
}

fn collect_sharp_files(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_sharp_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "sharp") {
            files.push(path);
        }
    }
}

/// The classes of one file's text whose header names `DbContext` as their parent.
fn contexts_of(text: &str) -> Vec<String> {
    let namespace = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("namespace "))
        .map_or("", |rest| rest.trim_end_matches(';').trim());
    let mut found = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split(|character: char| character.is_whitespace() || character == '{').collect();
        let Some(position) = words.iter().position(|word| *word == "class") else {
            continue;
        };
        let Some(name) = words.get(position + 1).filter(|name| !name.is_empty()) else {
            continue;
        };
        let rest = &words[position + 2..];
        let parent = rest
            .iter()
            .position(|word| *word == ":" || *word == "extends")
            .and_then(|colon| rest.get(colon + 1))
            .or_else(|| rest.iter().find(|word| word.starts_with(':')));
        let named = parent.map(|parent| parent.trim_start_matches(':').rsplit(['.', '\\']).next().unwrap_or_default());
        if named == Some("DbContext") {
            found.push(if namespace.is_empty() { (*name).to_owned() } else { format!("{namespace}.{name}") });
        }
    }

    found
}

fn is_migration_name(name: &str) -> bool {
    let mut characters = name.chars();

    characters.next().is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// A migration class of the id `id` that changes nothing.
fn migration(id: &str) -> String {
    format!(
        "namespace App.Migrations;\n\nimport Sharp.Data.Migration;\nimport Sharp.Data.MigrationBuilder;\n\npublic class {id} : Migration\n{{\n    public override string id => \"{id}\";\n\n    public override void up(MigrationBuilder schema)\n    {{\n    }}\n\n    public override void down(MigrationBuilder schema)\n    {{\n    }}\n}}\n"
    )
}

/// The UTC time of `seconds` as `yyyyMMddHHmmss`, or the first second after it that no migration of `folder` has, so a
/// migration added in the second of the newest one still sorts after it.
fn stamp_after_newest(folder: &Path, seconds: u64) -> String {
    let newest = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stamp = name.strip_prefix('M')?.get(..14)?.to_owned();

            (stamp.bytes().all(|byte| byte.is_ascii_digit()) && name.as_bytes().get(15) == Some(&b'_')).then_some(stamp)
        })
        .max()
        .unwrap_or_default();
    let mut seconds = seconds;
    while utc_stamp(seconds) <= newest && seconds < u64::MAX / 2 {
        seconds += 1;
    }

    utc_stamp(seconds)
}

/// `seconds` since the Unix epoch as the UTC time `yyyyMMddHHmmss`.
fn utc_stamp(seconds: u64) -> String {
    let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX / 2);
    let of_day = seconds % 86_400;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!("{year:04}{month:02}{day:02}{:02}{:02}{:02}", of_day / 3_600, of_day % 3_600 / 60, of_day % 60)
}

/// Builds the project, then runs its tests.
#[derive(Parser, Debug)]
#[command(name = "test", about = "Build the project and run its tests")]
pub struct TestCommand {
    /// Run every test, those no edit since it passed can reach included.
    #[arg(long)]
    pub all: bool,

    /// Run only the tests whose name matches.
    #[arg(long, value_name = "NAME")]
    pub filter: Option<String>,

    /// Compile, but don't run tests.
    #[arg(long)]
    pub no_run: bool,
}

impl TestCommand {
    pub fn execute(self, mut configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let root: PathBuf = configuration.source.workspace.clone();
        // The tests are sources of `sharp test` alone, as only `cargo test` builds a crate's tests.
        let tests = std::mem::take(&mut configuration.test_paths);
        configuration.source.paths.extend(tests);
        let test_folders = serde_json::to_string(&configuration.test_namespaces).unwrap_or_else(|_| "[]".to_owned());
        if self.no_run {
            return Ok(BuildCommand::default().execute(configuration, color_choice)?.exit_code);
        }
        let install = match Install::find() {
            Ok(install) => install,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        if root.join("vendor").is_dir() && !configuration.source.includes.iter().any(|include| include == "vendor") {
            configuration.source.includes.insert(0, "vendor".to_owned());
        }
        let threads = configuration.threads.max(1);
        let sources = configuration.source.paths.clone();
        let build = BuildCommand { hashes_tests: true, ..BuildCommand::default() };
        let outcome = build.execute(configuration, color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome.exit_code);
        }
        let tests = outcome.carries.tests.unwrap_or_default();
        let mut passed = Passed::read(&root, project_key(&root, &sources));
        // A developer who names a test wants it run.
        let skipped = if self.all || self.filter.is_some() { BTreeMap::new() } else { passed.unchanged(&tests) };
        let run = TestRun { install: &install, root: &root, test_folders: &test_folders, threads };

        let exit_code = run.methods(self.filter.as_deref(), &tests, &skipped, &mut passed);
        if let Err(error) = passed.write(&root) {
            tracing::warn!("sharp can't keep which tests passed, so the next run runs them again: {error}.");
        }

        Ok(exit_code)
    }
}

/// What a worker process reports of one case: its position in the listing, and the line and message of its failure.
#[derive(serde::Deserialize)]
struct Reported {
    at: usize,
    failure: Option<String>,
}

/// The script that lists and runs the project's `[Test]` methods, written to the project's compiled folder, from where
/// the engine finds the project's extensions.
const TEST_RUNNER: &str = include_str!("tests.php");

/// The environment variable that hands the runner the project's test folders, as a JSON list of namespace prefix and
/// folder pairs.
const TEST_FOLDERS: &str = "SHARP_TEST_FOLDERS";

/// The environment variable that hands the runner the path of the file naming what to leave out, as a `LeftOut` in
/// JSON. A large project's list is longer than the system lets one variable be.
const TEST_SKIPPED: &str = "SHARP_TEST_SKIPPED";

/// What the runner leaves out: each test as `Class::method`, and each class whose every test is one of them, which it
/// doesn't load.
#[derive(serde::Serialize)]
struct LeftOut<'run> {
    tests: Vec<&'run str>,
    classes: BTreeSet<&'run str>,
}

impl<'run> LeftOut<'run> {
    fn new(tests: &'run [TestHash], skipped: &'run BTreeMap<String, usize>) -> Self {
        let class_of = |name: &'run str| name.split_once("::").map_or(name, |(class, _)| class);
        let mut classes: BTreeSet<&str> = skipped.keys().map(|name| class_of(name)).collect();
        for test in tests.iter().filter(|test| !skipped.contains_key(&test.name)) {
            classes.remove(class_of(&test.name));
        }

        Self { tests: skipped.keys().map(String::as_str).collect(), classes }
    }
}

/// The file of one run's `LeftOut`, removed when the run ends.
struct SkippedFile(PathBuf);

impl Drop for SkippedFile {
    fn drop(&mut self) {
        // A file that stays behind is one the next build removes.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Where and how one `sharp test` runs its tests.
struct TestRun<'run> {
    install: &'run Install,
    root: &'run Path,
    test_folders: &'run str,
    threads: usize,
}

impl TestRun<'_> {
    /// Runs each `[Test]` method of the project's test folders that `skipped` does not name, on a fresh object for each
    /// case, in at most `threads` processes of the install's engine host, each running its share of the cases in turn.
    /// It prints what failed and how the run ended, records in `passed` what each test of `tests` did, and succeeds when
    /// every case did.
    fn methods(
        &self,
        filter: Option<&str>,
        tests: &[TestHash],
        skipped: &BTreeMap<String, usize>,
        passed: &mut Passed,
    ) -> ExitCode {
        let Self { install, root, test_folders, threads } = *self;
        let cases: usize = skipped.values().sum();
        let unreached = format!("Skipped {} this edit can't reach.", count_of(cases, "test"));
        // With every test skipped, no engine process starts.
        if !tests.is_empty() && skipped.len() == tests.len() {
            println!("No test to run. {unreached}");

            return ExitCode::SUCCESS;
        }
        let left_out = serde_json::to_string(&LeftOut::new(tests, skipped))
            .unwrap_or_else(|_| r#"{"tests":[],"classes":[]}"#.to_owned());
        let runner = root.join(".sharp/tests.php");
        if !std::fs::read_to_string(&runner).is_ok_and(|current| current == TEST_RUNNER)
            && let Err(error) = std::fs::write(&runner, TEST_RUNNER)
        {
            eprintln!("error: sharp can't write {}: {error}.", runner.display());

            return ExitCode::FAILURE;
        }
        // Each run has its own file, so two runs of one project don't read each other's.
        let skipped_file = SkippedFile(root.join(format!(".sharp/skipped-{}.json", std::process::id())));
        if let Err(error) = std::fs::write(&skipped_file.0, &left_out) {
            eprintln!("error: sharp can't write {}: {error}.", skipped_file.0.display());

            return ExitCode::FAILURE;
        }
        let started = std::time::Instant::now();
        let mut listing = install.program();
        listing
            .current_dir(root)
            .env(TEST_FOLDERS, test_folders)
            .env(TEST_SKIPPED, &skipped_file.0)
            .arg(&runner)
            .arg("list");
        if let Some(filter) = filter {
            listing.arg(filter);
        }
        let listed = match process::output(&mut listing) {
            Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout).into_owned(),
            Ok(output) => {
                eprintln!("error: the tests could not be listed:\n{}", String::from_utf8_lossy(&output.stdout));
                eprint!("{}", String::from_utf8_lossy(&output.stderr));

                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("error: sharp can't run the tests: {error}.");

                return ExitCode::FAILURE;
            }
        };
        // Each case is its test's `Class::method`, a tab and its label.
        let (names, labels): (Vec<&str>, Vec<&str>) = listed.lines().filter_map(|line| line.split_once('\t')).unzip();
        let workers = threads.min(labels.len());
        let failures: Mutex<Vec<Option<Option<String>>>> = Mutex::new(vec![None; labels.len()]);
        let ended: Mutex<Vec<String>> = Mutex::new(vec![String::new(); workers]);
        std::thread::scope(|scope| {
            for share in 0..workers {
                let (failures, ended, runner, skipped_file) = (&failures, &ended, &runner, &skipped_file.0);
                scope.spawn(move || {
                    let mut command = install.program();
                    command
                        .current_dir(root)
                        .env(TEST_FOLDERS, test_folders)
                        .env(TEST_SKIPPED, skipped_file)
                        .arg(runner)
                        .args(["run", &share.to_string(), &workers.to_string()]);
                    if let Some(filter) = filter {
                        command.arg(filter);
                    }
                    match process::output(&mut command) {
                        Ok(output) => {
                            let mut failures = failures.lock().unwrap_or_else(PoisonError::into_inner);
                            for reported in String::from_utf8_lossy(&output.stdout)
                                .lines()
                                .filter_map(|line| serde_json::from_str::<Reported>(line).ok())
                            {
                                if let Some(slot) = failures.get_mut(reported.at) {
                                    *slot = Some(reported.failure);
                                }
                            }
                            ended.lock().unwrap_or_else(PoisonError::into_inner)[share] =
                                String::from_utf8_lossy(&output.stderr).trim_end().to_owned();
                        }
                        Err(error) => {
                            ended.lock().unwrap_or_else(PoisonError::into_inner)[share] =
                                format!("the engine host could not run: {error}");
                        }
                    }
                });
            }
        });

        let failures = failures.into_inner().unwrap_or_else(PoisonError::into_inner);
        let ended = ended.into_inner().unwrap_or_else(PoisonError::into_inner);
        let mut issues = 0;
        let mut ran: BTreeMap<String, Option<usize>> = BTreeMap::new();
        for (at, (label, failure)) in labels.iter().zip(&failures).enumerate() {
            let failure = match failure {
                Some(failure) => failure.clone(),
                None => Some(format!("{}: its process ended before it ran. {}", root.display(), ended[at % workers])),
            };
            if let Some(name) = names.get(at) {
                let of_test = ran.entry((*name).to_owned()).or_insert(Some(0));
                *of_test = if failure.is_none() { of_test.map(|cases| cases + 1) } else { None };
            }
            if let Some(failure) = failure {
                issues += 1;
                println!("✘ Test {label} recorded an issue at {failure}");
            }
        }
        passed.record(tests, &ran);
        let count = count_of(labels.len(), "test");
        let unreached = if cases == 0 { String::new() } else { format!(" {unreached}") };
        let seconds = started.elapsed().as_secs_f64();
        if issues == 0 {
            println!("✔ Test run with {count} passed after {seconds:.3} seconds.{unreached}");

            return ExitCode::SUCCESS;
        }
        let found = count_of(issues, "issue");
        println!("✘ Test run with {count} failed after {seconds:.3} seconds with {found}.{unreached}");

        ExitCode::FAILURE
    }
}

/// `count` of `noun`, as `1 test` and `9,998 tests`.
fn count_of(count: usize, noun: &str) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let plural = if count == 1 { "" } else { "s" };

    format!("{grouped} {noun}{plural}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_groups_its_thousands() {
        assert_eq!(count_of(1, "test"), "1 test");
        assert_eq!(count_of(998, "test"), "998 tests");
        assert_eq!(count_of(10_001, "test"), "10,001 tests");
    }

    fn template_paths(kind: &str) -> Vec<String> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates").join(kind);
        let mut paths = Vec::new();
        let mut pending = vec![folder.clone()];
        while let Some(current) = pending.pop() {
            for entry in std::fs::read_dir(current).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    paths.push(path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        paths.sort();

        paths
    }

    #[test]
    fn a_web_project_holds_every_file_of_the_web_template_and_a_console_project_every_file_of_the_console_template() {
        let web: Vec<&str> = WEB.iter().map(|(path, _)| *path).collect();
        let console: Vec<&str> = CONSOLE.iter().map(|(path, _)| *path).collect();

        assert_eq!(web, template_paths("web"));
        assert_eq!(console, template_paths("console"));
    }

    #[test]
    fn the_time_of_a_migration_is_the_utc_second_it_is_added_in() {
        assert_eq!(utc_stamp(1_797_175_800), "20261213153000");
        assert_eq!(utc_stamp(1_709_251_199), "20240229235959");
        assert_eq!(utc_stamp(0), "19700101000000");
    }

    #[test]
    fn a_name_is_a_package_name_when_it_is_lowercase_and_starts_with_a_letter_or_digit() {
        assert!(is_package_name("shop"));
        assert!(is_package_name("my-shop_2.0"));
        assert!(!is_package_name("Shop"));
        assert!(!is_package_name("../shop"));
        assert!(!is_package_name("-shop"));
        assert!(!is_package_name(""));
    }
}

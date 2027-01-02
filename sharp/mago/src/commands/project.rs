//! The commands that make and run a project in PHP#'s one shape, spec section 35: `sharp new web` and `sharp new
//! console` write a project from the templates in `sharp/mago/templates/`, `sharp migrations add` writes a migration, and
//! `sharp test` builds the project and runs its tests.

use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::mpsc;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use clap::ColorChoice;
use clap::Parser;
use clap::Subcommand;

use mago_analyzer::reach::TestHash;
use mago_database::clock::SystemClock;
use mago_database::loader::ListedFolders;
use mago_hash::HashMap;

use crate::commands::build;
use crate::commands::build::BuildCommand;
use crate::commands::outcome::AnalyzedTests;
use crate::commands::outcome::Beside;
use crate::commands::outcome::BesideBuild;
use crate::commands::restore::Install;
use crate::commands::run::run_generated;
use crate::commands::test_processes::FirstProcess;
use crate::commands::test_run::Screen;
use crate::commands::test_run::TestRun;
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

    /// Run the tests again each time a file changes.
    #[arg(long)]
    pub watch: bool,

    /// Run only the tests whose name matches.
    #[arg(long, value_name = "NAME")]
    pub filter: Option<String>,

    /// Compile, but don't run tests.
    #[arg(long)]
    pub no_run: bool,

    /// End and fail a test that runs longer than this.
    #[arg(long, value_name = "SECONDS", default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
    pub test_timeout: u64,

    /// Stop the run once this many tests failed.
    #[arg(long, value_name = "N", default_value_t = 20)]
    pub maximum_failed_tests: usize,

    /// How much of a failed test to print: `detailed` cuts nothing.
    #[arg(long, value_enum, default_value_t)]
    pub output: TestOutput,
}

/// The tests of a `sharp test`, which run beside its build as soon as the build allows.
struct TestsBeside {
    command: TestCommand,
    install: Install,
    root: PathBuf,
    sources: Vec<String>,
    threads: usize,
    /// Whether the project was built before, so the engine finds what it starts with.
    built_before: bool,
    /// The thread that starts the first process, while the build works.
    first: Mutex<Option<JoinHandle<Option<FirstProcess>>>>,
    /// The thread that reads which tests passed before, while the build works.
    passed: Mutex<Option<JoinHandle<Passed>>>,
    /// What tells the run that the build published the code, as long as the build may.
    published: Mutex<Option<Sender<()>>>,
    /// The run, once the build analyzed the code, which gives none when the build published none of it.
    runs: Mutex<Option<JoinHandle<Option<(ExitCode, Passed)>>>>,
    screen: Screen,
}

impl TestsBeside {
    /// Chooses those of `tests` that the edit can reach, in a project whose [`project_key`] is `key`, and runs them once
    /// `built` returns. Gives the exit code and what the store keeps of them, or none when `built` says the build
    /// published no code.
    fn run(&self, tests: &[TestHash], key: u64, built: impl FnOnce() -> bool) -> Option<(ExitCode, Passed)> {
        let Self { command, .. } = self;
        let read = self.passed.lock().unwrap_or_else(PoisonError::into_inner).take();
        let read = read.and_then(|read| read.join().ok()).unwrap_or_else(|| Passed::read(&self.root));
        let mut passed = read.with_key(key);
        // A developer who names a test wants it run.
        let skipped =
            if command.all || command.filter.is_some() { HashMap::default() } else { passed.unchanged(tests) };
        let run = TestRun {
            install: &self.install,
            root: &self.root,
            threads: self.threads,
            limit: Duration::from_secs(command.test_timeout),
            maximum_failed: command.maximum_failed_tests,
            detailed: command.output == TestOutput::Detailed,
            screen: self.screen.clone(),
        };
        // Without it, the run starts one.
        let first = || self.first.lock().unwrap_or_else(PoisonError::into_inner).take()?.join().ok()?;
        let exit_code =
            run.methods(command.filter.as_deref(), tests, &skipped, &mut passed, built, first, &SystemClock)?;

        Some((exit_code, passed))
    }
}

impl Beside for TestsBeside {
    fn changed(&self) {
        let mut first = self.first.lock().unwrap_or_else(PoisonError::into_inner);
        // One that can't start is started again once the run needs it, which tells why.
        if self.built_before && first.is_none() {
            let detailed = self.command.output == TestOutput::Detailed;
            let (install, root) = (self.install.clone(), self.root.clone());
            let start = move || FirstProcess::start(&install, &root, detailed).ok();
            *first = std::thread::Builder::new().name("engine".to_owned()).spawn(start).ok();
        }
    }

    fn analyzed(self: Arc<Self>, tests: AnalyzedTests, folders: &ListedFolders) {
        let (publishes, published) = mpsc::channel();
        let (run, folders) = (Arc::clone(&self), folders.clone());
        // Without the thread, the run starts once the build ended.
        let runs = std::thread::Builder::new().name("runner".to_owned()).spawn(move || {
            let key = project_key(&run.root, &run.sources, &folders);

            run.run(&tests.wait()?, key, || published.recv().is_ok())
        });
        *self.published.lock().unwrap_or_else(PoisonError::into_inner) = Some(publishes);
        *self.runs.lock().unwrap_or_else(PoisonError::into_inner) = runs.ok();
    }

    fn published(&self) {
        if let Some(publishes) = self.published.lock().unwrap_or_else(PoisonError::into_inner).take() {
            // The run ended without it when a test is refused, which fails the build.
            let _ = publishes.send(());
        }
    }
}

/// The settings `sharp test --no-run` compiles under. The tests are sources of `sharp test` alone, as only `cargo test`
/// builds a crate's tests.
fn of_a_test_build(configuration: &mut Configuration) {
    configuration.include_tests();
}

/// The settings `sharp test` compiles under before it runs the tests, which read the installed packages.
fn of_a_test_run(configuration: &mut Configuration) {
    of_a_test_build(configuration);
    let installed = configuration.source.workspace.join("vendor").is_dir();
    if installed && !configuration.source.includes.iter().any(|include| include == "vendor") {
        configuration.source.includes.insert(0, "vendor".to_owned());
    }
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TestOutput {
    #[default]
    Normal,
    Detailed,
}

impl TestCommand {
    pub fn execute(self, mut configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let set_up = if self.no_run { of_a_test_build } else { of_a_test_run };
        if self.watch {
            return Ok(build::watch(&configuration, set_up, build::without_watch())?.exit_code);
        }
        let root: PathBuf = configuration.source.workspace.clone();
        set_up(&mut configuration);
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
        // Without the thread, the run reads it.
        let reads = root.clone();
        let passed = std::thread::Builder::new().name("passed".to_owned()).spawn(move || Passed::read(&reads)).ok();
        let run = Arc::new(TestsBeside {
            install,
            sources: configuration.source.paths.clone(),
            threads: configuration.threads.max(1),
            built_before: root.join(".sharp/generations").is_dir(),
            root,
            first: Mutex::default(),
            passed: Mutex::new(passed),
            published: Mutex::default(),
            runs: Mutex::default(),
            screen: Screen::closed(),
            command: self,
        });
        // The engine starts beside the build: at once for a run that runs tests whatever the build finds, and else once
        // the build finds a change, which most often reaches a test.
        if run.command.all || run.command.filter.is_some() {
            run.changed();
        }
        let beside = BesideBuild(Some(Arc::clone(&run) as Arc<dyn Beside>));
        let build = BuildCommand { beside, ..BuildCommand::default() };
        let outcome = build.execute(configuration, color_choice)?;
        // A failed build ends the process, and so the tests that run beside it.
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome.exit_code);
        }
        run.screen.open();
        // A run the build told nothing ends.
        drop(run.published.lock().unwrap_or_else(PoisonError::into_inner).take());
        let runs = run.runs.lock().unwrap_or_else(PoisonError::into_inner).take();
        let ran = runs.and_then(|runs| runs.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
        let ran = ran.or_else(|| {
            let folders = outcome.carries.folders.unwrap_or_default();
            let key = project_key(&run.root, &run.sources, &folders);

            run.run(&outcome.carries.tests.unwrap_or_default(), key, || true)
        });
        let Some((exit_code, passed)) = ran else {
            return Ok(ExitCode::FAILURE);
        };
        if let Err(error) = passed.write(&run.root) {
            tracing::warn!("sharp can't keep which tests passed, so the next run runs them again: {error}.");
        }

        Ok(exit_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

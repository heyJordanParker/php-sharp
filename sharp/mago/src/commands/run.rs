//! `sharp run` builds the project, then starts it with the install's programs: `app/Web.sharp` under `php-http`, or the
//! program file it is given under the engine, as `dotnet run` builds a project, then runs it. The app's environment
//! variables come from the project's `.env` in development, as the web frameworks that share the file read it, where the
//! shell doesn't set them, and a run with `--no-build`, the production run, never reads it. A web app that nobody gave an
//! address listens on port 3000, or in development on the next free one, as Bun's does.

use std::net::Ipv4Addr;
use std::net::Ipv6Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;
use std::process::Stdio;
use std::thread;
use std::time::Duration;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::effects::Server;
use mago_database::process;
use mago_database::project;
use mago_extension_api::ForegroundProcess;
use mago_session::mysql;
use mago_session::postgres;
use mago_sharp_bridge::unit;

use crate::commands::build::BuildCommand;
use crate::commands::database::ConnUriCommand;
use crate::commands::database::ShellCommand;
use crate::commands::database::UpgradeCommand;
use crate::commands::restore::Install;
use crate::commands::supply;
use crate::commands::task;
use crate::config::CliOverrides;
use crate::config::Configuration;
use crate::config::Environment;
use crate::error::Error;

/// What `sharp run` prints when the project holds nothing to run and the command line names no program.
const NOTHING_TO_RUN: &str = "error: this project has no app/Web.sharp or app/Commands.sharp to run. Write one, or run a program: sharp run <file.sharp>";

/// The port a web app listens on while somebody develops, when nobody chose one, and the first one tried.
const DEVELOPMENT_PORT: u16 = 3000;

/// The check `sharp build` writes of each setting the code reads by a name it writes: it reads each into its type, and
/// exits 1 for one that isn't, or in production for one that is missing.
const SETTINGS_CHECK: &str = ".sharp/settings.php";

/// The variable that tells the settings check which names the project's `.env` gave, separated by `,`.
const FROM_ENVIRONMENT_FILE: &str = "SHARP_FROM_ENV_FILE";

/// What a project starts: its web front controller under `php-http`, or a program under the engine.
enum Program {
    Web,
    /// A script file of the project that the install's engine runs as PHP's script.
    Script(String),
    File {
        file: String,
        arguments: Vec<String>,
    },
}

/// The program of a project's commands.
const COMMANDS: &str = "app/Commands.sharp";

/// The app `sharp run` and `sharp watch` start: what runs, from which install, in which folder and with which
/// environment variables.
pub struct App {
    install: Install,
    root: PathBuf,
    directory: PathBuf,
    program: Program,
    listen: Option<String>,
    environment: Vec<(String, String)>,
    /// The databases `sharp` supplied, which it brings up to date before the app starts.
    databases: Option<supply::Databases>,
    /// The folders of the programs `sharp` supplied, which the project's tasks find first.
    programs: Vec<PathBuf>,
}

impl App {
    /// The app of the project at `root` for `arguments`, the program file and its arguments or none for the project's
    /// own `app/Web.sharp` or `app/Commands.sharp`, served at `urls` when it is a web app. The error is what `sharp`
    /// prints before it exits 1. In `development`, the app reads `.env`, and a web app that neither `urls` nor the
    /// `configured` `[server] listen` gives an address takes the first free port from 3000.
    pub fn resolve(
        root: &Path,
        arguments: &[String],
        urls: Option<&str>,
        configured: Option<&str>,
        development: bool,
    ) -> Result<Self, String> {
        let program = match arguments.split_first() {
            Some((file, rest)) => Program::File { file: file.clone(), arguments: rest.to_vec() },
            None if root.join("app/Web.sharp").is_file() => Program::Web,
            None if root.join("app/Commands.sharp").is_file() => {
                Program::File { file: "app/Commands.sharp".to_owned(), arguments: Vec::new() }
            }
            None => return Err(NOTHING_TO_RUN.to_owned()),
        };
        let mut listen = urls.map(listen_address).transpose()?;
        if listen.is_none() && configured.is_none() && development && matches!(program, Program::Web) {
            listen = free_port(DEVELOPMENT_PORT).map(|port| format!("127.0.0.1:{port}"));
        }
        let install = Install::find()?;
        let environment = if development { development_environment(root)? } else { Vec::new() };

        let (root, directory) = (root.to_path_buf(), root.to_path_buf());

        Ok(Self { install, root, directory, program, listen, environment, databases: None, programs: Vec::new() })
    }

    fn script(install: Install, root: &Path, file: &str) -> Self {
        Self {
            install,
            root: root.to_path_buf(),
            directory: root.to_path_buf(),
            program: Program::Script(file.to_owned()),
            listen: None,
            environment: Vec::new(),
            databases: None,
            programs: Vec::new(),
        }
    }

    /// The app of a lone program `file` in the implicit project at `root`, which runs in `directory` with `arguments`.
    fn lone(install: Install, root: &Path, directory: &Path, file: &Path, arguments: &[String]) -> Self {
        Self {
            install,
            root: root.to_path_buf(),
            directory: directory.to_path_buf(),
            program: Program::File { file: file.to_string_lossy().into_owned(), arguments: arguments.to_vec() },
            listen: None,
            environment: Vec::new(),
            databases: None,
            programs: Vec::new(),
        }
    }

    /// Adds the address of a server for each one the code reads and nobody gave, as [`supply::servers`] does. The
    /// error is what `sharp` prints before it exits 1.
    pub fn supply_servers(&mut self) -> Result<(), String> {
        let supplied = supply::servers(&self.root, &self.environment)?;
        self.environment.extend(supplied.variables);
        self.databases = supplied.databases.or_else(|| self.databases.take());
        self.programs = supplied.programs;

        Ok(())
    }

    /// Brings the databases `sharp` supplied up to date: applies the project's pending migrations as their owner, then
    /// gives each user the code connects to a PostgreSQL as its login. The error is the code `sharp` exits with, after it printed what
    /// is wrong.
    pub fn prepare_database(&self, configuration: &Configuration, color_choice: ColorChoice) -> Result<(), ExitCode> {
        if self.databases.is_none() {
            return Ok(());
        }
        if !supply::migrations(&self.root).map_err(failed)?.is_empty() {
            self.update_database(configuration, color_choice, "")?;
        }

        self.give_logins()
    }

    /// Runs `sharp database update`'s program with `options`, as the owner of each database `sharp` supplied.
    fn update_database(
        &self,
        configuration: &Configuration,
        color_choice: ColorChoice,
        options: &str,
    ) -> Result<(), ExitCode> {
        // Each address the database gave the app gives the migrations its owner's.
        let mut as_owner = self.environment.clone();
        as_owner.extend(self.databases.iter().flat_map(|databases| databases.owner.clone()));
        let source = database_update_source(options);
        let code = run_generated(configuration.clone(), color_choice, DATABASE_UPDATE_FILE, &source, &as_owner)
            .map_err(|error| failed(format!("error: {error}")))?;

        if code == ExitCode::SUCCESS { Ok(()) } else { Err(code) }
    }

    /// Gives each user the code connects to a database `sharp` supplied as its login.
    fn give_logins(&self) -> Result<(), ExitCode> {
        for logins in self.databases.iter().flat_map(|databases| &databases.servers) {
            let give = if logins.server == Server::MySql { mysql::give_logins } else { postgres::give_logins };
            give(&logins.programs, logins.port, &logins.password, &logins.users).map_err(|error| {
                failed(format!("error: sharp can't give the database's users their logins: {error}"))
            })?;
        }

        Ok(())
    }

    /// Runs the tasks of `[workspace] depends-on`, with the app's variables. The error is the code `sharp` exits with,
    /// after it printed what is wrong.
    pub fn run_tasks_before(&self) -> Result<(), ExitCode> {
        let runs_on = project::read_runs_on(&self.root, project::this_platform())
            .map_err(|error| failed(format!("error: {error}")))?;
        let names: Vec<&str> = runs_on.depends_on.iter().map(String::as_str).collect();

        task::run_first(&self.root, &names, &self.environment, &self.programs).map_err(failed)
    }

    /// Each process of the app: the app itself, then each command of `[workspace] workers`.
    pub fn commands(&self) -> Result<Vec<Command>, String> {
        let runs_on =
            project::read_runs_on(&self.root, project::this_platform()).map_err(|error| format!("error: {error}"))?;
        if !runs_on.workers.is_empty() && !self.root.join(COMMANDS).is_file() {
            return Err(format!("error: [workspace] workers names commands of {COMMANDS}, which this project lacks."));
        }
        let mut commands = vec![self.command()];
        for worker in &runs_on.workers {
            let mut command = self.install.program();
            command
                .arg(COMMANDS)
                .args(worker.split_whitespace())
                .current_dir(&self.directory)
                .envs(self.environment.iter().map(|(name, value)| (name, value)));
            commands.push(command);
        }

        Ok(commands)
    }

    /// Runs the project's settings check before the app starts. The error is the code the check exits with, after it
    /// printed what is wrong.
    pub fn check_settings(&self) -> Result<(), ExitCode> {
        let Some(mut command) = self.settings_check() else {
            return Ok(());
        };
        let status = process::spawn(&mut command).and_then(|mut child| child.wait());
        match status {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => {
                Err(status.code().and_then(|code| u8::try_from(code).ok()).map_or(ExitCode::FAILURE, ExitCode::from))
            }
            Err(error) => {
                eprintln!("error: sharp can't check the settings: {error}.");

                Err(ExitCode::FAILURE)
            }
        }
    }

    /// The check of the last build's settings, or `None` when no build wrote one.
    fn settings_check(&self) -> Option<Command> {
        if !self.root.join(SETTINGS_CHECK).is_file() {
            return None;
        }
        let mut command = self.install.program();
        command
            .arg(SETTINGS_CHECK)
            .current_dir(&self.root)
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .env(
                FROM_ENVIRONMENT_FILE,
                self.environment.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(","),
            );

        Some(command)
    }

    /// The command that starts the app, in the project's folder.
    pub fn command(&self) -> Command {
        let mut command = match &self.program {
            Program::Web => {
                let mut command = Command::new(&self.install.php_http);
                command.arg(self.root.join("app/Web.sharp"));
                if let Some(listen) = &self.listen {
                    command.args(["--listen", listen]);
                }
                command
            }
            Program::Script(file) => {
                let mut command = self.install.program();
                command.arg(file);
                command
            }
            Program::File { file, arguments } => {
                let mut command = self.install.program();
                command.arg(file).args(arguments);
                command
            }
        };

        command.current_dir(&self.directory).envs(self.environment.iter().map(|(name, value)| (name, value)));

        command
    }
}

/// Prints what is wrong, and gives the code `sharp` then exits with.
fn failed(message: String) -> ExitCode {
    eprintln!("{message}");

    ExitCode::FAILURE
}

/// Runs the processes of an app until the first of them, the app itself, ends, and exits as it did.
fn run_beside(commands: Vec<Command>) -> ExitCode {
    let started: std::io::Result<Vec<ForegroundProcess>> =
        commands.into_iter().map(|mut command| ForegroundProcess::spawn(&mut command)).collect();
    let status = started.and_then(|mut processes| match processes.first_mut() {
        Some(app) => app.wait(),
        None => Err(std::io::Error::other("there is no app")),
    });
    match status {
        Ok(status) => status.code().and_then(|code| u8::try_from(code).ok()).map_or(ExitCode::FAILURE, ExitCode::from),
        Err(error) => failed(format!("error: sharp can't start the app: {error}.")),
    }
}

/// The address `php-http` listens on for `--urls`, one URL as `http://127.0.0.1:3000`.
fn listen_address(urls: &str) -> Result<String, String> {
    let address = urls.strip_prefix("http://").or_else(|| urls.strip_prefix("https://")).unwrap_or(urls);
    let address = address.trim_end_matches('/');
    if address.is_empty() || address.contains([';', ',', '/']) {
        return Err(format!("error: --urls takes one URL, as http://127.0.0.1:3000, not {urls}."));
    }

    Ok(address.to_owned())
}

/// The first port from `first` that no program listens on: one that can be bound, as `php-http` binds it, and where
/// nothing answers on either loopback address, since a program that listens on every address leaves it bindable on macOS.
fn free_port(first: u16) -> Option<u16> {
    (first..=u16::MAX).find(|&port| {
        let answers = |ip: std::net::IpAddr| {
            TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(100)).is_ok()
        };

        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
            && !answers(Ipv4Addr::LOCALHOST.into())
            && !answers(Ipv6Addr::LOCALHOST.into())
    })
}

/// The variables of the project's `.env` that the shell doesn't set, so the shell's value wins.
pub(crate) fn development_environment(root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut environment = read_environment_file(&root.join(".env"))?;
    environment.retain(|(name, _)| std::env::var_os(name).is_none());

    Ok(environment)
}

/// The `NAME=value` lines of the `.env` file at `path`, none when there is no file. A blank line and a line that begins
/// with `#` are skipped, and a value in matching quotes loses them.
pub(crate) fn read_environment_file(path: &Path) -> Result<Vec<(String, String)>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("error: {} could not be read: {error}.", path.display())),
    };

    Ok(text.lines().filter_map(environment_line).collect())
}

fn environment_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let line = line.strip_prefix("export ").map_or(line, str::trim_start);
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    let name = name.trim();
    let mut characters = name.chars();
    let valid = characters.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_');
    if !valid {
        return None;
    }
    let value = value.trim();
    let unquoted = ['"', '\'']
        .iter()
        .find_map(|quote| value.strip_prefix(*quote).and_then(|rest| rest.strip_suffix(*quote)))
        .unwrap_or(value);

    Some((name.to_owned(), unquoted.to_owned()))
}

/// The program file `sharp run` is given outside any project: a `.sharp` file that exists, with no `composer.json` or
/// `sharp.toml` in its working folder or any folder above it.
fn lone_file(workspace: &Path, arguments: &[String]) -> Option<PathBuf> {
    let file = workspace.join(arguments.first()?);
    if file.extension()? != "sharp" || !file.is_file() {
        return None;
    }
    let marks_a_project = |folder: &Path| folder.join("composer.json").is_file() || folder.join("sharp.toml").is_file();

    (!workspace.ancestors().any(marks_a_project)).then_some(file)
}

/// The namespace a PHP# file declares, as its `namespace` line writes it.
fn declared_namespace(source: &str) -> Option<&str> {
    let line = source.lines().find_map(|line| line.trim().strip_prefix("namespace "))?;
    let namespace = line.trim_end_matches(';').trim();

    (!namespace.is_empty()).then_some(namespace)
}

/// Writes `contents` to `path` unless the file already holds them, so a project built again finds its files as it left
/// them.
fn write_when_changed(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|current| current == contents) {
        return Ok(());
    }

    std::fs::write(path, contents)
}

/// The implicit console project of a lone program `file`, in a folder of mago's cache named by the file's path, as the
/// extension hosts' folders are: a `sharp.toml`, as `sharp new` writes it, that serves the file's namespace from `app/`,
/// and a copy of the file there. Returns the project's folder, or what `sharp` prints when the file can't be run.
fn lone_project(environment: &Environment, file: &Path) -> Result<PathBuf, String> {
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let unreadable = |error: std::io::Error| format!("error: {} could not be read: {error}.", file.display());
    let source = std::fs::read_to_string(file).map_err(unreadable)?;
    let Some(namespace) = declared_namespace(&source) else {
        return Err(format!("error: {name} declares no namespace. Write `namespace App;` as its first line."));
    };
    if !source.contains(" main(") {
        return Err(format!(
            "error: {name} has no class with a `main` method. Write one: `public ExitCode main()` in the program's class."
        ));
    }
    let path = std::fs::canonicalize(file).map_err(unreadable)?;
    let hash: String =
        unit::source_hash(path.as_os_str().as_encoded_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    let cache = mago_sharp_lean::cache_root(environment).map_err(|error| format!("error: no cache: {error}."))?;
    let root = cache.join("run").join(hash);
    let manifest = format!("[workspace]\nname = \"sharp/run\"\nnamespace = \"{namespace}\"\n");
    // A project folder an earlier release wrote holds a composer.json that names its sources, which sharp.toml replaces.
    if let Err(error) = std::fs::remove_file(root.join("composer.json"))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        return Err(format!("error: {} could not be written: {error}.", root.display()));
    }
    let written = std::fs::create_dir_all(root.join("app"))
        .and_then(|()| write_when_changed(&root.join(mago_database::project::FILE), manifest.as_bytes()))
        .and_then(|()| write_when_changed(&root.join("app").join(&name), source.as_bytes()));
    written.map_err(|error| format!("error: {} could not be written: {error}.", root.display()))?;

    Ok(root)
}

/// Builds the project, then runs `app/Web.sharp` under `php-http`, or a program file of the project.
#[derive(Parser, Debug)]
#[command(name = "run", about = "Build the project and run it")]
pub struct RunCommand {
    /// The URL a web app listens on, as `http://127.0.0.1:3000`.
    #[arg(long, value_name = "URL")]
    pub urls: Option<String>,

    /// Run the last build, as a production run does, and read no `.env`.
    #[arg(long)]
    pub no_build: bool,

    /// A program file of the project, then the arguments the program gets. With none, the project's `app/Web.sharp`, or
    /// else its `app/Commands.sharp`.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, value_name = "FILE")]
    pub arguments: Vec<String>,
}

impl RunCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let mut configuration = configuration;
        let mut root = configuration.source.workspace.clone();
        let directory = root.clone();
        let lone = lone_file(&root, &self.arguments);
        if let Some(file) = &lone {
            let project = match lone_project(&configuration.environment, file) {
                Ok(project) => project,
                Err(message) => {
                    eprintln!("{message}");

                    return Ok(ExitCode::FAILURE);
                }
            };
            let overrides = CliOverrides { workspace: Some(project.clone()), ..configuration.cli_overrides.clone() };
            configuration = Configuration::load(overrides, configuration.environment.clone())?;
            root = project;
        }
        let resolved = match (&lone, Install::find()) {
            (Some(file), Ok(install)) => {
                let copy = root.join("app").join(file.file_name().unwrap_or_default());
                Ok(App::lone(install, &root, &directory, &copy, &self.arguments[1..]))
            }
            _ => App::resolve(
                &root,
                &self.arguments,
                self.urls.as_deref(),
                configuration.server.listen.as_deref(),
                !self.no_build,
            ),
        };
        let mut app = match resolved {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        // The first line of the table of the program's steps names the command that runs it.
        app.environment.push(("SHARP_COMMAND".to_owned(), "sharp run".to_owned()));
        // Lets a database server that keeps its times only once switched on be switched on.
        app.environment.push(("SHARP_STARTED".to_owned(), "1".to_owned()));
        if !self.no_build {
            // The last build names the servers, so they start while this one checks the code.
            let (folder, given) = (app.root.clone(), app.environment.clone());
            let check = app.settings_check();
            let waking = thread::spawn(move || {
                // A value the last build's type refuses starts no server. The check after this build says why.
                let refused = check.is_some_and(|mut check| {
                    check.stdout(Stdio::null()).stderr(Stdio::null());
                    !process::spawn(&mut check).and_then(|mut child| child.wait()).is_ok_and(|status| status.success())
                });
                if !refused {
                    supply::wake(&folder, &given);
                }
            });
            let outcome = BuildCommand::default().execute(configuration.clone(), color_choice);
            // Joined first, so two never pin in sharp.lock at once. A panic of it was printed, and ends nothing.
            let _ = waking.join();
            let outcome = outcome?;
            if outcome.exit_code != ExitCode::SUCCESS {
                return Ok(outcome.exit_code);
            }
            if let Err(message) = app.supply_servers() {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
            // A server starts at its first connection, so a value that doesn't fit ends the run before any does.
            if let Err(code) = app.check_settings() {
                return Ok(code);
            }
            if let Err(code) = app.prepare_database(&configuration, color_choice) {
                return Ok(code);
            }
            if let Err(code) = app.run_tasks_before() {
                return Ok(code);
            }
        }

        if self.no_build
            && let Err(code) = app.check_settings()
        {
            return Ok(code);
        }

        let mut commands = match app.commands() {
            Ok(commands) => commands,
            Err(message) => return Ok(failed(message)),
        };
        if commands.len() > 1 {
            return Ok(run_beside(commands));
        }

        // The app takes the place of `sharp`, so a signal sent to `sharp`, as a container's stop sends it, reaches the app,
        // and the app's exit status is `sharp`'s.
        #[allow(clippy::disallowed_methods, reason = "exec starts no second process, so SPAWNING has nothing to hold")]
        let error = commands.remove(0).exec();
        eprintln!("error: sharp can't start the app: {error}.");

        Ok(ExitCode::FAILURE)
    }
}

/// The program `sharp database update` compiles into the app for the one run, in the app's own namespace, so the app's
/// module builds it as it builds any program: its constructor takes `Migrations`, and the checker refuses the compile
/// when the module binds none. It lives in the compiled folder, which every project's `.gitignore` lists, so the project's
/// own tree never holds it, whether the run ends or is killed.
const DATABASE_UPDATE_FILE: &str = ".sharp/database-update/SharpDatabaseUpdate.sharp";

/// The generated class, with `options` as the arguments of the `MigrateOptions` it passes to `migrate`.
fn database_update_source(options: &str) -> String {
    format!(
        "namespace App;\n\nimport Sharp.Data.MigrateOptions;\nimport Sharp.Data.Migrations;\nimport Sharp.System.ExitCode;\n\npublic class SharpDatabaseUpdate\n{{\n    public SharpDatabaseUpdate(private Migrations migrations) {{}}\n\n    public async ExitCode main() => await this.migrations.migrate(new MigrateOptions({options}));\n}}\n"
    )
}

/// Whether `id` is written as a migration's id is: letters, digits and `_`.
fn is_migration_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Builds the app with one more class, which `sharp database update` writes into the compiled folder for the build and
/// the run alone and removes after them, then runs that class as the app's program: `Migrations.migrate`, with `Migrations` from the app's module,
/// as `dotnet ef database update` takes its model from the app's own host. With a migration's id it ends the schema
/// there, as `dotnet ef database update <migration>` does. It exits as `migrate` does.
#[derive(Parser, Debug)]
#[command(name = "update", about = "Build the project and apply its pending migrations")]
pub struct DatabaseUpdateCommand {
    /// The id of the migration the schema ends at: each pending migration up to it is applied, and each applied migration
    /// after it is reverted, newest first.
    #[arg(value_name = "MIGRATION")]
    pub migration: Option<String>,
}

impl DatabaseUpdateCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let options = match self.migration.as_deref() {
            None => String::new(),
            Some(id) if is_migration_id(id) => format!("target: \"{id}\""),
            Some(id) => {
                eprintln!("error: `{id}` is no migration id: an id holds letters, digits and `_`.");

                return Ok(ExitCode::FAILURE);
            }
        };
        // The build names the servers the code reaches.
        let outcome = BuildCommand::default().execute(configuration.clone(), color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome.exit_code);
        }
        let root = configuration.source.workspace.clone();
        let app = Install::find().and_then(|install| {
            let mut app = App::script(install, &root, DATABASE_UPDATE_FILE);
            app.environment = development_environment(&root)?;
            app.supply_servers()?;

            Ok(app)
        });
        let app = match app {
            Ok(app) => app,
            Err(message) => return Ok(failed(message)),
        };
        if let Err(code) = app.update_database(&configuration, color_choice, &options) {
            return Ok(code);
        }

        Ok(app.give_logins().err().unwrap_or(ExitCode::SUCCESS))
    }
}

/// Applies the project's pending migrations to `databases`, which the app reaches by `environment`, gives their users
/// their logins and runs the app's `Seeding`, as `sharp run` does. It gives back their servers. The error is the code
/// `sharp` exits with, after it printed what is wrong.
pub(crate) fn fill(
    root: &Path,
    configuration: &Configuration,
    color_choice: ColorChoice,
    environment: Vec<(String, String)>,
    databases: supply::Databases,
) -> Result<Vec<supply::Logins>, ExitCode> {
    let install = Install::find().map_err(failed)?;
    let mut app = App::script(install, root, DATABASE_UPDATE_FILE);
    app.environment = environment;
    app.databases = Some(databases);
    app.prepare_database(configuration, color_choice)?;

    Ok(app.databases.map(|databases| databases.servers).unwrap_or_default())
}

/// Builds the project with one more class, `source`, which is written to `file` in the compiled folder for the build and
/// the run alone and removed after them, then runs that class as the app's program, and exits as it does.
pub fn run_generated(
    mut configuration: Configuration,
    color_choice: ColorChoice,
    file: &str,
    source: &str,
    supplied: &[(String, String)],
) -> Result<ExitCode, Error> {
    let root = configuration.source.workspace.clone();
    let app = Install::find().and_then(|install| {
        let mut app = App::script(install, &root, file);
        app.environment = development_environment(&root)?;
        app.environment.extend_from_slice(supplied);

        Ok(app)
    });
    let app = match app {
        Ok(app) => app,
        Err(message) => {
            eprintln!("{message}");

            return Ok(ExitCode::FAILURE);
        }
    };
    let path = root.join(file);
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, source));
    if let Err(error) = written {
        eprintln!("error: {file} could not be written: {error}.");

        return Ok(ExitCode::FAILURE);
    }
    // The build reads the whole project, as it does with no `paths`, and the generated class with it.
    if configuration.source.paths.is_empty() {
        configuration.source.paths.push(".".to_owned());
    }
    configuration.source.paths.push(file.to_owned());
    let outcome = BuildCommand::default().execute(configuration, color_choice);
    let code = match outcome {
        Ok(outcome) if outcome.exit_code == ExitCode::SUCCESS => run_to_the_end(&app),
        Ok(outcome) => outcome.exit_code,
        Err(error) => {
            remove_generated(&path);

            return Err(error);
        }
    };
    remove_generated(&path);

    Ok(code)
}

/// Removes the generated class and the folder it was written to.
fn remove_generated(file: &Path) {
    let _ = std::fs::remove_file(file);
    if let Some(folder) = file.parent() {
        let _ = std::fs::remove_dir(folder);
    }
}

/// Runs the app to its end, and exits with its code.
fn run_to_the_end(app: &App) -> ExitCode {
    match process::spawn(&mut app.command()).and_then(|mut child| child.wait()) {
        Ok(status) => status.code().and_then(|code| u8::try_from(code).ok()).map_or(ExitCode::FAILURE, ExitCode::from),
        Err(error) => {
            eprintln!("error: sharp can't start the app: {error}.");

            ExitCode::FAILURE
        }
    }
}

/// Changes to a project's database.
#[derive(Parser, Debug)]
pub struct DatabaseCommand {
    #[command(subcommand)]
    pub command: DatabaseSubcommand,
}

#[derive(clap::Subcommand, Debug)]
pub enum DatabaseSubcommand {
    /// Build the project and apply its pending migrations.
    #[command(name = "update")]
    Update(DatabaseUpdateCommand),
    /// Open the database's own shell.
    #[command(name = "shell")]
    Shell(ShellCommand),
    /// Print the database's address for another program.
    #[command(name = "conn-uri")]
    ConnUri(ConnUriCommand),
    /// Move the databases to their newest major version, keeping the rows.
    #[command(name = "upgrade")]
    Upgrade(UpgradeCommand),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_is_the_address_php_http_listens_on() {
        assert_eq!(listen_address("http://127.0.0.1:18080").unwrap(), "127.0.0.1:18080");
        assert_eq!(listen_address("http://0.0.0.0:8080/").unwrap(), "0.0.0.0:8080");
        assert!(listen_address("http://a:1;http://b:2").is_err());
        assert!(listen_address("http://").is_err());
    }

    #[test]
    fn a_taken_port_gives_the_next_free_one() {
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let elsewhere = TcpListener::bind("0.0.0.0:0").unwrap();
        let other = elsewhere.local_addr().unwrap().port();

        assert!(free_port(port).unwrap() > port);
        assert!(free_port(other).unwrap() > other);
    }

    #[test]
    fn the_shell_wins_over_the_env_file() {
        let project = tempfile::tempdir().unwrap();
        std::fs::write(project.path().join(".env"), "PATH=from-the-file\nSHARP_UNSET_BY_ANY_SHELL=1\n").unwrap();

        assert_eq!(
            development_environment(project.path()).unwrap(),
            [("SHARP_UNSET_BY_ANY_SHELL".to_owned(), "1".to_owned())]
        );
    }

    #[test]
    fn an_env_file_gives_a_name_and_a_value_for_each_assignment() {
        let lines =
            ["# a comment", "", "GREETING=hi", "export QUOTED=\"two words\"", "SINGLE='x'", "9BAD=1", "no equals"];

        let read: Vec<_> = lines.iter().filter_map(|line| environment_line(line)).collect();

        assert_eq!(
            read,
            [
                ("GREETING".to_owned(), "hi".to_owned()),
                ("QUOTED".to_owned(), "two words".to_owned()),
                ("SINGLE".to_owned(), "x".to_owned()),
            ]
        );
    }
}

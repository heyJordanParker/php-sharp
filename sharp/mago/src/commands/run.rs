//! `sharp run` builds the project, then starts it with the install's programs: `app/Web.sharp` under `php-http`, or the
//! program file it is given under the engine, as `dotnet run` builds a project, then runs it. The app's environment
//! variables come from the project's `.env` in development, as the web frameworks that share the file read it, and a run
//! with `--no-build`, the production run, never reads it.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_database::process;
use mago_sharp_bridge::unit;

use crate::commands::build::BuildCommand;
#[cfg(feature = "native")]
use crate::commands::native;
use crate::commands::restore::Install;
use crate::config::CliOverrides;
use crate::config::Configuration;
use crate::config::Environment;
use crate::error::Error;

/// What `sharp run` prints when the project holds nothing to run and the command line names no program.
const NOTHING_TO_RUN: &str = "error: this project has no app/Web.sharp or app/Commands.sharp to run. Write one, or run a program: sharp run <file.sharp>";

/// What a project starts: its web front controller under `php-http`, or a program under the engine.
enum Program {
    Web,
    /// The web app's own executable, which a web app with pages is built into.
    #[cfg(feature = "native")]
    Server(PathBuf),
    /// A script file of the project that the install's engine runs as PHP's script.
    Script(String),
    File {
        file: String,
        arguments: Vec<String>,
    },
}

/// The app `sharp run` and `sharp watch` start: what runs, from which install, in which folder and with which
/// environment variables.
pub struct App {
    install: Install,
    root: PathBuf,
    directory: PathBuf,
    program: Program,
    listen: Option<String>,
    environment: Vec<(String, String)>,
}

impl App {
    /// The app of the project at `root` for `arguments`, the program file and its arguments or none for the project's
    /// own `app/Web.sharp` or `app/Commands.sharp`, served at `urls` when it is a web app. The error is what `sharp`
    /// prints before it exits 1.
    pub fn resolve(
        root: &Path,
        arguments: &[String],
        urls: Option<&str>,
        read_environment: bool,
    ) -> Result<Self, String> {
        let program = match arguments.split_first() {
            Some((file, rest)) => Program::File { file: file.clone(), arguments: rest.to_vec() },
            #[cfg(feature = "native")]
            None if native::has_pages(root) => Program::Server(native::project_executable(root)),
            None if root.join("app/Web.sharp").is_file() => Program::Web,
            None if root.join("app/Commands.sharp").is_file() => {
                Program::File { file: "app/Commands.sharp".to_owned(), arguments: Vec::new() }
            }
            None => return Err(NOTHING_TO_RUN.to_owned()),
        };
        let listen = urls.map(listen_address).transpose()?;
        let install = Install::find()?;
        let environment = if read_environment { read_environment_file(&root.join(".env"))? } else { Vec::new() };

        Ok(Self { install, root: root.to_path_buf(), directory: root.to_path_buf(), program, listen, environment })
    }

    fn script(install: Install, root: &Path, file: &str, environment: Vec<(String, String)>) -> Self {
        Self {
            install,
            root: root.to_path_buf(),
            directory: root.to_path_buf(),
            program: Program::Script(file.to_owned()),
            listen: None,
            environment,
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
        }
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
            #[cfg(feature = "native")]
            Program::Server(executable) => {
                let mut command = Command::new(executable);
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

/// The address `php-http` listens on for `--urls`, one URL as `http://127.0.0.1:8080`.
fn listen_address(urls: &str) -> Result<String, String> {
    let address = urls.strip_prefix("http://").or_else(|| urls.strip_prefix("https://")).unwrap_or(urls);
    let address = address.trim_end_matches('/');
    if address.is_empty() || address.contains([';', ',', '/']) {
        return Err(format!("error: --urls takes one URL, as http://127.0.0.1:8080, not {urls}."));
    }

    Ok(address.to_owned())
}

/// The `NAME=value` lines of the `.env` file at `path`, none when there is no file. A blank line and a line that begins
/// with `#` are skipped, and a value in matching quotes loses them.
fn read_environment_file(path: &Path) -> Result<Vec<(String, String)>, String> {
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
    /// The URL a web app listens on, as `http://127.0.0.1:8080`.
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
            _ => App::resolve(&root, &self.arguments, self.urls.as_deref(), !self.no_build),
        };
        let app = match resolved {
            Ok(app) => app,
            Err(message) => {
                eprintln!("{message}");

                return Ok(ExitCode::FAILURE);
            }
        };
        #[cfg(feature = "native")]
        if let Program::File { file, arguments } = &app.program {
            return native_run(&app, file, arguments, !self.no_build, configuration, color_choice);
        }
        if !self.no_build {
            #[cfg(feature = "native")]
            let writes_executable = matches!(app.program, Program::Server(_));
            #[cfg(not(feature = "native"))]
            let writes_executable = false;
            let build = BuildCommand { writes_executable, ..BuildCommand::default() };
            let outcome = build.execute(configuration, color_choice)?;
            if outcome.exit_code != ExitCode::SUCCESS {
                return Ok(outcome.exit_code);
            }
        }

        // The app takes the place of `sharp`, so a signal sent to `sharp`, as a container's stop sends it, reaches the app,
        // and the app's exit status is `sharp`'s.
        #[allow(clippy::disallowed_methods, reason = "exec starts no second process, so SPAWNING has nothing to hold")]
        let error = app.command().exec();
        eprintln!("error: sharp can't start the app: {error}.");

        Ok(ExitCode::FAILURE)
    }
}

/// Compiles the console program `file` natively, unless `build` is false, and runs that file in the app's folder with
/// `arguments`, which takes the place of `sharp` as the engine's host does. The project's own `app/Commands.sharp` is its
/// one executable under `bin/`, and another file is compiled into the project's `.sharp/native` folder.
#[cfg(feature = "native")]
fn native_run(
    app: &App,
    file: &str,
    arguments: &[String],
    build: bool,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let executable = match native_program(app, file, build, configuration, color_choice)? {
        Ok(executable) => executable,
        Err(code) => return Ok(code),
    };
    let mut command = Command::new(&executable);
    command.args(arguments).current_dir(&app.directory).envs(app.environment.iter().map(|(name, value)| (name, value)));
    // The program takes the place of `sharp`, so a signal sent to `sharp` reaches it, and its exit status is `sharp`'s.
    #[allow(clippy::disallowed_methods, reason = "exec starts no second process, so SPAWNING has nothing to hold")]
    let error = command.exec();
    eprintln!("error: sharp can't start the program: {error}.");

    Ok(ExitCode::FAILURE)
}

/// Compiles the program `file` of the app unless it is built already, and gives its place, or what `sharp` exits with.
#[cfg(feature = "native")]
fn native_program(
    app: &App,
    file: &str,
    build: bool,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<Result<PathBuf, ExitCode>, Error> {
    let project = file == "app/Commands.sharp" && native::is_console_project(&app.root);
    let stem = Path::new(file).file_stem().map_or_else(|| "program".into(), |stem| stem.to_string_lossy().into_owned());
    let executable =
        if project { native::project_executable(&app.root) } else { app.root.join(".sharp").join("native").join(stem) };
    if build && project {
        let outcome =
            BuildCommand { writes_executable: true, ..BuildCommand::default() }.execute(configuration, color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(Err(outcome.exit_code));
        }
    } else if build {
        // The build checks the project and keeps its analysis, which the compile below starts from.
        let mut outcome = BuildCommand { keeps_server: true, ..BuildCommand::default() }
            .execute(configuration.clone(), color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(Err(outcome.exit_code));
        }
        let server = outcome.carries.server.take().map(|kept| kept.0);
        let code = native::compile_into(
            &app.install,
            &app.root,
            &executable,
            Some(file),
            server,
            configuration,
            color_choice,
        )?;
        if code != ExitCode::SUCCESS {
            return Ok(Err(code));
        }
    }

    Ok(Ok(executable))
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
/// as `dotnet ef database update` takes its DbContext from the app's own host. With a migration's id it ends the schema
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
        run_generated(configuration, color_choice, DATABASE_UPDATE_FILE, &database_update_source(&options))
    }
}

/// Builds the project with one more class, `source`, which is written to `file` in the compiled folder for the build and
/// the run alone and removed after them, then runs that class as the app's program, and exits as it does.
pub fn run_generated(
    mut configuration: Configuration,
    color_choice: ColorChoice,
    file: &str,
    source: &str,
) -> Result<ExitCode, Error> {
    let root = configuration.source.workspace.clone();
    // The program reads what the app itself reads, as where its database is.
    let found = Install::find()
        .and_then(|install| Ok(App::script(install, &root, file, read_environment_file(&root.join(".env"))?)));
    let app = match found {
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
    // The engine draws no page that runs in the browser, so such an app's programs are its own executables.
    #[cfg(feature = "native")]
    if native::has_pages(&root) {
        let started = |program: PathBuf| {
            let mut command = Command::new(program);
            command.current_dir(&root).envs(app.environment.iter().map(|(name, value)| (name, value)));

            run_to_the_end(command)
        };
        // It runs once, so it is compiled soon rather than made fast.
        configuration.quick = true;
        let code = native_program(&app, file, true, configuration, color_choice)
            .map(|compiled| compiled.map_or_else(|code| code, started));
        remove_generated(&path);

        return code;
    }
    let outcome = BuildCommand::default().execute(configuration, color_choice);
    let code = match outcome {
        Ok(outcome) if outcome.exit_code == ExitCode::SUCCESS => run_to_the_end(app.command()),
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
fn run_to_the_end(mut program: Command) -> ExitCode {
    match process::spawn(&mut program).and_then(|mut child| child.wait()) {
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

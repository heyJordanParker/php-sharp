//! `sharp task` runs a task of `sharp.toml`'s `[tasks]` after the tasks it depends on, as `pixi run` does.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::num::NonZeroU32;
use std::path::Path;
use std::path::PathBuf;
use std::pin::pin;
use std::process::ExitCode;

use clap::Parser;
use deno_task_shell::KillSignal;
use deno_task_shell::SignalKind;
use globset::GlobBuilder;
use globset::GlobMatcher;
use sha2::Digest;
use sha2::Sha256;
use walkdir::WalkDir;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_database::project;
use mago_database::project::DependencyArgument;
use mago_database::project::Task;
use mago_database::project::TaskCommandLine;

use crate::commands::activity;
use crate::commands::activity::Count;
use crate::commands::activity::Counted;
use crate::commands::activity::processes::Started;
use crate::commands::run::development_environment;
use crate::commands::supply;
use crate::consts;

/// The folder of the `.sharp` folder that records what each task with inputs or outputs last ran on.
pub(crate) const RECORDS: &str = "tasks";

const CLEAN_ENVIRONMENT: [&str; 14] = [
    "DISPLAY",
    "LC_ALL",
    "LC_TIME",
    "LC_NUMERIC",
    "LC_MEASUREMENT",
    "SHELL",
    "USER",
    "USERNAME",
    "LOGNAME",
    "HOME",
    "HOSTNAME",
    "TMPDIR",
    "XPC_SERVICE_NAME",
    "XPC_FLAGS",
];

const SYSTEM_PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

#[derive(Parser, Debug)]
#[command(name = "task", about = "Run a task from sharp.toml, or list them")]
pub struct TaskCommand {
    /// The task and its arguments. With none, the tasks are listed.
    #[arg(value_name = "TASK", trailing_var_arg = true, allow_hyphen_values = true)]
    pub words: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Arguments {
    named: Vec<(String, String)>,
    extra: Vec<String>,
}

struct Step<'tasks> {
    name: &'tasks str,
    task: &'tasks Task,
    arguments: Arguments,
}

/// How a step of a task ended, and what it took.
struct Ran {
    code: u8,
    step: Option<activity::Step>,
}

struct Project<'folder> {
    root: &'folder Path,
    started_in: PathBuf,
    /// The variables `sharp` supplies, which each task gets.
    variables: &'folder [(String, String)],
    /// The folders of the programs of `[conda-dependencies]`, which each task finds first.
    programs: &'folder [PathBuf],
}

impl TaskCommand {
    pub fn execute(&self, root: &Path) -> ExitCode {
        match self.run(root) {
            Ok(code) => ExitCode::from(code),
            Err(message) => {
                eprintln!("error: {message}");

                ExitCode::FAILURE
            }
        }
    }

    fn run(&self, root: &Path) -> Result<u8, String> {
        let tasks = project::read_tasks(root)?;
        let Some((name, words)) = self.words.split_first() else {
            list(&tasks);

            return Ok(0);
        };
        let Some((name, task)) = tasks.get_key_value(name) else {
            let names = tasks.keys().map(String::as_str).collect::<Vec<_>>().join(", ");

            return Err(if names.is_empty() {
                format!("sharp.toml has no task `{name}`. It has no tasks.")
            } else {
                format!("sharp.toml has no task `{name}`. It has: {names}.")
            });
        };
        let started_in = std::env::current_dir().map_err(|error| error.to_string())?;
        // A task gets what the app gets: the variables `.env` sets and those `sharp` supplies.
        let mut variables = development_environment(root).map_err(without_prefix)?;
        let supplied = supply::servers(root, &variables).map_err(without_prefix)?;
        variables.extend(supplied.variables);
        let project = Project { root, started_in, variables: &variables, programs: &supplied.programs };
        let mut steps = Vec::new();
        order(&project, &tasks, name, task, from_command_line(name, task, words)?, &mut steps)?;
        let mut counted = Vec::new();
        let mut code = 0;
        for step in &steps {
            let ran = project.run(step)?;
            code = ran.code;
            if let Some(step) = ran.step {
                if step.ended
                    && let Some(limit) = step.limit
                {
                    eprintln!("error: {} was ended at its limit of {}.", step.name, activity::of_limit(limit));
                }
                counted.push(step);
            }
            if code != 0 {
                break;
            }
        }
        if let Some(table) = activity::table(name, &counted) {
            eprint!("{table}");
        }

        Ok(code)
    }
}

/// Runs each of the tasks `names` of the project at `root` before what needs them, with the `variables` `sharp`
/// supplies and the programs installed in `programs`. The error is what `sharp` prints before it exits 1.
pub(crate) fn run_first(
    root: &Path,
    names: &[&str],
    variables: &[(String, String)],
    programs: &[PathBuf],
) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    let failed = |message: String| format!("error: {message}");
    let tasks = project::read_tasks(root).map_err(failed)?;
    let project = Project { root, started_in: root.to_path_buf(), variables, programs };
    let mut steps = Vec::new();
    for name in names {
        let (name, task) =
            tasks.get_key_value(*name).ok_or_else(|| failed(format!("sharp.toml has no task `{name}`.")))?;
        let arguments = from_command_line(name, task, &[]).map_err(failed)?;
        order(&project, &tasks, name, task, arguments, &mut steps).map_err(failed)?;
    }
    for step in &steps {
        if project.run(step).map_err(failed)?.code != 0 {
            return Err(failed(format!("the task `{}` failed.", step.name)));
        }
    }

    Ok(())
}

/// The `PATH` of this process with `first` before it.
pub(crate) fn path_with(first: &[PathBuf]) -> Result<String, String> {
    let inherited = std::env::var_os("PATH").unwrap_or_else(|| SYSTEM_PATH.into());
    let folders = first.iter().cloned().chain(std::env::split_paths(&inherited));
    let path = std::env::join_paths(folders).map_err(|error| format!("error: PATH can't be set: {error}."))?;

    Ok(path.to_string_lossy().into_owned())
}

/// `message` as [`TaskCommand::run`] gives one, without the `error: ` it prints itself.
fn without_prefix(message: String) -> String {
    message.strip_prefix("error: ").map(str::to_owned).unwrap_or(message)
}

/// Runs `line` as a task's command runs, with `environment` in `folder`, and gives its exit code. The error continues
/// "the command".
fn shell(line: &str, environment: BTreeMap<OsString, OsString>, folder: PathBuf) -> Result<u8, String> {
    let script = deno_task_shell::parser::parse(line.trim()).map_err(|error| format!("can't be parsed: {error}"))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("has no shell: {error}."))?;
    let code = tokio::task::LocalSet::new().block_on(
        &runtime,
        deno_task_shell::execute(
            script,
            environment.into_iter().collect(),
            folder,
            Default::default(),
            Default::default(),
        ),
    );

    Ok(u8::try_from(code).unwrap_or(1))
}

/// Runs the command line of a service, with this process's variables and in its folder.
pub(crate) fn run_line(line: &str) -> ExitCode {
    let ran = std::env::current_dir()
        .map_err(|error| format!("has no folder: {error}."))
        .and_then(|folder| shell(line, std::env::vars_os().collect(), folder));
    match ran {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("error: the command `{line}` {error}");

            ExitCode::FAILURE
        }
    }
}

fn list(tasks: &BTreeMap<String, Task>) {
    let shown: Vec<_> = tasks.iter().filter(|(name, _)| !name.starts_with('_')).collect();
    if shown.is_empty() {
        println!("sharp.toml has no tasks.");

        return;
    }
    let width = shown.iter().map(|(name, _)| name.chars().count()).max().unwrap_or_default() + 3;
    for (name, task) in shown {
        let mut about: Vec<String> = task.args.iter().map(|argument| format!("[{}]", argument.name)).collect();
        about.extend(task.description.clone());
        println!("{}", format!("{name:width$}{}", about.join(" ")).trim_end());
    }
}

fn from_command_line(name: &str, task: &Task, words: &[String]) -> Result<Arguments, String> {
    if task.args.is_empty() {
        let extra = words.strip_prefix(&["--".to_owned()]).unwrap_or(words);

        return Ok(Arguments { named: Vec::new(), extra: extra.to_vec() });
    }
    let separator = words.iter().position(|word| word == "--");
    let (before, after) = words.split_at(separator.unwrap_or(words.len()));
    let (given, rest) = before.split_at(task.args.len().min(before.len()));
    let mut arguments = bind(name, task, given.iter().map(|word| (None, word.clone())).collect())?;
    arguments.extra = rest.iter().chain(after.iter().skip(1)).cloned().collect();

    Ok(arguments)
}

fn bind(name: &str, task: &Task, given: Vec<(Option<String>, String)>) -> Result<Arguments, String> {
    for (key, _) in &given {
        if let Some(key) = key
            && !task.args.iter().any(|argument| &argument.name == key)
        {
            return Err(format!("`{name}` has no argument `{key}`."));
        }
    }
    let mut named = Vec::new();
    for (position, argument) in task.args.iter().enumerate() {
        let value = given
            .iter()
            .find(|(key, _)| key.as_ref() == Some(&argument.name))
            .or_else(|| given.get(position).filter(|(key, _)| key.is_none()))
            .map(|(_, value)| value.clone())
            .or_else(|| argument.default.clone())
            .ok_or_else(|| format!("`{name}` needs its argument `{}`.", argument.name))?;
        if let Some(choices) = &argument.choices
            && !choices.contains(&value)
        {
            let allowed = match choices.split_last() {
                Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
                _ => choices.join(""),
            };

            return Err(format!("`{name}` takes {allowed} for `{}`, not `{value}`.", argument.name));
        }
        named.push((argument.name.clone(), value));
    }

    Ok(Arguments { named, extra: Vec::new() })
}

fn order<'tasks>(
    project: &Project<'_>,
    tasks: &'tasks BTreeMap<String, Task>,
    name: &'tasks str,
    task: &'tasks Task,
    arguments: Arguments,
    steps: &mut Vec<Step<'tasks>>,
) -> Result<(), String> {
    if steps.iter().any(|step| step.name == name && step.arguments == arguments) {
        return Ok(());
    }
    for dependency in &task.depends_on {
        let Some((needed, needed_task)) = tasks.get_key_value(&dependency.task) else {
            return Err(format!("sharp.toml has no task `{}`.", dependency.task));
        };
        let mut given = Vec::new();
        for argument in &dependency.args {
            let (key, value) = match argument {
                DependencyArgument::Positional(value) => (None, value),
                DependencyArgument::Named(key, value) => (Some(key.clone()), value),
            };
            given.push((key, project.render(name, value, &arguments)?));
        }
        let needed_arguments = if needed_task.args.is_empty() {
            Arguments { named: Vec::new(), extra: given.into_iter().map(|(_, value)| value).collect() }
        } else {
            bind(needed, needed_task, given)?
        };
        order(project, tasks, needed, needed_task, needed_arguments, steps)?;
    }
    steps.push(Step { name, task, arguments });

    Ok(())
}

impl Project<'_> {
    fn render(&self, name: &str, template: &str, arguments: &Arguments) -> Result<String, String> {
        let mut context: BTreeMap<&str, minijinja::Value> =
            arguments.named.iter().map(|(key, value)| (key.as_str(), minijinja::Value::from(value.as_str()))).collect();
        context.insert(
            "sharp",
            minijinja::Value::from_serialize(BTreeMap::from([
                ("version", consts::VERSION.to_owned()),
                ("manifest_path", self.root.join(project::FILE).display().to_string()),
                ("init_cwd", self.started_in.display().to_string()),
                ("platform", platform()),
            ])),
        );
        let mut environment = minijinja::Environment::new();
        environment.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);

        environment
            .render_str(template, context)
            .map_err(|error| format!("`{name}` can't render `{template}`: {error}."))
    }

    fn command_line(&self, step: &Step<'_>) -> Result<Option<String>, String> {
        let mut line = match &step.task.command {
            None => return Ok(None),
            Some(TaskCommandLine::Line(line)) => self.render(step.name, line, &step.arguments)?,
            Some(TaskCommandLine::Words(words)) => {
                let mut rendered = Vec::new();
                for word in words {
                    rendered.push(quote(&self.render(step.name, word, &step.arguments)?));
                }
                rendered.join(" ")
            }
        };
        for word in &step.arguments.extra {
            line.push_str(&format!(" '{}'", word.replace('\'', r#"'"'"'"#)));
        }

        Ok(Some(line))
    }

    fn run(&self, step: &Step<'_>) -> Result<Ran, String> {
        let Some(line) = self.command_line(step)? else {
            return Ok(Ran { code: 0, step: None });
        };
        let record = self.record(step);
        if let Some(record) = &record
            && let Some(current) = self.fingerprint(step, &line)?
            && std::fs::read_to_string(record).is_ok_and(|recorded| recorded == current)
        {
            eprintln!("{}: up to date", step.name);

            return Ok(Ran { code: 0, step: None });
        }
        eprintln!("{}: {line}", step.name);
        let (code, counted, ended) = self.shell(step, &line)?;
        if code == 0
            && let Some(record) = &record
            && let Some(current) = self.fingerprint(step, &line)?
        {
            record
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(record, current))
                .map_err(|error| format!("sharp can't write {}: {error}.", record.display()))?;
        }
        let cores = step.task.cores.unwrap_or(NonZeroU32::MIN);
        let limit = step.task.limit;

        Ok(Ran { code, step: Some(activity::Step { name: step.name.to_owned(), cores, counted, limit, ended }) })
    }

    /// Runs `line`, and gives its exit code, what it took, and whether it was ended at the task's limit.
    fn shell(&self, step: &Step<'_>, line: &str) -> Result<(u8, Counted, bool), String> {
        let script = deno_task_shell::parser::parse(line.trim())
            .map_err(|error| format!("`{}`'s command can't be parsed: {error}", step.name))?;
        let folder = step.task.cwd.as_ref().map_or_else(|| self.root.to_path_buf(), |cwd| self.root.join(cwd));
        if !folder.is_dir() {
            return Err(format!("`{}`'s folder `{}` is no folder.", step.name, folder.display()));
        }
        let environment = self.environment(step)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("sharp can't start the task's shell: {error}."))?;
        let kill = KillSignal::default();
        let clock = SystemClock;
        let ran = tokio::task::LocalSet::new().block_on(&runtime, async {
            let mut started = Started::new();
            let mut count = Count::new(step.task.cores.unwrap_or(NonZeroU32::MIN), clock.now());
            let mut shell = pin!(deno_task_shell::execute(
                script,
                environment.into_iter().collect(),
                folder,
                Default::default(),
                kill.clone(),
            ));
            let mut ended = false;
            let mut looks = 0;
            let code = loop {
                looks += 1;
                if let Ok(code) = tokio::time::timeout(activity::pause(looks), &mut shell).await {
                    break code;
                }
                count.look(clock.now(), started.look());
                if !ended && step.task.limit.is_some_and(|limit| count.counted().time() >= limit) {
                    ended = true;
                    started.end();
                    kill.send(SignalKind::SIGKILL);
                }
            };

            (u8::try_from(code).unwrap_or(1), count.finish(clock.now(), started.worked()), ended)
        });
        let (code, counted, ended) = ran;

        Ok((if ended { 1 } else { code }, counted, ended))
    }

    fn environment(&self, step: &Step<'_>) -> Result<BTreeMap<OsString, OsString>, String> {
        let mut variables: BTreeMap<OsString, OsString> = std::env::vars_os()
            .filter(|(name, _)| {
                !step.task.clean_env || name.to_str().is_some_and(|name| CLEAN_ENVIRONMENT.contains(&name))
            })
            .collect();
        let executable = std::env::current_exe()
            .and_then(std::fs::canonicalize)
            .map_err(|error| format!("sharp can't find its own path: {error}."))?;
        let inherited = variables.get(&OsString::from("PATH")).cloned().unwrap_or_else(|| SYSTEM_PATH.into());
        for (name, value) in self.variables {
            variables.insert(name.into(), value.into());
        }
        let programs = self
            .programs
            .iter()
            .cloned()
            .chain(executable.parent().map(Path::to_path_buf))
            .chain([self.root.join("vendor/bin")])
            .chain(std::env::split_paths(&inherited));
        let path = std::env::join_paths(programs).map_err(|error| format!("PATH can't be set: {error}."))?;
        variables.insert("PATH".into(), path);
        // Lets a database server that keeps its times only once switched on be switched on.
        variables.insert("SHARP_STARTED".into(), "1".into());
        for (name, value) in &step.task.env {
            variables.insert(name.into(), self.render(step.name, value, &step.arguments)?.into());
        }

        Ok(variables)
    }

    fn record(&self, step: &Step<'_>) -> Option<PathBuf> {
        if step.task.inputs.is_empty() && step.task.outputs.is_empty() {
            return None;
        }
        let mut hasher = Sha256::new();
        for (name, value) in &step.arguments.named {
            add(&mut hasher, name.as_bytes());
            add(&mut hasher, value.as_bytes());
        }
        for word in &step.arguments.extra {
            add(&mut hasher, word.as_bytes());
        }
        let name = format!("{}-{}", step.name.replace('/', "-"), hex(hasher, 8));

        Some(self.root.join(".sharp").join(RECORDS).join(name))
    }

    fn fingerprint(&self, step: &Step<'_>, line: &str) -> Result<Option<String>, String> {
        let mut hasher = Sha256::new();
        add(&mut hasher, line.as_bytes());
        add(&mut hasher, consts::VERSION.as_bytes());
        let locks = ["composer.lock", "sharp.lock"].map(|lock| self.root.join(lock));
        for read in locks.into_iter().chain(mago_database::workspace::files_read(self.root)) {
            add(&mut hasher, &std::fs::read(read).unwrap_or_default());
        }
        for patterns in [&step.task.inputs, &step.task.outputs] {
            if patterns.is_empty() {
                continue;
            }
            let files = self.files(step, patterns)?;
            if files.is_empty() {
                return Ok(None);
            }
            for file in files {
                let contents = std::fs::read(self.root.join(&file))
                    .map_err(|error| format!("sharp can't read {}: {error}.", file.display()))?;
                add(&mut hasher, file.as_os_str().as_encoded_bytes());
                add(&mut hasher, &contents);
            }
        }

        Ok(Some(hex(hasher, 32)))
    }

    fn files(&self, step: &Step<'_>, patterns: &[String]) -> Result<BTreeSet<PathBuf>, String> {
        let mut files = BTreeSet::new();
        let mut excluded: Vec<GlobMatcher> = Vec::new();
        for pattern in patterns {
            let rendered = self.render(step.name, pattern, &step.arguments)?;
            let (negated, glob) = rendered.strip_prefix('!').map_or((false, rendered.as_str()), |glob| (true, glob));
            let matcher = GlobBuilder::new(glob)
                .literal_separator(true)
                .build()
                .map_err(|error| format!("`{}`'s pattern `{glob}` is no glob: {error}.", step.name))?
                .compile_matcher();
            if negated {
                excluded.push(matcher);
                continue;
            }
            let fixed: PathBuf = Path::new(glob)
                .components()
                .take_while(|part| !part.as_os_str().to_string_lossy().contains(['*', '?', '[', '{']))
                .collect();
            for entry in WalkDir::new(self.root.join(fixed)).into_iter().filter_map(Result::ok) {
                if entry.file_type().is_file()
                    && let Ok(relative) = entry.path().strip_prefix(self.root)
                    && matcher.is_match(relative)
                {
                    files.insert(relative.to_path_buf());
                }
            }
        }
        files.retain(|file| !excluded.iter().any(|matcher| matcher.is_match(file)));

        Ok(files)
    }
}

pub(crate) fn quote(word: &str) -> String {
    if word.is_empty() {
        return "\"\"".to_owned();
    }
    if !word.contains(['\t', '\r', '\n', ' ', '[', ']']) {
        return word.to_owned();
    }

    format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\""))
}

fn platform() -> String {
    let system = if cfg!(target_os = "macos") { "osx" } else { std::env::consts::OS };
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "64",
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        architecture => architecture,
    };

    format!("{system}-{architecture}")
}

fn add(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update(bytes.len().to_le_bytes());
    hasher.update(bytes);
}

fn hex(hasher: Sha256, bytes: usize) -> String {
    hasher.finalize().iter().take(bytes).map(|byte| format!("{byte:02x}")).collect()
}

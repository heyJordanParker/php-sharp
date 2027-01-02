//! `sharp task` runs a task of `sharp.toml`'s `[tasks]` after the tasks it depends on, as `pixi run` does. Tasks that
//! don't depend on each other run at once, each in a `sharp task` of its own, so what each one worked is counted apart.
//! `--watch` runs the task again after each change to what it reads.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::num::NonZeroU32;
use std::num::NonZeroUsize;
use std::path::Path;
use std::path::PathBuf;
use std::pin::pin;
use std::process::Command;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use clap::Parser;
use deno_task_shell::KillSignal;
use deno_task_shell::SignalKind;
use globset::GlobBuilder;
use globset::GlobMatcher;
use notify::EventKind;
use notify::RecursiveMode;
use sha2::Digest;
use sha2::Sha256;
use walkdir::WalkDir;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_database::project;
use mago_database::project::DependencyArgument;
use mago_database::project::Task;
use mago_database::project::TaskCommandLine;
use mago_database::watcher::start_watcher;
use mago_extension_api::ForegroundProcess;

use crate::commands::activity;
use crate::commands::activity::Count;
use crate::commands::activity::Counted;
use crate::commands::activity::processes::Started;
use crate::commands::run::development_environment;
use crate::commands::run::read_environment_file;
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

/// How long no change must come after one before the task runs again, so one save starts one run.
const SETTLE: Duration = Duration::from_millis(30);

const SYSTEM_PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

#[derive(Parser, Debug)]
#[command(name = "task", about = "Run a task from sharp.toml, or list them")]
pub struct TaskCommand {
    /// The project of the workspace to run the task in, by its name.
    #[arg(long, short = 'p', value_name = "PROJECT")]
    pub project: Option<String>,

    /// Run the task again each time a file its `inputs` match changes.
    #[arg(long)]
    pub watch: bool,

    /// Runs one task of the plan, for the `sharp task` that runs several at once.
    #[arg(long, hide = true, requires = "result")]
    pub step: Option<usize>,

    /// The folder the user started `sharp task` in, for a `sharp task` that another one runs.
    #[arg(long, hide = true, value_name = "DIRECTORY")]
    pub from: Option<PathBuf>,

    /// Where `--step` writes what its task took.
    #[arg(long, hide = true, value_name = "FILE")]
    pub result: Option<PathBuf>,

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
    /// The steps that end before this one starts, by their places in the plan.
    after: Vec<usize>,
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
        let started_in = match &self.from {
            Some(from) => from.clone(),
            None => std::env::current_dir().map_err(|error| error.to_string())?,
        };
        // A watched task is run by a `sharp task` of its own, which is given what it needs then.
        if self.watch {
            return self.watch(&Project { root, started_in, variables: &[], programs: &[] });
        }
        // A task gets what the app gets: the variables `.env` sets and those `sharp` supplies.
        let mut variables = development_environment(root).map_err(without_prefix)?;
        let supplied = supply::servers(root, &variables).map_err(without_prefix)?;
        variables.extend(supplied.variables);
        let project = Project { root, started_in, variables: &variables, programs: &supplied.programs };
        let steps = plan(&project, &tasks, name, words)?;
        if let Some(at) = self.step {
            return self.run_step(&project, &steps, at);
        }
        let (code, counted, longest) = if one_after_another(&steps) {
            let (code, counted) = one_by_one(&project, &steps)?;

            (code, counted, None)
        } else {
            let (code, counted, longest) = self.at_once(&project, &steps)?;

            (code, counted, Some(longest))
        };
        if let Some(table) = activity::table(name, &counted, longest) {
            eprint!("{table}");
        }

        Ok(code)
    }

    /// Runs the task at `at` alone, and writes what it took where `--result` says.
    fn run_step(&self, project: &Project<'_>, steps: &[Step<'_>], at: usize) -> Result<u8, String> {
        let step = steps.get(at).ok_or_else(|| "sharp.toml's tasks changed while they ran.".to_owned())?;
        let ran = project.run(step)?;
        if let (Some(step), Some(result)) = (ran.step, &self.result) {
            let Counted { all_cores, slowest_core, waits } = step.counted;
            let text = format!(
                "{} {} {} {}",
                all_cores.as_nanos(),
                slowest_core.as_nanos(),
                waits.as_nanos(),
                u8::from(step.ended)
            );
            std::fs::write(result, text)
                .map_err(|error| format!("sharp can't write {}: {error}.", result.display()))?;
        }

        Ok(ran.code)
    }

    /// Runs each task once every task it depends on ended, as many at once as the computer has cores. After one fails
    /// no other starts.
    fn at_once(&self, project: &Project<'_>, steps: &[Step<'_>]) -> Result<(u8, Vec<activity::Step>, Counted), String> {
        let most = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        let results = tempfile::tempdir().map_err(|error| format!("sharp can't make a folder: {error}."))?;
        let mut started = vec![false; steps.len()];
        let mut done = vec![false; steps.len()];
        let mut took: Vec<Option<activity::Step>> = steps.iter().map(|_| None).collect();
        let mut code = 0;
        let (sender, ended) = mpsc::channel();
        std::thread::scope(|scope| {
            let mut running = 0;
            loop {
                for (at, step) in steps.iter().enumerate() {
                    if code != 0 || started[at] || !step.after.iter().all(|before| done[*before]) {
                        continue;
                    }
                    if step.task.command.is_none() {
                        started[at] = true;
                        done[at] = true;
                        continue;
                    }
                    if running == most {
                        break;
                    }
                    let mut command = project.sharp_task(&[
                        OsString::from("--step"),
                        at.to_string().into(),
                        "--result".into(),
                        results.path().join(at.to_string()).into(),
                    ])?;
                    command.args(&self.words);
                    let mut child = ForegroundProcess::spawn(&mut command)
                        .map_err(|error| format!("sharp can't start `{}`: {error}.", step.name))?;
                    let sender = sender.clone();
                    scope.spawn(move || sender.send((at, child.wait())));
                    started[at] = true;
                    running += 1;
                }
                if running == 0 {
                    return Ok::<_, String>(());
                }
                let Ok((at, status)) = ended.recv() else {
                    return Ok(());
                };
                running -= 1;
                done[at] = true;
                let status = status.map_err(|error| format!("sharp can't wait for a task: {error}."))?;
                if !status.success() && code == 0 {
                    code = status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1);
                }
                let step = &steps[at];
                if let Some(counted) = read_result(&results.path().join(at.to_string())) {
                    let (counted, ended) = counted;
                    let cores = step.task.cores.unwrap_or(NonZeroU32::MIN);
                    let limit = step.task.limit;
                    let name = step.name.to_owned();
                    report_limit(&name, limit, ended);
                    took[at] = Some(activity::Step { name, cores, counted, limit, ended });
                }
            }
        })?;

        let longest = longest_chain(steps, &took);

        Ok((code, took.into_iter().flatten().collect(), longest))
    }

    /// Runs the task, then again after each change to a file that it or a task it depends on reads, until `sharp` is
    /// stopped. A run still going is ended first.
    fn watch(&self, project: &Project<'_>) -> Result<u8, String> {
        let Some((name, words)) = self.words.split_first() else {
            return Err("`--watch` takes a task.".to_owned());
        };
        loop {
            let tasks = project::read_tasks(project.root)?;
            let steps = plan(project, &tasks, name, words)?;
            let watched = project.watched(&steps)?;
            if watched.read.is_empty() {
                return Err(format!(
                    "`{name}` and what it depends on name no `inputs`, so `--watch` has nothing to watch."
                ));
            }
            let (sender, events) = mpsc::channel();
            let folders = watched.folders.clone();
            let _watcher = start_watcher(
                move |event| {
                    let _ = sender.send(event);
                },
                &[(project.root.to_path_buf(), RecursiveMode::Recursive)],
                move |path: &Path, folder: bool| {
                    !folder || folders.iter().any(|read| read.starts_with(path) || path.starts_with(read))
                },
            )
            .map_err(|error| format!("sharp can't watch the project: {error}."))?;
            let mut command = project.sharp_task(&[])?;
            command.args(&self.words);
            let running = ForegroundProcess::spawn(&mut command)
                .map_err(|error| format!("sharp can't start `{name}`: {error}."))?;
            let changed = loop {
                let event = events.recv().map_err(|_| "sharp's watch of the project stopped.".to_owned())?;
                let Ok(event) = event else {
                    continue;
                };
                if let Some(changed) = watched.reads(project.root, &event) {
                    break changed;
                }
            };
            while events.recv_timeout(SETTLE).is_ok() {}
            // The task's programs first, which would outlive it.
            Started::new().end();
            drop(running);
            eprintln!("{} changed.", changed.display());
        }
    }
}

/// The tasks to run for `name` with the words after it, each after the ones it depends on.
fn plan<'tasks>(
    project: &Project<'_>,
    tasks: &'tasks BTreeMap<String, Task>,
    name: &str,
    words: &[String],
) -> Result<Vec<Step<'tasks>>, String> {
    let Some((name, task)) = tasks.get_key_value(name) else {
        let names = tasks.keys().map(String::as_str).collect::<Vec<_>>().join(", ");

        return Err(if names.is_empty() {
            format!("sharp.toml has no task `{name}`. It has no tasks.")
        } else {
            format!("sharp.toml has no task `{name}`. It has: {names}.")
        });
    };
    let mut steps = Vec::new();
    order(project, tasks, name, task, from_command_line(name, task, words)?, &mut steps)?;

    Ok(steps)
}

/// Whether each task with a command depends on the one before it, so none can run beside another.
fn one_after_another(steps: &[Step<'_>]) -> bool {
    // The tasks each one comes after, through every task between them.
    let mut before: Vec<BTreeSet<usize>> = Vec::new();
    for step in steps {
        let mut all = BTreeSet::new();
        for at in &step.after {
            all.insert(*at);
            all.extend(before.get(*at).into_iter().flatten().copied());
        }
        before.push(all);
    }
    let commands: Vec<usize> = (0..steps.len()).filter(|at| steps[*at].task.command.is_some()).collect();

    commands.windows(2).all(|pair| before[pair[1]].contains(&pair[0]))
}

fn one_by_one(project: &Project<'_>, steps: &[Step<'_>]) -> Result<(u8, Vec<activity::Step>), String> {
    let mut counted = Vec::new();
    let mut code = 0;
    for step in steps {
        let ran = project.run(step)?;
        code = ran.code;
        if let Some(step) = ran.step {
            report_limit(&step.name, step.limit, step.ended);
            counted.push(step);
        }
        if code != 0 {
            break;
        }
    }

    Ok((code, counted))
}

/// What the chain of steps that took the longest took, each step of it waiting for the one before.
fn longest_chain(steps: &[Step<'_>], took: &[Option<activity::Step>]) -> Counted {
    let mut chains: Vec<Counted> = Vec::new();
    for (step, took) in steps.iter().zip(took) {
        let mut chain = step
            .after
            .iter()
            .filter_map(|before| chains.get(*before).copied())
            .max_by_key(Counted::time)
            .unwrap_or_default();
        if let Some(took) = took {
            chain.all_cores += took.counted.all_cores;
            chain.slowest_core += took.counted.slowest_core;
            chain.waits += took.counted.waits;
        }
        chains.push(chain);
    }

    chains.into_iter().max_by_key(Counted::time).unwrap_or_default()
}

fn report_limit(name: &str, limit: Option<Duration>, ended: bool) {
    if ended && let Some(limit) = limit {
        eprintln!("error: {name} was ended at its limit of {}.", activity::of_limit(limit));
    }
}

/// What the `sharp task` that ran one step wrote of it.
fn read_result(file: &Path) -> Option<(Counted, bool)> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut numbers = text.split(' ').map(|number| number.parse::<u64>().ok());
    let mut time = || numbers.next().flatten().map(Duration::from_nanos);
    let counted = Counted { all_cores: time()?, slowest_core: time()?, waits: time()? };

    Some((counted, numbers.next().flatten() == Some(1)))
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
) -> Result<usize, String> {
    if let Some(at) = steps.iter().position(|step| step.name == name && step.arguments == arguments) {
        return Ok(at);
    }
    let mut after = Vec::new();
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
        after.push(order(project, tasks, needed, needed_task, needed_arguments, steps)?);
    }
    steps.push(Step { name, task, arguments, after });

    Ok(steps.len() - 1)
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
        // Taken before the command runs, so a file changed while it runs is not recorded as read.
        let read = match record {
            Some(_) => self.read_fingerprint(step, &line)?,
            None => None,
        };
        if let (Some(record), Some(read)) = (&record, &read)
            && let Some(written) = self.fingerprint(step, Sha256::new(), &step.task.outputs)?
            && std::fs::read_to_string(record).is_ok_and(|recorded| recorded == format!("{read} {written}"))
        {
            eprintln!("{}: up to date", step.name);

            return Ok(Ran { code: 0, step: None });
        }
        eprintln!("{}: {line}", step.name);
        let (code, counted, ended) = self.shell(step, &line)?;
        if code == 0
            && let (Some(record), Some(read)) = (&record, &read)
            && let Some(written) = self.fingerprint(step, Sha256::new(), &step.task.outputs)?
        {
            record
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(record, format!("{read} {written}")))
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
        if let Some(file) = self.environment_file(step)? {
            if !file.is_file() {
                return Err(format!("`{}`'s `env-file` {} is no file.", step.name, file.display()));
            }
            variables
                .extend(read_environment_file(&file)?.into_iter().map(|(name, value)| (name.into(), value.into())));
        }
        for (name, value) in &step.task.env {
            variables.insert(name.into(), self.render(step.name, value, &step.arguments)?.into());
        }

        Ok(variables)
    }

    fn environment_file(&self, step: &Step<'_>) -> Result<Option<PathBuf>, String> {
        step.task
            .env_file
            .as_ref()
            .map(|file| Ok(self.root.join(self.render(step.name, file, &step.arguments)?)))
            .transpose()
    }

    /// `sharp task` for this project, with `options` before the task's words.
    fn sharp_task(&self, options: &[OsString]) -> Result<Command, String> {
        let sharp = std::env::current_exe().map_err(|error| format!("sharp can't find its own path: {error}."))?;
        let mut command = Command::new(sharp);
        command.arg("task").arg("--from").arg(&self.started_in).args(options).current_dir(self.root);

        Ok(command)
    }

    /// What `--watch` watches for `steps`: what each one's `inputs` match, and the settings' files.
    fn watched(&self, steps: &[Step<'_>]) -> Result<Watched, String> {
        let mut watched = Watched {
            read: Vec::new(),
            written: Vec::new(),
            settings: mago_database::workspace::files_read(self.root),
            folders: BTreeSet::new(),
        };
        // The watcher's walk names each folder by its real path.
        let real = |folder: &Path| folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        let root = real(self.root);
        for step in steps {
            if !step.task.inputs.is_empty() {
                let patterns = self.patterns(step, &step.task.inputs)?;
                watched.folders.extend(patterns.fixed.iter().map(|fixed| root.join(fixed)));
                watched.read.push(patterns);
            }
            watched.written.push(self.patterns(step, &step.task.outputs)?);
        }
        watched.folders.extend(watched.settings.iter().filter_map(|file| file.parent().map(real)));

        Ok(watched)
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

    /// What the step's command reads: its line, this release, the project's settings and its `inputs`.
    fn read_fingerprint(&self, step: &Step<'_>, line: &str) -> Result<Option<String>, String> {
        let mut hasher = Sha256::new();
        add(&mut hasher, line.as_bytes());
        add(&mut hasher, consts::VERSION.as_bytes());
        let locks = ["composer.lock", "sharp.lock"].map(|lock| self.root.join(lock));
        let files = locks.into_iter().chain(self.environment_file(step)?);
        for read in files.chain(mago_database::workspace::files_read(self.root)) {
            add(&mut hasher, &std::fs::read(read).unwrap_or_default());
        }

        self.fingerprint(step, hasher, &step.task.inputs)
    }

    /// `hasher` with each file `patterns` match, and nothing when they match none.
    fn fingerprint(&self, step: &Step<'_>, mut hasher: Sha256, patterns: &[String]) -> Result<Option<String>, String> {
        if !patterns.is_empty() {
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

    /// The globs of `patterns`, rendered, those after `!` apart.
    fn patterns(&self, step: &Step<'_>, patterns: &[String]) -> Result<Patterns, String> {
        let mut read = Patterns { included: Vec::new(), excluded: Vec::new(), fixed: Vec::new() };
        for pattern in patterns {
            let rendered = self.render(step.name, pattern, &step.arguments)?;
            let (negated, glob) = rendered.strip_prefix('!').map_or((false, rendered.as_str()), |glob| (true, glob));
            let matcher = GlobBuilder::new(glob)
                .literal_separator(true)
                .build()
                .map_err(|error| format!("`{}`'s pattern `{glob}` is no glob: {error}.", step.name))?
                .compile_matcher();
            if negated {
                read.excluded.push(matcher);
                continue;
            }
            let fixed = Path::new(glob)
                .components()
                .take_while(|part| !part.as_os_str().to_string_lossy().contains(['*', '?', '[', '{']))
                .collect();
            read.included.push(matcher);
            read.fixed.push(fixed);
        }

        Ok(read)
    }

    fn files(&self, step: &Step<'_>, patterns: &[String]) -> Result<BTreeSet<PathBuf>, String> {
        let patterns = self.patterns(step, patterns)?;
        let mut files = BTreeSet::new();
        for (matcher, fixed) in patterns.included.iter().zip(&patterns.fixed) {
            for entry in WalkDir::new(self.root.join(fixed)).into_iter().filter_map(Result::ok) {
                if entry.file_type().is_file()
                    && let Ok(relative) = entry.path().strip_prefix(self.root)
                    && matcher.is_match(relative)
                {
                    files.insert(relative.to_path_buf());
                }
            }
        }
        files.retain(|file| !patterns.excluded.iter().any(|matcher| matcher.is_match(file)));

        Ok(files)
    }
}

/// A list of globs from the project's folder.
struct Patterns {
    included: Vec<GlobMatcher>,
    excluded: Vec<GlobMatcher>,
    /// The folder or file each included glob starts at, before its first wildcard.
    fixed: Vec<PathBuf>,
}

impl Patterns {
    fn matches(&self, path: &Path) -> bool {
        self.included.iter().any(|matcher| matcher.is_match(path))
            && !self.excluded.iter().any(|matcher| matcher.is_match(path))
    }
}

/// What a change must touch to run a watched task again.
struct Watched {
    read: Vec<Patterns>,
    /// What the tasks write, so a run doesn't start the next one.
    written: Vec<Patterns>,
    settings: Vec<PathBuf>,
    /// The folders that can hold such a file.
    folders: BTreeSet<PathBuf>,
}

impl Watched {
    /// What `event` changed of what the tasks read, from the project's folder `root`. A watcher that dropped events
    /// asks for a rescan of a folder, which may hold any change, so it runs the task again.
    fn reads(&self, root: &Path, event: &notify::Event) -> Option<PathBuf> {
        if event.need_rescan() {
            return Some(event.paths.first().map_or_else(|| root.to_path_buf(), Clone::clone));
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return None;
        }

        event.paths.iter().find_map(|path| self.changed(root, path))
    }

    /// `path` from the project's folder `root`, when a change to it runs the task again.
    fn changed(&self, root: &Path, path: &Path) -> Option<PathBuf> {
        if self.settings.iter().any(|file| file == path) {
            return Some(path.strip_prefix(root).unwrap_or(path).to_path_buf());
        }
        let real = root.canonicalize().ok()?;
        let relative = path.strip_prefix(root).or_else(|_| path.strip_prefix(real)).ok()?;
        let read = self.read.iter().any(|patterns| patterns.matches(relative));

        (read && !self.written.iter().any(|patterns| patterns.matches(relative))).then(|| relative.to_path_buf())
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

#[cfg(test)]
mod tests {
    use notify::event::Flag;

    use super::*;

    #[test]
    fn a_watcher_that_dropped_events_runs_the_task_again() {
        let watched = Watched { read: Vec::new(), written: Vec::new(), settings: Vec::new(), folders: BTreeSet::new() };
        let root = Path::new("/project");
        let rescan = notify::Event::new(EventKind::Other).set_flag(Flag::Rescan).add_path(root.to_path_buf());

        assert_eq!(watched.reads(root, &rescan), Some(root.to_path_buf()));
    }

    #[cfg(unix)]
    #[test]
    fn a_project_behind_a_link_watches_its_folders_at_their_real_paths() {
        let directory = tempfile::tempdir().unwrap();
        let real = directory.path().canonicalize().unwrap().join("real");
        let link = directory.path().join("link");
        std::fs::create_dir_all(real.join("web")).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        std::fs::write(
            real.join("sharp.toml"),
            "[tasks]\ncopy = { cmd = \"cat src.txt\", inputs = [\"web/*.txt\"] }\n",
        )
        .unwrap();
        let project = Project { root: &link, started_in: link.clone(), variables: &[], programs: &[] };
        let tasks = project::read_tasks(&link).unwrap();

        let watched = project.watched(&plan(&project, &tasks, "copy", &[]).unwrap()).unwrap();

        assert!(watched.folders.contains(&real.join("web")), "{:?}", watched.folders);
        assert!(watched.folders.iter().all(|folder| folder.starts_with(&real)), "{:?}", watched.folders);
    }
}

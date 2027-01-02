//! What `sharp.toml` lists for a project to run on that its code can't name: `[services.<name>]`, a task that
//! listens, and `[conda-dependencies]`, the programs tasks and services run.

use std::collections::BTreeMap;
use std::path::Path;

use crate::project::FILE;
use crate::project::Task;
use crate::project::section;
use crate::project::string_list;
use crate::project::task;
use crate::project::tasks;
use crate::workspace;

/// One `[services.<name>]`: a task that listens, and the variables it gives everyone else.
#[derive(Debug, Default)]
pub struct Service {
    pub task: Task,
    /// Each variable it gives the app, its tasks and each other service, as written.
    pub provides: Vec<(String, String)>,
    /// Whether it stands under `[feature.test.services]`, for `sharp test` alone.
    pub for_tests: bool,
}

/// One program of `[conda-dependencies]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub source: Source,
}

/// Where a program comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// conda-forge, at one of these versions, as `1.4.*`, or `*`.
    Range(String),
    /// The archive its maker publishes for the platform, as a `.tar.gz`.
    Url(String),
}

/// What a project runs on besides what its code names.
#[derive(Debug, Default)]
pub struct RunsOn {
    pub services: BTreeMap<String, Service>,
    /// Every program of `[conda-dependencies]` that `platform` takes.
    pub programs: Vec<Program>,
    /// `[workspace] depends-on`: the tasks that run before the app.
    pub depends_on: Vec<String>,
    /// `[workspace] workers`: the app's commands that run beside it.
    pub workers: Vec<String>,
}

/// What the `sharp.toml` in `directory` lists for `platform`, nothing when it holds no `sharp.toml`.
///
/// # Errors
///
/// When `sharp.toml` can't be read or parsed, or one of these tables can't.
pub fn read_runs_on(directory: &Path, platform: &str) -> Result<RunsOn, String> {
    match workspace::settings(directory)? {
        Some(settings) => runs_on(&settings.table, platform),
        None => Ok(RunsOn::default()),
    }
}

/// What the settings `table` list for `platform`.
pub(crate) fn runs_on(table: &toml::Table, platform: &str) -> Result<RunsOn, String> {
    let empty = toml::Table::new();
    let tests = section(table.get("feature"), "[feature]")?
        .and_then(|features| features.get("test"))
        .and_then(toml::Value::as_table)
        .unwrap_or(&empty);

    let mut services = BTreeMap::new();
    add_services(table.get("services"), "services", false, &mut services)?;
    add_services(tests.get("services"), "feature.test.services", true, &mut services)?;
    let tasks = tasks(table, platform)?;
    check(&services, &tasks)?;
    let workspace = table.get("workspace").and_then(toml::Value::as_table).unwrap_or(&empty);
    let listed = |key: &str| match workspace.get(key) {
        None => Ok(Vec::new()),
        Some(value) => string_list(value).ok_or_else(|| format!("{FILE}'s [workspace] {key} is a list of texts.")),
    };
    let depends_on = listed("depends-on")?;
    if let Some(missing) = depends_on.iter().find(|name| !tasks.contains_key(*name)) {
        return Err(format!("{FILE}'s [workspace] depends on `{missing}`, which is no task."));
    }

    Ok(RunsOn { services, programs: programs(table, platform)?, depends_on, workers: listed("workers")? })
}

fn add_services(
    value: Option<&toml::Value>,
    under: &str,
    for_tests: bool,
    services: &mut BTreeMap<String, Service>,
) -> Result<(), String> {
    for (name, value) in section(value, &format!("[{under}]"))?.into_iter().flatten() {
        let table = format!("{FILE}'s [{under}.{name}]");
        // It names the folder of its data, `.data/<name>/`.
        if !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_') {
            return Err(format!("{table} takes a name of letters, digits, `-` and `_`."));
        }
        let Some(keys) = value.as_table() else {
            return Err(format!("{table} is a table."));
        };
        let mut keys = keys.clone();
        let provides = match keys.remove("provides") {
            None => Vec::new(),
            Some(provides) => provides
                .as_table()
                .and_then(|provides| {
                    provides
                        .iter()
                        .map(|(variable, value)| value.as_str().map(|value| (variable.clone(), value.to_owned())))
                        .collect::<Option<Vec<_>>>()
                })
                .ok_or_else(|| format!("{table} needs a table of strings as its `provides`."))?,
        };
        let task = task(name, &toml::Value::Table(keys))?;
        if task.command.is_none() {
            return Err(format!("{table} needs a `cmd`, the command that listens."));
        }
        if services.insert(name.clone(), Service { task, provides, for_tests }).is_some() {
            return Err(format!("{FILE} has two services named `{name}`."));
        }
    }

    Ok(())
}

/// Refuses a variable two services provide, and a `depends-on` that names no task.
fn check(services: &BTreeMap<String, Service>, tasks: &BTreeMap<String, Task>) -> Result<(), String> {
    let mut provided: BTreeMap<&str, &str> = BTreeMap::new();
    for (name, service) in services {
        for (variable, _) in &service.provides {
            if let Some(other) = provided.insert(variable, name) {
                return Err(format!("{FILE}'s services `{other}` and `{name}` both provide `{variable}`."));
            }
        }
        if let Some(missing) = service.task.depends_on.iter().find(|dependency| !tasks.contains_key(&dependency.task)) {
            return Err(format!("{FILE}'s service `{name}` depends on `{}`, which is no task.", missing.task));
        }
    }

    Ok(())
}

/// The programs of `[conda-dependencies]` that `platform` takes, a table that names it more closely over one that
/// names it less.
fn programs(table: &toml::Table, platform: &str) -> Result<Vec<Program>, String> {
    let mut listed: Vec<(Option<String>, Program)> = Vec::new();
    add_programs(table.get("conda-dependencies"), "[conda-dependencies]", None, &mut listed)?;
    for (selector, tables) in section(table.get("target"), "[target]")?.into_iter().flatten() {
        let name = format!("[target.{selector}.conda-dependencies]");
        let value = tables.as_table().and_then(|tables| tables.get("conda-dependencies"));
        add_programs(value, &name, Some(selector), &mut listed)?;
    }
    let taken = crate::project::on_platform(
        &listed,
        platform,
        |(selector, _)| selector.as_deref(),
        |(_, program)| program.name.clone(),
    );

    Ok(taken.into_iter().map(|(_, program)| program.clone()).collect())
}

fn add_programs(
    value: Option<&toml::Value>,
    table: &str,
    selector: Option<&str>,
    listed: &mut Vec<(Option<String>, Program)>,
) -> Result<(), String> {
    for (name, value) in section(value, table)?.into_iter().flatten() {
        let url = value.as_table().filter(|keys| keys.len() == 1).and_then(|keys| keys.get("url"));
        let source = match (value.as_str(), url.and_then(toml::Value::as_str)) {
            (Some(range), _) => Source::Range(range.to_owned()),
            (None, Some(url)) if url.ends_with(".tar.gz") => Source::Url(url.to_owned()),
            _ => {
                return Err(format!(
                    "{FILE}'s {table} {name} is a range of versions, as \"1.4.*\", or `{{ url = }}` of a .tar.gz."
                ));
            }
        };
        listed.push((selector.map(str::to_owned), Program { name: name.clone(), source }));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> toml::Table {
        text.parse().unwrap_or_default()
    }

    #[test]
    fn a_service_takes_a_tasks_keys_and_provides_variables() {
        let table = parsed(
            r#"[tasks]
            packages = "bun install"
            [services.vite]
            cmd = "vite --port {{ port }}"
            depends-on = ["packages"]
            provides = { VITE_URL = "http://127.0.0.1:{{ port }}" }
            [feature.test.services.stripe]
            cmd = "wiremock"
            [conda-dependencies]
            bun = "1.4.*"
            nodejs = "*"
            [target.linux.conda-dependencies]
            nodejs = "26.*"
            mercure = { url = "https://example.com/mercure.tar.gz" }"#,
        );

        let found = runs_on(&table, "linux-64");

        let found = found.as_ref().map(|found| {
            let services: Vec<_> = found
                .services
                .iter()
                .map(|(name, service)| (name.as_str(), service.for_tests, service.provides.len()))
                .collect();
            let programs: Vec<_> =
                found.programs.iter().map(|program| (program.name.clone(), program.source.clone())).collect();

            (services, programs)
        });
        assert_eq!(
            found,
            Ok((
                vec![("stripe", true, 0), ("vite", false, 1)],
                vec![
                    ("bun".to_owned(), Source::Range("1.4.*".to_owned())),
                    ("mercure".to_owned(), Source::Url("https://example.com/mercure.tar.gz".to_owned())),
                    ("nodejs".to_owned(), Source::Range("26.*".to_owned())),
                ]
            ))
        );
    }

    #[test]
    fn two_services_that_provide_one_variable_are_refused_with_both_names() {
        let table = parsed(
            r#"[services.one]
            cmd = "one"
            provides = { URL = "a" }
            [services.two]
            cmd = "two"
            provides = { URL = "b" }"#,
        );

        assert_eq!(
            runs_on(&table, "linux-64").err(),
            Some("sharp.toml's services `one` and `two` both provide `URL`.".to_owned())
        );
    }
}

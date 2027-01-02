//! `sharp.toml`'s services: what the folder's session is asked to run for each, and the variables each gives the app
//! and every other service.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt;
use std::net::Ipv4Addr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use minijinja::Value;
use minijinja::value::Object;
use sha2::Digest;
use sha2::Sha256;

use mago_database::project;
use mago_database::project::Service;
use mago_database::project::TaskCommandLine;
use mago_session::folder::OF_TESTS;
use mago_session::folder::Wanted;
use mago_session::service::Definition;

use crate::commands::task;

/// The services a run of a project starts, and the folders their programs are installed in.
pub struct Services {
    listed: Vec<(String, Service)>,
    programs: Vec<PathBuf>,
    /// Whether they are those of `sharp test`, which are copies of their own.
    tests: bool,
}

impl Services {
    /// Those of `services` that a run starts: each one, those for tests only when `tests`, but those whose every variable
    /// somebody gave, which `set` reads.
    pub fn of(
        services: BTreeMap<String, Service>,
        tests: bool,
        programs: Vec<PathBuf>,
        set: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let listed = services
            .into_iter()
            .filter(|(_, service)| {
                (tests || !service.for_tests)
                    && (service.provides.is_empty() || service.provides.iter().any(|(name, _)| set(name).is_none()))
            })
            .collect();

        Self { listed, programs, tests }
    }

    /// Whether one of them gives the variable `name`.
    pub fn provides(&self, name: &str) -> bool {
        self.listed.iter().any(|(_, service)| service.provides.iter().any(|(provided, _)| provided == name))
    }

    /// What the session is asked for, one of each service.
    pub fn wanted(&self) -> Vec<Wanted> {
        self.listed
            .iter()
            .map(|(name, service)| {
                let task = &service.task;
                let written = format!(
                    "{:?}",
                    (&task.command, &task.env, &task.cwd, &task.args, &service.provides, &self.programs)
                );

                Wanted {
                    server: format!("{}services/{name}", self.of_tests()),
                    programs: PathBuf::new(),
                    service: Some(digest(&written)),
                }
            })
            .collect()
    }

    /// What stands before the name of each one the session is asked for, and of its folder in `.data/`.
    fn of_tests(&self) -> &'static str {
        if self.tests { OF_TESTS } else { "" }
    }

    /// Writes how the session starts each service of the project at `root`, which it listens for at the port of
    /// `ports` in the order of [`Services::wanted`], then runs the tasks they depend on. `password` is the folder's,
    /// and `set` reads a variable somebody gave. Gives each variable they provide that nobody gave.
    pub fn define(
        &self,
        root: &Path,
        ports: &[u16],
        password: &str,
        set: impl Fn(&str) -> Option<String>,
    ) -> Result<Vec<(String, String)>, String> {
        let executable =
            std::env::current_exe().map_err(|error| format!("error: sharp can't find its own path: {error}."))?;
        let shell = vec![
            executable.to_string_lossy().into_owned(),
            "session".to_owned(),
            root.to_string_lossy().into_owned(),
            "--run".to_owned(),
        ];

        let mut own = Vec::new();
        let mut provided: Vec<Vec<(String, String)>> = Vec::new();
        for ((name, service), front) in self.listed.iter().zip(ports) {
            let folder = root.join(".data").join(format!("{}services", self.of_tests())).join(name);
            let data = folder.join("data");
            std::fs::create_dir_all(&data)
                .map_err(|error| format!("error: {} can't be written: {error}.", data.display()))?;
            let template = Template {
                service: name,
                data,
                secret: digest(&format!("{password} {name}")),
                ports: own_ports(&folder, service)?,
            };
            let mut variables = Vec::new();
            for (variable, value) in &service.provides {
                let value = match set(variable) {
                    Some(given) => given,
                    None => template.render(value, *front)?,
                };
                variables.push((variable.clone(), value));
            }
            provided.push(variables);
            own.push((folder, template));
        }

        for (index, ((_, service), (folder, template))) in self.listed.iter().zip(&own).enumerate() {
            let port = template.ports.main;
            let mut environment: Vec<(String, String)> = provided
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .flat_map(|(_, variables)| variables.clone())
                .collect();
            for (variable, value) in &service.task.env {
                environment.push((variable.clone(), template.render(value, port)?));
            }
            if !self.programs.is_empty() {
                environment.push(("PATH".to_owned(), task::path_with(&self.programs)?));
            }
            let line = match &service.task.command {
                Some(TaskCommandLine::Line(line)) => template.render(line, port)?,
                Some(TaskCommandLine::Words(words)) => {
                    let mut rendered = Vec::new();
                    for word in words {
                        rendered.push(task::quote(&template.render(word, port)?));
                    }
                    rendered.join(" ")
                }
                None => continue,
            };
            let start_in = service.task.cwd.as_ref().map_or_else(|| root.to_path_buf(), |cwd| root.join(cwd));
            Definition { shell: shell.clone(), line, folder: start_in, environment, port }
                .write(folder)
                .map_err(|error| format!("error: {} can't be written: {error}.", folder.display()))?;
        }

        let variables: Vec<(String, String)> =
            provided.into_iter().flatten().filter(|(name, _)| set(name).is_none()).collect();
        let first: Vec<&str> = self
            .listed
            .iter()
            .flat_map(|(_, service)| service.task.depends_on.iter().map(|dependency| dependency.task.as_str()))
            .collect();
        task::run_first(root, &first, &variables, &self.programs)?;

        Ok(variables)
    }
}

/// The ports a service itself listens on: the one that starts it, and each `{{ port.<name> }}`.
struct Ports {
    main: u16,
    named: BTreeMap<String, u16>,
}

/// What `{{ port }}` stands for in one string: the port, and `port.<name>` beside it.
#[derive(Debug)]
struct Port {
    main: u16,
    named: BTreeMap<String, u16>,
}

impl Object for Port {
    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        self.named.get(key.as_str()?).map(|port| Value::from(*port))
    }

    fn render(self: &Arc<Self>, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.main)
    }
}

struct Template<'name> {
    service: &'name str,
    data: PathBuf,
    secret: String,
    ports: Ports,
}

impl Template<'_> {
    /// `text` with `{{ port }}` as `port`: the service's own in its command, the session's in what it provides.
    fn render(&self, text: &str, port: u16) -> Result<String, String> {
        let context = BTreeMap::from([
            ("port", Value::from_object(Port { main: port, named: self.ports.named.clone() })),
            ("data", Value::from(self.data.to_string_lossy().into_owned())),
            ("secret", Value::from(self.secret.as_str())),
        ]);
        let mut environment = minijinja::Environment::new();
        environment.set_undefined_behavior(minijinja::UndefinedBehavior::Strict);

        environment
            .render_str(text, context)
            .map_err(|error| format!("error: sharp.toml's service `{}` can't render `{text}`: {error}.", self.service))
    }
}

/// The ports the service in `folder` listens on. Each stays the one it had while it is free or the service still runs,
/// so that a running service is found again.
fn own_ports(folder: &Path, service: &Service) -> Result<Ports, String> {
    let path = folder.join("ports.json");
    let held: BTreeMap<String, u16> =
        std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let free = |port: u16| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok();
    let runs = held.get("").is_some_and(|port| TcpStream::connect((Ipv4Addr::LOCALHOST, *port)).is_ok());

    let mut names = named_ports(service)?;
    names.insert(String::new());
    let mut taken = BTreeMap::new();
    // Held until all are picked, so that no two are the same one.
    let mut picked = Vec::new();
    for name in names {
        let port = match held.get(&name) {
            Some(port) if runs || free(*port) => *port,
            _ => {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                    .map_err(|error| format!("error: no port is free: {error}."))?;
                let port = listener.local_addr().map_err(|error| format!("error: no port: {error}."))?.port();
                picked.push(listener);
                port
            }
        };
        taken.insert(name, port);
    }
    let written = serde_json::to_vec(&taken).map_err(|error| format!("error: {error}."))?;
    std::fs::write(&path, written).map_err(|error| format!("error: {} can't be written: {error}.", path.display()))?;
    let main = taken.remove("").ok_or_else(|| "error: no port is free.".to_owned())?;

    Ok(Ports { main, named: taken })
}

/// Each `<name>` of a `{{ port.<name> }}` that a service writes.
fn named_ports(service: &Service) -> Result<BTreeSet<String>, String> {
    let task = &service.task;
    let command = match &task.command {
        Some(TaskCommandLine::Line(line)) => vec![line],
        Some(TaskCommandLine::Words(words)) => words.iter().collect(),
        None => Vec::new(),
    };
    let written = command.into_iter().chain(task.env.iter().chain(&service.provides).map(|(_, value)| value));
    let environment = minijinja::Environment::new();
    let mut names = BTreeSet::new();
    for text in written {
        let template = environment
            .template_from_str(text)
            .map_err(|error| format!("error: {} can't render `{text}`: {error}.", project::FILE))?;
        let used = template.undeclared_variables(true);
        names.extend(used.iter().filter_map(|name| name.strip_prefix("port.")).map(str::to_owned));
    }

    Ok(names)
}

fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(16).map(|byte| format!("{byte:02x}")).collect()
}

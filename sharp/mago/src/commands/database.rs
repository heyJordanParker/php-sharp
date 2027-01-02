//! `sharp database shell`, `conn-uri` and `upgrade`. The first two reach the database a variable of the project
//! reaches, as its owner, who sees every row: the one `sharp` supplies, or the one somebody's address names.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use clap::Parser;

use mago_analyzer::effects::Server;
use mago_database::process;

use crate::commands::run::development_environment;
use crate::commands::supply;

/// Open a project's database.
#[derive(Parser, Debug)]
#[command(name = "shell", about = "Open the database's own shell")]
pub struct ShellCommand {
    /// The variable that reaches the database, for a project with several.
    #[arg(value_name = "VARIABLE")]
    pub variable: Option<String>,
}

/// Move a database to a new major version.
#[derive(Parser, Debug)]
#[command(name = "upgrade", about = "Move the databases to their newest major version, keeping the rows")]
pub struct UpgradeCommand;

impl UpgradeCommand {
    pub fn execute(&self, root: &Path) -> ExitCode {
        ended(supply::update_servers(root, true).and_then(|moved| {
            for server in moved.iter().filter(|server| server.from != server.to) {
                println!("Moved {} from {} to {}.", server.server, server.from, server.to);
            }
            if moved.iter().all(|server| server.from == server.to) {
                println!("Every server is at its newest version.");
            }
            supply::move_rows(root)?;

            Ok(ExitCode::SUCCESS)
        }))
    }
}

/// Print a database's address.
#[derive(Parser, Debug)]
#[command(name = "conn-uri", about = "Print the database's address for another program")]
pub struct ConnUriCommand {
    /// The variable that reaches the database, for a project with several.
    #[arg(value_name = "VARIABLE")]
    pub variable: Option<String>,
}

impl ShellCommand {
    pub fn execute(&self, root: &Path) -> ExitCode {
        ended(open(root, self.variable.as_deref()).and_then(|database| database.shell(root)))
    }
}

impl ConnUriCommand {
    pub fn execute(&self, root: &Path) -> ExitCode {
        ended(open(root, self.variable.as_deref()).map(|database| {
            println!("{}", database.uri());

            ExitCode::SUCCESS
        }))
    }
}

fn ended(result: Result<ExitCode, String>) -> ExitCode {
    result.unwrap_or_else(|message| {
        eprintln!("{message}");

        ExitCode::FAILURE
    })
}

struct Database {
    server: Server,
    /// The address as the app's driver reads it, or the path of a SQLite.
    address: String,
}

/// The database `variable` reaches in the project at `root`, or its only one, started when `sharp` supplies it.
fn open(root: &Path, variable: Option<&str>) -> Result<Database, String> {
    let given = development_environment(root)?;
    let databases: BTreeMap<String, Server> =
        supply::reached(root)?.into_iter().filter(|(_, server)| *server != Server::Redis).collect();
    let names = databases.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
    if variable.is_none() && databases.len() > 1 {
        return Err(format!("error: this project has several databases. Name one of: {names}."));
    }
    let found = match variable {
        Some(variable) => databases.get_key_value(variable),
        None => databases.iter().next(),
    };
    let Some((name, server)) = found else {
        return Err(match variable {
            Some(variable) => {
                format!("error: {variable} reaches no database. This project's last build reaches: {names}.")
            }
            None => "error: this project's last build reaches no database. Run sharp build.".to_owned(),
        });
    };
    let supplied = supply::servers(root, &given)?;
    // An owner's address over the app's, and both over what `.env` or the shell give.
    let owner = supplied.databases.iter().flat_map(|databases| &databases.owner);
    let set = owner.chain(&supplied.variables).find(|(variable, _)| variable == name).map(|(_, value)| value.clone());
    let address = set
        .or_else(|| std::env::var(name).ok())
        .or_else(|| given.into_iter().find(|(variable, _)| variable == name).map(|(_, value)| value))
        .ok_or_else(|| format!("error: {name} has no value."))?;

    Ok(Database { server: *server, address })
}

impl Database {
    /// The address's settings, as the driver reads them.
    fn settings(&self) -> BTreeMap<&str, &str> {
        let body = self.address.split_once(':').filter(|(scheme, _)| !scheme.contains('=')).map(|(_, body)| body);

        body.unwrap_or(&self.address)
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .map(|(key, value)| (key.trim(), value.trim()))
            .filter(|(key, _)| *key != "sharp_owner")
            .collect()
    }

    fn uri(&self) -> String {
        let scheme = match self.server {
            Server::MySql => "mysql",
            Server::Sqlite => return format!("sqlite:{}", self.address),
            Server::Postgres | Server::Redis => "postgresql",
        };
        let settings = self.settings();
        let mut uri = format!("{scheme}://");
        if let Some(user) = settings.get("user") {
            uri.push_str(&encoded(user));
            if let Some(password) = settings.get("password") {
                uri.push(':');
                uri.push_str(&encoded(password));
            }
            uri.push('@');
        }
        uri.push_str(settings.get("host").copied().unwrap_or("localhost"));
        if let Some(port) = settings.get("port") {
            uri.push(':');
            uri.push_str(port);
        }
        uri.push('/');
        uri.push_str(&encoded(settings.get("dbname").copied().unwrap_or_default()));

        uri
    }

    /// Runs the database's own shell until the developer leaves it, and exits as it does.
    fn shell(&self, root: &Path) -> Result<ExitCode, String> {
        let mut command = match self.server {
            Server::Sqlite => {
                let mut command = Command::new(program(root, "sqlite", &[], "sqlite3")?);
                command.arg(&self.address);
                command
            }
            Server::MySql => {
                let mut command = Command::new(program(root, "mysql-server", &["mysql-client"], "mysql")?);
                for (key, value) in self.settings() {
                    match key {
                        "host" => command.arg(format!("--host={value}")),
                        "port" => command.arg(format!("--port={value}")),
                        "user" => command.arg(format!("--user={value}")),
                        "password" => command.env("MYSQL_PWD", value),
                        "unix_socket" => command.arg(format!("--socket={value}")),
                        "dbname" => command.arg(format!("--database={value}")),
                        _ => &mut command,
                    };
                }
                command
            }
            Server::Postgres | Server::Redis => {
                let mut command = Command::new(program(root, "postgresql", &[], "psql")?);
                let conninfo: Vec<String> = self
                    .settings()
                    .into_iter()
                    .map(|(key, value)| format!("{key}='{}'", value.replace('\\', "\\\\").replace('\'', "\\'")))
                    .collect();
                command.arg(conninfo.join(" "));
                command
            }
        };
        let status = process::spawn(&mut command)
            .and_then(|mut child| child.wait())
            .map_err(|error| format!("error: sharp can't open the database's shell: {error}."))?;

        Ok(status.code().and_then(|code| u8::try_from(code).ok()).map_or(ExitCode::FAILURE, ExitCode::from))
    }
}

/// The program `name` of the server `server`, installed when it isn't there.
fn program(root: &Path, server: &str, with: &[&str], name: &str) -> Result<PathBuf, String> {
    let with: Vec<String> = with.iter().map(|package| (*package).to_owned()).collect();

    Ok(supply::installed(root, server, &with)?.join("bin").join(name))
}

/// `text` as a part of a URI.
fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut encoded, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            // Writing to a text never fails.
            let _ = write!(encoded, "%{byte:02X}");
        }

        encoded
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_of_a_driver_is_printed_as_a_uri() {
        let address = "pgsql:host=db.local;port=5432;dbname=shop;user=me;password=p@ss word;sharp_owner=1";
        let database = Database { server: Server::Postgres, address: address.to_owned() };

        assert_eq!(database.uri(), "postgresql://me:p%40ss%20word@db.local:5432/shop");
    }
}

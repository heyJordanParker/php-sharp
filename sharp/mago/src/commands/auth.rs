use std::io::IsTerminal;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use clap::Subcommand;
use dialoguer::Password;

use mago_packages::login::Login;
use mago_packages::login::Logins;
use mago_packages::login::host;

use crate::commands::packages;

/// Keeps a registry's login outside the project: `sharp auth login <host>` and `sharp auth logout <host>`.
#[derive(Parser, Debug)]
#[command(name = "auth", about = "Log in to a package registry")]
pub struct AuthCommand {
    #[command(subcommand)]
    pub command: AuthSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum AuthSubcommand {
    /// Keep the login of a registry.
    ///
    /// **Usage**: `sharp auth login <host> [--token <token>] [--username <name> --password <password>]`
    ///
    /// With no flag it asks for a token, or reads one from standard input when that is no terminal.
    #[command(name = "login")]
    Login(LoginCommand),

    /// Forget the login of a registry.
    ///
    /// **Usage**: `sharp auth logout <host>`
    #[command(name = "logout")]
    Logout(LogoutCommand),
}

#[derive(Parser)]
pub struct LoginCommand {
    /// The registry, as `repo.acme.com` or its address.
    pub host: String,

    /// A token, sent as Bearer.
    #[arg(long, conflicts_with_all = ["username", "password"])]
    pub token: Option<String>,

    /// A user's name, sent with `--password` as Basic.
    #[arg(long, requires = "password")]
    pub username: Option<String>,

    /// The password of `--username`.
    #[arg(long, requires = "username")]
    pub password: Option<String>,
}

impl std::fmt::Debug for LoginCommand {
    /// The host alone, so a log never holds a login.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginCommand").field("host", &self.host).finish_non_exhaustive()
    }
}

#[derive(Parser, Debug)]
pub struct LogoutCommand {
    /// The registry, as `repo.acme.com` or its address.
    pub host: String,
}

impl AuthCommand {
    pub fn execute(&self, _workspace: &Path) -> ExitCode {
        packages::exit(match &self.command {
            AuthSubcommand::Login(command) => command.execute(),
            AuthSubcommand::Logout(command) => command.execute(),
        })
    }
}

fn logins() -> Logins {
    Logins::new(&crate::config::process_environment(), "")
}

fn named(written: &str) -> Result<String, String> {
    host(written).ok_or_else(|| format!("\"{written}\" is no registry's host."))
}

impl LoginCommand {
    fn execute(&self) -> Result<(), String> {
        let host = named(&self.host)?;
        let login = match (&self.token, &self.username, &self.password) {
            (_, Some(username), Some(password)) => {
                Login::Basic { username: username.clone(), password: password.clone() }
            }
            (Some(token), ..) => Login::Token(token.clone()),
            _ => Login::Token(asked()?),
        };
        match logins().save(&host, &login)? {
            Some(file) => println!("Saved the login for {host} in {}.", file.display()),
            None => println!("Saved the login for {host}."),
        }

        Ok(())
    }
}

impl LogoutCommand {
    fn execute(&self) -> Result<(), String> {
        let host = named(&self.host)?;
        if !logins().remove(&host)? {
            return Err(format!("sharp has no login for \"{host}\"."));
        }
        println!("Removed the login for {host}.");

        Ok(())
    }
}

/// A token typed at the terminal, which shows none of it, or the first line of standard input.
fn asked() -> Result<String, String> {
    let unread = |cause: String| format!("sharp can't read the token: {cause}.");
    let token = if std::io::stdin().is_terminal() {
        Password::new().with_prompt("Token").interact().map_err(|error| unread(error.to_string()))?
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map_err(|error| unread(error.to_string()))?;

        line
    };
    let token = token.trim();
    if token.is_empty() {
        return Err("no token was given.".to_owned());
    }

    Ok(token.to_owned())
}

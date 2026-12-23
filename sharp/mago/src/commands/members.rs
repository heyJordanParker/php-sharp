//! A command in a workspace: the folder it works in, what the root runs for every member, and the copy of each
//! neighbor a member builds with.

use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitCode;

use mago_database::workspace::Scope;
use mago_database::workspace::Workspace;

use crate::commands::sharp::DebugCommand;
use crate::commands::sharp::DebugSubcommand;
use crate::commands::sharp::SharpCommand;

/// The folder a command works in.
///
/// That is the one the command line names, or else the nearest one at or above the current folder that holds a project,
/// or else the current folder.
pub fn project_folder(named: Option<&Path>) -> PathBuf {
    if let Some(named) = named {
        return named.to_path_buf();
    }
    let current = std::env::current_dir().unwrap_or_default();

    mago_database::workspace::project_above(&current).unwrap_or(current)
}

/// The files and folders `command` names on the command line.
pub fn paths_named(command: &mut SharpCommand) -> Vec<&mut PathBuf> {
    match command {
        SharpCommand::Build(build) => build.path.iter_mut().collect(),
        SharpCommand::Format(format) => format.path.iter_mut().collect(),
        SharpCommand::Convert(convert) => convert.paths.iter_mut().collect(),
        SharpCommand::Publish(publish) => publish.archive.iter_mut().collect(),
        SharpCommand::Debug(DebugCommand { command }) => match command {
            DebugSubcommand::Cst(cst) => vec![&mut cst.file],
            DebugSubcommand::Outline(outline) => outline.paths.iter_mut().collect(),
            DebugSubcommand::Effects(effects) => vec![&mut effects.report],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// Runs `command` at the root of a workspace, and gives its exit code.
///
/// `None` when `folder` is no root or the command runs on the root itself.
///
/// # Errors
///
/// When the command needs an app, which the root holds none of, or the workspace can't be read.
pub fn at_the_root(command: &SharpCommand, folder: &Path) -> Result<Option<ExitCode>, String> {
    let done = match command {
        SharpCommand::Build(build) if !build.watch && build.path.is_empty() && build.stdin_input.is_none() => "Built",
        SharpCommand::Format(format) if format.path.is_empty() && format.stdin_input_path.is_none() => "Formatted",
        SharpCommand::Test(_) => "Tested",
        SharpCommand::Task(_) => "",
        SharpCommand::Build(_)
        | SharpCommand::Format(_)
        | SharpCommand::Run(_)
        | SharpCommand::Watch(_)
        | SharpCommand::Publish(_)
        | SharpCommand::Convert(_)
        | SharpCommand::Move(_)
        | SharpCommand::Database(_)
        | SharpCommand::Migrations(_)
        | SharpCommand::Debug(_) => "",
        _ => return Ok(None),
    };
    let Some(Scope::Root(found)) = mago_database::workspace::find(folder)? else {
        return Ok(None);
    };
    if let SharpCommand::Task(task) = command {
        return Ok(Some(task.execute(&found.root)));
    }
    if done.is_empty() {
        let members = found.members.iter().map(|member| member.path.as_str()).collect::<Vec<_>>().join(", ");

        return Err(format!("the workspace's root holds no app. Run this in a member: {members}."));
    }

    every_member(&found, done).map(Some)
}

/// Runs this command line in each member, one after another, and goes on when one fails.
fn every_member(found: &Workspace, done: &str) -> Result<ExitCode, String> {
    for path in &found.skipped {
        println!("{path}: its composer.json lists its packages, so sharp leaves it as it is.");
    }
    let sharp = std::env::current_exe().map_err(|error| format!("sharp can't find its own path: {error}."))?;
    let arguments = without_the_workspace(std::env::args_os().skip(1));
    let mut passed = 0;
    for member in &found.members {
        println!("{}:", member.path);
        let mut command = Command::new(&sharp);
        command.arg("--workspace").arg(&member.folder).args(&arguments);
        let status = mago_database::process::status(&mut command)
            .map_err(|error| format!("sharp can't run {}: {error}.", sharp.display()))?;
        passed += usize::from(status.success());
    }
    let count = found.members.len();
    println!("{done} {passed} of {count} project{}.", if count == 1 { "" } else { "s" });

    Ok(if passed == count { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn without_the_workspace(arguments: impl Iterator<Item = OsString>) -> Vec<OsString> {
    let mut kept = Vec::new();
    let mut arguments = arguments;
    while let Some(argument) = arguments.next() {
        if argument == "--workspace" {
            arguments.next();
        } else if !argument.to_str().is_some_and(|argument| argument.starts_with("--workspace=")) {
            kept.push(argument);
        }
    }

    kept
}

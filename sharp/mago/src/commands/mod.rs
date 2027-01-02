//! The `sharp` command's subcommands, each in its own module, and the styling clap renders their help with.

use clap::builder::Styles;
use clap::builder::styling::AnsiColor;
use clap::builder::styling::Effects;

mod activity;
mod args;

pub mod add;
pub mod analyze;
pub mod auth;
pub mod build;
mod changes;
pub mod compile;
pub mod convert;
pub mod cst;
pub mod database;
mod edit;
pub mod effects;
pub mod extension;
mod extension_list;
pub mod fix;
pub mod format;
pub mod generate_key;
pub mod graph;
pub mod guard;
pub mod guide;
pub mod init;
pub mod library_tests;
pub mod lint;
pub mod list;
pub mod list_files;
pub mod machine;
pub mod members;
pub mod r#move;
#[cfg(feature = "native")]
pub mod native;
mod outcome;
pub mod outline;
pub mod packages;
pub mod project;
pub mod project_shape;
pub mod publish;
pub mod read;
pub mod remove;
pub mod rename;
pub mod restore;
pub mod run;
pub mod search;
mod services;
pub mod session;
pub mod settings;
pub mod sharp;
pub mod show;
pub mod similar;
pub mod stdin_input;
mod supply;
pub mod task;
mod test_data;
mod test_run;
mod test_store;
pub mod toolchain;
mod unused;
pub mod update;
pub mod watch;
pub mod why;

/// ANSI color styling configuration for Mago's CLI output.
///
/// This constant defines the color scheme used by [`clap`] when rendering help messages,
/// error messages, and other CLI output. The styling enhances readability and provides
/// visual hierarchy in terminal output.
///
/// # Color Scheme
///
/// - **Headers and Usage**: Bold green
/// - **Literals and Valid Values**: Bold cyan
/// - **Placeholders**: Cyan (non-bold)
/// - **Errors**: Bold red
/// - **Invalid Values**: Bold yellow
///
/// These colors respect terminal color support and will automatically disable if the
/// terminal doesn't support ANSI escape codes.
pub const CLAP_STYLING: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default())
    .error(AnsiColor::Red.on_default().effects(Effects::BOLD))
    .valid(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD));

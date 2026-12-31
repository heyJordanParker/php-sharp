//! Runs Mago's extension hosts, inside it on the PHP# engine or each as a compiled program of its own.
//!
//! This crate deliberately knows nothing about linter rules or analyzer providers. It runs each host's worker inside
//! mago on the PHP# engine, and implements [`mago_extension_api::ExtensionHost`] with it, which is what the analyzer
//! and the linter call.

pub mod hosts;
pub mod process;

mod reduction;

pub use hosts::Host;
pub use hosts::HostFile;
pub use hosts::Hosts;
pub use hosts::backstop;
pub use process::HostProgram;
pub use process::ProcessHost;

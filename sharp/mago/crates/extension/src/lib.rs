//! Runs Mago's extension hosts inside it, on the PHP# engine.
//!
//! This crate deliberately knows nothing about linter rules or analyzer providers. It runs each host's worker inside
//! mago on the PHP# engine, and implements [`mago_extension_api::ExtensionHost`] with it, which is what the analyzer
//! and the linter call.

pub mod hosts;

mod reduction;

pub use hosts::Host;
pub use hosts::HostFile;
pub use hosts::Hosts;
pub use hosts::backstop;
pub use hosts::sdk_folder;

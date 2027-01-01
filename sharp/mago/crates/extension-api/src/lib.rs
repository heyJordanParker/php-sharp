//! What an extension host's callers use of it, without the engine that runs it.
//!
//! The analyzer, the linter and the Lean runner call a host through [`ExtensionHost`], and pass it the [`Value`]s, the
//! source snapshots and the payloads this crate defines. `mago-extension` implements the trait on the PHP# engine, and
//! the `mago` binary, which links the engine, chooses that implementation. A crate that only calls a host never links
//! what runs it, as rust-analyzer's analysis calls its macro expander through a trait of `base-db`.

pub mod error;
pub mod host;
pub mod payload;
pub mod process_group;
pub mod rule_times;
pub mod source;
pub mod value;

pub use error::PayloadError;
pub use error::WorkerError;
pub use host::ExtensionHost;
pub use host::WorkerRequestHandler;
pub use payload::PayloadReader;
pub use payload::PayloadWriter;
pub use payload::ValueReader;
pub use payload::ValueWriter;
#[cfg(unix)]
pub use process_group::CopiedGroup;
pub use process_group::ForegroundProcess;
pub use process_group::ProcessGroup;
pub use process_group::exit_successfully_on_stop;
pub use rule_times::RuleCalls;
pub use rule_times::RuleTimes;
pub use value::Clock;
pub use value::Thrown;
pub use value::Value;

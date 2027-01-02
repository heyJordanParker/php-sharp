//! What the engine and the Lean runner share: the [`Value`]s a program holds, the payloads they send each other, and the
//! process group a command runs in.

pub mod error;
pub mod payload;
pub mod process_group;
pub mod value;

pub use error::PayloadError;
pub use payload::PayloadReader;
pub use payload::PayloadWriter;
pub use payload::ValueReader;
pub use payload::ValueWriter;
pub use process_group::ForegroundProcess;
pub use process_group::ProcessGroup;
pub use process_group::exit_successfully_on_stop;
pub use value::Clock;
pub use value::Thrown;
pub use value::Value;

//! Compiles a checked PHP# program to a native executable. The front end writes a program in the middle form, [`mir`],
//! which LLVM turns into an object file that lld links with sharp/runtime.
//!
//! The `llvm` feature holds everything that needs LLVM, so a build without it needs none.

#[cfg(feature = "llvm")]
mod answered;
#[cfg(feature = "llvm")]
mod asked;
mod builtins;
#[cfg(feature = "llvm")]
mod cells;
#[cfg(feature = "llvm")]
mod characters;
#[cfg(feature = "llvm")]
mod choices;
#[cfg(feature = "llvm")]
mod chosen;
#[cfg(feature = "llvm")]
mod compact;
#[cfg(feature = "llvm")]
mod encoded;
#[cfg(feature = "llvm")]
mod extend;
// The list sharp/runtime reads too, which `mago` reads without linking the runtime.
#[path = "../../../../runtime/src/constants.rs"]
mod constants;
#[cfg(feature = "interpret")]
pub mod eval;
#[cfg(feature = "llvm")]
mod fixed;
#[cfg(feature = "llvm")]
mod flat;
pub mod front;
#[cfg(feature = "llvm")]
mod fuse;
#[cfg(feature = "llvm")]
mod gathered;
#[cfg(feature = "llvm")]
mod given;
#[cfg(feature = "llvm")]
mod greatest;
#[cfg(feature = "interpret")]
pub mod interpret;
#[cfg(feature = "llvm")]
mod joined;
#[cfg(feature = "llvm")]
mod kinds;
#[cfg(feature = "llvm")]
mod letters;
mod live;
pub mod mir;
#[cfg(feature = "llvm")]
mod narrow;
#[cfg(feature = "llvm")]
mod numbers;
pub mod package;
#[cfg(feature = "llvm")]
mod paused;
pub mod php;
#[cfg(feature = "llvm")]
mod points;
#[cfg(feature = "llvm")]
mod presence;
#[cfg(feature = "llvm")]
mod range;
#[cfg(feature = "llvm")]
mod ranges;
#[cfg(feature = "llvm")]
mod rows;
#[cfg(feature = "llvm")]
mod settled;
#[cfg(feature = "llvm")]
mod slices;
#[cfg(feature = "llvm")]
mod spent;
#[cfg(feature = "llvm")]
mod splice;
#[cfg(feature = "llvm")]
mod sums;
#[cfg(feature = "llvm")]
mod take;
#[cfg(feature = "llvm")]
mod views;
mod walk;
pub mod web;

#[cfg(feature = "llvm")]
pub mod link;
#[cfg(feature = "llvm")]
pub mod llvm;

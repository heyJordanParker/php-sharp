//! Compiles a checked PHP# program to a native executable. The front end writes a program in the middle form, [`mir`],
//! which LLVM turns into an object file that lld links with sharp/runtime.
//!
//! The `llvm` feature holds everything that needs LLVM, so a build without it needs none.

mod builtins;
// The list sharp/runtime reads too, which `mago` reads without linking the runtime.
#[path = "../../../../runtime/src/constants.rs"]
mod constants;
#[cfg(feature = "interpret")]
pub mod eval;
pub mod front;
#[cfg(feature = "interpret")]
pub mod interpret;
pub mod mir;
pub mod order;
pub mod package;
pub mod php;
pub mod web;

mod fixed;
#[cfg(all(feature = "llvm", target_os = "linux", target_arch = "x86_64"))]
mod image;
#[cfg(feature = "llvm")]
pub mod link;
#[cfg(feature = "llvm")]
pub mod llvm;
#[cfg(feature = "llvm")]
pub mod parts;
#[cfg(feature = "llvm")]
pub mod record;
#[cfg(all(feature = "llvm", target_os = "linux", target_arch = "x86_64"))]
mod roots;

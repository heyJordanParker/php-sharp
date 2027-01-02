//! Where a text holds another: memchr's search, which wasm/search.rs takes the place of in a module.

pub(crate) use memchr::memmem::Finder;
pub(crate) use memchr::memmem::find;
pub(crate) use memchr::memmem::find_iter;
pub(crate) use memchr::memmem::rfind;

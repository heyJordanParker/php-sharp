//! PHP's reference, which no PHP# code makes.

use std::ffi::c_void;
use std::ptr::NonNull;

use crate::cycles::Each;
use crate::mixed::Mixed;
use crate::value::Body;
use crate::value::Header;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Tables;

#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Shared(Reference);

struct Held(Slot);

impl Body for Held {
    const TABLES: Option<&'static Tables> = Some(&SHARED);
}

pub(crate) static SHARED: Tables = Tables::of::<Held>(visit);

unsafe extern "C" fn visit(_: NonNull<Header>, _: Each, _: *mut c_void) {}

impl Shared {
    pub fn new(value: Mixed) -> Self {
        Self(Reference::new(Held(value.into_slot())))
    }

    pub fn set(&self, _: Mixed) {}

    pub(crate) fn words(&self) -> Slot {
        // SAFETY: only `new` makes a `Shared`, whose body is a `Held`.
        unsafe { self.0.body::<Held>() }.0
    }
}

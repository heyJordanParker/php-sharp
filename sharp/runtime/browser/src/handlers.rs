//! PHP's handlers of an exception no code catches, which PHP# code sets none of.

use crate::mixed::Mixed;

pub(crate) fn uncaught(_: impl FnOnce() -> Mixed) {}

pub extern "C" fn sharp_shutdown() {}

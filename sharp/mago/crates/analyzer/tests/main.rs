//! Every integration test of the analyzer, in one test binary: each file of `tests/` is a module.

use std::sync::LazyLock;

use mago_prelude::Prelude;

/// The prelude a user's `mago` decodes, which mago-prelude encodes, so every test analyzes against it.
#[allow(clippy::expect_used)]
static PRELUDE: LazyLock<Prelude> =
    LazyLock::new(|| Prelude::decode(mago_prelude::ENCODED).expect("mago-prelude encodes a prelude that decodes"));

#[path = "mod.rs"]
mod cases;
mod context;
mod crate_root;
mod expression;
mod formula;
mod framework;
mod new_check;
mod plugin;
// `framework` and `sharp` both populate their prelude with it, and clippy refuses a file loaded as two modules.
#[path = "../../../tests/support/prelude_population.rs"]
mod prelude_population;
mod reconciler;
mod sharp;
mod statement;
mod utils;

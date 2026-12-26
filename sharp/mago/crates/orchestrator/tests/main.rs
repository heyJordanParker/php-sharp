//! The orchestrator's tests, each file a module of this one binary.

mod analysis;
mod codex;
mod compile;
mod incremental_analysis;
mod index;
mod orchestrator;
mod reach;

/// The prelude a user's `mago` decodes, which mago-prelude encodes, so every test analyzes against it.
#[allow(clippy::expect_used)]
static PRELUDE: std::sync::LazyLock<mago_prelude::Prelude> = std::sync::LazyLock::new(|| {
    mago_prelude::Prelude::decode(mago_prelude::ENCODED).expect("mago-prelude encodes a prelude that decodes")
});

//! The phases of a compile and an analysis, each of which logs the processor time it took at DEBUG, as
//! "Phase scan took 0.12 s.".

#[cfg(not(target_arch = "wasm32"))]
use mago_database::clock::Spent;
#[cfg(not(target_arch = "wasm32"))]
use mago_database::clock::Stopwatch;
#[cfg(not(target_arch = "wasm32"))]
use mago_database::clock::apart_spent;

/// One phase of a compile or an analysis, which logs what it took at DEBUG once [`Phase::end`] ends it.
///
/// A phase is `inputs`, `load`, `scan`, `populate`, `analysis`, `lowering`, `laws`, `translation`, `hosts`, `report` or
/// `write`. `laws` is a compile's law check, and an analysis's too. `translation` is the part of `laws` that translates each file the laws reach that kept its compiled file: a
/// file lowered again was translated in `lowering`. `hosts` is the extension hosts' own part: the compile of their folder
/// that runs before a run starts them, and the answers they give when they take an analysis over. Their start is `hosts start`, a step of its own, which
/// [`HostsStart`] logs, so no other phase counts it.
#[derive(Debug)]
#[must_use = "a phase logs its time only when it ends"]
pub struct Phase {
    name: &'static str,
    #[cfg(not(target_arch = "wasm32"))]
    started: Stopwatch,
}

impl Phase {
    /// Starts the phase `name`.
    pub fn start(name: &'static str) -> Self {
        Self {
            name,
            #[cfg(not(target_arch = "wasm32"))]
            started: Stopwatch::start(),
        }
    }

    /// Ends the phase, and logs at DEBUG the processor time of the process since it started, and a wait beside it, as
    /// "Phase hosts took 0.05 s, and waited 1.20 s.". WebAssembly reads no clock, so there it logs nothing.
    pub fn end(self) {
        #[cfg(not(target_arch = "wasm32"))]
        tracing::debug!("Phase {} took {}.", self.name, self.started.stop());
        #[cfg(target_arch = "wasm32")]
        let _ = self.name;
    }
}

/// The extension hosts' start as a phase of its own.
///
/// [`mago_database::clock::apart`] counts each interpreter's start on the thread that makes it, apart from the phases it
/// runs beside, and this logs their sum as the phase "hosts start" when it drops.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub struct HostsStart {
    before: Spent,
}

#[cfg(not(target_arch = "wasm32"))]
impl HostsStart {
    pub fn open() -> Self {
        Self { before: apart_spent() }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for HostsStart {
    fn drop(&mut self) {
        let now = apart_spent();
        let used = now.used.saturating_sub(self.before.used);
        if !used.is_zero() {
            let spent = Spent { used, waited: now.waited.saturating_sub(self.before.waited) };
            tracing::debug!("Phase hosts start took {spent}.");
        }
    }
}

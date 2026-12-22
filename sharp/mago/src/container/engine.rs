//! The container engine on this machine, Docker or Podman, which loads an image written as an OCI archive.

use std::path::Path;
use std::process::Command;
use std::process::Stdio;

/// A program that runs containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Engine {
    Docker,
    Podman,
}

impl Engine {
    /// The program's name, which is also the name it is told by.
    #[must_use]
    pub fn program(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
        }
    }

    /// The name to show: Docker or Podman.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }

    /// The first of Docker and Podman that answers `info`, or none when neither runs.
    #[must_use]
    pub fn find() -> Option<Self> {
        [Self::Docker, Self::Podman].into_iter().find(|engine| {
            Command::new(engine.program())
                .arg("info")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
    }

    /// Loads the image archive `archive` into the engine.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the engine can't be started or refuses the archive.
    pub fn load(self, archive: &Path) -> Result<(), String> {
        let output = Command::new(self.program())
            .arg("load")
            .arg("-i")
            .arg(archive)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("{} can't be started: {error}", self.name()))?;
        if output.status.success() {
            return Ok(());
        }

        Err(format!("{} refused the image: {}", self.name(), String::from_utf8_lossy(&output.stderr).trim()))
    }
}

//! What a whole `sharp build` with nothing to report left, so the next one of the same project ends once it finds that
//! nothing changed.

use std::path::Path;
use std::path::PathBuf;

use mago_analyzer::reach::TestHash;
use mago_database::file::FileId;

use crate::commands::compile::sources_folder;
use crate::config::Configuration;
use crate::config::Environment;
use crate::consts::BUILD_ID;
use mago_sharp_bridge::unit;

/// The file of the [`sources_folder`] that holds it.
const BUILT: &str = "built";

/// A build whose every stage passed and had nothing to report.
#[derive(Debug, Default)]
pub(crate) struct Built {
    /// Each test of the project, as the walk of them found it.
    pub(crate) tests: Vec<TestHash>,
    /// What [`crate::commands::native::stamp`] gave of the executable the build wrote, or nothing when it wrote none.
    pub(crate) program: Vec<u8>,
}

/// A test as the file holds it: its name, its hash, its file and whether it takes arguments.
type Test = (String, Option<u64>, FileId, bool);

impl Built {
    /// What the last build of `configuration` left, when it left anything after the compile of `marker`, the one whose
    /// inputs the project still has.
    pub(crate) fn read(configuration: &Configuration, marker: i64) -> Option<Self> {
        let bytes = std::fs::read(path(configuration)?).ok()?;
        let held = bytes.strip_prefix(key(configuration, marker).as_slice())?;
        let (tests, program) = serde_json::from_slice::<(Vec<Test>, Vec<u8>)>(held).ok()?;
        let tests = tests
            .into_iter()
            .map(|(name, hash, file, takes_arguments)| TestHash { name, hash, file, takes_arguments })
            .collect();

        Some(Self { tests, program })
    }

    /// Keeps it for [`Self::read`]. Without it the next build runs every stage again, and nothing else is lost.
    pub(crate) fn write(&self, configuration: &Configuration, marker: i64) {
        let tests: Vec<(&str, Option<u64>, FileId, bool)> =
            self.tests.iter().map(|test| (test.name.as_str(), test.hash, test.file, test.takes_arguments)).collect();
        let held = serde_json::to_vec(&(tests, &self.program));
        if let (Some(path), Ok(held)) = (path(configuration), held) {
            let _ = std::fs::write(path, [key(configuration, marker), held].concat());
        }
    }
}

fn path(configuration: &Configuration) -> Option<PathBuf> {
    let root = configuration.source.workspace.canonicalize().ok()?;

    Some(sources_folder(configuration, &root.join(Path::new(unit::COMPILED_FOLDER))).join(BUILT))
}

/// The bytes that name this compiler, the settings and the compile of `marker`.
fn key(configuration: &Configuration, marker: i64) -> Vec<u8> {
    let mut settings = configuration.clone();
    settings.environment = Environment::default();
    settings.threads = 0;
    let settings = unit::source_hash(format!("{settings:?}").as_bytes());

    [BUILD_ID.as_slice(), &settings, &marker.to_be_bytes()].concat()
}

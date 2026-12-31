//! The plain PHP of a project on disk: what its own folders hold, and what Composer's autoload maps lead to.

use std::path::Path;
use std::path::PathBuf;

use mago_composer::autoload::Autoload;
use mago_database::file::File;
use mago_database::file::FileType;

use crate::check::load::Plain;

/// The plain PHP Composer's autoload maps lead to.
pub struct Packages(pub Option<Autoload>, pub PathBuf);

impl Plain for Packages {
    fn class(&self, full: &[u8]) -> Option<File> {
        read(&self.0.as_ref()?.locate(full)?)
    }

    fn functions(&self) -> Vec<File> {
        self.0.iter().flat_map(Autoload::files).filter_map(|path| read(path)).collect()
    }

    fn holders(&self, namespace: &[u8]) -> Vec<Vec<u8>> {
        self.0.iter().flat_map(|autoload| autoload.folders_of(namespace)).collect()
    }

    fn project_files(&self) -> Vec<File> {
        let mut found = Vec::new();
        for folder in ["app", "tests"] {
            // A folder a project doesn't have holds no file.
            let _ = find(&self.1.join(folder), "php", &mut found);
        }

        found.iter().filter_map(|path| read(path)).collect()
    }
}

fn read(path: &Path) -> Option<File> {
    let contents = std::fs::read(path).ok()?;
    let name = path.as_os_str().as_encoded_bytes().to_vec();

    Some(File::new(name.into(), FileType::Vendored, Some(path.to_path_buf()), contents.into()))
}

fn find(folder: &Path, kind: &str, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            find(&path, kind, paths)?;
        } else if path.extension().is_some_and(|extension| extension == kind) {
            paths.push(path);
        }
    }

    Ok(())
}

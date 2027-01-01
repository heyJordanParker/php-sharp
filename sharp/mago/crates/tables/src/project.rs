//! A project on disk: its PHP# files as rows, and the plain PHP its own folders and Composer's autoload maps lead to.

use std::path::Path;
use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_composer::autoload::Autoload;
use mago_composer::autoload::vendor_folder;
use mago_database::file::File;
use mago_database::file::FileType;

use crate::Tables;
use crate::check::load::Plain;

/// The PHP# files of the folders a check is given, as rows.
pub struct Project {
    pub tables: Tables,
    /// The path of each file on disk, by its number.
    pub paths: Vec<PathBuf>,
    /// How many lines the files hold.
    pub lines: usize,
    pub packages: Packages,
}

impl Project {
    /// Reads every `.sharp` file under `folders`, the first of which is the project, whose `vendor` holds its packages.
    ///
    /// # Errors
    ///
    /// Returns the error of reading a file, or what Composer's maps refuse.
    pub fn read(folders: &[PathBuf]) -> std::io::Result<Self> {
        let mut paths = Vec::new();
        let mut names = mago_hash::HashMap::default();
        for folder in folders {
            let found = paths.len();
            find(folder, "sharp", &mut paths)?;
            for path in &paths[found..] {
                let name = path.strip_prefix(folder).unwrap_or(path);
                names.insert(path.clone(), name.as_os_str().as_encoded_bytes().to_vec());
            }
        }
        paths.sort();

        let project = folders.first().cloned().unwrap_or_default();
        let autoload =
            vendor_folder(&project).and_then(|vendor| Autoload::read(&vendor)).map_err(std::io::Error::other)?;
        let manifest = std::fs::read_to_string(project.join("composer.json")).unwrap_or_default();
        let library = manifest.replace(' ', "").contains(r#""type":"library""#);
        let mut tables = Tables { library, ..Tables::default() };
        // The check reads no syntax tree of these files, so their arena ends here.
        let mut arena = LocalArena::new();
        let mut lines = 0;
        for path in &paths {
            let contents = std::fs::read(path)?;
            lines += contents.split(|&byte| byte == b'\n').count() - 1;
            let name = names.get(path).cloned().unwrap_or_default();
            tables.read(&arena, &File::ephemeral(name.into(), contents.into()));
            arena.reset();
        }

        Ok(Self { tables, paths, lines, packages: Packages(autoload, project) })
    }

    /// The file of the number `file`, and the line of its row `row`, or of where that node ends when `closing` is set.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the file again.
    pub fn line(&self, file: u32, row: u32, closing: bool) -> std::io::Result<(&Path, usize)> {
        let path = &self.paths[file as usize];
        let contents = std::fs::read(path)?;
        let arena = LocalArena::new();
        let (start, end) = Tables::offset(&arena, path.as_os_str().as_encoded_bytes(), &contents, row);
        let at = if closing { end.saturating_sub(1) } else { start };

        Ok((path, contents[..at.min(contents.len())].split(|&byte| byte == b'\n').count()))
    }
}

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

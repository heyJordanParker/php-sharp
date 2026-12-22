//! The layer of a container image: one gzipped tar of the project under `/app`, as .NET's `PublishContainer` writes the
//! layer of an app.
//!
//! Every entry belongs to the image's user and has time 0, and its mode is `0755` for a folder or an executable file and
//! `0644` for any other, so two builds of an unchanged project give one digest on any machine.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::Digest;
use sha2::Sha256;
use tempfile::NamedTempFile;

/// The folder of the image the project's files go in.
pub const APP_FOLDER: &str = "app";

/// What the layer leaves out of the project's root: its repository and its secrets.
const LEFT_OUT: [&str; 2] = [".git", ".env"];

/// A layer written to a file, with the two digests an image names it by.
pub struct Layer {
    /// The gzipped tar.
    pub file: NamedTempFile,
    /// `sha256:` and the hexadecimal digest of the gzipped tar, which names the blob.
    pub digest: String,
    /// `sha256:` and the hexadecimal digest of the tar, which the image's config lists.
    pub diff_id: String,
    /// The bytes of the gzipped tar.
    pub size: u64,
}

/// A writer that counts and hashes what it passes on.
struct Hashing<W> {
    inner: W,
    hasher: Sha256,
    size: u64,
}

impl<W: Write> Hashing<W> {
    fn new(inner: W) -> Self {
        Self { inner, hasher: Sha256::new(), size: 0 }
    }

    fn finish(self) -> (W, String, u64) {
        (self.inner, format!("sha256:{}", hex(&self.hasher.finalize())), self.size)
    }
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        self.size += written as u64;

        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// The layer of the project in `project`, whose files belong to `user`.
///
/// # Errors
///
/// Returns the text of the first failure to read the project or to write the layer.
pub fn build_layer(project: &Path, user: u32) -> Result<Layer, String> {
    let file = NamedTempFile::new().map_err(|error| format!("Failed to create the layer's file: {error}"))?;
    let compressed = Hashing::new(file);
    let encoder = GzEncoder::new(compressed, Compression::default());
    let mut tar = tar::Builder::new(Hashing::new(encoder));
    tar.mode(tar::HeaderMode::Deterministic);
    append_folder(&mut tar, project, Path::new(APP_FOLDER), user, true)?;
    let tar = tar.into_inner().map_err(|error| format!("Failed to write the layer: {error}"))?;
    let (encoder, diff_id, _) = tar.finish();
    let compressed = encoder.finish().map_err(|error| format!("Failed to compress the layer: {error}"))?;
    let (file, digest, size) = compressed.finish();

    Ok(Layer { file, digest, diff_id, size })
}

/// Appends the folder `folder` as `name`, then its entries in name order, each as `name` and its own name.
fn append_folder<W: Write>(
    tar: &mut tar::Builder<W>,
    folder: &Path,
    name: &Path,
    user: u32,
    is_root: bool,
) -> Result<(), String> {
    append_entry(tar, name, tar::EntryType::Directory, 0o755, user, &mut std::io::empty(), 0)?;
    let mut entries = std::fs::read_dir(folder)
        .map_err(|error| format!("Failed to read {}: {error}", folder.display()))?
        .map(|entry| entry.map_err(|error| format!("Failed to read {}: {error}", folder.display())))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let entry_name = entry.file_name();
        if is_root && LEFT_OUT.iter().any(|left_out| entry_name == *left_out) {
            continue;
        }
        let path = entry.path();
        let target = name.join(&entry_name);
        let unreadable = |error: std::io::Error| format!("Failed to read {}: {error}", path.display());
        let metadata = std::fs::symlink_metadata(&path).map_err(unreadable)?;
        if metadata.is_dir() {
            append_folder(tar, &path, &target, user, false)?;
        } else if metadata.is_symlink() {
            let link = std::fs::read_link(&path).map_err(unreadable)?;
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_mode(0o777);
            header.set_uid(u64::from(user));
            header.set_gid(u64::from(user));
            header.set_mtime(0);
            header.set_size(0);
            tar.append_link(&mut header, &target, &link)
                .map_err(|error| format!("Failed to write {}: {error}", path.display()))?;
        } else if metadata.is_file() {
            let mut source = File::open(&path).map_err(unreadable)?;
            let mode = file_mode(&metadata);
            append_entry(tar, &target, tar::EntryType::Regular, mode, user, &mut source, metadata.len())?;
        }
    }

    Ok(())
}

/// Appends one entry of `size` bytes read from `source`.
fn append_entry<W: Write>(
    tar: &mut tar::Builder<W>,
    name: &Path,
    kind: tar::EntryType,
    mode: u32,
    user: u32,
    source: &mut dyn std::io::Read,
    size: u64,
) -> Result<(), String> {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(kind);
    header.set_mode(mode);
    header.set_uid(u64::from(user));
    header.set_gid(u64::from(user));
    header.set_mtime(0);
    header.set_size(size);
    tar.append_data(&mut header, name, source).map_err(|error| format!("Failed to write {}: {error}", name.display()))
}

/// `0755` for an executable file, `0644` for any other.
fn file_mode(metadata: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;

    if metadata.permissions().mode() & 0o111 == 0 { 0o644 } else { 0o755 }
}

/// The lowercase hexadecimal digits of `bytes`.
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;

    bytes.iter().fold(String::new(), |mut digits, byte| {
        let _ = write!(digits, "{byte:02x}");
        digits
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn project(directory: &Path) {
        std::fs::create_dir_all(directory.join("public/build")).unwrap();
        std::fs::create_dir_all(directory.join(".git")).unwrap();
        std::fs::create_dir_all(directory.join(".sharp")).unwrap();
        std::fs::write(directory.join("public/build/app.js"), "console.log(1);").unwrap();
        std::fs::write(directory.join(".git/HEAD"), "ref").unwrap();
        std::fs::write(directory.join(".env"), "SECRET=1").unwrap();
        std::fs::write(directory.join(".sharp/autoload.php"), "<?php").unwrap();
        std::fs::write(directory.join("sharp.toml"), "[workspace]").unwrap();
    }

    fn entries(layer: &Layer) -> Vec<(String, u64, u64)> {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(File::open(layer.file.path()).unwrap()).read_to_end(&mut decoded).unwrap();
        let mut archive = tar::Archive::new(decoded.as_slice());
        archive
            .entries()
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                let header = entry.header();

                (entry.path().unwrap().to_string_lossy().into_owned(), header.uid().unwrap(), header.mtime().unwrap())
            })
            .collect()
    }

    #[test]
    fn two_builds_of_an_unchanged_project_give_one_digest() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        project(first.path());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        project(second.path());

        let a = build_layer(first.path(), 1000).unwrap();
        let b = build_layer(second.path(), 1000).unwrap();

        assert_eq!(a.digest, b.digest);
        assert_eq!(a.diff_id, b.diff_id);
        assert_eq!(a.size, std::fs::metadata(a.file.path()).unwrap().len());
    }

    #[test]
    fn the_layer_holds_ignored_output_and_leaves_out_the_repository_and_the_secrets() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());

        let layer = build_layer(directory.path(), 0).unwrap();
        let names = entries(&layer).into_iter().map(|entry| entry.0).collect::<Vec<_>>();

        assert!(names.contains(&"app/public/build/app.js".to_owned()));
        assert!(names.contains(&"app/.sharp/autoload.php".to_owned()));
        assert!(!names.iter().any(|name| name.starts_with("app/.git") || name == "app/.env"));
    }

    #[test]
    fn every_entry_belongs_to_the_user_and_has_time_zero() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());

        for (name, user, time) in entries(&build_layer(directory.path(), 1000).unwrap()) {
            assert_eq!((user, time), (1000, 0), "{name}");
        }
    }
}

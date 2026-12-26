//! The layer of a container image: one gzipped tar of the project under `/app`, as .NET's `PublishContainer` writes the
//! layer of an app.
//!
//! Every entry belongs to the image's user and has time 0, and its mode is `0755` for a folder or an executable file and
//! `0644` for any other, so two builds of an unchanged project give one digest on any machine.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use toml_edit::DocumentMut;
use toml_edit::Item;

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::Value;
use serde_json::json;
use sha2::Digest;
use sha2::Sha256;
use tempfile::NamedTempFile;

use super::registry::Client;
use super::registry::Reference;
use super::registry::hex;
use mago_sharp_bridge::unit::COMPILED_FOLDER;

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

/// The layer of the project in `project`, with the folder `compiled` as its `.sharp` folder and without the file
/// `archive` the image is written to, whose files belong to `user`.
///
/// # Errors
///
/// Returns the text of the first failure to read the project or to write the layer.
pub fn build_layer(project: &Path, compiled: &Path, archive: Option<&Path>, user: u32) -> Result<Layer, String> {
    let file = NamedTempFile::new().map_err(|error| format!("Failed to create the layer's file: {error}"))?;
    let compressed = Hashing::new(file);
    let encoder = GzEncoder::new(compressed, Compression::default());
    let mut tar = tar::Builder::new(Hashing::new(encoder));
    tar.mode(tar::HeaderMode::Deterministic);
    let alone = without_the_workspace_root(project)?;
    append_folder(&mut tar, project, Path::new(APP_FOLDER), archive, &alone, user, true)?;
    append_folder(&mut tar, compiled, &Path::new(APP_FOLDER).join(COMPILED_FOLDER), None, &[], user, false)?;
    let tar = tar.into_inner().map_err(|error| format!("Failed to write the layer: {error}"))?;
    let (encoder, diff_id, _) = tar.finish();
    let compressed = encoder.finish().map_err(|error| format!("Failed to compress the layer: {error}"))?;
    let (file, digest, size) = compressed.finish();

    Ok(Layer { file, digest, diff_id, size })
}

/// Each settings file of the project in `project` that names a workspace root, with its text without that key.
///
/// The image holds the project alone, its neighbors copied into `vendor/`, so it has no root above it.
fn without_the_workspace_root(project: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let Some(settings) = mago_database::workspace::settings(project)? else {
        return Ok(Vec::new());
    };
    let mut alone = Vec::new();
    for file in settings.files {
        let mut document = std::fs::read_to_string(&file)
            .map_err(|error| format!("Failed to read {}: {error}", file.display()))?
            .parse::<DocumentMut>()
            .map_err(|error| format!("Failed to parse {}: {error}", file.display()))?;
        let workspace = document.get_mut("workspace").and_then(Item::as_table_like_mut);
        if workspace.and_then(|workspace| workspace.remove("root")).is_some() {
            alone.push((file, document.to_string()));
        }
    }

    Ok(alone)
}

/// Appends the folder `folder` as `name`, then its entries in name order, each as `name` and its own name, and each
/// file that `replaced` names with the text there.
fn append_folder<W: Write>(
    tar: &mut tar::Builder<W>,
    folder: &Path,
    name: &Path,
    archive: Option<&Path>,
    replaced: &[(PathBuf, String)],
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
        if is_root && (entry_name == COMPILED_FOLDER || LEFT_OUT.iter().any(|left_out| entry_name == *left_out)) {
            continue;
        }
        let path = entry.path();
        // What installs a page's npm packages is the build's, and a published app holds no JavaScript beside its pages.
        if archive == Some(path.as_path()) || path.ends_with(mago_packages::npm::FOLDER) {
            continue;
        }
        let target = name.join(&entry_name);
        let unreadable = |error: std::io::Error| format!("Failed to read {}: {error}", path.display());
        let metadata = std::fs::symlink_metadata(&path).map_err(unreadable)?;
        if metadata.is_dir() {
            append_folder(tar, &path, &target, archive, replaced, user, false)?;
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
        } else if let Some((_, text)) = replaced.iter().find(|(file, _)| *file == path) {
            let mode = file_mode(&metadata);
            append_entry(tar, &target, tar::EntryType::Regular, mode, user, &mut text.as_bytes(), text.len() as u64)?;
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

/// The media type of a layer.
pub const LAYER_TYPE: &str = "application/vnd.oci.image.layer.v1.tar+gzip";

/// The media type of an image's config.
pub const CONFIG_TYPE: &str = "application/vnd.oci.image.config.v1+json";

/// The media type of an image's manifest.
pub const MANIFEST_TYPE: &str = "application/vnd.oci.image.manifest.v1+json";

/// The media type of an index, which lists an image for each processor.
pub const INDEX_TYPE: &str = "application/vnd.oci.image.index.v1+json";

/// The time every image says it was made at, so two publishes of an unchanged project give one digest.
const CREATED: &str = "1970-01-01T00:00:00Z";

/// What an image runs on: an operating system and a processor, as `linux/arm64`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Platform {
    pub os: String,
    pub architecture: String,
}

impl Platform {
    /// The platform `text` names, as `linux/amd64`.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text for a name that isn't `os/architecture`.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.split('/').collect::<Vec<_>>().as_slice() {
            [os, architecture] | [os, architecture, _] if !os.is_empty() && !architecture.is_empty() => {
                Ok(Self { os: (*os).to_owned(), architecture: (*architecture).to_owned() })
            }
            _ => Err(format!("`{text}` is no platform. Write it as linux/amd64 or linux/arm64.")),
        }
    }

    /// The platform whose packages the image takes, as `linux-64` for `linux/amd64`.
    #[must_use]
    pub fn packages(&self) -> String {
        let processor = match self.architecture.as_str() {
            "amd64" => "64",
            "arm64" => "aarch64",
            other => other,
        };

        format!("{}-{processor}", self.os)
    }

    /// Linux on this machine's processor.
    #[must_use]
    pub fn this_machine() -> Self {
        let architecture = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };

        Self { os: "linux".to_owned(), architecture: architecture.to_owned() }
    }

    /// Whether code the running `sharp` writes runs on this platform: it is Linux on this machine's processor, and this
    /// machine is Linux too.
    #[must_use]
    pub fn runs_compiled_code(&self) -> bool {
        cfg!(target_os = "linux") && *self == Self::this_machine()
    }
}

impl std::fmt::Display for Platform {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}/{}", self.os, self.architecture)
    }
}

/// A blob an image names: its media type, digest and size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub media_type: String,
    pub digest: String,
    pub size: u64,
}

impl Descriptor {
    /// The descriptor of `bytes`.
    #[must_use]
    pub fn of(media_type: &str, bytes: &[u8]) -> Self {
        Self { media_type: media_type.to_owned(), digest: digest_of(bytes), size: bytes.len() as u64 }
    }

    fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            media_type: value.get("mediaType")?.as_str()?.to_owned(),
            digest: value.get("digest")?.as_str()?.to_owned(),
            size: value.get("size")?.as_u64()?,
        })
    }

    fn to_json(&self) -> Value {
        json!({"mediaType": self.media_type, "digest": self.digest, "size": self.size})
    }
}

/// `sha256:` and the hexadecimal digest of `bytes`.
#[must_use]
pub fn digest_of(bytes: &[u8]) -> String {
    format!("sha256:{}", hex(&Sha256::digest(bytes)))
}

/// The image an app's image is built on, for one platform: its config and the layers it holds.
pub struct Base {
    pub reference: Reference,
    pub config: Value,
    pub layers: Vec<Descriptor>,
}

/// The image `reference` names, for `platform`, read from its registry: only its manifest and its config.
///
/// # Errors
///
/// Returns the refusal's text when the registry can't be reached, has no such image, or holds none for the platform.
pub fn fetch_base(client: &mut Client, reference: &Reference, platform: &Platform) -> Result<Base, String> {
    let mut manifest = client.manifest(reference)?;
    let mut from = reference.clone();
    if manifest.media_type.ends_with("index.v1+json") || manifest.media_type.ends_with("manifest.list.v2+json") {
        let index = parse(&manifest.bytes, reference)?;
        let digest = index
            .get("manifests")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|entry| {
                entry.pointer("/platform/os").and_then(Value::as_str) == Some(&platform.os)
                    && entry.pointer("/platform/architecture").and_then(Value::as_str) == Some(&platform.architecture)
            })
            .and_then(|entry| entry.get("digest")?.as_str().map(str::to_owned))
            .ok_or_else(|| format!("{reference} has no image for {platform}."))?;
        from = reference.with_reference(&digest);
        manifest = client.manifest(&from)?;
    }
    let image = parse(&manifest.bytes, reference)?;
    let config = image
        .get("config")
        .and_then(Descriptor::from_json)
        .ok_or_else(|| format!("{reference} has no config for {platform}."))?;
    let config = parse(&client.blob_bytes(&from, &config.digest)?, reference)?;
    let layers = image
        .get("layers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|layer| Descriptor::from_json(layer).ok_or_else(|| format!("{reference} lists a layer with no digest.")))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Base { reference: reference.clone(), config, layers })
}

fn parse(bytes: &[u8], reference: &Reference) -> Result<Value, String> {
    serde_json::from_slice(bytes).map_err(|error| format!("{reference} sent JSON that can't be read: {error}"))
}

/// What an image runs and how it starts.
pub struct Run<'a> {
    pub user: u32,
    pub env: &'a [(String, String)],
    pub labels: &'a [(String, String)],
    pub ports: &'a [u16],
    pub command: &'a [String],
}

/// One image for one platform: its config and its manifest, which name the base's layers and the app's layer.
pub struct Image {
    pub platform: Platform,
    pub config: Vec<u8>,
    pub manifest: Vec<u8>,
    pub layers: Vec<Descriptor>,
}

impl Image {
    /// The base's config with the app on it: the working folder, the user, the variables, the ports, the labels and the
    /// command, and the app's layer after the base's.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the base's config isn't the JSON object an image's config is.
    pub fn build(base: &Base, platform: &Platform, layer: &Layer, run: &Run) -> Result<Self, String> {
        let reference = &base.reference;
        let mut config = base.config.clone();
        let root = object(&mut config, reference)?;
        root.insert("architecture".to_owned(), json!(platform.architecture));
        root.insert("os".to_owned(), json!(platform.os));
        root.insert("created".to_owned(), json!(CREATED));
        let settings = child(root, "config", json!({}), reference)?;
        settings.insert("WorkingDir".to_owned(), json!(format!("/{APP_FOLDER}")));
        settings.insert("Cmd".to_owned(), json!(run.command));
        settings.remove("Entrypoint");
        if run.user != 0 {
            settings.insert("User".to_owned(), json!(run.user.to_string()));
        }
        let mut env = settings
            .get("Env")
            .and_then(Value::as_array)
            .map(|entries| entries.iter().filter_map(|entry| entry.as_str().map(str::to_owned)).collect::<Vec<_>>())
            .unwrap_or_default();
        for (name, value) in run.env {
            env.retain(|entry| !entry.starts_with(&format!("{name}=")));
            env.push(format!("{name}={value}"));
        }
        if !env.is_empty() {
            settings.insert("Env".to_owned(), json!(env));
        }
        if !run.ports.is_empty() {
            let ports = child(settings, "ExposedPorts", json!({}), reference)?;
            for port in run.ports {
                ports.insert(format!("{port}/tcp"), json!({}));
            }
        }
        if !run.labels.is_empty() {
            let labels = child(settings, "Labels", json!({}), reference)?;
            for (name, value) in run.labels {
                labels.insert(name.clone(), json!(value));
            }
        }
        let rootfs = child(root, "rootfs", json!({"type": "layers", "diff_ids": []}), reference)?;
        let mut diff_ids = rootfs.get("diff_ids").and_then(Value::as_array).cloned().unwrap_or_default();
        diff_ids.push(json!(layer.diff_id));
        rootfs.insert("diff_ids".to_owned(), Value::Array(diff_ids));
        let mut history = root.get("history").and_then(Value::as_array).cloned().unwrap_or_default();
        history.push(json!({"created": CREATED, "created_by": "sharp publish --container"}));
        root.insert("history".to_owned(), Value::Array(history));
        let config =
            serde_json::to_vec(&config).map_err(|error| format!("Failed to write the image's config: {error}"))?;

        let mut layers = base.layers.clone();
        layers.push(Descriptor { media_type: LAYER_TYPE.to_owned(), digest: layer.digest.clone(), size: layer.size });
        let manifest = json!({
            "schemaVersion": 2,
            "mediaType": MANIFEST_TYPE,
            "config": Descriptor::of(CONFIG_TYPE, &config).to_json(),
            "layers": layers.iter().map(Descriptor::to_json).collect::<Vec<_>>(),
        });
        let manifest =
            serde_json::to_vec(&manifest).map_err(|error| format!("Failed to write the image's manifest: {error}"))?;

        Ok(Self { platform: platform.clone(), config, manifest, layers })
    }

    #[must_use]
    pub fn config_descriptor(&self) -> Descriptor {
        Descriptor::of(CONFIG_TYPE, &self.config)
    }

    #[must_use]
    pub fn manifest_descriptor(&self) -> Descriptor {
        Descriptor::of(MANIFEST_TYPE, &self.manifest)
    }
}

fn object<'a>(value: &'a mut Value, reference: &Reference) -> Result<&'a mut serde_json::Map<String, Value>, String> {
    value.as_object_mut().ok_or_else(|| format!("{reference} has a config that is no JSON object."))
}

fn child<'a>(
    parent: &'a mut serde_json::Map<String, Value>,
    key: &str,
    default: Value,
    reference: &Reference,
) -> Result<&'a mut serde_json::Map<String, Value>, String> {
    object(parent.entry(key).or_insert(default), reference)
}

/// What a tag names: the one image, or an index of an image for each platform.
pub struct Published {
    pub media_type: &'static str,
    pub bytes: Vec<u8>,
}

impl Published {
    /// The manifest of the one image, or the index of the several.
    ///
    /// # Errors
    ///
    /// Returns the refusal's text when the index can't be written.
    pub fn of(images: &[Image]) -> Result<Self, String> {
        if let [image] = images {
            return Ok(Self { media_type: MANIFEST_TYPE, bytes: image.manifest.clone() });
        }
        let manifests = images
            .iter()
            .map(|image| {
                let mut entry = image.manifest_descriptor().to_json();
                entry["platform"] = json!({"architecture": image.platform.architecture, "os": image.platform.os});

                entry
            })
            .collect::<Vec<_>>();
        let index = json!({"schemaVersion": 2, "mediaType": INDEX_TYPE, "manifests": manifests});

        let bytes = serde_json::to_vec(&index).map_err(|error| format!("Failed to write the index: {error}"))?;

        Ok(Self { media_type: INDEX_TYPE, bytes })
    }

    #[must_use]
    pub fn descriptor(&self) -> Descriptor {
        Descriptor::of(self.media_type, &self.bytes)
    }
}

/// Writes the images as an OCI image layout in a tar at `destination`, each tag naming what `published` is, which Docker
/// and Podman load. `layer_file` gives the file of a base layer by its descriptor.
///
/// # Errors
///
/// Returns the refusal's text when a file can't be written, or a base layer's file can't be given.
pub fn write_archive(
    destination: &Path,
    images: &[Image],
    app_layers: &[Layer],
    published: &Published,
    repository: &str,
    tags: &[String],
    layer_file: &mut dyn FnMut(&Descriptor) -> Result<std::path::PathBuf, String>,
) -> Result<(), String> {
    let failed = |error: std::io::Error| format!("Failed to write {}: {error}", destination.display());
    let mut tar = tar::Builder::new(File::create(destination).map_err(failed)?);
    tar.mode(tar::HeaderMode::Deterministic);
    let mut written = mago_hash::HashSet::default();
    let bytes = |tar: &mut tar::Builder<File>, name: &str, content: &[u8]| -> Result<(), String> {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        header.set_size(content.len() as u64);
        header.set_mtime(0);
        tar.append_data(&mut header, name, content).map_err(failed)
    };
    bytes(&mut tar, "oci-layout", br#"{"imageLayoutVersion":"1.0.0"}"#)?;
    let top = published.descriptor();
    let mut blobs = vec![(top.digest.clone(), published.bytes.clone())];
    if images.len() > 1 {
        for image in images {
            blobs.push((image.manifest_descriptor().digest, image.manifest.clone()));
        }
    }
    for image in images {
        blobs.push((image.config_descriptor().digest, image.config.clone()));
    }
    for (digest, content) in blobs {
        if written.insert(digest.clone()) {
            bytes(&mut tar, &blob_path(&digest), &content)?;
        }
    }
    let mut file = |tar: &mut tar::Builder<File>, digest: &str, path: &Path| -> Result<(), String> {
        if written.insert(digest.to_owned()) {
            let mut source = File::open(path).map_err(|error| format!("Failed to read {}: {error}", path.display()))?;
            let mut header = tar::Header::new_gnu();
            header.set_mode(0o644);
            header.set_size(source.metadata().map_err(failed)?.len());
            header.set_mtime(0);
            tar.append_data(&mut header, blob_path(digest), &mut source).map_err(failed)?;
        }

        Ok(())
    };
    for layer in app_layers {
        file(&mut tar, &layer.digest, layer.file.path())?;
    }
    for image in images {
        for descriptor in &image.layers {
            if app_layers.iter().all(|layer| layer.digest != descriptor.digest) {
                let path = layer_file(descriptor)?;
                file(&mut tar, &descriptor.digest, &path)?;
            }
        }
    }
    let manifests = tags
        .iter()
        .map(|tag| {
            let name = Reference::parse(&format!("{repository}:{tag}"))?.to_string();
            let mut entry = top.to_json();
            entry["annotations"] = json!({
                "org.opencontainers.image.ref.name": format!("{repository}:{tag}"),
                "io.containerd.image.name": name,
            });

            Ok(entry)
        })
        .collect::<Result<Vec<_>, String>>()?;
    let index = json!({"schemaVersion": 2, "mediaType": INDEX_TYPE, "manifests": manifests});
    let index = serde_json::to_vec(&index).map_err(|error| format!("Failed to write the index: {error}"))?;
    bytes(&mut tar, "index.json", &index)?;
    tar.finish().map_err(failed)
}

/// The path of the blob `digest` in an OCI image layout.
#[must_use]
pub fn blob_path(digest: &str) -> String {
    format!("blobs/sha256/{}", digest.trim_start_matches("sha256:"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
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
    fn an_archive_written_into_the_project_is_left_out_of_the_layer() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());
        let compiled = directory.path().join(".sharp");
        let archive = directory.path().join("public/shop.tar");

        let first = build_layer(directory.path(), &compiled, Some(&archive), 0).unwrap();
        std::fs::write(&archive, "the last publish").unwrap();
        let second = build_layer(directory.path(), &compiled, Some(&archive), 0).unwrap();

        assert_eq!(first.digest, second.digest);
        assert!(entries(&second).iter().all(|(name, _, _)| !name.ends_with("shop.tar")));
    }

    #[test]
    fn the_layer_holds_no_package_of_npm() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());
        std::fs::create_dir_all(directory.path().join("vendor/.npm/node_modules")).unwrap();
        std::fs::write(directory.path().join("vendor/.npm/node_modules/zod.js"), "export {}").unwrap();

        let layer = build_layer(directory.path(), &directory.path().join(".sharp"), None, 0).unwrap();

        assert!(entries(&layer).iter().all(|(name, _, _)| !name.contains(".npm")));
    }

    #[test]
    fn the_layer_holds_the_published_folder_as_its_compiled_folder() {
        let directory = tempfile::tempdir().unwrap();
        let published = tempfile::tempdir().unwrap();
        project(directory.path());
        std::fs::write(published.path().join("classes.php"), "<?php").unwrap();

        let layer = build_layer(directory.path(), published.path(), None, 0).unwrap();

        let names = entries(&layer).into_iter().map(|(name, _, _)| name).collect::<Vec<_>>();
        assert!(names.contains(&"app/.sharp/classes.php".to_owned()));
        assert!(!names.contains(&"app/.sharp/autoload.php".to_owned()));
    }

    #[test]
    fn two_builds_of_an_unchanged_project_give_one_digest() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        project(first.path());
        project(second.path());
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        File::options()
            .write(true)
            .open(second.path().join("public/build/app.js"))
            .unwrap()
            .set_modified(later)
            .unwrap();

        let a = build_layer(first.path(), &first.path().join(".sharp"), None, 1000).unwrap();
        let b = build_layer(second.path(), &second.path().join(".sharp"), None, 1000).unwrap();

        assert_eq!(a.digest, b.digest);
        assert_eq!(a.diff_id, b.diff_id);
        assert_eq!(a.size, std::fs::metadata(a.file.path()).unwrap().len());
    }

    #[test]
    fn the_layer_holds_ignored_output_and_leaves_out_the_repository_and_the_secrets() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());

        let layer = build_layer(directory.path(), &directory.path().join(".sharp"), None, 0).unwrap();
        let names = entries(&layer).into_iter().map(|entry| entry.0).collect::<Vec<_>>();

        assert!(names.contains(&"app/public/build/app.js".to_owned()));
        assert!(names.contains(&"app/.sharp/autoload.php".to_owned()));
        assert!(!names.iter().any(|name| name.starts_with("app/.git") || name == "app/.env"));
    }

    #[test]
    fn a_members_layer_names_no_workspace_root() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());
        std::fs::create_dir(directory.path().join("config")).unwrap();
        std::fs::write(directory.path().join("sharp.toml"), "include = [\"config/name.toml\"]\n\n[server]\n").unwrap();
        std::fs::write(
            directory.path().join("config/name.toml"),
            "[workspace]\nname = \"app/api\"\nroot = \"../..\"\n",
        )
        .unwrap();

        let layer = build_layer(directory.path(), &directory.path().join(".sharp"), None, 0).unwrap();

        assert_eq!(content(&layer, "app/config/name.toml"), "[workspace]\nname = \"app/api\"\n");
        assert_eq!(content(&layer, "app/sharp.toml"), "include = [\"config/name.toml\"]\n\n[server]\n");
    }

    fn content(layer: &Layer, name: &str) -> String {
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(File::open(layer.file.path()).unwrap()).read_to_end(&mut decoded).unwrap();
        let mut archive = tar::Archive::new(decoded.as_slice());
        let mut entry = archive
            .entries()
            .unwrap()
            .map(Result::unwrap)
            .find(|entry| entry.path().unwrap().to_string_lossy() == name)
            .unwrap();
        let mut content = String::new();
        entry.read_to_string(&mut content).unwrap();

        content
    }

    #[test]
    fn every_entry_belongs_to_the_user_and_has_time_zero() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());

        for (name, user, time) in
            entries(&build_layer(directory.path(), &directory.path().join(".sharp"), None, 1000).unwrap())
        {
            assert_eq!((user, time), (1000, 0), "{name}");
        }
    }

    fn base() -> Base {
        Base {
            reference: Reference::parse("localhost:5000/x/base:1").unwrap(),
            config: json!({
                "architecture": "arm64",
                "config": {"Env": ["PATH=/usr/bin", "A=1"], "Cmd": ["bash"], "Entrypoint": ["entry"]},
                "rootfs": {"type": "layers", "diff_ids": ["sha256:aa"]},
                "history": [{"created_by": "base"}],
            }),
            layers: vec![Descriptor { media_type: LAYER_TYPE.to_owned(), digest: "sha256:bb".to_owned(), size: 3 }],
        }
    }

    fn run<'a>(env: &'a [(String, String)], command: &'a [String]) -> Run<'a> {
        Run { user: 1000, env, labels: &[], ports: &[8080], command }
    }

    #[test]
    fn an_image_is_the_base_with_the_app_on_it() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());
        let layer = build_layer(directory.path(), &directory.path().join(".sharp"), None, 1000).unwrap();
        let env = [("A".to_owned(), "2".to_owned()), ("B".to_owned(), "3".to_owned())];
        let command = ["sharp".to_owned(), "run".to_owned()];

        let image =
            Image::build(&base(), &Platform::parse("linux/arm64").unwrap(), &layer, &run(&env, &command)).unwrap();

        let config: Value = serde_json::from_slice(&image.config).unwrap();
        assert_eq!(config["config"]["Env"], json!(["PATH=/usr/bin", "A=2", "B=3"]));
        assert_eq!(config["config"]["Cmd"], json!(["sharp", "run"]));
        assert_eq!(config["config"]["User"], json!("1000"));
        assert_eq!(config["config"]["WorkingDir"], json!("/app"));
        assert_eq!(config["config"]["ExposedPorts"], json!({"8080/tcp": {}}));
        assert!(config["config"].get("Entrypoint").is_none());
        assert_eq!(config["rootfs"]["diff_ids"], json!(["sha256:aa", layer.diff_id]));
        let manifest: Value = serde_json::from_slice(&image.manifest).unwrap();
        assert_eq!(manifest["layers"][0]["digest"], json!("sha256:bb"));
        assert_eq!(manifest["layers"][1]["digest"], json!(layer.digest));
        assert_eq!(manifest["config"]["digest"], json!(image.config_descriptor().digest));
    }

    #[test]
    fn two_images_of_an_unchanged_project_have_one_digest() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());
        let layer = build_layer(directory.path(), &directory.path().join(".sharp"), None, 0).unwrap();
        let command = ["sharp".to_owned()];
        let platform = Platform::parse("linux/amd64").unwrap();

        let first = Image::build(&base(), &platform, &layer, &run(&[], &command)).unwrap();
        let second = Image::build(&base(), &platform, &layer, &run(&[], &command)).unwrap();

        assert_eq!(first.manifest_descriptor().digest, second.manifest_descriptor().digest);
    }

    #[test]
    fn an_archive_is_an_image_layout_that_names_the_image_by_each_tag() {
        let directory = tempfile::tempdir().unwrap();
        project(directory.path());
        let layer = build_layer(directory.path(), &directory.path().join(".sharp"), None, 0).unwrap();
        let mut bare = base();
        bare.layers.clear();
        let command = ["sharp".to_owned()];
        let images =
            [Image::build(&bare, &Platform::parse("linux/arm64").unwrap(), &layer, &run(&[], &command)).unwrap()];
        let published = Published::of(&images).unwrap();
        let archive = directory.path().join("shop.tar");
        let tags = ["1.0.0".to_owned(), "latest".to_owned()];

        write_archive(&archive, &images, std::slice::from_ref(&layer), &published, "shop", &tags, &mut |_| {
            Err("no base layer".to_owned())
        })
        .unwrap();

        let mut tar = tar::Archive::new(File::open(&archive).unwrap());
        let mut names = Vec::new();
        let mut index = String::new();
        for entry in tar.entries().unwrap() {
            let mut entry = entry.unwrap();
            names.push(entry.path().unwrap().to_string_lossy().into_owned());
            if names.last().is_some_and(|name| name == "index.json") {
                entry.read_to_string(&mut index).unwrap();
            }
        }
        assert!(names.contains(&"oci-layout".to_owned()));
        assert!(names.contains(&blob_path(&published.descriptor().digest)));
        assert!(names.contains(&blob_path(&layer.digest)));
        assert!(names.contains(&blob_path(&images[0].config_descriptor().digest)));
        assert!(index.contains("\"shop:1.0.0\"") && index.contains("\"shop:latest\""));
        assert!(index.contains("\"docker.io/library/shop:latest\""));
    }
}

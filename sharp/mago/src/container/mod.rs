//! `sharp publish --container`: builds a container image of the project with no Dockerfile and no Docker, as .NET's
//! `dotnet publish -t:PublishContainer` does, and pushes it to a registry, loads it into Docker or Podman, or writes it
//! to a file.

pub mod engine;
pub mod image;
pub mod registry;

use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;

use self::engine::Engine;
use self::image::Descriptor;
use self::image::Image;
use self::image::Layer;
use self::image::Platform;
use self::image::Published;
use self::image::Run;
use self::registry::Client;
use self::registry::DockerConfig;
use self::registry::Reference;

/// The repository of the engine image, which an image is built on unless `base-image` names another.
const ENGINE_IMAGE: &str = "ghcr.io/heyjordanparker/php-sharp";

/// The port a web app's image listens on when nothing names another.
const DEFAULT_PORT: u16 = 8080;

/// What the command line asks for, which wins over `sharp.toml`'s `[container]`.
#[derive(Debug, Default)]
pub struct Options {
    pub registry: Option<String>,
    pub tags: Vec<String>,
    pub platforms: Vec<String>,
    pub archive: Option<PathBuf>,
    /// The app's own program, from its folder, where the build compiled one for this machine.
    pub program: Option<String>,
}

/// The image's settings, from the command line, `sharp.toml` and their defaults.
#[derive(Debug)]
struct Settings {
    repository: String,
    registry: Option<String>,
    tags: Vec<String>,
    base: String,
    platforms: Vec<Platform>,
    ports: Vec<u16>,
    user: u32,
    env: Vec<(String, String)>,
    labels: Vec<(String, String)>,
    listen: Option<String>,
    web: bool,
    program: Option<String>,
}

impl Settings {
    /// The settings of the project whose manifest is `manifest`, a web app when `web`, built by the `sharp` of `version`.
    fn of(manifest: &Value, web: bool, options: &Options, version: &str) -> Result<Self, String> {
        let container = manifest.pointer("/extra/sharp/container");
        let text = |key: &str| -> Result<Option<String>, String> {
            match container.and_then(|container| container.get(key)) {
                None => Ok(None),
                Some(Value::String(text)) => Ok(Some(text.clone())),
                Some(_) => Err(format!("sharp.toml's [container] {key} is a string.")),
            }
        };
        let list = |key: &str| -> Result<Option<Vec<String>>, String> {
            match container.and_then(|container| container.get(key)) {
                None => Ok(None),
                Some(Value::Array(entries)) => entries
                    .iter()
                    .map(|entry| entry.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
                    .map(Some)
                    .ok_or_else(|| format!("sharp.toml's [container] {key} is a list of strings.")),
                Some(_) => Err(format!("sharp.toml's [container] {key} is a list of strings.")),
            }
        };
        let pairs = |key: &str| -> Result<Vec<(String, String)>, String> {
            match container.and_then(|container| container.get(key)) {
                None => Ok(Vec::new()),
                Some(Value::Object(entries)) => entries
                    .iter()
                    .map(|(name, value)| value.as_str().map(|value| (name.clone(), value.to_owned())))
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| format!("sharp.toml's [container] {key} holds strings.")),
                Some(_) => Err(format!("sharp.toml's [container] {key} is a table of strings.")),
            }
        };
        let name = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
        let repository = match text("repository")? {
            Some(repository) => repository,
            None => name.rsplit('/').next().unwrap_or(name).to_lowercase(),
        };
        let tags = if options.tags.is_empty() {
            list("tags")?.unwrap_or_else(|| vec!["latest".to_owned()])
        } else {
            options.tags.clone()
        };
        let platform_names = if options.platforms.is_empty() {
            list("platforms")?.unwrap_or_default()
        } else {
            options.platforms.iter().flat_map(|names| names.split(',')).map(str::to_owned).collect()
        };
        let platforms = if platform_names.is_empty() {
            vec![Platform::this_machine()]
        } else {
            platform_names.iter().map(|name| Platform::parse(name)).collect::<Result<Vec<_>, _>>()?
        };
        let listen = manifest.pointer("/extra/sharp/server/listen").and_then(Value::as_str).map(str::to_owned);
        let ports = match container.and_then(|container| container.get("ports")) {
            None => {
                let listened = listen.as_deref().and_then(|listen| listen.rsplit(':').next()?.parse().ok());
                if web { vec![listened.unwrap_or(DEFAULT_PORT)] } else { Vec::new() }
            }
            Some(Value::Array(ports)) => ports
                .iter()
                .map(|port| port.as_u64().and_then(|port| u16::try_from(port).ok()))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| "sharp.toml's [container] ports is a list of port numbers.".to_owned())?,
            Some(_) => return Err("sharp.toml's [container] ports is a list of port numbers.".to_owned()),
        };
        let user = match container.and_then(|container| container.get("user")) {
            None => 0,
            Some(user) => user
                .as_u64()
                .and_then(|user| u32::try_from(user).ok())
                .ok_or_else(|| "sharp.toml's [container] user is a number.".to_owned())?,
        };

        Ok(Self {
            repository,
            registry: options.registry.clone().or(text("registry")?),
            tags,
            base: text("base-image")?.unwrap_or_else(|| format!("{ENGINE_IMAGE}:{version}")),
            platforms,
            ports,
            user,
            env: pairs("env")?,
            labels: pairs("labels")?,
            listen,
            web,
            program: options.program.clone(),
        })
    }

    /// What the container runs on `platform`: the program that serves a web app or runs a console app, which starts from
    /// the code `sharp publish` wrote where this `sharp` can write code for the platform, and compiles the app first
    /// everywhere else.
    fn command(&self, platform: &Platform) -> Vec<String> {
        if let Some(program) = &self.program {
            let port = self.ports.first().copied().unwrap_or(DEFAULT_PORT);
            let listen = self.listen.clone().unwrap_or_else(|| format!("0.0.0.0:{port}"));

            return vec![format!("/{}/{program}", image::APP_FOLDER), "--listen".to_owned(), listen];
        }
        let mut command = vec!["sharp".to_owned(), "run".to_owned()];
        if platform.runs_compiled_code() {
            command.push("--no-build".to_owned());
        }
        if self.web && self.listen.is_none() {
            let port = self.ports.first().copied().unwrap_or(DEFAULT_PORT);
            command.extend(["--urls".to_owned(), format!("http://0.0.0.0:{port}")]);
        }

        command
    }
}

/// Builds the image of the project in `workspace`, whose published `.sharp` folder is `compiled`, and sends it where
/// `options` and `sharp.toml` say. `install` puts in `vendor/` the packages of the platform it is given, before that
/// platform's image takes them. Returns the lines to print.
///
/// # Errors
///
/// Returns the refusal's text.
pub fn publish(
    workspace: &Path,
    compiled: &Path,
    options: &Options,
    install: impl Fn(&str) -> Result<(), String>,
) -> Result<Vec<String>, String> {
    let manifest = mago_database::project::read_sharp_toml(workspace)?.ok_or_else(|| {
        "sharp publish --container reads sharp.toml, and this project has none. Run `sharp init`.".to_owned()
    })?;
    let web = workspace.join("app/Web.sharp").is_file();
    let settings = Settings::of(&manifest, web, options, crate::consts::VERSION)?;
    if settings.program.is_some()
        && let Some(other) = settings.platforms.iter().find(|platform| !platform.runs_compiled_code())
    {
        return Err(format!(
            "An app whose pages run in the browser is compiled for this machine alone. Publish it on {other} for {other}."
        ));
    }
    let engine = if settings.registry.is_none() && options.archive.is_none() {
        let engine = Engine::find().ok_or_else(|| {
            format!(
                "No Docker or Podman runs here. Name a registry with --registry, or a file with --archive {}.tar.",
                settings.repository
            )
        })?;
        if settings.platforms.len() > 1 {
            return Err(format!(
                "{} holds one platform. Name a registry with --registry, or one platform with --platform.",
                engine.name()
            ));
        }

        Some(engine)
    } else {
        None
    };

    let mut client = Client::new(DockerConfig::read());
    let base = Reference::parse(&settings.base)?;
    let archive = options.archive.as_deref().map(resolved).transpose()?;
    let mut layers = Vec::new();
    let mut images = Vec::new();
    for platform in &settings.platforms {
        let from = image::fetch_base(&mut client, &base, platform)?;
        let command = settings.command(platform);
        install(&platform.packages())?;
        let layer = image::build_layer(workspace, compiled, archive.as_deref(), settings.user)?;
        let run = Run {
            user: settings.user,
            env: &settings.env,
            labels: &settings.labels,
            ports: &settings.ports,
            command: &command,
        };
        images.push(Image::build(&from, platform, &layer, &run)?);
        layers.push(layer);
    }
    let published = Published::of(&images)?;
    let cache = cache_folder()?;
    let platforms = join_and(settings.platforms.iter().map(ToString::to_string).collect());
    let mut lines = Vec::new();
    if let Some(destination) = &options.archive {
        let mut layer_file = |descriptor: &Descriptor| cached(&mut client, &base, descriptor, &cache);
        image::write_archive(
            destination,
            &images,
            &layers,
            &published,
            &settings.repository,
            &settings.tags,
            &mut layer_file,
        )?;
        lines.push(format!(
            "Wrote {} with {} for {platforms}.",
            destination.display(),
            join_and(settings.tags.iter().map(|tag| format!("{}:{tag}", settings.repository)).collect())
        ));
    }
    if let Some(registry) = &settings.registry {
        let pushed = push(&mut client, registry, &settings, &images, &layers, &published, &base, &cache)?;
        lines.push(format!("Pushed {} for {platforms}.", join_and(pushed)));
    }
    if let Some(engine) = engine {
        let file = tempfile::Builder::new()
            .suffix(".tar")
            .tempfile()
            .map_err(|error| format!("Failed to create the image's file: {error}"))?;
        let mut layer_file = |descriptor: &Descriptor| cached(&mut client, &base, descriptor, &cache);
        image::write_archive(
            file.path(),
            &images,
            &layers,
            &published,
            &settings.repository,
            &settings.tags,
            &mut layer_file,
        )?;
        engine.load(file.path())?;
        let name = match settings.tags.first().map(String::as_str) {
            Some("latest") | None => settings.repository.clone(),
            Some(tag) => format!("{}:{tag}", settings.repository),
        };
        let ports = settings.ports.iter().map(|port| format!("-p {port}:{port} ")).collect::<String>();
        lines.push(format!("Built {name} on {}, {platforms}.", settings.base));
        lines.push(format!("Loaded it into {}. Run it with: {} run {ports}{name}", engine.name(), engine.program()));
    }
    for platform in settings.platforms.iter().filter(|platform| !platform.runs_compiled_code()) {
        lines.push(format!(
            "{platform} compiles the app when a container starts, since this machine can't write its code."
        ));
        lines.push(format!("Publish on {platform} to ship it compiled."));
    }

    Ok(lines)
}

/// The path of the file `path` with its folder's links followed, as the project's own path has them.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let folder = folder.canonicalize().map_err(|error| format!("Failed to write {}: {error}", path.display()))?;

    Ok(path.file_name().map_or(folder.clone(), |name| folder.join(name)))
}

/// Sends the images to the registry `registry`, as `host` or `host/namespace`, and returns the references it pushed.
#[allow(clippy::too_many_arguments)]
fn push(
    client: &mut Client,
    registry: &str,
    settings: &Settings,
    images: &[Image],
    app_layers: &[Layer],
    published: &Published,
    base: &Reference,
    cache: &Path,
) -> Result<Vec<String>, String> {
    let (host, repository) = match registry.split_once('/') {
        Some((host, namespace)) => (host, format!("{namespace}/{}", settings.repository)),
        None => (registry, settings.repository.clone()),
    };
    let target = Reference { registry: host.to_owned(), repository, reference: "latest".to_owned() };
    for image in images {
        let based = |descriptor: &&Descriptor| app_layers.iter().all(|layer| layer.digest != descriptor.digest);
        for descriptor in image.layers.iter().filter(based) {
            if client.has_blob(&target, &descriptor.digest)? {
                continue;
            }
            if target.registry == base.registry && client.mount(&target, &descriptor.digest, base)? {
                continue;
            }
            let path = cached(client, base, descriptor, cache)?;
            client.upload(&target, &descriptor.digest, &path, descriptor.size)?;
        }
    }
    for layer in app_layers {
        if !client.has_blob(&target, &layer.digest)? {
            client.upload(&target, &layer.digest, layer.file.path(), layer.size)?;
        }
    }
    for image in images {
        let config = image.config_descriptor();
        if client.has_blob(&target, &config.digest)? {
            continue;
        }
        let file = tempfile::NamedTempFile::new().map_err(|error| format!("Failed to create a file: {error}"))?;
        std::fs::write(file.path(), &image.config).map_err(|error| format!("Failed to write a file: {error}"))?;
        client.upload(&target, &config.digest, file.path(), config.size)?;
    }
    if images.len() > 1 {
        for image in images {
            let manifest = image.manifest_descriptor();
            client.put_manifest(&target.with_reference(&manifest.digest), &manifest.media_type, &image.manifest)?;
        }
    }
    let mut pushed = Vec::new();
    for tag in &settings.tags {
        let reference = target.with_reference(tag);
        client.put_manifest(&reference, published.media_type, &published.bytes)?;
        pushed.push(reference.to_string());
    }

    Ok(pushed)
}

/// The file of the base layer `descriptor`, which the cache keeps once it has been downloaded from `base`.
fn cached(client: &mut Client, base: &Reference, descriptor: &Descriptor, cache: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(cache).map_err(|error| format!("Failed to create {}: {error}", cache.display()))?;
    let path = cache.join(descriptor.digest.replace(':', "-"));
    if !path.is_file() {
        let part = path.with_extension("part");
        client.download(base, &descriptor.digest, &part)?;
        std::fs::rename(&part, &path).map_err(|error| format!("Failed to write {}: {error}", path.display()))?;
    }

    Ok(path)
}

/// The folder the layers of base images are kept in.
fn cache_folder() -> Result<PathBuf, String> {
    let root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))
        .ok_or_else(|| "There is no cache folder: set HOME or XDG_CACHE_HOME.".to_owned())?;

    Ok(root.join("php-sharp").join("container"))
}

/// `a`, `a and b`, or `a, b and c`.
fn join_and(mut names: Vec<String>) -> String {
    match names.pop() {
        None => String::new(),
        Some(last) if names.is_empty() => last,
        Some(last) => format!("{} and {last}", names.join(", ")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use serde_json::json;

    use super::*;

    fn manifest(container: &Value) -> Value {
        json!({"name": "acme/Shop", "extra": {"sharp": {"container": container}}})
    }

    #[test]
    fn a_web_app_with_no_settings_is_the_shop_on_the_engine_image_at_the_default_port() {
        let settings = Settings::of(&json!({"name": "acme/Shop"}), true, &Options::default(), "0.24.102").unwrap();
        let command = settings.command(&Platform::parse("linux/amd64").unwrap());

        assert_eq!(settings.repository, "shop");
        assert_eq!(settings.tags, ["latest"]);
        assert_eq!(settings.base, "ghcr.io/heyjordanparker/php-sharp:0.24.102");
        assert_eq!(settings.ports, [8080]);
        assert!(command.ends_with(&["--urls".to_owned(), "http://0.0.0.0:8080".to_owned()]));
    }

    #[test]
    fn a_console_app_has_no_port_and_a_listen_address_gives_a_web_app_its_port_and_no_urls() {
        let console = Settings::of(&json!({"name": "acme/tool"}), false, &Options::default(), "1").unwrap();
        let listening = json!({"name": "acme/shop", "extra": {"sharp": {"server": {"listen": "0.0.0.0:3000"}}}});
        let web = Settings::of(&listening, true, &Options::default(), "1").unwrap();

        assert!(console.ports.is_empty());
        assert_eq!(web.ports, [3000]);
        assert!(!web.command(&Platform::this_machine()).contains(&"--urls".to_owned()));
    }

    #[test]
    fn a_container_runs_the_app_s_own_program_where_the_build_wrote_one() {
        let options = Options { program: Some("bin/linux-64/shop".to_owned()), ..Options::default() };

        let settings = Settings::of(&json!({"name": "a/shop"}), true, &options, "1").unwrap();

        assert_eq!(settings.command(&Platform::this_machine()), ["/app/bin/linux-64/shop", "--listen", "0.0.0.0:8080"]);
    }

    #[test]
    fn the_command_line_wins_over_sharp_toml() {
        let container = json!({"registry": "ghcr.io/acme", "tags": ["1.0.0"], "user": 1000, "env": {"A": "b"}});
        let options = Options {
            registry: Some("localhost:5000".to_owned()),
            tags: vec!["2.0.0".to_owned()],
            platforms: vec!["linux/amd64,linux/arm64".to_owned()],
            archive: None,
            program: None,
        };

        let settings = Settings::of(&manifest(&container), false, &options, "1").unwrap();

        assert_eq!(settings.registry.as_deref(), Some("localhost:5000"));
        assert_eq!(settings.tags, ["2.0.0"]);
        assert_eq!(settings.platforms.len(), 2);
        assert_eq!(settings.user, 1000);
        assert_eq!(settings.env, [("A".to_owned(), "b".to_owned())]);
    }

    #[test]
    fn a_platform_that_is_not_an_os_and_a_processor_is_refused() {
        let options = Options { platforms: vec!["arm64".to_owned()], ..Options::default() };

        let refusal = Settings::of(&json!({"name": "a/b"}), false, &options, "1").unwrap_err();

        assert_eq!(refusal, "`arm64` is no platform. Write it as linux/amd64 or linux/arm64.");
    }

    #[test]
    fn names_join_with_commas_and_one_and() {
        assert_eq!(join_and(vec!["a".to_owned(), "b".to_owned(), "c".to_owned()]), "a, b and c");
        assert_eq!(join_and(vec!["a".to_owned(), "b".to_owned()]), "a and b");
    }
}

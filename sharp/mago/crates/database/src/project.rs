//! A PHP# project's file, `sharp.toml`, and the one parsed manifest every part of the compiler reads.
//!
//! The project's settings sit in `sharp.toml`, as a Rust project's sit in `Cargo.toml`: `[workspace]` names the project,
//! its root namespace and what it leaves out, `[server]` holds php-http's settings and `[extension-hosts.<name>]` each
//! extension host. Its sources are `app/` and its tests `tests/`, with no map. A `composer.json` beside it holds
//! what Composer installs, as `require`, `require-dev`, `repositories` and `config`, and none of the keys `sharp.toml`
//! replaced.
//!
//! [`read_sharp_toml`] turns the two files into the manifest a Composer project writes, so the sites that read a
//! project's autoload folders, name, type and `extra.sharp` read one loaded project and never the file itself.

use std::path::Path;

use serde_json::Map;
use serde_json::Value;

/// The file that holds a PHP# project's settings.
pub const FILE: &str = "sharp.toml";

/// The tables `sharp.toml` takes.
const TABLES: [&str; 4] = ["workspace", "server", "extension-hosts", "container"];

/// The keys of `sharp.toml`'s `[container]` table.
const CONTAINER_KEYS: [&str; 9] =
    ["base-image", "env", "labels", "platforms", "ports", "registry", "repository", "tags", "user"];

/// The keys of `sharp.toml`'s `[workspace]` table.
const WORKSPACE_KEYS: [&str; 4] = ["name", "version", "namespace", "exclude"];

/// The keys of a `composer.json` that `sharp.toml` replaced, so a `composer.json` beside it holds none.
const REPLACED_KEYS: [&str; 6] = ["name", "version", "type", "autoload", "autoload-dev", "extra"];

/// The manifest of the project in `directory`, or `None` when it holds no `sharp.toml`.
///
/// The manifest has the shape Composer's `composer.json` holds. The error is the refusal's text.
///
/// # Errors
///
/// When `sharp.toml` or the `composer.json` beside it can't be read or parsed, when `sharp.toml` holds a table or a key
/// it doesn't take, or when `composer.json` holds a key that `sharp.toml` replaced.
pub fn read_sharp_toml(directory: &Path) -> Result<Option<Value>, String> {
    let text = match std::fs::read_to_string(directory.join(FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Failed to read {FILE}: {error}")),
    };
    let composer = match std::fs::read(directory.join("composer.json")) {
        Ok(bytes) => Some(
            serde_json::from_slice::<Value>(&bytes)
                .map_err(|error| format!("Failed to parse composer.json: {error}"))?,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Failed to read composer.json: {error}")),
    };

    manifest(&text, composer.as_ref()).map(Some)
}

/// The manifest of the project whose `sharp.toml` is `text` and whose `composer.json` is `composer`, if it has one.
///
/// # Errors
///
/// As [`read_sharp_toml`].
pub fn manifest(text: &str, composer: Option<&Value>) -> Result<Value, String> {
    let table: toml::Table = text.parse().map_err(|error| format!("Failed to parse {FILE}: {error}"))?;
    for name in table.keys() {
        if !TABLES.contains(&name.as_str()) {
            return Err(format!("{FILE} has no `{name}`. It takes: {}.", TABLES.join(", ")));
        }
    }
    let Some(workspace) = table.get("workspace").and_then(toml::Value::as_table) else {
        return Err(format!("{FILE} needs a [workspace] table with `name` and `namespace`."));
    };
    for key in workspace.keys() {
        if !WORKSPACE_KEYS.contains(&key.as_str()) {
            return Err(format!("{FILE}'s [workspace] has no key `{key}`. It takes: {}.", WORKSPACE_KEYS.join(", ")));
        }
    }
    let name = workspace_string(workspace, "name")?
        .ok_or_else(|| format!("{FILE}'s [workspace] needs `name`, the project's package name."))?;
    let namespace = workspace_string(workspace, "namespace")?.ok_or_else(|| {
        format!("{FILE}'s [workspace] needs `namespace`, the root namespace of app/, as `Acme.Shop`.")
    })?;
    if namespace.split('.').any(str::is_empty) {
        return Err(format!("{FILE}'s [workspace] namespace `{namespace}` is no namespace. Write it as `Acme.Shop`."));
    }
    let version = workspace_string(workspace, "version")?;
    let exclude = match workspace.get("exclude") {
        None => Vec::new(),
        Some(toml::Value::Array(paths)) => paths
            .iter()
            .map(|path| path.as_str().map(|path| Value::String(path.to_owned())))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{FILE}'s [workspace] exclude is a list of paths."))?,
        Some(_) => return Err(format!("{FILE}'s [workspace] exclude is a list of paths.")),
    };

    let mut manifest = Map::new();
    manifest.insert("name".to_owned(), Value::String(name));
    if let Some(version) = version {
        manifest.insert("version".to_owned(), Value::String(version));
    }
    manifest.insert("type".to_owned(), Value::String("project".to_owned()));
    let mut autoload = Map::new();
    autoload.insert("psr-4".to_owned(), psr4(&format!("{}\\", namespace.replace('.', "\\")), "app/"));
    if !exclude.is_empty() {
        autoload.insert("exclude-from-classmap".to_owned(), Value::Array(exclude));
    }
    manifest.insert("autoload".to_owned(), Value::Object(autoload));
    let mut autoload_dev = Map::new();
    autoload_dev.insert("psr-4".to_owned(), psr4("Tests\\", "tests/"));
    manifest.insert("autoload-dev".to_owned(), Value::Object(autoload_dev));

    if let Some(container) = table.get("container") {
        let Some(container) = container.as_table() else {
            return Err(format!("{FILE}'s [container] is a table."));
        };
        for key in container.keys() {
            if !CONTAINER_KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "{FILE}'s [container] has no key `{key}`. It takes: {}.",
                    CONTAINER_KEYS.join(", ")
                ));
            }
        }
    }

    let mut sharp = Map::new();
    for name in ["server", "extension-hosts", "container"] {
        if let Some(value) = table.get(name) {
            if !value.is_table() {
                return Err(format!("{FILE}'s [{name}] is a table."));
            }
            sharp.insert(
                name.to_owned(),
                serde_json::to_value(value).map_err(|error| format!("Failed to read {FILE}'s [{name}]: {error}"))?,
            );
        }
    }
    if !sharp.is_empty() {
        let mut extra = Map::new();
        extra.insert("sharp".to_owned(), Value::Object(sharp));
        manifest.insert("extra".to_owned(), Value::Object(extra));
    }

    if let Some(composer) = composer {
        let Some(composer) = composer.as_object() else {
            return Err("composer.json is a JSON object.".to_owned());
        };
        for (key, value) in composer {
            if let Some(refusal) = composer_refusal(key) {
                return Err(refusal);
            }
            manifest.insert(key.clone(), value.clone());
        }
    }

    Ok(Value::Object(manifest))
}

/// The `sharp.toml` text and the `composer.json` value that replace the manifest `composer` of a project not yet moved.
///
/// `[workspace]` takes the name, the namespace of `app/` and `exclude`, `[server]` and
/// `[extension-hosts.<name>]` take `extra.sharp`, and `composer.json` keeps each key `sharp.toml` didn't replace. The
/// moved project's manifest is the one `composer` made.
///
/// # Errors
///
/// When `composer` holds what a `sharp.toml` has no table for: a `classmap`, `files` or PSR-4 folder other than `app/`
/// and `tests/`, or no `name` or `autoload` of `app/`.
pub fn init(composer: &Value) -> Result<(String, Value), String> {
    let Some(composer) = composer.as_object() else {
        return Err("composer.json is a JSON object.".to_owned());
    };
    let name = composer
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "composer.json has no `name`. A project needs one to move.".to_owned())?;
    let autoload = composer.get("autoload").and_then(Value::as_object);
    if let Some(autoload) = autoload
        && let Some(key) = autoload.keys().find(|key| !["psr-4", "exclude-from-classmap"].contains(&key.as_str()))
    {
        return Err(format!("composer.json's autoload `{key}` has no place in {FILE}. Sources are in app/."));
    }
    let psr4 = autoload.and_then(|autoload| autoload.get("psr-4")).and_then(Value::as_object);
    let namespace = match psr4.map(|psr4| psr4.iter().collect::<Vec<_>>()).as_deref() {
        Some([(prefix, folder)]) if folder.as_str().is_some_and(|folder| folder.trim_end_matches('/') == "app") => {
            prefix.trim_end_matches('\\').replace('\\', ".")
        }
        _ => return Err("composer.json's autoload psr-4 must hold one namespace, for app/, to move.".to_owned()),
    };
    if let Some(dev) = composer.get("autoload-dev") {
        let tests = dev.get("psr-4").and_then(Value::as_object);
        let only_tests = dev.as_object().is_some_and(|dev| dev.len() == 1)
            && tests.is_some_and(|tests| {
                tests.len() == 1
                    && tests.iter().all(|(prefix, folder)| {
                        prefix == "Tests\\"
                            && folder.as_str().is_some_and(|folder| folder.trim_end_matches('/') == "tests")
                    })
            });
        if !only_tests {
            return Err(
                "composer.json's autoload-dev must hold only the namespace `Tests` for tests/ to move.".to_owned()
            );
        }
    }

    let mut workspace = toml::Table::new();
    workspace.insert("name".to_owned(), toml::Value::String(name.to_owned()));
    if let Some(version) = composer.get("version").and_then(Value::as_str) {
        workspace.insert("version".to_owned(), toml::Value::String(version.to_owned()));
    }
    workspace.insert("namespace".to_owned(), toml::Value::String(namespace));
    if let Some(exclude) = autoload.and_then(|autoload| autoload.get("exclude-from-classmap")) {
        workspace.insert("exclude".to_owned(), toml::Value::try_from(exclude).map_err(|error| error.to_string())?);
    }
    let mut table = toml::Table::new();
    table.insert("workspace".to_owned(), toml::Value::Table(workspace));
    for key in ["server", "extension-hosts"] {
        if let Some(value) = composer.get("extra").and_then(|extra| extra.pointer(&format!("/sharp/{key}"))) {
            table.insert(
                key.to_owned(),
                toml::Value::try_from(value)
                    .map_err(|error| format!("composer.json's `{key}` has no TOML form: {error}"))?,
            );
        }
    }
    let text = toml::to_string(&table).map_err(|error| error.to_string())?;

    let kept: Map<String, Value> = composer
        .iter()
        .filter(|(key, _)| !REPLACED_KEYS.contains(&key.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    Ok((text, Value::Object(kept)))
}

/// The refusal of the `composer.json` key `key` beside a `sharp.toml`, naming the table that replaced it, or none when
/// Composer installs from the key.
fn composer_refusal(key: &str) -> Option<String> {
    let refusal = match key {
        "name" => format!("composer.json's `name` moved to {FILE}'s [workspace] name. Delete it from composer.json."),
        "version" => format!("composer.json's `version` moved to {FILE}'s [workspace] version. Delete it."),
        "type" => {
            format!("composer.json's `type` has no place beside {FILE}, since the project is a project. Delete it.")
        }
        "autoload" => format!(
            "composer.json's `autoload` moved to {FILE}'s [workspace] namespace, since the sources are in app/. Delete it."
        ),
        "autoload-dev" => format!(
            "composer.json's `autoload-dev` has no place beside {FILE}, since tests/ is the test folder. Delete it."
        ),
        "extra" => {
            format!(
                "composer.json's `extra` moved to {FILE}'s [server] and [extension-hosts.<name>] tables. Delete it."
            )
        }
        _ => return None,
    };

    Some(refusal)
}

/// The string `key` of the `[workspace]` table `workspace`, or none when it has no such key.
fn workspace_string(workspace: &toml::Table, key: &str) -> Result<Option<String>, String> {
    match workspace.get(key) {
        None => Ok(None),
        Some(toml::Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{FILE}'s [workspace] {key} is a string.")),
    }
}

/// `{"psr-4": ...}`'s map of `prefix` to `folder`.
fn psr4(prefix: &str, folder: &str) -> Value {
    let mut map = Map::new();
    map.insert(prefix.to_owned(), Value::String(folder.to_owned()));

    Value::Object(map)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_workspace_namespace_is_the_psr_4_prefix_of_app() {
        let manifest = manifest("[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme.Shop\"\n", None).unwrap();

        assert_eq!(manifest.pointer("/autoload/psr-4/Acme\\Shop\\").and_then(Value::as_str), Some("app/"));
        assert_eq!(manifest.pointer("/autoload-dev/psr-4/Tests\\").and_then(Value::as_str), Some("tests/"));
    }

    #[test]
    fn a_container_table_reaches_the_manifest_and_an_unknown_key_is_refused() {
        let head = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme.Shop\"\n";

        let manifest = manifest(&format!("{head}[container]\nports = [8080]\n"), None).unwrap();
        let refusal = super::manifest(&format!("{head}[container]\nport = 8080\n"), None).unwrap_err();

        assert_eq!(manifest.pointer("/extra/sharp/container/ports/0").and_then(Value::as_i64), Some(8080));
        assert_eq!(
            refusal,
            "sharp.toml's [container] has no key `port`. It takes: base-image, env, labels, platforms, ports, registry, \
             repository, tags, user."
        );
    }

    #[test]
    fn a_moved_project_has_the_manifest_it_had() {
        let composer: Value = serde_json::from_str(
            r#"{"name": "acme/shop", "type": "project", "require": {"a/b": "1"},
            "autoload": {"psr-4": {"Acme\\Shop\\": "app/"}, "exclude-from-classmap": ["app/Generated/"]},
            "autoload-dev": {"psr-4": {"Tests\\": "tests/"}},
            "extra": {"sharp": {"server": {"listen": "0.0.0.0:80"}, "extension-hosts": {"php": {"enabled": false}}}}}"#,
        )
        .unwrap();

        let (text, kept) = init(&composer).unwrap();
        let moved = manifest(&text, Some(&kept)).unwrap();

        assert_eq!(moved, composer);
        init(&serde_json::json!({"name": "a/b", "autoload": {"classmap": ["x"]}})).unwrap_err();
    }
}

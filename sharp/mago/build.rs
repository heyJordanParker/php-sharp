const OPTIONAL_EXTENSIONS: [&str; 5] = ["gd", "igbinary", "imagick", "pgsql", "redis"];

fn declared_name(line: &str, namespace: &str) -> Option<(bool, String)> {
    let line = line.trim_start();
    if let Some(rest) = line.strip_prefix("function ") {
        let name = rest.trim_start_matches('&').split('(').next()?.trim();
        return (!name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'))
            .then(|| (false, name.to_ascii_lowercase()));
    }
    let rest = ["final class ", "abstract class ", "readonly class ", "class ", "interface ", "trait ", "enum "]
        .iter()
        .find_map(|keyword| line.strip_prefix(keyword))?;
    let name: String =
        rest.chars().take_while(|character| character.is_ascii_alphanumeric() || *character == '_').collect();
    if name.is_empty() {
        return None;
    }
    let qualified = if namespace.is_empty() { name } else { format!("{namespace}\\{name}") };

    Some((true, qualified.to_ascii_lowercase()))
}

fn extension_symbols() {
    let assets = std::path::Path::new("crates/prelude/assets/extensions");
    let mut functions = Vec::new();
    let mut classes = Vec::new();
    let mut constants = Vec::new();
    for extension in OPTIONAL_EXTENSIONS {
        let path = assets.join(format!("{extension}.php"));
        println!("cargo:rerun-if-changed={}", path.display());
        let source = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut namespace = String::new();
        let mut base = 0_usize;
        let mut depth = 0_usize;
        for line in source.lines() {
            let code = line.trim_start();
            if code.starts_with("//") || code.starts_with('*') || code.starts_with("/*") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("namespace ") {
                namespace = rest.trim_end_matches(['{', ';', ' ']).to_string();
                base = usize::from(rest.trim_end().ends_with('{'));
                depth = base;
                continue;
            }
            if depth == base
                && let Some(rest) = code.strip_prefix("const ")
            {
                let name: String = rest
                    .chars()
                    .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
                    .collect();
                if !name.is_empty() {
                    constants.push((name.to_ascii_lowercase(), extension));
                }
            }
            depth += line.matches('{').count();
            depth = depth.saturating_sub(line.matches('}').count());
            match declared_name(line, &namespace) {
                Some((true, name)) => classes.push((name, extension)),
                Some((false, name)) => functions.push((name, extension)),
                None => {}
            }
        }
    }
    let table = |name: &str, entries: &[(String, &str)]| {
        let rows: Vec<String> =
            entries.iter().map(|(symbol, extension)| format!("({symbol:?}, {extension:?})")).collect();
        format!("pub(crate) const {name}: &[(&str, &str)] = &[{}];\n", rows.join(", "))
    };
    let generated =
        format!("{}{}{}", table("FUNCTIONS", &functions), table("CLASSES", &classes), table("CONSTANTS", &constants));
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("extension_symbols.rs");
    std::fs::write(out, generated).unwrap();
}

/// Links the object of the rules that are PHP#, which `sharp/bin/build-mago --rules` compiles, where it names one.
fn rules() {
    println!("cargo:rustc-check-cfg=cfg(sharp_rules)");
    println!("cargo:rerun-if-env-changed=SHARP_RULES_OBJECT");
    if let Ok(object) = std::env::var("SHARP_RULES_OBJECT") {
        println!("cargo:rerun-if-changed={object}");
        println!("cargo:rustc-link-arg={object}");
        println!("cargo:rustc-cfg=sharp_rules");
    }
}

pub fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rules();
    extension_symbols();

    // The release's version, which release.yml sets, or else the root package's 0.0.0, as rustc takes CFG_RELEASE.
    // Every crate keeps version 0.0.0, which cargo hashes into its symbols, so a release's symbols are its profile's
    // wherever their code is the same (#1164).
    let release = std::env::var("MAGO_RELEASE")
        .ok()
        .filter(|release| !release.is_empty())
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap());
    let parts: Vec<&str> = release.split('.').collect();
    assert!(
        parts.len() == 3 && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())),
        "MAGO_RELEASE is {release}, where a version is <major>.<minor>.<patch>."
    );
    println!("cargo:rustc-env=MAGO_RELEASE={release}");
    println!("cargo:rerun-if-env-changed=MAGO_RELEASE");
}

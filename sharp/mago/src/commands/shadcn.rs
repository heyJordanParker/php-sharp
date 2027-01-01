//! `sharp add shadcn:<name>`: writes a component of shadcn's into the app, whose file is then the app's own, as
//! shadcn's command does.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

use mago_packages::npm::read_json;
use serde_json::Value;

use super::packages::NpmAsked;
use super::packages::npm_names;

const REGISTRY: &str = "https://ui.shadcn.com/r";
const STYLE: &str = "new-york-v4";

/// What draws the components and reads their style.
const NEEDS: [&str; 3] = ["@astrojs/react-renderer", "@tailwindcss/vite", "tailwindcss"];

/// The app's style sheet, which holds the components' colors.
const STYLES: &str = "app/Web.css";

/// Writes the components `names` and each one they use, and gives the npm packages they need that the project doesn't
/// list.
pub fn write(workspace: &Path, names: Vec<String>) -> Result<Vec<NpmAsked>, String> {
    let mut needs: BTreeSet<String> = NEEDS.into_iter().map(str::to_owned).collect();
    let styles = workspace.join(STYLES);
    let style = std::fs::read_to_string(&styles).unwrap_or_default();
    if !style.contains("--color-background") {
        let index = item("index")?;
        needs.extend(texts(&index["dependencies"]));
        needs.extend(texts(&index["devDependencies"]));
        written(workspace, STYLES, &themed(&style, &index)?)?;
    }
    let mut left = names;
    let mut seen = BTreeSet::new();
    while let Some(name) = left.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let item = item(&name)?;
        needs.extend(texts(&item["dependencies"]));
        for file in item["files"].as_array().into_iter().flatten() {
            let (path, text) =
                (file["path"].as_str().unwrap_or_default(), file["content"].as_str().unwrap_or_default());
            let Some((folder, name)) = place(path) else { continue };
            left.extend(used(text));
            let path = format!("app/Components/{folder}/{name}");
            if workspace.join(&path).exists() {
                println!("Kept {path}.");
            } else {
                written(workspace, &path, &own(text))?;
                println!("Wrote {path}.");
            }
        }
    }
    let listed = npm_names(workspace)?;
    let packages = needs.into_iter().map(|need| match need[1..].find('@') {
        Some(at) => (need[..=at].to_owned(), Some(need[at + 2..].to_owned())),
        None => (need, None),
    });

    Ok(packages.filter(|(name, _)| !listed.contains(name)).collect())
}

fn item(name: &str) -> Result<Value, String> {
    let url = format!("{REGISTRY}/styles/{STYLE}/{name}.json");
    let item = read_json(&url).map_err(|error| error.to_string())?;

    item.ok_or_else(|| format!("shadcn has no component named {name}."))
}

fn texts(list: &Value) -> impl Iterator<Item = String> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned)
}

/// The app's folder for a file of the registry's, as `Ui` for `registry/new-york-v4/ui/dialog.tsx`, and its name.
fn place(path: &str) -> Option<(&'static str, &str)> {
    let (folder, name) = path.rsplit_once('/')?;
    let folder = match folder.rsplit('/').next()? {
        "ui" => "Ui",
        "lib" => "Lib",
        "hooks" => "Hooks",
        _ => return None,
    };

    Some((folder, name))
}

/// The items whose files the text imports.
fn used(text: &str) -> Vec<String> {
    let paths = text.split("@/registry/").skip(1).filter_map(|rest| rest.split(['"', '\'']).next());

    paths.filter_map(|path| place(path).map(|(_, name)| name.to_owned())).collect()
}

/// The text with each import of the registry's as one of the app's.
fn own(text: &str) -> String {
    let mut parts = text.split("@/registry/");
    let mut written = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let end = part.find(['"', '\'']).unwrap_or(part.len());
        match place(&part[..end]) {
            Some((folder, name)) => written.push_str(&format!("@/Components/{folder}/{name}")),
            None => written.push_str(&format!("@/registry/{}", &part[..end])),
        }
        written.push_str(&part[end..]);
    }

    written
}

/// The app's style sheet with shadcn's colors, each of them a name of Tailwind's.
fn themed(style: &str, index: &Value) -> Result<String, String> {
    let colors = read_json(&format!("{REGISTRY}/colors/neutral.json")).map_err(|error| error.to_string())?;
    let colors = colors.ok_or_else(|| "shadcn's registry has no colors.".to_owned())?;
    let mut text = style.to_owned();
    if !style.contains("@import \"tailwindcss\"") {
        // Only the app's own files hold the names of its styles, and a build writes others beside them.
        text = format!("@import \"tailwindcss\" source(\".\");\n{text}");
    }
    let mut rest = String::new();
    for (rule, held) in index["css"].as_object().into_iter().flatten() {
        if rule.starts_with("@import") {
            text.push_str(&format!("{rule};\n"));
        } else {
            rest.push_str(&format!("\n{rule} {{\n"));
            write_rule(&mut rest, held, 1);
            rest.push_str("}\n");
        }
    }
    text.push_str("\n@custom-variant dark (&:is(.dark *));\n\n@theme inline {\n");
    text.push_str("  --radius-sm: calc(var(--radius) - 4px);\n  --radius-md: calc(var(--radius) - 2px);\n");
    text.push_str("  --radius-lg: var(--radius);\n  --radius-xl: calc(var(--radius) + 4px);\n");
    let named = |mode: &str| colors["cssVarsV4"][mode].as_object().cloned().unwrap_or_default();
    for name in named("light").keys().filter(|name| *name != "radius") {
        let _ = writeln!(text, "  --color-{name}: var(--{name});");
    }
    text.push_str("}\n");
    for (rule, mode) in [(":root", "light"), (".dark", "dark")] {
        let _ = writeln!(text, "\n{rule} {{");
        if mode == "light" {
            text.push_str("  --radius: 0.625rem;\n");
        }
        for (name, value) in named(mode).iter().filter(|(name, _)| *name != "radius") {
            let _ = writeln!(text, "  --{name}: {};", value.as_str().unwrap_or_default());
        }
        text.push_str("}\n");
    }

    Ok(text + &rest)
}

/// Writes what a rule of a registry's CSS holds: other rules, and declarations, one of which may have no value.
fn write_rule(text: &mut String, held: &Value, depth: usize) {
    let space = "  ".repeat(depth);
    for (name, value) in held.as_object().into_iter().flatten() {
        match value {
            Value::String(value) => {
                let _ = writeln!(text, "{space}{name}: {value};");
            }
            value if value.as_object().is_some_and(serde_json::Map::is_empty) => {
                let _ = writeln!(text, "{space}{name};");
            }
            value => {
                let _ = writeln!(text, "{space}{name} {{");
                write_rule(text, value, depth + 1);
                let _ = writeln!(text, "{space}}}");
            }
        }
    }
}

fn written(workspace: &Path, path: &str, text: &str) -> Result<(), String> {
    let file = workspace.join(path);
    let done = match file.parent() {
        Some(folder) => std::fs::create_dir_all(folder),
        None => Ok(()),
    };

    done.and_then(|()| std::fs::write(&file, text)).map_err(|error| format!("sharp can't write {path}: {error}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_the_registry_becomes_the_apps() {
        let text = "import { Button } from \"@/registry/new-york-v4/ui/button\"\nimport { cn } from 'cn'\n";

        assert_eq!(used(text), ["button"]);
        assert_eq!(own(text), "import { Button } from \"@/Components/Ui/button\"\nimport { cn } from 'cn'\n");
        assert_eq!(place("registry/new-york-v4/hooks/use-mobile.ts"), Some(("Hooks", "use-mobile.ts")));
    }
}

//! The project's declarations file, `Stubs/Externs.sharp` in the first PSR-4 folder, in that folder's `Stubs`
//! namespace, which `mago convert` and `mago fix` write: the `extern namespace` lines of the converted files (spec
//! section 23) and the `uses any` line of each plain PHP class and function PHP# code reaches that no line declares
//! (spec section 29), with the imports its lines need.

use std::path::Path;
use std::path::PathBuf;

use mago_composer::AutoloadPsr4value;
use mago_composer::ComposerPackage;
use mago_composer::ComposerPackageAutoloadDevPsr4value;
use mago_converter::is_reserved_alias;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;

use crate::error::Error;

/// The project's declarations file, `Stubs/Externs.sharp` in the first PSR-4 folder, in that folder's `Stubs` namespace.
pub(crate) struct Externs {
    /// Its name from the workspace, as `src/Stubs/Externs.sharp`.
    pub(crate) name: Vec<u8>,
    pub(crate) path: PathBuf,
    /// The namespace a new file declares, as `App.Stubs`.
    pub(crate) namespace: String,
    /// The text the file held when the run started, empty when it was missing.
    pub(crate) held: Vec<u8>,
}

/// Each PSR-4 folder of the project's `autoload`, relative to the workspace, with its namespace, as `App` for `App\`,
/// in the order `composer.json` lists them: `app/` and the `[workspace]` namespace of a `sharp.toml` project.
pub(crate) fn psr4_roots(workspace: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
    roots(workspace, |composer| {
        composer
            .autoload
            .map(|autoload| {
                autoload
                    .psr_4
                    .into_iter()
                    .map(|(namespace, value)| match value {
                        AutoloadPsr4value::String(folder) => (namespace, vec![folder]),
                        AutoloadPsr4value::Array(folders) => (namespace, folders),
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Each PSR-4 folder of the project's `autoload-dev`, as [`psr4_roots`] gives `autoload`'s: `tests/` in the namespace
/// `Tests` for a `sharp.toml` project.
pub(crate) fn psr4_dev_roots(workspace: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
    roots(workspace, |composer| {
        composer
            .autoload_dev
            .map(|autoload| {
                autoload
                    .psr_4
                    .into_iter()
                    .map(|(namespace, value)| match value {
                        ComposerPackageAutoloadDevPsr4value::String(folder) => (namespace, vec![folder]),
                        ComposerPackageAutoloadDevPsr4value::Array(folders) => (namespace, folders),
                    })
                    .collect()
            })
            .unwrap_or_default()
    })
}

fn roots(
    workspace: &Path,
    folders_of: impl FnOnce(ComposerPackage) -> Vec<(String, Vec<String>)>,
) -> Result<Vec<(String, PathBuf)>, Error> {
    let sharp_toml = mago_database::project::read_sharp_toml(workspace).map_err(|error| Error::ParseConfigFile {
        path: workspace.join(mago_database::project::FILE),
        source: error.into(),
    })?;
    let composer: ComposerPackage = if let Some(manifest) = sharp_toml {
        manifest.to_string().parse()?
    } else {
        let Ok(contents) = std::fs::read_to_string(workspace.join("composer.json")) else {
            return Ok(Vec::new());
        };

        contents.parse()?
    };
    let mut roots = Vec::new();
    for (namespace, folders) in folders_of(composer) {
        let namespace = namespace.trim_matches('\\');
        roots.extend(folders.iter().map(|folder| (namespace.to_owned(), PathBuf::from(folder.trim_end_matches('/')))));
    }

    Ok(roots)
}

impl Externs {
    /// The declarations file of the PSR-4 folder `root` of the project at `workspace`, with its namespace, and the
    /// text it holds now, which is none when it is missing.
    pub(crate) fn new(workspace: &Path, (namespace, folder): &(String, PathBuf)) -> Result<Self, Error> {
        let name = folder.join("Stubs").join("Externs.sharp").to_string_lossy().into_owned().into_bytes();
        let path = workspace.join(String::from_utf8_lossy(&name).into_owned());
        let held = match std::fs::read(&path) {
            Ok(held) => held,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(DatabaseError::io(IOAction::ReadFile, &path, error).into()),
        };

        Ok(Self { name, path, namespace: format!("{}.Stubs", namespace.replace('\\', ".")), held })
    }

    /// The lines the file holds now, or a new file's line declaring its namespace when it holds none.
    pub(crate) fn lines(&self) -> Vec<String> {
        let held = String::from_utf8_lossy(&self.held);
        if held.trim().is_empty() {
            vec![format!("namespace {};", self.namespace)]
        } else {
            held.lines().map(str::to_owned).collect()
        }
    }

    /// The text the file holds now, and its text with the `uses any` line of each class of `classes`, by its full name
    /// as PHP writes it, and the import the line needs, or `None` when it holds every one. Each line goes among the
    /// lines of its kind as [`put_line`] puts it.
    pub(crate) fn text_declaring<'class>(
        &self,
        classes: impl IntoIterator<Item = &'class str>,
    ) -> Option<(Vec<u8>, Vec<u8>)> {
        let mut lines = self.lines();
        let mut added = false;
        for class in classes {
            let line = format!("extern {} uses any;", imported(&mut lines, class, &mut added));
            added |= put_line(&mut lines, Line::Extern, line);
        }

        added.then(|| (self.held.clone(), format!("{}\n", lines.join("\n")).into_bytes()))
    }
}

/// The kinds of line a declarations file holds, in the order they stand in it.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
pub(crate) enum Line {
    Namespace,
    Import,
    ExternNamespace,
    Extern,
}

impl Line {
    fn of(line: &str) -> Option<Self> {
        let line = line.trim_start();
        if line.starts_with("namespace ") {
            Some(Self::Namespace)
        } else if line.starts_with("import ") {
            Some(Self::Import)
        } else if line.starts_with("extern namespace ") {
            Some(Self::ExternNamespace)
        } else {
            line.starts_with("extern ").then_some(Self::Extern)
        }
    }
}

/// Puts `line`, of the kind `kind`, in `lines` unless it is there: before the first line of its kind that sorts after
/// it, or after the last one, or, as the first of its kind, after the lines of the kinds before it, past a blank line.
/// Whether it was put.
pub(crate) fn put_line(lines: &mut Vec<String>, kind: Line, line: String) -> bool {
    if lines.iter().any(|held| held.trim() == line) {
        return false;
    }
    let of_kind = |held: &String| Line::of(held) == Some(kind);
    let at = match lines.iter().position(|held| of_kind(held) && held.trim() > line.as_str()) {
        Some(at) => at,
        None => match lines.iter().rposition(of_kind) {
            Some(last) => last + 1,
            None => {
                let after = lines.iter().rposition(|held| Line::of(held).is_some_and(|held| held < kind));
                let at = after.map_or(lines.len(), |after| after + 1);
                lines.insert(at, String::new());
                at + 1
            }
        },
    };
    lines.insert(at, line);

    true
}

/// The name the file's lines write for `name`, a class or a namespace as PHP writes it: the alias an `import` line of
/// it gives, or the one a new `import` line gives, its last part, or its namespace's last parts before it when another
/// import or PHP# takes that, as `PaymentsError` for `Lib\Payments\Error`.
pub(crate) fn imported(lines: &mut Vec<String>, name: &str, added: &mut bool) -> String {
    let dotted = name.trim_start_matches('\\').replace('\\', ".");
    let imports: Vec<(String, String)> = lines
        .iter()
        .filter_map(|line| {
            let import = line.trim().strip_prefix("import ")?.strip_suffix(';')?;
            Some(match import.split_once(" as ") {
                Some((target, alias)) => (target.trim().to_owned(), alias.trim().to_owned()),
                None => (import.to_owned(), import.rsplit('.').next().unwrap_or(import).to_owned()),
            })
        })
        .collect();
    if let Some((_, alias)) = imports.iter().find(|(target, _)| target.eq_ignore_ascii_case(&dotted)) {
        return alias.clone();
    }
    let parts: Vec<&str> = dotted.split('.').collect();
    let mut alias = parts[parts.len() - 1].to_owned();
    let mut prefix = parts.len() - 1;
    while prefix > 0
        && (is_reserved_alias(&alias) || imports.iter().any(|(_, taken)| taken.eq_ignore_ascii_case(&alias)))
    {
        prefix -= 1;
        alias = format!("{}{alias}", parts[prefix]);
    }
    let line = if alias == parts[parts.len() - 1] {
        format!("import {dotted};")
    } else {
        format!("import {dotted} as {alias};")
    };
    *added |= put_line(lines, Line::Import, line);

    alias
}

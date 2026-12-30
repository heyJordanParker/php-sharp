//! The breaks `sharp test --break` runs: those of the analyzer, of a changed statement, that the type checker takes.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use clap::ColorChoice;
use mago_allocator::LocalArena;
use mago_analyzer::breaks::Break;
use mago_analyzer::breaks::breaks;
use mago_analyzer::breaks::together;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_sharp_bridge::unit;
use mago_syntax::dialect::Dialect;
use mago_syntax::parser::parse_file;

use crate::commands::compile::compile_breaks;
use crate::commands::edit::Change;
use crate::commands::edit::Project;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::git;

/// The folder of the project's compiled folder that holds the build with every break.
const BREAKS_FOLDER: &str = "breaks";

/// Makes every break of the lines the branch changed in the project at `root`, and builds them all at once. Returns
/// the folder that holds the build, and the breaks in the order of their numbers, the first numbered 1.
///
/// # Errors
///
/// Returns the error of reading git, of loading or analyzing the project, or of writing the build.
pub(crate) fn build(
    configuration: &Configuration,
    root: &Path,
    color_choice: ColorChoice,
) -> Result<(PathBuf, Vec<(String, Break)>), Error> {
    let changed = git::changed_lines(root)?;
    let mut project = Project::load(configuration, color_choice)?;
    let mut files: Vec<Arc<File>> = project
        .server
        .database()
        .files()
        .filter(|file| file.file_type == FileType::Host && file.name.starts_with(b"app/"))
        .filter(|file| Dialect::of(file).is_sharp())
        .collect();
    files.sort_by(|left, right| left.name.cmp(&right.name));
    let mut numbered = Vec::new();
    let mut broken = BTreeMap::new();
    for file in files {
        let name = String::from_utf8_lossy(&file.name).into_owned();
        // Without git, every line counts as changed.
        let lines = match &changed {
            Some(changed) => match changed.get(Path::new(&name)) {
                Some(lines) => Some(lines.as_slice()),
                None => continue,
            },
            None => None,
        };
        let arena = LocalArena::new();
        let program = parse_file(&arena, &file);
        let mut found = breaks(program, file.contents(), &|_, _| false);
        if let Some(lines) = lines {
            found = on_changed_lines(&file, lines, found);
        }
        let found = built(&mut project, configuration, &file, found)?;
        if found.is_empty() {
            continue;
        }
        let first = numbered.len() + 1;
        let of_file: Vec<(usize, &Break)> = (first..).zip(&found).collect();
        let source = together(file.contents(), &of_file, "Internal.breakNumber()");
        broken.insert(name.clone(), importing_internal(&source));
        numbered.extend(found.into_iter().map(|found| (name.clone(), found)));
    }
    let folder = root.join(unit::COMPILED_FOLDER).join(BREAKS_FOLDER);
    if !numbered.is_empty() {
        compile_breaks(configuration, &folder, broken)?;
    }

    Ok((folder, numbered))
}

/// `source` importing the engine's functions on the line of its namespace, so every line keeps its number.
fn importing_internal(source: &[u8]) -> Vec<u8> {
    let import = b" import Sharp.Internal;";
    let namespace = source.windows(10).position(|window| window == b"namespace ");
    let at = namespace
        .and_then(|namespace| Some(namespace + source[namespace..].iter().position(|byte| *byte == b';')? + 1))
        .unwrap_or(0);

    [&source[..at], import, &source[at..]].concat()
}

/// Those of `breaks`, each a break of `file`, whose statement stands on one of the `changed` lines.
pub(crate) fn on_changed_lines(file: &File, changed: &[Range<u32>], breaks: Vec<Break>) -> Vec<Break> {
    breaks
        .into_iter()
        .filter(|broken| {
            let first = file.line_number(broken.statement.start.offset) + 1;
            let last = file.line_number(broken.statement.end.offset.saturating_sub(1)) + 1;
            changed.iter().any(|lines| lines.start <= last && first < lines.end)
        })
        .collect()
}

/// Those of `breaks`, each a break of `file`, that `project` still builds with. The project is left as it was read.
///
/// # Errors
///
/// Returns the error of analyzing the project.
pub(crate) fn built(
    project: &mut Project,
    configuration: &Configuration,
    file: &Arc<File>,
    breaks: Vec<Break>,
) -> Result<Vec<Break>, Error> {
    let mut kept = Vec::new();
    for broken in breaks {
        let contents = broken.applied(file.contents());
        let change = Change { files: vec![(Arc::clone(file), contents)], moved: Vec::new() };
        if project.refusal(configuration, &change)?.is_none() {
            kept.push(broken);
        }
    }
    project.server.database_mut().update(file.id, Cow::Owned(file.contents().to_vec()));
    project.server.analyze_incremental(&[file.id])?;

    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CliOverrides;

    const TILL: &str = "namespace App;

public class Till
{
    public string label(string? name)
    {
        if (name == null) {
            throw new global.RuntimeException(\"no name\");
        }

        return name;
    }

    public int most(int asked, int paid)
    {
        if (asked > paid) {
            return asked;
        }

        return paid;
    }
}
";

    #[test]
    fn a_break_is_of_a_statement_on_a_changed_line() {
        let file = File::ephemeral(Cow::Borrowed(b"app/Till.sharp"), Cow::Borrowed(TILL.as_bytes()));
        let arena = LocalArena::new();
        let all = breaks(parse_file(&arena, &file), file.contents(), &|_, _| false);
        let asked = u32::try_from(TILL.lines().position(|line| line.contains("return asked;")).unwrap()).unwrap() + 1;

        let kept = on_changed_lines(&file, &[Range { start: asked, end: asked + 1 }], all);

        // The `return`, and the `if` around it, whose statement holds the line.
        let kept: Vec<String> = kept.into_iter().map(|broken| broken.from).collect();
        assert_eq!(kept, ["asked > paid", "asked > paid", "asked > paid", "return asked;"]);
    }

    #[test]
    fn a_break_the_type_checker_refuses_is_dropped() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("app")).unwrap();
        std::fs::write(
            folder.path().join("sharp.toml"),
            "[workspace]\nname = \"app/till\"\nversion = \"0.1.0\"\nnamespace = \"App\"\n",
        )
        .unwrap();
        std::fs::write(folder.path().join("app/Till.sharp"), TILL).unwrap();
        let overrides = CliOverrides { workspace: Some(folder.path().to_path_buf()), ..CliOverrides::default() };
        let configuration = Configuration::load(overrides, Default::default()).unwrap();
        let mut project = Project::load(&configuration, ColorChoice::Never).unwrap();
        let file = project
            .server
            .database()
            .files()
            .find(|file| file.name.ends_with(b"Till.sharp"))
            .expect("the project holds its file");
        let arena = LocalArena::new();
        let all = breaks(parse_file(&arena, &file), file.contents(), &|_, _| false);
        let listed: Vec<String> = all.iter().map(|broken| broken.from.clone()).collect();

        let kept = built(&mut project, &configuration, &file, all).unwrap();

        let kept: Vec<String> = kept.into_iter().map(|broken| broken.from).collect();
        let dropped: Vec<&String> = listed.iter().filter(|from| !kept.contains(from)).collect();
        // Without its `throw`, or with its condition forced, `label` could answer null. `most` takes each of its breaks.
        assert_eq!(dropped, ["name == null", "name == null", "throw new global.RuntimeException(\"no name\");"]);
    }
}

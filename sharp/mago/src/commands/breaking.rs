//! The breaks `sharp test --break` runs: those of the analyzer, of a changed statement, that the type checker takes.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use mago_analyzer::breaks::Break;
use mago_database::file::File;

use crate::commands::edit::Change;
use crate::commands::edit::Project;
use crate::config::Configuration;
use crate::error::Error;

/// Those of `breaks`, each a break of `file`, whose statement stands on one of the `changed` lines.
#[cfg_attr(not(test), expect(dead_code, reason = "`--break` enters the parser with its laws"))]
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
#[cfg_attr(not(test), expect(dead_code, reason = "`--break` enters the parser with its laws"))]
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
    use clap::ColorChoice;
    use mago_allocator::LocalArena;
    use mago_analyzer::breaks::breaks;
    use mago_database::DatabaseReader;
    use mago_syntax::parser::parse_file;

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

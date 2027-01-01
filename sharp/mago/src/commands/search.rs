//! `sharp search <pattern>...`: every line of the project that holds a pattern.

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use ignore::WalkBuilder;
use rayon::prelude::*;
use regex::RegexSet;

use mago_database::file::File;

use crate::commands::outline::members;
use crate::commands::read::whole;
use crate::config::Configuration;
use crate::error::Error;

/// Find every line of the project that holds a pattern.
#[derive(Parser, Debug)]
#[command(
    name = "search",
    about = "Find every line of the project that holds a pattern.",
    long_about = "Find every line of the project that holds one of the patterns.\n\n\
                  A pattern is a regular expression, or text as written when it is none. The files `.gitignore` names, \
                  `vendor/` and, without `--include-tests`, `tests/` are not searched."
)]
pub struct SearchCommand {
    /// Regular expressions or text.
    #[arg(required = true, value_name = "PATTERN")]
    pub patterns: Vec<String>,

    /// Print each `.sharp` file that holds a line whole, after the lines.
    #[arg(long)]
    pub read: bool,

    /// Print only the paths of the files that hold a line.
    #[arg(long)]
    pub files_only: bool,

    /// Search `tests/` too.
    #[arg(long)]
    pub include_tests: bool,
}

impl SearchCommand {
    /// Prints each line that holds a pattern as `path:line in Class.member: text`, in the order of the paths.
    ///
    /// # Errors
    ///
    /// Returns the error of compiling the patterns or of reading a file.
    pub fn execute(self, configuration: Configuration) -> Result<ExitCode, Error> {
        let root = configuration.source.workspace;
        let patterns = self
            .patterns
            .iter()
            .map(|pattern| if regex::Regex::new(pattern).is_ok() { pattern.clone() } else { regex::escape(pattern) });
        let patterns = RegexSet::new(patterns).map_err(|error| Error::Workspace(error.to_string()))?;
        let found: Vec<(PathBuf, String)> = files(&root, self.include_tests)
            .par_iter()
            .filter_map(|path| {
                let contents = std::fs::read(path).ok()?;
                // A file that holds a zero byte is no text.
                if contents.contains(&0) {
                    return None;
                }
                let name = path.strip_prefix(&root).unwrap_or(path).display().to_string();
                let text = String::from_utf8_lossy(&contents);
                let hits: Vec<(u32, &str)> =
                    (1..).zip(text.lines()).filter(|(_, line)| patterns.is_match(line)).collect();
                let holders =
                    if hits.is_empty() || self.files_only || path.extension().is_none_or(|kind| kind != "sharp") {
                        Vec::new()
                    } else {
                        members(&File::ephemeral(Cow::Owned(name.clone().into_bytes()), Cow::Owned(contents.clone())))
                    };
                let mut lines = String::new();
                for (number, line) in hits {
                    let holder = holders.iter().find(|(first, last, _)| (*first..=*last).contains(&number));
                    let holder = holder.map_or_else(String::new, |(.., member)| format!(" in {member}"));
                    let _ = writeln!(lines, "{name}:{number}{holder}: {}", line.trim());
                }

                (!lines.is_empty()).then(|| (path.clone(), lines))
            })
            .collect();
        if found.is_empty() {
            eprintln!("No line matches.");

            return Ok(ExitCode::FAILURE);
        }

        for (path, lines) in &found {
            if self.files_only {
                println!("{}", path.strip_prefix(&root).unwrap_or(path).display());
            } else {
                print!("{lines}");
            }
        }
        let sources: Vec<PathBuf> = found
            .into_iter()
            .map(|(path, _)| path)
            .filter(|path| self.read && path.extension().is_some_and(|extension| extension == "sharp"))
            .collect();
        if !sources.is_empty() {
            print!("\n{}", whole(&root, sources)?);
        }

        Ok(ExitCode::SUCCESS)
    }
}

/// The files of the project at `root` that a search reads, in order of their paths.
fn files(root: &Path, include_tests: bool) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = WalkBuilder::new(root)
        // A project's `.gitignore` holds before its first commit too.
        .require_git(false)
        .filter_entry(move |entry| {
            let skipped = entry.file_name() == "vendor" || (!include_tests && entry.file_name() == "tests");

            entry.depth() == 0 || !(skipped && entry.file_type().is_some_and(|kind| kind.is_dir()))
        })
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .map(ignore::DirEntry::into_path)
        .collect();
    files.sort();

    files
}

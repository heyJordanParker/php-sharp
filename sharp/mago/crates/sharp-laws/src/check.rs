//! The laws' check of `sharp build`: proves each law from its `.sharp` file, and refuses each `.sharp` file whose law is
//! not proven.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use mago_codex::graph::strongly_connected_parts;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_sharp_bridge::unit::COMPILED_FOLDER;

use crate::issues;
use crate::program::Program;
use crate::program::place_of;
use crate::reach::Reach;
use crate::solve;
use crate::solve::Record;
use crate::translate::Law;
use crate::translate::TestClaim;
use crate::translate::Translation;

/// The record in the `.sharp` folder of how each law ended, by what its question is made of.
pub const PROOFS: &str = "proofs.json";

/// What [`LawChecker::check`] found.
#[derive(Debug)]
pub struct Checked {
    /// The issues that refuse each file whose law is not proven.
    pub issues: HashMap<FileId, IssueCollection>,
    /// Whether [`PROOFS`] keeps the outcome of each law the check gave one, so a compile with every input as it was gets
    /// each of them again. It keeps none of a law whose question the solver refused, which is a bug in the checker.
    pub outcomes_kept: bool,
}

/// The check of the laws of one workspace.
#[derive(Debug)]
pub struct LawChecker {
    root: PathBuf,
    threads: usize,
}

/// Every law of the translations.
pub(crate) struct Laws<'laws> {
    by_statement: HashMap<&'laws str, &'laws Law>,
    /// The laws that call each other in a cycle.
    cyclic: HashSet<&'laws str>,
}

impl<'laws> Laws<'laws> {
    fn new(translations: &'laws [Arc<Translation>]) -> Self {
        let all: Vec<&Law> = translations.iter().flat_map(|translation| &translation.laws).collect();
        let index: HashMap<&str, usize> =
            all.iter().enumerate().map(|(index, law)| (law.statement.as_str(), index)).collect();
        let successors: Vec<Vec<usize>> = all
            .iter()
            .map(|law| law.proof.laws.iter().filter_map(|(called, ..)| index.get(called.as_str()).copied()).collect())
            .collect();

        let mut cyclic = HashSet::default();
        for part in strongly_connected_parts(&successors) {
            if part.len() > 1 {
                cyclic.extend(part.iter().map(|node| all[*node].statement.as_str()));
            }
        }

        Self { by_statement: all.into_iter().map(|law| (law.statement.as_str(), law)).collect(), cyclic }
    }

    /// The first law `law` calls, transitively, that is in `unproven`. A proof takes the law it calls as a fact, so it
    /// proves nothing beside one that does not hold.
    pub(crate) fn unproven_call(&self, law: &'laws Law, unproven: &HashSet<&str>) -> Option<&'laws str> {
        let mut seen: HashSet<&str> = HashSet::from_iter([law.statement.as_str()]);
        let mut pending = vec![law];
        while let Some(next) = pending.pop() {
            for (called, ..) in &next.proof.laws {
                if !seen.insert(called.as_str()) {
                    continue;
                }
                if unproven.contains(called.as_str()) {
                    return Some(called.as_str());
                }
                pending.extend(self.by_statement.get(called.as_str()));
            }
        }

        None
    }
}

impl LawChecker {
    /// The check of the workspace at `root`, which proves laws on `threads` threads.
    #[must_use]
    pub fn new(root: &Path, threads: usize) -> LawChecker {
        LawChecker { root: root.to_path_buf(), threads }
    }

    /// Proves the laws of `translations` and returns the issues that refuse each file whose law is not proven, and
    /// whether [`PROOFS`] keeps each outcome, as [`Checked`] holds them. `translations` hold each file whose laws a
    /// compile checks, and each file those laws reach, as `reach` gives them, but the files whose errors refuse them.
    /// `errored` holds each file the analysis reported an error in: a law that reaches a declaration no translation
    /// holds is refused for the errors of its file when that file is in it, and else as the checker's bug, as a lowering
    /// that panicked leaves its file untranslated.
    ///
    /// A law is asked once per question: [`PROOFS`] keeps how it ended, proven or not, under the digest of everything
    /// the question is made of, and a law whose digest it holds ends that way again with no solver. When no file states
    /// a law, [`PROOFS`] is deleted.
    ///
    /// # Errors
    ///
    /// Returns an error when the record cannot be written.
    pub fn check(
        &self,
        translations: Vec<Arc<Translation>>,
        reach: &Reach,
        errored: &HashSet<FileId>,
    ) -> io::Result<Checked> {
        let path = self.root.join(COMPILED_FOLDER).join(PROOFS);
        if reach.law_files().next().is_none() {
            return match fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    Err(DatabaseError::io(IOAction::DeleteFile, &path, error).into())
                }
                _ => Ok(Checked { issues: HashMap::default(), outcomes_kept: true }),
            };
        }

        let program = Program::new(&translations);
        let laws = Laws::new(&translations);
        let mut issues: HashMap<FileId, IssueCollection> = HashMap::default();
        let mut asked: Vec<(&Translation, Vec<&Law>)> = Vec::new();
        let mut unproven: HashSet<&str> = HashSet::default();
        for translation in &translations {
            let mut asking = Vec::new();
            for law in &translation.laws {
                let refusals = refused(law, &program, &laws, errored);
                if refusals.is_empty() {
                    asking.push(law);
                    continue;
                }
                unproven.insert(law.statement.as_str());
                if law.test.is_none() {
                    for issue in refusals {
                        report(&mut issues, translation, issue);
                    }
                }
            }
            if !asking.is_empty() {
                asked.push((translation.as_ref(), asking));
            }
        }

        let mut record = Record::read(&path);
        let found = solve::check(&translations, &asked, &laws, unproven, &mut record, self.threads);
        record.write(&path)?;
        for (translation, issue) in found.issues {
            report(&mut issues, translation, issue);
        }
        report_proven_tests(&found.tests, &mut issues);

        Ok(Checked { issues, outcomes_kept: found.kept })
    }
}

/// Reports each test whose every claim is among `proven`, as a law can take its place.
fn report_proven_tests(proven: &[&TestClaim], issues: &mut HashMap<FileId, IssueCollection>) {
    let mut groups: BTreeMap<(FileId, &str), (&TestClaim, usize)> = BTreeMap::new();
    for claim in proven {
        groups.entry((claim.span.file_id, claim.test.as_str())).or_insert((claim, 0)).1 += 1;
    }
    for (claim, count) in groups.into_values() {
        if count == claim.claims {
            issues.entry(claim.span.file_id).or_default().push(issues::test_a_law_proves(claim));
        }
    }
}

/// Records `issue` on the file of its primary annotation: the file of `translation`, which states the law, or the file
/// of the PHP# implementer whose proof of an interface's law it reports, spec sections 22 and 28.
fn report(issues: &mut HashMap<FileId, IssueCollection>, translation: &Translation, issue: Issue) {
    let file = issue
        .annotations
        .iter()
        .find(|annotation| annotation.is_primary())
        .map_or(translation.file, |annotation| annotation.span.file_id);
    issues.entry(file).or_default().push(issue);
}

/// The issues that refuse the laws of `translations` before any proof, as [`LawChecker::check`] reports them.
///
/// Each issue is in the file that states its law, and no solver is asked. `translations` hold each file whose laws
/// are checked and each file those laws reach but the files of `errored`, those whose analysis reported an error.
#[must_use]
#[allow(clippy::implicit_hasher)]
pub fn refusals(translations: &[Arc<Translation>], errored: &HashSet<FileId>) -> HashMap<FileId, IssueCollection> {
    let program = Program::new(translations);
    let laws = Laws::new(translations);
    let mut issues: HashMap<FileId, IssueCollection> = HashMap::default();
    for translation in translations {
        for law in translation.laws.iter().filter(|law| law.test.is_none()) {
            for issue in refused(law, &program, &laws, errored) {
                report(&mut issues, translation, issue);
            }
        }
    }

    issues
}

/// The issues that refuse `law` before any proof: each construct it reaches that the translation does not model, each
/// declaration it reaches and each law it calls that no translation holds, for the errors of its file when its file is
/// in `errored` or unknown, and each call it makes in a cycle of laws. A law with none is asked.
fn refused(law: &Law, program: &Program<'_>, laws: &Laws<'_>, errored: &HashSet<FileId>) -> Vec<Issue> {
    let untranslated = |place: &str, file: Option<FileId>| {
        if file.is_none_or(|file| errored.contains(&file)) {
            issues::refused_reach(law, place)
        } else {
            issues::untranslated(law, place)
        }
    };
    let problems = program.problems(&law.statement);
    // A construct reached in two places of another file stands on the law twice with one message, and prints once.
    let mut printed = HashSet::default();
    let mut issues: Vec<Issue> = problems
        .unmodeled
        .iter()
        .map(|construct| issues::unmodeled(law, construct))
        .filter(|issue| printed.insert((issue.message.clone(), issue.primary_span())))
        .collect();
    issues.extend(problems.missing.iter().map(|missing| untranslated(&missing.place, missing.file)));
    issues.extend(
        law.proof
            .laws
            .iter()
            .filter(|(called, ..)| !laws.by_statement.contains_key(called.as_str()))
            .map(|(called, _, file)| untranslated(&place_of(called), *file)),
    );
    if laws.cyclic.contains(law.statement.as_str()) {
        for (called, span, _) in law.proof.laws.iter().filter(|(called, ..)| laws.cyclic.contains(called.as_str())) {
            issues.push(issues::law_cycle(*span, called));
        }
    }

    issues
}

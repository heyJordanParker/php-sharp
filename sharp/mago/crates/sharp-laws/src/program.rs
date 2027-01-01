//! The declarations a compile's laws can reach, and which of them no question can hold.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use mago_codex::graph::strongly_connected_parts;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::issues;
use crate::translate::Declaration;
use crate::translate::Role;
use crate::translate::Translation;
use crate::translate::Unmodeled;
use crate::translate::Use;
use crate::translate::names;

/// Every declaration of every translation, by its name.
pub(crate) struct Program<'program> {
    declarations: HashMap<&'program str, &'program Declaration>,
    /// The declarations in a cycle of uses that nothing shows the end of: a recursion that does not get smaller, of methods,
    /// or of types other than one type that holds itself, whose own translation refuses it unless it holds itself only
    /// inside containers.
    recursive: HashMap<&'program str, Unmodeled>,
}

/// Why no question can hold a declaration.
#[derive(Default)]
pub(crate) struct Problems {
    pub(crate) unmodeled: Vec<Unmodeled>,
    /// The uses whose declaration no translation holds.
    pub(crate) missing: Vec<Use>,
}

impl<'program> Program<'program> {
    pub(crate) fn new(translations: &'program [Arc<Translation>]) -> Self {
        let mut declarations = HashMap::default();
        for declaration in translations.iter().flat_map(|translation| &translation.declarations) {
            declarations.insert(declaration.key.as_str(), declaration);
        }

        let keys: Vec<&str> = declarations.keys().copied().collect();
        let positions: HashMap<&str, usize> = keys.iter().enumerate().map(|(position, key)| (*key, position)).collect();
        let successors: Vec<Vec<usize>> = keys
            .iter()
            .map(|key| {
                declarations[key].uses.iter().filter_map(|used| positions.get(used.key.as_str()).copied()).collect()
            })
            .collect();
        let mut recursive = HashMap::default();
        for part in strongly_connected_parts(&successors) {
            let cyclic = part.len() > 1 || part.iter().any(|node| successors[*node].contains(node));
            if !cyclic {
                continue;
            }
            let part: Vec<&str> = part.into_iter().map(|node| keys[node]).collect();
            if gets_smaller(&declarations, &part) {
                continue;
            }
            if let [only] = part.as_slice()
                && declarations[only].role == Role::Type
            {
                continue;
            }
            let methods = part.iter().all(|key| declarations[key].role == Role::Definition);
            // A method that assigns a list's rest is why its recursion does not get smaller, so the error names it.
            let reassigned = part.iter().find_map(|key| Some((*key, declarations[key].reassigned_rest.clone()?)));
            for key in part {
                if let Some((assigns, (span, reason))) = &reassigned {
                    recursive.insert(
                        key,
                        Unmodeled {
                            span: *span,
                            what: "a recursion that does not get smaller".to_owned(),
                            place: place_of(assigns),
                            reason: reason.clone().into(),
                        },
                    );
                    continue;
                }
                recursive.insert(
                    key,
                    Unmodeled {
                        span: declarations[key].span,
                        what: if methods {
                            "a recursion that does not get smaller"
                        } else {
                            "a type that holds itself"
                        }
                        .to_owned(),
                        // A type is placed by its own name, as a member is by its class's and its own.
                        place: if methods {
                            place_of(key)
                        } else {
                            names::unescaped(key.rsplit('.').next().unwrap_or(key))
                        },
                        reason: if methods { issues::RECURSION } else { issues::SELF_HOLDING }.into(),
                    },
                );
            }
        }

        Self { declarations, recursive }
    }

    /// Every declaration `key` reads inside, transitively, `key`'s own included: a use that only names a type reaches
    /// nothing of it, since the type is written as values nothing is known of when its own text has a problem.
    fn closure(&self, key: &str) -> (Vec<&'program str>, Vec<Use>) {
        let mut reached = Vec::new();
        let mut missing: Vec<Use> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::default();
        let mut pending = vec![key];
        while let Some(next) = pending.pop() {
            let Some((&key, declaration)) = self.declarations.get_key_value(next) else {
                continue;
            };
            if !seen.insert(key) {
                continue;
            }
            reached.push(key);
            for used in &declaration.uses {
                if self.declarations.contains_key(used.key.as_str()) {
                    if !used.names_only {
                        pending.push(used.key.as_str());
                    }
                } else if (!used.names_only || !used.key.ends_with(".$valid"))
                    && !missing.iter().any(|known| known.key == used.key)
                {
                    missing.push(used.clone());
                }
            }
        }

        (reached, missing)
    }

    /// Why the declaration `key`, or one it reads inside, can be in no question.
    pub(crate) fn problems(&self, key: &str) -> Problems {
        let (reached, missing) = self.closure(key);
        let mut problems = Problems { unmodeled: Vec::new(), missing };
        for reached in reached {
            let declaration = self.declarations[reached];
            for construct in declaration.unmodeled.iter().chain(self.recursive.get(reached)) {
                if !problems.unmodeled.iter().any(|known| known.span == construct.span && known.what == construct.what)
                {
                    problems.unmodeled.push(construct.clone());
                }
            }
        }

        problems
    }
}

/// Whether the methods `part`, of one class, each make one parameter smaller by one step on every call among them, and
/// pass that smaller value as the parameter the method they call makes smaller by the same step, so the recursion
/// ends.
fn gets_smaller(declarations: &HashMap<&str, &Declaration>, part: &[&str]) -> bool {
    let class = |key: &str| key.rsplit_once('.').map(|(class, _)| class.to_owned());
    part.iter().all(|key| {
        let Some(measure) = &declarations[key].measure else {
            return false;
        };
        class(key) == class(part[0])
            && declarations[key].uses.iter().filter(|used| part.contains(&used.key.as_str())).all(|used| {
                let callee = declarations[used.key.as_str()].measure.as_ref();
                used.smaller.is_some_and(|smaller| {
                    smaller.parameter == measure.parameter
                        && callee
                            .is_some_and(|callee| (smaller.argument, &smaller.step) == (callee.parameter, &callee.step))
                })
            })
    })
}

/// `Money.add` of `«App».«Shared».«Money».«add»`.
pub(crate) fn place_of(key: &str) -> String {
    let key = names::unescaped(key);
    let mut parts = key.rsplitn(3, '.');
    match (parts.next(), parts.next()) {
        (Some(member), Some(class)) => format!("{class}.{member}"),
        (Some(name), None) => name.to_owned(),
        _ => key.clone(),
    }
}

/// Writes `bytes` to a temp file in `path`'s folder and renames it over `path`, so a reader never sees a file half
/// written.
pub(crate) fn write_by_rename(path: &Path, bytes: &[u8]) -> Result<(), DatabaseError> {
    let folder = path.parent().unwrap_or(path);
    fs::create_dir_all(folder).map_err(|error| DatabaseError::io(IOAction::CreateFolder, folder, error))?;
    let failed = |error: io::Error| DatabaseError::io(IOAction::WriteFile, path, error);
    let file = tempfile::NamedTempFile::new_in(folder).map_err(failed)?;
    fs::write(file.path(), bytes).map_err(failed)?;
    let (file, written) = file.keep().map_err(|error| failed(error.error))?;
    drop(file);
    fs::rename(&written, path)
        .inspect_err(|_| {
            let _ = fs::remove_file(&written);
        })
        .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_member_is_placed_by_its_class_and_name() {
        assert_eq!(place_of("«App».«Shared».«Money».«add»"), "Money.add");
    }
}

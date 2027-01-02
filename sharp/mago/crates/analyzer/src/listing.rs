//! Sets of names that an analysis read whole, so a later analysis runs again when a name joins or leaves one.

use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;

use mago_codex::metadata::CodebaseMetadata;
use mago_word::Word;

use crate::effects::summary::initial_values;

/// A set of names the analysis of a file read whole, which changes when a name joins or leaves it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Listing {
    /// The class-likes that extend, implement, or use this class-like directly, by its name as written, which the
    /// codebase keys, spec section 24.
    DirectDescendants(Word),
    /// Every class-like below this class-like, by its name as written.
    Descendants(Word),
    /// The initial values a read of a property's initial value can run, spec section 29: every PHP# property that
    /// declares one.
    InitialValues,
    /// The methods an interop attribute, by its mark, gives a PHP function name, by that name in any case, spec section
    /// 23.
    InteropNamesakes(Word, Word),
}

impl Listing {
    /// Answers this listing against `codebase` as a hash. Two codebases answer it alike exactly when no name joined or
    /// left the set it lists.
    #[must_use]
    pub fn answer(&self, codebase: &CodebaseMetadata) -> u64 {
        let mut hasher = DefaultHasher::new();
        match self {
            Self::DirectDescendants(name) => {
                let descendants = codebase
                    .get_class_like(*name)
                    .and_then(|metadata| codebase.direct_classlike_descendants.get(&metadata.name))
                    .into_iter()
                    .flatten()
                    .copied();
                hash_names(&mut hasher, descendants);
            }
            Self::Descendants(name) => hash_names(&mut hasher, codebase.get_class_descendants(*name)),
            Self::InitialValues => {
                let mut properties = initial_values(codebase);
                properties.sort_unstable_by(|left, right| {
                    (left.0.as_bytes(), left.1.as_bytes()).cmp(&(right.0.as_bytes(), right.1.as_bytes()))
                });
                for (class, property) in properties {
                    (class.as_bytes(), property.as_bytes()).hash(&mut hasher);
                }
            }
            Self::InteropNamesakes(mark, name) => {
                let mut methods = codebase.interop_namesakes(*mark, *name).to_vec();
                methods.sort_unstable_by(|left, right| {
                    (left.0.as_bytes(), left.1.as_bytes()).cmp(&(right.0.as_bytes(), right.1.as_bytes()))
                });
                for (class, method) in methods {
                    (class.as_bytes(), method.as_bytes()).hash(&mut hasher);
                }
            }
        }

        hasher.finish()
    }
}

fn hash_names(hasher: &mut DefaultHasher, names: impl IntoIterator<Item = Word>) {
    let mut names = names.into_iter().collect::<Vec<_>>();
    names.sort_unstable_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    for name in names {
        name.as_bytes().hash(hasher);
    }
}

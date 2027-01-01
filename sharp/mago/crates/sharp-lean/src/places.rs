//! Which translation of a library declares what, so a law check reads only the translations its laws reach.

use std::sync::Arc;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_sharp_bridge::unit::source_hash;

use crate::translate::Declaration;
use crate::translate::Translation;

/// The place of each translation of a library among them, by the hash of each Lean name it declares, in order.
///
/// Two names of one hash only make a check read a translation it doesn't need.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TranslationPlaces(Vec<(u64, u32)>);

fn hash_of(key: &str) -> u64 {
    source_hash(key.as_bytes()).iter().take(8).fold(0, |hash, byte| (hash << 8) | u64::from(*byte))
}

impl TranslationPlaces {
    /// The places of `translations`, in their order.
    #[must_use]
    pub fn of(translations: &[Arc<Translation>]) -> Self {
        let mut places: Vec<(u64, u32)> = (0..)
            .zip(translations)
            .flat_map(|(place, translation)| {
                translation.declarations.iter().map(move |declaration| (hash_of(&declaration.key), place))
            })
            .collect();
        places.sort_unstable();
        places.dedup();

        Self(places)
    }

    fn holding(&self, key: &str) -> impl Iterator<Item = u32> + '_ {
        let hash = hash_of(key);
        let first = self.0.partition_point(|(held, _)| *held < hash);

        self.0[first..].iter().take_while(move |(held, _)| *held == hash).map(|(_, place)| *place)
    }

    /// The translations of the library that hold a declaration the laws of `translations` reach, in the library's
    /// order, as `read` gives those at some places. A law reaches each declaration its statement, its proof and its
    /// search for small values use, and each one those use or are a member of, transitively.
    ///
    /// # Errors
    ///
    /// Returns the error of `read`.
    pub fn reached<E>(
        &self,
        translations: &[Arc<Translation>],
        read: impl Fn(&[u32]) -> Result<Vec<Arc<Translation>>, E>,
    ) -> Result<Vec<Arc<Translation>>, E> {
        let declared: HashMap<&str, &Declaration> = translations
            .iter()
            .flat_map(|translation| &translation.declarations)
            .map(|declaration| (declaration.key.as_str(), declaration))
            .collect();
        let mut library: HashMap<u32, Arc<Translation>> = HashMap::default();
        let mut of_library: HashMap<String, (u32, usize)> = HashMap::default();
        let mut seen: HashSet<String> = HashSet::default();
        let mut pending: Vec<String> = translations
            .iter()
            .flat_map(|translation| &translation.laws)
            .flat_map(|law| {
                let searched = law.breaking.iter().flat_map(|breaking| &breaking.uses);
                let used = law.proof.uses.iter().chain(searched).map(|used| &used.key);

                std::iter::once(&law.statement).chain(used).cloned()
            })
            .collect();

        while !pending.is_empty() {
            pending.retain(|key| seen.insert(key.clone()));
            let mut unread: Vec<u32> =
                pending.iter().flat_map(|key| self.holding(key)).filter(|place| !library.contains_key(place)).collect();
            unread.sort_unstable();
            unread.dedup();
            for (place, translation) in unread.iter().zip(read(&unread)?) {
                for (at, declaration) in translation.declarations.iter().enumerate() {
                    of_library.insert(declaration.key.clone(), (*place, at));
                }
                library.insert(*place, translation);
            }

            for key in std::mem::take(&mut pending) {
                let held = of_library.get(&key).map(|(place, at)| &library[place].declarations[*at]);
                for declaration in declared.get(key.as_str()).copied().into_iter().chain(held) {
                    pending.extend(
                        declaration.uses.iter().map(|used| &used.key).filter(|used| !seen.contains(*used)).cloned(),
                    );
                    pending.extend(key.rsplit_once('.').map(|(owner, _)| owner.to_owned()));
                }
            }
        }

        let mut reached: Vec<(u32, Arc<Translation>)> = library.into_iter().collect();
        reached.sort_unstable_by_key(|(place, _)| *place);

        Ok(reached.into_iter().map(|(_, translation)| translation).collect())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::convert::Infallible;

    use mago_database::file::FileId;
    use mago_span::Span;

    use super::*;
    use crate::translate::Law;
    use crate::translate::Role;
    use crate::translate::Use;

    /// A translation that declares each of `declared`, a name with the names it uses.
    fn translation(file: &str, declared: &[(&str, &[&str])]) -> Translation {
        let used = |key: &&str| Use {
            key: (*key).to_owned(),
            file: None,
            place: (*key).to_owned(),
            smaller: None,
            names_only: false,
        };

        Translation {
            file: FileId::new(file.as_bytes()),
            name: file.as_bytes().to_vec(),
            class: None,
            laws: Vec::new(),
            declarations: declared
                .iter()
                .map(|(key, uses)| Declaration {
                    key: (*key).to_owned(),
                    span: Span::dummy(0, 0),
                    text: String::new(),
                    uses: uses.iter().map(used).collect(),
                    unmodeled: Vec::new(),
                    role: Role::Definition,
                    measure: None,
                    opaque: None,
                    reassigned_rest: None,
                })
                .collect(),
            receivers: Vec::new(),
            held: Vec::new(),
            asked: Vec::new(),
        }
    }

    #[test]
    fn a_law_reads_the_library_files_it_reaches_through_uses_and_owners_and_no_other() {
        let library: Vec<Arc<Translation>> = [
            translation("Unused.sharp", &[("Sharp.Unused", &[])]),
            translation("Owner.sharp", &[("Sharp.List", &["Sharp.Size"])]),
            translation("Member.sharp", &[("Sharp.List.map", &[])]),
            translation("Size.sharp", &[("Sharp.Size", &[])]),
        ]
        .map(Arc::new)
        .to_vec();
        let mut project = translation(
            "Cart.sharp",
            &[("App.Cart.law", &["App.Cart.total"]), ("App.Cart.total", &["Sharp.List.map"])],
        );
        project.laws.push(Law {
            name: "law".to_owned(),
            statement: "App.Cart.law".to_owned(),
            span: Span::dummy(0, 0),
            proof: crate::translate::proof::Proof::default(),
            breaking: None,
            broken: None,
            test: None,
        });

        let reached = TranslationPlaces::of(&library)
            .reached(&[Arc::new(project)], |places| {
                Ok::<_, Infallible>(places.iter().map(|place| Arc::clone(&library[*place as usize])).collect())
            })
            .unwrap();

        let names: Vec<&[u8]> = reached.iter().map(|translation| translation.name.as_slice()).collect();
        assert_eq!(names, [b"Owner.sharp".as_slice(), b"Member.sharp", b"Size.sharp"]);
    }
}

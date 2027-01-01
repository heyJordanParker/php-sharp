//! Spec section 10: `Json.encode` writes each `Map` key as JSON text, so it refuses a key that is none.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::Sort;
use crate::types::BOOL;
use crate::types::FLOAT;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    /// Whether the parameter in `slot` of the library's method `member` is marked as written as JSON.
    pub(super) fn encodes(&mut self, member: u32, slot: usize) -> bool {
        let declared = &self.declarations.members[member as usize];
        let (class, at) = (declared.class, declared.at);
        if at.file as usize >= self.tables.files.len()
            || !self.text(self.declarations.classes[class as usize].name).starts_with(b"Sharp\\")
        {
            return false;
        }
        let Some(parameter) = self.member_rows(at, NodeKind::FunctionLikeParameter).nth(slot) else {
            return false;
        };
        let attributes: Vec<_> = self.member_rows(parameter, NodeKind::Attribute).collect();

        self.has_attribute(&attributes, b"EncodedAsJson")
    }

    /// Whether `of` holds, in its collections or the public properties of its classes, a `Map` keyed by what JSON
    /// can't write.
    pub(super) fn unwritable_key(&mut self, of: TypeId, seen: &mut Vec<u32>) -> bool {
        match self.types.shape(of) {
            Shape::Union | Shape::List | Shape::Set | Shape::Iterable => {
                let all = self.types.all[of as usize].arguments.clone();

                all.into_iter().any(|one| self.unwritable_key(one, seen))
            }
            Shape::Map => {
                let (key, value) = (self.types.argument(of, 0), self.types.argument(of, 1));

                self.textless_key(key) || self.unwritable_key(key, seen) || self.unwritable_key(value, seen)
            }
            Shape::Class => {
                let class = self.types.all[of as usize].key;
                let at = self.declarations.classes[class as usize].at;
                if at.file as usize >= self.tables.files.len() || self.library(at.file) || seen.contains(&class) {
                    return false;
                }
                seen.push(class);
                let mut members: Vec<u32> =
                    self.declarations.classes[class as usize].members.values().copied().collect();
                members.sort_unstable();
                let unwritable = members.into_iter().any(|member| {
                    let declared = &self.declarations.members[member as usize];
                    let (sort, at, is_static) = (declared.sort, declared.at, declared.is_static);
                    let written = (at.file as usize) < self.tables.files.len() && at.row != u32::MAX;
                    if sort != Sort::Property || is_static || !written || !self.member_modified(at, b"public") {
                        return false;
                    }
                    let held = self.value_of(member);

                    self.unwritable_key(held, seen)
                });
                seen.pop();

                unwritable
            }
            _ => false,
        }
    }

    fn textless_key(&mut self, key: TypeId) -> bool {
        match self.types.shape(key) {
            Shape::Union => {
                self.types.all[key as usize].arguments.clone().into_iter().any(|one| self.textless_key(one))
            }
            Shape::Class => {
                let class = self.types.all[key as usize].key;
                let declared = &self.declarations.classes[class as usize];
                // A class, a struct or an enum written `: int` or `: string` is stored as one.
                let ours = (declared.at.file as usize) < self.tables.files.len();
                let mut above = declared.above.clone();
                let backing = ours.then(|| self.child(declared.at, NodeKind::EnumBackingTypeHint)).flatten();
                above.extend(backing.and_then(|one| self.child(one, NodeKind::Hint)));

                ours && !above.into_iter().any(|hint| {
                    let written = self.child(hint, NodeKind::LocalIdentifier).unwrap_or(hint);

                    matches!(self.text(self.name(written)), b"int" | b"string")
                })
            }
            _ => key == FLOAT || key == BOOL,
        }
    }
}

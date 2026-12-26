//! What a class takes from the traits it uses, where the `use` renames a method or picks which trait gives it.

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Method;
use mago_syntax::cst::TraitUseAdaptation;
use mago_syntax::cst::TraitUseMethodReference;
use mago_syntax::cst::TraitUseSpecification;

use super::Front;
use super::full_name;

impl<'program> Front<'program> {
    /// What the `use`s of the class say of the traits' methods.
    fn adaptations(&self, class: usize) -> impl Iterator<Item = &'program TraitUseAdaptation<'program>> {
        let members = self.classes.get(class).map_or(&[][..], |declared| declared.members);

        members
            .iter()
            .filter_map(|member| match member {
                ClassLikeMember::TraitUse(used) => match &used.specification {
                    TraitUseSpecification::Concrete(written) => Some(written.adaptations.iter()),
                    TraitUseSpecification::Abstract(_) => None,
                },
                _ => None,
            })
            .flatten()
    }

    /// The method the class takes from a trait by the name, and the declaration whose text holds it.
    pub(super) fn trait_method(&self, class: usize, name: &[u8]) -> Option<(usize, &'program Method<'program>)> {
        let declared = self.classes.get(class)?;
        let names = self.names.get(declared.unit)?;
        let traits = || declared.traits.iter().filter_map(|used| self.class_named(used));
        for adaptation in self.adaptations(class) {
            let TraitUseAdaptation::Alias(written) = adaptation else {
                continue;
            };
            if !written.alias.as_ref().is_some_and(|alias| alias.value.eq_ignore_ascii_case(name)) {
                continue;
            }

            return match &written.method_reference {
                TraitUseMethodReference::Identifier(method) => {
                    traits().find_map(|used| self.declaring(used, method.value))
                }
                TraitUseMethodReference::Absolute(reference) => {
                    let used = self.class_named(full_name(names, &reference.trait_name))?;

                    self.declaring(used, reference.method_name.value)
                }
            };
        }
        let passed_over: Vec<usize> = self
            .adaptations(class)
            .filter_map(|adaptation| match adaptation {
                TraitUseAdaptation::Precedence(written)
                    if written.method_reference.method_name.value.eq_ignore_ascii_case(name) =>
                {
                    Some(written.trait_names.iter())
                }
                _ => None,
            })
            .flatten()
            .filter_map(|passed| self.class_named(full_name(names, passed)))
            .collect();

        traits().filter(|used| !passed_over.contains(used)).find_map(|used| self.declaring(used, name))
    }

    /// The name of each method the class has, its own and its traits', those a `use` renames included.
    pub(super) fn method_names(&self, class: usize) -> Vec<&'program [u8]> {
        let members = self.members_of(class).into_iter();
        let mut names: Vec<_> = members
            .filter_map(|(_, member)| match member {
                ClassLikeMember::Method(method) => Some(method.name.value),
                _ => None,
            })
            .collect();
        names.extend(self.adaptations(class).filter_map(|adaptation| match adaptation {
            TraitUseAdaptation::Alias(written) => written.alias.as_ref().map(|alias| alias.value),
            TraitUseAdaptation::Precedence(_) => None,
        }));

        names
    }

    /// The declaration whose text holds a method the class has: its own, or the trait's that writes it.
    pub(super) fn holding(&self, class: usize, method: &Method<'_>) -> usize {
        self.written_in(class, method).unwrap_or(class)
    }

    fn written_in(&self, class: usize, method: &Method<'_>) -> Option<usize> {
        let declared = self.classes.get(class)?;
        let own = declared
            .members
            .iter()
            .any(|member| matches!(member, ClassLikeMember::Method(held) if held.name.span == method.name.span));
        if own {
            return Some(class);
        }

        declared.traits.iter().find_map(|used| self.written_in(self.class_named(used)?, method))
    }
}

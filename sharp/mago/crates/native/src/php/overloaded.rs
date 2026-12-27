//! A property the class does not declare, where the class answers for it by PHP's `__get` and its like.

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::is_this;

const METHODS: [&[u8]; 4] = [b"__get", b"__set", b"__isset", b"__unset"];

impl Front<'_> {
    /// Whether the access is to a property that neither the class of its object nor one above it declares, and one of
    /// them, or one below, answers for, so the program finds it by its name while it runs.
    pub(super) fn overloaded(&self, body: &Body, access: &PropertyAccess<'_>) -> bool {
        if self.script {
            return false;
        }
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return false;
        };
        let class = match access.object {
            object if is_this(object) => Some(self.class),
            Expression::Variable(Variable::Direct(variable)) => {
                body.names.get(variable.name).and_then(|local| body.classes.get(local.0).copied().flatten())
            }
            _ => None,
        };

        class.is_some_and(|class| !self.declares_property(class, name.value) && self.answers(class))
    }

    /// Names each of the methods a used class has, as the methods a program calls by name.
    pub(super) fn name_overloading(&mut self) {
        let has = |method: &&[u8]| self.used.iter().any(|used| self.method_of(used.declared, method).is_some());
        let named: Vec<Vec<u8>> = METHODS.into_iter().filter(has).map(<[u8]>::to_vec).collect();
        self.raises |= !named.is_empty();
        self.named.extend(named);
    }

    /// Whether the class, or one above it, declares a property of the name.
    fn declares_property(&self, class: usize, name: &[u8]) -> bool {
        let written = |variable: &[u8]| variable.strip_prefix(b"$") == Some(name);

        self.closure(class).into_iter().any(|held| {
            self.members_of(held).into_iter().any(|(_, member)| match member {
                ClassLikeMember::Property(Property::Plain(plain)) => {
                    plain.items.iter().any(|item| written(item.variable().name))
                }
                ClassLikeMember::Property(Property::Hooked(hooked)) => written(hooked.item.variable().name),
                ClassLikeMember::Method(method) => {
                    method.parameter_list.parameters.iter().any(|parameter| {
                        parameter.modifiers.iter().next().is_some() && written(parameter.variable.name)
                    })
                }
                _ => false,
            })
        })
    }

    /// Whether an object the class names may have one of the methods: its own, one above, or one a class below declares.
    fn answers(&self, class: usize) -> bool {
        let has = |held: usize| METHODS.iter().any(|method| self.method_of(held, method).is_some());

        has(class) || (0..self.classes.len()).any(|held| self.closure(held).contains(&class) && has(held))
    }
}

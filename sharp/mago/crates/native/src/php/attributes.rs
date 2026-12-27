//! The rows `ReflectionAttribute` reads: each attribute a text writes on a class, a member, a parameter or a
//! function, with the function that builds its arguments when they are asked for.

use mago_syntax::cst::AttributeList;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::PartialArgument;
use mago_syntax::cst::Property;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::Statement;

use super::Body;
use super::Front;
use super::boxed;
use super::full_name;
use super::script::scripted;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// One attribute, as one declaration of the text writes it.
pub struct Attribute {
    /// The class it is on, or nothing for a function.
    pub class: Vec<u8>,
    /// `class`, `property`, `constant`, `method`, `parameter` or `function`.
    pub kind: &'static str,
    /// The member's or function's name, nothing for a class.
    pub member: Vec<u8>,
    /// A parameter's position, and 0 otherwise.
    pub index: i64,
    /// The attribute's class.
    pub attribute: Vec<u8>,
    /// The function that builds its arguments, by its name, which no code can write.
    pub arguments: Vec<u8>,
}

/// The rows, and the function each names, by its name and its number.
type Found = (Vec<Attribute>, Vec<(Vec<u8>, mir::FunctionId)>);

/// Where the attributes of one list are written.
#[derive(Clone, Copy)]
struct Place<'name> {
    /// The class its arguments are read in.
    scope: usize,
    class: &'name [u8],
    kind: &'static str,
    member: &'name [u8],
    index: i64,
}

/// A property's name without its `$`.
fn variable_name(name: &[u8]) -> Vec<u8> {
    name.strip_prefix(b"$").unwrap_or(name).to_vec()
}

impl<'program> Front<'program> {
    /// The attributes written in the statements, whose functions are of the class `top`, each with what declares the
    /// function that builds its arguments.
    pub(super) fn written_attributes(
        &mut self,
        statements: &'program [Statement<'program>],
        top: usize,
    ) -> Result<Found, Unsupported> {
        let mut found = (Vec::new(), Vec::new());
        for statement in statements {
            self.attributes_within(Node::Statement(statement), top, &mut found)?;
        }

        Ok(found)
    }

    fn attributes_within(
        &mut self,
        node: Node<'program, 'program>,
        top: usize,
        found: &mut Found,
    ) -> Result<(), Unsupported> {
        match node {
            Node::Class(class) => {
                self.class_attributes(&class.name, &class.attribute_lists, &class.members, found)?;
            }
            Node::Interface(interface) => {
                self.class_attributes(&interface.name, &interface.attribute_lists, &interface.members, found)?;
            }
            Node::Trait(used) => self.class_attributes(&used.name, &used.attribute_lists, &used.members, found)?,
            Node::Enum(cases) => self.class_attributes(&cases.name, &cases.attribute_lists, &cases.members, found)?,
            Node::Function(function) => {
                let full = self.names[0].resolve(&function.name).unwrap_or(function.name.value);
                let place = Place { scope: top, class: b"", kind: "function", member: full, index: 0 };
                self.listed_attributes(&place, &function.attribute_lists, found)?;
                for (index, parameter) in (0..).zip(&function.parameter_list.parameters) {
                    let place = Place { kind: "parameter", index, ..place };
                    self.listed_attributes(&place, &parameter.attribute_lists, found)?;
                }
            }
            _ => {}
        }
        let mut within = Vec::new();
        node.visit_children(&mut |child| within.push(child));
        for child in within {
            self.attributes_within(child, top, found)?;
        }

        Ok(())
    }

    fn class_attributes(
        &mut self,
        name: &LocalIdentifier<'program>,
        lists: &'program Sequence<'program, AttributeList<'program>>,
        members: &'program Sequence<'program, ClassLikeMember<'program>>,
        found: &mut Found,
    ) -> Result<(), Unsupported> {
        let full = self.names[0].resolve(name).unwrap_or(name.value);
        let Some(scope) = self.class_named(full) else {
            return Ok(());
        };
        let place = Place { scope, class: full, kind: "class", member: b"", index: 0 };
        self.listed_attributes(&place, lists, found)?;
        for member in members {
            match member {
                ClassLikeMember::Property(property) => {
                    let (lists, names): (_, Vec<_>) = match property {
                        Property::Plain(plain) => {
                            let names = plain.items.iter().map(|item| variable_name(item.variable().name));

                            (&plain.attribute_lists, names.collect())
                        }
                        Property::Hooked(hooked) => {
                            (&hooked.attribute_lists, vec![variable_name(hooked.item.variable().name)])
                        }
                        Property::Computed(computed) => {
                            (&computed.attribute_lists, vec![variable_name(computed.variable.name)])
                        }
                    };
                    for name in names {
                        let place = Place { kind: "property", member: &name, ..place };
                        self.listed_attributes(&place, lists, found)?;
                    }
                    // Reflection reads a hook as a method of this name.
                    if let Property::Hooked(hooked) = property {
                        let name = variable_name(hooked.item.variable().name);
                        for hook in &hooked.hook_list.hooks {
                            let member = [b"$".as_slice(), &name, b"::", hook.name.value].concat();
                            let place = Place { kind: "method", member: &member, ..place };
                            self.listed_attributes(&place, &hook.attribute_lists, found)?;
                        }
                    }
                }
                ClassLikeMember::Constant(constant) => {
                    for item in &constant.items {
                        let place = Place { kind: "constant", member: item.name.value, ..place };
                        self.listed_attributes(&place, &constant.attribute_lists, found)?;
                    }
                }
                ClassLikeMember::Method(method) => {
                    let place = Place { kind: "method", member: method.name.value, ..place };
                    self.listed_attributes(&place, &method.attribute_lists, found)?;
                    for (index, parameter) in (0..).zip(&method.parameter_list.parameters) {
                        let place = Place { kind: "parameter", index, ..place };
                        self.listed_attributes(&place, &parameter.attribute_lists, found)?;
                    }
                }
                _ => {}
            }
        }

        Ok(())
    }

    fn listed_attributes(
        &mut self,
        place: &Place<'_>,
        lists: &'program Sequence<'program, AttributeList<'program>>,
        found: &mut Found,
    ) -> Result<(), Unsupported> {
        for attribute in lists.iter().flat_map(|list| list.attributes.iter()) {
            let before = self.enter((place.scope, place.scope));
            let mut body = Body { returns: Some((Type::Mixed, None)), ..Body::default() };
            let mut items = Vec::new();
            for argument in attribute.argument_list.iter().flat_map(|list| list.arguments.iter()) {
                items.push(match argument {
                    PartialArgument::Positional(argument) => {
                        mir::Item::Next(self.value_of(&mut body, argument.value, Type::Mixed)?)
                    }
                    PartialArgument::Named(argument) => {
                        let key = boxed(Type::Text, mir::Expression::Text(argument.name.value.to_vec()));

                        mir::Item::At(key, self.value_of(&mut body, argument.value, Type::Mixed)?)
                    }
                    _ => return self.refuse(attribute, "An attribute argument with a placeholder"),
                });
            }
            let written = full_name(&self.names[0], &attribute.name).to_vec();
            self.enter(before);
            let name = format!("\0attribute\0{}", found.0.len()).into_bytes();
            let id = self.function_of(place.scope, &name);
            let built = boxed(Type::Array, mir::Expression::ArrayOf(items));
            self.closures.insert(id.0 - self.first, scripted(&name, 0, body, Vec::new(), built));
            found.1.push((name.clone(), id));
            found.0.push(Attribute {
                class: place.class.to_vec(),
                kind: place.kind,
                member: place.member.to_vec(),
                index: place.index,
                attribute: written,
                arguments: name,
            });
        }

        Ok(())
    }
}

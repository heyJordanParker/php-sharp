//! `new class {}`.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use mago_allocator::Arena;
use mago_allocator::LocalArena;
use mago_hash::HashSet;
use mago_span::HasSpan;
use mago_syntax::cst::AnonymousClass;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::PartialArgument;

use super::Body;
use super::Declared;
use super::Front;
use super::Unit;
use super::Value;
use super::full_name;
use super::visit_code;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// How many anonymous classes have been declared, which keeps their names apart.
static DECLARED: AtomicUsize = AtomicUsize::new(0);

/// Adds each anonymous class under the node to the classes. PHP names one after the class it extends, or the first
/// interface it implements, then `@anonymous` and what tells it from the others after a NUL byte.
pub(super) fn find_anonymous<'program>(
    node: Node<'program, 'program>,
    unit: &Unit<'_, 'program>,
    arena: &'program LocalArena,
    found: &mut Vec<Declared<'program>>,
) {
    if let Node::AnonymousClass(class) = node {
        let parent = class.extends.iter().flat_map(|list| list.types.iter()).next();
        let parent = parent.map(|name| full_name(unit.names, name));
        let implements = class.implements.iter().flat_map(|list| list.types.iter());
        let implements: Vec<_> = implements.map(|name| full_name(unit.names, name)).collect();
        let traits = class.members.iter().flat_map(|member| match member {
            ClassLikeMember::TraitUse(used) => {
                used.trait_names.iter().map(|name| full_name(unit.names, name)).collect()
            }
            _ => Vec::new(),
        });
        let after = parent.or_else(|| implements.first().copied()).unwrap_or(b"class");
        let number = DECLARED.fetch_add(1, Ordering::Relaxed);
        let name = [after, format!("@anonymous\0{number}").as_bytes()].concat();
        let name: &[u8] = arena.alloc_slice_copy(&name);
        found.push(Declared {
            is_trait: false,
            traits: traits.collect(),
            file: unit.file,
            strict: unit.strict,
            unit: unit.place,
            full: name,
            name,
            members: class.members.as_slice(),
            implements,
            class: None,
            anonymous: Some(class),
            enumeration: None,
            parent,
            written: Some((class.span(), class.class.span)),
            attributes: &[],
        });
    }
    visit_code(node, &mut |child| find_anonymous(child, unit, arena, found));
}

/// Takes everything from each anonymous class of a file that no `new` has reached, so that no check of what it extends,
/// and no call, brings it into the program.
pub(super) fn leave_dormant(classes: &mut [Declared<'_>], reached: &HashSet<(usize, u32)>) {
    for held in classes {
        let Some(node) = held.anonymous else { continue };
        if !reached.contains(&(held.unit, node.left_brace.start.offset)) {
            held.parent = None;
            held.implements = Vec::new();
            held.traits = Vec::new();
            held.members = &[];
        }
    }
}

impl Front<'_> {
    pub(super) fn anonymous_object(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        node: &AnonymousClass<'_>,
    ) -> Result<Value, Unsupported> {
        // A text's own classes are those of unit 0, and a file's are found by where they are written.
        let found = self.classes.iter().position(|declared| {
            let here = declared.anonymous.is_some_and(|held| held.left_brace == node.left_brace);
            here && (!self.script || declared.unit == 0)
        });
        let Some(class) = found else {
            return self.refuse(expression, "An anonymous class outside a text");
        };
        let site = (self.classes[class].unit, node.left_brace.start.offset);
        if !self.script && !self.reached.contains(&site) {
            self.asked.push(site);
            // The program is lowered again with the class in it, which drops what this pass makes of the `new`.
            return Ok((mir::Expression::Null(Type::Mixed), Type::Mixed));
        }
        let mut written = Vec::new();
        for argument in node.argument_list.iter().flat_map(|list| list.arguments.iter()) {
            match argument {
                PartialArgument::Positional(one) => written.push(Argument::Positional(one.clone())),
                _ => return self.refuse(expression, "A named or a spread argument"),
            }
        }

        self.object_of(body, expression, class, &written)
    }
}

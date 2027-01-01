//! Spec section 34: the field a PHP# method keeps the object it returns in, which the checks of `synchronized` read.

use mago_names::ResolvedNames;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Closure;
use mago_syntax::cst::Expression;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Return;
use mago_syntax::cst::UnaryPostfix;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::walker::MutWalker;
use mago_word::Word;
use mago_word::word;

use crate::scanner::Context;
use crate::this_field::local_name;
use crate::this_field::this_field;

/// The members of a `List`, a `Map` or a `Set` that change the collection they are called on.
const CHANGES_A_COLLECTION: [&[u8]; 8] =
    [b"add", b"insert", b"remove", b"removeAt", b"removeFirst", b"removeLast", b"set", b"getOrPut"];

/// What the method with `body` does with the fields of `this`.
pub(crate) struct Keeps {
    /// The field of `this` it returns an object from, or `None` when it returns none of its own: the field a `return`
    /// reaches through `this`, as in `return this.loaded;` and `return this.loaded.get(id);`, or the field a returned
    /// local was stored in, as `user` is in `this.loaded.set(id, user); return user;`.
    pub kept_result: Option<Word>,
    /// Whether it assigns a field of `this`, or a part of one, as in `this.count++` and `this.pages[url] = page`.
    pub writes_this: bool,
    /// The fields of `this` it calls a member on that would change a collection, as in `this.seen.add(id)`.
    pub grows: Vec<Word>,
}

pub(crate) fn keeps(body: &MethodBody<'_>, context: &Context<'_, '_>) -> Keeps {
    let mut found = Kept {
        names: context.resolved_names,
        stored: Vec::new(),
        returned: Vec::new(),
        writes: false,
        grows: Vec::new(),
    };
    match body {
        MethodBody::Concrete(block) => found.walk_block(block, &mut ()),
        MethodBody::Expression(body) => found.note_return(body.expression),
        MethodBody::Abstract(_) => {}
    }

    let kept_result = found.returned.iter().find_map(|returned| match returned {
        Returned::Field(field) => Some(*field),
        Returned::Local(name) => found.stored.iter().find(|(local, _)| local == name).map(|(_, field)| *field),
    });

    Keeps { kept_result, writes_this: found.writes, grows: found.grows }
}

enum Returned {
    Field(Word),
    Local(Word),
}

struct Kept<'names, 'arena> {
    names: &'names ResolvedNames<'arena>,
    stored: Vec<(Word, Word)>,
    returned: Vec<Returned>,
    writes: bool,
    grows: Vec<Word>,
}

impl Kept<'_, '_> {
    fn note_return(&mut self, expression: &Expression<'_>) {
        if let Some(field) = this_field(self.names, expression) {
            self.returned.push(Returned::Field(word(field)));
        } else if let Some(name) = local_name(self.names, expression) {
            self.returned.push(Returned::Local(word(name)));
        }
    }

    fn note_stored(&mut self, field: &[u8], value: &Expression<'_>) {
        if let Some(name) = local_name(self.names, value) {
            self.stored.push((word(name), word(field)));
        }
    }
}

impl<'ast, 'arena> MutWalker<'ast, 'arena, ()> for Kept<'_, 'arena> {
    fn walk_in_return(&mut self, r#return: &'ast Return<'arena>, _: &mut ()) {
        if let Some(value) = r#return.value {
            self.note_return(value);
        }
    }

    fn walk_in_assignment(&mut self, assignment: &'ast Assignment<'arena>, _: &mut ()) {
        if let Some(field) = this_field(self.names, assignment.lhs) {
            self.writes = true;
            self.note_stored(field, assignment.rhs);
        }
    }

    fn walk_in_unary_prefix(&mut self, unary: &'ast UnaryPrefix<'arena>, _: &mut ()) {
        if unary.operator.is_increment_or_decrement() && this_field(self.names, unary.operand).is_some() {
            self.writes = true;
        }
    }

    fn walk_in_unary_postfix(&mut self, unary: &'ast UnaryPostfix<'arena>, _: &mut ()) {
        if this_field(self.names, unary.operand).is_some() {
            self.writes = true;
        }
    }

    fn walk_in_method_call(&mut self, call: &'ast MethodCall<'arena>, _: &mut ()) {
        if let Some(field) = this_field(self.names, call.object) {
            for_each_argument(&call.argument_list, |value| self.note_stored(field, value));
            if let ClassLikeMemberSelector::Identifier(method) = &call.method
                && CHANGES_A_COLLECTION.contains(&method.value)
            {
                self.grows.push(word(field));
            }
        }
    }

    fn walk_closure(&mut self, _closure: &'ast Closure<'arena>, _: &mut ()) {}

    fn walk_arrow_function(&mut self, _arrow_function: &'ast ArrowFunction<'arena>, _: &mut ()) {}
}

fn for_each_argument<'arena>(
    arguments: &'arena ArgumentList<'arena>,
    mut each: impl FnMut(&'arena Expression<'arena>),
) {
    for argument in &arguments.arguments {
        match argument {
            Argument::Positional(argument) => each(argument.value),
            Argument::Named(argument) => each(argument.value),
        }
    }
}

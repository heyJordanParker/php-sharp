//! Spec section 2: what a PHP# constructor keeps of each parameter, which the checks of a borrow read.

use mago_hash::HashMap;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_syntax::cst::Access;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::ConstructorInitializer;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::MethodBody;
use mago_syntax::walker::MutWalker;

use crate::borrow::Borrow;
use crate::borrow::Constructor;
use crate::borrow::Handed;
use crate::borrow::arguments_of;
use crate::borrow::borrowed;
use crate::this_field::this_field;

/// For each parameter a constructor keeps, its place and the constructors that all have to keep it too: none where
/// the constructor keeps it in a field itself.
#[must_use]
pub fn kept_borrows<'arena>(
    names: &ResolvedNames<'arena>,
    parameters: &FunctionLikeParameterList<'arena>,
    initializer: Option<&ConstructorInitializer<'arena>>,
    body: &'arena MethodBody<'arena>,
) -> Vec<(u32, Vec<Handed>)> {
    let mut walker = Kept { names, locals: HashMap::default(), found: Vec::new() };
    for (place, parameter) in parameters.parameters.iter().enumerate() {
        let place = place as u32;
        if parameter.is_promoted_property() {
            walker.found.push((place, Vec::new()));
        }
        let borrow = Borrow { origin: place, handed: Vec::new(), lambda: false };
        walker.locals.insert(parameter.variable.span.start.offset, vec![borrow]);
    }
    if let Some(initializer) = initializer {
        let constructor = if initializer.is_super() { Constructor::Super } else { Constructor::This };
        let arguments = initializer.argument_list.arguments.iter();
        let handed = arguments_of(names, constructor, arguments, &|declaration| walker.local(declaration));
        walker.keep(handed);
    }
    if let MethodBody::Concrete(block) = body {
        walker.walk_block(block, &mut ());
    }

    walker.found
}

struct Kept<'names, 'arena> {
    names: &'names ResolvedNames<'arena>,
    locals: HashMap<u32, Vec<Borrow>>,
    found: Vec<(u32, Vec<Handed>)>,
}

impl<'arena> Kept<'_, 'arena> {
    fn local(&self, declaration: u32) -> Vec<Borrow> {
        self.locals.get(&declaration).cloned().unwrap_or_default()
    }

    fn keep(&mut self, borrows: Vec<Borrow>) {
        for borrow in borrows {
            let kept = (borrow.origin, borrow.handed);
            if !self.found.contains(&kept) {
                self.found.push(kept);
            }
        }
    }

    fn value(&self, expression: &Expression<'arena>) -> Vec<Borrow> {
        borrowed(self.names, expression, &|declaration| self.local(declaration))
    }
}

/// The expression a write to `target` changes: `this.pages` of `this.pages[url]`.
fn written<'ast, 'arena>(target: &'ast Expression<'arena>) -> &'ast Expression<'arena> {
    match target {
        Expression::ArrayAccess(access) => written(access.array),
        Expression::ArrayAppend(append) => written(append.array),
        Expression::Parenthesized(parenthesized) => written(parenthesized.expression),
        target => target,
    }
}

impl<'arena> MutWalker<'arena, 'arena, ()> for Kept<'_, 'arena> {
    fn walk_in_local_declaration(&mut self, declaration: &'arena LocalDeclaration<'arena>, _: &mut ()) {
        if let [name] = declaration.target.names().as_slice() {
            let value = self.value(declaration.value);
            self.locals.insert(name.span.start.offset, value);
        }
    }

    fn walk_in_assignment(&mut self, assignment: &'arena Assignment<'arena>, _: &mut ()) {
        let target = written(assignment.lhs);
        let value = self.value(assignment.rhs);
        if let Expression::ConstantAccess(access) = target
            && let Some(Binding::Local(local)) = self.names.binding(&access.name)
        {
            self.locals.entry(local.declaration.start.offset).or_default().extend(value);

            return;
        }
        let field = matches!(target, Expression::ConstantAccess(access)
            if matches!(self.names.binding(&access.name), Some(Binding::Member)))
            || matches!(target, Expression::Access(Access::Property(_)) if this_field(self.names, target).is_some());
        if field {
            self.keep(value);
        }
    }
}

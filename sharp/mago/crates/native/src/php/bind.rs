//! `Closure`'s static methods: `Closure::bind` of a closure the call writes, whose code then runs as code of the class
//! the call names, and `Closure::fromCallable`.

use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::StaticMethodCall;

use super::Body;
use super::Front;
use super::Unsupported;
use super::full_name;
use super::is_closure;
use super::reads_this;
use crate::mir;
use crate::mir::Type;

/// The class a `Class::class` names.
fn named_class<'call>(expression: &Expression<'call>) -> Option<&'call Expression<'call>> {
    match expression {
        Expression::Access(Access::ClassConstant(access)) => match &access.constant {
            ClassLikeConstantSelector::Identifier(name) if name.value.eq_ignore_ascii_case(b"class") => {
                Some(access.class)
            }
            _ => None,
        },
        _ => None,
    }
}

/// Whether the closure takes no object, or names none where it may take one.
fn takes_no_object(closure: &Expression<'_>) -> bool {
    match closure {
        Expression::ArrowFunction(arrow) => arrow.r#static.is_some() || !reads_this(Node::Expression(arrow.expression)),
        Expression::Closure(closure) => {
            let mut statements = closure.body.statements.iter();

            closure.r#static.is_some() || !statements.any(|statement| reads_this(Node::Statement(statement)))
        }
        _ => false,
    }
}

impl Front<'_> {
    /// The closure a static method of `Closure` gives, or nothing for a call of another class's method, and for a
    /// binding that only the running program knows.
    pub(super) fn closure_made(
        &mut self,
        body: &mut Body,
        call: &StaticMethodCall<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let (Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) = (call.class, &call.method)
        else {
            return Ok(None);
        };
        let unit = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit));
        if self.script || !unit.is_some_and(|unit| is_closure(full_name(unit, class))) {
            return Ok(None);
        }
        let mut arguments = Vec::new();
        for argument in call.argument_list.arguments.iter() {
            match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => arguments.push(one.value),
                _ => return Ok(None),
            }
        }
        if method.value.eq_ignore_ascii_case(b"fromCallable")
            && let [callable] = arguments.as_slice()
        {
            let value = self.value_of(body, callable, Type::Mixed)?;
            let from = mir::Expression::Text(self.classes[self.class].full.to_vec());
            (self.raises, self.computed) = (true, true);

            return Ok(Some(mir::Expression::Runtime("sharp_closure_of", Type::Mixed, vec![value, from])));
        }
        if method.value.eq_ignore_ascii_case(b"bind")
            && let [closure, Expression::Literal(Literal::Null(_)), rest @ ..] = arguments.as_slice()
            && takes_no_object(closure)
        {
            let scope = match rest {
                [] => self.class,
                [scope] => match named_class(scope) {
                    Some(Expression::Static(_)) | None => return Ok(None),
                    Some(named) => self.class_of_name(named)?,
                },
                _ => return Ok(None),
            };

            return self.bound_to_class(body, closure, scope).map(Some);
        }

        Ok(None)
    }

    /// The closure as code of the class, with no object.
    fn bound_to_class(
        &mut self,
        body: &mut Body,
        closure: &Expression<'_>,
        scope: usize,
    ) -> Result<mir::Expression, Unsupported> {
        let this = body.names.remove(b"$this".as_slice());
        let (class, bound) = (std::mem::replace(&mut self.class, scope), std::mem::replace(&mut self.bound, scope));
        let enclosing = self.enclosing.clone();
        self.enclosing.class = self.classes[scope].full.to_vec();
        self.enclosing.bound = false;
        let made = self.value_of(body, closure, Type::Mixed);
        self.enclosing = enclosing;
        (self.class, self.bound) = (class, bound);
        if let Some(this) = this {
            body.names.insert(b"$this".to_vec(), this);
        }

        made
    }
}

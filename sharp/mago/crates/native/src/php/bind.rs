//! `Closure::bind`, `bindTo` and `call` of a closure the call writes, whose code then runs as code of the class the call
//! names and with the object it names, and `Closure::fromCallable`.

use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Node;
use mago_syntax::cst::StaticMethodCall;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Unsupported;
use super::boxed;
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

/// The expression with no parentheses around it.
fn unwrapped<'call>(mut expression: &'call Expression<'call>) -> &'call Expression<'call> {
    while let Expression::Parenthesized(held) = expression {
        expression = held.expression;
    }

    expression
}

/// Whether both read one variable.
fn same_variable(one: &Expression<'_>, other: &Expression<'_>) -> bool {
    matches!((one, other), (Expression::Variable(Variable::Direct(one)), Expression::Variable(Variable::Direct(other)))
        if one.name == other.name)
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
            && let [closure, rest @ ..] = arguments.as_slice()
        {
            return self.closure_bound(body, closure, rest);
        }

        Ok(None)
    }

    /// What `(function () { ... })->call($object)` and `->bindTo($object, Name::class)` of a closure the call writes
    /// give, or nothing for any other call.
    pub(super) fn closure_method(
        &mut self,
        body: &mut Body,
        call: &MethodCall<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let (closure, ClassLikeMemberSelector::Identifier(method)) = (unwrapped(call.object), &call.method) else {
            return Ok(None);
        };
        if self.script || !matches!(closure, Expression::Closure(_) | Expression::ArrowFunction(_)) {
            return Ok(None);
        }
        let mut arguments = Vec::new();
        for argument in call.argument_list.arguments.iter() {
            match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => arguments.push(one.value),
                _ => return Ok(None),
            }
        }
        if method.value.eq_ignore_ascii_case(b"bindTo") {
            return self.closure_bound(body, closure, &arguments);
        }
        let [object, passed @ ..] = arguments.as_slice() else {
            return Ok(None);
        };
        if !method.value.eq_ignore_ascii_case(b"call") {
            return Ok(None);
        }
        // The closure runs as code of the object's own class.
        let (value, kind) = self.value(body, object)?;
        let Some(scope) = self.class_of(body, &value).filter(|_| kind == Type::Object) else {
            return Ok(None);
        };
        let held = body.temporary((Type::Object, Some(scope)));
        let made = self.bound_to_class(body, closure, scope, Some(held))?;
        let mut values = vec![made];
        for argument in passed {
            values.push(self.value_of(body, argument, Type::Mixed)?);
        }
        let (ran, _) = self.value_called(closure, values)?;

        Ok(Some(mir::Expression::Around(vec![mir::Statement::Set(held, value)], Box::new(ran), Vec::new())))
    }

    /// The closure bound to the object and to the class that the arguments of `bind` name, or nothing where only the
    /// running program knows which class that is.
    fn closure_bound(
        &mut self,
        body: &mut Body,
        closure: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        if !matches!(closure, Expression::Closure(_) | Expression::ArrowFunction(_)) {
            return Ok(None);
        }
        let (object, scope) = match arguments {
            [object] => (object, None),
            [object, scope] => (object, Some(scope)),
            _ => return Ok(None),
        };
        let named = match scope.map(|scope| (named_class(scope), scope)) {
            None => Some(self.class),
            Some((Some(Expression::Static(_)), _)) => None,
            Some((Some(named), _)) => Some(self.class_of_name(named)?),
            Some((None, _)) => None,
        };
        if matches!(object, Expression::Literal(Literal::Null(_))) {
            return match named.filter(|_| takes_no_object(closure)) {
                Some(scope) => self.bound_to_class(body, closure, scope, None).map(Some),
                None => Ok(None),
            };
        }
        let (value, kind) = self.value(body, object)?;
        let known = self.class_of(body, &value).filter(|_| kind == Type::Object);
        // `bind($closure, $object, $object)` and `$object::class` name the class of the object.
        let same = scope.is_some_and(|scope| same_variable(named_class(scope).unwrap_or(scope), object));
        let Some(scope) = named.or(if same { known } else { None }) else {
            return Ok(None);
        };
        let held = body.temporary((Type::Object, Some(scope)));
        let value = match known {
            Some(known) if self.closure(known).contains(&scope) => value,
            _ => self.object_below(body, closure, boxed(kind, value), scope)?,
        };
        let made = self.bound_to_class(body, closure, scope, Some(held))?;

        Ok(Some(mir::Expression::Around(vec![mir::Statement::Set(held, value)], Box::new(made), Vec::new())))
    }

    /// The value as an object of the class or of one below it. Any other throws.
    fn object_below(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        value: mir::Expression,
        class: usize,
    ) -> Result<mir::Expression, Unsupported> {
        let held = body.temporary((Type::Mixed, None));
        let name = mir::Expression::Text(self.shown_class(class));
        let is_one = mir::Expression::InstanceOf(
            Box::new(mir::Expression::Local(held)),
            Box::new(boxed(Type::Text, name.clone())),
        );
        let message = vec![mir::Expression::Text(b"Cannot bind a closure to what is no object of ".to_vec()), name];
        let error = self.error_made(b"Error", self.line_of(node), mir::Expression::Join(message))?;
        let object = mir::Expression::Unboxed(Type::Object, Box::new(mir::Expression::Local(held)));
        let thrown = mir::Expression::Throw(Box::new(error), Type::Object);
        let checked = mir::Expression::Conditional(Box::new(is_one), Box::new(object), Box::new(thrown));

        Ok(mir::Expression::Around(vec![mir::Statement::Set(held, value)], Box::new(checked), Vec::new()))
    }

    /// The closure as code of the class, whose `$this` the local holds, where it has one.
    fn bound_to_class(
        &mut self,
        body: &mut Body,
        closure: &Expression<'_>,
        scope: usize,
        object: Option<mir::Local>,
    ) -> Result<mir::Expression, Unsupported> {
        let this = body.names.remove(b"$this".as_slice());
        if let Some(object) = object {
            body.names.insert(b"$this".to_vec(), object);
        }
        let (class, bound) = (std::mem::replace(&mut self.class, scope), std::mem::replace(&mut self.bound, scope));
        let enclosing = self.enclosing.clone();
        self.enclosing.class = self.classes[scope].full.to_vec();
        self.enclosing.bound = object.is_some();
        let made = self.value_of(body, closure, Type::Mixed);
        self.enclosing = enclosing;
        (self.class, self.bound) = (class, bound);
        body.names.remove(b"$this".as_slice());
        if let Some(this) = this {
            body.names.insert(b"$this".to_vec(), this);
        }

        made
    }
}

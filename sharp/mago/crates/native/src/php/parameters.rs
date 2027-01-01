//! Parameters that take more than one argument.

use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Node;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Kind;
use super::Unsupported;
use super::assign;
use super::boxed;
use super::reference;
use crate::mir;
use crate::mir::Type;

/// The expression each parameter takes, none where the call leaves it to its default, and the positions of those that
/// run code, in the order the call wrote them, where it wrote them out of order.
type Placed<'argument> = (Vec<Option<&'argument Expression<'argument>>>, Vec<usize>);

/// Whether a call names an argument.
pub(super) fn names_one(arguments: &[Argument<'_>]) -> bool {
    arguments.iter().any(|argument| matches!(argument, Argument::Named(_)))
}

/// Whether the runtime puts the arguments of a call by name in order: one spreads or is named, and the call knows no
/// parameters before it runs.
pub(super) fn ordered_by_name(arguments: &[Argument<'_>]) -> bool {
    spreads(arguments) || names_one(arguments)
}

/// Whether some call in the node names an argument.
pub(super) fn names_some(node: Node<'_, '_>) -> bool {
    let mut names = matches!(node, Node::NamedArgument(_));
    node.visit_children(&mut |child| names = names || names_some(child));

    names
}

/// The places at which some function, method or closure in the node takes its argument by reference, a bit for each.
pub(super) fn references(node: Node<'_, '_>) -> u64 {
    let mut places = match node {
        Node::FunctionLikeParameterList(list) => {
            let parameters = list.parameters.iter().take(64).enumerate();

            parameters.filter(|(_, one)| one.ampersand.is_some()).map(|(at, _)| 1 << at).sum()
        }
        _ => 0,
    };
    node.visit_children(&mut |child| places |= references(child));

    places
}

/// What is called, then a line for each parameter: its name, and whether a call may give it nothing, as
/// `sharp_runtime::spread::ordered` reads them.
pub(super) fn signature(called: &[u8], list: &FunctionLikeParameterList<'_>) -> Vec<u8> {
    let parameters = list.parameters.iter().map(|parameter| {
        let gathers = parameter.ellipsis.is_some();
        let name = [if gathers { b"...".as_slice() } else { b"" }, parameter.variable.name].concat();

        (name, gathers || parameter.default_value.is_some())
    });

    lines(called, parameters)
}

/// The same of what a closure takes, whose names already say which one gathers.
pub(super) fn taken_signature(called: &[u8], taken: &[mir::Taken]) -> Vec<u8> {
    lines(called, taken.iter().map(|one| (one.name.clone(), one.default.is_some())))
}

fn lines(called: &[u8], parameters: impl Iterator<Item = (Vec<u8>, bool)>) -> Vec<u8> {
    let mut signature = called.to_vec();
    for (name, optional) in parameters {
        signature.push(b'\n');
        signature.extend_from_slice(&name);
        signature.extend_from_slice(if optional { b"\t1" } else { b"\t0" });
    }

    signature
}

impl Front<'_> {
    /// What a spread value adds to an array or to a call's arguments.
    pub(super) fn spread_entries(
        &mut self,
        body: &mut Body,
        source: &Expression<'_>,
        called: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let (value, kind) = self.value(body, source)?;
        if self.script || kind == Type::Array {
            return Ok(boxed(kind, value));
        }
        self.raises = true;

        Ok(mir::Expression::Runtime(
            "sharp_spread_entries",
            Type::Mixed,
            vec![boxed(kind, value), mir::Expression::Bool(called)],
        ))
    }

    /// What the function holds the parameter as: an array of the arguments left over, for a variadic one.
    pub(super) fn parameter_kind(&self, parameter: &FunctionLikeParameter<'_>) -> Result<Kind, Unsupported> {
        if parameter.ampersand.is_some() {
            if parameter.modifiers.iter().next().is_some() {
                return self.refuse(parameter, "A promoted parameter by reference");
            }
            // The function takes the shared value the caller's variable is passed in. A variadic one takes an array,
            // whose entries are those values.
            if parameter.ellipsis.is_none() {
                return Ok((Type::Object, None));
            }
        }
        let kind = self.kind(parameter, parameter.hint.as_ref())?;
        // A text's functions are called by name too, which gathers nothing.
        if parameter.ellipsis.is_some() && self.script {
            return self.refuse(parameter, "A variadic parameter of a text");
        }

        Ok(if parameter.ellipsis.is_some() { (Type::Array, None) } else { kind })
    }

    /// The check the function runs on what the parameter holds. A variadic one's arguments are checked as they are
    /// passed.
    pub(super) fn parameter_check(&self, parameter: &FunctionLikeParameter<'_>) -> Option<u64> {
        let checked_by_the_call = parameter.ellipsis.is_some() || parameter.ampersand.is_some();

        if checked_by_the_call { None } else { self.check_of(parameter.hint.as_ref()) }
    }

    /// Holds a parameter by reference as the shared value its local takes.
    pub(super) fn referenced_parameter(body: &mut Body, parameter: &FunctionLikeParameter<'_>, local: mir::Local) {
        if parameter.ampersand.is_some() && parameter.ellipsis.is_none() {
            let name = parameter.variable.name.to_vec();
            body.names.remove(&name);
            body.shared.insert(name, local);
        }
    }

    /// The shared value a parameter by reference takes: the variable's own, or one that the variable is written back
    /// from when the call ends. A call that keeps the reference takes the variable's own.
    pub(super) fn referenced_argument(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        argument: &Expression<'_>,
        kept: bool,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let Expression::Variable(Variable::Direct(variable)) = argument else {
            return if kept {
                self.kept_part(body, parameter, argument, told)
            } else {
                self.referenced_part(body, parameter.hint.as_ref(), argument, told)
            };
        };
        let shared = body.shared.contains_key(variable.name);
        if kept && !shared {
            self.kept.insert(variable.name.to_vec());
            return self.refuse(argument, "A variable whose reference the call keeps");
        }
        // A text's function checks what it takes itself.
        let element =
            if self.script || shared { (Type::Mixed, None) } else { self.kind(parameter, parameter.hint.as_ref())? };

        self.referenced_variable(body, variable.name, argument, element, told)
    }

    /// The shared value a parameter by reference takes of a variable that is no shared value, which the variable is
    /// written back from when the call ends.
    pub(super) fn referenced_variable(
        &mut self,
        body: &mut Body,
        name: &[u8],
        argument: &Expression<'_>,
        element: (Type, Option<usize>),
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        if let Some(&holder) = body.shared.get(name) {
            body.set.insert(name.to_vec());
            return Ok(mir::Expression::Local(holder));
        }
        let set = self.dynamic() || body.set.contains(name);
        let (value, local) = match body.names.get(name).copied().filter(|_| set) {
            Some(local) => {
                if body.locals[local.0] != Type::Mixed && body.locals[local.0] != element.0 {
                    self.widened.insert(name.to_vec());
                    return self.refuse(argument, assign::CHANGES);
                }
                // A call takes a variable that holds nothing by reference with no warning.
                let value = if self.is_unsettled(name) && element.0 == Type::Mixed {
                    mir::Expression::Local(local)
                } else {
                    self.value_as(body, argument, element, told)?
                };
                (boxed(element.0, value), local)
            }
            None => {
                let local = self.store(body, argument, name, (Type::Mixed, None))?;
                (mir::Expression::Null(Type::Mixed), local)
            }
        };
        let holder = body.temporary((Type::Object, None));
        let left = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![mir::Expression::Local(holder)]);
        let left = match body.locals[local.0] {
            Type::Mixed => left,
            Type::Object => mir::Expression::Unboxed(Type::Object, Box::new(left)),
            kind => mir::Expression::Cast(kind, Box::new(left)),
        };
        body.back.push(mir::Statement::Set(local, left));
        body.set.insert(name.to_vec());
        let made = mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![value]);

        Ok(mir::Expression::Assign(holder, Box::new(made)))
    }

    /// An entry or a property passed by reference, which the call's shared value starts as and is written back to.
    pub(super) fn referenced_part(
        &mut self,
        body: &mut Body,
        hint: Option<&Hint<'_>>,
        argument: &Expression<'_>,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        // The place is read and then written, so nothing that names it may run code.
        let value = match steady(argument) {
            true if self.script => self.look(body, argument)?,
            true => self.quiet_read(body, argument)?,
            false => None,
        };
        let Some(mut value) = value else {
            return self.refuse(argument, "A value passed by reference that is not a variable");
        };
        if let Some(mask) = self.check_of(hint) {
            value = self.check(mask, value, told);
            if let mir::Expression::Checked(.., classes) = &mut value {
                *classes = self.script_classes(hint)?;
            }
        }
        let holder = body.temporary((Type::Object, None));
        let left = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![mir::Expression::Local(holder)]);
        let mut back = Vec::new();
        match reference::part_of_shared(body, argument) {
            Some(name) => self.with_shared(body, name, false, &mut back, |front, body, back| {
                front.written_to(body, argument, left, back)
            })?,
            None => self.written_to(body, argument, left, &mut back)?,
        }
        body.back.append(&mut back);
        let made = mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![value]);

        Ok(mir::Expression::Assign(holder, Box::new(made)))
    }

    /// The entry's own shared value, for a call that keeps the reference.
    fn kept_part(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        argument: &Expression<'_>,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        if let Expression::Access(held @ Access::Property(_)) = argument {
            // A property some call passes where the reference is kept holds a shared value, which the call takes.
            let (object, class, index, field) = self.property(body, held)?;
            if !self.celled(&field) {
                return self.refuse(argument, "A property passed by reference to a call that keeps the reference");
            }

            return Ok(mir::Expression::Field(Box::new(object), class, index));
        }
        let Expression::ArrayAccess(access) = argument else {
            return self.refuse(argument, "A property passed by reference to a call that keeps the reference");
        };
        if !steady(argument) {
            return self.refuse(argument, "An entry passed by reference to a call that keeps the reference");
        }
        let mut checked = None;
        if let Some(mask) = self.check_of(parameter.hint.as_ref()) {
            let Some(value) = self.quiet_read(body, argument)? else {
                return self.refuse(argument, "A value passed by reference that is not a variable");
            };
            let mut value = self.check(mask, value, told);
            if let mir::Expression::Checked(.., classes) = &mut value {
                *classes = self.script_classes(parameter.hint.as_ref())?;
            }
            checked = Some(mir::Statement::Evaluate(value));
        }
        let shared = match reference::part_of_shared(body, argument) {
            None => self.entry_shared(body, access)?,
            // The array is taken from the shared value, and given back with the entry's reference in it.
            Some(name) => {
                let mut before = Vec::new();
                let holder = body.temporary((Type::Object, None));
                self.with_shared(body, name, false, &mut before, |front, body, before| {
                    let made = front.entry_shared(body, access)?;
                    before.push(mir::Statement::Set(holder, made));

                    Ok(())
                })?;

                mir::Expression::Around(before, Box::new(mir::Expression::Local(holder)), Vec::new())
            }
        };

        Ok(match checked {
            Some(checked) => mir::Expression::Around(vec![checked], Box::new(shared), Vec::new()),
            None => shared,
        })
    }

    /// The entry of the array a variable or a property holds, made a shared value.
    fn entry_shared(&mut self, body: &mut Body, access: &ArrayAccess<'_>) -> Result<mir::Expression, Unsupported> {
        let place = self.array_place(body, access.array)?;
        let any = matches!(place, mir::Place::Local(local) if body.locals[local.0] == Type::Mixed);
        let key = self.value_of(body, access.index, Type::Mixed)?;
        let symbol = if any { "sharp_mixed_share" } else { "sharp_array_share" };

        Ok(mir::Expression::Mutate(symbol, Box::new(place), vec![key], Some(Type::Object)))
    }

    /// The shared value a parameter by reference takes when the call leaves it out, which starts as its default.
    pub(super) fn referenced_default(default: mir::Expression, kind: Type) -> mir::Expression {
        mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![boxed(kind, default)])
    }

    /// The call, then each write of a variable it was passed by reference since `from`.
    pub(super) fn written_back(body: &mut Body, from: usize, call: mir::Expression) -> mir::Expression {
        if body.back.len() == from {
            return call;
        }

        mir::Expression::Around(Vec::new(), Box::new(call), body.back.split_off(from))
    }

    /// The array a call spreads into a variadic parameter, each of its values checked against the parameter's type.
    fn spread(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        source: &Expression<'_>,
        told: &[u8],
        scope: (usize, usize),
    ) -> Result<mir::Expression, Unsupported> {
        let source = self.spread_entries(body, source, true)?;
        // The parameter's type reads names as the function's own file does.
        let caller = self.enter(scope);
        let checked = self.spread_checked(body, parameter, source, told);
        self.enter(caller);

        checked
    }

    /// The array, each of its values checked against the parameter's type.
    fn spread_checked(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        source: mir::Expression,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let Some(mask) = self.check_of(parameter.hint.as_ref()) else {
            return Ok(source);
        };
        let array = body.temporary((Type::Array, None));
        let checked = body.temporary((Type::Array, None));
        let key = body.temporary((Type::Mixed, None));
        let value = body.temporary((Type::Mixed, None));
        let mut check = self.check(mask, mir::Expression::Local(value), told);
        if let mir::Expression::Checked(.., classes) = &mut check {
            *classes = self.script_classes(parameter.hint.as_ref())?;
        }
        let kept = mir::Statement::ArraySet(mir::Place::Local(checked), mir::Expression::Local(key), check);
        let walk = vec![
            mir::Statement::Set(array, mir::Expression::Cast(Type::Array, Box::new(source))),
            mir::Statement::Set(checked, mir::Expression::ArrayOf(Vec::new())),
            mir::Statement::ForEach { array, site: None, key: Some(key), value, body: vec![kept] },
        ];
        let left = boxed(Type::Array, mir::Expression::Local(checked));

        Ok(mir::Expression::Around(walk, Box::new(left), Vec::new()))
    }

    /// The array of every argument of a call that spreads one, with its string keys as PHP's unpacking keeps them.
    pub(super) fn spread_arguments(
        &mut self,
        body: &mut Body,
        arguments: &[Argument<'_>],
    ) -> Result<mir::Expression, Unsupported> {
        let mut items = Vec::with_capacity(arguments.len());
        for argument in arguments {
            items.push(match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => {
                    mir::Item::Next(self.value_of(body, one.value, Type::Mixed)?)
                }
                Argument::Positional(one) => mir::Item::Spread(self.spread_entries(body, one.value, true)?),
                Argument::Named(one) => {
                    let name = boxed(Type::Text, mir::Expression::Text(one.name.value.to_vec()));
                    mir::Item::At(name, self.value_of(body, one.value, Type::Mixed)?)
                }
            });
        }

        Ok(mir::Expression::ArrayOf(items))
    }

    /// A call by name of a value, whose spread arguments the runtime puts in the order of what it calls.
    pub(super) fn spread_call(
        &mut self,
        body: &mut Body,
        callee: mir::Expression,
        arguments: &[Argument<'_>],
    ) -> Result<mir::Expression, Unsupported> {
        let spread = boxed(Type::Array, self.spread_arguments(body, arguments)?);
        let from = self.classes.get(self.class).map_or(b"".as_slice(), |class| class.full).to_vec();
        (self.runs_text, self.raises) = (true, true);
        let passed = vec![callee, spread, mir::Expression::Text(from)];

        Ok(mir::Expression::Runtime("sharp_call_spread", Type::Mixed, passed))
    }

    /// What a call that spreads an array into parameters gives each of them: the runtime puts the arguments in the
    /// parameters' order, and each parameter it gives none takes its default. Where there is no parameter, it gives what
    /// runs before the call.
    pub(super) fn spread_passed(
        &mut self,
        body: &mut Body,
        list: &FunctionLikeParameterList<'_>,
        kinds: &[Kind],
        written: &[u8],
        names: (usize, usize),
        arguments: &[Argument<'_>],
        // Whether what it calls reads its arguments, and so is told them.
        counts: bool,
    ) -> Result<(Vec<mir::Expression>, Option<mir::Expression>), Unsupported> {
        if let Some(parameter) = list.parameters.iter().find(|parameter| parameter.ampersand.is_some()) {
            return self.refuse(parameter, "A spread argument into a parameter by reference");
        }
        let signature = signature(written, list);
        let spread = self.spread_arguments(body, arguments)?;
        // What is spread is read for the parameters' order, and again to tell a function that reads its arguments.
        let held = body.temporary((Type::Array, None));
        let given = body.temporary((Type::Mixed, None));
        self.raises = true;
        let ordered = vec![mir::Expression::Text(signature), boxed(Type::Array, mir::Expression::Local(held))];
        let ordered = mir::Expression::Runtime("sharp_spread", Type::Mixed, ordered);
        let mut setup = vec![mir::Statement::Set(held, spread), mir::Statement::Set(given, ordered)];
        let mut values = Vec::with_capacity(kinds.len());
        for (position, (parameter, &(kind, class))) in list.parameters.iter().zip(kinds).enumerate() {
            let at = i64::try_from(position).map_err(|_| self.unsupported("This many parameters"))?;
            let read = |symbol, returns| {
                let taken = vec![mir::Expression::Local(given), mir::Expression::Int(at)];
                mir::Expression::Runtime(symbol, returns, taken)
            };
            let told = super::told_argument(written, parameter, position);
            let outer = self.enter(names);
            let value = if parameter.ellipsis.is_some() {
                let rest = read("sharp_spread_get", Type::Mixed);
                let rest = mir::Expression::Cast(Type::Array, Box::new(rest));
                self.spread_checked(body, parameter, rest, &told)
            } else {
                let one = read("sharp_spread_get", Type::Mixed);
                let one = match (self.check_of(parameter.hint.as_ref()), kind, class) {
                    (_, Type::Object, Some(wanted)) => self.instance(wanted, one, &told),
                    (Some(mask), Type::Mixed, _) => Ok(self.check(mask, one, &told)),
                    _ => self.coerced(parameter, (one, Type::Mixed), kind, &told),
                };
                match (&parameter.default_value, one) {
                    (Some(default), Ok(one)) => {
                        let otherwise = self.value_as(body, default.value, (kind, class), super::UNTOLD);
                        let there = Box::new(read("sharp_spread_has", Type::Bool));
                        otherwise
                            .map(|otherwise| mir::Expression::Conditional(there, Box::new(one), Box::new(otherwise)))
                    }
                    (_, one) => one,
                }
            };
            self.enter(outer);
            values.push(value?);
        }
        if counts {
            let variadic = list.parameters.iter().any(|parameter| parameter.ellipsis.is_some());
            let fixed = values.len() - usize::from(variadic);
            let fixed = i64::try_from(fixed).map_err(|_| self.unsupported("This many parameters"))?;
            let told = vec![
                mir::Expression::Local(held),
                mir::Expression::Local(given),
                mir::Expression::Int(fixed),
                mir::Expression::Bool(variadic),
            ];
            let told = mir::Expression::Runtime("sharp_arguments_give_spread", Type::Bool, told);
            // It is said once the last parameter has its value, since a default may call a function that is told too.
            let told = mir::Statement::Evaluate(told);
            match values.pop() {
                Some(value) => values.push(mir::Expression::Around(Vec::new(), Box::new(value), vec![told])),
                None => setup.push(told),
            }
        }
        let Some(first) = values.first_mut() else {
            let before = mir::Expression::Around(setup, Box::new(mir::Expression::Bool(true)), Vec::new());

            return Ok((values, Some(before)));
        };
        let value = std::mem::replace(first, mir::Expression::Int(0));
        *first = mir::Expression::Around(std::mem::take(&mut setup), Box::new(value), Vec::new());

        Ok((values, None))
    }

    /// Works out each argument that runs code in the order the call wrote them, where it wrote them out of order, and
    /// gives the parameters their values from what that held.
    pub(super) fn hoisted(
        &self,
        body: &mut Body,
        node: &Expression<'_>,
        values: &mut [mir::Expression],
        order: &[usize],
        kinds: &[Kind],
        referenced: impl Fn(usize) -> bool,
    ) -> Result<(), Unsupported> {
        let mut setup = Vec::with_capacity(order.len());
        for &position in order {
            if referenced(position) {
                return self.refuse(node, "A named argument by reference, out of order");
            }
            let (Some(value), Some(&kind)) = (values.get_mut(position), kinds.get(position)) else {
                continue;
            };
            let held = body.temporary(kind);
            setup.push(mir::Statement::Set(held, std::mem::replace(value, mir::Expression::Local(held))));
        }
        let Some(first) = values.first_mut() else {
            return Ok(());
        };
        let value = std::mem::replace(first, mir::Expression::Int(0));
        *first = mir::Expression::Around(setup, Box::new(value), Vec::new());

        Ok(())
    }

    /// The expression a call gives each of the parameters, in their order, or none where it leaves one to its default.
    /// An argument written out of order is taken only where its value is what it was at any other moment of the call.
    pub(super) fn placed<'argument>(
        &self,
        node: &Expression<'_>,
        parameters: Option<&FunctionLikeParameterList<'_>>,
        count: usize,
        arguments: &'argument [Argument<'argument>],
    ) -> Result<Placed<'argument>, Unsupported> {
        let mut placed = vec![None; count];
        let mut last = 0;
        let mut ordered = true;
        let mut written_at = Vec::with_capacity(arguments.len());
        for (written, argument) in arguments.iter().enumerate() {
            let (position, value) = match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => (written, one.value),
                Argument::Named(one) => {
                    let named = parameters.and_then(|list| {
                        let is_it = |parameter: &FunctionLikeParameter<'_>| {
                            parameter.variable.name.strip_prefix(b"$") == Some(one.name.value)
                        };
                        list.parameters.iter().position(is_it)
                    });
                    let Some(position) = named else {
                        return self.refuse(argument, "A named argument of no parameter");
                    };
                    (position, one.value)
                }
                Argument::Positional(_) => return self.refuse(argument, "A spread argument of no variadic parameter"),
            };
            let Some(place) = placed.get_mut(position) else {
                // An argument no parameter takes is read by nothing, so only one that runs code is a call's to make.
                if matches!(argument, Argument::Positional(_)) && reads_no_code(value) {
                    continue;
                }

                return self.refuse(node, "A call with more arguments than parameters");
            };
            ordered &= position >= last;
            last = position;
            written_at.push(position);
            *place = Some(value);
        }
        let steady = |value: Option<&Expression<'_>>| {
            value.is_none_or(|value| matches!(value, Expression::Literal(_) | Expression::Variable(_)))
        };
        // Values that run code are worked out in the order the call wrote them, and then placed.
        let hoisted = if ordered || placed.iter().all(|value| steady(*value)) { Vec::new() } else { written_at };

        Ok((placed, hoisted))
    }

    /// The array a variadic parameter takes: each argument left over as the parameter's type, and each array the call
    /// spreads where the parameter declares none. `told` is what a `TypeError` says of the argument at a place.
    pub(super) fn variadic(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        arguments: &[Argument<'_>],
        scope: (usize, usize),
        told: impl Fn(usize) -> Vec<u8>,
    ) -> Result<mir::Expression, Unsupported> {
        if parameter.ampersand.is_some() {
            let caller = self.enter(scope);
            let array = self.referenced_variadic(body, parameter, arguments, told);
            self.enter(caller);

            return array;
        }
        let caller = self.enter(scope);
        let element = self.kind(parameter, parameter.hint.as_ref());
        self.enter(caller);
        let element = element?;
        let mut items = Vec::with_capacity(arguments.len());
        for (position, argument) in arguments.iter().enumerate() {
            items.push(match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => {
                    let value = self.value_as(body, one.value, element, &told(position))?;
                    mir::Item::Next(boxed(element.0, value))
                }
                Argument::Positional(one) => {
                    mir::Item::Spread(self.spread(body, parameter, one.value, &told(position), scope)?)
                }
                // A name no other parameter has is a string key of the array.
                Argument::Named(one) => {
                    let value = self.value_as(body, one.value, element, &told(position))?;
                    let name = boxed(Type::Text, mir::Expression::Text(one.name.value.to_vec()));
                    mir::Item::At(name, boxed(element.0, value))
                }
            });
        }

        Ok(mir::Expression::ArrayOf(items))
    }

    /// The array a variadic parameter by reference takes, whose entry for each argument is the shared value the
    /// argument is passed in. A spread array shares each of its own entries.
    fn referenced_variadic(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        arguments: &[Argument<'_>],
        told: impl Fn(usize) -> Vec<u8>,
    ) -> Result<mir::Expression, Unsupported> {
        let list = body.temporary((Type::Array, None));
        let mut setup = vec![mir::Statement::Set(list, mir::Expression::ArrayOf(Vec::new()))];
        let mut at = 0;
        for (position, argument) in arguments.iter().enumerate() {
            let Argument::Positional(one) = argument else {
                return self.refuse(argument, "A named argument of a variadic parameter");
            };
            let written = mir::Place::Local(list);
            if one.ellipsis.is_some() {
                if !matches!(one.value, Expression::Variable(Variable::Direct(_))) {
                    return self.refuse(parameter, "A spread value by reference that is not a variable");
                }
                let place = self.array_place(body, one.value)?;
                let any = matches!(place, mir::Place::Local(local) if body.locals[local.0] == Type::Mixed);
                let symbol = if any { "sharp_mixed_share_all" } else { "sharp_array_share_all" };
                let shared = mir::Expression::Mutate(symbol, Box::new(place), Vec::new(), None);
                setup.push(mir::Statement::Evaluate(shared));
                let value = self.value_as(body, one.value, (Type::Array, None), &told(position))?;
                let value = vec![boxed(Type::Array, value)];
                let added = mir::Expression::Mutate("sharp_array_bind_all", Box::new(written), value, None);
                setup.push(mir::Statement::Evaluate(added));
                continue;
            }
            let passed = self.referenced_argument(body, parameter, one.value, false, &told(position))?;
            let held = body.temporary((Type::Object, None));
            setup.push(mir::Statement::Set(held, passed));
            let entry = vec![boxed(Type::Int, mir::Expression::Int(at)), mir::Expression::Local(held)];
            let bound = mir::Expression::Mutate("sharp_array_bind", Box::new(written), entry, None);
            setup.push(mir::Statement::Evaluate(bound));
            at += 1;
        }

        Ok(mir::Expression::Around(setup, Box::new(mir::Expression::Local(list)), Vec::new()))
    }
}

/// Whether reading the value runs no code of the program: a literal, a variable, or a constant of a class.
fn reads_no_code(value: &Expression<'_>) -> bool {
    match value {
        Expression::Literal(_) | Expression::Variable(_) => true,
        Expression::Access(Access::ClassConstant(access)) => !super::computed::held_by_value(access.class),
        _ => false,
    }
}

/// Whether one of the arguments spreads an array.
pub(super) fn spreads(arguments: &[Argument<'_>]) -> bool {
    arguments.iter().any(|argument| matches!(argument, Argument::Positional(one) if one.ellipsis.is_some()))
}

/// Whether naming the place runs no code, whenever it is named.
pub(super) fn steady(place: &Expression<'_>) -> bool {
    match place {
        Expression::Variable(Variable::Direct(_)) | Expression::Literal(_) => true,
        Expression::ArrayAccess(access) => steady(access.array) && steady(access.index),
        Expression::Access(Access::Property(access)) => steady(access.object),
        _ => false,
    }
}

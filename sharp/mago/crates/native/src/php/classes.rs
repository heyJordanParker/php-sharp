//! PHP's built-in classes, and the properties of an object the program doesn't hold by its class.

use std::rc::Rc;

use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::NullSafePropertyAccess;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::StaticMethodCall;
use mago_syntax::cst::Variable;

use super::Body;
use super::Field;
use super::Front;
use super::Kind;
use super::Value;
use super::boxed;
use super::full_name;
use super::told_argument;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

/// Whether a declared type or a `new` names PHP's `stdClass`.
pub(super) fn is_std_class(name: &[u8]) -> bool {
    name.strip_prefix(b"\\").unwrap_or(name).eq_ignore_ascii_case(b"stdClass")
}

/// The value of a built-in class's constant.
pub(super) fn runtime_constant(class: &[u8], constant: &[u8]) -> Option<(mir::Expression, Type)> {
    let class = class.strip_prefix(b"\\").unwrap_or(class);
    let of_class = |classes: &[&[u8]]| classes.iter().any(|held| class.eq_ignore_ascii_case(held));

    let texts = class_constants::CLASS_TEXT_CONSTANTS.iter().filter(|(classes, _)| of_class(classes));
    let text = texts.flat_map(|(_, constants)| constants.iter()).find(|(name, _)| *name == constant);
    if let Some((_, value)) = text {
        return Some((mir::Expression::Text(value.as_bytes().to_vec()), Type::Text));
    }

    class_constants::CLASS_CONSTANTS
        .iter()
        .filter(|(classes, _)| of_class(classes))
        .flat_map(|(_, constants)| constants.iter())
        .find(|(name, _)| *name == constant)
        .map(|(_, value)| (mir::Expression::Int(*value), Type::Int))
}

mod class_constants {
    include!("../../../../../runtime/src/class_constants.rs");
}

/// Whether a declared type or a `new` names a built-in class sharp/runtime writes, whose objects the program uses by
/// name, as values of any type.
pub(super) fn is_runtime_class(name: &[u8]) -> bool {
    let name = name.strip_prefix(b"\\").unwrap_or(name);

    [
        b"AppendIterator".as_slice(),
        b"DateInterval",
        b"DOMDocument",
        b"DOMElement",
        b"DOMNodeList",
        b"DOMText",
        b"DateTime",
        b"DateTimeImmutable",
        b"DateTimeInterface",
        b"DateTimeZone",
        b"ArrayIterator",
        b"ArrayObject",
        b"CachingIterator",
        b"CallbackFilterIterator",
        b"DirectoryIterator",
        b"EmptyIterator",
        b"Fiber",
        b"FilesystemIterator",
        b"InfiniteIterator",
        b"IntlCalendar",
        b"IntlDateFormatter",
        b"IntlGregorianCalendar",
        b"IntlTimeZone",
        b"IteratorIterator",
        b"LimitIterator",
        b"Locale",
        b"NoRewindIterator",
        b"RecursiveArrayIterator",
        b"RecursiveCallbackFilterIterator",
        b"RecursiveDirectoryIterator",
        b"RecursiveIteratorIterator",
        b"ReflectionAttribute",
        b"ReflectionClass",
        b"ReflectionClassConstant",
        b"ReflectionEnum",
        b"ReflectionEnumBackedCase",
        b"ReflectionEnumUnitCase",
        b"ReflectionFunction",
        b"ReflectionFunctionAbstract",
        b"ReflectionIntersectionType",
        b"ReflectionMethod",
        b"ReflectionNamedType",
        b"ReflectionObject",
        b"ReflectionParameter",
        b"ReflectionProperty",
        b"ReflectionType",
        b"ReflectionUnionType",
        b"SensitiveParameterValue",
        b"SplDoublyLinkedList",
        b"SplFileInfo",
        b"SplFixedArray",
        b"SplHeap",
        b"SplMaxHeap",
        b"SplMinHeap",
        b"SplObjectStorage",
        b"SplPriorityQueue",
        b"SplQueue",
        b"SplStack",
        b"WeakMap",
        b"WeakReference",
    ]
    .iter()
    .any(|class| name.eq_ignore_ascii_case(class))
}

/// Whether a declared type names a built-in class or interface, which no file declares and whose values are of any
/// type.
pub(super) fn is_runtime_type(name: &[u8]) -> bool {
    let bare = name.strip_prefix(b"\\").unwrap_or(name);
    let interfaces = [
        b"ArrayAccess".as_slice(),
        b"BackedEnum",
        b"Countable",
        b"Generator",
        b"Iterator",
        b"IteratorAggregate",
        b"JsonSerializable",
        b"OuterIterator",
        b"RecursiveIterator",
        b"SeekableIterator",
        b"SplObserver",
        b"SplSubject",
        b"Stringable",
        b"Traversable",
        b"UnitEnum",
    ];

    is_runtime_class(name) || interfaces.iter().any(|interface| bare.eq_ignore_ascii_case(interface))
}

/// Whether the argument is one value, written in its place.
pub(super) fn is_plain(argument: &Argument<'_>) -> bool {
    matches!(argument, Argument::Positional(one) if one.ellipsis.is_none())
}

/// What the front names the function a `from` of a backed enum runs, before the line and the file of the call.
pub(super) const FOUND_CASE: &[u8] = b"->from ";

/// What the front names the function a `tryFrom` of a backed enum runs.
pub(super) const SOUGHT_CASE: &[u8] = b"->tryFrom";

impl Front<'_> {
    /// `from` or `tryFrom` of a backed enum, as the call of the function that finds the case, or none for any other
    /// call.
    pub(super) fn backed_case(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        class: usize,
        member: &[u8],
        arguments: &[Argument<'_>],
    ) -> Result<Option<(mir::Expression, Option<Kind>)>, Unsupported> {
        let found = member.eq_ignore_ascii_case(b"from");
        if !found && !member.eq_ignore_ascii_case(b"tryFrom") {
            return Ok(None);
        }
        let Some(kind) = self.backing(class)? else {
            return Ok(None);
        };
        let [value] = self.arguments(arguments)?[..] else {
            return self.refuse(expression, "A call of an enum's `from` with other than one value");
        };
        let value = self.value_of(body, value, kind)?;
        let mut name = if found { FOUND_CASE } else { SOUGHT_CASE }.to_vec();
        if found {
            name.extend_from_slice(format!("{} {}", self.line_of(expression), self.file).as_bytes());
        }
        self.use_class(class)?;
        let call = mir::Expression::Call(self.function_of(class, &name), vec![value]);
        let given = if found { (Type::Object, Some(class)) } else { (Type::Mixed, None) };

        Ok(Some((call, Some(given))))
    }

    /// The type of the values of a backed enum's cases, none for any other class.
    fn backing(&mut self, class: usize) -> Result<Option<Type>, Unsupported> {
        match self.cases_of(class).first().map(|case| &case.item) {
            Some(EnumCaseItem::Backed(item)) => Ok(Some(self.standing_value(item.value)?.1)),
            _ => Ok(None),
        }
    }

    /// The function that gives the case whose value its argument is. For any other value, one `tryFrom` runs gives
    /// null, and one `from` runs throws PHP's `ValueError` at the call its name tells.
    pub(super) fn case_of_value(&mut self, class: usize, function: &[u8]) -> Result<mir::Function, Unsupported> {
        let id = self.use_class(class)?;
        let Some(kind) = self.backing(class)? else {
            return Err(self.unsupported("The value of a case that has none"));
        };
        let site = function.strip_prefix(FOUND_CASE);
        let mut body = Body::default();
        let held = body.temporary((kind, None));
        let mut statements = Vec::new();
        for (index, case) in self.cases_of(class).into_iter().enumerate() {
            let EnumCaseItem::Backed(item) = &case.item else {
                return Err(self.unsupported("The value of a case that has none"));
            };
            let (value, _) = self.standing_value(item.value)?;
            let value_of_case = Box::new(mir::Expression::Local(held));
            let case = mir::Expression::Case(id, index);
            let case = if site.is_some() { case } else { boxed(Type::Object, case) };
            statements.push(mir::Statement::If {
                condition: mir::Expression::Binary(mir::Binary::Equal, kind, value_of_case, Box::new(value)),
                then: vec![mir::Statement::Return(Some(case))],
                otherwise: Vec::new(),
            });
        }
        let Some(site) = site else {
            statements.push(mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed))));
            return Ok(self.written(class, function, 1, body, Some((Type::Mixed, None)), statements));
        };
        let (quote, written): (&[u8], _) = match kind {
            Type::Int => (b"", mir::Expression::IntToText(Box::new(mir::Expression::Local(held)))),
            _ => (b"\"", mir::Expression::Local(held)),
        };
        let rest = [quote, b" is not a valid backing value for enum ", self.classes[class].full].concat();
        let message = vec![mir::Expression::Text(quote.to_vec()), written, mir::Expression::Text(rest)];
        let message = mir::Expression::Join(message);
        let line = site.split(|byte| *byte == b' ').next().and_then(|line| std::str::from_utf8(line).ok());
        let line = line.and_then(|line| line.parse().ok()).unwrap_or(0);
        // A text's exceptions are the engine's, made by their class's name.
        if self.script {
            let name = mir::Expression::Text(b"ValueError".to_vec());
            let made = mir::Expression::Runtime("sharp_new", Type::Mixed, vec![name, boxed(Type::Text, message)]);
            let file = boxed(Type::Text, mir::Expression::Text(self.file.as_bytes().to_vec()));
            let passed = vec![made, file, boxed(Type::Int, mir::Expression::Int(i64::from(line)))];
            let thrown = mir::Expression::Runtime("sharp_sited", Type::Mixed, passed);
            statements.push(mir::Statement::Throw(thrown));
            return Ok(self.written(class, function, 1, body, Some((Type::Object, Some(class))), statements));
        }
        let thrown = self.error_made(b"ValueError", line, message)?;
        statements.push(mir::Statement::Throw(thrown));

        Ok(self.written(class, function, 1, body, Some((Type::Object, Some(class))), statements))
    }

    /// The place of the property the name means in the code being written: its own class's private one, and else the
    /// one the lowest class declares.
    pub(super) fn property_at(&self, id: mir::ClassId, name: &[u8]) -> Option<usize> {
        let scope = self.classes.get(self.class)?.full;
        let properties = &self.used.get(id.0)?.properties;
        let own = |held: &Rc<Field<'_>>| held.name == name && held.private && held.declared_by == scope;

        properties.iter().position(own).or_else(|| properties.iter().rposition(|held| held.name == name))
    }

    /// The call of the method the selector names on the first value, an object of no known method, with the others.
    pub(super) fn called_on(
        &mut self,
        body: &mut Body,
        selector: &ClassLikeMemberSelector<'_>,
        mut passed: Vec<mir::Expression>,
    ) -> Result<mir::Expression, Unsupported> {
        let variable;
        let written = match selector {
            ClassLikeMemberSelector::Identifier(name) => {
                self.named.insert(name.value.to_ascii_lowercase());
                let name = Box::new(mir::Expression::Text(name.value.to_vec()));

                return Ok(self.located(selector, mir::Expression::Named(name, passed)));
            }
            ClassLikeMemberSelector::Expression(braced) => braced.expression,
            ClassLikeMemberSelector::Variable(held) => {
                variable = Expression::Variable(held.clone());
                &variable
            }
            _ => return self.refuse(selector, "A call of a computed method"),
        };
        self.computed = true;
        // A name the program makes is called as PHP's pair of an object and a method's name is.
        let name = self.value_of(body, written, Type::Text)?;
        let pair = [passed.remove(0), boxed(Type::Text, name)].map(mir::Item::Next);
        passed.insert(0, boxed(Type::Array, mir::Expression::ArrayOf(pair.into())));

        Ok(self.located(selector, mir::Expression::Runtime("sharp_call_value", Type::Mixed, passed)))
    }

    /// The classes whose objects are of the class `wanted`.
    pub(super) fn made_of(&mut self, wanted: usize) -> Result<Vec<mir::ClassId>, Unsupported> {
        let mut ids = Vec::new();
        for declared in self.below(wanted) {
            if !self.is_interface(declared) && self.classes[declared].enumeration.is_none() {
                ids.push(self.use_class(declared)?);
            }
        }

        Ok(ids)
    }

    /// What a call by name checks a parameter's object against. An enum's cases have no check yet.
    pub(super) fn class_check(
        &mut self,
        of: &[u8],
        parameter: &FunctionLikeParameter<'_>,
        position: usize,
        wanted: usize,
    ) -> Result<Option<mir::ClassCheck>, Unsupported> {
        let classes = self.made_of(wanted)?;
        let name = self.classes[wanted].full.to_vec();
        let told = told_argument(of, parameter, position);

        Ok((!classes.is_empty()).then_some(mir::ClassCheck { classes, name, told }))
    }

    /// What a method gives, as the method it overrides gives it where the two are held differently, so that one call
    /// takes either.
    pub(super) fn returned_as_above(
        &mut self,
        class: usize,
        name: &[u8],
        returns: Option<Kind>,
    ) -> Result<Option<Kind>, Unsupported> {
        let Some(given) = returns else {
            return Ok(None);
        };
        for above in self.closure(class) {
            if above == class {
                continue;
            }
            let Some(method) = self.find_method(above, name) else {
                continue;
            };
            if method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Private(_))) {
                continue;
            }
            if let (_, Some(wanted)) = self.signature(above, method)?
                && wanted.0 != given.0
            {
                return Ok(Some(wanted));
            }
        }

        Ok(returns)
    }

    /// Whether an object of the class `found` may also be of the class `wanted`.
    pub(super) fn may_be(&self, found: usize, wanted: usize) -> bool {
        self.below(found)
            .into_iter()
            .any(|declared| !self.is_interface(declared) && self.closure(declared).contains(&wanted))
    }

    /// Whether the object's class may be one below `class` that declares the method `class` lacks.
    pub(super) fn declared_below(&self, body: &Body, object: &mir::Expression, class: usize, name: &[u8]) -> bool {
        // A call on `$this` while a property is unset could read that property.
        let constructing =
            matches!(object, mir::Expression::Local(local) if *local == body.this()) && !body.unset.is_empty();

        !constructing && self.overridden(class, name)
    }

    /// A static method of a built-in class, where no file declares the class in its place, which a call by name runs.
    pub(super) fn built_in_static(
        &mut self,
        body: &mut Body,
        call: &StaticMethodCall<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let (Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) = (call.class, &call.method)
        else {
            return Ok(None);
        };
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return Ok(None);
        };
        let named = full_name(unit, class);
        if self.script || !is_runtime_class(named) || self.class_at(class).is_some() {
            return Ok(None);
        }
        let written = call.argument_list.arguments.as_slice();
        if !written.iter().all(is_plain) {
            return Err(self.unsupported("A spread or named argument of a built-in class"));
        }
        // It calls by name, and throws the program's exception classes.
        (self.runs_text, self.raises) = (true, true);
        let mut name = named.strip_prefix(b"\\").unwrap_or(named).to_vec();
        name.extend_from_slice(b"::");
        name.extend_from_slice(method.value);
        let mut passed = vec![super::boxed(Type::Text, mir::Expression::Text(name))];
        for argument in written {
            passed.push(self.value_of(body, argument.value(), Type::Mixed)?);
        }

        Ok(Some(mir::Expression::Runtime("sharp_call_value", Type::Mixed, passed)))
    }

    /// `new` of a built-in class that no file declares in its place.
    pub(super) fn built_in_new(
        &mut self,
        body: &mut Body,
        new: &Instantiation<'_>,
    ) -> Result<Option<Value>, Unsupported> {
        let Expression::Identifier(name) = new.class else {
            return Ok(None);
        };
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return Ok(None);
        };
        let full = full_name(unit, name);
        let runtime = is_runtime_class(full);
        if !(runtime || is_std_class(full)) || self.class_at(name).is_some() {
            return Ok(None);
        }
        let written = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());
        // A text makes it as it makes any class it does not declare.
        if runtime && self.script {
            return Ok(None);
        }
        if runtime {
            if !written.iter().all(is_plain) {
                return Err(self.unsupported("A spread or named argument of a built-in class"));
            }
            // It names any class, calls its methods by name, and throws the program's exception classes.
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
            let arguments: Vec<_> = written.iter().map(|argument| argument.value()).collect();
            let (made, _) = self.named_call(body, "sharp_new_built_in", &[full], &arguments)?;

            return Ok(Some((made, Type::Mixed)));
        }
        // PHP runs each argument in the order written and reads none.
        let mut arguments = Vec::with_capacity(written.len());
        for argument in written {
            let (value, kind) = self.value(body, argument.value())?;
            arguments.push(match argument {
                Argument::Positional(positional) if positional.ellipsis.is_some() => {
                    self.raises = true;
                    mir::Expression::Runtime("sharp_unpack", Type::Mixed, vec![super::boxed(kind, value)])
                }
                _ => value,
            });
        }
        let made = mir::Expression::Runtime("sharp_std_class_new", Type::Mixed, Vec::new());
        let made = arguments
            .into_iter()
            .rev()
            .fold(made, |made, argument| mir::Expression::Then(Box::new(argument), Box::new(made)));

        Ok(Some((made, Type::Mixed)))
    }

    /// Whether the expression holds a value of any type, so the program finds its property by name while it runs.
    pub(super) fn loose(&self, body: &Body, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::Variable(Variable::Direct(variable)) => {
                let held = body.names.get(variable.name).and_then(|local| body.locals.get(local.0));
                // A variable a closure or a reference shares holds no one class, whatever it was last given.
                let shared = body.shared.contains_key(variable.name);
                variable.name != b"$this" && (self.dynamic() || shared || held == Some(&Type::Mixed))
            }
            Expression::Access(Access::Property(access)) => self.loose(body, access.object),
            Expression::Call(Call::Method(call)) => self.loose(body, call.object),
            Expression::ArrayAccess(_) => true,
            // A built-in object made where it is walked is a value of any type.
            Expression::Instantiation(new) => {
                matches!(new.class, Expression::Identifier(name) if is_runtime_class(name.value()))
            }
            _ => false,
        }
    }

    /// Whether the expression is a variable that holds an object of an interface, which declares no property: the
    /// object's own class does, so the program finds the property by name while it runs.
    fn of_interface(&self, body: &Body, expression: &Expression<'_>) -> bool {
        let Expression::Variable(Variable::Direct(variable)) = expression else {
            return false;
        };
        let class = body.names.get(variable.name).and_then(|local| body.classes.get(local.0).copied().flatten());

        class.is_some_and(|class| self.is_interface(class))
    }

    /// Whether the expression is a property that the program finds while it runs.
    pub(super) fn loose_property(&self, body: &Body, expression: &Expression<'_>) -> bool {
        matches!(expression, Expression::Access(Access::Property(access)) if self.found_by_name(body, access))
    }

    /// PHP's `isset` of properties of values of any type.
    pub(super) fn loose_isset<'argument>(
        &mut self,
        body: &mut Body,
        values: impl Iterator<Item = &'argument Expression<'argument>>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut all = None;
        for value in values {
            let Expression::Access(Access::Property(access)) = value else {
                continue;
            };
            let Some(passed) = self.named_property(body, access)? else {
                continue;
            };
            let held = mir::Expression::Runtime("sharp_property_isset", Type::Mixed, passed.into());
            let set = mir::Expression::Cast(Type::Bool, Box::new(held));
            all = Some(match all {
                Some(before) => mir::Expression::And(Box::new(before), Box::new(set)),
                None => set,
            });
        }

        Ok(all.unwrap_or(mir::Expression::Bool(true)))
    }

    /// PHP's `unset` of a property of a value of any type.
    pub(super) fn loose_unset(
        &mut self,
        body: &mut Body,
        value: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::Access(Access::Property(access)) = value else {
            return Ok(None);
        };
        let held = self.named_property(body, access)?;

        Ok(held.map(|passed| {
            let mut passed = Vec::from(passed);
            // Compiled code says which class it stands in, which decides what may be unset.
            let symbol = if self.script {
                "sharp_property_unset"
            } else {
                let class = &self.classes[self.class];
                let scope = if class.name.is_empty() { &[] } else { class.full };
                passed.push(mir::Expression::Text(scope.to_vec()));

                "sharp_property_remove"
            };
            let unset = mir::Expression::Runtime(symbol, Type::Mixed, passed);
            mir::Statement::Evaluate(self.located(access, unset))
        }))
    }

    /// The array a runtime function makes of a value of any type.
    fn runtime_array(&self, symbol: &'static str, value: mir::Expression) -> mir::Expression {
        let made = mir::Expression::Runtime(symbol, Type::Mixed, vec![value]);
        let mask = self.mask_of(Type::Array).unwrap_or_default();

        let checked = mir::Expression::Checked(mask, Box::new(made), super::UNTOLD.to_vec(), Vec::new());

        mir::Expression::Cast(Type::Array, Box::new(checked))
    }

    /// What a `foreach` of a text runs over, which PHP's warning names by the line of the `foreach`.
    pub(super) fn iterable(
        &mut self,
        body: &mut Body,
        subject: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.value_of(body, subject, Type::Mixed)?;
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = super::boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(subject))));

        Ok(mir::Expression::Runtime("sharp_iterable", Type::Mixed, vec![value, file, line]))
    }

    /// PHP's `(object)`.
    pub(super) fn object_cast(&mut self, body: &mut Body, operand: &Expression<'_>) -> Result<Value, Unsupported> {
        let value = self.value_of(body, operand, Type::Mixed)?;

        Ok((mir::Expression::Runtime("sharp_to_object", Type::Mixed, vec![value]), Type::Mixed))
    }

    /// PHP's `(array)` cast.
    pub(super) fn array_cast(&mut self, body: &mut Body, operand: &Expression<'_>) -> Result<Value, Unsupported> {
        let value = self.value_of(body, operand, Type::Mixed)?;
        self.dumps |= !self.script;

        Ok((self.runtime_array("sharp_to_array", value), Type::Array))
    }

    /// The object and the name of a property that is found while the program runs.
    pub(super) fn named_property(
        &mut self,
        body: &mut Body,
        access: &PropertyAccess<'_>,
    ) -> Result<Option<[mir::Expression; 2]>, Unsupported> {
        let found = self.found_by_name(body, access);
        if !found {
            return Ok(None);
        }
        let computed = !self.script && !matches!(access.property, ClassLikeMemberSelector::Identifier(_));
        self.computed |= computed;
        self.computed_names |= computed;
        self.named_reads.set(true);
        let object = self.value_of(body, access.object, Type::Mixed)?;
        let name = match &access.property {
            ClassLikeMemberSelector::Identifier(name) => mir::Expression::Text(name.value.to_vec()),
            ClassLikeMemberSelector::Variable(variable) => {
                self.cast(body, &Expression::Variable(variable.clone()), Type::Text)?.0
            }
            ClassLikeMemberSelector::Expression(written) => self.cast(body, written.expression, Type::Text)?.0,
            ClassLikeMemberSelector::Missing(_) => return Ok(None),
        };

        Ok(Some([object, name]))
    }

    /// Whether the program finds the property while it runs: its object holds any value, a hook runs for it, or its
    /// name is computed.
    pub(super) fn found_by_name(&self, body: &Body, access: &PropertyAccess<'_>) -> bool {
        match &access.property {
            ClassLikeMemberSelector::Identifier(_) => {
                self.loose(body, access.object)
                    || self.of_interface(body, access.object)
                    || self.hooked(access)
                    || self.overloaded(body, access)
                    || self.outside_property(body, access)
            }
            ClassLikeMemberSelector::Variable(_) | ClassLikeMemberSelector::Expression(_) => true,
            ClassLikeMemberSelector::Missing(_) => false,
        }
    }

    /// Refuses a read of a property by its name, made while the program runs, where an object of the class being
    /// written holds two private properties of one name, since such a read knows no class it is written in.
    fn read_by_name(&mut self, access: &Access<'_>) -> Result<(), Unsupported> {
        for declared in 0..self.classes.len() {
            if self.is_interface(declared) || !self.closure(declared).contains(&self.class) {
                continue;
            }
            let id = self.use_class(declared)?;
            let mut names: Vec<_> = self.used[id.0].properties.iter().map(|property| property.name).collect();
            names.sort_unstable();
            let count = names.len();
            names.dedup();
            if names.len() != count {
                return self.refuse(access, "A computed read of a private property a class below declares again");
            }
        }

        Ok(())
    }

    /// The read, with the file and line PHP's warning names where nothing holds the name.
    pub(super) fn property_read(
        &self,
        object: mir::Expression,
        name: mir::Expression,
        access: &impl HasSpan,
    ) -> mir::Expression {
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = super::boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(access))));
        self.named_reads.set(true);

        self.located(access, mir::Expression::Runtime("sharp_property", Type::Mixed, vec![object, name, file, line]))
    }

    /// What `$object->name` reads where the object is a value of any type that only its own working out shows to be
    /// one, as a method of a class that is not installed gives.
    pub(super) fn any_read(&mut self, body: &mut Body, access: &Access<'_>) -> Result<Option<Value>, Unsupported> {
        let Access::Property(property) = access else {
            return Ok(None);
        };
        let held = self.any_property(body, property)?;

        Ok(held.map(|[object, name]| (self.property_read(object, name, access), Type::Mixed)))
    }

    /// The object and the name of a property of an object that only its own working out shows to be of any type.
    fn any_property(
        &mut self,
        body: &mut Body,
        access: &PropertyAccess<'_>,
    ) -> Result<Option<[mir::Expression; 2]>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        if super::is_this(access.object) {
            return Ok(None);
        }
        let (object, Type::Mixed) = self.value(body, access.object)? else {
            return Ok(None);
        };

        Ok(Some([object, mir::Expression::Text(name.value.to_vec())]))
    }

    /// PHP's `?->name`: null where the object is null. An object of a known class is never null.
    pub(super) fn safe_read(
        &mut self,
        body: &mut Body,
        access: &NullSafePropertyAccess<'_>,
    ) -> Result<Value, Unsupported> {
        let plain = Access::Property(PropertyAccess {
            object: access.object,
            arrow: access.question_mark_arrow,
            property: access.property.clone(),
        });
        let (object, kind) = self.value(body, access.object)?;
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Err(self.unsupported("A computed name after `?->`"));
        };
        if kind != Type::Mixed {
            return self.value(body, &Expression::Access(plain));
        }
        let held = body.temporary((Type::Mixed, None));
        let null = mir::Expression::Null(Type::Mixed);
        let is_null = self.mixed(
            access.object,
            MixedOperator::Identical,
            (mir::Expression::Local(held), Type::Mixed),
            (null, Type::Mixed),
        )?;
        let name = mir::Expression::Text(name.value.to_vec());
        let read = self.property_read(mir::Expression::Local(held), name, &plain);
        let skipped = self.skipped(access.span());
        let chosen = mir::Expression::Conditional(
            Box::new(mir::Expression::Cast(Type::Bool, Box::new(is_null.0))),
            Box::new(skipped),
            Box::new(read),
        );
        let before = vec![mir::Statement::Set(held, object)];

        Ok((mir::Expression::Around(before, Box::new(chosen), Vec::new()), Type::Mixed))
    }

    /// What `$object->name` reads from a value of any type.
    pub(super) fn loose_read(&mut self, body: &mut Body, access: &Access<'_>) -> Result<Option<Value>, Unsupported> {
        let Access::Property(property) = access else {
            return Ok(None);
        };
        let held = self.named_property(body, property)?;

        Ok(held.map(|[object, name]| (self.property_read(object, name, access), Type::Mixed)))
    }

    /// The read of a property the program finds while it runs: one a computed name says, or one the class a variable
    /// declares lacks and a class of its object may declare.
    pub(super) fn child_property_read(
        &mut self,
        body: &mut Body,
        access: &Access<'_>,
    ) -> Result<Option<Value>, Unsupported> {
        let Access::Property(property) = access else {
            return Ok(None);
        };
        let written = match &property.property {
            ClassLikeMemberSelector::Expression(braced) => Some(braced.expression.clone()),
            ClassLikeMemberSelector::Variable(variable) => Some(Expression::Variable(variable.clone())),
            _ => None,
        };
        // A name the program makes may be any property, so the object is read while it runs.
        if let Some(written) = written {
            self.read_by_name(access)?;
            let object = self.value_of(body, property.object, Type::Mixed)?;
            let name = self.value_of(body, &written, Type::Text)?;

            return Ok(Some((self.property_read(object, name, access), Type::Mixed)));
        }
        let ClassLikeMemberSelector::Identifier(name) = &property.property else {
            return Ok(None);
        };
        let (held, class) = match property.object {
            // `$this` of an abstract class is an object of a class below it, which may declare what the class lacks.
            Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this" => {
                let node = self.classes.get(self.class).and_then(|held| held.class);
                if !node.is_some_and(|node| node.modifiers.iter().any(Modifier::is_abstract)) {
                    return Ok(None);
                }

                (mir::Expression::Local(body.this()), self.class)
            }
            Expression::Variable(Variable::Direct(variable)) => {
                let Some(&local) = body.names.get(variable.name) else {
                    return Ok(None);
                };
                let Some(class) = body.classes.get(local.0).copied().flatten() else {
                    return Ok(None);
                };

                (mir::Expression::Local(local), class)
            }
            object @ Expression::Access(Access::Property(_)) => {
                let (value, Type::Object) = self.value(body, object)? else {
                    return Ok(None);
                };
                let Some(class) = self.class_of(body, &value) else {
                    return Ok(None);
                };

                (value, class)
            }
            _ => return Ok(None),
        };
        if !self.is_interface(class) {
            let id = self.use_class(class)?;
            let declared = self.used[id.0].properties.iter().any(|held| held.name == name.value);
            if declared || !self.extended(class) {
                return Ok(None);
            }
        }
        self.read_by_name(access)?;
        let object = boxed(Type::Object, held);
        let name = mir::Expression::Text(name.value.to_vec());

        Ok(Some((self.property_read(object, name, access), Type::Mixed)))
    }

    /// Runs a write to the property of a value of any type: `=` where there is no operator, else the operator over what
    /// the property holds and the value, or 1 where `++` and `--` write none.
    pub(super) fn loose_write(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        operator: Option<Option<mir::Binary>>,
        value: Option<&Expression<'_>>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::Access(held @ Access::Property(access)) = target else {
            return Ok(None);
        };
        let named = match self.named_property(body, access)? {
            Some(named) => Some(named),
            None if !self.script => self.any_property(body, access)?,
            None => None,
        };
        let Some([object, name]) = named else {
            return Ok(None);
        };
        let operand = match value {
            Some(value) => self.value(body, value)?,
            None => (mir::Expression::Int(1), Type::Int),
        };
        let written = match operator {
            None => operand,
            Some(operator) => {
                let current = (self.property_read(object.clone(), name.clone(), held), Type::Mixed);
                self.combined(target, operator, current, operand)?
            }
        };
        let written = self.property_write(held, object, name, super::boxed(written.1, written.0));

        Ok(Some(mir::Statement::Evaluate(written)))
    }

    /// The write of the value to the property of the name, which the program finds while it runs.
    pub(super) fn property_write(
        &mut self,
        held: &Access<'_>,
        object: mir::Expression,
        name: mir::Expression,
        value: mir::Expression,
    ) -> mir::Expression {
        let mut passed = vec![object, name, value];
        self.raises = true;
        // Compiled code says which class it stands in, which decides the properties that are written.
        let symbol = if self.script {
            "sharp_property_set"
        } else {
            let class = &self.classes[self.class];
            let scope = if class.name.is_empty() { &[] } else { class.full };
            passed.push(mir::Expression::Text(scope.to_vec()));

            "sharp_property_write"
        };

        self.located(held, mir::Expression::Runtime(symbol, Type::Mixed, passed))
    }
}

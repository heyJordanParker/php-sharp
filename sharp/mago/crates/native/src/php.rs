//! The front for a package's `.php`: a method and the methods it calls, in the middle form. It trusts only the types PHP
//! enforces, which are the declared ones and those of what is worked out from them.

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Construct;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::ForeachTarget;
use mago_syntax::cst::Hint;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;
use mago_syntax::parser::parse_file_content;

use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// The functions of the static method `method` of the class `class` of the PHP files, each a name and its source.
///
/// Each static method of the class it calls is one too. The method is the first of them, at `first`, and the others
/// follow it.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(
    sources: &[(&str, &[u8])],
    class: &[u8],
    method: &[u8],
    first: usize,
) -> Result<Vec<mir::Function>, Unsupported> {
    let arena = LocalArena::new();
    let mut methods = Vec::new();
    for (file, source) in sources {
        let program = parse_file_content(&arena, FileId::new(file.as_bytes()), source);
        if program.has_errors() {
            return Err(Unsupported { file: (*file).to_owned(), offset: 0, construct: "A file that does not parse" });
        }
        find(program.statements.as_slice(), file, &mut methods);
    }

    let called = vec![(class.to_vec(), method.to_vec())];
    let mut front = Front { file: "", class: Vec::new(), methods, called, first };
    let mut functions = Vec::new();
    while let Some((class, name)) = front.called.get(functions.len()).cloned() {
        functions.push(front.function(&class, &name)?);
    }

    Ok(functions)
}

struct Declared<'program> {
    file: &'program str,
    class: &'program [u8],
    method: &'program Method<'program>,
}

/// The methods of each class.
fn find<'program>(
    statements: &'program [Statement<'program>],
    file: &'program str,
    found: &mut Vec<Declared<'program>>,
) {
    for statement in statements {
        match statement {
            Statement::Namespace(namespace) => find(namespace.statements().as_slice(), file, found),
            Statement::Class(class) => {
                found.extend(class.members.iter().filter_map(|member| match member {
                    ClassLikeMember::Method(method) => Some(Declared { file, class: class.name.value, method }),
                    _ => None,
                }));
            }
            _ => {}
        }
    }
}

struct Front<'program> {
    /// The file and the class of the function being written.
    file: &'program str,
    class: Vec<u8>,
    methods: Vec<Declared<'program>>,
    /// The classes and methods the functions call, in the order their ids are taken.
    called: Vec<(Vec<u8>, Vec<u8>)>,
    first: usize,
}

/// The locals of the function being written.
struct Body {
    locals: Vec<Type>,
    names: HashMap<Vec<u8>, mir::Local>,
    /// The variables every path to here has set. PHP reads one that is not set as null, which is not compiled.
    set: HashSet<Vec<u8>>,
    returns: Type,
}

type Value = (mir::Expression, Type);

impl<'program> Front<'program> {
    fn refuse<T>(&self, node: &impl HasSpan, construct: &'static str) -> Result<T, Unsupported> {
        Err(Unsupported { file: self.file.to_owned(), offset: node.span().start.offset, construct })
    }

    fn kind(&self, node: &impl HasSpan, hint: Option<&Hint<'_>>) -> Result<Type, Unsupported> {
        match hint {
            Some(Hint::Integer(_)) => Ok(Type::Int),
            Some(Hint::Float(_)) => Ok(Type::Float),
            Some(Hint::Bool(_)) => Ok(Type::Bool),
            Some(Hint::String(_)) => Ok(Type::Text),
            Some(Hint::Array(_)) => Ok(Type::Array),
            _ => self.refuse(node, "A parameter or a return of this type"),
        }
    }

    /// The static method named `name` of the class.
    fn method(&self, class: &[u8], name: &[u8]) -> Result<&Declared<'program>, Unsupported> {
        let found = self.methods.iter().find(|declared| {
            declared.class.eq_ignore_ascii_case(class) && declared.method.name.value.eq_ignore_ascii_case(name)
        });
        match found {
            Some(declared) if declared.method.modifiers.iter().any(Modifier::is_static) => Ok(declared),
            _ => Err(Unsupported { file: self.file.to_owned(), offset: 0, construct: "A call of no static method" }),
        }
    }

    /// The parameter types and the return type of the method.
    fn signature(&self, method: &Method<'_>) -> Result<(Vec<Type>, Type), Unsupported> {
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| {
                if parameter.ampersand.is_some() || parameter.ellipsis.is_some() || parameter.default_value.is_some() {
                    return self.refuse(parameter, "A parameter by reference, variadic or with a default");
                }

                self.kind(parameter, parameter.hint.as_ref())
            })
            .collect::<Result<_, _>>()?;
        let returns = self.kind(method, method.return_type_hint.as_ref().map(|hint| &hint.hint))?;

        Ok((parameters, returns))
    }

    fn function(&mut self, class: &[u8], name: &[u8]) -> Result<mir::Function, Unsupported> {
        let declared = self.method(class, name)?;
        let (file, class, method) = (declared.file, declared.class, declared.method);
        self.file = file;
        self.class = class.to_vec();
        let (parameters, returns) = self.signature(method)?;
        let mut body = Body { locals: Vec::new(), names: HashMap::default(), set: HashSet::default(), returns };
        for (parameter, kind) in method.parameter_list.parameters.iter().zip(&parameters) {
            self.store(&mut body, parameter, parameter.variable.name, *kind)?;
        }
        let MethodBody::Concrete(block) = &method.body else {
            return self.refuse(method, "A method with no body");
        };
        let statements = self.statements(&mut body, block.statements.as_slice())?;
        if !matches!(statements.last(), Some(mir::Statement::Return(Some(_)))) {
            return self.refuse(method, "A method whose last statement is no `return`");
        }
        let mut name = self.class.clone();
        name.extend_from_slice(b"::");
        name.extend_from_slice(method.name.value);

        Ok(mir::Function {
            name,
            parameters: parameters.len(),
            locals: body.locals,
            returns: Some(returns),
            body: statements,
        })
    }

    /// The local of the variable, which a value of the type is written to.
    fn store(&self, body: &mut Body, node: &impl HasSpan, name: &[u8], kind: Type) -> Result<mir::Local, Unsupported> {
        body.set.insert(name.to_vec());
        if let Some(local) = body.names.get(name) {
            if body.locals.get(local.0) != Some(&kind) {
                return self.refuse(node, "A variable that changes its type");
            }

            return Ok(*local);
        }
        let local = mir::Local(body.locals.len());
        body.locals.push(kind);
        body.names.insert(name.to_vec(), local);

        Ok(local)
    }

    fn statements(
        &mut self,
        body: &mut Body,
        statements: &[Statement<'_>],
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let mut written = Vec::new();
        for statement in statements {
            self.statement(body, statement, &mut written)?;
        }

        Ok(written)
    }

    fn statement(
        &mut self,
        body: &mut Body,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        match statement {
            Statement::Block(block) => written.append(&mut self.statements(body, block.statements.as_slice())?),
            Statement::Noop(_) => {}
            Statement::Expression(statement) => written.push(self.effect(body, statement.expression)?),
            Statement::Return(r#return) => {
                let Some(value) = r#return.value else {
                    return self.refuse(statement, "A `return` of no value");
                };
                let value = self.value_of(body, value, body.returns)?;
                written.push(mir::Statement::Return(Some(value)));
            }
            Statement::If(r#if) => {
                let IfBody::Statement(branches) = &r#if.body else {
                    return self.refuse(statement, "This `if`");
                };
                let condition = self.value_of(body, r#if.condition, Type::Bool)?;
                let before = body.set.clone();
                let then = self.statements(body, std::slice::from_ref(branches.statement))?;
                let mut after = std::mem::replace(&mut body.set, before.clone());
                let mut chain = Vec::new();
                for clause in branches.else_if_clauses.iter() {
                    body.set = before.clone();
                    let condition = self.value_of(body, clause.condition, Type::Bool)?;
                    let then = self.statements(body, std::slice::from_ref(clause.statement))?;
                    after.retain(|name| body.set.contains(name));
                    chain.push((condition, then));
                }
                body.set = before;
                let mut otherwise = match &branches.else_clause {
                    Some(clause) => self.statements(body, std::slice::from_ref(clause.statement))?,
                    None => Vec::new(),
                };
                after.retain(|name| body.set.contains(name));
                body.set = after;
                for (condition, then) in chain.into_iter().rev() {
                    otherwise = vec![mir::Statement::If { condition, then, otherwise }];
                }
                written.push(mir::Statement::If { condition, then, otherwise });
            }
            Statement::While(r#while) => {
                let condition = self.value_of(body, r#while.condition, Type::Bool)?;
                let before = body.set.clone();
                let turn = self.statements(body, r#while.body.statements())?;
                body.set = before;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: true });
            }
            Statement::For(r#for) => {
                for initialization in r#for.initializations.iter() {
                    written.push(self.effect(body, initialization)?);
                }
                let mut conditions = r#for.conditions.iter();
                let condition = match (conditions.next(), conditions.next()) {
                    (None, _) => mir::Expression::Bool(true),
                    (Some(condition), None) => self.value_of(body, condition, Type::Bool)?,
                    _ => return self.refuse(statement, "A `for` with several conditions"),
                };
                let before = body.set.clone();
                let turn = self.statements(body, r#for.body.statements())?;
                let mut step = Vec::new();
                for increment in r#for.increments.iter() {
                    step.push(self.effect(body, increment)?);
                }
                body.set = before;
                written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });
            }
            Statement::Foreach(each) => self.each(body, each, written)?,
            Statement::Break(r#break) if r#break.level.is_none() => written.push(mir::Statement::Break),
            Statement::Continue(r#continue) if r#continue.level.is_none() => written.push(mir::Statement::Continue),
            _ => return self.refuse(statement, "This statement"),
        }

        Ok(())
    }

    /// A `foreach` over an array, which a local holds as it was when the loop began.
    fn each(
        &mut self,
        body: &mut Body,
        each: &Foreach<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let array = self.value_of(body, each.expression, Type::Array)?;
        let held = mir::Local(body.locals.len());
        body.locals.push(Type::Array);
        written.push(mir::Statement::Set(held, array));
        let before = body.set.clone();
        let (key, value) = match &each.target {
            ForeachTarget::Value(target) => (None, target.value),
            ForeachTarget::KeyValue(target) => (Some(target.key), target.value),
        };
        let mut element = |front: &Self, target: &Expression<'_>| {
            let Expression::Variable(Variable::Direct(variable)) = target else {
                return front.refuse(target, "A `foreach` into anything but a variable");
            };

            front.store(body, target, variable.name, Type::Mixed)
        };
        let key = key.map(|key| element(self, key)).transpose()?;
        let value = element(self, value)?;
        let turn = self.statements(body, each.body.statements())?;
        body.set = before;
        written.push(mir::Statement::ForEach { array: held, key, value, body: turn });

        Ok(())
    }

    /// A write to a key of an array, or to its end.
    fn write_entry(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
    ) -> Result<(mir::Local, Option<mir::Expression>), Unsupported> {
        let (array, index) = match target {
            Expression::ArrayAccess(access) => (access.array, Some(access.index)),
            Expression::ArrayAppend(append) => (append.array, None),
            _ => return self.refuse(target, "A write to anything but a variable or an array"),
        };
        let Expression::Variable(Variable::Direct(variable)) = array else {
            return self.refuse(array, "A write into an array that no variable holds");
        };
        let found = body.names.get(variable.name).copied().filter(|_| body.set.contains(variable.name));
        let Some(local) = found.filter(|local| body.locals.get(local.0) == Some(&Type::Array)) else {
            return self.refuse(array, "A write into what may not be an array");
        };
        let key = index.map(|index| self.value_of(body, index, Type::Mixed)).transpose()?;

        Ok((local, key))
    }

    /// An assignment, an increment or a decrement, which a statement runs for what it writes.
    fn effect(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Statement, Unsupported> {
        let (target, operator, value) = match expression {
            Expression::Assignment(assignment) => {
                let operator = match assignment.operator {
                    AssignmentOperator::Assign(_) => None,
                    AssignmentOperator::Addition(_) => Some(mir::Binary::Add),
                    AssignmentOperator::Subtraction(_) => Some(mir::Binary::Subtract),
                    AssignmentOperator::Multiplication(_) => Some(mir::Binary::Multiply),
                    AssignmentOperator::Modulo(_) => Some(mir::Binary::Remainder),
                    _ => return self.refuse(expression, "This assignment"),
                };
                if matches!(assignment.lhs, Expression::ArrayAccess(_) | Expression::ArrayAppend(_)) {
                    if operator.is_some() {
                        return self.refuse(expression, "This assignment to an array's entry");
                    }
                    let value = self.value_of(body, assignment.rhs, Type::Mixed)?;
                    return Ok(match self.write_entry(body, assignment.lhs)? {
                        (array, Some(key)) => mir::Statement::ArraySet(array, key, value),
                        (array, None) => mir::Statement::ArrayPush(array, value),
                    });
                }
                (assignment.lhs, operator, Some(self.value(body, assignment.rhs)?))
            }
            Expression::UnaryPostfix(unary) => match unary.operator {
                UnaryPostfixOperator::PostIncrement(_) => (unary.operand, Some(mir::Binary::Add), None),
                UnaryPostfixOperator::PostDecrement(_) => (unary.operand, Some(mir::Binary::Subtract), None),
            },
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::PreIncrement(_) => (unary.operand, Some(mir::Binary::Add), None),
                UnaryPrefixOperator::PreDecrement(_) => (unary.operand, Some(mir::Binary::Subtract), None),
                _ => return self.refuse(expression, "A statement of this expression"),
            },
            _ => return self.refuse(expression, "A statement of this expression"),
        };
        if let (Expression::ArrayAccess(_), Some(mir::Binary::Add), None) = (target, operator, &value) {
            return match self.write_entry(body, target)? {
                (array, Some(key)) => Ok(mir::Statement::ArrayIncrement(array, key)),
                (_, None) => self.refuse(target, "An increment of no key"),
            };
        }
        let Expression::Variable(Variable::Direct(variable)) = target else {
            return self.refuse(target, "A write to anything but a variable");
        };
        let (value, kind) = match (operator, value) {
            (None, Some(value)) => value,
            (Some(operator), value) => {
                let current = self.value(body, target)?;
                let value = value.unwrap_or((mir::Expression::Int(1), Type::Int));
                self.arithmetic(expression, operator, current, value)?
            }
            (None, None) => return self.refuse(expression, "This assignment"),
        };
        let local = self.store(body, target, variable.name, kind)?;

        Ok(mir::Statement::Set(local, value))
    }

    /// The expression as a value of the type, which an `int` becomes a `float` for, as PHP passes it.
    fn value_of(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        kind: Type,
    ) -> Result<mir::Expression, Unsupported> {
        match self.value(body, expression)? {
            (value, found) if found == kind => Ok(value),
            (value, Type::Int) if kind == Type::Float => Ok(mir::Expression::IntToFloat(Box::new(value))),
            (value, found) if kind == Type::Mixed => Ok(mir::Expression::Boxed(found, Box::new(value))),
            _ => self.refuse(expression, "A value of another type than its place"),
        }
    }

    /// `+`, `-`, `*` and `%`. An `int` result past its range throws here, where PHP makes a `float`.
    fn arithmetic(
        &self,
        node: &impl HasSpan,
        operator: mir::Binary,
        lhs: Value,
        rhs: Value,
    ) -> Result<Value, Unsupported> {
        let (lhs, rhs, kind) = self.alike(node, lhs, rhs)?;
        if kind == Type::Bool || (kind == Type::Float && operator == mir::Binary::Remainder) {
            return self.refuse(node, "This operator on values of this type");
        }

        Ok((mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)), kind))
    }

    /// Two values of one type, an `int` beside a `float` made one.
    fn alike(
        &self,
        node: &impl HasSpan,
        (lhs, left): Value,
        (rhs, right): Value,
    ) -> Result<(mir::Expression, mir::Expression, Type), Unsupported> {
        let float = |value| mir::Expression::IntToFloat(Box::new(value));
        match (left, right) {
            _ if left == right => Ok((lhs, rhs, left)),
            (Type::Int, Type::Float) => Ok((float(lhs), rhs, Type::Float)),
            (Type::Float, Type::Int) => Ok((lhs, float(rhs), Type::Float)),
            _ => self.refuse(node, "An operator on values of two types"),
        }
    }

    fn value(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<Value, Unsupported> {
        match expression {
            Expression::Parenthesized(inner) => self.value(body, inner.expression),
            Expression::Literal(Literal::Integer(integer)) => {
                match integer.value.and_then(|value| i64::try_from(value).ok()) {
                    Some(value) => Ok((mir::Expression::Int(value), Type::Int)),
                    None => self.refuse(expression, "An `int` past its range"),
                }
            }
            Expression::Literal(Literal::Float(float)) => {
                Ok((mir::Expression::Float(float.value.into_inner()), Type::Float))
            }
            Expression::Literal(Literal::True(_)) => Ok((mir::Expression::Bool(true), Type::Bool)),
            Expression::Literal(Literal::False(_)) => Ok((mir::Expression::Bool(false), Type::Bool)),
            Expression::Literal(Literal::String(string)) => match string.value {
                Some(value) => Ok((mir::Expression::Text(value.to_vec()), Type::Text)),
                None => self.refuse(expression, "This `string`"),
            },
            Expression::Array(array) => self.array_of(body, expression, array.elements.iter()),
            Expression::LegacyArray(array) => self.array_of(body, expression, array.elements.iter()),
            Expression::ArrayAccess(access) => {
                let array = Box::new(self.value_of(body, access.array, Type::Array)?);
                let key = Box::new(self.value_of(body, access.index, Type::Mixed)?);
                Ok((mir::Expression::ArrayGet(array, key), Type::Mixed))
            }
            Expression::Construct(Construct::Isset(isset)) => {
                let mut values = isset.values.iter();
                let (Some(Expression::ArrayAccess(access)), None) = (values.next().copied(), values.next()) else {
                    return self.refuse(expression, "An `isset` of anything but one array's entry");
                };
                let array = Box::new(self.value_of(body, access.array, Type::Array)?);
                let key = Box::new(self.value_of(body, access.index, Type::Mixed)?);
                Ok((mir::Expression::ArrayIsset(array, key), Type::Bool))
            }
            Expression::Variable(Variable::Direct(variable)) => {
                let found = body.names.get(variable.name).filter(|_| body.set.contains(variable.name));
                match found.and_then(|local| Some((*local, *body.locals.get(local.0)?))) {
                    Some((local, kind)) => Ok((mir::Expression::Local(local), kind)),
                    None => self.refuse(expression, "A variable that may not be set"),
                }
            }
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::Not(_) => {
                    let value = self.value_of(body, unary.operand, Type::Bool)?;
                    Ok((mir::Expression::Unary(mir::Unary::Not, Box::new(value)), Type::Bool))
                }
                UnaryPrefixOperator::Negation(_) => {
                    let (value, kind) = self.value(body, unary.operand)?;
                    let operator = match kind {
                        Type::Int => mir::Unary::NegateInt,
                        Type::Float => mir::Unary::NegateFloat,
                        _ => return self.refuse(expression, "`-` of a value of this type"),
                    };
                    Ok((mir::Expression::Unary(operator, Box::new(value)), kind))
                }
                UnaryPrefixOperator::IntCast(..) | UnaryPrefixOperator::IntegerCast(..) => {
                    self.cast(body, unary.operand, Type::Int)
                }
                UnaryPrefixOperator::StringCast(..) => self.cast(body, unary.operand, Type::Text),
                _ => self.refuse(expression, "This operator"),
            },
            Expression::Binary(binary) => self.binary(body, binary),
            Expression::Call(Call::Function(call)) => {
                let Expression::Identifier(name) = call.function else {
                    return self.refuse(expression, "A call of a computed function");
                };
                let name = name.value().strip_prefix(b"\\").unwrap_or(name.value());
                let arguments = self.arguments(call.argument_list.arguments.as_slice())?;
                match (name.to_ascii_lowercase().as_slice(), arguments.as_slice()) {
                    (b"sqrt", [argument]) => {
                        let value = self.value_of(body, argument, Type::Float)?;
                        Ok((mir::Expression::Unary(mir::Unary::SquareRoot, Box::new(value)), Type::Float))
                    }
                    (b"intdiv", [lhs, rhs]) => {
                        let lhs = Box::new(self.value_of(body, lhs, Type::Int)?);
                        let rhs = Box::new(self.value_of(body, rhs, Type::Int)?);
                        Ok((mir::Expression::Binary(mir::Binary::Divide, Type::Int, lhs, rhs), Type::Int))
                    }
                    (b"strlen", [text]) => {
                        let text = Box::new(self.value_of(body, text, Type::Text)?);
                        Ok((mir::Expression::TextLength(text), Type::Int))
                    }
                    (b"count", [array]) => {
                        let array = Box::new(self.value_of(body, array, Type::Array)?);
                        Ok((mir::Expression::ArrayCount(array), Type::Int))
                    }
                    _ => self.refuse(expression, "A call of this function"),
                }
            }
            Expression::Call(Call::StaticMethod(call)) => {
                let class = match call.class {
                    Expression::Self_(_) | Expression::Static(_) => self.class.clone(),
                    Expression::Identifier(name) => {
                        let written = name.value();
                        written.rsplit(|byte| *byte == b'\\').next().unwrap_or(written).to_vec()
                    }
                    _ => return self.refuse(expression, "A call of a computed class"),
                };
                let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                    return self.refuse(expression, "A call of a computed method");
                };
                let method = self.method(&class, name.value)?.method;
                let (parameters, returns) = self.signature(method)?;
                let arguments = self.arguments(call.argument_list.arguments.as_slice())?;
                if arguments.len() != parameters.len() {
                    return self.refuse(expression, "A call with another count of arguments");
                }
                let arguments = arguments
                    .into_iter()
                    .zip(parameters)
                    .map(|(argument, kind)| self.value_of(body, argument, kind))
                    .collect::<Result<_, _>>()?;
                let index = self.called.iter().position(|(called, method)| {
                    called.eq_ignore_ascii_case(&class) && method.eq_ignore_ascii_case(name.value)
                });
                let index = index.unwrap_or_else(|| {
                    self.called.push((class, name.value.to_vec()));
                    self.called.len() - 1
                });

                Ok((mir::Expression::Call(mir::FunctionId(self.first + index), arguments), returns))
            }
            _ => self.refuse(expression, "This expression"),
        }
    }

    fn array_of<'argument>(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        elements: impl Iterator<Item = &'argument ArrayElement<'argument>>,
    ) -> Result<Value, Unsupported> {
        let values = elements
            .map(|element| match element {
                ArrayElement::Value(element) => self.value_of(body, element.value, Type::Mixed),
                _ => self.refuse(node, "An array written with keys or spreads"),
            })
            .collect::<Result<_, _>>()?;

        Ok((mir::Expression::ArrayOf(values), Type::Array))
    }

    fn cast(&mut self, body: &mut Body, operand: &Expression<'_>, kind: Type) -> Result<Value, Unsupported> {
        match self.value(body, operand)? {
            (value, found) if found == kind => Ok((value, kind)),
            (value, Type::Mixed) => Ok((mir::Expression::Cast(kind, Box::new(value)), kind)),
            _ => self.refuse(operand, "This cast"),
        }
    }

    fn arguments<'argument>(
        &self,
        arguments: &'argument [Argument<'argument>],
    ) -> Result<Vec<&'argument Expression<'argument>>, Unsupported> {
        arguments
            .iter()
            .map(|argument| match argument {
                Argument::Positional(positional) if positional.ellipsis.is_none() => Ok(positional.value),
                _ => self.refuse(argument, "A named or a spread argument"),
            })
            .collect()
    }

    /// The text `.` reads the expression as.
    fn text_of(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        match self.value(body, expression)? {
            (value, Type::Text) => Ok(value),
            (value, Type::Int) => Ok(mir::Expression::IntToText(Box::new(value))),
            (value, Type::Mixed) => Ok(mir::Expression::Cast(Type::Text, Box::new(value))),
            _ => self.refuse(expression, "A value of this type as text"),
        }
    }

    fn binary(&mut self, body: &mut Body, binary: &Binary<'_>) -> Result<Value, Unsupported> {
        let operator = match binary.operator {
            BinaryOperator::And(_) | BinaryOperator::Or(_) => {
                let lhs = Box::new(self.value_of(body, binary.lhs, Type::Bool)?);
                let rhs = Box::new(self.value_of(body, binary.rhs, Type::Bool)?);
                let joined = if matches!(binary.operator, BinaryOperator::And(_)) {
                    mir::Expression::And(lhs, rhs)
                } else {
                    mir::Expression::Or(lhs, rhs)
                };
                return Ok((joined, Type::Bool));
            }
            BinaryOperator::StringConcat(_) => {
                let lhs = self.text_of(body, binary.lhs)?;
                let rhs = self.text_of(body, binary.rhs)?;
                return Ok((mir::Expression::Join(vec![lhs, rhs]), Type::Text));
            }
            BinaryOperator::Addition(_) => mir::Binary::Add,
            BinaryOperator::Subtraction(_) => mir::Binary::Subtract,
            BinaryOperator::Multiplication(_) => mir::Binary::Multiply,
            BinaryOperator::Modulo(_) => mir::Binary::Remainder,
            BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => mir::Binary::Equal,
            BinaryOperator::NotEqual(_) | BinaryOperator::NotIdentical(_) => mir::Binary::NotEqual,
            BinaryOperator::LessThan(_) => mir::Binary::Less,
            BinaryOperator::LessThanOrEqual(_) => mir::Binary::LessOrEqual,
            BinaryOperator::GreaterThan(_) => mir::Binary::Greater,
            BinaryOperator::GreaterThanOrEqual(_) => mir::Binary::GreaterOrEqual,
            _ => return self.refuse(binary, "This operator"),
        };
        let lhs = self.value(body, binary.lhs)?;
        let rhs = self.value(body, binary.rhs)?;
        if matches!(operator, mir::Binary::Add | mir::Binary::Subtract | mir::Binary::Multiply | mir::Binary::Remainder)
        {
            return self.arithmetic(binary, operator, lhs, rhs);
        }
        let identical = matches!(binary.operator, BinaryOperator::Identical(_) | BinaryOperator::NotIdentical(_));
        if identical && lhs.1 != rhs.1 {
            return self.refuse(binary, "`===` on values of two types");
        }
        let (lhs, rhs, kind) = self.alike(binary, lhs, rhs)?;

        Ok((mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)), Type::Bool))
    }
}

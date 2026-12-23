//! Writes a checked program in the middle form. It refuses each construct it does not compile yet, so no program runs
//! with part of its source left out.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::module::BindingValueMetadata;
use mago_codex::metadata::module::ModuleKind;
use mago_hash::HashMap;
use mago_names::PROGRAM_ENTRY;
use mago_names::binding::Binding;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::CompositeString;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Statement;
use mago_syntax::cst::StringPart;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_word::word;

use crate::mir;
use crate::mir::Type;

const CONSOLE: &str = "Sharp\\IO\\Console";
const SYSTEM_CONSOLE: &str = "Sharp\\IO\\SystemConsole";

/// What the front end does not compile yet, and the file and offset that write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub file: String,
    pub offset: u32,
    pub construct: &'static str,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at offset {}: {} is not compiled yet.", self.file, self.offset, self.construct)
    }
}

/// The file whose class's `main` method the program runs.
pub const PROGRAM: &str = "app/Commands.sharp";

/// A method of one of the program's classes, as a call in any of its files reaches it.
#[derive(Debug)]
pub struct Declared {
    file: Vec<u8>,
    class: Vec<u8>,
    name: Vec<u8>,
    parameters: Vec<Type>,
    returns: Option<Type>,
}

/// Every method of the program's classes, each with the id of its function.
#[derive(Debug)]
pub struct Methods {
    signatures: HashMap<(Vec<u8>, Vec<u8>), Signature>,
    main: mir::FunctionId,
}

impl Methods {
    /// Numbers the methods of every file's classes, in the order of their classes and names.
    ///
    /// # Errors
    ///
    /// Returns a message when [`PROGRAM`] declares no `main` method that takes nothing and gives an `int` or nothing.
    pub fn new(mut declared: Vec<Declared>) -> Result<Self, String> {
        declared.sort_by(|left, right| (&left.class, &left.name).cmp(&(&right.class, &right.name)));
        let main = declared.iter().position(|method| {
            method.file == PROGRAM.as_bytes()
                && method.name == PROGRAM_ENTRY.as_bytes()
                && method.parameters.is_empty()
                && matches!(method.returns, None | Some(Type::Int))
        });
        let Some(main) = main else {
            return Err(format!(
                "{PROGRAM} declares no `main` method that takes nothing and gives an `int` or nothing."
            ));
        };
        let signatures = declared
            .into_iter()
            .enumerate()
            .map(|(index, method)| {
                let signature =
                    Signature { id: mir::FunctionId(index), parameters: method.parameters, returns: method.returns };

                ((method.class, method.name), signature)
            })
            .collect();

        Ok(Self { signatures, main: mir::FunctionId(main) })
    }

    /// The program of the functions [`lower`] wrote for each file.
    #[must_use]
    pub fn program(&self, mut functions: Vec<(mir::FunctionId, mir::Function)>) -> mir::Program {
        functions.sort_by_key(|(id, _)| id.0);

        mir::Program { functions: functions.into_iter().map(|(_, function)| function).collect(), main: self.main }
    }
}

/// The methods the classes of `checked` declare.
///
/// # Errors
///
/// Returns the first declaration that is not compiled yet.
pub fn declare(checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata) -> Result<Vec<Declared>, Unsupported> {
    let front = Front { checked, codebase };
    let mut declared = Vec::new();
    for class in front.classes(checked.program().statements.as_slice())? {
        let class_name = checked.names().get(&class.name).to_ascii_lowercase();
        for method in front.methods(class)? {
            let (parameters, returns) = front.signature(method)?;
            declared.push(Declared {
                file: checked.file().name.to_vec(),
                class: class_name.clone(),
                name: method.name.value.to_vec(),
                parameters,
                returns,
            });
        }
    }

    Ok(declared)
}

/// The functions of the methods the classes of `checked` declare, which call the program's `methods`.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(
    checked: &CheckedProgram<'_>,
    codebase: &CodebaseMetadata,
    methods: &Methods,
) -> Result<Vec<(mir::FunctionId, mir::Function)>, Unsupported> {
    let front = Front { checked, codebase };
    let mut functions = Vec::new();
    for class in front.classes(checked.program().statements.as_slice())? {
        for method in front.methods(class)? {
            functions.push(front.function(methods, class, method)?);
        }
    }

    Ok(functions)
}

struct Front<'program, 'check> {
    checked: &'check CheckedProgram<'program>,
    codebase: &'check CodebaseMetadata,
}

/// What a method takes and gives.
#[derive(Debug)]
struct Signature {
    id: mir::FunctionId,
    parameters: Vec<Type>,
    returns: Option<Type>,
}

/// The locals of the method being written, and which of them each name in scope reads.
struct Body<'methods> {
    methods: &'methods Methods,
    locals: Vec<Type>,
    scopes: Vec<HashMap<Vec<u8>, mir::Local>>,
    returns: Option<Type>,
}

impl Body<'_> {
    fn declare(&mut self, name: &[u8], kind: Type) -> mir::Local {
        let local = self.temporary(kind);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_vec(), local);
        }

        local
    }

    fn temporary(&mut self, kind: Type) -> mir::Local {
        self.locals.push(kind);

        mir::Local(self.locals.len() - 1)
    }

    fn local(&self, name: &[u8]) -> Option<mir::Local> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name).copied())
    }
}

impl<'program> Front<'program, '_> {
    fn unsupported(&self, offset: u32, construct: &'static str) -> Unsupported {
        Unsupported { file: String::from_utf8_lossy(&self.checked.file().name).into_owned(), offset, construct }
    }

    fn refuse<T>(&self, node: &impl HasSpan, construct: &'static str) -> Result<T, Unsupported> {
        Err(self.unsupported(node.span().start.offset, construct))
    }

    fn classes(
        &self,
        statements: &'program [Statement<'program>],
    ) -> Result<Vec<&'program Class<'program>>, Unsupported> {
        let mut classes = Vec::new();
        for statement in statements {
            match statement {
                Statement::Namespace(namespace) => classes.extend(self.classes(namespace.statements().as_slice())?),
                Statement::Class(class) if class.extends.is_none() && class.implements.is_none() => classes.push(class),
                Statement::Use(_) | Statement::Module(_) => {}
                _ => return self.refuse(statement, "This declaration"),
            }
        }

        Ok(classes)
    }

    /// The methods of `class` but its constructor, which only takes the console.
    fn methods(&self, class: &'program Class<'program>) -> Result<Vec<&'program Method<'program>>, Unsupported> {
        let mut methods = Vec::new();
        for member in &class.members {
            let ClassLikeMember::Method(method) = member else {
                return self.refuse(member, "A member that is not a method");
            };
            if method.name.value != class.name.value {
                methods.push(method);
                continue;
            }
            if !matches!(&method.body, MethodBody::Concrete(body) if body.statements.is_empty()) {
                return self.refuse(member, "A constructor with a body");
            }
            self.console_parameters(method)?;
        }

        Ok(methods)
    }

    fn signature(&self, method: &Method<'_>) -> Result<(Vec<Type>, Option<Type>), Unsupported> {
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| {
                if parameter.default_value.is_some() || parameter.ellipsis.is_some() {
                    return self.refuse(parameter, "A parameter with a default value or `...`");
                }
                match &parameter.hint {
                    Some(hint) => self.value_type(hint),
                    None => self.refuse(parameter, "A parameter with no type"),
                }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let returns = match &method.return_type_hint {
            Some(hint) if matches!(hint.hint, Hint::Void(_)) => None,
            Some(hint) => Some(self.value_type(&hint.hint)?),
            None => return self.refuse(method, "A method with no return type"),
        };

        Ok((parameters, returns))
    }

    fn function(
        &self,
        methods: &Methods,
        class: &Class<'_>,
        method: &Method<'_>,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let MethodBody::Concrete(body) = &method.body else {
            return self.refuse(method, "A method with no body");
        };
        let key = (self.checked.names().get(&class.name).to_ascii_lowercase(), method.name.value.to_vec());
        let Some(signature) = methods.signatures.get(&key) else {
            return self.refuse(method, "This method");
        };
        let mut written =
            Body { methods, locals: Vec::new(), scopes: vec![HashMap::default()], returns: signature.returns };
        for (parameter, kind) in method.parameter_list.parameters.iter().zip(&signature.parameters) {
            let name = parameter.variable.name;
            written.declare(name.strip_prefix(b"$").unwrap_or(name), *kind);
        }
        let statements = self.statements(&mut written, body.statements.as_slice())?;
        let name = [class.name.value, b"::", method.name.value].concat();

        Ok((
            signature.id,
            mir::Function {
                name,
                parameters: signature.parameters.len(),
                locals: written.locals,
                returns: signature.returns,
                body: statements,
            },
        ))
    }

    fn console_parameters(&self, constructor: &Method<'_>) -> Result<(), Unsupported> {
        for parameter in &constructor.parameter_list.parameters {
            let is_console = matches!(&parameter.hint, Some(Hint::Identifier(name))
                if self.checked.names().get(name).eq_ignore_ascii_case(CONSOLE.as_bytes()));
            if !is_console || parameter.default_value.is_some() {
                return self.refuse(parameter, "A constructor parameter other than a `Console`");
            }
        }

        Ok(())
    }

    fn value_type(&self, hint: &Hint<'_>) -> Result<Type, Unsupported> {
        match hint {
            Hint::Integer(_) => Ok(Type::Int),
            Hint::Float(_) => Ok(Type::Float),
            Hint::Bool(_) => Ok(Type::Bool),
            _ => self.refuse(hint, "A type other than `int`, `float` and `bool`"),
        }
    }

    /// The type the checker found `expression` to have.
    fn type_of(&self, expression: &Expression<'_>) -> Result<Type, Unsupported> {
        let found = self.checked.types().expression_type(expression);
        if found.is_int() {
            Ok(Type::Int)
        } else if found.is_float() {
            Ok(Type::Float)
        } else if found.is_bool() {
            Ok(Type::Bool)
        } else {
            self.refuse(expression, "A value that is no `int`, `float` or `bool`")
        }
    }

    fn statements(
        &self,
        body: &mut Body<'_>,
        statements: &[Statement<'_>],
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        body.scopes.push(HashMap::default());
        let mut written = Vec::new();
        for statement in statements {
            self.statement(body, statement, &mut written)?;
        }
        body.scopes.pop();

        Ok(written)
    }

    fn statement(
        &self,
        body: &mut Body<'_>,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        match statement {
            Statement::Block(block) => written.append(&mut self.statements(body, block.statements.as_slice())?),
            Statement::LocalDeclaration(declaration) => written.push(self.declaration(body, declaration)?),
            Statement::Expression(statement) => written.push(self.effect(body, statement.expression)?),
            Statement::Return(r#return) => {
                let value = match r#return.value {
                    Some(value) => Some(self.expression_as(body, value, body.returns)?),
                    None => None,
                };
                written.push(mir::Statement::Return(value));
            }
            Statement::Noop(_) => {}
            Statement::If(r#if) => {
                let IfBody::Statement(if_body) = &r#if.body else {
                    return self.refuse(statement, "This `if`");
                };
                let mut otherwise = match &if_body.else_clause {
                    Some(clause) => self.statements(body, std::slice::from_ref(clause.statement))?,
                    None => Vec::new(),
                };
                for clause in if_body.else_if_clauses.iter().rev() {
                    let condition = self.expression(body, clause.condition)?;
                    let then = self.statements(body, std::slice::from_ref(clause.statement))?;
                    otherwise = vec![mir::Statement::If { condition, then, otherwise }];
                }
                let condition = self.expression(body, r#if.condition)?;
                let then = self.statements(body, std::slice::from_ref(if_body.statement))?;
                written.push(mir::Statement::If { condition, then, otherwise });
            }
            Statement::While(r#while) => {
                if r#while.label.is_some() {
                    return self.refuse(statement, "A loop with a label");
                }
                let condition = self.expression(body, r#while.condition)?;
                let turn = self.statements(body, r#while.body.statements())?;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: true });
            }
            Statement::DoWhile(r#do) => {
                if r#do.label.is_some() {
                    return self.refuse(statement, "A loop with a label");
                }
                let turn = self.statements(body, std::slice::from_ref(r#do.statement))?;
                let condition = self.expression(body, r#do.condition)?;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: false });
            }
            Statement::For(r#for) => {
                if r#for.label.is_some() {
                    return self.refuse(statement, "A loop with a label");
                }
                body.scopes.push(HashMap::default());
                if let Some(declaration) = &r#for.declaration {
                    written.push(self.declaration(body, declaration)?);
                }
                for initialization in r#for.initializations.iter() {
                    written.push(self.effect(body, initialization)?);
                }
                let mut conditions = r#for.conditions.iter();
                let condition = match (conditions.next(), conditions.next()) {
                    (None, _) => mir::Expression::Bool(true),
                    (Some(condition), None) => self.expression(body, condition)?,
                    _ => return self.refuse(statement, "A `for` with several conditions"),
                };
                let step = r#for
                    .increments
                    .iter()
                    .map(|increment| self.effect(body, increment))
                    .collect::<Result<Vec<_>, _>>()?;
                let turn = self.statements(body, r#for.body.statements())?;
                body.scopes.pop();
                written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });
            }
            Statement::Break(r#break) if r#break.label.is_none() && r#break.level.is_none() => {
                written.push(mir::Statement::Break);
            }
            Statement::Continue(r#continue) if r#continue.label.is_none() && r#continue.level.is_none() => {
                written.push(mir::Statement::Continue);
            }
            _ => return self.refuse(statement, "This statement"),
        }

        Ok(())
    }

    fn declaration(
        &self,
        body: &mut Body<'_>,
        declaration: &LocalDeclaration<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let LocalTarget::Name(name) = &declaration.target else {
            return self.refuse(declaration.value, "A declaration of several locals");
        };
        let kind = match declaration.hint {
            Some(hint) => self.value_type(hint)?,
            None => self.type_of(declaration.value)?,
        };
        let value = self.expression_as(body, declaration.value, Some(kind))?;
        let local = body.declare(name.value, kind);

        Ok(mir::Statement::Set(local, value))
    }

    /// A statement that runs `expression` for what it does.
    fn effect(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Statement, Unsupported> {
        if let Expression::Call(Call::Method(call)) = expression.unparenthesized()
            && self.writes_line(expression)
        {
            if !matches!(call.object, Expression::Access(Access::Property(_))) {
                return self.refuse(expression, "A `Console` that is no property");
            }
            self.system_console(expression.span().start.offset)?;
            let mut arguments = call.argument_list.arguments.iter();
            let (Some(Argument::Positional(text)), None) = (arguments.next(), arguments.next()) else {
                return self.refuse(expression, "A `writeLine` of other than one argument");
            };
            let mut parts = Vec::new();
            self.text(body, text.value, &mut parts)?;

            return Ok(mir::Statement::WriteLine(parts));
        }

        Ok(mir::Statement::Evaluate(self.expression(body, expression)?))
    }

    fn writes_line(&self, expression: &Expression<'_>) -> bool {
        self.checked.types().call_target(expression).is_some_and(|target| {
            target.class.as_bytes().eq_ignore_ascii_case(CONSOLE.as_bytes()) && target.name.as_bytes() == b"writeLine"
        })
    }

    /// The parts of a `string` that is written out: literals, and `int`s an interpolation writes.
    fn text(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        parts: &mut Vec<mir::Part>,
    ) -> Result<(), Unsupported> {
        match expression.unparenthesized() {
            Expression::Literal(Literal::String(text)) => match text.value {
                Some(value) => parts.push(mir::Part::Text(value.to_vec())),
                None => return self.refuse(expression, "A string with no value"),
            },
            Expression::CompositeString(CompositeString::Interpolated(string)) => {
                for part in string.parts.iter() {
                    let value = match part {
                        StringPart::Literal(literal) => match literal.value {
                            Some(value) => {
                                parts.push(mir::Part::Text(value.to_vec()));
                                continue;
                            }
                            None => return self.refuse(expression, "A string with no value"),
                        },
                        StringPart::Expression(value) => value,
                        StringPart::BracedExpression(braced) => braced.expression,
                    };
                    if self.type_of(value)? != Type::Int {
                        return self.refuse(value, "An interpolated value other than an `int`");
                    }
                    parts.push(mir::Part::Int(self.expression(body, value)?));
                }
            }
            _ => return self.refuse(expression, "A string that is no literal or interpolation"),
        }

        Ok(())
    }

    /// `expression` written where `kind` is expected, which turns an `int` into a `float`.
    fn expression_as(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        kind: Option<Type>,
    ) -> Result<mir::Expression, Unsupported> {
        let written = self.expression(body, expression)?;
        if kind == Some(Type::Float) && self.type_of(expression)? == Type::Int {
            return Ok(mir::Expression::IntToFloat(Box::new(written)));
        }

        Ok(written)
    }

    fn expression(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        Ok(match expression {
            Expression::Parenthesized(parenthesized) => self.expression(body, parenthesized.expression)?,
            Expression::Literal(Literal::True(_)) => mir::Expression::Bool(true),
            Expression::Literal(Literal::False(_)) => mir::Expression::Bool(false),
            Expression::Literal(Literal::Integer(integer)) => {
                match integer.value.and_then(|value| i64::try_from(value).ok()) {
                    Some(value) => mir::Expression::Int(value),
                    None => return self.refuse(expression, "An integer past the `int` range"),
                }
            }
            Expression::Literal(Literal::Float(float)) => mir::Expression::Float(float.value.into_inner()),
            Expression::ConstantAccess(name) => {
                let local = match self.checked.names().binding(&name.name) {
                    Some(Binding::Local(_)) => body.local(name.name.value()),
                    _ => None,
                };
                match local {
                    Some(local) => mir::Expression::Local(local),
                    None => return self.refuse(expression, "A name that is no local"),
                }
            }
            Expression::Binary(binary) => {
                let lhs = self.expression(body, binary.lhs)?;
                let rhs = self.expression(body, binary.rhs)?;
                match binary.operator {
                    BinaryOperator::And(_) => mir::Expression::And(Box::new(lhs), Box::new(rhs)),
                    BinaryOperator::Or(_) => mir::Expression::Or(Box::new(lhs), Box::new(rhs)),
                    operator => {
                        let Some(operator) = operator_of(operator) else {
                            return self.refuse(expression, "This operator");
                        };
                        let sides = (self.type_of(binary.lhs)?, self.type_of(binary.rhs)?);
                        self.binary(expression, operator, sides, lhs, rhs)?
                    }
                }
            }
            Expression::UnaryPrefix(unary) => match &unary.operator {
                UnaryPrefixOperator::PreIncrement(_) => self.step(body, unary.operand, mir::Binary::Add)?,
                UnaryPrefixOperator::PreDecrement(_) => self.step(body, unary.operand, mir::Binary::Subtract)?,
                UnaryPrefixOperator::Plus(_) => self.expression(body, unary.operand)?,
                operator => {
                    let operand = Box::new(self.expression(body, unary.operand)?);
                    let kind = self.type_of(unary.operand)?;
                    match (operator, kind) {
                        (UnaryPrefixOperator::Negation(_), Type::Int) => {
                            mir::Expression::Unary(mir::Unary::NegateInt, operand)
                        }
                        (UnaryPrefixOperator::Negation(_), Type::Float) => {
                            mir::Expression::Unary(mir::Unary::NegateFloat, operand)
                        }
                        (UnaryPrefixOperator::Not(_), Type::Bool) => mir::Expression::Unary(mir::Unary::Not, operand),
                        (UnaryPrefixOperator::BitwiseNot(_), Type::Int) => {
                            mir::Expression::Unary(mir::Unary::BitwiseNot, operand)
                        }
                        (UnaryPrefixOperator::IntCast(..), Type::Float) => mir::Expression::FloatToInt(operand),
                        (UnaryPrefixOperator::IntCast(..), Type::Int) => *operand,
                        (UnaryPrefixOperator::FloatCast(..), Type::Int) => mir::Expression::IntToFloat(operand),
                        (UnaryPrefixOperator::FloatCast(..), Type::Float) => *operand,
                        _ => return self.refuse(expression, "This operator"),
                    }
                }
            },
            Expression::UnaryPostfix(unary) => {
                let operator = match unary.operator {
                    UnaryPostfixOperator::PostIncrement(_) => mir::Binary::Add,
                    UnaryPostfixOperator::PostDecrement(_) => mir::Binary::Subtract,
                };
                match self.step(body, unary.operand, operator)? {
                    mir::Expression::Assign(local, value) => mir::Expression::Replace(local, value),
                    _ => return self.refuse(expression, "This step"),
                }
            }
            Expression::Assignment(assignment) => {
                let local = self.assigned(body, assignment.lhs)?;
                let kind = body.locals[local.0];
                let value = match operator_of_assignment(&assignment.operator) {
                    None if assignment.operator.is_assign() => self.expression_as(body, assignment.rhs, Some(kind))?,
                    Some(operator) => {
                        let lhs = self.expression(body, assignment.lhs)?;
                        let rhs = self.expression(body, assignment.rhs)?;
                        let sides = (kind, self.type_of(assignment.rhs)?);
                        self.binary(expression, operator, sides, lhs, rhs)?
                    }
                    None => return self.refuse(expression, "This assignment"),
                };
                mir::Expression::Assign(local, Box::new(value))
            }
            Expression::Conditional(conditional) => {
                let Some(then) = conditional.then else {
                    return self.refuse(expression, "A `?:`");
                };
                let kind = self.type_of(expression)?;
                mir::Expression::Conditional(
                    Box::new(self.expression(body, conditional.condition)?),
                    Box::new(self.expression_as(body, then, Some(kind))?),
                    Box::new(self.expression_as(body, conditional.r#else, Some(kind))?),
                )
            }
            Expression::Call(_) => self.call(body, expression)?,
            _ => return self.refuse(expression, "This expression"),
        })
    }

    fn assigned(&self, body: &Body<'_>, target: &Expression<'_>) -> Result<mir::Local, Unsupported> {
        let local = match target.unparenthesized() {
            Expression::ConstantAccess(name) => body.local(name.name.value()),
            _ => None,
        };
        match local {
            Some(local) => Ok(local),
            None => self.refuse(target, "A write of other than a local"),
        }
    }

    /// Adds or takes one from the local `target`, and gives its new value.
    fn step(
        &self,
        body: &Body<'_>,
        target: &Expression<'_>,
        operator: mir::Binary,
    ) -> Result<mir::Expression, Unsupported> {
        let local = self.assigned(body, target)?;
        let kind = body.locals[local.0];
        let one = match kind {
            Type::Int => mir::Expression::Int(1),
            Type::Float => mir::Expression::Float(1.0),
            Type::Bool => return self.refuse(target, "A step of a `bool`"),
        };
        let value = mir::Expression::Binary(operator, kind, Box::new(mir::Expression::Local(local)), Box::new(one));

        Ok(mir::Expression::Assign(local, Box::new(value)))
    }

    /// An operator on two values, which turns the `int` side of a mixed pair into a `float`.
    fn binary(
        &self,
        expression: &Expression<'_>,
        operator: mir::Binary,
        sides: (Type, Type),
        mut lhs: mir::Expression,
        mut rhs: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = match sides {
            (Type::Int, Type::Float) => {
                lhs = mir::Expression::IntToFloat(Box::new(lhs));
                Type::Float
            }
            (Type::Float, Type::Int) => {
                rhs = mir::Expression::IntToFloat(Box::new(rhs));
                Type::Float
            }
            (left, right) if left == right => left,
            _ => return self.refuse(expression, "An operator on two types"),
        };
        let compiled = match kind {
            Type::Int => true,
            Type::Float => matches!(
                operator,
                mir::Binary::Add
                    | mir::Binary::Subtract
                    | mir::Binary::Multiply
                    | mir::Binary::Divide
                    | mir::Binary::Equal
                    | mir::Binary::NotEqual
                    | mir::Binary::Less
                    | mir::Binary::LessOrEqual
                    | mir::Binary::Greater
                    | mir::Binary::GreaterOrEqual
            ),
            Type::Bool => matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual),
        };
        if !compiled {
            return self.refuse(expression, "This operator on these values");
        }

        Ok(mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)))
    }

    /// A call of a method on `this` or on a class's name.
    fn call(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let (name, arguments) = match expression {
            Expression::Call(Call::Method(call))
                if matches!(call.object, Expression::ConstantAccess(object)
                    if matches!(self.checked.names().binding(&object.name), Some(Binding::This | Binding::Class))) =>
            {
                (&call.method, &call.argument_list)
            }
            Expression::Call(Call::StaticMethod(call)) => (&call.method, &call.argument_list),
            _ => return self.refuse(expression, "A call of a method on an object"),
        };
        let ClassLikeMemberSelector::Identifier(name) = name else {
            return self.refuse(expression, "A call of a computed name");
        };
        let methods = body.methods;
        let signature = self.checked.types().call_target(expression).and_then(|target| {
            methods.signatures.get(&(target.class.as_bytes().to_ascii_lowercase(), name.value.to_vec()))
        });
        let Some(signature) = signature else {
            return self.refuse(expression, "A call of a method that is not the program's");
        };
        let mut values = Vec::with_capacity(signature.parameters.len());
        for (argument, kind) in arguments.arguments.iter().zip(&signature.parameters) {
            let Argument::Positional(argument) = argument else {
                return self.refuse(expression, "A named argument");
            };
            values.push(self.expression_as(body, argument.value, Some(*kind))?);
        }
        if values.len() != signature.parameters.len() {
            return self.refuse(expression, "A call that leaves arguments out");
        }

        Ok(mir::Expression::Call(signature.id, values))
    }

    /// Refuses a project whose modules give `Console` anything but `SystemConsole`.
    fn system_console(&self, offset: u32) -> Result<(), Unsupported> {
        let console = self.codebase.class_key(word(CONSOLE.as_bytes()));
        let system = SYSTEM_CONSOLE.as_bytes();
        let rebound = self
            .codebase
            .modules
            .iter()
            .filter(|module| module.kind != ModuleKind::Test)
            .flat_map(|module| &module.bindings)
            .filter(|binding| binding.service_id == console)
            .any(|binding| {
                !matches!(binding.value, BindingValueMetadata::Class(class, _)
                    if class.as_bytes().eq_ignore_ascii_case(system))
            });
        if rebound {
            return Err(self.unsupported(offset, "A `Console` other than `SystemConsole`"));
        }

        Ok(())
    }
}

/// The operator of `operator`, where one of the middle form answers it.
fn operator_of(operator: BinaryOperator<'_>) -> Option<mir::Binary> {
    Some(match operator {
        BinaryOperator::Addition(_) => mir::Binary::Add,
        BinaryOperator::Subtraction(_) => mir::Binary::Subtract,
        BinaryOperator::Multiplication(_) => mir::Binary::Multiply,
        BinaryOperator::Division(_) => mir::Binary::Divide,
        BinaryOperator::Modulo(_) => mir::Binary::Remainder,
        BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => mir::Binary::Equal,
        BinaryOperator::NotEqual(_) | BinaryOperator::NotIdentical(_) => mir::Binary::NotEqual,
        BinaryOperator::LessThan(_) => mir::Binary::Less,
        BinaryOperator::LessThanOrEqual(_) => mir::Binary::LessOrEqual,
        BinaryOperator::GreaterThan(_) => mir::Binary::Greater,
        BinaryOperator::GreaterThanOrEqual(_) => mir::Binary::GreaterOrEqual,
        BinaryOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        BinaryOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        BinaryOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        BinaryOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        BinaryOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

/// The operator a compound assignment applies, as `+=` applies `+`.
fn operator_of_assignment(operator: &AssignmentOperator) -> Option<mir::Binary> {
    Some(match operator {
        AssignmentOperator::Addition(_) => mir::Binary::Add,
        AssignmentOperator::Subtraction(_) => mir::Binary::Subtract,
        AssignmentOperator::Multiplication(_) => mir::Binary::Multiply,
        AssignmentOperator::Division(_) => mir::Binary::Divide,
        AssignmentOperator::Modulo(_) => mir::Binary::Remainder,
        AssignmentOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        AssignmentOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        AssignmentOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        AssignmentOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        AssignmentOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

//! Writes a checked program in the middle form. It refuses each construct it does not compile yet, so no program runs
//! with part of its source left out.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::module::BindingValueMetadata;
use mago_codex::metadata::module::ModuleKind;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::PROGRAM_ENTRY;
use mago_names::binding::Binding;
use mago_sharp_bridge::CheckedProgram;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::CompositeString;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseBody;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Hint;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Inheritance;
use mago_syntax::cst::Interface;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::NamedValue;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Sequence;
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

/// The name the constructor of a class goes by among its methods, which no method can have.
const CONSTRUCTOR: &[u8] = b"__construct";

/// The type a declaration writes: a value, or a class by its full name in lowercase.
#[derive(Debug, Clone)]
enum Written {
    Value(Type),
    Class(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Class,
    /// A struct's `==` compares its fields.
    Struct,
    /// An enum's cases are one object each, so its `==` compares the objects.
    Enum,
}

/// A class, a struct or an enum, which all compile to counted objects.
#[derive(Clone, Copy)]
struct Item<'program> {
    name: &'program LocalIdentifier<'program>,
    members: &'program Sequence<'program, ClassLikeMember<'program>>,
    inheritance: Option<&'program Inheritance<'program>>,
    kind: Kind,
    /// The type an enum's header gives its cases' values.
    backing: Option<&'program Hint<'program>>,
}

/// A class of the program, as one file declares it and every file reaches it.
#[derive(Debug)]
pub struct Declared {
    file: Vec<u8>,
    key: Vec<u8>,
    name: Vec<u8>,
    fields: Vec<(Vec<u8>, Written)>,
    methods: Vec<DeclaredMethod>,
    implements: Vec<Vec<u8>>,
    is_interface: bool,
    kind: Kind,
    /// An enum's cases, each with the value of a backed one.
    cases: Vec<(Vec<u8>, Option<i64>)>,
}

#[derive(Debug)]
struct DeclaredMethod {
    name: Vec<u8>,
    parameters: Vec<Written>,
    returns: Option<Written>,
    is_static: bool,
    /// Whether it is a constructor that takes a `Console`, which only the program's start can give.
    takes_console: bool,
}

/// Every class of the program, with the ids of its class and of its functions.
#[derive(Debug)]
pub struct Tables {
    classes: HashMap<Vec<u8>, ClassInfo>,
    layouts: Vec<mir::Class>,
    signatures: HashMap<(Vec<u8>, Vec<u8>), Signature>,
    interfaces: HashSet<Vec<u8>>,
    /// The interface methods, by interface and name, each with its slot in every class's table.
    slots: HashMap<(Vec<u8>, Vec<u8>), Slot>,
    /// The function that is each struct's `==`, for a struct whose fields all have one.
    equalities: HashMap<Vec<u8>, mir::FunctionId>,
    equality_functions: Vec<(mir::FunctionId, mir::Function)>,
    start: mir::Function,
}

#[derive(Debug)]
struct ClassInfo {
    id: mir::ClassId,
    kind: Kind,
    cases: HashMap<Vec<u8>, usize>,
    fields: HashMap<Vec<u8>, (usize, Type)>,
}

impl Tables {
    /// Numbers the classes of every file and their methods, in the order of their names.
    ///
    /// # Errors
    ///
    /// Returns a message when a declaration names a type that is no class of the program, or when [`PROGRAM`]
    /// declares no `main` method that takes nothing and gives an `int` or nothing.
    pub fn new(mut declared: Vec<Declared>) -> Result<Self, String> {
        declared.sort_by(|left, right| left.key.cmp(&right.key));
        let keys: Vec<Vec<u8>> = declared.iter().map(|class| class.key.clone()).collect();
        let kind = |written: &Written| match written {
            Written::Value(kind) => Ok(*kind),
            Written::Class(name) if keys.contains(name) => Ok(Type::Object),
            Written::Class(name) => Err(format!("The type `{}` is not compiled yet.", String::from_utf8_lossy(name))),
        };
        let (interfaces, declared): (Vec<Declared>, Vec<Declared>) =
            declared.into_iter().partition(|class| class.is_interface);
        let mut slots = HashMap::default();
        for interface in &interfaces {
            for method in &interface.methods {
                let parameters = method.parameters.iter().map(&kind).collect::<Result<Vec<_>, _>>()?;
                let returns = method.returns.as_ref().map(&kind).transpose()?;
                let slot = Slot { index: slots.len(), parameters, returns };
                slots.insert((interface.key.clone(), method.name.clone()), slot);
            }
        }
        let interfaces: HashSet<Vec<u8>> = interfaces.into_iter().map(|interface| interface.key).collect();
        let mut classes = HashMap::default();
        let mut layouts = Vec::new();
        let mut signatures = HashMap::default();
        let mut start = None;
        let mut next = 0;
        let mut structs = Vec::new();
        let enums: HashSet<Vec<u8>> =
            declared.iter().filter(|class| class.kind == Kind::Enum).map(|class| class.key.clone()).collect();
        for (index, mut class) in declared.into_iter().enumerate() {
            let id = mir::ClassId(index);
            if class.kind == Kind::Struct {
                structs.push((class.key.clone(), id, class.name.clone(), class.fields.clone()));
            }
            let mut named = HashMap::default();
            let mut fields = Vec::new();
            for (slot, (name, written)) in class.fields.iter().enumerate() {
                let kind = kind(written)?;
                named.insert(name.clone(), (slot, kind));
                fields.push(kind);
            }
            let cases = class.cases.iter().map(|(_, value)| value.iter().copied().collect()).collect();
            let mut layout = mir::Class { name: class.name.clone(), fields, methods: vec![None; slots.len()], cases };
            if let Some(base) = class.implements.iter().find(|base| !interfaces.contains(*base)) {
                return Err(format!(
                    "`{}` extends `{}`, and inheriting from a class is not compiled yet.",
                    String::from_utf8_lossy(&class.key),
                    String::from_utf8_lossy(base)
                ));
            }
            class.methods.sort_by(|left, right| left.name.cmp(&right.name));
            let mut constructor = None;
            let mut main = None;
            for method in class.methods {
                let parameters = method.parameters.iter().map(&kind).collect::<Result<Vec<_>, _>>()?;
                let returns = method.returns.as_ref().map(&kind).transpose()?;
                let function = mir::FunctionId(next);
                next += 1;
                if method.name == CONSTRUCTOR {
                    constructor = Some(function);
                }
                if class.file == PROGRAM.as_bytes()
                    && method.name == PROGRAM_ENTRY.as_bytes()
                    && parameters.is_empty()
                    && matches!(returns, None | Some(Type::Int))
                {
                    main = Some((function, returns, method.is_static));
                }
                let signature = Signature {
                    id: function,
                    parameters,
                    returns,
                    is_static: method.is_static,
                    takes_console: method.takes_console,
                };
                signatures.insert((class.key.clone(), method.name), signature);
            }
            if let (Some((main, returns, is_static)), Some(constructor)) = (main, constructor) {
                let receiver =
                    if is_static { Vec::new() } else { vec![mir::Expression::New(id, constructor, Vec::new())] };
                start = Some(start_of(mir::Expression::Call(main, receiver), returns));
            }
            for ((interface, name), slot) in &slots {
                if !class.implements.contains(interface) {
                    continue;
                }
                let Some(method) = signatures.get(&(class.key.clone(), name.clone())) else {
                    return Err(format!(
                        "`{}` declares no `{}`, and a default body is not compiled yet.",
                        String::from_utf8_lossy(&class.key),
                        String::from_utf8_lossy(name)
                    ));
                };
                layout.methods[slot.index] = Some(method.id);
            }
            layouts.push(layout);
            let cases = class.cases.into_iter().enumerate().map(|(index, (name, _))| (name, index)).collect();
            classes.insert(class.key, ClassInfo { id, kind: class.kind, cases, fields: named });
        }
        // A struct has an `==` once every struct it holds has one.
        let mut equalities: HashMap<Vec<u8>, mir::FunctionId> = HashMap::default();
        let mut equality_functions = Vec::new();
        let mut found = true;
        while found {
            found = false;
            for (key, class, name, fields) in &structs {
                if equalities.contains_key(key) {
                    continue;
                }
                let compared = fields
                    .iter()
                    .map(|(_, written)| match written {
                        Written::Value(kind) => Some((*kind, None)),
                        Written::Class(held) if enums.contains(held) => Some((Type::Object, None)),
                        Written::Class(held) => equalities.get(held).map(|function| (Type::Object, Some(*function))),
                    })
                    .collect::<Option<Vec<_>>>();
                let Some(compared) = compared else {
                    continue;
                };
                let function = mir::FunctionId(next);
                next += 1;
                equalities.insert(key.clone(), function);
                equality_functions.push((function, equality(*class, name, &compared)));
                found = true;
            }
        }
        let Some(start) = start else {
            return Err(format!(
                "{PROGRAM} declares no `main` method that takes nothing and gives an `int` or nothing."
            ));
        };

        Ok(Self { classes, layouts, signatures, interfaces, slots, equalities, equality_functions, start })
    }

    /// The program of the functions [`lower`] wrote for each file.
    #[must_use]
    pub fn program(&self, mut functions: Vec<(mir::FunctionId, mir::Function)>) -> mir::Program {
        functions.extend(self.equality_functions.iter().cloned());
        functions.sort_by_key(|(id, _)| id.0);
        let mut functions: Vec<mir::Function> = functions.into_iter().map(|(_, function)| function).collect();
        let main = mir::FunctionId(functions.len());
        functions.push(self.start.clone());

        mir::Program { classes: self.layouts.clone(), functions, main }
    }
}

/// The function that runs the call of `main`, and gives what `main` gives.
fn start_of(call: mir::Expression, returns: Option<Type>) -> mir::Function {
    let body = match returns {
        Some(_) => vec![mir::Statement::Return(Some(call))],
        None => vec![mir::Statement::Evaluate(call), mir::Statement::Return(None)],
    };

    mir::Function { name: b"start".to_vec(), parameters: 0, locals: Vec::new(), returns, body }
}

/// The `==` of the struct: each field equals the other's, by its own `==` where it is a struct.
fn equality(class: mir::ClassId, name: &[u8], fields: &[(Type, Option<mir::FunctionId>)]) -> mir::Function {
    let field =
        |local, index| mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(local))), class, index);
    let equal = fields
        .iter()
        .enumerate()
        .map(|(index, (kind, held))| match held {
            Some(function) => mir::Expression::Call(*function, vec![field(0, index), field(1, index)]),
            None => {
                mir::Expression::Binary(mir::Binary::Equal, *kind, Box::new(field(0, index)), Box::new(field(1, index)))
            }
        })
        .reduce(|left, right| mir::Expression::And(Box::new(left), Box::new(right)))
        .unwrap_or(mir::Expression::Bool(true));

    mir::Function {
        name: [name, b"::=="].concat(),
        parameters: 2,
        locals: vec![Type::Object; 2],
        returns: Some(Type::Bool),
        body: vec![mir::Statement::Return(Some(equal))],
    }
}

/// The classes `checked` declares.
///
/// # Errors
///
/// Returns the first declaration that is not compiled yet.
pub fn declare(checked: &CheckedProgram<'_>, codebase: &CodebaseMetadata) -> Result<Vec<Declared>, Unsupported> {
    let front = Front { checked, codebase };

    let statements = checked.program().statements.as_slice();
    let mut declared =
        front.classes(statements)?.into_iter().map(|class| front.declared(class)).collect::<Result<Vec<_>, _>>()?;
    for interface in interfaces_of(statements) {
        declared.push(front.declared_interface(interface)?);
    }

    Ok(declared)
}

/// The functions of the methods and constructors of the classes `checked` declares.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(
    checked: &CheckedProgram<'_>,
    codebase: &CodebaseMetadata,
    tables: &Tables,
) -> Result<Vec<(mir::FunctionId, mir::Function)>, Unsupported> {
    let front = Front { checked, codebase };
    let mut functions = Vec::new();
    for class in front.classes(checked.program().statements.as_slice())? {
        functions.push(front.constructor(tables, class)?);
        for method in methods_of(class) {
            functions.push(front.method(tables, class, method)?);
        }
    }

    Ok(functions)
}

struct Front<'program, 'check> {
    checked: &'check CheckedProgram<'program>,
    codebase: &'check CodebaseMetadata,
}

/// An interface method: its place in a class's table, and what it takes and gives.
#[derive(Debug)]
struct Slot {
    index: usize,
    parameters: Vec<Type>,
    returns: Option<Type>,
}

/// What a method takes and gives. A method that is not static also takes its object, first.
#[derive(Debug)]
struct Signature {
    id: mir::FunctionId,
    parameters: Vec<Type>,
    returns: Option<Type>,
    is_static: bool,
    takes_console: bool,
}

/// Where an assignment writes.
enum Target {
    Local(mir::Local),
    Field(mir::Expression, mir::ClassId, usize),
}

/// The locals of the function being written, and which of them each name in scope reads.
struct Body<'tables> {
    tables: &'tables Tables,
    /// The object a method or a constructor runs on, and the key of its class.
    this: Option<(mir::Local, Vec<u8>)>,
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

    fn classes(&self, statements: &'program [Statement<'program>]) -> Result<Vec<Item<'program>>, Unsupported> {
        let mut classes = Vec::new();
        for statement in statements {
            match statement {
                Statement::Namespace(namespace) => classes.extend(self.classes(namespace.statements().as_slice())?),
                Statement::Class(class) if class.type_parameters.is_none() => classes.push(Item {
                    name: &class.name,
                    members: &class.members,
                    inheritance: class.inheritance.as_ref(),
                    kind: Kind::Class,
                    backing: None,
                }),
                Statement::Enum(r#enum)
                    if r#enum.type_parameters.is_none() && r#enum.r#enum.value.eq_ignore_ascii_case(b"enum") =>
                {
                    classes.push(Item {
                        name: &r#enum.name,
                        members: &r#enum.members,
                        inheritance: r#enum.inheritance.as_ref(),
                        kind: Kind::Enum,
                        backing: r#enum.backing_type_hint.as_ref().map(|backing| &backing.hint),
                    });
                }
                Statement::Struct(r#struct)
                    if r#struct.type_parameters.is_none() && r#struct.backing_type_hint.is_none() =>
                {
                    classes.push(Item {
                        name: &r#struct.name,
                        members: &r#struct.members,
                        inheritance: r#struct.inheritance.as_ref(),
                        kind: Kind::Struct,
                        backing: None,
                    });
                }
                Statement::Interface(interface) if interface.extends.is_none() && interface.inheritance.is_none() => {}
                Statement::Use(_) | Statement::Module(_) => {}
                _ => return self.refuse(statement, "This declaration"),
            }
        }

        Ok(classes)
    }

    fn declared_interface(&self, interface: &Interface<'_>) -> Result<Declared, Unsupported> {
        let mut methods = Vec::new();
        for member in &interface.members {
            let ClassLikeMember::Method(method) = member else {
                return self.refuse(member, "An interface member that is not a method");
            };
            if !matches!(method.body, MethodBody::Abstract(_)) {
                return self.refuse(member, "An interface method with a body");
            }
            methods.push(self.declared_method(method)?);
        }

        Ok(Declared {
            file: self.checked.file().name.to_vec(),
            key: self.checked.names().get(&interface.name).to_ascii_lowercase(),
            name: interface.name.value.to_vec(),
            fields: Vec::new(),
            methods,
            implements: Vec::new(),
            is_interface: true,
            kind: Kind::Class,
            cases: Vec::new(),
        })
    }

    fn declared_method(&self, method: &Method<'_>) -> Result<DeclaredMethod, Unsupported> {
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter(parameter))
            .collect::<Result<Vec<_>, _>>()?;
        let returns = match &method.return_type_hint {
            Some(hint) if matches!(hint.hint, Hint::Void(_)) => None,
            Some(hint) => Some(self.written(&hint.hint)?),
            None => return self.refuse(method, "A method with no return type"),
        };

        Ok(DeclaredMethod {
            name: method.name.value.to_vec(),
            parameters,
            returns,
            is_static: method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Static(_))),
            takes_console: false,
        })
    }

    fn key(&self, class: Item<'_>) -> Vec<u8> {
        self.checked.names().get(class.name).to_ascii_lowercase()
    }

    /// The key of the class the checker found `expression` to be an object of, or of the enum it found it a case of.
    fn class_of(&self, expression: &Expression<'_>) -> Option<Vec<u8>> {
        let found = self.checked.types().expression_type(expression);
        if let Some(object) = found.get_single_named_object() {
            return Some(object.name.as_bytes().to_ascii_lowercase());
        }
        let cases = found.get_enum_cases();
        let (name, _) = *cases.first()?;

        (cases.len() == found.types.len() && cases.iter().all(|(other, _)| *other == name))
            .then(|| name.as_bytes().to_ascii_lowercase())
    }

    /// The case `access` names, when it names one.
    fn case(&self, body: &Body<'_>, access: &PropertyAccess<'_>) -> Option<mir::Expression> {
        let (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(case)) =
            (access.object, &access.property)
        else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return None;
        }
        let class = body.tables.classes.get(&self.checked.names().get(&name.name).to_ascii_lowercase())?;

        class.cases.get(case.value).map(|index| mir::Expression::Case(class.id, *index))
    }

    fn declared(&self, class: Item<'program>) -> Result<Declared, Unsupported> {
        let mut fields = Vec::new();
        let mut methods = Vec::new();
        let mut cases = Vec::new();
        match class.backing {
            Some(Hint::Integer(_)) => fields.push((b"value".to_vec(), Written::Value(Type::Int))),
            Some(hint) => return self.refuse(hint, "An enum backed by other than `int`"),
            None => {}
        }
        let mut constructor = DeclaredMethod {
            name: CONSTRUCTOR.to_vec(),
            parameters: Vec::new(),
            returns: None,
            is_static: false,
            takes_console: false,
        };
        for member in class.members {
            match member {
                ClassLikeMember::Property(property) => {
                    let (name, hint, _) = self.property(property)?;
                    fields.push((name, self.written(hint)?));
                }
                ClassLikeMember::Method(method) if method.name.value == class.name.value => {
                    for parameter in &method.parameter_list.parameters {
                        if self.is_console(parameter) {
                            constructor.takes_console = true;
                            continue;
                        }
                        let written = self.parameter(parameter)?;
                        if !parameter.modifiers.is_empty() || parameter.hooks.is_some() {
                            fields.push((variable_name(parameter.variable.name), written.clone()));
                        }
                        constructor.parameters.push(written);
                    }
                }
                ClassLikeMember::Method(method) => methods.push(self.declared_method(method)?),
                ClassLikeMember::EnumCase(case) => cases.push(self.case_declared(case)?),
                _ => return self.refuse(member, "A member that is not a field, a case or a method"),
            }
        }
        methods.push(constructor);

        Ok(Declared {
            file: self.checked.file().name.to_vec(),
            key: self.key(class),
            name: class.name.value.to_vec(),
            fields,
            methods,
            // PHP# writes a base class and interfaces in one list, after `:`.
            implements: class
                .inheritance
                .into_iter()
                .flat_map(|inheritance| inheritance.names())
                .map(|name| self.checked.names().get(&name).to_ascii_lowercase())
                .collect(),
            is_interface: false,
            kind: class.kind,
            cases,
        })
    }

    fn case_declared(&self, case: &EnumCase<'_>) -> Result<(Vec<u8>, Option<i64>), Unsupported> {
        if !matches!(case.body, EnumCaseBody::Terminator(_)) || !case.modifiers.is_empty() {
            return self.refuse(case, "A case of a machine");
        }
        match &case.item {
            EnumCaseItem::Unit(item) => Ok((item.name.value.to_vec(), None)),
            EnumCaseItem::Backed(item) => {
                let (negated, value) = match item.value {
                    Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Negation(_)) => {
                        (true, unary.operand)
                    }
                    value => (false, value),
                };
                let value = match value {
                    Expression::Literal(Literal::Integer(integer)) => {
                        integer.value.and_then(|value| i64::try_from(value).ok())
                    }
                    _ => None,
                };
                match value {
                    Some(value) => Ok((item.name.value.to_vec(), Some(if negated { -value } else { value }))),
                    None => self.refuse(case, "A case whose value is no `int` literal"),
                }
            }
            EnumCaseItem::Data(_) => self.refuse(case, "A case that carries data"),
        }
    }

    /// The name, type and first value of a property that is one slot of its object: a field, or an auto-property.
    fn property<'member>(
        &self,
        property: &'member Property<'program>,
    ) -> Result<(Vec<u8>, &'member Hint<'program>, Option<&'program Expression<'program>>), Unsupported> {
        let (modifiers, hint, item, initial) = match property {
            Property::Plain(plain) => {
                let mut items = plain.items.iter();
                let (Some(item), None) = (items.next(), items.next()) else {
                    return self.refuse(property, "A declaration of several fields");
                };

                (&plain.modifiers, &plain.hint, item, None)
            }
            Property::Hooked(hooked)
                if hooked.behaviors.is_none()
                    && hooked.hook_list.hooks.iter().all(|hook| matches!(hook.body, PropertyHookBody::Abstract(_))) =>
            {
                let initial = hooked.initial_value.as_ref().map(|initial| initial.value);

                (&hooked.modifiers, &hooked.hint, &hooked.item, initial)
            }
            _ => return self.refuse(property, "A property that runs code"),
        };
        if modifiers.iter().any(|modifier| matches!(modifier, Modifier::Static(_))) {
            return self.refuse(property, "A static field");
        }
        let Some(hint) = hint else {
            return self.refuse(property, "A field with no type");
        };
        let (variable, value) = match item {
            PropertyItem::Abstract(item) => (&item.variable, initial),
            PropertyItem::Concrete(item) => (&item.variable, Some(item.value)),
        };

        Ok((variable_name(variable.name), hint, value))
    }

    fn parameter(&self, parameter: &FunctionLikeParameter<'_>) -> Result<Written, Unsupported> {
        if parameter.default_value.is_some() || parameter.ellipsis.is_some() || parameter.behaviors.is_some() {
            return self.refuse(parameter, "A parameter with a default value, a behavior or `...`");
        }
        match &parameter.hint {
            Some(hint) => self.written(hint),
            None => self.refuse(parameter, "A parameter with no type"),
        }
    }

    fn is_console(&self, parameter: &FunctionLikeParameter<'_>) -> bool {
        matches!(&parameter.hint, Some(Hint::Identifier(name))
            if self.checked.names().get(name).eq_ignore_ascii_case(CONSOLE.as_bytes()))
    }

    fn written(&self, hint: &Hint<'_>) -> Result<Written, Unsupported> {
        Ok(match hint {
            Hint::Integer(_) => Written::Value(Type::Int),
            Hint::Float(_) => Written::Value(Type::Float),
            Hint::Bool(_) => Written::Value(Type::Bool),
            Hint::Identifier(name) => Written::Class(self.checked.names().get(name).to_ascii_lowercase()),
            _ => return self.refuse(hint, "A type other than `int`, `float`, `bool` and a class"),
        })
    }

    fn value_type(&self, body: &Body<'_>, hint: &Hint<'_>) -> Result<Type, Unsupported> {
        match self.written(hint)? {
            Written::Value(kind) => Ok(kind),
            Written::Class(name)
                if body.tables.classes.contains_key(&name) || body.tables.interfaces.contains(&name) =>
            {
                Ok(Type::Object)
            }
            Written::Class(_) => self.refuse(hint, "A type that is no class of the program"),
        }
    }

    /// A class's constructor, which gives its fields their first values and then runs the body it declares.
    fn constructor(
        &self,
        tables: &Tables,
        class: Item<'program>,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let key = self.key(class);
        let declared = class.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value == class.name.value => Some(method),
            _ => None,
        });
        let parameters = declared.map(|method| &method.parameter_list.parameters);
        let (mut body, signature) = self.start(tables, class, CONSTRUCTOR, &key)?;
        let mut kinds = signature.parameters.iter();
        let mut promoted = Vec::new();
        for parameter in parameters.into_iter().flatten() {
            if self.is_console(parameter) {
                continue;
            }
            let Some(kind) = kinds.next() else {
                return self.refuse(parameter, "This parameter");
            };
            let name = variable_name(parameter.variable.name);
            let local = body.declare(&name, *kind);
            if !parameter.modifiers.is_empty() || parameter.hooks.is_some() {
                promoted.push((parameter, name, local));
            }
        }
        let parameter_count = body.locals.len();
        let mut statements = Vec::new();
        for member in class.members {
            if let ClassLikeMember::Property(property) = member {
                let (name, _, value) = self.property(property)?;
                if let Some(value) = value {
                    let (object, id, index, kind) = self.field_of_this(&body, &name, property)?;
                    let value = self.expression_as(&mut body, value, Some(kind))?;
                    statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                        Box::new(object),
                        id,
                        index,
                        Box::new(value),
                    )));
                }
            }
        }
        for (parameter, name, local) in promoted {
            let (object, id, index, _) = self.field_of_this(&body, &name, parameter)?;
            statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                Box::new(object),
                id,
                index,
                Box::new(mir::Expression::Local(local)),
            )));
        }
        if let Some(method) = declared {
            let MethodBody::Concrete(block) = &method.body else {
                return self.refuse(method, "A constructor with no body");
            };
            statements.append(&mut self.statements(&mut body, block.statements.as_slice())?);
        }
        let name = [class.name.value, b"::", CONSTRUCTOR].concat();

        Ok((
            signature.id,
            mir::Function { name, parameters: parameter_count, locals: body.locals, returns: None, body: statements },
        ))
    }

    /// The body of one of the class's functions, holding its object when it has one, and what it takes and gives.
    fn start<'tables>(
        &self,
        tables: &'tables Tables,
        class: Item<'_>,
        name: &[u8],
        key: &[u8],
    ) -> Result<(Body<'tables>, &'tables Signature), Unsupported> {
        let Some(signature) = tables.signatures.get(&(key.to_vec(), name.to_vec())) else {
            return self.refuse(class.name, "This method");
        };
        let mut body = Body {
            tables,
            this: None,
            locals: Vec::new(),
            scopes: vec![HashMap::default()],
            returns: signature.returns,
        };
        if !signature.is_static {
            body.this = Some((body.temporary(Type::Object), key.to_vec()));
        }

        Ok((body, signature))
    }

    fn method(
        &self,
        tables: &Tables,
        class: Item<'_>,
        method: &Method<'_>,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let key = self.key(class);
        let (mut body, signature) = self.start(tables, class, method.name.value, &key)?;
        for (parameter, kind) in method.parameter_list.parameters.iter().zip(&signature.parameters) {
            body.declare(&variable_name(parameter.variable.name), *kind);
        }
        let parameters = body.locals.len();
        let statements = match &method.body {
            MethodBody::Concrete(block) => self.statements(&mut body, block.statements.as_slice())?,
            MethodBody::Expression(arrow) if signature.returns.is_some() => {
                let value = self.expression_as(&mut body, arrow.expression, signature.returns)?;
                vec![mir::Statement::Return(Some(value))]
            }
            MethodBody::Expression(arrow) => vec![self.effect(&mut body, arrow.expression)?],
            MethodBody::Abstract(_) => return self.refuse(method, "A method with no body"),
        };
        let name = [class.name.value, b"::", method.name.value].concat();

        Ok((
            signature.id,
            mir::Function { name, parameters, locals: body.locals, returns: signature.returns, body: statements },
        ))
    }

    fn field_of_this(
        &self,
        body: &Body<'_>,
        name: &[u8],
        node: &impl HasSpan,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Type), Unsupported> {
        let found = body.this.as_ref().and_then(|(local, key)| {
            let class = body.tables.classes.get(key)?;
            let (index, kind) = class.fields.get(name)?;

            Some((mir::Expression::Local(*local), class.id, *index, *kind))
        });
        match found {
            Some(found) => Ok(found),
            None => self.refuse(node, "A member that is no field"),
        }
    }

    /// The object, class, index and type of the field `access` reads or writes.
    fn field(
        &self,
        body: &mut Body<'_>,
        access: &PropertyAccess<'_>,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Type), Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return self.refuse(access.object, "A computed member name");
        };
        let found = self.class_of(access.object);
        let tables = body.tables;
        let class = found.and_then(|key| tables.classes.get(&key));
        let Some((class, (index, kind))) =
            class.and_then(|class| class.fields.get(name.value).map(|field| (class, *field)))
        else {
            return self.refuse(access.object, "A member that is no field of a class of the program");
        };
        let object = self.expression(body, access.object)?;

        Ok((object, class.id, index, kind))
    }

    fn is_enum(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let class = self.class_of(expression).and_then(|key| body.tables.classes.get(&key));

        class.is_some_and(|class| class.kind == Kind::Enum)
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
        } else if self.class_of(expression).is_some() {
            Ok(Type::Object)
        } else {
            self.refuse(expression, "A value that is no `int`, `float`, `bool` or object")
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
            Some(hint) => self.value_type(body, hint)?,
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

        // A step whose value nothing reads writes a field as it writes a local.
        let step = match expression.unparenthesized() {
            Expression::UnaryPostfix(unary) => Some(match unary.operator {
                UnaryPostfixOperator::PostIncrement(_) => (unary.operand, mir::Binary::Add),
                UnaryPostfixOperator::PostDecrement(_) => (unary.operand, mir::Binary::Subtract),
            }),
            _ => None,
        };
        let written = match step {
            Some((operand, operator)) => self.step(body, operand, operator)?,
            None => self.expression(body, expression)?,
        };

        Ok(mir::Statement::Evaluate(written))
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
            Expression::ConstantAccess(name) => match self.checked.names().binding(&name.name) {
                Some(Binding::Local(_)) => match body.local(name.name.value()) {
                    Some(local) => mir::Expression::Local(local),
                    None => return self.refuse(expression, "A name that is no local"),
                },
                Some(Binding::This) => match &body.this {
                    Some((local, _)) => mir::Expression::Local(*local),
                    None => return self.refuse(expression, "This `this`"),
                },
                _ => return self.refuse(expression, "A name that is no local"),
            },
            Expression::Access(Access::Property(access)) => match self.case(body, access) {
                Some(case) => case,
                None => {
                    let (object, class, index, _) = self.field(body, access)?;
                    mir::Expression::Field(Box::new(object), class, index)
                }
            },
            Expression::Instantiation(instantiation) => {
                if instantiation.type_arguments.is_some() || instantiation.constructor.is_some() {
                    return self.refuse(expression, "A `new` with type arguments or a name");
                }
                let key = self.class_of(expression);
                let tables = body.tables;
                let found = key.and_then(|key| {
                    let class = tables.classes.get(&key)?;
                    let constructor = tables.signatures.get(&(key, CONSTRUCTOR.to_vec()))?;

                    Some((class.id, constructor))
                });
                let Some((class, constructor)) = found else {
                    return self.refuse(expression, "A `new` of other than a class of the program");
                };
                if constructor.takes_console {
                    return self.refuse(expression, "A `new` of a class that takes a `Console`");
                }
                let values = match &instantiation.argument_list {
                    Some(arguments) => self.arguments(body, expression, arguments, &constructor.parameters)?,
                    None if constructor.parameters.is_empty() => Vec::new(),
                    None => return self.refuse(expression, "A call that leaves arguments out"),
                };
                let new = mir::Expression::New(class, constructor.id, values);
                match &instantiation.initializer {
                    Some(initializer) => self.initialize(body, expression, new, initializer.values.iter())?,
                    None => new,
                }
            }
            Expression::With(with) => {
                let tables = body.tables;
                let Some(class) = self.class_of(with.object).and_then(|key| tables.classes.get(&key)) else {
                    return self.refuse(expression, "A `with` of other than a class or a struct of the program");
                };
                let copy = mir::Expression::Copy(class.id, Box::new(self.expression(body, with.object)?));
                self.initialize(body, expression, copy, with.initializer.values.iter())?
            }
            Expression::Binary(binary) => {
                let lhs = self.expression(body, binary.lhs)?;
                let rhs = self.expression(body, binary.rhs)?;
                match binary.operator {
                    BinaryOperator::And(_) => mir::Expression::And(Box::new(lhs), Box::new(rhs)),
                    BinaryOperator::Or(_) => mir::Expression::Or(Box::new(lhs), Box::new(rhs)),
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if self.type_of(binary.lhs)? == Type::Object && !self.is_enum(body, binary.lhs) =>
                    {
                        let key = self.class_of(binary.lhs);
                        let function = key
                            .as_ref()
                            .filter(|key| self.class_of(binary.rhs).as_ref() == Some(*key))
                            .and_then(|key| body.tables.equalities.get(key));
                        let Some(function) = function else {
                            return self.refuse(expression, "An `==` of other than two values of one struct");
                        };
                        let equal = mir::Expression::Call(*function, vec![lhs, rhs]);
                        match operator {
                            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                            _ => equal,
                        }
                    }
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
                let operator = operator_of_assignment(&assignment.operator);
                if operator.is_none() && !assignment.operator.is_assign() {
                    return self.refuse(expression, "This assignment");
                }
                let (target, kind, read) = self.target(body, assignment.lhs)?;
                let value = match operator {
                    None => self.expression_as(body, assignment.rhs, Some(kind))?,
                    Some(operator) => {
                        let rhs = self.expression(body, assignment.rhs)?;
                        let sides = (kind, self.type_of(assignment.rhs)?);
                        self.binary(expression, operator, sides, read, rhs)?
                    }
                };
                write(target, value)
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

    /// `object`, once each value is written to the field it names.
    fn initialize<'value>(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: mir::Expression,
        values: impl Iterator<Item = &'value NamedValue<'value>>,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let Some(class) = self.class_of(expression).and_then(|key| tables.classes.get(&key)) else {
            return self.refuse(expression, "An initializer of other than a class or a struct of the program");
        };
        let mut written = Vec::new();
        for value in values {
            let Some((index, kind)) = class.fields.get(value.name.value).copied() else {
                return self.refuse(expression, "An initializer of a member that is no field");
            };
            written.push((index, self.expression_as(body, value.value, Some(kind))?));
        }

        Ok(mir::Expression::Initialize(Box::new(object), class.id, written))
    }

    /// Where an assignment to `target` writes, its type, and what reads the value it holds before the write.
    fn target(
        &self,
        body: &mut Body<'_>,
        target: &Expression<'_>,
    ) -> Result<(Target, Type, mir::Expression), Unsupported> {
        match target.unparenthesized() {
            Expression::ConstantAccess(name) => match body.local(name.name.value()) {
                Some(local) => Ok((Target::Local(local), body.locals[local.0], mir::Expression::Local(local))),
                None => self.refuse(target, "A write of other than a local or a field"),
            },
            Expression::Access(Access::Property(access)) => {
                let (object, class, index, kind) = self.field(body, access)?;
                // A write that reads the field first works out the object once, and keeps it in a local of its own.
                let kept = body.temporary(Type::Object);
                let read = mir::Expression::Field(Box::new(mir::Expression::Local(kept)), class, index);
                let object = mir::Expression::Assign(kept, Box::new(object));

                Ok((Target::Field(object, class, index), kind, read))
            }
            _ => self.refuse(target, "A write of other than a local or a field"),
        }
    }

    /// Adds or takes one from `target`, and gives its new value.
    fn step(
        &self,
        body: &mut Body<'_>,
        target: &Expression<'_>,
        operator: mir::Binary,
    ) -> Result<mir::Expression, Unsupported> {
        let (written, kind, read) = self.target(body, target)?;
        let one = match kind {
            Type::Int => mir::Expression::Int(1),
            Type::Float => mir::Expression::Float(1.0),
            Type::Bool | Type::Object => return self.refuse(target, "A step of other than a number"),
        };

        Ok(write(written, mir::Expression::Binary(operator, kind, Box::new(read), Box::new(one))))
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
            Type::Object => matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual),
        };
        if !compiled {
            return self.refuse(expression, "This operator on these values");
        }

        Ok(mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)))
    }

    /// A call of a method, on an object, on `this` or on a class's name.
    fn call(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let (object, name, arguments) = match expression {
            Expression::Call(Call::Method(call)) => (Some(call.object), &call.method, &call.argument_list),
            Expression::Call(Call::StaticMethod(call)) => (None, &call.method, &call.argument_list),
            _ => return self.refuse(expression, "This call"),
        };
        let ClassLikeMemberSelector::Identifier(name) = name else {
            return self.refuse(expression, "A call of a computed name");
        };
        let tables = body.tables;
        let key = self
            .checked
            .types()
            .call_target(expression)
            .map(|target| (target.class.as_bytes().to_ascii_lowercase(), name.value.to_vec()));
        if let Some(slot) = key.as_ref().and_then(|key| tables.slots.get(key)) {
            let Some(object) = object else {
                return self.refuse(expression, "A call of a method with no object");
            };
            let mut values = vec![self.expression(body, object)?];
            values.append(&mut self.arguments(body, expression, arguments, &slot.parameters)?);

            return Ok(mir::Expression::Invoke(slot.index, slot.returns, values));
        }
        let signature = key.and_then(|key| tables.signatures.get(&key));
        let Some(signature) = signature else {
            return self.refuse(expression, "A call of a method that is not the program's");
        };
        let names_a_class = |object: &Expression<'_>| {
            matches!(object, Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name), Some(Binding::Class)))
        };
        let names_this = |object: &Expression<'_>| {
            matches!(object, Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name), Some(Binding::This)))
        };
        let mut values = Vec::new();
        match object {
            Some(object) if !signature.is_static => values.push(self.expression(body, object)?),
            Some(object) if !names_this(object) && !names_a_class(object) => {
                return self.refuse(expression, "A call of a static method on an object");
            }
            None if !signature.is_static => {
                return self.refuse(expression, "A call of a method with no object");
            }
            _ => {}
        }
        values.append(&mut self.arguments(body, expression, arguments, &signature.parameters)?);

        Ok(mir::Expression::Call(signature.id, values))
    }

    fn arguments(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
        parameters: &[Type],
    ) -> Result<Vec<mir::Expression>, Unsupported> {
        let mut values = Vec::with_capacity(parameters.len());
        for (argument, kind) in arguments.arguments.iter().zip(parameters) {
            let Argument::Positional(argument) = argument else {
                return self.refuse(expression, "A named argument");
            };
            values.push(self.expression_as(body, argument.value, Some(*kind))?);
        }
        if values.len() != parameters.len() {
            return self.refuse(expression, "A call that leaves arguments out");
        }

        Ok(values)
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

fn interfaces_of<'program>(statements: &'program [Statement<'program>]) -> Vec<&'program Interface<'program>> {
    let mut interfaces = Vec::new();
    for statement in statements {
        match statement {
            Statement::Namespace(namespace) => interfaces.extend(interfaces_of(namespace.statements().as_slice())),
            Statement::Interface(interface) => interfaces.push(interface),
            _ => {}
        }
    }

    interfaces
}

fn methods_of(class: Item<'_>) -> impl Iterator<Item = &Method<'_>> {
    class.members.iter().filter_map(move |member| match member {
        ClassLikeMember::Method(method) if method.name.value != class.name.value => Some(method),
        _ => None,
    })
}

fn variable_name(name: &[u8]) -> Vec<u8> {
    name.strip_prefix(b"$").unwrap_or(name).to_vec()
}

/// The write of `value` to `target`, which gives the value.
fn write(target: Target, value: mir::Expression) -> mir::Expression {
    match target {
        Target::Local(local) => mir::Expression::Assign(local, Box::new(value)),
        Target::Field(object, class, index) => {
            mir::Expression::SetField(Box::new(object), class, index, Box::new(value))
        }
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

//! The front for a package's `.php`.
//!
//! It writes a method, the methods it calls and the classes it uses in the middle form, and trusts only the types PHP
//! enforces, which are the declared ones and those of what is worked out from them. Every other value is one of any type,
//! which PHP's own check guards where a type is declared.

use std::rc::Rc;

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Construct;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::ForeachTarget;
use mago_syntax::cst::FunctionCall;
use mago_syntax::cst::Hint;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;
use mago_syntax::parser::parse_file_content;

use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

/// The classes and functions of the static method `method` of the class `class` of the PHP files, each a name and its
/// source.
///
/// Each method it calls is one too. The method is the first function, at `first`, and the others follow it.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(
    sources: &[(&str, &[u8])],
    class: &[u8],
    method: &[u8],
    first: usize,
) -> Result<(Vec<mir::Class>, Vec<mir::Function>), Unsupported> {
    let arena = LocalArena::new();
    let mut classes = Vec::new();
    for (file, source) in sources {
        let program = parse_file_content(&arena, FileId::new(file.as_bytes()), source);
        if program.has_errors() {
            return Err(Unsupported { file: (*file).to_owned(), offset: 0, construct: "A file that does not parse" });
        }
        let written: Vec<u8> = source.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
        let strict = written.windows(14).any(|window| window == b"strict_types=1");
        find(program.statements.as_slice(), file, if strict { STRICT } else { 0 }, &mut classes);
    }

    let mut front =
        Front { file: "", class: 0, classes, used: Vec::new(), called: Vec::new(), first, slots: Vec::new() };
    let Some(class) = front.class_named(class) else {
        return Err(Unsupported { file: String::new(), offset: 0, construct: "A class that no file declares" });
    };
    front.called.push((class, method.to_vec()));
    let mut functions = Vec::new();
    let tables = loop {
        while let Some((class, name)) = front.called.get(functions.len()).cloned() {
            functions.push(front.function(class, &name)?);
        }
        // Each class that has objects fills the slots of the interfaces it implements, which may use more of both.
        let tables = front.fill_tables()?;
        if functions.len() == front.called.len() && tables.len() == front.used.len() {
            break tables;
        }
    };
    let classes = front
        .used
        .iter()
        .zip(tables)
        .map(|(used, methods)| {
            let fields: Vec<Type> = used.properties.iter().map(|property| property.kind.0).collect();
            // A property that holds an object, or an array of any, may reach the object that has it.
            let cyclic = fields.iter().any(|kind| matches!(kind, Type::Object | Type::Array));
            let name = front.classes[used.declared].name.to_vec();

            mir::Class { name, fields, methods, cases: Vec::new(), exception: None, cyclic }
        })
        .collect();

    Ok((classes, functions))
}

/// A class or an interface of the files.
#[derive(Clone)]
struct Declared<'program> {
    file: &'program str,
    /// `STRICT` when the file declares `strict_types`, and nothing otherwise.
    strict: u64,
    name: &'program [u8],
    members: &'program [ClassLikeMember<'program>],
    /// The interfaces it implements, or that an interface extends.
    implements: Vec<&'program [u8]>,
    /// The class's node, none for an interface.
    class: Option<&'program Class<'program>>,
}

fn find<'program>(
    statements: &'program [Statement<'program>],
    file: &'program str,
    strict: u64,
    found: &mut Vec<Declared<'program>>,
) {
    for statement in statements {
        match statement {
            Statement::Namespace(namespace) => find(namespace.statements().as_slice(), file, strict, found),
            Statement::Class(node) => {
                let implements = node.implements.iter().flat_map(|list| list.types.iter()).map(|name| name.value());
                found.push(Declared {
                    file,
                    strict,
                    name: node.name.value,
                    members: node.members.as_slice(),
                    implements: implements.collect(),
                    class: Some(node),
                });
            }
            Statement::Interface(node) => {
                let extends = node.extends.iter().flat_map(|list| list.types.iter()).map(|name| name.value());
                found.push(Declared {
                    file,
                    strict,
                    name: node.name.value,
                    members: node.members.as_slice(),
                    implements: extends.collect(),
                    class: None,
                });
            }
            _ => {}
        }
    }
}

/// The bits of a mask of sharp/runtime's `sharp_mixed_check`.
const NULL: u64 = 1;
const BOOL: u64 = 2;
const INT: u64 = 4;
const FLOAT: u64 = 8;
const STRING: u64 = 16;
const ARRAY: u64 = 32;
const OBJECT: u64 = 64;
const STRICT: u64 = 128;

/// The types a declared type takes, none for one that takes any.
fn mask(hint: &Hint<'_>) -> Option<u64> {
    Some(match hint {
        Hint::Parenthesized(inner) => mask(inner.hint)?,
        Hint::Nullable(inner) => NULL | mask(inner.hint)?,
        Hint::Union(union) => mask(union.left)? | mask(union.right)?,
        Hint::Null(_) => NULL,
        Hint::True(_) | Hint::False(_) | Hint::Bool(_) => BOOL,
        Hint::Integer(_) => INT,
        Hint::Float(_) => FLOAT,
        Hint::String(_) => STRING,
        Hint::Array(_) => ARRAY,
        Hint::Iterable(_) => ARRAY | OBJECT,
        Hint::Callable(_) => STRING | ARRAY | OBJECT,
        Hint::Object(_) | Hint::Identifier(_) | Hint::Self_(_) | Hint::Static(_) | Hint::Intersection(_) => OBJECT,
        _ => return None,
    })
}

/// Whether a declared type is held as a value of any type, which is checked where it is declared.
fn is_checked(hint: &Hint<'_>) -> bool {
    matches!(
        hint,
        Hint::Parenthesized(_)
            | Hint::Nullable(_)
            | Hint::Union(_)
            | Hint::Null(_)
            | Hint::True(_)
            | Hint::False(_)
            | Hint::Iterable(_)
            | Hint::Callable(_)
            | Hint::Object(_)
            | Hint::Intersection(_)
    )
}

/// A value's type, and for an object the class it is, which is one of `Front::classes`.
type Kind = (Type, Option<usize>);

struct Field<'program> {
    /// Without its `$`.
    name: &'program [u8],
    kind: Kind,
    default: Option<&'program Expression<'program>>,
    public: bool,
    /// The check a write runs, for a property held as a value of any type.
    check: Option<u64>,
}

/// A class the functions make or read, by its place in the middle form.
struct Used<'program> {
    declared: usize,
    properties: Vec<Rc<Field<'program>>>,
}

const CONSTRUCTOR: &[u8] = b"__construct";

struct Front<'program> {
    /// The file and the class of the function being written.
    file: &'program str,
    class: usize,
    classes: Vec<Declared<'program>>,
    used: Vec<Used<'program>>,
    /// The classes and methods the functions call, in the order their ids are taken.
    called: Vec<(usize, Vec<u8>)>,
    first: usize,
    /// The interface methods the functions call, in the order their slots are taken.
    slots: Vec<(usize, Vec<u8>)>,
}

/// The locals of the function being written.
#[derive(Default)]
struct Body {
    locals: Vec<Type>,
    /// The class of each local that holds an object.
    classes: Vec<Option<usize>>,
    names: HashMap<Vec<u8>, mir::Local>,
    /// The variables every path to here has set. PHP reads one that is not set as null, which is not compiled.
    set: HashSet<Vec<u8>>,
    returns: Option<Kind>,
    /// The check the function's result runs, when it is held as a value of any type.
    checked: Option<u64>,
    /// The properties a constructor has not set yet, which PHP throws for reading.
    unset: HashSet<usize>,
}

impl Body {
    fn temporary(&mut self, kind: Kind) -> mir::Local {
        self.locals.push(kind.0);
        self.classes.push(kind.1);

        mir::Local(self.locals.len() - 1)
    }
}

type Value = (mir::Expression, Type);

fn checked(mask: Option<u64>, value: mir::Expression) -> mir::Expression {
    match mask {
        Some(mask) => mir::Expression::Checked(mask, Box::new(value)),
        None => value,
    }
}

/// A value of the type as one of any type.
fn boxed(kind: Type, value: mir::Expression) -> mir::Expression {
    if kind == Type::Mixed { value } else { mir::Expression::Boxed(kind, Box::new(value)) }
}

/// The bits of `sharp_is_type` for PHP's `is_*` function of the name.
fn type_test(name: &[u8]) -> Option<i64> {
    Some(match name {
        b"is_null" => 1,
        b"is_bool" => 2,
        b"is_int" | b"is_integer" | b"is_long" => 4,
        b"is_float" | b"is_double" => 8,
        b"is_string" => 16,
        b"is_array" => 32,
        b"is_object" => 64,
        b"is_scalar" => 2 | 4 | 8 | 16,
        _ => return None,
    })
}

/// The function of sharp/runtime that PHP's function of the name is, when called with `count` arguments.
fn builtin(name: &[u8], count: usize) -> Option<(&'static str, &'static [Type], Type)> {
    use Type::Array;
    use Type::Bool;
    use Type::Int;
    use Type::Mixed;
    use Type::Text;

    let found: (&'static str, &'static [Type], Type) = match (name, count) {
        (b"is_numeric", 1) => ("sharp_is_numeric", &[Mixed], Bool),
        (b"strtolower", 1) => ("sharp_strtolower", &[Text], Text),
        (b"strtoupper", 1) => ("sharp_strtoupper", &[Text], Text),
        (b"ucfirst", 1) => ("sharp_ucfirst", &[Text], Text),
        (b"trim", 1) => ("sharp_trim", &[Text], Text),
        (b"ltrim", 1) => ("sharp_ltrim", &[Text], Text),
        (b"rtrim", 1) => ("sharp_rtrim", &[Text], Text),
        (b"trim", 2) => ("sharp_trim_of", &[Text, Text], Text),
        (b"ltrim", 2) => ("sharp_ltrim_of", &[Text, Text], Text),
        (b"rtrim", 2) => ("sharp_rtrim_of", &[Text, Text], Text),
        (b"str_contains", 2) => ("sharp_str_contains", &[Text, Text], Bool),
        (b"str_starts_with", 2) => ("sharp_str_starts_with", &[Text, Text], Bool),
        (b"str_ends_with", 2) => ("sharp_str_ends_with", &[Text, Text], Bool),
        (b"str_repeat", 2) => ("sharp_str_repeat", &[Text, Int], Text),
        (b"substr", 2) => ("sharp_substr", &[Text, Int], Text),
        (b"substr", 3) => ("sharp_substr_of", &[Text, Int, Int], Text),
        (b"strpos", 2) => ("sharp_strpos", &[Text, Text], Mixed),
        (b"strrpos", 2) => ("sharp_strrpos", &[Text, Text], Mixed),
        (b"str_replace", 3) => ("sharp_str_replace", &[Mixed, Mixed, Text], Text),
        (b"implode" | b"join", 2) => ("sharp_implode", &[Text, Array], Text),
        (b"explode", 2) => ("sharp_explode", &[Text, Text], Array),
        (b"in_array", 2) => ("sharp_in_array", &[Mixed, Array], Bool),
        (b"in_array", 3) => ("sharp_in_array", &[Mixed, Array, Bool], Bool),
        (b"array_key_exists", 2) => ("sharp_array_key_exists", &[Mixed, Array], Bool),
        (b"array_keys", 1) => ("sharp_array_keys", &[Array], Array),
        (b"array_values", 1) => ("sharp_array_values", &[Array], Array),
        (b"array_flip", 1) => ("sharp_array_flip", &[Array], Array),
        (b"array_reverse", 1) => ("sharp_array_reverse", &[Array], Array),
        (b"array_slice", 2) => ("sharp_array_slice", &[Array, Int], Array),
        (b"array_slice", 3) => ("sharp_array_slice_of", &[Array, Int, Int], Array),
        _ => return None,
    };

    Some(found)
}

fn is_this(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
}

impl<'program> Front<'program> {
    fn refuse<T>(&self, node: &impl HasSpan, construct: &'static str) -> Result<T, Unsupported> {
        Err(Unsupported { file: self.file.to_owned(), offset: node.span().start.offset, construct })
    }

    fn unsupported(&self, construct: &'static str) -> Unsupported {
        Unsupported { file: self.file.to_owned(), offset: 0, construct }
    }

    /// The class a name written in PHP is, by its last part.
    fn class_named(&self, written: &[u8]) -> Option<usize> {
        let name = written.rsplit(|byte| *byte == b'\\').next().unwrap_or(written);

        self.classes.iter().position(|declared| declared.name.eq_ignore_ascii_case(name))
    }

    /// The class of an expression that names one, as `new` and `::` do.
    fn class_of_name(&self, node: &Expression<'_>) -> Result<usize, Unsupported> {
        match node {
            Expression::Self_(_) | Expression::Static(_) => Ok(self.class),
            Expression::Identifier(name) => match self.class_named(name.value()) {
                Some(class) => Ok(class),
                None => self.refuse(node, "A class that no file declares"),
            },
            _ => self.refuse(node, "A computed class"),
        }
    }

    fn kind(&self, node: &impl HasSpan, hint: Option<&Hint<'_>>) -> Result<Kind, Unsupported> {
        let kind = match hint {
            Some(Hint::Integer(_)) => Type::Int,
            Some(Hint::Float(_)) => Type::Float,
            Some(Hint::Bool(_)) => Type::Bool,
            Some(Hint::String(_)) => Type::Text,
            Some(Hint::Array(_)) => Type::Array,
            Some(Hint::Self_(_) | Hint::Static(_)) => return Ok((Type::Object, Some(self.class))),
            Some(Hint::Identifier(name)) => match self.class_named(name.value()) {
                Some(class) => return Ok((Type::Object, Some(class))),
                None => return self.refuse(node, "A class that no file declares"),
            },
            None | Some(Hint::Mixed(_)) => Type::Mixed,
            Some(hint) if is_checked(hint) => Type::Mixed,
            _ => return self.refuse(node, "A parameter, property or return of this type"),
        };

        Ok((kind, None))
    }

    /// The check of a declared type that a value of any type runs, none where the type takes any value.
    fn check_of(&self, hint: Option<&Hint<'_>>) -> Option<u64> {
        let hint = hint.filter(|hint| is_checked(hint))?;

        mask(hint).map(|mask| mask | self.classes[self.class].strict)
    }

    /// The class or interface itself, then each interface it implements, and theirs.
    fn closure(&self, declared: usize) -> Vec<usize> {
        let mut found = vec![declared];
        let mut read = 0;
        while let Some(next) = found.get(read).copied() {
            for name in &self.classes[next].implements {
                if let Some(interface) = self.class_named(name)
                    && !found.contains(&interface)
                {
                    found.push(interface);
                }
            }
            read += 1;
        }

        found
    }

    /// The table of each class that has objects: the function each slot runs on them.
    fn fill_tables(&mut self) -> Result<Vec<Vec<Option<mir::FunctionId>>>, Unsupported> {
        let mut tables = Vec::new();
        for place in 0..self.used.len() {
            let class = self.used[place].declared;
            let implements = self.closure(class);
            let mut table = Vec::new();
            for slot in 0..self.slots.len() {
                let (interface, name) = self.slots[slot].clone();
                if !implements.contains(&interface) {
                    table.push(None);
                    continue;
                }
                self.same_signature(interface, class, &name)?;
                table.push(Some(self.function_of(class, &name)));
            }
            tables.push(table);
        }

        Ok(tables)
    }

    /// Refuses a method that takes or gives other than the interface's, which a call through the interface passes.
    fn same_signature(&mut self, interface: usize, class: usize, name: &[u8]) -> Result<(), Unsupported> {
        self.file = self.classes[class].file;
        let (Some(declared), Some(method)) = (self.find_method(interface, name), self.find_method(class, name)) else {
            return Err(self.unsupported("A method the class does not declare itself"));
        };
        let (wanted, given) = (self.signature(interface, declared)?, self.signature(class, method)?);
        let held = |signature: &(Vec<Kind>, Option<Kind>)| {
            let parameters: Vec<Type> = signature.0.iter().map(|kind| kind.0).collect();
            (parameters, signature.1.map(|kind| kind.0))
        };
        if held(&wanted) != held(&given) {
            return Err(self.unsupported("A method whose signature differs from its interface's"));
        }

        Ok(())
    }

    /// The method the class declares by the name.
    fn find_method(&self, class: usize, name: &[u8]) -> Option<&'program Method<'program>> {
        let declared = self.classes.get(class)?;

        declared.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(name) => Some(method),
            _ => None,
        })
    }

    /// The parameter types and the return type of the method, none for `void`.
    fn signature(&mut self, class: usize, method: &Method<'_>) -> Result<(Vec<Kind>, Option<Kind>), Unsupported> {
        let outer = std::mem::replace(&mut self.class, class);
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| {
                if parameter.ampersand.is_some() || parameter.ellipsis.is_some() {
                    return self.refuse(parameter, "A parameter by reference or variadic");
                }

                self.kind(parameter, parameter.hint.as_ref())
            })
            .collect::<Result<Vec<_>, _>>();
        let returns = match method.return_type_hint.as_ref().map(|hint| &hint.hint) {
            Some(Hint::Void(_)) => Ok(None),
            None if method.name.value.eq_ignore_ascii_case(CONSTRUCTOR) => Ok(None),
            hint => self.kind(method, hint).map(Some),
        };
        self.class = outer;

        Ok((parameters?, returns?))
    }

    /// The class's place in the middle form, with its properties.
    fn use_class(&mut self, declared: usize) -> Result<mir::ClassId, Unsupported> {
        if let Some(place) = self.used.iter().position(|used| used.declared == declared) {
            return Ok(mir::ClassId(place));
        }
        let place = self.used.len();
        // A property may hold an object of its own class.
        self.used.push(Used { declared, properties: Vec::new() });
        let outer = std::mem::replace(&mut self.class, declared);
        let properties = self.properties(declared);
        self.class = outer;
        self.used[place].properties = properties?;

        Ok(mir::ClassId(place))
    }

    fn properties(&self, declared: usize) -> Result<Vec<Rc<Field<'program>>>, Unsupported> {
        let Some(node) = self.classes[declared].class else {
            return Err(self.unsupported("An object of an interface"));
        };
        if node.extends.is_some() {
            return self.refuse(node, "A class that extends another");
        }
        let public = |modifiers: &[Modifier<'_>]| {
            !modifiers.iter().any(|modifier| matches!(modifier, Modifier::Private(_) | Modifier::Protected(_)))
        };
        let mut properties = Vec::new();
        for member in node.members.iter() {
            match member {
                ClassLikeMember::TraitUse(_) => return self.refuse(member, "A trait"),
                ClassLikeMember::Property(Property::Plain(property)) => {
                    if property.modifiers.iter().any(Modifier::is_static) {
                        continue;
                    }
                    let kind = self.kind(member, property.hint.as_ref())?;
                    for item in property.items.iter() {
                        let (name, default) = match item {
                            PropertyItem::Abstract(item) => (item.variable.name, None),
                            PropertyItem::Concrete(item) => (item.variable.name, Some(item.value)),
                        };
                        let name = name.strip_prefix(b"$").unwrap_or(name);
                        let public = public(property.modifiers.as_slice());
                        let check = self.check_of(property.hint.as_ref());
                        properties.push(Rc::new(Field { name, kind, default, public, check }));
                    }
                }
                ClassLikeMember::Property(_) => return self.refuse(member, "A property with hooks"),
                ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(CONSTRUCTOR) => {
                    for parameter in method.parameter_list.parameters.iter() {
                        if parameter.modifiers.iter().next().is_none() {
                            continue;
                        }
                        let kind = self.kind(parameter, parameter.hint.as_ref())?;
                        let name = parameter.variable.name;
                        let name = name.strip_prefix(b"$").unwrap_or(name);
                        let public = public(parameter.modifiers.as_slice());
                        let check = self.check_of(parameter.hint.as_ref());
                        properties.push(Rc::new(Field { name, kind, default: None, public, check }));
                    }
                }
                _ => {}
            }
        }

        Ok(properties)
    }

    /// The function's id, the same for each call of one method.
    fn function_of(&mut self, class: usize, name: &[u8]) -> mir::FunctionId {
        let place =
            self.called.iter().position(|(called, method)| *called == class && method.eq_ignore_ascii_case(name));
        let place = place.unwrap_or_else(|| {
            self.called.push((class, name.to_vec()));
            self.called.len() - 1
        });

        mir::FunctionId(self.first + place)
    }

    fn function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        self.file = self.classes[class].file;
        self.class = class;
        let constructor = name.eq_ignore_ascii_case(CONSTRUCTOR);
        let method = self.find_method(class, name);
        if method.is_none() && !constructor {
            return Err(self.unsupported("A call of a method the class does not declare"));
        }
        let (kinds, returns) = match method {
            Some(method) => self.signature(class, method)?,
            None => (Vec::new(), None),
        };
        let mut body = Body { returns, ..Body::default() };
        let instance = method.is_none_or(|method| !method.modifiers.iter().any(Modifier::is_static));
        let mut parameters = kinds.len();
        if instance {
            parameters += 1;
            let this = body.temporary((Type::Object, Some(class)));
            body.names.insert(b"$this".to_vec(), this);
            body.set.insert(b"$this".to_vec());
        }
        let mut statements = Vec::new();
        if let Some(method) = method {
            for (parameter, kind) in method.parameter_list.parameters.iter().zip(&kinds) {
                let local = self.store(&mut body, parameter, parameter.variable.name, *kind)?;
                if let Some(mask) = self.check_of(parameter.hint.as_ref()) {
                    let checked = mir::Expression::Checked(mask, Box::new(mir::Expression::Local(local)));
                    statements.push(mir::Statement::Set(local, checked));
                }
            }
            body.checked = self.check_of(method.return_type_hint.as_ref().map(|hint| &hint.hint));
        }
        if constructor {
            self.initialize(&mut body, method, &mut statements)?;
        }
        if let Some(method) = method {
            let MethodBody::Concrete(block) = &method.body else {
                return self.refuse(method, "A method with no body");
            };
            for statement in block.statements.iter() {
                let before = statements.len();
                self.statement(&mut body, statement, &mut statements)?;
                for written in &statements[before..] {
                    if let mir::Statement::Evaluate(mir::Expression::SetField(object, _, index, _)) = written
                        && matches!(**object, mir::Expression::Local(mir::Local(0)))
                    {
                        body.unset.remove(index);
                    }
                }
            }
            if body.returns.is_some() && !matches!(statements.last(), Some(mir::Statement::Return(Some(_)))) {
                return self.refuse(method, "A method whose last statement is no `return`");
            }
        }
        if !body.unset.is_empty() {
            return Err(self.unsupported("A property the constructor may leave unset"));
        }
        let mut full = self.classes[class].name.to_vec();
        full.extend_from_slice(b"::");
        full.extend_from_slice(name);

        Ok(mir::Function {
            asynchronous: false,
            name: full,
            parameters,
            locals: body.locals,
            returns: returns.map(|kind| kind.0),
            body: statements,
        })
    }

    /// What a constructor does before its body: it sets each property's default, then each promoted parameter.
    fn initialize(
        &mut self,
        body: &mut Body,
        method: Option<&Method<'_>>,
        statements: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let id = self.use_class(self.class)?;
        let this = mir::Expression::Local(mir::Local(0));
        let set = |index, value| {
            mir::Statement::Evaluate(mir::Expression::SetField(Box::new(this.clone()), id, index, Box::new(value)))
        };
        for index in 0..self.used[id.0].properties.len() {
            let property = Rc::clone(&self.used[id.0].properties[index]);
            if let Some(default) = property.default {
                let value = self.value_as(&mut Body::default(), default, property.kind)?;
                statements.push(set(index, checked(property.check, value)));
                continue;
            }
            let promoted = method.and_then(|method| {
                method.parameter_list.parameters.iter().find(|parameter| {
                    parameter.modifiers.iter().next().is_some()
                        && parameter.variable.name.strip_prefix(b"$") == Some(property.name)
                })
            });
            match promoted.and_then(|parameter| body.names.get(parameter.variable.name)) {
                Some(local) => statements.push(set(index, mir::Expression::Local(*local))),
                None => {
                    body.unset.insert(index);
                }
            }
        }

        Ok(())
    }

    /// The local of the variable, which a value of the type is written to.
    fn store(&self, body: &mut Body, node: &impl HasSpan, name: &[u8], kind: Kind) -> Result<mir::Local, Unsupported> {
        body.set.insert(name.to_vec());
        if let Some(local) = body.names.get(name) {
            if body.locals.get(local.0) != Some(&kind.0) || body.classes.get(local.0) != Some(&kind.1) {
                return self.refuse(node, "A variable that changes its type");
            }

            return Ok(*local);
        }
        let local = body.temporary(kind);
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
                if !body.unset.is_empty() {
                    return self.refuse(statement, "A `return` before every property is set");
                }
                let value = match (r#return.value, body.returns) {
                    (Some(value), Some(kind)) => {
                        let value = self.value_as(body, value, kind)?;
                        Some(checked(body.checked, value))
                    }
                    (None, None) => None,
                    _ => return self.refuse(statement, "This `return`"),
                };
                written.push(mir::Statement::Return(value));
            }
            Statement::If(r#if) => {
                let IfBody::Statement(branches) = &r#if.body else {
                    return self.refuse(statement, "This `if`");
                };
                let condition = self.truth(body, r#if.condition)?;
                let before = body.set.clone();
                let then = self.statements(body, std::slice::from_ref(branches.statement))?;
                let mut after = std::mem::replace(&mut body.set, before.clone());
                let mut chain = Vec::new();
                for clause in branches.else_if_clauses.iter() {
                    body.set = before.clone();
                    let condition = self.truth(body, clause.condition)?;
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
                let condition = self.truth(body, r#while.condition)?;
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
                    (Some(condition), None) => self.truth(body, condition)?,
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
        let held = body.temporary((Type::Array, None));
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

            front.store(body, target, variable.name, (Type::Mixed, None))
        };
        let key = key.map(|key| element(self, key)).transpose()?;
        let value = element(self, value)?;
        let turn = self.statements(body, each.body.statements())?;
        body.set = before;
        written.push(mir::Statement::ForEach { array: held, key, value, body: turn });

        Ok(())
    }

    /// The object an expression reads a member of, and its class. `$this` itself is read before every property is set.
    fn object(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<(mir::Expression, usize), Unsupported> {
        let value = if is_this(expression) && body.names.contains_key(b"$this".as_slice()) {
            mir::Expression::Local(mir::Local(0))
        } else {
            self.value_of(body, expression, Type::Object)?
        };
        match self.class_of(body, &value) {
            Some(class) => Ok((value, class)),
            None => self.refuse(expression, "An object of no known class"),
        }
    }

    /// The class of the object an expression gives.
    fn class_of(&mut self, body: &Body, expression: &mir::Expression) -> Option<usize> {
        match expression {
            mir::Expression::Local(local) => body.classes.get(local.0).copied().flatten(),
            mir::Expression::Field(_, class, index) => self.used.get(class.0)?.properties.get(*index)?.kind.1,
            mir::Expression::New(class, ..) => Some(self.used.get(class.0)?.declared),
            mir::Expression::Invoke(slot, ..) => {
                let (interface, name) = self.slots.get(*slot)?.clone();
                let method = self.find_method(interface, &name)?;

                self.signature(interface, method).ok()?.1?.1
            }
            mir::Expression::Call(function, _) => {
                let (class, name) = self.called.get(function.0.checked_sub(self.first)?)?.clone();
                let method = self.find_method(class, &name)?;

                self.signature(class, method).ok()?.1?.1
            }
            _ => None,
        }
    }

    /// The property an access reads, as its object, class, place and declaration.
    fn property(
        &mut self,
        body: &mut Body,
        access: &Access<'_>,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Rc<Field<'program>>), Unsupported> {
        let Access::Property(access) = access else {
            return self.refuse(access, "This access");
        };
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return self.refuse(access.object, "A computed property");
        };
        let (object, class) = self.object(body, access.object)?;
        let id = self.use_class(class)?;
        let found = self.used[id.0].properties.iter().position(|property| property.name == name.value);
        let Some(index) = found else {
            return self.refuse(access.object, "A property the class does not declare");
        };
        let property = Rc::clone(&self.used[id.0].properties[index]);
        if !property.public && class != self.class {
            return self.refuse(access.object, "A property PHP lets no other class reach");
        }

        Ok((object, id, index, property))
    }

    /// An array that a write changes: a local's, or a property's.
    fn array_place(&mut self, body: &mut Body, array: &Expression<'_>) -> Result<mir::Place, Unsupported> {
        match array {
            Expression::Variable(Variable::Direct(variable)) => {
                let found = body.names.get(variable.name).copied().filter(|_| body.set.contains(variable.name));
                match found.filter(|local| body.locals.get(local.0) == Some(&Type::Array)) {
                    Some(local) => Ok(mir::Place::Local(local)),
                    None => self.refuse(array, "A write into what may not be an array"),
                }
            }
            Expression::Access(access) => {
                let (object, class, index, property) = self.property(body, access)?;
                if property.kind.0 != Type::Array || body.unset.contains(&index) {
                    return self.refuse(array, "A write into what may not be an array");
                }

                Ok(mir::Place::Field(object, class, index))
            }
            _ => self.refuse(array, "A write into an array that no variable or property holds"),
        }
    }

    /// A write to a key of an array, or to its end.
    fn write_entry(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
    ) -> Result<(mir::Place, Option<mir::Expression>), Unsupported> {
        let (array, index) = match target {
            Expression::ArrayAccess(access) => (access.array, Some(access.index)),
            Expression::ArrayAppend(append) => (append.array, None),
            _ => return self.refuse(target, "A write to anything but a variable, a property or an array"),
        };
        let place = self.array_place(body, array)?;
        let key = index.map(|index| self.value_of(body, index, Type::Mixed)).transpose()?;

        Ok((place, key))
    }

    /// What `+=` and its like write: the current value with the operand, or with `.` for none.
    fn combined(
        &self,
        node: &Expression<'_>,
        operator: Option<mir::Binary>,
        current: Value,
        operand: Value,
    ) -> Result<Value, Unsupported> {
        match operator {
            Some(operator) => self.arithmetic(node, operator, current, operand),
            None => {
                let parts = vec![self.as_text(node, current)?, self.as_text(node, operand)?];
                Ok((mir::Expression::Join(parts), Type::Text))
            }
        }
    }

    /// A call, an assignment, an increment or a decrement, which a statement runs for what it does.
    fn effect(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Statement, Unsupported> {
        // None writes the value itself, and `Some(None)` is `.=`.
        let (target, operator, value) = match expression {
            Expression::Call(Call::Function(call)) => {
                return Ok(mir::Statement::Evaluate(self.function_call(body, expression, call)?.0));
            }
            Expression::Call(Call::Method(_) | Call::StaticMethod(_)) => {
                let (call, _) = self.call(body, expression)?;
                return Ok(mir::Statement::Evaluate(call));
            }
            Expression::Instantiation(new) => {
                return Ok(mir::Statement::Evaluate(self.instantiation(body, expression, new)?.0));
            }
            Expression::Assignment(assignment) => {
                let operator = match assignment.operator {
                    AssignmentOperator::Assign(_) => None,
                    AssignmentOperator::Addition(_) => Some(Some(mir::Binary::Add)),
                    AssignmentOperator::Subtraction(_) => Some(Some(mir::Binary::Subtract)),
                    AssignmentOperator::Multiplication(_) => Some(Some(mir::Binary::Multiply)),
                    AssignmentOperator::Modulo(_) => Some(Some(mir::Binary::Remainder)),
                    AssignmentOperator::Concat(_) => Some(None),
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
                (assignment.lhs, operator, Some(assignment.rhs))
            }
            Expression::UnaryPostfix(unary) => match unary.operator {
                UnaryPostfixOperator::PostIncrement(_) => (unary.operand, Some(Some(mir::Binary::Add)), None),
                UnaryPostfixOperator::PostDecrement(_) => (unary.operand, Some(Some(mir::Binary::Subtract)), None),
            },
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::PreIncrement(_) => (unary.operand, Some(Some(mir::Binary::Add)), None),
                UnaryPrefixOperator::PreDecrement(_) => (unary.operand, Some(Some(mir::Binary::Subtract)), None),
                _ => return self.refuse(expression, "A statement of this expression"),
            },
            _ => return self.refuse(expression, "A statement of this expression"),
        };
        let one = (mir::Expression::Int(1), Type::Int);
        match target {
            Expression::ArrayAccess(_) if operator == Some(Some(mir::Binary::Add)) && value.is_none() => {
                match self.write_entry(body, target)? {
                    (array, Some(key)) => Ok(mir::Statement::ArrayIncrement(array, key)),
                    (_, None) => self.refuse(target, "An increment of no key"),
                }
            }
            Expression::Variable(Variable::Direct(variable)) if !is_this(target) => {
                let (value, kind) = match (operator, value) {
                    (None, Some(value)) => {
                        let (value, kind) = self.value(body, value)?;
                        let class = if kind == Type::Object { self.class_of(body, &value) } else { None };
                        (value, (kind, class))
                    }
                    (Some(operator), value) => {
                        let current = self.value(body, target)?;
                        let operand = match value {
                            Some(value) => self.value(body, value)?,
                            None => one,
                        };
                        let (value, kind) = self.combined(expression, operator, current, operand)?;
                        (value, (kind, None))
                    }
                    (None, None) => return self.refuse(expression, "This assignment"),
                };
                let any = body.names.get(variable.name).is_some_and(|local| body.locals[local.0] == Type::Mixed);
                let (value, kind) = if any { (boxed(kind.0, value), (Type::Mixed, None)) } else { (value, kind) };
                let local = self.store(body, target, variable.name, kind)?;

                Ok(mir::Statement::Set(local, value))
            }
            Expression::Access(access) => {
                let (object, class, index, property) = self.property(body, access)?;
                let value = match (operator, value) {
                    (None, Some(value)) => self.value_as(body, value, property.kind)?,
                    (Some(operator), value) => {
                        if !matches!(object, mir::Expression::Local(_)) || body.unset.contains(&index) {
                            return self.refuse(expression, "This write to a property");
                        }
                        let read = mir::Expression::Field(Box::new(object.clone()), class, index);
                        let operand = match value {
                            Some(value) => self.value(body, value)?,
                            None => one,
                        };
                        match self.combined(expression, operator, (read, property.kind.0), operand)? {
                            (value, kind) if kind == property.kind.0 => value,
                            (value, kind) if property.kind.0 == Type::Mixed => boxed(kind, value),
                            _ => return self.refuse(expression, "A property that changes its type"),
                        }
                    }
                    (None, None) => return self.refuse(expression, "This assignment"),
                };

                let value = Box::new(checked(property.check, value));

                Ok(mir::Statement::Evaluate(mir::Expression::SetField(Box::new(object), class, index, value)))
            }
            _ => self.refuse(target, "A write to anything but a variable, a property or an array"),
        }
    }

    /// The expression as a value of the type, which an `int` becomes a `float` for, as PHP passes it.
    fn value_of(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        kind: Type,
    ) -> Result<mir::Expression, Unsupported> {
        let strict = self.classes[self.class].strict;
        let mask = match kind {
            Type::Bool => BOOL,
            Type::Int => INT,
            Type::Float => FLOAT,
            Type::Text => STRING,
            Type::Array => ARRAY,
            _ => 0,
        };
        match self.value(body, expression)? {
            (value, found) if found == kind => Ok(value),
            (value, Type::Int) if kind == Type::Float => Ok(mir::Expression::IntToFloat(Box::new(value))),
            (value, found) if kind == Type::Mixed => Ok(boxed(found, value)),
            (value, found) if mask != 0 && found != Type::Object => {
                let checked = mir::Expression::Checked(mask | strict, Box::new(boxed(found, value)));
                Ok(mir::Expression::Cast(kind, Box::new(checked)))
            }
            _ => self.refuse(expression, "A value of another type than its place"),
        }
    }

    /// Whether PHP reads the expression as `true`.
    fn truth(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        match self.value(body, expression)? {
            (value, Type::Bool) => Ok(value),
            (_, Type::Object) => self.refuse(expression, "An object as a condition"),
            (value, kind) => Ok(mir::Expression::Cast(Type::Bool, Box::new(boxed(kind, value)))),
        }
    }

    /// The expression as a value of the type and, for an object, of the class.
    fn value_as(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        (kind, class): Kind,
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.value_of(body, expression, kind)?;
        if let Some(wanted) = class
            && self.class_of(body, &value).is_none_or(|found| !self.closure(found).contains(&wanted))
        {
            return self.refuse(expression, "An object of another class than its place");
        }

        Ok(value)
    }

    /// `+`, `-`, `*` and `%`. An `int` result past its range throws here, where PHP makes a `float`, unless either side
    /// is a value of any type.
    fn arithmetic(
        &self,
        node: &impl HasSpan,
        operator: mir::Binary,
        lhs: Value,
        rhs: Value,
    ) -> Result<Value, Unsupported> {
        let number = |kind| matches!(kind, Type::Int | Type::Float);
        let both = number(lhs.1) && number(rhs.1);
        if both && !(operator == mir::Binary::Remainder && (lhs.1 == Type::Float || rhs.1 == Type::Float)) {
            let (lhs, rhs, kind) = self.alike(node, lhs, rhs)?;

            return Ok((mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)), kind));
        }
        let mixed = match operator {
            mir::Binary::Add => MixedOperator::Add,
            mir::Binary::Subtract => MixedOperator::Subtract,
            mir::Binary::Multiply => MixedOperator::Multiply,
            mir::Binary::Remainder => MixedOperator::Remainder,
            _ => return self.refuse(node, "This operator"),
        };

        self.mixed(node, mixed, lhs, rhs)
    }

    /// An operator on two values of any type.
    fn mixed(
        &self,
        node: &impl HasSpan,
        operator: MixedOperator,
        (lhs, left): Value,
        (rhs, right): Value,
    ) -> Result<Value, Unsupported> {
        if left == Type::Object || right == Type::Object {
            let identity = matches!(operator, MixedOperator::Identical | MixedOperator::NotIdentical);
            if !identity {
                return self.refuse(node, "This operator on an object");
            }
        }
        let (lhs, rhs) = (Box::new(boxed(left, lhs)), Box::new(boxed(right, rhs)));

        Ok((mir::Expression::Mixed(operator, lhs, rhs), Type::Mixed))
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
            Expression::Literal(Literal::Null(_)) => Ok((mir::Expression::Null(Type::Mixed), Type::Mixed)),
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
                if variable.name == b"$this" && !body.unset.is_empty() {
                    return self.refuse(expression, "`$this` before every property is set");
                }
                let found = body.names.get(variable.name).filter(|_| body.set.contains(variable.name));
                match found.and_then(|local| Some((*local, *body.locals.get(local.0)?))) {
                    Some((local, kind)) => Ok((mir::Expression::Local(local), kind)),
                    None => self.refuse(expression, "A variable that may not be set"),
                }
            }
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::Not(_) => {
                    let value = self.truth(body, unary.operand)?;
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
                UnaryPrefixOperator::FloatCast(..) | UnaryPrefixOperator::DoubleCast(..) => {
                    self.cast(body, unary.operand, Type::Float)
                }
                UnaryPrefixOperator::BoolCast(..) | UnaryPrefixOperator::BooleanCast(..) => {
                    Ok((self.truth(body, unary.operand)?, Type::Bool))
                }
                _ => self.refuse(expression, "This operator"),
            },
            Expression::Binary(binary) => self.binary(body, binary),
            Expression::Call(Call::Function(call)) => self.function_call(body, expression, call),
            Expression::Call(Call::Method(_) | Call::StaticMethod(_)) => match self.call(body, expression)? {
                (call, Some(kind)) => Ok((call, kind.0)),
                (_, None) => self.refuse(expression, "A value of a method that gives none"),
            },
            Expression::Instantiation(new) => self.instantiation(body, expression, new),
            Expression::Access(access) => {
                let (object, class, index, property) = self.property(body, access)?;
                if body.unset.contains(&index) {
                    return self.refuse(expression, "A property read before it is set");
                }

                Ok((mir::Expression::Field(Box::new(object), class, index), property.kind.0))
            }
            _ => self.refuse(expression, "This expression"),
        }
    }

    /// A call of a method on an object or on a class, and what it gives.
    fn call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        let (receiver, class, selector, list) = match expression {
            Expression::Call(Call::Method(call)) => {
                if !body.unset.is_empty() {
                    return self.refuse(expression, "A call before every property is set");
                }
                let (object, class) = self.object(body, call.object)?;
                (Some(object), class, &call.method, &call.argument_list)
            }
            Expression::Call(Call::StaticMethod(call)) => {
                (None, self.class_of_name(call.class)?, &call.method, &call.argument_list)
            }
            _ => return self.refuse(expression, "This call"),
        };
        let ClassLikeMemberSelector::Identifier(name) = selector else {
            return self.refuse(expression, "A call of a computed method");
        };
        if self.classes[class].class.is_none() {
            let Some(object) = receiver else {
                return self.refuse(expression, "A static call on an interface");
            };
            return self.invoke(body, expression, class, name.value, object, list.arguments.as_slice());
        }
        let Some(method) = self.find_method(class, name.value) else {
            return self.refuse(expression, "A call of a method the class does not declare");
        };
        if method.modifiers.iter().any(Modifier::is_static) == receiver.is_some() {
            return self.refuse(expression, "A call of a static method on an object, or the reverse");
        }
        let private = |modifier: &Modifier<'_>| matches!(modifier, Modifier::Private(_) | Modifier::Protected(_));
        if class != self.class && method.modifiers.iter().any(private) {
            return self.refuse(expression, "A method PHP lets no other class call");
        }
        let (parameters, returns) = self.signature(class, method)?;
        let arguments = self.passed(body, expression, list.arguments.as_slice(), &parameters, Some((class, method)))?;
        let function = self.function_of(class, name.value);
        let arguments = receiver.into_iter().chain(arguments).collect();

        Ok((mir::Expression::Call(function, arguments), returns))
    }

    /// The arguments of a call, then the default of each parameter the call leaves out.
    /// A call of an interface's method, which the object's class picks.
    fn invoke(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        interface: usize,
        name: &[u8],
        object: mir::Expression,
        arguments: &[Argument<'_>],
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        let declaring = self.closure(interface).into_iter().find(|found| self.find_method(*found, name).is_some());
        let Some((declaring, method)) = declaring.and_then(|found| Some((found, self.find_method(found, name)?)))
        else {
            return self.refuse(expression, "A call of a method the interface does not declare");
        };
        let (parameters, returns) = self.signature(declaring, method)?;
        let passed = self.passed(body, expression, arguments, &parameters, Some((declaring, method)))?;
        let place = self.slots.iter().position(|(at, called)| *at == declaring && called.eq_ignore_ascii_case(name));
        let slot = place.unwrap_or_else(|| {
            self.slots.push((declaring, name.to_vec()));
            self.slots.len() - 1
        });
        let arguments = std::iter::once(object).chain(passed).collect();

        Ok((mir::Expression::Invoke(slot, returns.map(|kind| kind.0), arguments), returns))
    }

    fn passed(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        arguments: &[Argument<'_>],
        parameters: &[Kind],
        method: Option<(usize, &Method<'_>)>,
    ) -> Result<Vec<mir::Expression>, Unsupported> {
        let arguments = self.arguments(arguments)?;
        if arguments.len() > parameters.len() {
            return self.refuse(node, "A call with more arguments than parameters");
        }
        let given = arguments.len();
        let mut values = arguments
            .into_iter()
            .zip(parameters)
            .map(|(argument, kind)| self.value_as(body, argument, *kind))
            .collect::<Result<Vec<_>, _>>()?;
        for (position, kind) in parameters.iter().enumerate().skip(given) {
            let found = method.and_then(|(class, method)| {
                let parameter = method.parameter_list.parameters.iter().nth(position)?;
                Some((class, parameter.default_value.as_ref()?.value))
            });
            let Some((class, default)) = found else {
                return self.refuse(node, "A call with fewer arguments than parameters");
            };
            // The default reads the names of the method's own class.
            let outer = std::mem::replace(&mut self.class, class);
            let value = self.value_as(&mut Body::default(), default, *kind);
            self.class = outer;
            values.push(value?);
        }

        Ok(values)
    }

    fn instantiation(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        new: &Instantiation<'_>,
    ) -> Result<Value, Unsupported> {
        let class = self.class_of_name(new.class)?;
        let id = self.use_class(class)?;
        let method = self.find_method(class, CONSTRUCTOR);
        let parameters = match method {
            Some(method) => self.signature(class, method)?.0,
            None => Vec::new(),
        };
        let written = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());
        let arguments = self.passed(body, expression, written, &parameters, method.map(|method| (class, method)))?;
        let constructor = self.function_of(class, CONSTRUCTOR);

        Ok((mir::Expression::New(id, constructor, arguments), Type::Object))
    }

    /// A call of one of PHP's functions.
    fn function_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        call: &FunctionCall<'_>,
    ) -> Result<Value, Unsupported> {
        let Expression::Identifier(name) = call.function else {
            return self.refuse(expression, "A call of a computed function");
        };
        let name = name.value().strip_prefix(b"\\").unwrap_or(name.value()).to_ascii_lowercase();
        let arguments = self.arguments(call.argument_list.arguments.as_slice())?;
        match (name.as_slice(), arguments.as_slice()) {
            (b"sqrt", [argument]) => {
                let value = self.value_of(body, argument, Type::Float)?;
                return Ok((mir::Expression::Unary(mir::Unary::SquareRoot, Box::new(value)), Type::Float));
            }
            (b"intdiv", [lhs, rhs]) => {
                let lhs = Box::new(self.value_of(body, lhs, Type::Int)?);
                let rhs = Box::new(self.value_of(body, rhs, Type::Int)?);
                return Ok((mir::Expression::Binary(mir::Binary::Divide, Type::Int, lhs, rhs), Type::Int));
            }
            (b"strlen", [text]) => {
                let text = Box::new(self.value_of(body, text, Type::Text)?);
                return Ok((mir::Expression::TextLength(text), Type::Int));
            }
            (b"count", [array]) => {
                let array = Box::new(self.value_of(body, array, Type::Array)?);
                return Ok((mir::Expression::ArrayCount(array), Type::Int));
            }
            _ => {}
        }
        if let ([value], Some(mask)) = (arguments.as_slice(), type_test(&name)) {
            let value = self.value_of(body, value, Type::Mixed)?;
            let arguments = vec![value, mir::Expression::Int(mask)];
            return Ok((mir::Expression::Runtime("sharp_is_type", Type::Bool, arguments), Type::Bool));
        }
        if name == b"assert" && matches!(arguments.len(), 1 | 2) {
            let holds = self.truth(body, arguments[0])?;
            return Ok((mir::Expression::Runtime("sharp_assert", Type::Bool, vec![holds]), Type::Bool));
        }
        // The functions that take any count of values get them as one array.
        let spread = match name.as_slice() {
            b"max" => Some(("sharp_max", Type::Mixed, 0)),
            b"min" => Some(("sharp_min", Type::Mixed, 0)),
            b"array_merge" => Some(("sharp_array_merge", Type::Array, 0)),
            b"sprintf" => Some(("sharp_sprintf", Type::Text, 1)),
            _ => None,
        };
        if let Some((symbol, returns, first)) = spread {
            if arguments.len() < first {
                return self.refuse(expression, "A call with fewer arguments than parameters");
            }
            let mut passed = Vec::new();
            for argument in &arguments[..first] {
                passed.push(self.value_of(body, argument, Type::Text)?);
            }
            let rest = arguments[first..]
                .iter()
                .map(|argument| self.value_of(body, argument, Type::Mixed))
                .collect::<Result<_, _>>()?;
            passed.push(mir::Expression::ArrayOf(rest));
            return Ok((mir::Expression::Runtime(symbol, returns, passed), returns));
        }
        let Some((symbol, parameters, returns)) = builtin(&name, arguments.len()) else {
            return self.refuse(expression, "A call of this function");
        };
        let mut passed = arguments
            .iter()
            .zip(parameters)
            .map(|(argument, kind)| self.value_of(body, argument, *kind))
            .collect::<Result<Vec<_>, _>>()?;
        // `in_array` compares with `==` unless it is told otherwise.
        if name == b"in_array" && passed.len() == 2 {
            passed.push(mir::Expression::Bool(false));
        }

        Ok((mir::Expression::Runtime(symbol, returns, passed), returns))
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
            (value, Type::Int) if kind == Type::Float => Ok((mir::Expression::IntToFloat(Box::new(value)), kind)),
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
        let value = self.value(body, expression)?;

        self.as_text(expression, value)
    }

    fn as_text(&self, node: &Expression<'_>, value: Value) -> Result<mir::Expression, Unsupported> {
        match value {
            (value, Type::Text) => Ok(value),
            (value, Type::Int) => Ok(mir::Expression::IntToText(Box::new(value))),
            (value, kind @ (Type::Mixed | Type::Float | Type::Bool)) => {
                Ok(mir::Expression::Cast(Type::Text, Box::new(boxed(kind, value))))
            }
            _ => self.refuse(node, "A value of this type as text"),
        }
    }

    fn binary(&mut self, body: &mut Body, binary: &Binary<'_>) -> Result<Value, Unsupported> {
        let operator = match binary.operator {
            BinaryOperator::And(_) | BinaryOperator::Or(_) => {
                let lhs = Box::new(self.truth(body, binary.lhs)?);
                let rhs = Box::new(self.truth(body, binary.rhs)?);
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
            BinaryOperator::Division(_) => mir::Binary::Divide,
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
        if operator == mir::Binary::Divide {
            return self.mixed(binary, MixedOperator::Divide, lhs, rhs);
        }
        let identical = matches!(binary.operator, BinaryOperator::Identical(_) | BinaryOperator::NotIdentical(_));
        let equality = matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual);
        let compiled = match (lhs.1, rhs.1) {
            (Type::Int | Type::Float, Type::Int | Type::Float) => !identical || lhs.1 == rhs.1,
            (Type::Bool, Type::Bool) => equality,
            // `==` compares two `string`s as numbers when both are, and two objects by their properties.
            (Type::Text, Type::Text) | (Type::Object, Type::Object) => equality && identical,
            _ => false,
        };
        if compiled {
            let (lhs, rhs, kind) = self.alike(binary, lhs, rhs)?;

            return Ok((mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)), Type::Bool));
        }
        let mixed = match (operator, identical) {
            (mir::Binary::Equal, true) => MixedOperator::Identical,
            (mir::Binary::Equal, false) => MixedOperator::Equal,
            (mir::Binary::NotEqual, true) => MixedOperator::NotIdentical,
            (mir::Binary::NotEqual, false) => MixedOperator::NotEqual,
            (mir::Binary::Less, _) => MixedOperator::Less,
            (mir::Binary::LessOrEqual, _) => MixedOperator::LessOrEqual,
            (mir::Binary::Greater, _) => MixedOperator::Greater,
            _ => MixedOperator::GreaterOrEqual,
        };
        let (compared, _) = self.mixed(binary, mixed, lhs, rhs)?;

        Ok((mir::Expression::Cast(Type::Bool, Box::new(compared)), Type::Bool))
    }
}

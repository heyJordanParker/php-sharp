//! The text PHP's `eval` takes and the files it includes: their top-level statements, and what they declare.

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::ResolvedNames;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::DirectVariable;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Function;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Try;
use mago_syntax::cst::Variable;
use mago_syntax::error::ParseError;
use mago_syntax::parser::parse_file_content;

use super::Attribute;
use super::BUILT_IN;
use super::Body;
use super::CONSTRUCTOR;
use super::Declared;
use super::Field;
use super::Front;
use super::Kind;
use super::NEW;
use super::THROWABLE;
use super::UNTOLD;
use super::Unit;
use super::anonymous::find_anonymous;
use super::extended;
use super::find;
use super::full_name;
use super::included::declare_assigned;
use super::lambda;
use super::parameters::names_one;
use super::reference::declare_shared;
use super::reference::declare_shared_at_top;
use super::scope::STATIC_PROPERTY;
use super::visit_code;
use crate::front::Unsupported;
use crate::mir;

/// Adds each class the file writes anywhere but at its top to the classes, and says where each is in them.
fn find_nested<'program>(
    node: Node<'program, 'program>,
    unit: &Unit<'_, 'program>,
    found: &mut Vec<Declared<'program>>,
) -> Vec<usize> {
    let mut nested = Vec::new();
    if let Node::Statement(statement @ Statement::Class(class)) = node
        && !found.iter().any(|held| {
            held.unit == unit.place && held.full == unit.names.resolve(&class.name).unwrap_or(class.name.value)
        })
    {
        nested.push(found.len());
        find(std::slice::from_ref(statement), unit, found);
    }
    visit_code(node, &mut |child| nested.extend(find_nested(child, unit, found)));

    nested
}

fn declaring(at: usize) -> mir::Statement {
    let at = mir::Expression::Int(i64::try_from(at).unwrap_or(i64::MAX));
    let passed = vec![super::boxed(mir::Type::Int, at)];

    mir::Statement::Evaluate(mir::Expression::Runtime("sharp_declare", mir::Type::Mixed, passed))
}

fn find_functions_within<'program>(node: Node<'program, 'program>, found: &mut Vec<&'program Function<'program>>) {
    if let Node::Function(function) = node {
        found.push(function);
    }
    visit_code(node, &mut |child| find_functions_within(child, found));
}

pub type Made = (mir::ClassId, Option<mir::FunctionId>, Vec<u8>, Vec<Vec<u8>>);

/// A method or a static property by its name, its visibility's number and the class that declares it.
pub type Listing = (Vec<u8>, u8, Vec<u8>);

/// The members of a class, an interface or a trait that reflection functions list.
pub struct Listed {
    pub class: Vec<u8>,
    pub methods: Vec<Listing>,
    pub statics: Vec<Listing>,
}
const GLOBALS: &[u8] = b"$GLOBALS";

/// The name [`Front::script_parameters`] takes a closure's parameters under.
pub(super) const CLOSURE_PARAMETERS: &[u8] = b"{closure}";

/// Whether the expression only reads a value.
fn unread(body: &Body, expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Literal(_) => true,
        Expression::Variable(Variable::Direct(variable)) => body.set.contains(variable.name),
        _ => false,
    }
}

/// What a text or a file lowers to. The first function runs the top-level statements.
pub struct Script {
    pub classes: Vec<mir::Class>,
    pub functions: Vec<mir::Function>,
    /// The functions it declares, by name.
    pub declared: Vec<(Vec<u8>, mir::FunctionId)>,
    /// The classes it declares, and what runs each one's constructor where it has objects.
    /// Each also says the class it extends, or nothing.
    pub made: Vec<Made>,
    pub interfaces: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
    /// The traits it declares.
    pub traits: Vec<Vec<u8>>,
    /// The members of every class, interface and trait it declares.
    pub listed: Vec<Listed>,
    /// The methods of those classes, their parents' among them.
    pub methods: Vec<Declaring>,
    /// What each function and method takes of a call by name: its class, or nothing, its name and its signature.
    pub signatures: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)>,
    /// The variables of the top-level statements, by name with no `$`, and the local of the first function each is.
    pub variables: Vec<(Vec<u8>, mir::Local)>,
    /// Those of them held by reference, by the local that holds the shared value the text leaves.
    pub shared: Vec<(Vec<u8>, mir::Local)>,
    /// The classes each `catch` names, which its types count.
    pub caught: Vec<Vec<u8>>,
    /// The attributes it writes, which reflection reads.
    pub attributes: Vec<Attribute>,
    /// What reflection tells of each class and function it declares, by name.
    pub described: Vec<(Vec<u8>, Vec<u8>)>,
    /// The classes written inside a block or a function, each declared as its statement runs.
    pub later: Vec<mir::ClassId>,
    /// The functions written there, by name, each declared the same way. Their numbers follow the classes'.
    pub later_functions: Vec<(Vec<u8>, mir::FunctionId)>,
}

/// One step of a chain of entries and properties.
enum Step<'argument> {
    Key(&'argument Expression<'argument>),
    Property(&'argument [u8]),
}

/// The words PHP reads as tokens of their own, which its `ParseError` calls no identifier.
const RESERVED: &str = "abstract and array as break callable case catch class clone const continue declare default die do \
    echo else elseif empty enddeclare endfor endforeach endif endswitch endwhile eval exit extends \
    final finally fn for foreach function global goto if implements include include_once instanceof \
    insteadof interface isset list match namespace new or print private protected public readonly \
    require require_once return static switch throw trait try unset use var while xor yield \
    __halt_compiler __class__ __dir__";

/// The message of PHP's `ParseError` for a source that does not parse, as far as the token it did not expect. PHP also
/// says for some tokens which ones it expected.
#[must_use]
pub fn parse_error(file: &str, source: &[u8]) -> Option<(String, i64)> {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::new(file.as_bytes()), source);
    let error = program.errors.first()?;
    let before = source.iter().take(error.span().start.offset as usize);
    let line = before.filter(|byte| **byte == b'\n').count() + 1;
    let line = i64::try_from(line).unwrap_or(0);
    let token = match error {
        ParseError::UnexpectedToken(_, token, _) => String::from_utf8_lossy(token).into_owned(),
        _ => return Some(("syntax error, unexpected end of file".to_owned(), line)),
    };
    let first = token.chars().next().unwrap_or_default();
    let what = match first {
        '$' if token.len() > 1 => format!("variable \"{token}\""),
        '0'..='9' if token.contains('.') => format!("floating-point number \"{token}\""),
        '0'..='9' => format!("integer \"{token}\""),
        '\'' => format!("single-quoted string \"{}\"", token.trim_matches('\'')),
        '"' => format!("double-quoted string \"{}\"", token.trim_matches('"')),
        _ if (first.is_alphabetic() || first == '_')
            && !RESERVED.split_whitespace().any(|word| token.eq_ignore_ascii_case(word)) =>
        {
            format!("identifier \"{token}\"")
        }
        _ => format!("token \"{token}\""),
    };

    Some((format!("syntax error, unexpected {what}"), line))
}

/// Whether the program that runs a text has a class of the name that the text can make objects of.
#[derive(Clone, Copy)]
pub struct Compiled {
    /// Whether the program compiled a class of the name.
    pub class: fn(&[u8]) -> bool,
    /// Whether an interface of the name is declared, which a class of the text may implement.
    pub interface: fn(&[u8]) -> bool,
    /// Whether a class, an interface, a trait or an enum of the name is declared.
    pub declared: fn(&[u8]) -> bool,
    /// Which arguments PHP's function of the name writes, a bit for each place, and which of those it reads first.
    pub writes: Writes,
    /// Whether the program compiled the declaration whose text has this hash.
    pub declares: fn(u64) -> bool,
}

pub type Writes = fn(&[u8]) -> (u32, u32);

/// A method of a class a text declares.
#[derive(Clone)]
pub struct Declaring {
    pub class: mir::ClassId,
    pub name: Vec<u8>,
    pub function: mir::FunctionId,
    /// Who may call it, as `sharp/runtime`'s visibility numbers it.
    pub visibility: u8,
    /// Whether it takes its object first.
    pub instance: bool,
    /// The class that declares it, by its full name.
    pub declared_by: Vec<u8>,
}

/// The classes and functions of `text`, as `eval` takes it: with no opening tag. The first function runs the top-level
/// statements, and gives null where they end with no `return`.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower_script(file: &str, text: &[u8], compiled: Compiled) -> Result<Script, Unsupported> {
    lower_source(file, &[b"<?php ", text].concat(), mir::Expression::Null(mir::Type::Mixed), compiled)
}

/// The classes and functions of a PHP file, as `include` takes it. The first function runs the top-level statements, and
/// gives 1 where they end with no `return`.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower_file(file: &str, source: &[u8], compiled: Compiled) -> Result<Script, Unsupported> {
    let one = mir::Expression::Boxed(mir::Type::Int, Box::new(mir::Expression::Int(1)));

    lower_source(file, source, one, compiled)
}

fn lower_source(name: &str, source: &[u8], end: mir::Expression, compiled: Compiled) -> Result<Script, Unsupported> {
    let arena = LocalArena::new();
    let mut classes = Vec::new();
    let mut names = Vec::new();
    let mut newlines = Vec::new();
    let mut statements: &[Statement<'_>] = &[];
    let mut nested = Vec::new();
    let mut names_arguments = false;
    let mut read = vec![(name, source), (BUILT_IN, THROWABLE)];
    let mut place = 0;
    while let Some((file, source)) = read.get(place).copied() {
        let program = parse_file_content(&arena, FileId::new(file.as_bytes()), source);
        if program.has_errors() {
            return Err(Unsupported { file: file.to_owned(), offset: 0, construct: "A file that does not parse" });
        }
        let resolved = NameResolver::new(&arena).resolve(program);
        let unit = Unit { place, file, strict: 0, names: &resolved };
        find(program.statements.as_slice(), &unit, &mut classes);
        if place == 0 {
            nested = find_nested(Node::Program(program), &unit, &mut classes);
            // What an `if` declares of these, it declares where the program has none of the name.
            let mut types = Vec::new();
            super::guarded::find_types(Node::Program(program), false, &unit, &mut types);
            types.retain(|held| !(compiled.declared)(super::guarded::shown(held.full)));
            super::guarded::keep_types(types, &mut classes);
        }
        find_anonymous(Node::Program(program), &unit, &arena, &mut classes);
        names.push(resolved);
        let ends = source.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
        newlines.push(ends.map(|(at, _)| at).collect::<Vec<_>>());
        if place == 0 {
            statements = program.statements.as_slice();
            names_arguments = super::parameters::names_some(Node::Program(program));
            read.extend(extended::sources(&classes, &[(name, source)]).into_iter().map(|source| (BUILT_IN, source)));
        }
        place += 1;
    }
    // A declaration the program compiled is bound where its statement runs, and the text declares none of it.
    let mut compiled_declarations = HashMap::default();
    for held in &mut classes {
        let Some(node) = held.class.filter(|_| held.unit == 0) else {
            continue;
        };
        let hash = super::guarded::hash(source, node);
        if (compiled.declares)(hash) {
            compiled_declarations.insert(node.left_brace.start.offset, hash);
            // The file's own classes are those of unit 0.
            held.unit = 1;
        }
    }
    nested.retain(|&at| classes[at].unit == 0);
    extended::adopt(&mut classes);
    super::traits::adapt(&arena, &mut classes)?;
    // The class the top-level statements are written in, which no name finds.
    let top = classes.len();
    classes.push(Declared {
        file: name,
        strict: 0,
        name: b"",
        full: b"",
        unit: 0,
        members: &[],
        implements: Vec::new(),
        class: None,
        anonymous: None,
        parent: None,
        enumeration: None,
        traits: Vec::new(),
        is_trait: false,
        written: None,
        attributes: &[],
    });

    let built_in = classes.iter().enumerate().filter(|(_, held)| held.file == BUILT_IN && (compiled.class)(held.full));
    // A declaration the program compiled is made by its name, as a built-in class is.
    let bound = classes.iter().enumerate().filter(|(_, held)| {
        held.class.is_some_and(|node| compiled_declarations.contains_key(&node.left_brace.start.offset))
    });
    let foreign = built_in.chain(bound).map(|(at, _)| at).collect();
    let implemented = classes.iter().flat_map(|held| &held.implements);
    let interfaces = implemented.filter(|name| (compiled.interface)(name));
    let interfaces = interfaces.map(|name| name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase()).collect();
    let outside = super::Outside { classes: interfaces, ..Default::default() };
    let mut front = Front {
        file: name,
        class: top,
        text: top,
        reading: Vec::new(),
        classes,
        by_name: super::named::Named::default(),
        names,
        newlines,
        texts: read.iter().map(|(_, text)| *text).collect(),
        used: Vec::new(),
        called: Vec::new(),
        bound: top,
        script: true,
        widened: HashSet::default(),
        ending: HashMap::default(),
        kept: HashSet::default(),
        counting: HashMap::default(),
        traced: false,
        enclosing: super::Enclosing::default(),
        unsettled: Vec::new(),
        hook: None,
        static_starts: Vec::new(),
        static_locals: HashMap::default(),
        scoped: false,
        weighed: HashSet::default(),
        bounded: false,
        functions: statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::Function(function) => Some(function),
                _ => None,
            })
            .collect(),
        namespaces: super::magic::namespaces(statements),
        first: 1,
        slots: Vec::new(),
        made: HashSet::default(),
        closures: HashMap::default(),
        named: HashSet::default(),
        runs_text: false,
        computed: false,
        clones_any: false,
        reflects: false,
        makes_bare: false,
        mirrors: true,
        tells_docs: true,
        described: Vec::new(),
        computed_names: false,
        asked_whole: super::computed::Asked::default(),
        asked_constants: std::collections::BTreeSet::new(),
        evals: false,
        dumps: false,
        named_reads: std::cell::Cell::new(false),
        discarded: false,
        reference_call: false,
        unsets: HashSet::default(),
        rewritten: HashSet::default(),
        leaves_unset: std::cell::RefCell::default(),
        constants: super::constant::Declared { computed: true, ..Default::default() },
        bound_in: HashMap::default(),
        celled: std::cell::OnceCell::new(),
        taking_references: std::cell::OnceCell::new(),
        lets_go: std::cell::RefCell::default(),
        raises: false,
        unserializes: false,
        writes: compiled.writes,
        foreign,
        caught: Vec::new(),
        lambdas: Vec::new(),
        free: Vec::new(),
        signatures: if names_arguments { super::library::signatures(&arena) } else { HashMap::default() },
        // The interpreter passes each argument of a call of a value as it is.
        references: 0,
        writing_hook: None,
        late: HashSet::default(),
        compiled_declarations,
        running: HashMap::default(),
        never: HashSet::default(),
        later: nested,
        later_functions: Vec::new(),
        reached: HashSet::default(),
        asked: Vec::new(),
        made_by_name: Vec::new(),
        stubs: false,
        stubbing: None,
        outside,
    };
    front.find_functions_within(statements)?;
    let mut body = Body { returns: Some((mir::Type::Mixed, None)), ..Body::default() };
    let mut written = Vec::new();
    declare_assigned(&mut body, statements);
    let shared = declare_shared_at_top(&mut body, statements, &mut written);
    super::reference::declare_superglobals(&mut body, statements.iter().map(Node::Statement), &mut written);
    front.top_level(&mut body, statements, &mut written)?;
    let globals = body.names.iter().filter(|(name, local)| {
        name.starts_with(b"$") && name.as_slice() != b"$this" && body.locals.get(local.0) == Some(&mir::Type::Mixed)
    });
    let globals: Vec<_> = globals.map(|(name, local)| (name[1..].to_vec(), *local)).collect();
    // The array holds each global, so a register of its own would be a second holder of it.
    if let Some(first) = statements.first()
        && globals.len() > 1
        && body.names.contains_key(GLOBALS)
    {
        return front.refuse(first, "`$GLOBALS` beside a variable of the script");
    }
    if !globals.is_empty() {
        written.insert(0, mir::Statement::Global(globals));
    }
    let variables = body.names.iter();
    let variables = variables.map(|(name, local)| (name.strip_prefix(b"$").unwrap_or(name).to_vec(), *local));
    let mut variables: Vec<_> = variables.collect();
    variables.extend(shared.iter().map(|held| (held.name.clone(), held.initial)));
    let shared = shared.into_iter().map(|held| (held.name, held.holder)).collect();
    // The statements are written first, since a function they call takes its place after theirs. Each of their
    // variables starts as the code that runs them holds it, or null.
    let parameters = body.locals.len();
    let mut script = scripted(name.as_bytes(), parameters, body, written, end);
    script.parameters = 0;
    let top_functions = front.functions.len() - front.later_functions.len();
    let declared = front.functions.clone().into_iter().take(top_functions);
    let declared: Vec<_> =
        declared.map(|held| (held.name.value.to_vec(), front.function_of(top, held.name.value))).collect();
    let later_functions = front.later_functions.clone().into_iter();
    let later_functions =
        later_functions.map(|held| (held.name.value.to_vec(), front.function_of(top, held.name.value))).collect();
    let mut signatures: Vec<_> = front
        .functions
        .iter()
        .map(|held| {
            let name = held.name.value;
            (Vec::new(), name.to_vec(), super::parameters::signature(name, &held.parameter_list))
        })
        .collect();
    let (attributes, built) = front.written_attributes(statements, top)?;
    let declared: Vec<_> = declared.into_iter().chain(built).collect();
    // Code outside the text calls its classes by name, so each method is written whether or not the text calls it.
    let (mut made, mut methods) = (Vec::new(), Vec::new());
    for class in (0..front.classes.len()).filter(|&class| class != top) {
        front.declare_class(class, &mut made, &mut methods, &mut signatures)?;
    }
    let held = front.classes.iter().take(top).filter(|held| held.unit == 0 && held.is_trait);
    let traits = held.map(|held| held.full.to_vec()).collect();
    let mut listed = Vec::new();
    for class in (0..top).filter(|at| front.classes[*at].unit == 0) {
        listed.push(front.listed(class)?);
    }
    let (classes, mut functions) = front.program(Vec::new())?;
    // Each closure's object is called by name, as `__invoke`.
    for lambda::Lambda { class, invoke, taken: lambda_taken, .. } in std::mem::take(&mut front.lambdas) {
        let Some(held) = classes.get(class.0) else {
            continue;
        };
        made.push((class, None, Vec::new(), Vec::new()));
        let name = b"__invoke".to_vec();
        let declared_by = held.name.clone();
        signatures.push((declared_by.clone(), name.clone(), super::parameters::taken_signature(&name, &lambda_taken)));
        methods.push(Declaring { class, name, function: invoke, visibility: 0, instance: true, declared_by });
    }
    let caught = std::mem::take(&mut front.caught);
    let mut later = Vec::new();
    for class in front.later.clone() {
        later.push(front.use_class(class)?);
    }
    script.body.splice(0..0, std::mem::take(&mut front.static_starts));
    functions.insert(0, script);

    let described = front.described();
    let interfaces = front.interfaces().filter(|held| !held.name.is_empty());
    let interfaces = interfaces.map(|held| (held.name, held.above)).collect();
    Ok(Script {
        classes,
        functions,
        declared,
        made,
        interfaces,
        traits,
        listed,
        methods,
        signatures,
        variables,
        shared,
        caught,
        attributes,
        described,
        later,
        later_functions,
    })
}

impl Front<'_> {
    /// The methods and static properties of the class in PHP's order: its own, then each parent's, then what its
    /// interfaces declare and it does not.
    fn listed(&self, class: usize) -> Result<Listed, Unsupported> {
        let mut chain = vec![class];
        let mut at = class;
        while let Some(parent) = self.parent_of(at)? {
            chain.push(parent);
            at = parent;
        }
        let interfaces = self.closure(class).into_iter().filter(|held| !chain.contains(held));
        let interfaces: Vec<_> = interfaces.collect();
        let (mut methods, mut statics) = (Vec::new(), Vec::new());
        let (mut seen, mut held_statics) = (HashSet::default(), HashSet::default());
        for &held in chain.iter().chain(&interfaces) {
            let declared_by = self.classes[held].full.to_vec();
            let mut members = self.members_of(held);
            // A class's own members go before those of the traits it uses.
            members.sort_by_key(|(text, _)| *text != held);
            for (_, member) in members {
                match member {
                    ClassLikeMember::Method(method) => {
                        let name = method.name.value;
                        if seen.insert(name.to_ascii_lowercase()) {
                            let visibility = visibility(method.modifiers.iter());
                            methods.push((name.to_vec(), visibility, declared_by.clone()));
                        }
                    }
                    ClassLikeMember::Property(Property::Plain(property))
                        if property.modifiers.iter().any(Modifier::is_static) =>
                    {
                        let visibility = visibility(property.modifiers.iter());
                        for item in property.items.iter() {
                            let name = match item {
                                PropertyItem::Abstract(item) => item.variable.name,
                                PropertyItem::Concrete(item) => item.variable.name,
                            };
                            let name = name.strip_prefix(b"$").unwrap_or(name);
                            if held_statics.insert(name.to_vec()) {
                                statics.push((name.to_vec(), visibility, declared_by.clone()));
                            }
                        }
                    }
                    _ => {}
                }
            }
            if self.classes[held].enumeration.is_some() {
                let backed =
                    self.cases_of(held).first().is_some_and(|case| matches!(case.item, EnumCaseItem::Backed(_)));
                let own: &[&[u8]] = if backed { &[b"cases", b"from", b"tryFrom"] } else { &[b"cases"] };
                methods.extend(own.iter().map(|name| (name.to_vec(), 0, declared_by.clone())));
            }
        }

        Ok(Listed { class: self.classes[class].full.to_vec(), methods, statics })
    }
}

impl<'program> Front<'program> {
    /// Whether the property starts as null: a text's, with no default, held as a value of any type. PHP throws where one
    /// with a type is read before it is set, and a text reads null there.
    pub(super) fn starts_null(&self, property: &Field<'_>) -> bool {
        self.script && property.default.is_none() && property.kind.0 == mir::Type::Mixed
    }

    /// Each case's object holding its `name`, and its `value` where every case writes one out, or none for a class that
    /// is no enum.
    pub(super) fn case_fields(&self, declared: usize) -> Option<CaseFields> {
        let cases = self.cases_of(declared);
        if cases.is_empty() {
            return None;
        }
        let value = |case: &EnumCase<'_>| match &case.item {
            EnumCaseItem::Backed(item) => match item.value {
                Expression::Literal(Literal::String(text)) => {
                    text.value.map(|text| (mir::Type::Text, mir::CaseValue::Text(text.to_vec())))
                }
                Expression::Literal(Literal::Integer(number)) => number
                    .value
                    .and_then(|number| i64::try_from(number).ok())
                    .map(|number| (mir::Type::Int, mir::CaseValue::Int(number))),
                _ => None,
            },
            _ => None,
        };
        let values: Option<Vec<_>> = cases.iter().map(|case| value(case)).collect();
        let property = |name: &[u8]| {
            let declared_by = self.classes[declared].full.to_vec();

            let (written, takes) = (Vec::new(), Vec::new());

            mir::Property {
                name: name.to_vec(),
                visibility: 0,
                declared_by,
                written,
                takes,
                state: 0,
                writers: 0,
                nullable: false,
                strict: false,
                word: None,
                set: None,
            }
        };
        let mut fields = vec![mir::Type::Text];
        let mut properties = vec![property(b"name")];
        if let Some((kind, _)) = values.as_ref().and_then(|values| values.first()) {
            fields.push(*kind);
            properties.push(property(b"value"));
        }
        let held = cases.iter().enumerate().map(|(index, case)| {
            let name = mir::CaseValue::Text(case.item.name().value.to_vec());
            let value = values.as_ref().and_then(|values| values.get(index)).map(|(_, value)| value.clone());

            std::iter::once(name).chain(value).collect()
        });

        Some((fields, held.collect(), properties))
    }

    /// Adds each function written anywhere but at the file's top to the functions, after those at the top.
    fn find_functions_within(&mut self, statements: &'program [Statement<'program>]) -> Result<(), Unsupported> {
        let mut within = Vec::new();
        for statement in statements {
            find_functions_within(Node::Statement(statement), &mut within);
        }
        for function in within {
            if self
                .functions
                .iter()
                .any(|held| held.name.value == function.name.value && held.span() == function.span())
            {
                continue;
            }
            if self.functions.iter().any(|held| held.name.value.eq_ignore_ascii_case(function.name.value)) {
                return self.refuse(function, "A function declared in two places");
            }
            self.functions.push(function);
            self.later_functions.push(function);
        }

        Ok(())
    }

    /// Declares the function written inside a block or a function, as its statement runs.
    pub(super) fn declare_function_now(&self, node: &Function<'_>) -> Option<mir::Statement> {
        let at = self.later_functions.iter().position(|held| held.span() == node.span())?;

        Some(declaring(self.later.len() + at))
    }

    /// Binds a class the program compiled, as its statement runs.
    pub(super) fn bind_now(&self, node: &Class<'_>) -> Option<mir::Statement> {
        let hash = *self.compiled_declarations.get(&node.left_brace.start.offset)?;
        let hash = mir::Expression::Int(hash.cast_signed());
        let passed = vec![super::boxed(mir::Type::Int, hash)];

        Some(mir::Statement::Evaluate(mir::Expression::Runtime("sharp_bind_class", mir::Type::Mixed, passed)))
    }

    /// Declares the class written inside a block or a function, as its statement runs.
    pub(super) fn declare_now(&self, node: &Class<'_>) -> Option<mir::Statement> {
        let written = |class: &usize| self.classes[*class].class.is_some_and(|held| held.left_brace == node.left_brace);
        self.later.iter().position(written).map(declaring).or_else(|| self.bind_now(node))
    }

    /// Writes what each method of a class the text declares runs.
    fn declare_class(
        &mut self,
        class: usize,
        made: &mut Vec<Made>,
        methods: &mut Vec<Declaring>,
        signatures: &mut Vec<(Vec<u8>, Vec<u8>, Vec<u8>)>,
    ) -> Result<(), Unsupported> {
        let declared = &self.classes[class];
        // A class written in place of a built-in one is the text's to declare where no program compiled it.
        let written = extended::stands_for_built_in(declared.full) && !self.foreign.contains(&class);
        if (declared.unit != 0 && !written) || (!declared.is_class() && declared.enumeration.is_none()) {
            return Ok(());
        }
        let has_objects = declared.class.is_some_and(|node| !node.modifiers.iter().any(Modifier::is_abstract));
        let id = self.use_class(class)?;
        let constructor = has_objects.then(|| {
            self.made.insert(class);
            self.function_of(class, NEW)
        });
        let parent = self.parent_of(class)?.map_or_else(Vec::new, |parent| self.classes[parent].full.to_vec());
        made.push((id, constructor, parent, self.above(class)));
        let mut seen = HashSet::default();
        let mut at = Some(class);
        while let Some(held) = at {
            for (_, member) in self.members_of(held) {
                let ClassLikeMember::Method(method) = member else {
                    continue;
                };
                let name = method.name.value;
                if method.is_abstract() || name.eq_ignore_ascii_case(CONSTRUCTOR) {
                    continue;
                }
                if !seen.insert(name.to_ascii_lowercase()) {
                    continue;
                }
                let Some((holder, held)) = self.method_of(class, name) else {
                    continue;
                };
                let visibility = held.modifiers.iter().find_map(|modifier| match modifier {
                    Modifier::Private(_) => Some(2),
                    Modifier::Protected(_) => Some(1),
                    _ => None,
                });
                let written = self.method_written(holder, held);
                let taken = super::parameters::signature(&written, &held.parameter_list);
                signatures.push((self.classes[class].full.to_vec(), name.to_vec(), taken));
                methods.push(Declaring {
                    class: id,
                    name: name.to_vec(),
                    function: self.function_bound(holder, name, class),
                    visibility: visibility.unwrap_or(0),
                    instance: !held.modifiers.iter().any(Modifier::is_static),
                    declared_by: self.classes[holder].full.to_vec(),
                });
            }
            at = self.parent_of(held)?;
        }

        self.declare_hooks(class, id, methods)
    }

    /// A script's `new` of a class it does not declare, which the program finds by its name while it runs.
    pub(super) fn foreign_new(
        &mut self,
        body: &mut Body,
        new: &Instantiation<'_>,
    ) -> Result<Option<(mir::Expression, mir::Type)>, Unsupported> {
        if let Some(word) = self.scope_word(new.class) {
            let made = self.new_by_name(body, new, word)?;

            return Ok(Some((self.sited(new, made), mir::Type::Mixed)));
        }
        // `new $class`, or of any other value, finds the class while the program runs.
        if !matches!(
            new.class,
            Expression::Identifier(_)
                | Expression::Self_(_)
                | Expression::Static(_)
                | Expression::Parent(_)
                | Expression::AnonymousClass(_)
        ) {
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
            let class = self.value_of(body, new.class, mir::Type::Mixed)?;
            let made = self.new_of(body, new, class)?;
            // Compiled code gives an exception its place as `throw new` does.
            let made = if self.script {
                self.sited(new, made)
            } else {
                let site = mir::Site { file: self.file.to_owned(), line: self.line_of(new) };
                mir::Expression::At(site, Box::new(made))
            };

            return Ok(Some((made, mir::Type::Mixed)));
        }
        let Expression::Identifier(class) = new.class else {
            return Ok(None);
        };
        if !self.script
            && let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit))
            && self.late.contains(&full_name(unit, class).to_ascii_lowercase())
        {
            let named = full_name(unit, class);
            // Its object is found, and its methods are called, by name.
            (self.runs_text, self.raises) = (true, true);
            self.reach_late(named)?;
            let name = mir::Expression::Text(named.to_vec());
            let made = self.new_of(body, new, super::boxed(mir::Type::Text, name))?;

            return Ok(Some((made, mir::Type::Mixed)));
        }
        if !self.script || self.class_at(class).is_some_and(|declared| !self.foreign.contains(&declared)) {
            return Ok(None);
        }
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return Ok(None);
        };
        let class = full_name(unit, class);
        let made = self.new_by_name(body, new, class)?;

        Ok(Some((self.sited(new, made), mir::Type::Mixed)))
    }

    /// The `new` of the class a value gives while the program runs, which is its name or an object of it.
    pub(super) fn new_of(
        &mut self,
        body: &mut Body,
        new: &Instantiation<'_>,
        class: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        let written = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());
        if super::parameters::ordered_by_name(written) {
            let spread = super::boxed(mir::Type::Array, self.spread_arguments(body, written)?);
            (self.runs_text, self.raises) = (true, true);

            return Ok(mir::Expression::Runtime("sharp_new_spread", mir::Type::Mixed, vec![class, spread]));
        }
        let mut passed = vec![class];
        for argument in written {
            passed.push(self.value_of(body, argument.value(), mir::Type::Mixed)?);
        }

        Ok(mir::Expression::Runtime("sharp_new_of", mir::Type::Mixed, passed))
    }

    /// The `new` of the class the program finds by its name, whose arguments the runtime orders where the call names or
    /// spreads one.
    fn new_by_name(
        &mut self,
        body: &mut Body,
        new: &Instantiation<'_>,
        class: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let written = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());
        let spreads = |argument: &Argument<'_>| matches!(argument, Argument::Positional(one) if one.ellipsis.is_some());
        if names_one(written) || written.iter().any(spreads) {
            let name = super::boxed(mir::Type::Text, mir::Expression::Text(class.to_vec()));
            let spread = super::boxed(mir::Type::Array, self.spread_arguments(body, written)?);
            (self.runs_text, self.raises) = (true, true);

            return Ok(mir::Expression::Runtime("sharp_new_spread", mir::Type::Mixed, vec![name, spread]));
        }
        let arguments: Vec<_> = written.iter().map(|argument| argument.value()).collect();
        let (made, _) = self.named_call(body, "sharp_new", &[class], &arguments)?;

        Ok(made)
    }

    /// What a script's `new` made, with the file and line of the `new` where it is an exception.
    pub(super) fn sited(&self, node: &impl HasSpan, made: mir::Expression) -> mir::Expression {
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = mir::Expression::Int(i64::from(self.line_of(node)));
        let passed = vec![made, super::boxed(mir::Type::Text, file), super::boxed(mir::Type::Int, line)];

        mir::Expression::Runtime("sharp_sited", mir::Type::Mixed, passed)
    }

    /// A script's `try`, whose `catch`es take an exception by its class's name while it runs.
    pub(super) fn script_attempt(&mut self, body: &mut Body, attempt: &Try<'_>) -> Result<mir::Statement, Unsupported> {
        let tried = self.statements(body, attempt.block.statements.as_slice())?;
        let mut catches = Vec::new();
        for clause in attempt.catch_clauses.iter() {
            let mut named = Vec::new();
            self.named_by(&clause.hint, &mut named)?;
            // A `catch` of `Throwable` takes every exception, and names none.
            let every = named.iter().any(|name| name.eq_ignore_ascii_case(b"Throwable"));
            let mut types = Vec::new();
            for name in named.into_iter().filter(|_| !every) {
                types.push(self.caught.len() as u64);
                self.caught.push(name);
            }
            let local = match &clause.variable {
                Some(variable) => Some(self.store(body, clause, variable.name, (mir::Type::Mixed, None))?),
                None => None,
            };
            let taken = self.statements(body, clause.block.statements.as_slice())?;
            catches.push(mir::Catch { types, plain: Vec::new(), local, body: taken });
        }
        let finally = match &attempt.finally_clause {
            Some(clause) => self.statements(body, clause.block.statements.as_slice())?,
            None => Vec::new(),
        };

        Ok(mir::Statement::Try { body: tried, catches, finally })
    }

    /// The names of the classes a script's `catch` names.
    fn named_by(&self, hint: &Hint<'_>, named: &mut Vec<Vec<u8>>) -> Result<(), Unsupported> {
        match hint {
            Hint::Parenthesized(inner) => self.named_by(inner.hint, named),
            Hint::Union(union) => {
                self.named_by(union.left, named)?;
                self.named_by(union.right, named)
            }
            Hint::Identifier(name) => {
                let unit = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit));
                let Some(unit) = unit else {
                    return self.refuse(hint, "A `catch` in no file");
                };
                named.push(full_name(unit, name).to_vec());

                Ok(())
            }
            _ => self.refuse(hint, "A `catch` of this type"),
        }
    }

    /// Writes the statements at a file's top, those in its namespaces among them.
    fn top_level(
        &mut self,
        body: &mut Body,
        statements: &[Statement<'_>],
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        for statement in statements {
            match statement {
                Statement::Class(node) => written.extend(self.bind_now(node)),
                Statement::Interface(_) | Statement::Function(_) => {}
                Statement::Enum(_) | Statement::Trait(_) => {}
                Statement::Use(_) | Statement::Declare(_) => {}
                Statement::HaltCompiler(_) => break,
                // A script's top-level variables are its globals already.
                Statement::Global(_) => {}
                Statement::Namespace(namespace) => {
                    self.top_level(body, namespace.statements().as_slice(), written)?;
                }
                _ => self.statement(body, statement, written)?,
            }
        }

        Ok(())
    }

    /// A call of a function the script declares, or none where it declares no function of the name.
    pub(super) fn script_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Option<(mir::Expression, mir::Type)>, Unsupported> {
        let at_top = self.functions.len() - self.later_functions.len();
        let mut declared = self.functions.iter().copied().take(at_top);
        let Some(function) = declared.find(|one| one.name.value.eq_ignore_ascii_case(name)) else {
            return Ok(None);
        };
        let parameters = &function.parameter_list.parameters;
        let mut arguments = arguments.to_vec();
        self.drop_unread(body, &mut arguments, parameters.len());
        if arguments.len() > parameters.len() {
            return self.refuse(expression, "A call with more arguments than parameters");
        }
        let mut passed = Vec::with_capacity(parameters.len());
        let from = body.back.len();
        for (place, parameter) in parameters.iter().enumerate() {
            let referenced = parameter.ampersand.is_some();
            passed.push(match (arguments.get(place), parameter.default_value.as_ref()) {
                (Some(argument), _) if referenced => {
                    self.referenced_argument(body, parameter, argument, false, UNTOLD)?
                }
                (Some(argument), _) => self.value_of(body, argument, mir::Type::Mixed)?,
                (None, Some(default)) => {
                    let value = self.value_of(body, default.value, mir::Type::Mixed)?;
                    if referenced { Self::referenced_default(value, mir::Type::Mixed) } else { value }
                }
                (None, None) => return self.refuse(expression, "A call with fewer arguments than parameters"),
            });
        }
        let Some(top) = self.classes.iter().position(|declared| declared.name.is_empty()) else {
            return self.refuse(expression, "A call outside a script");
        };
        let id = self.function_of(top, function.name.value);

        let mut call = mir::Expression::Call(id, passed);
        if arguments.len() < parameters.len() {
            call = mir::Expression::Gave(arguments.len(), Box::new(call));
        }

        Ok(Some((Self::written_back(body, from, call), mir::Type::Mixed)))
    }

    /// Drops the arguments past a text's `taken` parameters, where each one only reads a value.
    pub(super) fn drop_unread(&self, body: &Body, arguments: &mut Vec<&Expression<'_>>, taken: usize) {
        if self.script && arguments.get(taken..).is_some_and(|extra| extra.iter().all(|one| unread(body, one))) {
            arguments.truncate(taken);
        }
    }

    /// The arguments of a call without those [`Front::drop_unread`] drops.
    pub(super) fn without_unread<'argument>(
        &self,
        body: &Body,
        arguments: &'argument [Argument<'argument>],
        taken: usize,
    ) -> &'argument [Argument<'argument>] {
        let only_read = |argument: &Argument<'_>| matches!(argument, Argument::Positional(one) if one.ellipsis.is_none() && unread(body, one.value));
        match arguments.split_at_checked(taken) {
            Some((kept, extra)) if self.script && extra.iter().all(only_read) => kept,
            _ => arguments,
        }
    }

    /// What a chain of entries and properties holds, or null where a step is not there, as `isset` and `??` read one.
    /// None for what is no such chain.
    pub(super) fn look(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let mut steps = Vec::new();
        let mut held = expression;
        loop {
            held = match held {
                Expression::ArrayAccess(access) => {
                    steps.push(Step::Key(access.index));
                    access.array
                }
                Expression::Access(Access::Property(access)) => match &access.property {
                    ClassLikeMemberSelector::Identifier(name) => {
                        steps.push(Step::Property(name.value));
                        access.object
                    }
                    _ => return Ok(None),
                },
                _ => break,
            };
        }
        if steps.is_empty() {
            return Ok(None);
        }
        let mut passed = vec![self.quiet_value(body, held, mir::Type::Mixed)?];
        for step in steps.into_iter().rev() {
            let (property, key) = match step {
                Step::Key(index) => (false, self.value_of(body, index, mir::Type::Mixed)?),
                Step::Property(name) => (true, super::boxed(mir::Type::Text, mir::Expression::Text(name.to_vec()))),
            };
            passed.push(super::boxed(mir::Type::Bool, mir::Expression::Bool(property)));
            passed.push(key);
        }

        Ok(Some(mir::Expression::Runtime("sharp_look", mir::Type::Mixed, passed)))
    }

    /// Whether a script's `isset` of the values holds: each one is there and not null.
    pub(super) fn script_isset<'argument>(
        &mut self,
        body: &mut Body,
        values: impl Iterator<Item = &'argument Expression<'argument>>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut all = None;
        for value in values {
            // An entry of a variable that is an array is looked up once, with no look along a chain.
            if let Expression::ArrayAccess(access) = value
                && let Expression::Variable(Variable::Direct(variable)) = access.array
                && body.set.contains(variable.name)
                && body.names.get(variable.name).is_some_and(|local| body.locals[local.0] == mir::Type::Array)
            {
                let array = Box::new(self.quiet_value(body, access.array, mir::Type::Array)?);
                let key = Box::new(self.value_of(body, access.index, mir::Type::Mixed)?);
                let set = mir::Expression::ArrayIsset(array, key);
                all = Some(match all {
                    Some(before) => mir::Expression::And(Box::new(before), Box::new(set)),
                    None => set,
                });
                continue;
            }
            let held = match self.look(body, value)? {
                Some(held) => held,
                None => self.quiet_value(body, value, mir::Type::Mixed)?,
            };
            let null = Box::new(mir::Expression::IsNull(Box::new(held)));
            let set = mir::Expression::Unary(mir::Unary::Not, null);
            all = Some(match all {
                Some(before) => mir::Expression::And(Box::new(before), Box::new(set)),
                None => set,
            });
        }

        Ok(all.unwrap_or(mir::Expression::Bool(true)))
    }

    /// Whether a script's `empty` of the value holds: it is not there, or it is false as a condition.
    pub(super) fn script_empty(
        &mut self,
        body: &mut Body,
        value: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let held = match self.look(body, value)? {
            Some(held) => held,
            None => self.quiet_value(body, value, mir::Type::Mixed)?,
        };
        let truth = mir::Expression::Cast(mir::Type::Bool, Box::new(held));

        Ok(mir::Expression::Unary(mir::Unary::Not, Box::new(truth)))
    }

    /// Makes each variable a `global` statement of the function's body names the global of its name, from the body's
    /// start. It gives the other statements. A `global` after its variable is named is refused, and so is one in a
    /// block whose variable the body names outside the statements the `global` leads.
    pub(super) fn leading_globals<'block, 'arena>(
        &self,
        body: &mut Body,
        statements: &'block [Statement<'arena>],
        written: &mut Vec<mir::Statement>,
    ) -> Result<Vec<&'block Statement<'arena>>, Unsupported> {
        let mut names = Vec::new();
        let mut rest = Vec::with_capacity(statements.len());
        let mut before = Vec::new();
        // A generator's frame leaves at a `yield`, which gives no global back.
        let pauses = statements.iter().any(|one| super::generator::yields(Node::Statement(one)));
        for statement in statements {
            let Statement::Global(global) = statement else {
                super::scope::variables(Node::Statement(statement), &mut before);
                rest.push(statement);
                continue;
            };
            for variable in global.variables.iter() {
                let Variable::Direct(variable) = variable else {
                    return self.refuse(statement, "A `global` of a computed name");
                };
                if body.shared.contains_key(variable.name) || body.scope.is_some() {
                    return self.refuse(statement, "A `global` held by reference");
                }
                if pauses {
                    return self.refuse(statement, "A `global` in a generator");
                }
                if before.iter().any(|name| name == variable.name) {
                    return self.refuse(statement, "A `global` of a variable the function has named");
                }
                let local = if let Some(local) = body.names.get(variable.name) {
                    *local
                } else {
                    let local = body.temporary((mir::Type::Mixed, None));
                    body.names.insert(variable.name.to_vec(), local);
                    local
                };
                if body.locals.get(local.0) != Some(&mir::Type::Mixed) {
                    return self.refuse(statement, "A `global` parameter");
                }
                body.set.remove(variable.name);
                let name = variable.name.strip_prefix(b"$").unwrap_or(variable.name);
                names.push((name.to_vec(), local));
            }
        }
        let mut nested = Vec::new();
        for statement in statements {
            nested_globals(Node::Statement(statement), &mut nested);
        }
        for (variable, _) in &nested {
            let name = variable.name;
            if body.names.contains_key(name) && names.iter().any(|(held, _)| held.as_slice() == &name[1..]) {
                continue;
            }
            // Every mention has to stand where a `global` of the name leads it, or it would read the global there.
            let led = nested.iter().filter(|(other, _)| other.name == name);
            let led: usize =
                led.map(|(_, block)| block.iter().map(|one| mentions(Node::Statement(one), name)).sum::<usize>()).sum();
            let all: usize = statements.iter().map(|one| mentions(Node::Statement(one), name)).sum();
            if led != all || body.names.contains_key(name) || body.shared.contains_key(name) || body.scope.is_some() {
                return self.refuse(&statements[0], "A `global` of a variable the function has named");
            }
            if pauses {
                return self.refuse(&statements[0], "A `global` in a generator");
            }
            let local = body.temporary((mir::Type::Mixed, None));
            body.names.insert(name.to_vec(), local);
            names.push((name[1..].to_vec(), local));
        }
        body.globals.extend(names.iter().map(|(name, _)| [b"$".as_slice(), name].concat()));
        let mut read = Vec::new();
        for statement in statements {
            super::scope::variables(Node::Statement(statement), &mut read);
        }
        if let Some(statement) = statements.first()
            && read.iter().any(|name| name == GLOBALS)
        {
            if !names.is_empty() {
                return self.refuse(statement, "`$GLOBALS` beside a `global`");
            }
            if pauses {
                return self.refuse(statement, "`$GLOBALS` in a generator");
            }
            let local = body.temporary((mir::Type::Mixed, None));
            body.names.insert(GLOBALS.to_vec(), local);
            names.push((GLOBALS[1..].to_vec(), local));
        }
        if !names.is_empty() {
            written.push(mir::Statement::Global(names));
        }

        Ok(rest)
    }

    /// A script's `unset` of a variable, or of an entry an array in a variable holds.
    pub(super) fn script_unset(
        &mut self,
        body: &mut Body,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let mut keys = Vec::new();
        let mut held = value;
        while let Expression::ArrayAccess(access) = held {
            keys.push(access.index);
            held = access.array;
        }
        let Expression::Variable(Variable::Direct(variable)) = held else {
            return self.refuse(value, "`unset` of more than a variable or its entry");
        };
        // A variable held by reference takes a shared value of its own, so the one it was bound to stays.
        if keys.is_empty() && body.shared.contains_key(variable.name) {
            return self.variable_unset(body, value);
        }
        let local = self.store(body, held, variable.name, (mir::Type::Mixed, None))?;
        if keys.is_empty() {
            body.set.remove(variable.name);
            let unset = mir::Expression::Runtime("sharp_unset", mir::Type::Mixed, Vec::new());

            return Ok(mir::Statement::Set(local, unset));
        }
        let mut passed = vec![mir::Expression::Local(local)];
        for key in keys.into_iter().rev() {
            passed.push(self.value_of(body, key, mir::Type::Mixed)?);
        }
        let left = mir::Expression::Runtime("sharp_unset_path", mir::Type::Mixed, passed);

        Ok(mir::Statement::Set(local, left))
    }

    /// A script's `??=`, or a `+=` and its like on an array's entry, whose key runs once. None writes `??=`. A `??=`
    /// runs its right side only where the target is not there.
    pub(super) fn script_assign(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        target: &Expression<'_>,
        operator: Option<Option<mir::Binary>>,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let coalesced = |held| mir::Expression::IsNull(Box::new(held));
        if let Expression::Variable(Variable::Direct(variable)) = target {
            let held = self.quiet_value(body, target, mir::Type::Mixed)?;
            let value = self.value_of(body, value, mir::Type::Mixed)?;
            let local = self.store(body, target, variable.name, (mir::Type::Mixed, None))?;
            let then = vec![mir::Statement::Set(local, value)];

            return Ok(mir::Statement::If { condition: coalesced(held), then, otherwise: Vec::new() });
        }
        let (place, Some(key)) = self.write_entry(body, target)? else {
            return self.refuse(node, "This assignment to an array's entry");
        };
        let mir::Place::Local(array) = place else {
            return self.refuse(node, "This assignment to an array's entry");
        };
        let held = body.temporary((mir::Type::Mixed, None));
        let read = vec![
            mir::Expression::Local(array),
            super::boxed(mir::Type::Bool, mir::Expression::Bool(false)),
            mir::Expression::Local(held),
        ];
        let current = mir::Expression::Runtime("sharp_look", mir::Type::Mixed, read);
        let write = |written| mir::Statement::ArraySet(mir::Place::Local(array), mir::Expression::Local(held), written);
        let written = match operator {
            None => {
                let value = self.value_of(body, value, mir::Type::Mixed)?;
                mir::Statement::If { condition: coalesced(current), then: vec![write(value)], otherwise: Vec::new() }
            }
            Some(operator) => {
                let operand = self.value(body, value)?;
                let (result, kind) = self.combined(node, operator, (current, mir::Type::Mixed), operand)?;
                write(super::boxed(kind, result))
            }
        };

        Ok(mir::Statement::If {
            condition: mir::Expression::Bool(true),
            then: vec![mir::Statement::Set(held, key), written],
            otherwise: Vec::new(),
        })
    }

    /// The word a script's own statements name the class of the code that runs them by.
    fn scope_word(&self, class: &Expression<'_>) -> Option<&'static [u8]> {
        if !self.script || !self.classes[self.class].name.is_empty() {
            return None;
        }
        match class {
            Expression::Self_(_) => Some(b"self"),
            Expression::Static(_) => Some(b"static"),
            Expression::Parent(_) => Some(b"parent"),
            _ => None,
        }
    }

    /// A script's `self::class` and the like, which name a class only while it runs.
    pub(super) fn scope_class(&self, access: &ClassConstantAccess<'_>) -> Option<mir::Expression> {
        let word = self.scope_word(access.class)?;
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return None;
        };
        let word = mir::Expression::Text(word.to_vec());

        name.value
            .eq_ignore_ascii_case(b"class")
            .then(|| mir::Expression::Runtime("sharp_class_name", mir::Type::Mixed, vec![word]))
    }

    /// Whether the name is of a class of the program, which no file declares.
    pub(super) fn names_program_class(&self, class: &mago_syntax::cst::Identifier<'_>) -> bool {
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return false;
        };
        let full = full_name(unit, class);
        let full = full.strip_prefix(b"\\").unwrap_or(full).to_ascii_lowercase();

        self.outside.classes.contains(&full)
    }

    /// A script's call of a static method on a class it does not declare.
    pub(super) fn foreign_static(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<Option<(mir::Expression, Option<Kind>)>, Unsupported> {
        let Expression::Call(Call::StaticMethod(call)) = expression else {
            return Ok(None);
        };
        if let (Some(word), ClassLikeMemberSelector::Identifier(method)) = (self.scope_word(call.class), &call.method) {
            let mut passed = vec![mir::Expression::Text(word.to_vec()), mir::Expression::Text(method.value.to_vec())];
            for argument in call.argument_list.arguments.iter() {
                passed.push(self.value_of(body, argument.value(), mir::Type::Mixed)?);
            }
            let called = mir::Expression::Runtime("sharp_call_scoped", mir::Type::Mixed, passed);

            return Ok(Some((called, Some((mir::Type::Mixed, None)))));
        }
        // `$class::method()`, or of any other value, finds the class while the program runs.
        if !self.script
            && !matches!(
                call.class,
                Expression::Identifier(_) | Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_)
            )
            && let ClassLikeMemberSelector::Identifier(method) = &call.method
        {
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
            let class = self.value_of(body, call.class, mir::Type::Mixed)?;
            let name = super::boxed(mir::Type::Text, mir::Expression::Text(method.value.to_vec()));
            let pair = [class, name].map(mir::Item::Next);
            let pair = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
            let called = self.spread_call(body, pair, call.argument_list.arguments.as_slice())?;

            return Ok(Some((called, Some((mir::Type::Mixed, None)))));
        }
        let (Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) = (call.class, &call.method)
        else {
            return Ok(None);
        };
        // Plain package code calls a static method of the program's own class by its name, as it makes one by it.
        let stub = self.stubs && !self.script && self.class_at(class).is_none() && self.names_program_class(class);
        if !(self.script || stub) || self.class_at(class).is_some() || self.written_above(call.class).is_some() {
            return Ok(None);
        }
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return Ok(None);
        };
        let class = full_name(unit, class);
        if stub {
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
            self.made_by_name.push(class.strip_prefix(b"\\").unwrap_or(class).to_ascii_lowercase());
        }
        if super::parameters::ordered_by_name(call.argument_list.arguments.as_slice()) {
            let name = [class, b"::", method.value].concat();
            let callee = super::boxed(mir::Type::Text, mir::Expression::Text(name));
            let ordered = self.spread_call(body, callee, call.argument_list.arguments.as_slice())?;

            return Ok(Some((ordered, Some((mir::Type::Mixed, None)))));
        }
        let arguments: Vec<_> = call.argument_list.arguments.iter().map(|argument| argument.value()).collect();
        let (called, kind) = self.named_call(body, "sharp_call_static", &[class, method.value], &arguments)?;

        Ok(Some((called, Some((kind, None)))))
    }

    /// The class and the accessor of a script's static property of a class it does not declare, which the program finds
    /// by their names while it runs.
    fn foreign_static_property(&self, access: &Access<'_>, set: bool) -> Option<(Vec<u8>, Vec<u8>)> {
        let Access::StaticProperty(access) = access else {
            return None;
        };
        let (Expression::Identifier(class), Variable::Direct(variable)) = (access.class, &access.property) else {
            return None;
        };
        let stub = self.stubs && !self.script && self.names_program_class(class);
        if !(self.script || stub) || self.class_at(class).is_some() || self.written_above(access.class).is_some() {
            return None;
        }
        let unit = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit))?;
        let name = variable.name.strip_prefix(b"$").unwrap_or(variable.name);
        let accessor = [STATIC_PROPERTY, name, if set { b"=" } else { b"" }].concat();

        Some((full_name(unit, class).to_vec(), accessor))
    }

    /// A script's read of a static property of a class it does not declare.
    pub(super) fn foreign_static_read(
        &mut self,
        body: &mut Body,
        access: &Access<'_>,
    ) -> Result<Option<(mir::Expression, mir::Type)>, Unsupported> {
        let Some((class, accessor)) = self.foreign_static_property(access, false) else {
            return Ok(None);
        };

        Ok(Some(self.named_call(body, "sharp_call_static", &[&class, &accessor], &[])?))
    }

    /// A script's write to a static property of a class it does not declare: `=` where there is no operator, else the
    /// operator over what the property holds and the value, or 1 where `++` and `--` write none.
    pub(super) fn foreign_static_write(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        operator: Option<Option<mir::Binary>>,
        value: Option<&Expression<'_>>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::Access(access) = target else {
            return Ok(None);
        };
        let Some((class, accessor)) = self.foreign_static_property(access, true) else {
            return Ok(None);
        };
        let operand = match value {
            Some(value) => self.value(body, value)?,
            None => (mir::Expression::Int(1), mir::Type::Int),
        };
        let written = match operator {
            None => operand,
            Some(operator) => {
                let current = self.foreign_static_read(body, access)?;
                let Some(current) = current else {
                    return Ok(None);
                };
                self.combined(target, operator, current, operand)?
            }
        };
        let given = [mir::Expression::Text(class), mir::Expression::Text(accessor), super::boxed(written.1, written.0)];

        Ok(Some(mir::Statement::Evaluate(mir::Expression::Runtime(
            "sharp_call_static",
            mir::Type::Mixed,
            given.into(),
        ))))
    }

    /// A call of what the script does not declare, which the program finds by its name while it runs.
    pub(super) fn named_call(
        &mut self,
        body: &mut Body,
        symbol: &'static str,
        names: &[&[u8]],
        arguments: &[&Expression<'_>],
    ) -> Result<(mir::Expression, mir::Type), Unsupported> {
        let mut passed: Vec<_> = names.iter().map(|name| mir::Expression::Text(name.to_vec())).collect();
        for argument in arguments {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        Ok((mir::Expression::Runtime(symbol, mir::Type::Mixed, passed), mir::Type::Mixed))
    }

    /// The names of the classes an object of the declared type may be of, joined by `|`, or nothing where the type
    /// takes any object or none.
    pub(super) fn script_classes(&self, hint: Option<&Hint<'_>>) -> Result<Vec<u8>, Unsupported> {
        let unit = self.classes[self.text].unit;
        let Some(names) = self.names.get(unit) else {
            return Err(self.unsupported("A file that does not parse"));
        };
        let mut classes = Vec::new();

        Ok(if hint.is_some_and(|hint| named_classes(names, hint, &mut classes)) {
            classes.join(&b'|')
        } else {
            Vec::new()
        })
    }

    /// Writes the parameters of a script's function, each checked against the type it declares. It gives the number of
    /// locals the arguments come in, which the shared value of each parameter by reference follows.
    pub(super) fn script_parameters(
        &mut self,
        of: &[u8],
        body: &mut Body,
        list: &FunctionLikeParameterList<'_>,
        statements: &mut Vec<mir::Statement>,
    ) -> Result<usize, Unsupported> {
        let mut references = Vec::new();
        for (position, parameter) in list.parameters.iter().enumerate() {
            // Only a closure's call gathers the arguments of a variadic parameter, whose type no check reads yet.
            let closure = of == CLOSURE_PARAMETERS;
            let gathers = parameter.ellipsis.is_some();
            // A compiled closure's are checked as the call gathers them.
            let checked = !self.script || parameter.hint.is_none();
            if gathers && (!closure || !checked || parameter.ampersand.is_some()) {
                return self.refuse(parameter, "A parameter by reference or variadic");
            }
            if parameter.ampersand.is_some() {
                // The register the argument comes in, which the shared value is made from once every parameter has one.
                let incoming = body.temporary((mir::Type::Mixed, None));
                self.left_out(body, parameter, incoming, position, (mir::Type::Mixed, None), statements)?;
                references.push((position, parameter, incoming));
                continue;
            }
            let local = self.store(body, parameter, parameter.variable.name, (mir::Type::Mixed, None))?;
            self.left_out(body, parameter, local, position, (mir::Type::Mixed, None), statements)?;
            if let Some(mask) = self.script_check_of(parameter.hint.as_ref().filter(|_| !gathers)) {
                let told = super::told_argument(of, parameter, position);
                let classes = self.script_classes(parameter.hint.as_ref())?;
                self.raises = true;
                let value = Box::new(mir::Expression::Local(local));
                let checked = mir::Expression::Checked(mask, value, told, classes);
                statements.push(mir::Statement::Set(local, checked));
            }
        }
        let arguments = body.locals.len();
        for (position, parameter, incoming) in references {
            // A call by name passes a value, which the function then holds a copy of, and a call of a closure that the
            // code writes passes the shared value of its variable.
            let holder = body.temporary((mir::Type::Object, None));
            let given = vec![mir::Expression::Local(incoming)];
            let shared = mir::Expression::Runtime("sharp_shared_of", mir::Type::Mixed, given);
            let shared = mir::Expression::Unboxed(mir::Type::Object, Box::new(shared));
            statements.push(mir::Statement::Set(holder, shared));
            body.shared.insert(parameter.variable.name.to_vec(), holder);
            body.set.insert(parameter.variable.name.to_vec());
            if let Some(mask) = self.script_check_of(parameter.hint.as_ref()) {
                let told = super::told_argument(of, parameter, position);
                let classes = self.script_classes(parameter.hint.as_ref())?;
                self.raises = true;
                let held = vec![mir::Expression::Local(holder)];
                let value = mir::Expression::Runtime("sharp_shared_get", mir::Type::Mixed, held);
                let checked = mir::Expression::Checked(mask, Box::new(value), told, classes);
                statements.push(mir::Statement::Evaluate(checked));
            }
        }

        Ok(arguments)
    }

    /// Has the parameter of a text's function take its default where the call gives it nothing.
    pub(super) fn left_out(
        &mut self,
        body: &mut Body,
        parameter: &FunctionLikeParameter<'_>,
        local: mir::Local,
        position: usize,
        kind: Kind,
        statements: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        // What is compiled takes its defaults from its signature.
        let Some(default) = parameter.default_value.as_ref().filter(|_| self.script) else {
            return Ok(());
        };
        let value = self.value_as(body, default.value, kind, super::UNTOLD)?;
        // A method holds a parameter by reference as a shared value.
        let value = if body.locals[local.0] == mir::Type::Object && kind.0 != mir::Type::Object {
            Self::referenced_default(value, kind.0)
        } else {
            value
        };
        let place = |at: usize| mir::Expression::Int(i64::try_from(at).unwrap_or(i64::MAX));
        let held = vec![place(local.0), place(position)];
        let condition = mir::Expression::Runtime("sharp_left_out", mir::Type::Bool, held);
        let then = vec![mir::Statement::Set(local, value)];
        statements.push(mir::Statement::If { condition, then, otherwise: Vec::new() });

        Ok(())
    }

    /// A function the script declares, whose parameters and result hold values of any type, each checked against the
    /// type it declares.
    pub(super) fn script_function(&mut self, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let Some(function) = self.functions.iter().copied().find(|one| one.name.value.eq_ignore_ascii_case(name))
        else {
            return Err(self.unsupported("A call of a function the script does not declare"));
        };
        let mut body = Body { returns: Some((mir::Type::Mixed, None)), ..Body::default() };
        let mut statements = Vec::new();
        let written = [name, b"()".as_slice()].concat();
        self.enclosing = super::Enclosing { class: Vec::new(), bound: false, written, ..Default::default() };
        let parameters =
            self.script_parameters(function.name.value, &mut body, &function.parameter_list, &mut statements)?;
        let mut written = function.body.statements.iter();
        let generator = written.any(|statement| super::generator::yields(Node::Statement(statement)));
        if !generator {
            body.checked = self.script_check_of(function.return_type_hint.as_ref().map(|hint| &hint.hint));
        }
        if let Some(hint) = &function.return_type_hint {
            body.told = super::told_return(function.name.value, &hint.hint);
            body.returned = self.script_classes(Some(&hint.hint))?;
        }
        let block = function.body.statements.as_slice();
        body.named = function.name.value.to_vec();
        declare_assigned(&mut body, block);
        declare_shared(&mut body, block, &mut statements);
        let block = self.leading_globals(&mut body, block, &mut statements)?;
        for statement in block {
            self.statement(&mut body, statement, &mut statements)?;
        }
        let returned = function.return_type_hint.as_ref().map(|hint| &hint.hint);
        if let Some(hint) = returned
            && !generator
            && !matches!(hint, Hint::Void(_))
            && !super::ends(&statements)
        {
            statements.push(self.fallen_off(name, Some(hint)));
        }
        Ok(scripted(name, parameters, body, statements, mir::Expression::Null(mir::Type::Mixed)))
    }
}

/// A function of a script, whose variables hold nothing until they are written, and which gives `end` where it ends with no
/// `return`.
pub(super) fn scripted(
    name: &[u8],
    parameters: usize,
    body: Body,
    written: Vec<mir::Statement>,
    end: mir::Expression,
) -> mir::Function {
    let held = body.locals.iter().enumerate().skip(parameters).filter(|(_, kind)| **kind == mir::Type::Mixed);
    // A variable the function reads where it may not be set starts unset, so the read tells it from a null one.
    let start = |local: mir::Local| {
        let unset = body.starts_unset.iter().any(|held| held.0 == local.0);
        let value = if unset { super::unset::unwritten() } else { mir::Expression::Null(mir::Type::Mixed) };
        mir::Statement::Set(local, value)
    };
    let mut statements: Vec<_> = held.map(|(at, _)| start(mir::Local(at))).collect();
    statements.extend(written);
    if !matches!(statements.last(), Some(mir::Statement::Return(_))) {
        statements.push(mir::Statement::Return(Some(end)));
    }

    mir::Function {
        yields: None,
        asynchronous: false,
        name: name.to_vec(),
        parameters,
        locals: body.locals,
        returns: Some(mir::Type::Mixed),
        body: statements,
    }
}

/// What the objects of an enum's cases are laid out as, their values and their properties.
type CaseFields = (Vec<mir::Type>, Vec<Vec<mir::CaseValue>>, Vec<mir::Property>);

/// Adds the classes the type names, and gives whether it takes no other object.
fn named_classes<'program>(
    names: &ResolvedNames<'program>,
    hint: &Hint<'program>,
    found: &mut Vec<&'program [u8]>,
) -> bool {
    match hint {
        Hint::Parenthesized(inner) => named_classes(names, inner.hint, found),
        Hint::Nullable(inner) => named_classes(names, inner.hint, found),
        Hint::Union(union) => named_classes(names, union.left, found) && named_classes(names, union.right, found),
        Hint::Identifier(name) => {
            found.push(super::full_name(names, name));
            true
        }
        Hint::Object(_)
        | Hint::Iterable(_)
        | Hint::Callable(_)
        | Hint::Intersection(_)
        | Hint::Self_(_)
        | Hint::Static(_) => false,
        _ => true,
    }
}

/// PHP's visibility as a number: public, protected, private.
fn visibility<'modifier>(mut modifiers: impl Iterator<Item = &'modifier Modifier<'modifier>>) -> u8 {
    let found = modifiers.find_map(|modifier| match modifier {
        Modifier::Private(_) => Some(2),
        Modifier::Protected(_) => Some(1),
        _ => None,
    });

    found.unwrap_or(0)
}

/// Each variable a `global` in a block of a statement names, with the statements of the block from that `global` on.
/// A closure's and a class's own are not the function's.
fn nested_globals<'ast, 'arena>(
    node: Node<'ast, 'arena>,
    found: &mut Vec<(&'ast DirectVariable<'arena>, &'ast [Statement<'arena>])>,
) {
    let block = match node {
        Node::Closure(_) | Node::ArrowFunction(_) | Node::AnonymousClass(_) | Node::Class(_) | Node::Function(_) => {
            return;
        }
        Node::Block(block) => block.statements.as_slice(),
        Node::SwitchExpressionCase(case) => case.statements.as_slice(),
        Node::SwitchDefaultCase(case) => case.statements.as_slice(),
        _ => &[],
    };
    for (at, statement) in block.iter().enumerate() {
        let Statement::Global(global) = statement else {
            continue;
        };
        for variable in global.variables.iter() {
            if let Variable::Direct(variable) = variable {
                found.push((variable, &block[at..]));
            }
        }
    }
    node.visit_children(&mut |child| nested_globals(child, found));
}

/// How often the variable is named.
fn mentions(node: Node<'_, '_>, name: &[u8]) -> usize {
    let mut found = usize::from(matches!(node, Node::DirectVariable(variable) if variable.name == name));
    node.visit_children(&mut |child| found += mentions(child, name));

    found
}

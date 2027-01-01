//! What the browser runs of the classes that map an app's routes: the routes that open a page with a program of its own.
//! A route that calls a method of a service becomes a method of that service's class in the browser, which asks the
//! server for its answer.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Hint;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Node;
use mago_syntax::cst::Program;
use mago_syntax::parser::parse_file;

use super::names_of;

const ROUTES: &[u8] = b"sharp\\net\\routes";
const CONTEXT: &[u8] = b"sharp\\net\\httpcontext";

/// A method of a service that a route calls.
pub(super) struct Served {
    pub method: String,
    /// `GET` or `POST`.
    verb: &'static str,
    /// The expression of the route's path.
    path: String,
    /// The full name of each class that expression names.
    imports: Vec<String>,
}

/// The methods of each service that routes call, by the service's class in lowercase.
pub(super) type Services = BTreeMap<Vec<u8>, Vec<Served>>;

/// The changes of a text, each in place of a range of it.
#[derive(Default)]
struct Edits(Vec<(usize, usize, String)>);

impl Edits {
    fn replace(&mut self, span: (usize, usize), text: impl Into<String>) {
        self.0.push((span.0, span.1, text.into()));
    }

    fn apply(mut self, text: &[u8]) -> String {
        self.0.sort_by_key(|(start, end, _)| (*start, std::cmp::Reverse(*end)));
        let (mut held, mut from) = (String::new(), 0);
        for (start, end, with) in self.0 {
            // A change inside a part that is gone is gone with it.
            if start < from {
                continue;
            }
            held += &String::from_utf8_lossy(&text[from..start]);
            held += &with;
            from = end;
        }
        held += &String::from_utf8_lossy(&text[from..]);

        held
    }
}

fn range(span: Span) -> (usize, usize) {
    (span.start.offset as usize, span.end.offset as usize)
}

fn written(file: &File, span: Span) -> String {
    let (start, end) = range(span);

    String::from_utf8_lossy(&file.contents()[start..end]).into_owned()
}

/// Whether the text holds the word.
fn names_word(text: &str, word: &str) -> bool {
    let part = |character: char| character.is_ascii_alphanumeric() || character == '_';

    text.match_indices(word).any(|(at, _)| !text[..at].ends_with(part) && !text[at + word.len()..].starts_with(part))
}

/// The source without the imports it names nothing of.
fn with_used_imports(source: &str) -> String {
    let (imports, code): (Vec<&str>, Vec<&str>) = source.lines().partition(|line| line.starts_with("import "));
    let code = code.join("\n");
    let mut kept = BTreeSet::new();
    for import in imports {
        let name = import.trim_start_matches("import ").trim_end().trim_end_matches(';');
        let short = name.rsplit(['.', ' ']).next().unwrap_or(name);
        if names_word(&code, short) {
            kept.insert(import);
        }
    }
    let at = code.find(";\n").map_or(0, |at| at + 2);
    let imports: String = kept.iter().map(|import| format!("{import}\n")).collect();

    format!("{}\n{imports}{}", &code[..at], &code[at..])
}

/// The names of the file, a bare one of its own namespace too.
pub(super) fn named_in(file: &File) -> Vec<Vec<u8>> {
    let arena = LocalArena::new();
    let names = NameResolver::new(&arena).resolve(parse_file(&arena, file));

    names.iter().map(|(_, _, name, _)| name.to_ascii_lowercase()).collect()
}

/// What the browser runs of a class that maps routes.
#[derive(Default)]
pub(super) struct Mapped {
    pub source: String,
    pub services: Services,
    /// The pages its routes open, by the names of their classes in lowercase.
    pub opened: BTreeSet<Vec<u8>>,
    /// What the browser can't run of it, each at its place in the file.
    pub problems: Vec<(Range<usize>, String)>,
}

/// The classes that map routes, in lowercase: each that makes or takes a `Routes`, and each that hands its request to
/// one that does.
pub(super) fn mappers(app: &[Arc<File>]) -> BTreeSet<Vec<u8>> {
    let files: Vec<_> = app
        .iter()
        .filter(|file| file.name.ends_with(b".sharp"))
        .map(|file| (names_of(file), named_in(file).into_iter().collect::<BTreeSet<_>>()))
        .filter(|(_, named)| named.contains(CONTEXT) || named.contains(ROUTES))
        .collect();
    let mut mappers = BTreeSet::new();
    loop {
        let found = files.iter().filter(|(_, named)| named.contains(ROUTES) || !named.is_disjoint(&mappers));
        let found: BTreeSet<Vec<u8>> = found.flat_map(|(declared, _)| declared.clone()).collect();
        if found.len() == mappers.len() {
            return found;
        }
        mappers = found;
    }
}

/// What the browser runs of the file, whose class maps routes. `is_page` says whether the class of a name is a page with
/// a program.
pub(super) fn of_browser(file: &File, mappers: &BTreeSet<Vec<u8>>, is_page: impl Fn(&[u8]) -> bool) -> Mapped {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let names = NameResolver::new(&arena).resolve(program);
    let held = Names { names: &names, parameters: parameters(program) };
    let (mut edits, mut mapped) = (Edits::default(), Mapped::default());

    let mut gone: Vec<(usize, usize)> = Vec::new();
    let mut kept: Vec<(usize, usize)> = Vec::new();
    for call in Node::Program(program).filter_map(|node| match node {
        Node::MethodCall(call) => Some(*call),
        _ => None,
    }) {
        let whole = range(call.span());
        if held.hands_to(call, mappers) {
            kept.push(whole);
        }
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            continue;
        };
        if !held.is_route(call) {
            continue;
        }
        kept.push(whole);
        let arguments: Vec<&Expression<'_>> = call.argument_list.arguments.iter().map(value).collect();
        let rest = (range(call.object.span()).1, whole.1);
        match (method.value, arguments.as_slice()) {
            (b"page", [_, handler, ..]) => {
                let pages: Vec<Vec<u8>> = held
                    .named_in(handler.span())
                    .map(|name| name.to_ascii_lowercase())
                    .filter(|name| is_page(name))
                    .collect();
                if pages.is_empty() {
                    gone.push(rest);
                }
                mapped.opened.extend(pages);
            }
            (verb @ (b"query" | b"command"), [path, handler, ..]) => {
                if let Some((class, method)) = held.method_of_service(handler) {
                    let verb = if verb == b"query" { "GET" } else { "POST" };
                    let imports = held
                        .named_in(path.span())
                        .map(|name| String::from_utf8_lossy(name).replace('\\', "."))
                        .collect();
                    let served = Served { method, verb, path: written(file, path.span()), imports };
                    mapped.services.entry(class).or_default().push(served);
                }
                gone.push(rest);
            }
            // The server alone holds the group's filter to each of its routes.
            (b"group", [_, filter, map, rest @ ..]) => {
                gone.push((range(filter.span()).0, range(map.span()).0));
                if !rest.is_empty() {
                    gone.push((range(map.span()).1, range(call.argument_list.right_parenthesis).0));
                }
            }
            _ => gone.push(rest),
        }
    }
    // A statement that maps nothing any more has only what it mapped on left.
    for statement in Node::Program(program).filter_map(|node| match node {
        Node::ExpressionStatement(statement) => Some(*statement),
        _ => None,
    }) {
        let (mut held, mut left) = (statement.expression, false);
        while let Expression::Call(Call::Method(call)) = held {
            left |= !gone.contains(&(range(call.object.span()).1, range(call.span()).1));
            held = call.object;
        }
        if !left && !std::ptr::eq(held, statement.expression) {
            gone.push(range(statement.span()));
        }
    }
    let inside = |outer: &[(usize, usize)], (start, end): (usize, usize)| {
        outer.iter().any(|(from, to)| *from <= start && end <= *to)
    };

    // The browser has the address in place of the request, so what else reads the request is the server's alone.
    let reads: Vec<(usize, usize)> = held
        .uses_of(program, CONTEXT)
        .into_iter()
        .filter(|place| !inside(&gone, *place) && !held.is_handed_on(program, *place, mappers))
        .collect();
    let members = Node::Program(program).filter_map(|node| match node {
        Node::Class(class) => Some(class.members.iter().map(|member| (class.name.value, member)).collect::<Vec<_>>()),
        _ => None,
    });
    for (class, member) in members.into_iter().flatten() {
        let ClassLikeMember::Method(method) = member else {
            continue;
        };
        let whole = range(method.span());
        let maps = |place: (usize, usize)| kept.iter().any(|call| place.0 <= call.0 && call.1 <= place.1);
        let takes_request = method.parameter_list.parameters.iter().any(|parameter| held.is_of(parameter, CONTEXT));
        if method.name.value != class && takes_request && !maps(whole) {
            gone.push(whole);
            continue;
        }
        let MethodBody::Concrete(body) = &method.body else {
            continue;
        };
        if !maps(whole) {
            continue;
        }
        for statement in body.statements.iter() {
            let place = range(statement.span());
            let read = reads.iter().find(|read| inside(&[place], **read));
            if !maps(place) {
                // What declares a local that a page is given stays.
                if read.is_some() || !held.declares_what_stays(program, place, &kept, &gone) {
                    gone.push(place);
                }
            } else if let Some((start, end)) = read {
                mapped.problems.push((
                    *start..*end,
                    "The browser opens this app's pages by the same routes, and has no request there: read it in a method that `.query` maps, or in the filter of a `.group`.".to_owned(),
                ));
            }
        }
    }
    for place in gone {
        edits.replace(place, "");
    }

    for class in Node::Program(program).filter_map(|node| match node {
        Node::Class(class) if file.name.as_ref() == super::WEB && class.name.value == b"Web" => Some(*class),
        _ => None,
    }) {
        edits.replace((range(class.right_brace).0, range(class.right_brace).0), START);
        edits.replace(range(class.name.span), PROGRAM);
        for member in class.members.iter() {
            let ClassLikeMember::Method(method) = member else {
                continue;
            };
            if method.name.value == b"main" {
                edits.replace(range(method.name.span), "open");
            } else if method.name.value == class.name.value {
                edits.replace(range(method.name.span), PROGRAM);
            }
        }
    }
    for hint in
        held.parameters.iter().filter(|parameter| held.is_of(parameter, CONTEXT)).filter_map(|one| one.hint.as_ref())
    {
        edits.replace(range(hint.span()), "string");
    }
    mapped.source = edits.apply(file.contents());

    mapped
}

/// Every parameter the file declares.
fn parameters<'program>(program: &'program Program<'program>) -> Vec<&'program FunctionLikeParameter<'program>> {
    Node::Program(program).filter_map(|node| match node {
        Node::FunctionLikeParameter(parameter) => Some(*parameter),
        _ => None,
    })
}

/// What the names of a file stand for.
struct Names<'file> {
    names: &'file ResolvedNames<'file>,
    parameters: Vec<&'file FunctionLikeParameter<'file>>,
}

impl<'file> Names<'file> {
    /// The full name of each class that the source names within the span.
    fn named_in(&self, span: Span) -> impl Iterator<Item = &'file [u8]> {
        let (start, end) = range(span);

        self.names.iter().filter(move |(at, ..)| (start..end).contains(&(*at as usize))).map(|(_, _, name, _)| name)
    }

    fn is_of(&self, parameter: &FunctionLikeParameter<'_>, class: &[u8]) -> bool {
        matches!(&parameter.hint, Some(Hint::Identifier(name)) if self.names.get(name).eq_ignore_ascii_case(class))
    }

    /// The class of the parameter of the name, in lowercase: the constructor's for a property.
    fn class_of(&self, held: &Expression<'_>) -> Option<Vec<u8>> {
        let parameter = match held.unparenthesized() {
            Expression::ConstantAccess(name) => match self.names.binding(&name.name)? {
                Binding::Local(local) => self.parameters.iter().find(|one| one.variable.span() == local.declaration)?,
                Binding::Class => return Some(self.names.get(&name.name).to_ascii_lowercase()),
                _ => return None,
            },
            Expression::Access(Access::Property(property)) => {
                let Expression::ConstantAccess(this) = property.object else {
                    return None;
                };
                let ClassLikeMemberSelector::Identifier(name) = &property.property else {
                    return None;
                };
                if !matches!(self.names.binding(&this.name), Some(Binding::This)) {
                    return None;
                }
                let name = String::from_utf8_lossy(name.value);

                self.parameters.iter().find(|one| !one.modifiers.is_empty() && variable(one) == name)?
            }
            _ => return None,
        };
        let Some(Hint::Identifier(class)) = &parameter.hint else {
            return None;
        };

        Some(self.names.get(class).to_ascii_lowercase())
    }

    /// Whether the call is one of a chain that starts at a `Routes`.
    fn is_route(&self, call: &MethodCall<'_>) -> bool {
        let mut object = call.object;
        while let Expression::Call(Call::Method(before)) = object {
            object = before.object;
        }

        match object.unparenthesized() {
            Expression::Instantiation(made) => makes_routes(made.class, self.names),
            Expression::ConstantAccess(name) => {
                let Some(Binding::Local(local)) = self.names.binding(&name.name) else {
                    return false;
                };
                let parameter = self.parameters.iter().find(|one| one.variable.span() == local.declaration);

                // The lambda of a group takes its routes with no type, and a local holds them as a `Routes` is made.
                parameter.is_none_or(|one| one.hint.is_none() || self.is_of(one, ROUTES))
                    && matches!(&call.method, ClassLikeMemberSelector::Identifier(name) if VERBS.contains(&name.value))
            }
            _ => false,
        }
    }

    /// Whether the call is of a class that maps routes, which is given the request or the routes.
    fn hands_to(&self, call: &MethodCall<'_>, mappers: &BTreeSet<Vec<u8>>) -> bool {
        self.class_of(call.object).is_some_and(|class| mappers.contains(&class))
    }

    /// The places where the file reads a parameter of the class.
    fn uses_of(&self, program: &Program<'_>, class: &[u8]) -> Vec<(usize, usize)> {
        let declared: Vec<Span> =
            self.parameters.iter().filter(|one| self.is_of(one, class)).map(|one| one.variable.span()).collect();

        self.locals(program)
            .into_iter()
            .filter(|(_, held)| declared.contains(held))
            .map(|(place, _)| range(place))
            .collect()
    }

    /// Each place that reads a local, with where that is declared.
    fn locals(&self, program: &Program<'_>) -> Vec<(Span, Span)> {
        Node::Program(program).filter_map(|node| match node {
            Node::ConstantAccess(name) => match self.names.binding(&name.name) {
                Some(Binding::Local(local)) => Some((name.span(), local.declaration)),
                _ => None,
            },
            _ => None,
        })
    }

    /// Whether the request at the place is what a `Routes` is made of, or what a class that maps routes is given.
    fn is_handed_on(&self, program: &Program<'_>, place: (usize, usize), mappers: &BTreeSet<Vec<u8>>) -> bool {
        let takes =
            |arguments: &ArgumentList<'_>| arguments.arguments.iter().any(|one| range(value(one).span()) == place);

        !Node::Program(program)
            .filter_map(|node| match node {
                Node::Instantiation(made) => (makes_routes(made.class, self.names)
                    && made.argument_list.as_ref().is_some_and(takes))
                .then_some(()),
                Node::MethodCall(call) => (self.hands_to(call, mappers) && takes(&call.argument_list)).then_some(()),
                _ => None,
            })
            .is_empty()
    }

    /// Whether the statement at the place declares a local that a kept call reads.
    fn declares_what_stays(
        &self,
        program: &Program<'_>,
        place: (usize, usize),
        kept: &[(usize, usize)],
        gone: &[(usize, usize)],
    ) -> bool {
        let inside = |outer: &[(usize, usize)], at: usize| outer.iter().any(|(from, to)| (*from..*to).contains(&at));

        self.locals(program).into_iter().any(|(read, declared)| {
            let (read, declared) = (range(read).0, range(declared).0);

            inside(&[place], declared) && !inside(&[place], read) && inside(kept, read) && !inside(gone, read)
        })
    }

    /// The class and the method of `this.service.method`, `service.method` and a lambda that only calls one.
    fn method_of_service(&self, handler: &Expression<'_>) -> Option<(Vec<u8>, String)> {
        let (object, method) = match handler.unparenthesized() {
            Expression::Access(Access::Property(method)) => (method.object, &method.property),
            Expression::ArrowFunction(lambda) => match lambda.expression.unparenthesized() {
                Expression::Call(Call::Method(call)) if call.argument_list.arguments.len() == 1 => {
                    (call.object, &call.method)
                }
                _ => return None,
            },
            _ => return None,
        };
        let ClassLikeMemberSelector::Identifier(method) = method else {
            return None;
        };

        Some((self.class_of(object)?, String::from_utf8_lossy(method.value).into_owned()))
    }
}

/// The methods of `Routes` that map one.
const VERBS: [&[u8]; 9] = [b"page", b"query", b"command", b"group", b"get", b"post", b"put", b"patch", b"delete"];

fn makes_routes(class: &Expression<'_>, names: &ResolvedNames<'_>) -> bool {
    match class {
        Expression::ConstantAccess(name) => names.get(&name.name).eq_ignore_ascii_case(ROUTES),
        Expression::Identifier(name) => names.get(name).eq_ignore_ascii_case(ROUTES),
        _ => false,
    }
}

/// The name of the class of the routes in the browser.
const PROGRAM: &str = "PageProgram";

/// What starts the browser's program: each address is opened by the routes.
const START: &str = "
    public void main()
    {
        PageHost.start((string address) => this.open(address));
    }
";

/// The class of routes in the browser without the services it uses no more.
pub(super) fn with_used_services(file: &File) -> String {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let text = String::from_utf8_lossy(file.contents()).into_owned();
    let mut edits = Edits::default();
    let constructors = Node::Program(program).filter_map(|node| match node {
        Node::Class(class) => class.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value == class.name.value => Some(&method.parameter_list),
            _ => None,
        }),
        _ => None,
    });
    for list in constructors {
        let parameters: Vec<_> = list.parameters.iter().collect();
        for (place, parameter) in parameters.iter().enumerate() {
            if !names_word(&text, &format!("this.{}", variable(parameter))) {
                let end = parameters.get(place + 1).map_or(list.right_parenthesis.start, |next| next.span().start);
                edits.replace((range(parameter.span()).0, end.offset as usize), "");
            }
        }
    }
    let source = edits.apply(file.contents());
    let source = source.replacen(";\n", ";\n\nimport Sharp.Browser.PageHost;\n", 1);

    with_used_imports(&source)
}

/// The class of a service in the browser, whose methods ask the server's for their answers. One that no route maps is
/// there too, for the compiler to find where a page calls it.
pub(super) fn asking(file: &File, served: &[Served]) -> String {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let classes = Node::Program(program).filter_map(|node| match node {
        Node::Class(class) => Some((class.name.value, class.members.iter().collect::<Vec<_>>())),
        Node::Interface(interface) => Some((interface.name.value, interface.members.iter().collect())),
        _ => None,
    });
    let Some((class, held)) = classes.first() else {
        return String::new();
    };
    let mut members = String::new();
    let mut imports: BTreeSet<String> = String::from_utf8_lossy(file.contents())
        .lines()
        .filter(|line| line.starts_with("import "))
        .map(str::to_owned)
        .chain(["import Sharp.Browser.Remote;".to_owned(), "import Sharp.Encoding.Json;".to_owned()])
        .collect();
    let namespace = String::from_utf8_lossy(file.contents())
        .lines()
        .find_map(|line| Some(line.strip_prefix("namespace ")?.trim_end().trim_end_matches(';').to_owned()))
        .unwrap_or_default();
    for member in held {
        let ClassLikeMember::Method(method) = member else {
            continue;
        };
        let name = String::from_utf8_lossy(method.name.value);
        let gives =
            method.return_type_hint.as_ref().map_or_else(|| "void".to_owned(), |hint| written(file, hint.hint.span()));
        let shared = if method.modifiers.iter().any(Modifier::is_static) { "static " } else { "" };
        let Some(Served { verb, path, imports: named, .. }) = served.iter().find(|served| served.method == name) else {
            if method.name.value != *class && !method.modifiers.iter().any(Modifier::is_private) {
                let waits = if method.modifiers.contains_async() { "async " } else { "" };
                let types = method.type_parameters.as_ref().map_or_else(String::new, |list| written(file, list.span()));
                let takes = written(file, method.parameter_list.span());
                write!(
                    members,
                    "\n    public {shared}{waits}{gives} {name}{types}{takes}\n    {{\n        throw Remote.unmapped();\n    }}\n"
                )
                .unwrap_or_default();
            }
            continue;
        };
        let Some(parameter) = method.parameter_list.parameters.iter().next() else {
            continue;
        };
        let is_beside = |class: &&String| class.rsplit_once('.').is_some_and(|(around, _)| around != namespace);
        imports.extend(named.iter().filter(is_beside).map(|class| format!("import {class};")));
        let (taken, given) = (written(file, parameter.span()), variable(parameter));
        // A method that isn't `async` itself says what its call gives.
        let gives = match gives.strip_prefix("Async<").and_then(|held| held.strip_suffix('>')) {
            Some(held) => held.to_owned(),
            None if gives == "Async" => "void".to_owned(),
            None => gives,
        };
        let address = format!("({path}).path({given})");
        let body = if *verb == "GET" { "\"\"".to_owned() } else { format!("Json.encode({given})") };
        let call = if gives == "void" {
            format!("Remote.tell(\"{verb}\", {address}, {body})")
        } else {
            format!("Remote.ask<{gives}>(\"{verb}\", {address}, {body})")
        };
        write!(members, "\n    public {shared}async {gives} {name}({taken}) => await {call};\n").unwrap_or_default();
    }
    let imports: Vec<String> = imports.into_iter().collect();
    let name = String::from_utf8_lossy(class);

    with_used_imports(&format!(
        "namespace {namespace};\n\n{}\n\npublic class {name}\n{{{members}}}\n",
        imports.join("\n")
    ))
}

/// The app's module with the bindings `is_taken` keeps, or none where it keeps none. A service of `services` is made
/// with nothing.
pub(super) fn bound(file: &File, services: &Services, is_taken: impl Fn(&[u8]) -> bool) -> Option<String> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let names = NameResolver::new(&arena).resolve(program);
    let bindings = Node::Program(program).filter_map(|node| match node {
        Node::Binding(binding) => Some(*binding),
        _ => None,
    });
    let (mut edits, mut kept) = (Edits::default(), false);
    for binding in bindings {
        let class = match &binding.service {
            Hint::Identifier(name) => names.get(name).to_ascii_lowercase(),
            _ => Vec::new(),
        };
        if !is_taken(&class) {
            edits.replace(range(binding.span()), "");
            continue;
        }
        kept = true;
        if services.contains_key(&class) {
            let service = written(file, binding.service.span());
            edits.replace(range(binding.span()), format!("scoped {service} = {service};"));
        }
    }

    kept.then(|| with_used_imports(&edits.apply(file.contents())))
}

/// The classes that the module makes for a service `is_taken` keeps.
pub(super) fn made_by(file: &File, is_taken: impl Fn(&[u8]) -> bool) -> Vec<Vec<u8>> {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let names = NameResolver::new(&arena).resolve(program);
    let bindings = Node::Program(program).filter_map(|node| match node {
        Node::Binding(binding) => Some(*binding),
        _ => None,
    });
    let mut made = Vec::new();
    for binding in bindings {
        let Hint::Identifier(service) = &binding.service else {
            continue;
        };
        if !is_taken(&names.get(service).to_ascii_lowercase()) {
            continue;
        }
        match &binding.value {
            BindingValue::Class(class) => made.push(names.get(class).to_ascii_lowercase()),
            _ => {
                let (start, end) = range(binding.span());
                let inside = names.iter().filter(|(at, ..)| (start..end).contains(&(*at as usize)));
                made.extend(inside.map(|(_, _, name, _)| name.to_ascii_lowercase()));
            }
        }
    }

    made
}

fn value<'call>(argument: &'call Argument<'call>) -> &'call Expression<'call> {
    match argument {
        Argument::Positional(argument) => argument.value,
        Argument::Named(argument) => argument.value,
    }
}

fn variable(parameter: &FunctionLikeParameter<'_>) -> String {
    String::from_utf8_lossy(parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name)).into_owned()
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use mago_database::file::FileType;

    use super::*;

    fn file(name: &'static str, source: &'static str) -> File {
        File::new(Cow::Borrowed(name.as_bytes()), FileType::Host, None, Cow::Borrowed(source.as_bytes()))
    }

    const ORDERS: &str = "namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class OrderRoutes
{
    public OrderRoutes(private Orders orders, private Log log) {}

    public void map(HttpContext context)
    {
        this.log.seen();
        const path = new RoutePath<Order>(\"/orders/{id}\");
        new Routes(context)
            .page(path, (Order route) => new OrderPage(id: route.id))
            .query(new RoutePath<Order>(\"/api/orders/{id}\"), this.orders.find)
            .command(new RoutePath<Order>(\"/api/orders/{id}/remove\"), (Order route) => this.orders.remove(route))
            .get(new RoutePath<Order>(\"/orders.csv\"), this.export);
    }

    private HttpResponse export(HttpContext context, Order order) => HttpResponse.text(\"\");
}
";

    fn mapped(source: &'static str) -> Mapped {
        of_browser(&file("app/OrderRoutes.sharp", source), &BTreeSet::new(), |name| name.ends_with(b"page"))
    }

    #[test]
    fn a_class_keeps_the_routes_of_its_pages_alone() {
        let found = mapped(ORDERS);

        assert_eq!(found.problems, []);
        assert!(found.opened.contains(b"app\\orderpage".as_slice()));
        assert!(found.source.contains("public void map(string context)"), "{}", found.source);
        assert!(
            found.source.contains(".page(path, (Order route) => new OrderPage(id: route.id));"),
            "{}",
            found.source
        );
        for gone in ["query", "command", "export", "log.seen"] {
            assert!(!found.source.contains(gone), "{gone} is in {}", found.source);
        }
    }

    #[test]
    fn a_route_of_a_service_gives_the_method_it_calls() {
        let found = mapped(ORDERS);
        let served = &found.services[b"app\\orders".as_slice()];
        let held: Vec<(&str, &str)> = served.iter().map(|one| (one.verb, one.method.as_str())).collect();

        assert_eq!(held, [("GET", "find"), ("POST", "remove")]);
    }

    #[test]
    fn a_service_asks_the_server_and_refuses_a_method_no_route_maps() {
        let service = "namespace App;

public interface Orders
{
    async Order? find(Order order);

    async void remove(Order order);

    List<Order> all();
}
";
        let source = asking(&file("app/Orders.sharp", service), &mapped(ORDERS).services[b"app\\orders".as_slice()]);

        assert!(
            source.contains("public async Order? find(Order order) => await Remote.ask<Order?>(\"GET\""),
            "{source}"
        );
        assert!(source.contains("public async void remove(Order order) => await Remote.tell(\"POST\""), "{source}");
        assert!(source.contains("public List<Order> all()\n    {\n        throw Remote.unmapped();"), "{source}");
    }

    #[test]
    fn a_group_keeps_the_routes_of_its_pages_alone() {
        let found = mapped(
            "namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class OrderRoutes
{
    public OrderRoutes(private Orders orders) {}

    public void map(HttpContext context)
    {
        new Routes(context).group(
            \"/orders\",
            (HttpContext request, next) => next(request),
            (Routes routes) => {
                routes.query(new RoutePath<Order>(\"/orders/{id}/all\"), this.orders.find);
                routes.page(new RoutePath<Order>(\"/orders/{id}\"), (Order route) => new OrderPage());
            },
        );
    }
}
",
        );

        assert_eq!(found.problems, []);
        assert!(!found.source.contains("next") && !found.source.contains("routes;"), "{}", found.source);
        assert!(found.source.contains("routes.page("), "{}", found.source);
    }

    #[test]
    fn a_page_whose_route_reads_the_request_is_refused() {
        let found = mapped(
            "namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class OrderRoutes
{
    public void map(HttpContext context)
    {
        new Routes(context).page(new RoutePath<Order>(\"/\"), (Order route) => new OrderPage(context.request.path));
    }
}
",
        );

        assert_eq!(found.problems.len(), 1);
    }
}

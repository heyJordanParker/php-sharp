//! What the browser runs of `app/Web.sharp`: the routes that open a page with a program of its own. A route that calls
//! a method of a service becomes a method of that service's class in the browser, which asks the server for its answer.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Hint;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file;

const ROUTES: &[u8] = b"sharp\\net\\routes";
const CONTEXT: &[u8] = b"sharp\\net\\httpcontext";

/// A method of a service that a route calls.
pub(super) struct Served {
    pub method: String,
    /// `GET` or `POST`.
    verb: &'static str,
    /// The expression of the route's path.
    path: String,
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

/// The class of `Web` the browser runs, and the methods of services its routes call. `is_page` says whether the class of
/// a name is a page with a program.
pub(super) fn of_browser(file: &File, is_page: impl Fn(&[u8]) -> bool) -> (String, Services) {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let names = NameResolver::new(&arena).resolve(program);
    let (mut edits, mut services) = (Edits::default(), Services::new());

    let classes = Node::Program(program).filter_map(|node| match node {
        Node::Class(class) => Some(*class),
        _ => None,
    });
    let taken: Vec<&FunctionLikeParameter<'_>> = classes
        .iter()
        .flat_map(|class| class.members.iter().map(move |member| (class, member)))
        .filter_map(|(class, member)| match member {
            ClassLikeMember::Method(method) if method.name.value == class.name.value => Some(&method.parameter_list),
            _ => None,
        })
        .flat_map(|list| list.parameters.iter())
        .collect();
    let service = |name: &str| {
        let parameter = taken.iter().find(|parameter| variable(parameter) == name)?;
        let Some(Hint::Identifier(class)) = &parameter.hint else {
            return None;
        };

        Some(names.get(class).to_ascii_lowercase())
    };

    let calls = Node::Program(program).filter_map(|node| match node {
        Node::MethodCall(call) if is_route(call, &names) => Some(*call),
        _ => None,
    });
    for call in calls {
        let ClassLikeMemberSelector::Identifier(method) = &call.method else {
            continue;
        };
        let arguments: Vec<&Expression<'_>> = call.argument_list.arguments.iter().map(value).collect();
        let gone = (range(call.object.span()).1, range(call.span()).1);
        match (method.value, arguments.as_slice()) {
            (b"page", [_, handler, ..]) => {
                let (start, end) = range(handler.span());
                let opens = names.iter().any(|(at, _, name, _)| {
                    (start..end).contains(&(at as usize)) && is_page(&name.to_ascii_lowercase())
                });
                if !opens {
                    edits.replace(gone, "");
                }
            }
            (verb @ (b"query" | b"command"), [path, handler, ..]) => {
                if let Some((property, method)) = method_of_service(handler, &names)
                    && let Some(class) = service(&property)
                {
                    let verb = if verb == b"query" { "GET" } else { "POST" };
                    services.entry(class).or_default().push(Served { method, verb, path: written(file, path.span()) });
                }
                edits.replace(gone, "");
            }
            // The server alone holds the group's filter to each of its routes.
            (b"group", [_, filter, map, rest @ ..]) => {
                edits.replace((range(filter.span()).0, range(map.span()).0), "");
                if !rest.is_empty() {
                    edits.replace((range(map.span()).1, range(call.argument_list.right_parenthesis).0), "");
                }
            }
            _ => edits.replace(gone, ""),
        }
    }

    for class in classes.iter().filter(|class| class.name.value == b"Web") {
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
    let contexts = Node::Program(program).filter_map(|node| match node {
        Node::FunctionLikeParameter(parameter) => parameter.hint.as_ref(),
        _ => None,
    });
    for hint in contexts {
        if let Hint::Identifier(name) = hint
            && names.get(name).eq_ignore_ascii_case(CONTEXT)
        {
            edits.replace(range(hint.span()), "string");
        }
    }
    let source = edits.apply(file.contents());

    (source, services)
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

/// `source`, the class of the routes in the browser, without the services it uses no more.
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

/// The class of a service in the browser, whose methods ask the server's for their answers. `web` is the class that
/// maps them, whose imports the paths name their classes by.
pub(super) fn asking(file: &File, served: &[Served], web: &File) -> String {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let imports = |file: &File| -> Vec<String> {
        let text = String::from_utf8_lossy(file.contents()).into_owned();

        text.lines().filter(|line| line.starts_with("import ")).map(str::to_owned).collect()
    };
    let classes = Node::Program(program).filter_map(|node| match node {
        Node::Class(class) => Some(*class),
        _ => None,
    });
    let Some(class) = classes.first() else {
        return String::new();
    };
    let mut members = String::new();
    for member in class.members.iter() {
        let ClassLikeMember::Method(method) = member else {
            continue;
        };
        let name = String::from_utf8_lossy(method.name.value);
        let Some(Served { verb, path, .. }) = served.iter().find(|served| served.method == name) else {
            continue;
        };
        let Some(parameter) = method.parameter_list.parameters.iter().next() else {
            continue;
        };
        let (taken, given) = (written(file, parameter.span()), variable(parameter));
        let gives =
            method.return_type_hint.as_ref().map_or_else(|| "void".to_owned(), |hint| written(file, hint.hint.span()));
        let address = format!("({path}).path({given})");
        let body = if *verb == "GET" { "\"\"".to_owned() } else { format!("Json.encode({given})") };
        let call = if gives == "void" {
            format!("Remote.tell(\"{verb}\", {address}, {body})")
        } else {
            format!("Remote.ask<{gives}>(\"{verb}\", {address}, {body})")
        };
        write!(members, "\n    public async {gives} {name}({taken}) => await {call};\n").unwrap_or_default();
    }
    let head: String = String::from_utf8_lossy(file.contents())
        .lines()
        .take_while(|line| !line.starts_with("import ") && !line.contains("class "))
        .filter(|line| line.starts_with("namespace "))
        .map(|line| format!("{line}\n"))
        .collect();
    let imports: BTreeSet<String> = imports(file)
        .into_iter()
        .chain(imports(web))
        .chain(["import Sharp.Browser.Remote;".to_owned(), "import Sharp.Encoding.Json;".to_owned()])
        .collect();
    let imports: Vec<String> = imports.into_iter().collect();
    let name = String::from_utf8_lossy(class.name.value);

    with_used_imports(&format!("{head}\n{}\n\npublic class {name}\n{{{members}}}\n", imports.join("\n")))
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

/// Whether the call is one of a chain that starts at a `Routes`.
fn is_route(call: &MethodCall<'_>, names: &ResolvedNames<'_>) -> bool {
    let mut object = call.object;
    while let Expression::Call(Call::Method(before)) = object {
        object = before.object;
    }

    match object.unparenthesized() {
        Expression::Instantiation(made) => match made.class {
            Expression::ConstantAccess(name) => names.get(&name.name).eq_ignore_ascii_case(ROUTES),
            Expression::Identifier(name) => names.get(name).eq_ignore_ascii_case(ROUTES),
            _ => false,
        },
        Expression::ConstantAccess(name) => matches!(names.binding(&name.name), Some(Binding::Local(_))),
        _ => false,
    }
}

/// The property and the method of `this.property.method`.
fn method_of_service(handler: &Expression<'_>, names: &ResolvedNames<'_>) -> Option<(String, String)> {
    let Expression::Access(Access::Property(method)) = handler.unparenthesized() else {
        return None;
    };
    let Expression::Access(Access::Property(property)) = method.object else {
        return None;
    };
    let Expression::ConstantAccess(this) = property.object else {
        return None;
    };
    let (ClassLikeMemberSelector::Identifier(held), ClassLikeMemberSelector::Identifier(called)) =
        (&property.property, &method.property)
    else {
        return None;
    };
    let text = |name: &[u8]| String::from_utf8_lossy(name).into_owned();

    matches!(names.binding(&this.name), Some(Binding::This)).then(|| (text(held.value), text(called.value)))
}

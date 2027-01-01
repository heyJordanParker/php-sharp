//! `sharp show <name>`: what a declaration is, by its name, and every use of it.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::artifacts::CallTarget;
use mago_analyzer::reach::TEST_ATTRIBUTE;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashSet;
use mago_server::Server;
use mago_span::Span;
use mago_syntax::dialect::Dialect;
use mago_word::Word;
use rayon::prelude::*;

use crate::commands::compile::restored_server;
use crate::commands::compile::whole_workspace;
use crate::commands::library_tests;
use crate::commands::similar;
use crate::config::Configuration;
use crate::error::Error;

/// The most uses an answer lists without `--uses`.
const LISTED: usize = 50;

/// The most tests an answer names.
const TESTS_LISTED: usize = 10;

/// Show a declaration and every use of it.
#[derive(Parser, Debug)]
#[command(
    name = "show",
    about = "Show a declaration and every use of it.",
    long_about = "Show what a declaration is, by its name, and every use of it.\n\n\
                  The name is the full one, as `App.Shop.Order.total`, or any ending of it that names one thing, as \
                  `Order.total`."
)]
pub struct ShowCommand {
    /// The declaration's name.
    pub name: String,

    /// List every use, when there are more than 50.
    #[arg(long)]
    pub uses: bool,
}

/// A declaration the project, its packages or the standard library makes.
pub(crate) struct Declaration {
    /// The full name, as PHP# writes it, as `App.Shop.Order.total`.
    pub(crate) name: String,
    pub(crate) what: What,
    pub(crate) span: Span,
    pub(crate) line_of: Span,
}

/// What a declaration is, as a use of it names it.
#[derive(Clone, Copy)]
pub(crate) enum What {
    /// A function or method, which a call's target names.
    Callee(FunctionLikeIdentifier),
    /// A property, a constant or an enum case of the class `class`.
    Member { class: Word, member: Word },
    /// A class, an interface, a trait or an enum, by its name as PHP writes it.
    Class(Word),
}

/// The built-in types of PHP#, spec section 12, whose members are the standard library's extension members. A name
/// that starts with one is PHP#'s own, also with `Sharp.` before it, because every file writes it that way.
const BUILT_IN_TYPES: [&str; 8] = ["List", "Map", "Set", "Iterable", "string", "int", "float", "bool"];

/// The line a PHP stub's comment writes, between backticks, to say how PHP# calls the method it declares.
const STUB_SIGNATURE: &str = "PHP#: `";

/// One place that uses a declaration.
pub(crate) struct Use {
    pub(crate) path: String,
    pub(crate) line: u32,
    pub(crate) within: String,
    pub(crate) text: String,
    pub(crate) file: FileId,
    /// The offset in the PHP# the parser read of a byte of the name, its first or its last.
    pub(crate) at: u32,
    /// Whether this place calls the declaration, or creates the class it is.
    pub(crate) call: bool,
}

impl ShowCommand {
    /// Prints the declaration the name ends, then every use of it, from the analysis the last compile left, brought up
    /// to date in memory with the files that changed since. It writes nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of loading or analyzing the project.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let server = analyzed(configuration, color_choice)?;

        let name = self.name.strip_prefix("Sharp.").filter(|name| built_in(name).is_some()).unwrap_or(&self.name);
        let (mut shown, subject, after_signature) = if BUILT_IN_TYPES.contains(&name) {
            let shown = built_in_members(&server, name)?;
            let end = shown.len();

            (shown, built_in_class(&server, name), end)
        } else {
            let mut found = named(&server, name);
            without_stubs(&server, &mut found);

            match found.len() {
                1 => {
                    let declaration = found.remove(0);
                    let mut shown = declared(&server, &declaration)?;
                    let after_signature = shown.len();
                    if matches!(declaration.what, What::Class(_)) {
                        for (_, signature) in member_list(&server, &declaration)? {
                            let _ = writeln!(shown, "    {signature}");
                        }
                    }

                    (shown, Some(declaration), after_signature)
                }
                0 => {
                    if let Some(shown) = namespace(&server, name)? {
                        print!("{shown}");

                        return Ok(ExitCode::SUCCESS);
                    }

                    let near = near(&server, name);
                    let near = if near.is_empty() {
                        String::new()
                    } else {
                        format!(" The nearest names are {}.", listed(&near))
                    };
                    eprintln!("error: nothing is named `{}`.{near}", self.name);

                    return Ok(ExitCode::FAILURE);
                }
                _ => {
                    let names = found.iter().map(|declaration| declaration.name.clone()).collect::<Vec<_>>();
                    eprintln!("error: {} declarations end in `{}`: {}.", names.len(), self.name, listed(&names));

                    return Ok(ExitCode::FAILURE);
                }
            }
        };

        if let Some(declaration) = subject {
            self.write_uses(&server, &declaration, &mut shown, after_signature)?;
            if matches!(declaration.what, What::Callee(FunctionLikeIdentifier::Method(..))) {
                shown.push_str(&like(&server, &declaration));
            }
        }
        print!("{shown}");
        // The process ends here, so the analysis is left for the system to free.
        std::mem::forget(server);

        Ok(ExitCode::SUCCESS)
    }

    /// Writes every use of `declaration` after `shown`, and each place that may use it. The tests that call it are
    /// written at `after_signature`, and their calls are not among the uses.
    fn write_uses(
        &self,
        server: &Server,
        declaration: &Declaration,
        shown: &mut String,
        after_signature: usize,
    ) -> Result<(), Error> {
        let mut found = uses(server, declaration);
        let tests = tests(server, &mut found.uses, library_tests::of(server, declaration)?);
        let list = format!("List them with `sharp show {} --uses`.", self.name);
        let many = found.uses.len() > LISTED && !self.uses;
        let count = counted(found.uses.len(), "use", "uses");
        if many {
            let files = found.uses.iter().map(|used| used.path.as_str()).collect::<HashSet<_>>().len();
            let _ = writeln!(shown, "\n{count} in {}. {list}", counted(files, "file", "files"));
        } else {
            let _ = writeln!(shown, "\n{count}");
            shown.push_str(&table(&found.uses));
        }

        let groups = [
            (&found.unknown, "its type is unknown", "their type is unknown"),
            (&found.unparsed, "its file doesn't parse", "their file doesn't parse"),
        ];
        for (places, one, several) in groups {
            if places.is_empty() {
                continue;
            }

            let count = counted(places.len(), "more place", "more places");
            let why = if places.len() == 1 { one } else { several };
            if places.len() > LISTED && !self.uses {
                let _ = writeln!(shown, "{count} may use it, because {why}. {list}");
            } else {
                let _ = writeln!(shown, "{count} may use it, because {why}:");
                shown.push_str(&table(places));
            }
        }
        shown.insert_str(after_signature, &tests);

        Ok(())
    }
}

/// The analysis of the project and of every place that uses it, as the last compile left it, brought up to date in
/// memory with the files that changed since.
///
/// # Errors
///
/// Returns the error of loading or analyzing the project.
pub(crate) fn analyzed(mut configuration: Configuration, color_choice: ColorChoice) -> Result<Server, Error> {
    configuration.include_every_use()?;
    let orchestrator = whole_workspace(&configuration, color_choice, false)?;
    let (mut server, _) = restored_server(&configuration, &orchestrator, None)?;
    server.keep_restored_analysis();
    server.analyze_changed()?;

    Ok(server)
}

/// A method marked `[Test]`, where it stands.
pub(crate) struct Test {
    pub(crate) name: String,
    pub(crate) namespace: String,
    /// The line of its name, and where its name starts.
    pub(crate) line: u32,
    pub(crate) start: u32,
}

/// The test that holds `offset` of the file `file_id`, when a test holds it.
pub(crate) fn test_at(server: &Server, file_id: FileId, offset: u32) -> Option<Test> {
    let (class, method) = holder(server, file_id, offset)?;
    if !method.attributes.iter().any(|attribute| attribute.name.as_bytes().eq_ignore_ascii_case(TEST_ATTRIBUTE)) {
        return None;
    }
    let name = method.name_span?;
    let file = file_of(server, method.span).ok()?;
    let class = server.codebase().class_likes.get(&class)?;
    let class = dotted(class.original_name.as_bytes());

    Some(Test {
        name: dotted(method.original_name.as_bytes()),
        namespace: class.rsplit_once('.').map_or_else(String::new, |(namespace, _)| namespace.to_owned()),
        line: line_of(&file, name.start.offset) + 1,
        start: name.start.offset,
    })
}

/// Whether a call of `callee` is one of the method `declared`, whose overrides and overridden stand in `family`. A call
/// of plain PHP names its class and its method in any letter case, so both are compared by their keys.
pub(crate) fn calls(
    server: &Server,
    callee: FunctionLikeIdentifier,
    declared: FunctionLikeIdentifier,
    family: &HashSet<Word>,
) -> bool {
    match (callee, declared) {
        (FunctionLikeIdentifier::Method(class, method), FunctionLikeIdentifier::Method(declaring, name)) => {
            let codebase = server.codebase();
            let class = codebase.class_key(class);

            codebase.method_key(class, method) == name && (class == declaring || family.contains(&class))
        }
        _ => callee == declared,
    }
}

/// The methods marked `[Test]` that call a declaration, the project's and then the standard library's in `library`,
/// one line each, or nothing when there is none. The calls of the project's are taken out of `uses`.
fn tests(server: &Server, uses: &mut Vec<Use>, library: Vec<(String, String)>) -> String {
    let mut listed: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::default();
    uses.retain(|used| {
        let Some(test) = test_at(server, used.file, used.at).filter(|_| used.call) else {
            return true;
        };
        if seen.insert((used.file, test.start)) {
            listed.push((test.name, format!("{}:{}", used.path, test.line)));
        }

        false
    });
    listed.extend(library);
    if listed.is_empty() {
        return String::new();
    }

    let count = listed.len();
    let width = listed.iter().take(TESTS_LISTED).map(|(name, _)| name.len()).max().unwrap_or_default();
    let mut shown = String::from("\nIts tests:\n");
    for (name, place) in listed.into_iter().take(TESTS_LISTED) {
        let _ = writeln!(shown, "  {name:width$}   {place}");
    }
    if count > TESTS_LISTED {
        let _ = writeln!(shown, "  {} in all.", counted(count, "test", "tests"));
    }

    shown
}

/// Each declaration `name` is the full name of or an ending of, in order of their full names.
pub(crate) fn named(server: &Server, name: &str) -> Vec<Declaration> {
    let last = name.rsplit('.').next().unwrap_or_default().as_bytes();
    let mut found: Vec<Declaration> = declarations(server, move |short, _| short == last)
        .filter(|declaration| match built_in(name) {
            Some(_) => declaration.name == name,
            None => ends_in(&declaration.name, name),
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    without_constructors(&mut found);

    found
}

/// The project's methods that are like `declaration`, one line each, or nothing when none is.
fn like(server: &Server, declaration: &Declaration) -> String {
    let files = server.database().files().filter(|file| file.file_type == FileType::Host).collect::<Vec<_>>();
    let found = similar::alike(&files, declaration.line_of.file_id, declaration.line_of.start.offset);
    if found.is_empty() {
        return String::new();
    }

    let holds = |span: Span, name: Span| {
        span.file_id == name.file_id && span.start.offset <= name.start.offset && name.end.offset <= span.end.offset
    };
    let named: Vec<Declaration> =
        functions(server, |_, span| found.iter().any(|method| holds(span, method.name))).collect();
    let rows: Vec<(u32, &Declaration, String)> = found
        .iter()
        .filter_map(|method| {
            let declaration = named.iter().find(|declaration| {
                declaration.line_of.file_id == method.name.file_id
                    && declaration.line_of.start.offset == method.name.start.offset
            })?;
            let file = file_of(server, method.name).ok()?;
            let line = line_of(&file, method.name.start.offset) + 1;

            Some((method.share, declaration, format!("{}:{line}", String::from_utf8_lossy(&file.name))))
        })
        .collect();
    let width = rows.iter().map(|(_, declaration, _)| declaration.name.len()).max().unwrap_or_default();

    let mut shown = String::from("\nLike it:\n");
    for (share, declaration, place) in rows {
        let _ = writeln!(shown, "  {share}%  {:width$}   {place}", declaration.name);
    }

    shown
}

/// The built-in type `name` is, or is a member of.
pub(crate) fn built_in(name: &str) -> Option<&'static str> {
    let first = name.split('.').next()?;

    BUILT_IN_TYPES.into_iter().find(|built_in| *built_in == first)
}

/// The class PHP declares for the built-in type `name`, whose uses are the places that name the type. A type such as
/// `string` has none.
fn built_in_class(server: &Server, name: &str) -> Option<Declaration> {
    let full = format!("Sharp.{name}");
    let last = name.as_bytes();

    classes(server, move |short, _| short == last).find(|declaration| declaration.name == full)
}

/// The type `name` and the signature of each member a developer calls on it, in the order the library declares them.
fn built_in_members(server: &Server, name: &str) -> Result<String, Error> {
    let prefix = format!("{name}.");
    let mut held: Vec<Declaration> =
        functions(server, |_, _| true).filter(|member| member.name.starts_with(&prefix)).collect();
    held.sort_by_cached_key(|member| {
        let file = server.database().get(&member.span.file_id).ok().map(|file| file.name.to_vec());

        (file, member.span.start.offset)
    });

    let mut shown = format!("{name}\n");
    for member in held {
        let file = file_of(server, member.span)?;
        let contents = String::from_utf8_lossy(file.sharp_source());
        let _ = writeln!(shown, "    {}", written(server, &contents, &member));
    }

    Ok(shown)
}

/// The constructor the class `class`, by its full name, writes.
pub(crate) fn constructor(server: &Server, class: &str) -> Option<Declaration> {
    let short = class.rsplit('.').next().unwrap_or_default().as_bytes();
    let name = format!("{class}.{}", String::from_utf8_lossy(short));

    declarations(server, move |written, _| written == short).find(|declaration| {
        declaration.name == name
            && matches!(
                declaration.what,
                What::Callee(FunctionLikeIdentifier::Method(_, method))
                    if method.as_bytes().eq_ignore_ascii_case(b"__construct")
            )
    })
}

/// Removes each constructor whose class is found too, since the two are one answer.
pub(crate) fn without_constructors(found: &mut Vec<Declaration>) {
    let classes: HashSet<String> = found
        .iter()
        .filter(|declaration| matches!(declaration.what, What::Class(_)))
        .map(|declaration| declaration.name.clone())
        .collect();
    found.retain(|declaration| {
        let constructs = matches!(
            declaration.what,
            What::Callee(FunctionLikeIdentifier::Method(_, method))
                if method.as_bytes().eq_ignore_ascii_case(b"__construct")
        );

        !constructs || declaration.name.rsplit_once('.').is_none_or(|(class, _)| !classes.contains(class))
    });
}

/// `count` of a thing, as `1 use` or `5,507 uses`.
pub(crate) fn counted(count: usize, one: &str, several: &str) -> String {
    let digits = count.to_string();
    let mut written = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }

    format!("{written} {}", if count == 1 { one } else { several })
}

/// The names as a sentence lists them: `A, B and C`.
pub(crate) fn listed(names: &[String]) -> String {
    match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
        None => String::new(),
    }
}

/// Whether `span` is of a stub, which says what PHP or an extension of it declares.
fn is_stub(server: &Server, span: Span) -> bool {
    server
        .database()
        .get(&span.file_id)
        .is_ok_and(|file| !matches!(file.file_type, FileType::Host | FileType::Vendored) && Dialect::of(&file).is_php())
}

/// Removes what PHP's stubs declare when PHP# code has the name too, as `Sharp.Text.Regex` beside the `Regex` of an
/// extension.
pub(crate) fn without_stubs(server: &Server, found: &mut Vec<Declaration>) {
    if found.iter().any(|declaration| !is_stub(server, declaration.span)) {
        found.retain(|declaration| !is_stub(server, declaration.span));
    }
}

/// The declarations whose names are nearest `name`, those of PHP's stubs only when no other is near.
pub(crate) fn near(server: &Server, name: &str) -> Vec<String> {
    let names = |stub: bool| {
        declarations(server, move |_, span| is_stub(server, span) == stub).map(|declaration| declaration.name)
    };
    let near = nearest(names(false), name);

    if near.is_empty() { nearest(names(true), name) } else { near }
}

/// The three names whose ending is nearest `name`, among those near enough to be a slip of it. An ending has as many
/// parts as `name`, so `Ordre.total` is near `App.Shop.Order.total`, and no other `total`.
pub(crate) fn nearest(names: impl Iterator<Item = String>, name: &str) -> Vec<String> {
    let parts = name.split('.').count();
    let short = |name: &str| {
        let start = name.rmatch_indices('.').nth(parts - 1).map_or(0, |(at, _)| at + 1);

        name[start..].to_ascii_lowercase()
    };
    let wanted = short(name);
    let most = (wanted.len() / 3).max(2);
    let mut near: Vec<(usize, String)> = names
        .filter_map(|name| {
            let distance = distance(&short(&name), &wanted);

            (distance <= most && distance < wanted.len()).then_some((distance, name))
        })
        .collect();
    near.sort();
    near.dedup();

    near.into_iter().take(3).map(|(_, name)| name).collect()
}

/// How many letters to add, remove or change to turn `from` into `to`.
fn distance(from: &str, to: &str) -> usize {
    let to: Vec<u8> = to.bytes().collect();
    let mut row: Vec<usize> = (0..=to.len()).collect();
    for (at, letter) in from.bytes().enumerate() {
        let mut before = row[0];
        row[0] = at + 1;
        for (column, other) in to.iter().enumerate() {
            let changed = before + usize::from(letter != *other);
            before = row[column + 1];
            row[column + 1] = changed.min(before + 1).min(row[column] + 1);
        }
    }

    row[to.len()]
}

/// Whether `name` is `full` or an ending of it that starts after a `.`.
pub(crate) fn ends_in(full: &str, name: &str) -> bool {
    full.strip_suffix(name).is_some_and(|before| before.is_empty() || before.ends_with('.'))
}

/// A name of the codebase as PHP# writes it.
pub(crate) fn dotted(name: &[u8]) -> String {
    String::from_utf8_lossy(name).replace('\\', ".")
}

/// Every function, method, property, constant and enum case of the codebase that has a name.
pub(crate) fn declarations<'s>(server: &'s Server, keep: impl Keep + 's) -> impl Iterator<Item = Declaration> + 's {
    classes(server, keep).chain(functions(server, keep)).chain(members(server, keep))
}

/// Whether to make the declaration of this short name, as the answer writes it, at this span. A codebase holds far more
/// declarations than one answer reads, and each one made is a new name.
pub(crate) trait Keep: Fn(&[u8], Span) -> bool + Copy {}

impl<F: Fn(&[u8], Span) -> bool + Copy> Keep for F {}

/// The part of the PHP name `name` after its last namespace.
fn short(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name)
}

/// Every class, interface, trait and enum of the codebase that has a name.
fn classes<'s>(server: &'s Server, keep: impl Keep + 's) -> impl Iterator<Item = Declaration> + 's {
    server.codebase().class_likes.values().filter_map(move |metadata| {
        let line_of = metadata.name_span?;
        if !keep(short(metadata.original_name.as_bytes()), metadata.span) {
            return None;
        }
        let name = dotted(metadata.original_name.as_bytes());

        Some(Declaration { name, what: What::Class(metadata.original_name), span: metadata.span, line_of })
    })
}

/// Each namespace `name` is the full name of or an ending of, with its classes and functions in order of their names.
pub(crate) fn namespaces(server: &Server, name: &str) -> BTreeMap<String, Vec<Declaration>> {
    let held = classes(server, |_, _| true).chain(
        functions(server, |_, _| true)
            .filter(|declaration| matches!(declaration.what, What::Callee(FunctionLikeIdentifier::Function(_)))),
    );
    let mut namespaces: BTreeMap<String, Vec<Declaration>> = BTreeMap::new();
    for declaration in held {
        let outer = declaration.name.rsplit_once('.').map_or("", |(outer, _)| outer);
        if ends_in(outer, name) {
            namespaces.entry(outer.to_owned()).or_default().push(declaration);
        }
    }
    for inside in namespaces.values_mut() {
        inside.sort_by(|a, b| a.name.cmp(&b.name));
    }

    namespaces
}

/// The classes and functions of the namespace `name` ends, each with its place, or none when no namespace ends so.
fn namespace(server: &Server, name: &str) -> Result<Option<String>, Error> {
    let mut shown = String::new();
    for (full, inside) in namespaces(server, name) {
        let _ = writeln!(shown, "namespace {full}");
        for declaration in inside {
            let file = file_of(server, declaration.span)?;
            let line = line_of(&file, declaration.line_of.start.offset) + 1;
            let _ = writeln!(shown, "    {}  {}:{line}", declaration.name, String::from_utf8_lossy(&file.name));
        }
    }

    Ok((!shown.is_empty()).then_some(shown))
}

/// Each member the class `class` declares, in the order it writes them, with its signature.
pub(crate) fn member_list(server: &Server, class: &Declaration) -> Result<Vec<(Declaration, String)>, Error> {
    let (file_id, start, end) = (class.span.file_id, class.span.start.offset, class.span.end.offset);
    let inside =
        move |_: &[u8], span: Span| span.file_id == file_id && start <= span.start.offset && span.end.offset <= end;
    let mut held: Vec<Declaration> = functions(server, inside).chain(members(server, inside)).collect();
    held.sort_by_key(|member| member.span.start.offset);

    let file = file_of(server, class.span)?;
    let contents = String::from_utf8_lossy(file.sharp_source());

    Ok(held
        .into_iter()
        .map(|member| {
            let signature = written(server, &contents, &member);

            (member, signature)
        })
        .collect())
}

/// Every property, constant and enum case, under the class that declares it.
fn members<'s>(server: &'s Server, keep: impl Keep + 's) -> impl Iterator<Item = Declaration> + 's {
    server.codebase().class_likes.iter().flat_map(move |(class, metadata)| {
        let declaration = move |member: Word, span: Span, line_of: Span| {
            let written = member.as_bytes();
            let written = written.strip_prefix(b"$").unwrap_or(written);
            if !keep(written, span) {
                return None;
            }
            let name = format!("{}.{}", dotted(metadata.original_name.as_bytes()), dotted(written));

            Some(Declaration { name, what: What::Member { class: *class, member }, span, line_of })
        };
        let properties = metadata
            .properties
            .iter()
            .filter(|(name, _)| metadata.declaring_property_ids.get(*name) == Some(&metadata.name))
            .filter_map(|(name, property)| Some((*name, property.span.or(property.name_span)?, property.name_span?)));
        let constants = metadata
            .constants
            .iter()
            .filter(|(_, constant)| {
                metadata.span.file_id == constant.span.file_id
                    && metadata.span.start.offset <= constant.span.start.offset
                    && constant.span.end.offset <= metadata.span.end.offset
            })
            .map(|(name, constant)| (*name, constant.span, constant.span));
        let cases = metadata.enum_cases.iter().map(|(name, case)| (*name, case.span, case.name_span));

        properties
            .chain(constants)
            .chain(cases)
            .filter_map(move |(name, span, line_of)| declaration(name, span, line_of))
    })
}

/// Every function and method of the codebase that has a name.
fn functions<'s>(server: &'s Server, keep: impl Keep + 's) -> impl Iterator<Item = Declaration> + 's {
    let codebase = server.codebase();

    codebase.function_likes.iter().filter_map(move |((class, member), metadata)| {
        let line_of = metadata.name_span?;
        let original = metadata.original_name.as_bytes();
        let (name, callee) = if class.is_empty() {
            if !keep(short(original), metadata.span) {
                return None;
            }

            (dotted(original), FunctionLikeIdentifier::Function(*member))
        } else {
            // A constructor is written with its class's name, so its own name never matches.
            if original != b"__construct" && !keep(original, metadata.span) {
                return None;
            }
            let owner = codebase.class_likes.get(class)?;
            // The constructor a class doesn't write stands where the class does.
            if owner.span == metadata.span {
                return None;
            }
            let owner = owner.original_name;
            let written = if original == b"__construct" { short(owner.as_bytes()) } else { original };
            if original == b"__construct" && !keep(written, metadata.span) {
                return None;
            }

            // An extension member is called on the type it extends, so that type names it, and not the class that
            // declares it. A built-in type has no members of its own, only those a stub's comment says PHP# calls.
            let owner = match extended(server, metadata) {
                Some(receiver) => receiver,
                None => {
                    let owner = dotted(owner.as_bytes());
                    match owner.strip_prefix("Sharp.").filter(|name| built_in(name) == Some(*name)) {
                        Some(built_in) if stub_signature(server, metadata.span).is_some() => built_in.to_owned(),
                        Some(_) => return None,
                        None => owner,
                    }
                }
            };

            let name = format!("{owner}.{}", dotted(written));

            (name, FunctionLikeIdentifier::Method(*class, *member))
        };

        Some(Declaration { name, what: What::Callee(callee), span: metadata.span, line_of })
    })
}

/// The name of the type an extension member extends, as PHP# writes it, or none for every other method.
fn extended(server: &Server, metadata: &FunctionLikeMetadata) -> Option<String> {
    let receiver = match &metadata.extension_receiver {
        Some(receiver) => receiver.as_ref(),
        None if metadata.flags.is_extension_method() || metadata.flags.is_extension_property() => {
            metadata.parameters.first()?.type_declaration_metadata.as_ref()?
        }
        None => return None,
    };
    let file = file_of(server, receiver.span).ok()?;
    let written = file.sharp_source().get(receiver.span.start.offset as usize..receiver.span.end.offset as usize)?;
    let written = String::from_utf8_lossy(written);
    let base = written.split(['<', '?']).next().unwrap_or_default().trim();
    if built_in(base).is_some() {
        return Some(base.to_owned());
    }

    let class = receiver.type_union.types.iter().find_map(|atomic| match atomic {
        TAtomic::Object(object) => server.codebase().get_class_like(object.get_name()?),
        _ => None,
    });

    Some(class.map_or_else(|| dotted(base.as_bytes()), |class| dotted(class.original_name.as_bytes())))
}

/// How PHP# calls the method a PHP stub declares at `span`, as the comment above it says, or none where it says nothing.
fn stub_signature(server: &Server, span: Span) -> Option<String> {
    let file = file_of(server, span).ok()?;
    let contents = String::from_utf8_lossy(file.contents());
    let before = contents.get(..span.start.offset as usize)?;
    let comment = &before[before.rfind("/**")?..];
    // The comment is this method's only when nothing but its modifiers stands after it.
    let (comment, between) = comment.split_once("*/")?;
    if between.contains(['{', '}', ';']) {
        return None;
    }
    let (_, signature) = comment.split_once(STUB_SIGNATURE)?;

    Some(signature.split_once('`')?.0.to_owned())
}

/// The line of `file` that `offset` stands on, where `offset` is a place in the PHP# the parser reads, which for a
/// `.sharphtml` view is the class it compiles to.
pub(crate) fn line_of(file: &File, offset: u32) -> u32 {
    file.line_number(file.contents_offset(offset, false))
}

/// The file that holds `span`.
pub(crate) fn file_of(server: &Server, span: Span) -> Result<std::sync::Arc<File>, Error> {
    Ok(server.database().get(&span.file_id)?)
}

/// The path, comment and signature of `declaration`, each on lines of its own.
fn declared(server: &Server, declaration: &Declaration) -> Result<String, Error> {
    let file = file_of(server, declaration.span)?;
    let contents = String::from_utf8_lossy(file.sharp_source());
    let line = line_of(&file, declaration.line_of.start.offset);
    let mut shown = format!("{}:{}\n", String::from_utf8_lossy(&file.name), line + 1);

    let start = declaration.span.start.offset as usize;
    let before: Vec<&str> = contents[..start].lines().collect();
    // The last of these lines is the indentation before the declaration on its own line.
    let above = before.len().saturating_sub(usize::from(!contents[..start].ends_with('\n')));
    // A stub's comment describes what plain PHP receives, so it is left out.
    let above = if stub_signature(server, declaration.span).is_some() { 0 } else { above };
    let comment = before[..above]
        .iter()
        .rev()
        .map(|line| line.trim())
        .take_while(|line| line.starts_with("//") || line.starts_with("/*") || line.starts_with('*'))
        .collect::<Vec<_>>();
    for line in comment.iter().rev() {
        let _ = writeln!(shown, "{line}");
    }

    let _ = writeln!(shown, "{}", written(server, &contents, declaration));

    Ok(shown)
}

/// The signature `contents` writes for `declaration`, or the one a stub's comment says PHP# calls it by.
fn written(server: &Server, contents: &str, declaration: &Declaration) -> String {
    if let Some(signature) = stub_signature(server, declaration.span) {
        return signature;
    }

    let start = declaration.span.start.offset as usize;
    // A property's or a constant's span may start at its name, so its declaration is read from the start of its line.
    let from = match declaration.what {
        What::Member { .. } => member_start(contents, start),
        _ => start,
    };

    signature(&contents[from..declaration.span.end.offset as usize])
}

/// Where the declaration of the member that starts at `start` of `contents` begins: at the start of its line, or, for
/// a parameter on the line of its parameter list, after the `(` or the `,` before it.
pub(crate) fn member_start(contents: &str, start: usize) -> usize {
    let line = contents[..start].rfind('\n').map_or(0, |at| at + 1);
    let mut depth = 0_i32;
    let mut comma = None;
    for (at, byte) in contents.as_bytes()[line..start].iter().enumerate().rev() {
        match byte {
            b')' | b']' | b'>' => depth += 1,
            b'(' if depth == 0 => return comma.unwrap_or(line + at + 1),
            b'(' | b'[' | b'<' => depth -= 1,
            b',' if depth == 0 => comma = comma.or(Some(line + at + 1)),
            _ => {}
        }
    }

    line
}

/// What `declaration`, a function's or a method's source, writes before its body, on one line.
pub(crate) fn signature(declaration: &str) -> String {
    let bytes = declaration.as_bytes();
    let mut depth = 0_i32;
    let mut end = bytes.len();
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'{' | b';' if depth == 0 => {
                end = at;
                break;
            }
            b'=' if depth == 0 && bytes.get(at + 1) == Some(&b'>') => {
                end = at;
                break;
            }
            _ => {}
        }
    }

    declaration[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where the name of the call written at `start..end` of `contents` stands: before the parentheses of its arguments,
/// which end the call.
pub(crate) fn name_offset(contents: &[u8], start: u32, end: u32) -> u32 {
    let call = &contents[start as usize..end as usize];
    let mut depth = 0_i32;
    for (at, byte) in call.iter().enumerate().rev() {
        match byte {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    let name_end = without_type_arguments(call[..at].trim_ascii_end()).len();

                    return start + u32::try_from(name_end.saturating_sub(1)).unwrap_or_default();
                }
            }
            _ => {}
        }
    }

    start
}

/// `callee` up to the name it calls, without the type arguments written after it, as `pair` of `pair<List<int>>`.
fn without_type_arguments(callee: &[u8]) -> &[u8] {
    if !callee.ends_with(b">") {
        return callee;
    }
    let mut depth = 0_i32;
    for (at, byte) in callee.iter().enumerate().rev() {
        match byte {
            b'>' => depth += 1,
            b'<' => {
                depth -= 1;
                if depth == 0 {
                    return callee[..at].trim_ascii_end();
                }
            }
            _ => {}
        }
    }

    callee
}

/// The innermost function or method that holds `offset` of the file `file_id`, with the class that declares it.
fn holder(server: &Server, file_id: FileId, offset: u32) -> Option<(Word, &FunctionLikeMetadata)> {
    let codebase = server.codebase();
    // What PHP# adds to a class, as its `parse`, stands where the class does and holds no code.
    let written = |class: &Word, metadata: &FunctionLikeMetadata| {
        codebase.class_likes.get(class).is_none_or(|owner| owner.span != metadata.span)
    };
    let holds = |metadata: &FunctionLikeMetadata| {
        metadata.name_span.is_some()
            && metadata.span.file_id == file_id
            && metadata.span.start.offset <= offset
            && offset < metadata.span.end.offset
    };

    codebase
        .function_likes
        .iter()
        .filter(|((class, _), metadata)| holds(metadata) && written(class, metadata))
        .min_by_key(|(_, metadata)| metadata.span.end.offset - metadata.span.start.offset)
        .map(|((class, _), metadata)| (*class, &**metadata))
}

/// The short name of the innermost function or method that holds `offset` of the file `file_id`, as `Invoice.print`.
fn within(server: &Server, file_id: FileId, offset: u32) -> String {
    let codebase = server.codebase();
    let Some((class, metadata)) = holder(server, file_id, offset) else {
        return String::new();
    };
    let last = |name: &[u8]| dotted(name).rsplit('.').next().unwrap_or_default().to_owned();
    let member = last(metadata.original_name.as_bytes());

    match codebase.class_likes.get(&class) {
        // A constructor is named after its class, spec section 3.
        Some(class) if metadata.original_name.as_bytes() == b"__construct" => last(class.original_name.as_bytes()),
        Some(class) => format!("{}.{member}", last(class.original_name.as_bytes())),
        None => member,
    }
}

/// The places of the project that use a declaration, and those that may.
pub(crate) struct Found {
    pub(crate) uses: Vec<Use>,
    /// Places that name the member on a value whose type is unknown.
    pub(crate) unknown: Vec<Use>,
    /// Places that write the name in a file that doesn't parse.
    pub(crate) unparsed: Vec<Use>,
}

/// The declaring class of a method and the classes it overrides or implements it from, and those that override it.
pub(crate) fn family(server: &Server, what: What) -> HashSet<Word> {
    let mut family = HashSet::default();
    let What::Callee(FunctionLikeIdentifier::Method(declaring, method)) = what else {
        return family;
    };
    if method.as_bytes().eq_ignore_ascii_case(b"__construct") {
        return family;
    }

    let codebase = server.codebase();
    let declares = |class: &Word| {
        codebase.function_likes.get(&(*class, method)).is_some_and(|metadata| metadata.name_span.is_some())
    };
    let ancestors = |class: &Word| {
        codebase
            .class_likes
            .get(class)
            .into_iter()
            .flat_map(|metadata| metadata.all_parent_classes.iter().chain(&metadata.all_parent_interfaces))
            .copied()
    };
    // The classes this one takes the method from, this one, and every class under it. A sibling's own method stays
    // out, because a call that runs it never runs this one.
    family.extend(ancestors(&declaring).filter(declares));
    family.insert(declaring);
    for (class, _) in &codebase.class_likes {
        if ancestors(class).any(|ancestor| ancestor == declaring) {
            family.insert(*class);
        }
    }

    family
}

/// The line `offset` of `file` stands on, as a use.
fn used_at(server: &Server, file: &File, offset: u32) -> Use {
    let line = line_of(file, offset);
    let text =
        String::from_utf8_lossy(file.contents()).lines().nth(line as usize).unwrap_or_default().trim().to_owned();

    Use {
        path: String::from_utf8_lossy(&file.name).into_owned(),
        line: line + 1,
        within: within(server, file.id, offset),
        text,
        file: file.id,
        at: offset,
        call: false,
    }
}

/// The line that writes `new` before the class name at `start` of `file`, or names the class there, as a use.
pub(crate) fn class_named_at(server: &Server, file: &File, start: u32) -> Use {
    let call = file.sharp_source()[..start as usize].trim_ascii_end().ends_with(b"new");

    Use { call, ..used_at(server, file, start) }
}

/// Where `contents` writes `word` on its own.
pub(crate) fn words<'a>(contents: &'a [u8], word: &'a [u8]) -> impl Iterator<Item = u32> + 'a {
    let is_part = |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');

    contents.windows(word.len().max(1)).enumerate().filter_map(move |(at, window)| {
        let alone = window == word
            && !is_part(at.checked_sub(1).and_then(|before| contents.get(before)))
            && !is_part(contents.get(at + word.len()));

        if alone { u32::try_from(at).ok() } else { None }
    })
}

/// Every place of the project that uses `declaration`, or may, in order of its path and line.
pub(crate) fn uses(server: &Server, declaration: &Declaration) -> Found {
    let short = declaration.name.rsplit('.').next().unwrap_or_default();
    let family = family(server, declaration.what);
    let files = server.database().files().filter(|file| file.file_type == FileType::Host).collect::<Vec<_>>();
    // A class's uses are read from each file that writes its name, which is many files for a common name.
    let per_file = files.par_iter().map(|file| {
        let mut found = Found { uses: Vec::new(), unknown: Vec::new(), unparsed: Vec::new() };
        if let What::Class(name) = declaration.what
            && words(file.contents(), short.as_bytes()).next().is_some()
        {
            for (start, _) in server.name_references(file.id, name.as_bytes()) {
                if file.id != declaration.line_of.file_id || start != declaration.line_of.start.offset {
                    found.uses.push(class_named_at(server, file, start));
                }
            }
        }

        // A `new` records no call, so a constructor's uses are the names of its class that follow `new`.
        if let What::Callee(FunctionLikeIdentifier::Method(class, method)) = declaration.what
            && method.as_bytes().eq_ignore_ascii_case(b"__construct")
            && words(file.contents(), short.as_bytes()).next().is_some()
            && let Some(class) = server.codebase().class_likes.get(&class)
        {
            for (start, _) in server.name_references(file.id, class.original_name.as_bytes()) {
                let used = class_named_at(server, file, start);
                if used.call {
                    found.uses.push(used);
                }
            }
        }

        for ((start, end), targets) in server.call_targets(file.id) {
            let target = targets.iter().find(|target| is_of(server, target, declaration.what, &family));
            let unknown = targets.iter().any(
                |target| matches!(target, CallTarget::Unknown { member } if member.as_bytes() == short.as_bytes()),
            );

            if let Some(target) = target {
                let offset = match target {
                    CallTarget::FunctionLike { .. } => name_offset(file.sharp_source(), start, end),
                    _ => start,
                };
                let call = matches!(target, CallTarget::FunctionLike { .. });
                let mut used = Use { call, ..used_at(server, file, offset) };
                if family.len() > 1
                    && let Some(through) = called_through(server, target)
                {
                    let _ = write!(used.within, " through {through}");
                }
                found.uses.push(used);
            } else if unknown && !matches!(declaration.what, What::Class(_)) {
                found.unknown.push(used_at(server, file, start));
            }
        }

        if server.parse_failed(file.id) {
            // The parse error is why a type here is unknown, so such a place is listed under it alone.
            found.unknown.clear();
            let listed: HashSet<u32> = found
                .uses
                .iter()
                .filter(|used| used.path.as_bytes() == file.name.as_ref())
                .map(|used| used.line)
                .collect();
            for offset in words(file.sharp_source(), short.as_bytes()) {
                let used = used_at(server, file, offset);
                if !listed.contains(&used.line) {
                    found.unparsed.push(used);
                }
            }
        }

        found
    });
    let mut found = per_file.reduce(
        || Found { uses: Vec::new(), unknown: Vec::new(), unparsed: Vec::new() },
        |mut all, part| {
            all.uses.extend(part.uses);
            all.unknown.extend(part.unknown);
            all.unparsed.extend(part.unparsed);
            all
        },
    );
    for places in [&mut found.uses, &mut found.unknown, &mut found.unparsed] {
        places.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    }
    // A file that doesn't parse lists a line once, however often it writes the word.
    found.unparsed.dedup_by(|a, b| a.path == b.path && a.line == b.line);

    found
}

/// The short name of the class a call names, which it was called through.
fn called_through(server: &Server, target: &CallTarget) -> Option<String> {
    let CallTarget::FunctionLike { callee, class } = target else {
        return None;
    };
    let class = class.or(match callee {
        FunctionLikeIdentifier::Method(class, _) => Some(*class),
        _ => None,
    })?;
    let name = dotted(server.codebase().class_likes.get(&class)?.original_name.as_bytes());

    Some(name.rsplit('.').next().unwrap_or_default().to_owned())
}

/// Whether `target` is a use of the declaration `what`, whose overrides and overridden stand in `family`.
fn is_of(server: &Server, target: &CallTarget, what: What, family: &HashSet<Word>) -> bool {
    match (target, what) {
        (CallTarget::FunctionLike { callee, .. }, What::Callee(declared)) => calls(server, *callee, declared, family),
        // A `nameof` names a method as it names a property.
        (CallTarget::Member { class, member }, What::Callee(FunctionLikeIdentifier::Method(_, name))) => {
            *member == name && family.contains(class)
        }
        (
            CallTarget::Member { class, member } | CallTarget::Property { class, property: member },
            What::Member { class: declared_in, member: declared },
        ) => {
            let bare = |name: &Word| dotted(name.as_bytes()).trim_start_matches('$').to_owned();

            *class == declared_in && bare(member) == bare(&declared)
        }
        _ => false,
    }
}

/// One line for each use: its place, what holds it and its text, in columns.
fn table(uses: &[Use]) -> String {
    let places: Vec<String> = uses.iter().map(|used| format!("{}:{}", used.path, used.line)).collect();
    let place_width = places.iter().map(String::len).max().unwrap_or_default();
    // A use outside every method, as in a file that doesn't parse, names none.
    let held = |used: &Use| if used.within.is_empty() { String::new() } else { format!("in {}", used.within) };
    let holders: Vec<String> = uses.iter().map(held).collect();
    let holder_width = holders.iter().map(String::len).max().unwrap_or_default();
    let mut table = String::new();
    for ((used, place), holder) in uses.iter().zip(&places).zip(&holders) {
        let gap = if holder_width == 0 { "" } else { "  " };
        let _ = writeln!(table, "{place:place_width$}  {holder:holder_width$}{gap}{}", used.text);
    }

    table
}

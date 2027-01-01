//! Runs a PHP# file through the checker as `mago` runs it, then hands the checked program to the test.

// Each test file uses only some of the library declarations. A library file that fails to parse or an analysis that
// fails is a broken test, so it panics instead of joining the checker's refusal, and its message prints what failed.
#![allow(
    dead_code,
    clippy::panic,
    clippy::expect_used,
    clippy::use_debug,
    clippy::panic_in_result_fn,
    clippy::unwrap_in_result
)]

use std::borrow::Cow;
use std::sync::LazyLock;

use mago_allocator::LocalArena;
use mago_analyzer::Analyzer;
use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::effects::Effects;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::r#extern::extern_namespace_classes;
use mago_codex::populator::populate_codebase_targeted;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_codex::symbol::SymbolIdentifier;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_database::file::FolderNamespace;
use mago_hash::HashSet;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_php_version::PHPVersion;
use mago_prelude::Prelude;
use mago_reporting::Issue;
use mago_semantics::SemanticsChecker;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::InlineForms;
use mago_sharp_bridge::Refusal;
use mago_sharp_bridge::check;
use mago_sharp_bridge::inline_forms;
use mago_sharp_bridge::runtime_tests;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Program;
use mago_syntax::dialect::Dialect;
use mago_syntax::parser::parse_file;
use mago_syntax::parser::parse_file_with_dialect;
use mago_syntax::settings::ParserSettings;
use mago_tables::Tables;
use mago_tables::check::load::Plain;
use mago_word::WordSet;
use mago_word::empty_word;

#[path = "../../../../tests/support/sharp_files.rs"]
pub mod sharp_files;
#[path = "../../../../tests/support/sharp_words.rs"]
mod sharp_words;

#[path = "../../../../tests/support/effect_classes.rs"]
pub mod effect_classes;
#[path = "../../../../tests/support/prelude_population.rs"]
mod prelude_population;

use prelude_population::populate_on_prelude;

/// `Lib\Model`, a plain PHP parent whose accessors read and write an attribute by name, as Eloquent's do.
pub const MODEL: (&str, &str) = (
    "src/Lib/Model.php",
    "<?php namespace Lib; class Model { public function getAttribute(string $key): \\Address { return new \\Address(); } public function setAttribute(string $key, mixed $value): void {} }",
);

/// `Address`, the PHP# class `MODEL`'s accessors return.
pub const ADDRESS: (&str, &str) = ("src/Address.sharp", "class Address\n{\n}\n");

/// `Lib\Field`, an attribute for any declaration with an optional value, label and limit.
pub const FIELD: (&str, &str) = (
    "src/Lib/Field.php",
    "<?php namespace Lib; #[\\Attribute(\\Attribute::TARGET_ALL)] final class Field { public function __construct(mixed $value = null, ?string $label = null, int $limit = 0) {} }",
);

/// `Lib\Entity`, a repeatable attribute for any declaration with an optional label and order.
pub const ENTITY: (&str, &str) = (
    "src/Lib/Entity.php",
    "<?php namespace Lib; #[\\Attribute(\\Attribute::TARGET_ALL | \\Attribute::IS_REPEATABLE)] final class Entity { public function __construct(mixed $label = null, mixed $order = null) {} }",
);

/// `App\Tenant\Searchable`, an attribute without arguments.
pub const SEARCHABLE: (&str, &str) =
    ("src/App/Tenant/Searchable.php", "<?php namespace App\\Tenant; #[\\Attribute] final class Searchable {}");

/// `Lib\HasLabel`, an interface without methods.
pub const HAS_LABEL: (&str, &str) = ("src/Lib/HasLabel.php", "<?php namespace Lib; interface HasLabel {}");

/// `App\Tenant\Missing` and `App\Tenant\Broken`, two exceptions.
pub const FAILURES: (&str, &str) = (
    "src/App/Tenant/Failures.php",
    "<?php namespace App\\Tenant; final class Missing extends \\Exception {} final class Broken extends \\Exception {}",
);

/// The standard library's `Result`, `Error` and `ParseError`, which every `parse` gives, spec sections 10 and 31.
pub const PARSE_LIBRARY: [(&str, &str); 3] = [
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Result.sharp",
        include_str!("../../../../../composer/library/Sharp/Result.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Error.sharp",
        include_str!("../../../../../composer/library/Sharp/Error.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ParseError.sharp",
        include_str!("../../../../../composer/library/Sharp/ParseError.sharp"),
    ),
];

/// The members of `Class<T>`, spec section 25, and the reflection classes they give, which a collection's static
/// `parse` reads through `typeof(List<T>).parse`.
pub const CLASS_MEMBERS: [(&str, &str); 6] = [
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ClassMembers.sharp",
        include_str!("../../../../../composer/library/Sharp/ClassMembers.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Field.sharp",
        include_str!("../../../../../composer/library/Sharp/Field.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Method.sharp",
        include_str!("../../../../../composer/library/Sharp/Method.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Parameter.sharp",
        include_str!("../../../../../composer/library/Sharp/Parameter.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Property.sharp",
        include_str!("../../../../../composer/library/Sharp/Property.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Visibility.sharp",
        include_str!("../../../../../composer/library/Sharp/Visibility.sharp"),
    ),
];

/// The standard library's `Sharp\Int`, with a `parse` that gives a `Result` as the library's does.
pub const INT: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Int.sharp",
    "namespace Sharp;\n\npublic static class Int\n{\n    public static Result<int, ParseError> parse(Any? value) => Result.Ok(0);\n}\n",
);

/// The standard library's `Sharp\Float`, with a `parse` that gives a `Result` as the library's does.
pub const FLOAT: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Float.sharp",
    "namespace Sharp;\n\npublic static class Float\n{\n    public static Result<float, ParseError> parse(Any? value) => Result.Ok(0.0);\n}\n",
);

/// The standard library's package in `vendor/`. A checked file under it is the standard library's, as the loader marks
/// a file whose nearest `composer.json` names the package.
const STANDARD_LIBRARY: &str = "vendor/heyjordanparker/php-sharp-composer/";

/// The prelude a user's `mago` decodes, which mago-prelude encodes, so every test checks against it.
pub static PRELUDE: LazyLock<Prelude> =
    LazyLock::new(|| Prelude::decode(mago_prelude::ENCODED).expect("mago-prelude encodes a prelude that decodes"));
static PLUGIN_REGISTRY: LazyLock<PluginRegistry> = LazyLock::new(PluginRegistry::with_library_providers);

/// The members of a `List`, a `Map`, a `Set` and an `Iterable`, whose inline forms every project's lowering inlines, as
/// `mago compile` does.
const COLLECTION_MEMBERS: [(&str, &str); 4] = [
    effect_classes::LIST_MEMBERS,
    effect_classes::MAP_MEMBERS,
    effect_classes::SET_MEMBERS,
    effect_classes::ITERABLE_MEMBERS,
];

/// The inline forms of [`COLLECTION_MEMBERS`].
static COLLECTION_MEMBER_FORMS: LazyLock<InlineForms> = LazyLock::new(|| forms_of(&COLLECTION_MEMBERS));

/// Parses `code` as the PHP# file at `path`, runs the semantic checks, scans it with the prelude, the standard
/// library's effect classes and the `library` files, each a path and its code, analyzes it and passes the result to
/// `check`, inlining the members of a collection. Returns what `then` returns for the checked program, or the refusal as
/// `line:column parse error: message` or `line:column compile error: message` lines.
pub fn checked<R>(
    path: &str,
    code: &str,
    library: &[(&str, &str)],
    then: impl FnOnce(&CheckedProgram<'_>) -> R,
) -> Result<R, Vec<String>> {
    checked_inlining(path, code, library, &COLLECTION_MEMBER_FORMS, then)
}

/// The inline forms of the standard library files in `library`, each checked alone first, as the orchestrator lowers
/// the library before the files that call it, and with the members of a collection.
pub fn library_forms(library: &[(&str, &str)]) -> InlineForms {
    let with_collection_members: Vec<(&str, &str)> = library
        .iter()
        .copied()
        .chain(COLLECTION_MEMBERS.into_iter().filter(|members| !library.contains(members)))
        .collect();

    forms_of(&with_collection_members)
}

/// The standard library files a library file at `path` is checked beside: `Class<T>`'s members and the `Result` a
/// `parse` gives, which a collection's static `parse` reads, all but the file itself.
pub fn parsed_by(path: &str) -> Vec<(&'static str, &'static str)> {
    CLASS_MEMBERS.into_iter().chain(PARSE_LIBRARY).filter(|(other, _)| *other != path).collect()
}

/// The inline forms of the standard library files in `library`, each checked first beside `Class<T>`'s members and
/// the `Result` a `parse` gives, which a collection's static `parse` reads.
fn forms_of(library: &[(&str, &str)]) -> InlineForms {
    library
        .iter()
        .flat_map(|(path, code)| {
            checked_inlining(path, code, &parsed_by(path), &InlineForms::default(), inline_forms)
                .unwrap_or_else(|refusal| panic!("{path} is checked: {refusal:?}"))
        })
        .collect()
}

/// [`checked`], with the inline forms the lowering of `code` may inline.
pub fn checked_inlining<R>(
    path: &str,
    code: &str,
    library: &[(&str, &str)],
    forms: &InlineForms,
    then: impl FnOnce(&CheckedProgram<'_>) -> R,
) -> Result<R, Vec<String>> {
    checked_file(&fixture_file(path, code), library, forms, then)
}

/// The file `path` holding `code`, as the loader marks it: the standard library's under its folder, a library's another
/// package installed in `vendor/`, and a test file, one an `autoload-dev` folder holds, under `tests/`.
fn fixture_file(path: &str, code: &str) -> File {
    let mut file = File::ephemeral(Cow::Owned(path.as_bytes().to_vec()), Cow::Owned(code.as_bytes().to_vec()));
    file.is_standard_library = path.starts_with(STANDARD_LIBRARY);
    if path.starts_with("vendor/") && !file.is_standard_library {
        file.file_type = FileType::Vendored;
    }
    if path.starts_with("tests/") {
        file.folder_namespace = Some(FolderNamespace::Test);
    }

    file
}

/// [`checked_inlining`] of `file` as the test builds it, such as a file a workspace root holds. Panics when an issue of
/// the file names a word only PHP has, in its message, help, notes or annotations.
pub fn checked_file<R>(
    file: &File,
    library: &[(&str, &str)],
    forms: &InlineForms,
    then: impl FnOnce(&CheckedProgram<'_>) -> R,
) -> Result<R, Vec<String>> {
    checked_file_with_effects(file, library, forms, |checked, _, _| then(checked))
}

/// [`checked`], which also passes `then` the codebase and the effects the check solved, as a compile holds them.
pub fn checked_with_effects<R>(
    path: &str,
    code: &str,
    library: &[(&str, &str)],
    then: impl FnOnce(&CheckedProgram<'_>, &CodebaseMetadata, &Effects) -> R,
) -> Result<R, Vec<String>> {
    checked_file_with_effects(&fixture_file(path, code), library, &COLLECTION_MEMBER_FORMS, then)
}

/// A standard library file as every check holds it, scanned once per test process: its first scan, whose class-likes and
/// members a check's names resolve against, and its scan with its own names resolved against the library's.
struct LibraryFile {
    path: &'static str,
    first: CodebaseMetadata,
    scan: CodebaseMetadata,
}

/// Every standard library file, which each check holds beside the files it is given.
static LIBRARY_FILES: LazyLock<Vec<LibraryFile>> = LazyLock::new(|| {
    let settings = Settings::default();
    let arena = LocalArena::new();
    let files: Vec<File> = effect_classes::EFFECT_CLASSES.iter().map(|(path, code)| fixture_file(path, code)).collect();
    let parsed: Vec<(&File, &Program)> = files
        .iter()
        .map(|library_file| {
            let program = parse_file(&arena, library_file);
            assert!(
                program.errors.is_empty(),
                "{} parses: {:?}",
                String::from_utf8_lossy(&library_file.name),
                program.errors
            );

            (library_file, program)
        })
        .collect();
    let firsts: Vec<CodebaseMetadata> = parsed
        .iter()
        .map(|(library_file, program)| {
            let names = NameResolver::new(&arena).resolve(program);
            scan_program(&arena, library_file, program, &names, settings.version)
        })
        .collect();
    let (namespace_classes, changing_members, extern_namespaces) = resolution(firsts.iter());

    parsed
        .iter()
        .zip(firsts)
        .zip(effect_classes::EFFECT_CLASSES.iter())
        .map(|(((library_file, program), first), (path, _))| {
            let names = NameResolver::new(&arena).resolve_in(
                program,
                &namespace_classes,
                &changing_members,
                &extern_namespaces,
            );

            LibraryFile { path, first, scan: scan_program(&arena, library_file, program, &names, settings.version) }
        })
        .collect()
});

/// The prelude with every standard library file, filled in once per test process, and the names it declares.
static FILLED_LIBRARY: LazyLock<(CodebaseMetadata, SymbolReferences, WordSet)> = LazyLock::new(|| {
    let Prelude { mut metadata, mut symbol_references, .. } = PRELUDE.clone();
    for held in LIBRARY_FILES.iter() {
        metadata.extend(held.scan.clone());
    }
    populate_on_prelude(&mut metadata, &mut symbol_references);
    let names = metadata
        .class_likes
        .keys()
        .chain(metadata.constants.keys())
        .copied()
        .chain(metadata.function_likes.keys().filter(|(class, _)| class.is_empty()).map(|(_, name)| *name))
        .collect();

    (metadata, symbol_references, names)
});

/// What names resolve against beyond each file's own, found from the first scan of every file, as `mago compile` finds
/// them: each class-like that wins over a default class-like in its namespace, each member that changes its receiver,
/// and each namespace an `extern` line gives.
fn resolution<'scan>(
    scans: impl Iterator<Item = &'scan CodebaseMetadata> + Clone,
) -> (NamespaceClasses, ChangingMembers, ExternNamespaces) {
    let namespace_classes = NamespaceClasses::new(scans.clone().flat_map(|scan| {
        scan.class_likes.values().map(|class_like| (class_like.original_name, class_like.flags.is_sharp()))
    }));
    let changing_members = ChangingMembers::new(scans.clone().flat_map(|scan| {
        scan.function_likes
            .values()
            .filter(|member| {
                member.flags.is_extension_method()
                    && member.parameters.first().is_some_and(|receiver| receiver.flags.is_by_reference())
            })
            .map(|member| member.original_name)
    }));
    let extern_namespaces = ExternNamespaces::new(extern_namespace_classes(&scans.collect::<Vec<_>>()));

    (namespace_classes, changing_members, extern_namespaces)
}

/// [`checked_file`], which also passes `then` the codebase and the effects the check solved.
fn checked_file_with_effects<R>(
    file: &File,
    library: &[(&str, &str)],
    forms: &InlineForms,
    then: impl FnOnce(&CheckedProgram<'_>, &CodebaseMetadata, &Effects) -> R,
) -> Result<R, Vec<String>> {
    let settings = Settings::default();
    let arena = LocalArena::new();
    // A standard library file checked as `file`, or given in `library`, is not its own library.
    let given: Vec<File> = library
        .iter()
        .filter(|(path, _)| path.as_bytes() != &*file.name)
        .map(|(path, code)| fixture_file(path, code))
        .collect();
    let given: Vec<(&File, &Program)> = given
        .iter()
        .map(|given_file| {
            let program = parse_file(&arena, given_file);
            assert!(
                program.errors.is_empty(),
                "{} parses: {:?}",
                String::from_utf8_lossy(&given_file.name),
                program.errors
            );

            (given_file, program)
        })
        .collect();
    let held: Vec<&LibraryFile> = LIBRARY_FILES
        .iter()
        .filter(|held| held.path.as_bytes() != &*file.name && library.iter().all(|(path, _)| *path != held.path))
        .collect();
    let code = String::from_utf8_lossy(file.contents());
    let program = parse_file_with_dialect(&arena, file, Dialect::Sharp, ParserSettings::default());

    // A class-like's name never depends on how names resolve, so a first scan finds each class-like that wins over a
    // default class-like in its namespace, and each member that changes its receiver, as `mago compile` finds them
    // across the project's files.
    let scanned: Vec<_> = given
        .iter()
        .chain([&(file, program)])
        .map(|(file, program)| {
            let names = NameResolver::new(&arena).resolve(program);
            scan_program(&arena, file, program, &names, settings.version)
        })
        .collect();
    let (namespace_classes, changing_members, extern_namespaces) =
        resolution(held.iter().map(|held| &held.first).chain(&scanned));
    // A case that holds every standard library file starts from the filled copy of them, and fills only its own files.
    let filled = (held.len() == LIBRARY_FILES.len()).then(|| &*FILLED_LIBRARY);
    let (mut metadata, mut symbol_references) = match filled {
        Some((metadata, symbol_references, _)) => (metadata.clone(), symbol_references.clone()),
        None => {
            let Prelude { mut metadata, symbol_references, .. } = PRELUDE.clone();
            for held in held {
                metadata.extend(held.scan.clone());
            }

            (metadata, symbol_references)
        }
    };
    let mut scans = Vec::new();
    for (given_file, given_program) in &given {
        let names = NameResolver::new(&arena).resolve_in(
            given_program,
            &namespace_classes,
            &changing_members,
            &extern_namespaces,
        );
        scans.push(scan_program(&arena, given_file, given_program, &names, settings.version));
    }

    let names =
        NameResolver::new(&arena).resolve_in(program, &namespace_classes, &changing_members, &extern_namespaces);
    let semantic_issues = SemanticsChecker::new(PHPVersion::ENGINE).check(file, program, &names);

    scans.push(scan_program(&arena, file, program, &names, settings.version));
    let dirty: HashSet<SymbolIdentifier> = scans
        .iter()
        .flat_map(|scan| {
            let class_likes = scan.class_likes.keys().chain(scan.constants.keys()).map(|name| (*name, empty_word()));
            let function_likes = scan
                .function_likes
                .keys()
                .map(|&(class, name)| if class.is_empty() { (name, empty_word()) } else { (class, name) });

            class_likes.chain(function_likes).collect::<Vec<_>>()
        })
        .collect();
    for scan in scans {
        metadata.extend(scan);
    }
    match filled {
        Some((_, _, safe)) => {
            let mut safe = safe.clone();
            for (name, member) in &dirty {
                if member.is_empty() {
                    safe.remove(name);
                }
            }
            populate_codebase_targeted(&mut metadata, &mut symbol_references, safe, HashSet::default(), dirty);
        }
        None => populate_on_prelude(&mut metadata, &mut symbol_references),
    }
    let mut result = AnalysisResult::new(symbol_references);
    let artifacts = Analyzer::new(&arena, file, &names, &metadata, &PLUGIN_REGISTRY, settings)
        .analyze_with_artifacts(program, &mut result)
        .expect("the analysis runs");
    let issues: Vec<Issue> = semantic_issues.into_iter().chain(result.issues).collect();
    let parse_errors: Vec<Issue> = program.errors.iter().map(Issue::from).collect();
    let leaks: Vec<String> = parse_errors
        .iter()
        .chain(&issues)
        .filter_map(|issue| {
            let (text, word) = sharp_words::banned_word(issue)?;
            Some(format!("`{}` says {text:?}, which names {word}", issue.code.as_deref().unwrap_or("none")))
        })
        .collect();
    assert!(leaks.is_empty(), "A `.sharp` message speaks PHP#.\n{}", leaks.join("\n"));

    // The library is scanned, not analyzed, so only the file's own bodies have effects.
    let effects = Effects::solve(&metadata, &artifacts.effect_summaries.iter().collect::<Vec<_>>());
    let input = artifacts.into_lowering_input();
    let library_files: Vec<File> = effect_classes::EFFECT_CLASSES
        .iter()
        .filter(|(path, _)| path.as_bytes() != &*file.name && library.iter().all(|(given, _)| given != path))
        .map(|(path, code)| fixture_file(path, code))
        .collect();
    let project = library_files.iter().chain(given.iter().map(|(given, _)| *given)).chain([file]);
    let plain = given.iter().map(|(given, _)| *given).filter(|given| !Dialect::of(given).is_sharp()).collect();
    let tests = runtime_tests(project, |file| Tables::encode(&LocalArena::new(), file).ok(), |_| None, &Given(plain))
        .remove(&file.id)
        .unwrap_or_default();
    match check(file, program, names, &input, &metadata, &effects, forms, &tests, &issues) {
        Ok(checked) => Ok(then(&checked, &metadata, &effects)),
        Err(Refusal::Parse(errors)) => {
            Err(errors.iter().map(|error| diagnostic(&code, Some(error.span()), "parse", &error.to_string())).collect())
        }
        Err(Refusal::Compile(errors)) => {
            Err(errors.iter().map(|issue| diagnostic(&code, issue.primary_span(), "compile", &issue.message)).collect())
        }
    }
}

/// `line:column severity error: message`, with a 1-based line and byte column, or `0:0` without a span. A line ends at
/// `\n`, `\r\n` or a lone `\r`, as the Zend scanner counts lines.
fn diagnostic(code: &str, span: Option<Span>, severity: &str, message: &str) -> String {
    let (line, column) = span.map_or((0, 0), |span| {
        let offset = span.start.offset as usize;
        let before = &code.as_bytes()[..offset];
        let mut line = 1;
        let mut start = 0;
        for (index, &byte) in before.iter().enumerate() {
            if byte == b'\n' || (byte == b'\r' && code.as_bytes().get(index + 1) != Some(&b'\n')) {
                line += 1;
                start = index + 1;
            }
        }

        (line, offset - start + 1)
    });

    format!("{line}:{column} {severity} error: {message}")
}

/// The plain PHP files a case is given, as the plain PHP its PHP# files reach.
struct Given<'files>(Vec<&'files File>);

impl Plain for Given<'_> {
    fn project_files(&self) -> Vec<File> {
        self.0.iter().map(|&file| file.clone()).collect()
    }

    fn class(&self, full: &[u8]) -> Option<File> {
        let short = full.rsplit(|&byte| byte == b'\\').next()?;
        let declared = |file: &&&File| {
            ["class ", "interface ", "trait ", "enum "].iter().any(|kind| {
                let declaration = [kind.as_bytes(), short].concat();

                file.contents().windows(declaration.len()).any(|window| window == declaration)
            })
        };

        self.0.iter().find(declared).map(|&file| file.clone())
    }

    fn functions(&self) -> Vec<File> {
        Vec::new()
    }

    fn holders(&self, _namespace: &[u8]) -> Vec<Vec<u8>> {
        Vec::new()
    }
}

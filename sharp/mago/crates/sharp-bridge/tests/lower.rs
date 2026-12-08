//! Each test lowers a PHP# snippet and compares the node tree with the `zend_ast` that php-src's
//! `zend_language_parser.y` builds for the equivalent PHP, quoted above each test.
//!
//! A tree prints one node per line: its kind without `SHARP_AST_`, its attr in brackets when it is not 0, a ZVAL's
//! value, and a declaration's name and lines. `null` is a null child.

#![allow(clippy::panic, clippy::expect_used, clippy::use_debug)]

use crate::common;

use std::borrow::Cow;
use std::fmt::Write;
use std::path::Path;
use std::thread;

use indoc::formatdoc;
use indoc::indoc;

use mago_database::file::File;
use mago_database::file::FileType;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use mago_sharp_bridge::InlineForms;
use mago_sharp_bridge::Unit;
use mago_sharp_bridge::function_type_fingerprint;
use mago_sharp_bridge::inline_forms;
use mago_sharp_bridge::lower;
use mago_sharp_bridge::sharp_kind;
use mago_sharp_bridge::sharp_node;
use mago_sharp_bridge::sharp_str;
use mago_sharp_bridge::sharp_value;
use mago_sharp_bridge::unit::encode;
use mago_syntax::cst::Call;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;

/// A file the checker accepted and its lowered unit, or the checker's refusal.
struct Lowered(Result<Unit, Vec<String>>);

impl Lowered {
    fn new(code: &str) -> Self {
        Self::with(code, &[])
    }

    /// Lowers `code` as the file at `path`, which decides whether it is the standard library's, beside the library
    /// files a library file reads, as [`common::parsed_by`] gives them.
    fn named(path: &str, code: &str) -> Self {
        Self(common::checked(path, code, &common::parsed_by(path), lower))
    }

    /// Lowers `code`, as the file its type names, beside the `library` files, each a path and its code, which declare
    /// what `code` uses.
    fn with(code: &str, library: &[(&str, &str)]) -> Self {
        Self(common::checked(&common::sharp_files::type_file(code), code, library, lower))
    }

    /// Lowers `code` beside the `library` files and the standard library files `standard`, inlining the forms the
    /// standard library files give.
    fn inlining(code: &str, library: &[(&str, &str)], standard: &[(&str, &str)]) -> Self {
        let declarations: Vec<(&str, &str)> = library.iter().chain(standard).copied().collect();
        let path = common::sharp_files::type_file(code);

        Self(common::checked_inlining(&path, code, &declarations, &common::library_forms(standard), lower))
    }

    fn unit(&self) -> Option<&Unit> {
        self.0.as_ref().ok()
    }

    /// The unit's nodes, none when the checker refused the file.
    fn nodes(&self) -> &[sharp_node] {
        self.unit().map_or(&[], Unit::nodes)
    }

    fn children(&self) -> &[u32] {
        self.unit().map_or(&[], Unit::children)
    }

    fn root(&self) -> u32 {
        self.0.as_ref().unwrap_or_else(|refusal| panic!("the source lowers: {refusal:#?}")).root()
    }

    /// Every refusal, as `line:column severity message`.
    fn diagnostics(&self) -> Vec<String> {
        self.0.as_ref().err().cloned().unwrap_or_default()
    }

    fn tree(&self) -> String {
        self.tree_without(&[])
    }

    /// The tree, leaving out the methods PHP declares as one of `methods`, and the `#fields`, `#json` and `parse` the
    /// bridge gives a struct or a class, which tests of their own show.
    fn tree_without(&self, methods: &[&str]) -> String {
        assert_eq!(self.diagnostics(), Vec::<String>::new(), "the source lowers");
        let mut tree = String::new();
        self.render_into(self.root(), 0, methods, &self.generated(), &mut tree);

        tree
    }

    /// The `#fields`, `#json` and `parse` methods the bridge gives a struct or a class. Each spans the type's name, so
    /// it starts and ends on the line of its class.
    fn generated(&self) -> HashSet<u32> {
        let mut generated = HashSet::new();
        for (index, class) in self.nodes().iter().enumerate() {
            if class.kind != sharp_kind::SHARP_AST_CLASS {
                continue;
            }
            let members = self.child(index as u32, 2);
            if self.nodes().get(members as usize).is_none_or(|members| members.kind != sharp_kind::SHARP_AST_STMT_LIST)
            {
                continue;
            }

            for member in 0..self.nodes()[members as usize].child_count {
                let member = self.child(members, member);
                let method = &self.nodes()[member as usize];
                if method.kind == sharp_kind::SHARP_AST_METHOD
                    && ["#fields", "#json", "parse"].contains(&self.text(method.text).as_str())
                    && (method.line, method.end_line) == (class.line, class.line)
                {
                    generated.insert(member);
                }
            }
        }

        generated
    }

    /// Each node the source writes, with its index, in the order the bridge lowers them: every node but those of the
    /// `#fields`, `#json` and `parse` the bridge gives a struct or a class.
    fn written(&self) -> Vec<(usize, &sharp_node)> {
        let mut left_out = HashSet::new();
        let mut pending: Vec<u32> = self.generated().into_iter().collect();
        while let Some(index) = pending.pop() {
            if let Some(node) = self.nodes().get(index as usize)
                && left_out.insert(index as usize)
            {
                pending.extend((0..node.child_count).map(|child| self.child(index, child)));
            }
        }

        self.nodes().iter().enumerate().filter(|(index, _)| !left_out.contains(index)).collect()
    }

    /// The statements of the method `run`.
    fn body(&self) -> String {
        self.body_of("run")
    }

    /// The statements of the first method the source declares as `name`.
    fn body_of(&self, name: &str) -> String {
        self.render(self.child(self.method_named(name), 2))
    }

    /// The method PHP declares as `name`.
    fn declared(&self, name: &str) -> String {
        self.render(self.method_named(name))
    }

    fn method_named(&self, name: &str) -> u32 {
        assert_eq!(self.diagnostics(), Vec::<String>::new(), "the source lowers");
        let method = self
            .nodes()
            .iter()
            .position(|node| node.kind == sharp_kind::SHARP_AST_METHOD && self.text(node.text) == name)
            .unwrap_or_else(|| panic!("the source declares `{name}`"));

        method as u32
    }

    /// The parameter list of the first method the source declares as `name`.
    fn parameters_of(&self, name: &str) -> String {
        assert_eq!(self.diagnostics(), Vec::<String>::new(), "the source lowers");
        let method = self
            .nodes()
            .iter()
            .position(|node| node.kind == sharp_kind::SHARP_AST_METHOD && self.text(node.text) == name)
            .unwrap_or_else(|| panic!("the source declares `{name}`"));

        self.render(self.child(method as u32, 0))
    }

    fn child(&self, node: u32, index: u32) -> u32 {
        self.children()[(self.nodes()[node as usize].first_child + index) as usize]
    }

    /// `node` and what it holds, leaving out the `parse` the bridge gives a struct or a class below it.
    fn render(&self, node: u32) -> String {
        let mut tree = String::new();
        self.render_into(node, 0, &[], &self.generated(), &mut tree);

        tree
    }

    fn render_into(&self, index: u32, depth: usize, skipped: &[&str], generated: &HashSet<u32>, tree: &mut String) {
        let node = self.nodes().get(index as usize);
        if depth > 0 && generated.contains(&index)
            || node.is_some_and(|node| {
                node.kind == sharp_kind::SHARP_AST_METHOD && skipped.contains(&self.text(node.text).as_str())
            })
        {
            return;
        }
        tree.push_str(&"  ".repeat(depth));
        let Some(node) = node else {
            tree.push_str("null\n");

            return;
        };

        tree.push_str(format!("{:?}", node.kind).trim_start_matches("SHARP_AST_"));
        if node.attr != 0 {
            let _ = write!(tree, " [{}]", node.attr);
        }

        match node.kind {
            sharp_kind::SHARP_AST_ZVAL => {
                let _ = match node.value {
                    sharp_value::SHARP_NULL => write!(tree, " null"),
                    sharp_value::SHARP_FALSE => write!(tree, " false"),
                    sharp_value::SHARP_TRUE => write!(tree, " true"),
                    sharp_value::SHARP_LONG => write!(tree, " {}", node.long_value),
                    sharp_value::SHARP_DOUBLE => write!(tree, " {:?}", node.double_value),
                    sharp_value::SHARP_STRING => write!(tree, " {:?}", self.text(node.text)),
                };
            }
            sharp_kind::SHARP_AST_CLASS
            | sharp_kind::SHARP_AST_METHOD
            | sharp_kind::SHARP_AST_PROPERTY_HOOK
            | sharp_kind::SHARP_AST_CLOSURE
            | sharp_kind::SHARP_AST_ARROW_FUNC => {
                let _ = write!(tree, " {:?} @{}-{}", self.text(node.text), node.line, node.end_line);
            }
            _ => {}
        }

        tree.push('\n');
        for child in 0..node.child_count {
            self.render_into(self.child(index, child), depth + 1, skipped, generated, tree);
        }
    }

    fn text(&self, text: sharp_str) -> String {
        String::from_utf8_lossy(self.unit().expect("the source lowers").text(text)).into_owned()
    }
}

/// Each of `files`, a path and its code, lowered beside the others and the `library` files, as a project of one type
/// per file compiles them.
fn lowered_each(files: &[(&str, &str)], library: &[(&str, &str)]) -> Vec<Lowered> {
    files
        .iter()
        .map(|(path, code)| {
            let others = files.iter().filter(|(other, _)| other != path);
            let declarations: Vec<(&str, &str)> = library.iter().chain(others).copied().collect();

            Lowered(common::checked(path, code, &declarations, lower))
        })
        .collect()
}

/// The lowered file of `files` that declares the class PHP names `name`, and the class's node.
fn class_in<'files>(files: &'files [Lowered], name: &str) -> (&'files Lowered, u32) {
    files
        .iter()
        .find_map(|lowered| {
            let class = lowered
                .nodes()
                .iter()
                .position(|node| node.kind == sharp_kind::SHARP_AST_CLASS && lowered.text(node.text) == name)?;

            Some((lowered, class as u32))
        })
        .unwrap_or_else(|| panic!("a file declares `{name}`"))
}

/// The node at `path` below the members of the class PHP names `name` in `files`, one child index for each level.
fn member_in(files: &[Lowered], name: &str, path: &[u32]) -> String {
    let (lowered, class) = class_in(files, name);
    let node = path.iter().fold(lowered.child(class, 2), |node, &index| lowered.child(node, index));

    lowered.render(node)
}

/// The signature `method` declares `run` with.
const RUN: &str = "int run(int extra)";

/// `Words`, a plain PHP class of PHP's root namespace, which a file of no namespace names with no import.
const WORDS: (&str, &str) = (
    "src/Words.php",
    "<?php final class Words { public static function of(int $number): string { return strval($number); } public static function trim(string $text): string { return trim($text); } public static function upper(string $text): string { return strtoupper($text); } public static function distance(string $from, string $to): int { return levenshtein($from, $to); } }",
);

/// `Sharp\Text` at the standard library's path, with methods each inlining rule takes or leaves.
const TEXT: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp",
    "namespace Sharp;\n\npublic class Text\n{\n    public static string capitalized(string text) => global.ucfirst(text);\n\n    public static string padded(string text, int width = 8) => global.str_pad(global.trim(text), width);\n\n    public static string twice(string text) => global.str_repeat(text, global.strlen(text));\n\n    public static string trimmed(string text)\n    {\n        const trimmed = global.trim(text);\n        return trimmed;\n    }\n\n    public static Text make() => new Text();\n\n    public string label() => \"text\";\n\n    public string wrapped(string format) => global.sprintf(format, this.label());\n\n    public string secret(string text) => this.hidden(text);\n\n    private string hidden(string text) => global.lcfirst(text);\n\n    public static string quiet(string text) => Text.muted(text);\n\n    protected static string muted(string text) => global.lcfirst(text);\n\n    public virtual string echoed(string text) => this.wrapped(text);\n\n    public static string again(string text) => Self.capitalized(text);\n}\n",
);

/// The standard library's `Behavior<T>`, which a property behavior implements.
const BEHAVIOR_LIBRARY: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Behavior.sharp",
    include_str!("../../../../composer/library/Sharp/Behavior.sharp"),
);

/// The standard library's `Dispatcher`, which it marks `DispatchesEmits`, the service every `emit` hands its event to.
const DISPATCHER_LIBRARY: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Dispatcher.sharp",
    include_str!("../../../../composer/library/Sharp/Dispatcher.sharp"),
);

/// `Lib\Loud`, a project file with a method the inlining rule would take in the standard library: a call of a plain
/// PHP function through its namespace, `capitalize`, which `LOUD_HELPERS` declares and `LOUD_EXTERNS` gives `Lib`.
const LOUD: (&str, &str) = (
    "src/Lib/Loud.sharp",
    "namespace Lib;\n\nimport Lib;\n\npublic class Loud\n{\n    public static string capitalized(string text) => Lib.capitalize(text);\n}\n",
);

/// The plain PHP function `LOUD` calls, in PHP's root namespace.
const LOUD_HELPERS: (&str, &str) =
    ("src/Lib/helpers.php", "<?php function capitalize(string $text): string { return ucfirst($text); }");

/// The `extern namespace` line that gives `capitalize` the namespace `Lib`, spec section 23.
const LOUD_EXTERNS: (&str, &str) =
    ("src/Lib/Externs.sharp", "namespace Lib;\n\nextern namespace Lib for capitalize;\n");

/// The statements of `run`, declared with `signature` and holding `statements` in a class that imports `Sharp.Text`
/// and `Lib.Loud`, lowered with the inline forms of `TEXT`.
fn inlined_body(signature: &str, statements: &str) -> String {
    let code = format!(
        "namespace App.Tenant;\n\nimport Lib.Loud;\nimport Sharp.Text;\n\nclass Report\n{{\n    public {signature}\n    {{\n{statements}    }}\n}}\n"
    );

    Lowered::inlining(&code, &[LOUD, LOUD_HELPERS, LOUD_EXTERNS], &[TEXT]).body()
}

/// A standard library class whose `swapped` compares a parameter a call passes with a literal, as
/// `StringMembers.replace` compares `old` with `""`. `paired` compares two parameters, `counted` and `limited` test a
/// default with `is`, and `guarded` compares a local with a literal.
const SWAPS: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Swaps.sharp",
    "namespace Sharp;\n\npublic class Swaps\n{\n    public static string swapped(string text, string old, string replacement) => old == \"\" ? global.strtoupper(text) : global.str_replace(old, replacement, text);\n\n    public static string paired(string text, bool loud = false, bool quiet = false) => loud == quiet ? global.strtoupper(text) : global.strtolower(text);\n\n    public static string counted(string text, int? limit = null) => limit is int ? global.strtoupper(text) : global.strtolower(text);\n\n    public static string limited(string text, int? limit = 3) => limit is int ? global.strtoupper(text) : global.strtolower(text);\n\n    public static string guarded(string text)\n    {\n        const trimmed = global.trim(text);\n        if (trimmed == \"\") {\n            return text;\n        }\n        return trimmed;\n    }\n}\n",
);

/// ```php
/// return \str_replace(' ', '-', $title);
/// return \Sharp\Swaps::swapped($title, '', '-');
/// return \Sharp\Swaps::swapped($title, $separator, '-');
/// ```
///
/// A form that folds a comparison of a parameter the call passes with a literal runs only for a call whose literal
/// decides it as the form did, as `replace(" ", "-")` runs `str_replace` where `old != ""` holds. A call that passes
/// `""`, or a value that is no literal, calls the method.
///
/// A comparison of two parameters decides nothing, nor does one of a local with a literal, and `is int` decides
/// only a `null` default, so `counted` alone folds, for the call that leaves `limit` out.
#[test]
fn a_form_that_fixes_an_argument_inlines_only_a_call_whose_literal_decides_it_so() {
    assert_eq!(form_names(SWAPS), ["Sharp\\Swaps::swapped", "Sharp\\Swaps::counted#1"]);

    let lowered = |argument: &str| {
        let code = format!(
            "namespace App.Tenant;\n\nimport Sharp.Swaps;\n\nclass Report\n{{\n    public string run(string title, string separator) => Swaps.swapped(title, {argument}, \"-\");\n}}\n"
        );

        Lowered::inlining(&code, &[], &[SWAPS]).body()
    };

    let inlined = lowered("\" \"");
    assert!(inlined.contains("ZVAL \"str_replace\"\n"), "{inlined}");
    for kept in ["\"\"", "separator"] {
        let called = lowered(kept);
        assert!(called.contains("ZVAL \"swapped\"\n") && !called.contains("str_replace"), "{called}");
    }

    // The form names the argument it fixes, and its fingerprint counts it, the same on each check.
    let forms = || -> InlineForms {
        common::checked(SWAPS.0, SWAPS.1, &[], inline_forms).expect("the library file is checked").into_iter().collect()
    };
    let (first, second) = (forms(), forms());
    let form = |forms: &InlineForms| {
        forms.iter().find(|(_, member, _)| *member == b"swapped").map(|(_, _, form)| form.clone())
    };
    let swapped = form(&first).expect("swapped has a form");
    let fixed: Vec<(usize, Vec<u8>, bool)> =
        swapped.fixed().iter().map(|fixed| (fixed.slot, fixed.literal.clone(), fixed.equal)).collect();
    assert_eq!(fixed, [(1, b"\"\"".to_vec(), false)]);
    assert_eq!(swapped.fingerprint(), form(&second).expect("swapped has a form").fingerprint());
}

/// A file declaring the method `run` with `body`. Its body starts on line 9.
fn method(body: &str) -> String {
    method_with(RUN, body)
}

/// A file declaring a method with `signature` and `body` in the class `Report`. Its body starts on line 9.
fn method_with(signature: &str, body: &str) -> String {
    method_in("Report", signature, body)
}

/// A file declaring a method with `signature` and `body` in the public class `header`. Its body starts on line 9. It
/// imports `Lib.Calc` when it names `Calc`, and the test declares the class in its library. Spec section 23 refuses an
/// import that names nothing, so a file that names no `Calc` holds a blank line in its place.
fn method_in(header: &str, signature: &str, body: &str) -> String {
    let import =
        if [header, signature, body].iter().any(|part| part.contains("Calc")) { "import Lib.Calc;" } else { "" };

    format!(
        "namespace App.Tenant;\n\n{import}\n\npublic class {header}\n{{\n    public {signature}\n    {{\n{body}    }}\n}}\n"
    )
}

fn body(statements: &str) -> String {
    body_in(RUN, statements, &[])
}

/// The statements of `run`, declared with `signature` and holding `statements`, lowered beside the `library` files.
fn body_in(signature: &str, statements: &str, library: &[(&str, &str)]) -> String {
    Lowered::with(&method_with(signature, statements), library).body()
}

/// The statements of `run`, declared with `signature` and holding `statements`, in `Report : Base`, where `base`
/// declares `App\Tenant\Base` in PHP.
fn child_body(signature: &str, statements: &str, base: &str) -> String {
    Lowered::with(&method_in("Report : Base", signature, statements), &[("src/App/Tenant/Base.php", base)]).body()
}

/// A `match` arm the analysis finds never runs, past an arm every tuple matches or behind a guard that is always false,
/// and the `default` a PHP# `match` needs there, lower with the rest: the analysis types them as it types any arm.
#[test]
fn an_arm_that_never_runs_lowers_as_any_arm() {
    let lowered = body(
        "        const [int, int] pair = [5, 6];\n        const first = match (pair) { [int a, ...List<int> rest] => a + rest.count(), default => -1 };\n        const second = match (extra) { int n when false => -n, default => 0 };\n        return first + match (pair) { [int a, ...List<int> rest] => a, [int a, int b] => -b, default => -extra };\n",
    );

    assert!(
        lowered.contains("        MATCH_ARM\n          null\n          UNARY_MINUS\n            ZVAL 1\n  ASSIGN\n"),
        "{lowered}"
    );
    assert!(
        lowered
            .contains("              ZVAL false\n          UNARY_MINUS\n            VAR\n              ZVAL \"n\"\n"),
        "{lowered}"
    );
    assert!(
        lowered.ends_with("            UNARY_MINUS\n              VAR\n                ZVAL \"b\"\n          MATCH_ARM\n            null\n            UNARY_MINUS\n              VAR\n                ZVAL \"extra\"\n"),
        "{lowered}"
    );
}

/// ```php
/// $base = 2; $base = 3;
/// ```
#[test]
fn a_const_local_reassigned_returns_one_compile_error_and_no_nodes() {
    let lowered = Lowered::new(&method("        const base = 2;\n        base = 3;\n        return base;\n"));

    assert_eq!(lowered.diagnostics(), ["10:9 compile error: Cannot assign to `base`: it is declared with `const`."]);
    assert_eq!(lowered.nodes().len(), 0);
    assert_eq!(lowered.children().len(), 0);
}

#[test]
fn php_syntax_returns_a_parse_error_and_no_nodes() {
    let lowered = Lowered::new(&method("        return this->run(1);\n"));

    assert_eq!(lowered.diagnostics(), ["9:20 parse error: Unexpected `->`"]);
    assert_eq!(lowered.nodes().len(), 0);
}

/// An interface property stated `{ get; init; }` runs as PHP's `{ get; }`, since PHP gives the `set` hook of an
/// interface only a public `set`, and the analyzer checks that each class gives `init`.
#[test]
fn an_interface_property_stated_with_init_runs_as_get_only() {
    let files = lowered_each(
        &[("src/App/Sized.sharp", "namespace App;\n\ninterface Sized\n{\n    int max { get; init; }\n}\n")],
        &[],
    );

    assert_eq!(
        member_in(&files, "Sized", &[0, 1, 0, 3]),
        "STMT_LIST\n  PROPERTY_HOOK \"get\" @5-5\n    null\n    null\n    null\n    null\n    null\n"
    );
}

/// Spec section 2: each of the 43 PHP keywords PHP# doesn't use is a plain name, and so is a word that means something
/// only inside its own PHP# construct, as C#'s contextual keywords are. Each names a property, a local and a
/// parameter, and each reads as the variable or property of its name.
///
/// ```php
/// $list = $extra + $this->list; return $list;
/// ```
#[test]
fn a_word_php_sharp_does_not_reserve_names_a_property_a_local_and_a_parameter() {
    let words = [
        "fn",
        "or",
        "and",
        "die",
        "use",
        "var",
        "xor",
        "echo",
        "eval",
        "from",
        "goto",
        "list",
        "array",
        "clone",
        "empty",
        "endif",
        "isset",
        "print",
        "trait",
        "unset",
        "elseif",
        "endfor",
        "global",
        "parent",
        "switch",
        "declare",
        "default",
        "extends",
        "foreach",
        "include",
        "require",
        "callable",
        "endwhile",
        "function",
        "endswitch",
        "insteadof",
        "enddeclare",
        "endforeach",
        "implements",
        "instanceof",
        "include_once",
        "require_once",
        "__halt_compiler",
        "get",
        "set",
        "init",
        "field",
        "value",
        "of",
        "via",
        "uses",
        "not",
    ];

    for word in words {
        let lowered = Lowered::new(&format!(
            "namespace App.Tenant;\n\npublic class Report\n{{\n    private int {word} = 1;\n\n    public int run(int extra)\n    {{\n        const {word} = extra + this.{word};\n        return {word};\n    }}\n\n    public int read(int {word}) => {word};\n}}\n"
        ));

        assert_eq!(
            lowered.body(),
            format!(
                "STMT_LIST\n  ASSIGN\n    VAR\n      ZVAL \"{word}\"\n    BINARY_OP [1]\n      VAR\n        ZVAL \"extra\"\n      PROP\n        VAR\n          ZVAL \"this\"\n        ZVAL \"{word}\"\n  RETURN\n    VAR\n      ZVAL \"{word}\"\n"
            ),
            "{word}"
        );
        assert_eq!(
            lowered.declared("read"),
            format!(
                "METHOD [1] \"read\" @13-13\n  PARAM_LIST\n    PARAM\n      ZVAL [1] \"int\"\n      ZVAL \"{word}\"\n      null\n      null\n      null\n      null\n  null\n  STMT_LIST\n    RETURN\n      VAR\n        ZVAL \"{word}\"\n  SHARP_TYPE_ARGS\n    ZVAL [1] \"int\"\n    ZVAL \"Function<int(int)>\"\n  null\n"
            ),
            "{word}"
        );
    }
}

/// Any word names a method, a property or a field, a keyword PHP# uses included, as in TypeScript and PHP: a member's
/// name is written only where it is declared and after `.`, so it never reads as the keyword. A PHP# class can then
/// override a plain PHP method named `is` or `lazy`, as Eloquent's `Model::is` and `Collection::lazy` are.
///
/// ```php
/// return $this->is($this) ? $this->lazy()->match() : $this->default;
/// ```
#[test]
fn any_word_names_a_member() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private int return = 2;\n\n    public int default { get; } = 3;\n\n    public bool is(Report other) => other.default == this.default;\n\n    public int match() => this.return;\n\n    public Report lazy() => this;\n\n    public int run(int extra)\n    {\n        return this.is(this) ? this.lazy().match() : this.default;\n    }\n}\n",
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert_eq!(
        lowered.body(),
        "STMT_LIST\n  RETURN\n    CONDITIONAL\n      METHOD_CALL\n        VAR\n          ZVAL \"this\"\n        ZVAL \"is\"\n        ARG_LIST\n          VAR\n            ZVAL \"this\"\n      METHOD_CALL\n        METHOD_CALL\n          VAR\n            ZVAL \"this\"\n          ZVAL \"lazy\"\n          ARG_LIST\n        ZVAL \"match\"\n        ARG_LIST\n      PROP\n        VAR\n          ZVAL \"this\"\n        ZVAL \"default\"\n"
    );
}

/// A PHP keyword PHP# doesn't use names a class, and so does a capitalized PHP# keyword, since PHP#'s keywords are
/// lowercase. Code reads each one as a type and creates it. PHP reaches the class by its full name, as the engine
/// takes any class name but the reserved type names.
///
/// ```php
/// $print = new \App\Shop\Print(); $refund = new \App\Shop\Return(); return $print->n() + $refund->n();
/// ```
#[test]
fn a_php_keyword_or_a_capitalized_php_sharp_keyword_names_a_class() {
    let print = ("src/Shop/Print.sharp", "namespace App.Shop;\n\npublic class Print\n{\n    public int n() => 1;\n}\n");
    let r#return =
        ("src/Shop/Return.sharp", "namespace App.Shop;\n\npublic class Return\n{\n    public int n() => 2;\n}\n");
    let lowered = Lowered::with(
        "namespace App.Shop;\n\npublic class Match\n{\n    public int run(int extra)\n    {\n        Print print = new Print();\n        Return refund = new Return();\n        return print.n() + refund.n();\n    }\n}\n",
        &[print, r#return],
    );

    assert_eq!(
        lowered.body(),
        "STMT_LIST\n  ASSIGN\n    VAR\n      ZVAL \"print\"\n    NEW\n      ZVAL \"App\\\\Shop\\\\Print\"\n      ARG_LIST\n  ASSIGN\n    VAR\n      ZVAL \"refund\"\n    NEW\n      ZVAL \"App\\\\Shop\\\\Return\"\n      ARG_LIST\n  RETURN\n    BINARY_OP [1]\n      METHOD_CALL\n        VAR\n          ZVAL \"print\"\n        ZVAL \"n\"\n        ARG_LIST\n      METHOD_CALL\n        VAR\n          ZVAL \"refund\"\n        ZVAL \"n\"\n        ARG_LIST\n"
    );
}

/// Only a file declares a type, so in a class body a class named after a type's keyword or a modifier is a member's
/// type, as `Struct`, `Class` and `Lazy` are here, and an operator's return type keeps its name.
#[test]
fn a_class_named_after_a_type_keyword_or_a_modifier_types_a_member() {
    let r#struct =
        ("src/Shop/Struct.sharp", "namespace App.Shop;\n\npublic class Struct\n{\n    public Struct() { }\n}\n");
    let class = ("src/Shop/Class.sharp", "namespace App.Shop;\n\npublic class Class\n{\n    public Class() { }\n}\n");
    let lazy = (
        "src/Shop/Lazy.sharp",
        "namespace App.Shop;\n\npublic class Lazy\n{\n    public Lazy() { }\n\n    public static Lazy operator +(Lazy a, Lazy b) { return a; }\n}\n",
    );
    let lowered = Lowered::with(
        "namespace App.Shop;\n\npublic class Report\n{\n    public Struct shape { get; set; }\n    public Class kind { get; set; }\n\n    public Report()\n    {\n        this.shape = new Struct();\n        this.kind = new Class();\n    }\n\n    public Lazy sum(Lazy a, Lazy b) => a + b;\n}\n",
        &[r#struct, class, lazy],
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert!(
        lowered.tree().contains("ZVAL \"shape\"") && lowered.tree().contains("ZVAL \"kind\""),
        "{}",
        lowered.tree()
    );
}

/// Each keyword an error on a keyword, `true`, `false` or `null` written in another case names compiles once written
/// in lowercase, in every place the error fires: a statement on two lines and two keywords on one line included.
#[test]
fn the_lowercase_keyword_a_keyword_in_another_case_names_compiles() {
    let lowered = Lowered::new(
        "class Report\n{\n    public static int count() { return 1; }\n\n    public int run(bool flag, List<int> items)\n    {\n        const base = 2;\n        let total = 1;\n        if (flag) { }\n        const c = new\n            Report();\n        new Report();\n        let on = true;\n        let off = false;\n        int? none = null;\n        if (flag) { return 5; }\n        try { total = 3; } catch (Exception e) { total = 4; } finally { }\n        if (flag) { total = 5; } else if (items.count() == 0) { total = 6; } else { total = 7; }\n        do { total = 8; } while (off);\n        for (const item of items) { if (flag) { break; } continue; }\n        return flag ? base : total;\n    }\n}\n",
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
}

/// The PHP# form each refusal of `isset`, `empty`, `unset`, `array` and `list` quotes compiles.
#[test]
fn the_php_sharp_form_a_refused_php_construct_names_compiles() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public bool run(int? value, List<int> items, List<int> pair, Map<string, int> map, string key)\n    {\n        const listed = [1, 2];\n        const first = pair[0];\n        let kept = map;\n        kept.remove(key);\n        return value != null && items.count() == 0 && listed.count() == first && !kept.has(key);\n    }\n}\n",
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
}

/// The lowering takes only a checked program, so an enum the slice refuses lowers no node of the enum.
#[test]
fn an_enum_the_slice_refuses_returns_its_error_and_no_nodes() {
    let lowered = Lowered::new("enum Status\n{\n    case Active;\n\n    public Status() {}\n}\n");

    assert_eq!(
        lowered.diagnostics(),
        ["5:12 compile error: An enum has no constructor: its cases are its only values."]
    );
    assert_eq!(lowered.nodes().len(), 0);
}

#[test]
fn a_method_without_a_body_returns_the_checker_error() {
    let lowered = Lowered::new("class Report\n{\n    public int run();\n}\n");

    assert_eq!(
        lowered.diagnostics(),
        [
            "3:21 compile error: Non-Abstract method `Report.run` must have a concrete body.",
            "1:7 compile error: Class `Report` does not implement the abstract method `run`."
        ]
    );
}

/// Each body nests one chain 100,000 levels deep: a sum, a call chain, a null-safe call chain, a `??` chain and a
/// `??=` chain. With the namespace, the class and the `return`, that is far past the 512 levels the parser allows.
/// The parser builds a sum or a call chain in a loop and finds it too deep at its innermost term, the first one
/// written. It builds `??` and `??=` by recursing to the right and stops at the term 510 levels into the chain.
#[test]
fn a_file_nested_100_000_levels_deep_returns_the_depth_error_and_no_nodes() {
    let bodies = [
        (format!("        return {};\n", vec!["extra"; 100_000].join(" + ")), 16),
        (format!("        return this{};\n", ".total()".repeat(100_000)), 16),
        (format!("        return this{};\n", "?.total()".repeat(100_000)), 16),
        (format!("        return {};\n", vec!["extra"; 100_000].join(" ?? ")), 16 + 509 * "extra ?? ".len()),
        (format!("        return {};\n", vec!["extra"; 100_000].join(" ??= ")), 16 + 509 * "extra ??= ".len()),
    ];

    for (body, column) in bodies {
        let lowered = Lowered::new(&method(&body));

        assert_eq!(
            lowered.diagnostics(),
            [format!("9:{column} parse error: PHP# nests statements, expressions and types at most 512 levels deep.")]
        );
        assert_eq!(lowered.nodes().len(), 0);
    }
}

/// A union nests its types to the right, and each type is a level, so a 100,000-member return type is too deep at
/// its member 509: the namespace, the class and 509 unions are around it.
#[test]
fn a_union_of_100_000_types_returns_the_depth_error_and_no_nodes() {
    let union = (0..100_000).map(|index| format!("A{index}")).collect::<Vec<_>>().join("|");
    let lowered = Lowered::new(&format!(
        "namespace App.Tenant;\n\nclass Report\n{{\n    public {union} run()\n    {{\n        return null;\n    }}\n}}\n"
    ));
    let column = "    public ".len() + union.find("A509|").expect("the union has member 509") + 1;

    assert_eq!(
        lowered.diagnostics(),
        [format!("5:{column} parse error: PHP# nests statements, expressions and types at most 512 levels deep.")]
    );
    assert_eq!(lowered.nodes().len(), 0);
}

/// A 509-term sum or `??` chain in a method nests its innermost term 512 levels deep, the most the checker allows, and
/// so do `this` with a chain of 508 calls, null-safe after the first, and a 510-term sum as a field's initial value. Each is checked on a thread
/// with the 8 MiB stack `mago` gives its smallest worker, then lowers from a stack far smaller than the recursion needs,
/// which proves `ensure_sufficient_stack` guards every recursive path of `lower` whatever stack its caller starts on.
#[test]
fn the_deepest_file_the_checker_accepts_lowers_from_a_small_stack() {
    let codes = [
        method(&format!("        return {};\n", vec!["extra"; 509].join(" + "))),
        method_with("int run(int? extra)", &format!("        return {} ?? 0;\n", vec!["extra"; 508].join(" ?? "))),
        method_in(
            "Report : Base",
            RUN,
            &format!("        this.total(extra){};\n        return extra;\n", "?.total(extra)".repeat(507)),
        ),
        format!(
            "namespace App.Tenant;\n\nclass Report\n{{\n    private int total = {};\n}}\n",
            vec!["1"; 510].join(" + ")
        ),
    ];
    let base = (
        "src/App/Tenant/Base.php",
        "<?php namespace App\\Tenant; class Base { public function total(int $amount): ?static { return $this; } }",
    );

    for code in codes {
        let node_count = thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                common::checked("src/Report.sharp", &code, &[base], |checked| {
                    stacker::grow(128 * 1024, || lower(checked).nodes().len())
                })
            })
            .expect("the thread starts")
            .join()
            .expect("the check and the lowering finish");

        assert!(node_count.as_ref().is_ok_and(|&count| count > 509 * 2), "{node_count:?} nodes");
    }
}

/// The Zend scanner ends a line at `\n`, `\r\n` and a lone `\r`, and stops on the line after the last line ending.
#[test]
fn the_root_end_line_is_the_last_line_the_zend_scanner_counts() {
    let end_lines: Vec<u32> = [
        "class Report {}",
        "class Report {}\n",
        "class Report {}\r\n",
        "class Report {}\r",
        "class Report\r\n{\r}\n\n",
    ]
    .iter()
    .map(|code| {
        let lowered = Lowered::new(code);
        assert_eq!(lowered.diagnostics(), Vec::<String>::new());

        lowered.nodes()[lowered.root() as usize].end_line
    })
    .collect();

    assert_eq!(end_lines, [1, 2, 2, 2, 5]);
}

/// Node lines, declaration lines and diagnostic lines count a lone `\r` as a line ending too.
#[test]
fn every_line_is_the_line_the_zend_scanner_counts() {
    let class = Lowered::new("class Report\r\n{\r}\n\n");
    let root = &class.nodes()[class.root() as usize];
    let declaration = &class.nodes()[class.child(class.root(), 1) as usize];
    assert_eq!((declaration.line, declaration.end_line, root.end_line), (1, 3, 5));

    let method = Lowered::new("class Report\r{\r    public int run()\r    {\r        return 1;\r    }\r}\r");
    let lines: Vec<(String, u32, u32)> = method
        .written()
        .into_iter()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_METHOD || node.kind == sharp_kind::SHARP_AST_RETURN)
        .map(|(_, node)| (format!("{:?}", node.kind), node.line, node.end_line))
        .collect();
    assert_eq!(lines, [("SHARP_AST_RETURN".to_owned(), 5, 0), ("SHARP_AST_METHOD".to_owned(), 3, 6)]);

    let refused = Lowered::new("class Report\r{\r    public void run() { echo 1; }\r}\r");
    assert_eq!(refused.diagnostics(), ["3:25 compile error: Unexpected `echo`"]);
}

/// An `extern` declaration only tells the checker what plain PHP does, so the engine gets the same tree without it.
#[test]
fn a_file_with_extern_declarations_lowers_to_the_nodes_it_lowers_to_without_them() {
    let library = [(
        "vendor/acme/Mailer.php",
        "<?php\n\nnamespace Acme;\n\nclass Mailer\n{\n}\n\nclass Failed\n{\n}\n\nfunction send(): void\n{\n}\n",
    )];
    let with = Lowered::with(
        "namespace App.Tenant;\n\nimport Acme;\nimport Acme.Failed;\nimport Acme.Mailer;\n\nextern Mailer uses Mail, Http;\nextern Acme.send uses none;\nextern event Failed uses none;\n\nclass Report\n{\n}\n",
        &library,
    );
    let without = Lowered::with(
        "namespace App.Tenant;\n\nimport Acme;\nimport Acme.Failed;\nimport Acme.Mailer;\n\n\n\n\n\nclass Report\n{\n}\n",
        &library,
    );

    assert_eq!(with.tree(), without.tree());
}

/// `effect` tells the checker which effect a class's objects carry, spec section 29, so the engine gets the plain
/// abstract class, which the real implementation and a test fake extend. Only the function type of each method lists
/// the effect, as `is` tests a closure of it.
#[test]
fn an_effect_class_lowers_to_the_nodes_of_the_plain_class() {
    let effect = Lowered::new(
        "namespace App.Billing;\n\npublic effect abstract class Payments\n{\n    public int charge(int cents) => cents;\n}\n",
    );
    let plain = Lowered::new(
        "namespace App.Billing;\n\npublic abstract class Payments\n{\n    public int charge(int cents) => cents;\n}\n",
    );

    assert_eq!(
        effect.tree(),
        plain.tree().replace("\"Function<int(int)>\"", "\"Function<int(int) uses App.Billing.Payments>\"")
    );
}

/// A law, spec section 28, is checked and never runs, so the engine gets the same tree without it, whether the
/// checker proves it alone or its `when` condition and body prove it. A module of laws alone binds no service, so its
/// `Module.sharp` lowers to its namespace alone.
#[test]
fn a_class_an_enum_or_a_module_with_a_law_lowers_to_the_nodes_it_lowers_to_without_it() {
    for (path, with, without) in [
        (
            "src/Money.sharp",
            "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }) { }\n\n    law amountIsItself(Money a) => a.amount == a.amount;\n}\n",
            "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }) { }\n\n\n}\n",
        ),
        (
            "src/Money.sharp",
            "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }) { }\n    public int times(int n) => n <= 0 ? 0 : this.amount + this.times(n - 1);\n\n    law timesStays(Money m, int n) when n >= 0 => m.times(n) == m.times(n)\n    {\n        if (n <= 0) {\n            return;\n        }\n        Money.timesStays(m, n - 1);\n    }\n}\n",
            "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }) { }\n    public int times(int n) => n <= 0 ? 0 : this.amount + this.times(n - 1);\n\n\n\n\n\n\n\n\n}\n",
        ),
        (
            "src/Status.sharp",
            "namespace App.Shared;\n\npublic enum Status\n{\n    case Open;\n\n    law openIsOpen(Status s) => Status.Open == Status.Open;\n}\n",
            "namespace App.Shared;\n\npublic enum Status\n{\n    case Open;\n\n\n}\n",
        ),
        (
            "app/Shared/Module.sharp",
            "namespace App.Shared;\n\nmodule\n{\n    law sameAmount(int a) => a == a;\n}\n",
            "namespace App.Shared;\n",
        ),
    ] {
        let with = Lowered::named(path, with);
        let without = Lowered::named(path, without);

        assert!(with.0.is_ok(), "{path}: {:?}", with.0.err());
        assert_eq!(with.tree(), without.tree(), "{path}");
    }
}

/// Spec section 32: every base module's table names its own namespace, the standard library's too, whose bindings, as
/// `Environment`'s, every class's lookup reaches after those of the class's own namespaces. Each row is a module file,
/// its code and the namespace its table names.
#[test]
fn the_standard_library_module_names_its_own_namespace_as_any_module_does() {
    let binding = "import Sharp.System.Environment;\nimport Sharp.System.SystemEnvironment;\n\nmodule\n{\n    singleton Environment = SystemEnvironment;\n}\n";
    for (path, namespace, expected) in [
        ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Module.sharp", "Sharp", "ZVAL \"sharp\"\n"),
        ("app/Module.sharp", "App", "ZVAL \"app\"\n"),
    ] {
        let code = format!("namespace {namespace};\n\n{binding}");
        let lowered = Lowered(common::checked(path, &code, &[], lower));
        // `return [[namespace, service, class, lifetime, value]];`, the statement of the module class's `bindings()`.
        let table = lowered.child(lowered.child(lowered.method_named("bindings"), 2), 0);
        let entry = lowered.child(lowered.child(lowered.child(table, 0), 0), 0);

        assert_eq!(lowered.render(lowered.child(lowered.child(entry, 0), 0)), expected, "{path}");
    }
}

/// Spec section 32: a test file's module applies while a test of the class the file declares runs, so the file hands
/// its bindings to the container for its class, as
/// `\Sharp\Internal\testModule('App\Shop\CheckoutTest', \App\Shop\Module«CheckoutTest»::bindings())`, and
/// returns nothing. A file declares one type, spec section 27, so a second class beside the module is refused, and a
/// file whose type is no test class, as an interface, holds no test, so its module is refused and the file calls
/// nothing.
#[test]
fn a_test_module_hands_its_bindings_to_the_container_for_the_class_its_file_declares() {
    let library = [
        ("app/Mail/Mailer.sharp", "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n"),
        ("app/Mail/FakeMailer.sharp", "namespace App.Mail;\n\npublic class FakeMailer : Mailer\n{\n}\n"),
        ("app/Mail/SmtpMailer.sharp", "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n"),
        (
            "app/Shop/Module.sharp",
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{\n    singleton Mailer = SmtpMailer;\n}\n",
        ),
        (
            "vendor/phpunit/phpunit/src/Framework/TestCase.php",
            "<?php namespace PHPUnit\\Framework; abstract class TestCase {}",
        ),
    ];
    let file = |types: &str| {
        format!(
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.FakeMailer;\nimport PHPUnit.Framework.TestCase;\n\nmodule : App.Shop\n{{\n    singleton Mailer = FakeMailer;\n}}\n\n{types}"
        )
    };

    let two = Lowered(common::checked(
        "tests/Shop/CheckoutTest.sharp",
        &file("public class CheckoutTest : TestCase\n{\n}\n\npublic class RefundTest : TestCase\n{\n}\n"),
        &library,
        lower,
    ));
    assert_eq!(
        two.diagnostics(),
        ["16:14 compile error: A `.sharp` file declares one type: move `RefundTest` to `RefundTest.sharp`."]
    );

    // Each call of `\Sharp\Internal\testModule` the file makes.
    let calls = |lowered: &Lowered| -> Vec<u32> {
        (0..lowered.nodes().len() as u32)
            .filter(|&node| {
                lowered.nodes()[node as usize].kind == sharp_kind::SHARP_AST_CALL
                    && lowered.render(lowered.child(node, 0)) == "ZVAL \"Sharp\\\\Internal\\\\testModule\"\n"
            })
            .collect()
    };
    let interface =
        Lowered(common::checked("tests/Shop/Step.sharp", &file("public interface Step\n{\n}\n"), &library, lower));
    assert_eq!(
        interface.diagnostics(),
        ["7:1 compile error: `tests/Shop/Step.sharp` holds no test, so its test module would never run."]
    );
    assert_eq!(calls(&interface), Vec::<u32>::new());

    let lowered = Lowered(common::checked(
        "tests/Shop/CheckoutTest.sharp",
        &file("public class CheckoutTest : TestCase\n{\n}\n"),
        &library,
        lower,
    ));
    let calls = calls(&lowered);

    assert_eq!(calls.len(), 1);
    assert_eq!(lowered.render(lowered.child(lowered.child(calls[0], 1), 0)), "ZVAL \"App\\\\Shop\\\\CheckoutTest\"\n");
    let root = lowered.root();
    let statements = 0..lowered.nodes()[root as usize].child_count;
    assert!(
        statements
            .map(|index| lowered.child(root, index))
            .all(|statement| lowered.nodes()[statement as usize].kind != sharp_kind::SHARP_AST_RETURN),
        "the file returns no binding table"
    );
}

/// Spec section 32: PHPUnit runs the methods `Before` and `After` mark in its own process and in a child one, so
/// each class of a test file starts its tests with the file's module before every other `Before` method and `setUp`, then
/// fills the test object's services from it, and ends them after every other `After` method and `tearDown`, by
/// priority. A test module with no bindings still
/// applies, so its tests run without the environment modules. A class of any other file gets neither method.
#[test]
fn a_test_files_class_starts_each_test_with_the_test_module_and_ends_it_after() {
    let library = [
        ("app/Mail/Mailer.sharp", "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n"),
        ("app/Mail/FakeMailer.sharp", "namespace App.Mail;\n\npublic class FakeMailer : Mailer\n{\n}\n"),
        (
            "vendor/phpunit/phpunit/src/Framework/TestCase.php",
            "<?php namespace PHPUnit\\Framework; abstract class TestCase {}",
        ),
    ];
    let file = |members: &str| {
        format!(
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.FakeMailer;\nimport PHPUnit.Framework.TestCase;\n\nmodule : App.Shop\n{{\n{members}}}\n\npublic class CheckoutTest : TestCase\n{{\n}}\n"
        )
    };
    let hook = |name: &str, function: &str, argument: &str, then: &str, attribute: &str, priority: i64| {
        format!(
            "METHOD [1] {name:?} @{{line}}-{{end}}\n  PARAM_LIST\n  null\n  STMT_LIST\n    CALL\n      ZVAL {function:?}\n      ARG_LIST\n{argument}{then}  ZVAL [1] \"void\"\n  ATTRIBUTE_LIST\n    ATTRIBUTE_GROUP\n      ATTRIBUTE\n        ZVAL {attribute:?}\n        ARG_LIST\n          ZVAL {priority}\n"
        )
    };
    let start = hook(
        "__sharpStartTest",
        "Sharp\\Internal\\startTest",
        "        CLASS_NAME\n          ZVAL [1] \"static\"\n",
        "    CALL\n      ZVAL \"Sharp\\\\Internal\\\\fillTest\"\n      ARG_LIST\n        VAR\n          ZVAL \"this\"\n",
        "PHPUnit\\Framework\\Attributes\\Before",
        i64::MAX,
    );
    let end =
        hook("__sharpEndTest", "Sharp\\Internal\\endTest", "", "", "PHPUnit\\Framework\\Attributes\\After", i64::MIN);

    for (members, line, table) in
        [("    singleton Mailer = FakeMailer;\n", 12, "ARRAY [3]\n  ARRAY_ELEM\n"), ("", 11, "ARRAY [3]\n")]
    {
        let lowered = Lowered(common::checked("tests/Shop/CheckoutTest.sharp", &file(members), &library, lower));
        let at = |hook: &str| hook.replace("{line}", &line.to_string()).replace("{end}", &(line + 2).to_string());

        assert_eq!(lowered.declared("__sharpStartTest"), at(&start), "{members:?}");
        assert_eq!(lowered.declared("__sharpEndTest"), at(&end), "{members:?}");
        let returned = lowered.child(lowered.child(lowered.method_named("bindings"), 2), 0);
        let bindings = lowered.render(lowered.child(returned, 0));
        assert!(bindings.starts_with(table), "{members:?}: {bindings}");
    }

    let base = Lowered(common::checked(
        "app/Shop/Checkout.sharp",
        "namespace App.Shop;\n\npublic class Checkout\n{\n}\n",
        &library,
        lower,
    ));
    let methods: Vec<String> = base
        .nodes()
        .iter()
        .filter(|node| node.kind == sharp_kind::SHARP_AST_METHOD)
        .map(|node| base.text(node.text))
        .collect();
    assert!(!methods.iter().any(|method| method == "__sharpStartTest" || method == "__sharpEndTest"), "{methods:?}");
}

/// Spec section 32: PHPUnit creates a test class with each test's name, and an extension with no argument, so the main
/// constructor of each runs as `__sharpServices`, which the container calls with its services, and its PHP constructor
/// is PHPUnit's: a test class's takes the name and passes it to `TestCase`, and an extension's fills its services.
#[test]
fn a_test_class_and_a_phpunit_extension_run_their_constructor_as_their_services() {
    let library = [
        ("app/Mail/Mailer.sharp", "namespace App.Mail;\n\npublic class Mailer\n{\n}\n"),
        (
            "app/Module.sharp",
            "namespace App;\n\nimport App.Mail.Mailer;\n\nmodule\n{\n    transient Mailer = Mailer;\n}\n",
        ),
        (
            "vendor/phpunit/phpunit/src/Framework/TestCase.php",
            "<?php namespace PHPUnit\\Framework; abstract class TestCase { public function __construct(string $name) {} }",
        ),
        (
            "vendor/phpunit/phpunit/src/Runner/Extension/Extension.php",
            "<?php namespace PHPUnit\\Runner\\Extension; interface Extension { public function bootstrap(): void; }",
        ),
    ];
    let test = Lowered(common::checked(
        "tests/Shop/CheckoutTest.sharp",
        "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport PHPUnit.Framework.TestCase;\n\npublic class CheckoutTest : TestCase\n{\n    public CheckoutTest(private Mailer mailer) { }\n}\n",
        &library,
        lower,
    ));
    let extension = Lowered(common::checked(
        "tests/Support/Reporter.sharp",
        "namespace App.Support;\n\nimport App.Mail.Mailer;\nimport PHPUnit.Runner.Extension.Extension;\n\npublic class Reporter : Extension\n{\n    public Reporter(private Mailer mailer) { }\n\n    public void bootstrap() { }\n}\n",
        &library,
        lower,
    ));

    let services = "METHOD [1] \"__sharpServices\" @8-8\n  PARAM_LIST\n    PARAM\n      ZVAL \"App\\\\Mail\\\\Mailer\"\n      ZVAL \"mailer\"\n      null\n      null\n      null\n      null\n  null\n  STMT_LIST\n    ASSIGN\n      PROP\n        VAR\n          ZVAL \"this\"\n        ZVAL \"mailer\"\n      VAR\n        ZVAL \"mailer\"\n  null\n  null\n";
    assert_eq!(
        test.declared("__construct"),
        "METHOD [1] \"__construct\" @8-8\n  PARAM_LIST\n    PARAM\n      ZVAL [1] \"string\"\n      ZVAL \"name\"\n      null\n      null\n      null\n      null\n  null\n  STMT_LIST\n    STATIC_CALL\n      ZVAL [1] \"parent\"\n      ZVAL \"__construct\"\n      ARG_LIST\n        VAR\n          ZVAL \"name\"\n  null\n  null\n"
    );
    assert_eq!(test.declared("__sharpServices"), services);
    assert_eq!(
        extension.declared("__construct"),
        "METHOD [1] \"__construct\" @8-8\n  PARAM_LIST\n  null\n  STMT_LIST\n    CALL\n      ZVAL \"Sharp\\\\Internal\\\\fillExtension\"\n      ARG_LIST\n        VAR\n          ZVAL \"this\"\n  null\n  null\n"
    );
    assert_eq!(extension.declared("__sharpServices"), services);
}

/// Spec section 32: the container fills a class's main constructor, and reads each parameter's service from its PHP
/// type. A `List` runs as `array`, so a constructor's collection of objects names its service in an attribute, and no
/// other parameter does: a collection of values is no service. Each row is a parameter and the attributes the PHP of
/// the constructor gives it. A method's parameter never has one.
#[test]
fn a_constructor_parameter_whose_php_type_drops_its_service_names_the_service() {
    let library = [("app/Pricing/TaxRule.sharp", "namespace App.Pricing;\n\npublic class TaxRule\n{\n}\n")];
    let service = |id: &str| {
        format!(
            "ATTRIBUTE_LIST\n  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Sharp\\\\Internal\\\\Service\"\n      ARG_LIST\n        ZVAL {id:?}\n"
        )
    };

    for (parameter, constructor) in [
        ("List<TaxRule> rules", service("list<App\\Pricing\\TaxRule>")),
        ("Map<string, TaxRule> rules", service("array<string, App\\Pricing\\TaxRule>")),
        ("List<string> names", "null\n".to_owned()),
        ("TaxRule rule", "null\n".to_owned()),
        ("int count", "null\n".to_owned()),
    ] {
        let code = format!(
            "namespace App.Shop;\n\nimport App.Pricing.TaxRule;\n\npublic class Cart\n{{\n    public Cart({parameter}) {{ }}\n\n    public void price({parameter}) {{ }}\n}}\n"
        );
        let lowered = Lowered::with(&code, &library);
        let attributes = |method: u32| lowered.render(lowered.child(lowered.child(lowered.child(method, 0), 0), 3));

        assert_eq!(attributes(lowered.method_named("__construct")), constructor, "{parameter}");
        assert_eq!(attributes(lowered.method_named("price")), "null\n", "{parameter}");
    }
}

/// ```php
/// <?php
/// declare(strict_types=1);
/// namespace App\Tenant;
/// use Sharp\Text\Regex as Rx;
/// class Report
/// {
///     public function run(string $text): bool
///     {
///         return Rx::parse("/a/")->matches($text);
///     }
/// }
/// ```
///
/// php-src parses the `use` into `USE [ZEND_SYMBOL_CLASS]` holding `USE_ELEM`, `ZVAL "Sharp\Text\Regex"` and
/// `ZVAL "Rx"`, and compiles `Rx` to the class it names. The `use` is not lowered: the call names
/// `Sharp\Text\Regex` in full, as `Regex.parse(…)` under a plain import does.
#[test]
fn a_call_through_a_renamed_import_lowers_to_the_call_through_the_plain_import() {
    let library = [(
        "src/Sharp/Text/Regex.php",
        "<?php namespace Sharp\\Text; final class Regex { public static function parse(string $pattern): self { return new self(); } public function matches(string $text): bool { return true; } }",
    )];
    let renamed = Lowered::with(
        "namespace App.Tenant;\n\nimport Sharp.Text.Regex as Rx;\n\nclass Report\n{\n    public bool run(string text)\n    {\n        return Rx.parse(\"/a/\").matches(text);\n    }\n}\n",
        &library,
    );
    let plain = Lowered::with(
        "namespace App.Tenant;\n\nimport Sharp.Text.Regex;\n\nclass Report\n{\n    public bool run(string text)\n    {\n        return Regex.parse(\"/a/\").matches(text);\n    }\n}\n",
        &library,
    );

    assert_eq!(
        renamed.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                METHOD_CALL
                  STATIC_CALL
                    ZVAL "Sharp\\Text\\Regex"
                    ZVAL "parse"
                    ARG_LIST
                      ZVAL "/a/"
                  ZVAL "matches"
                  ARG_LIST
                    VAR
                      ZVAL "text"
        "#}
    );
    assert_eq!(renamed.tree(), plain.tree());
}

/// ```php
/// private function reserve(): int { return 1; }
/// private static function make(): int { return 2; }
/// ```
///
/// Spec section 5: a method with no access modifier is `private`, `[4]`, and a static one `[20]`, while PHP makes it
/// `public`.
#[test]
fn a_method_without_an_access_modifier_is_a_private_function() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\npublic class Report\n{\n    int reserve() => 1;\n    static int make() => 2;\n}\n",
    );
    let members = lowered.child(lowered.child(lowered.root(), 2), 2);

    assert_eq!(
        lowered.render(members).lines().filter(|line| line.trim_start().starts_with("METHOD")).collect::<Vec<_>>(),
        ["  METHOD [4] \"reserve\" @5-5", "  METHOD [20] \"make\" @6-6"]
    );
}

/// ```php
/// public private(set) int $views = 0;
/// public string $name;
/// public readonly int $id;
/// protected int $total;                  // written `protected int total { get; set; }`
/// private readonly int $hidden;
/// public protected(set) string $title;   // written `public string title { get; init; }`
/// public private(set) string $tag;       // written `public string tag { get; private init; }`
/// ```
///
/// An auto-property is a property with asymmetric visibility. `[4097]` is `ZEND_ACC_PUBLIC | ZEND_ACC_PRIVATE_SET`,
/// and `[2049]` is `ZEND_ACC_PUBLIC | ZEND_ACC_PROTECTED_SET`. A get-only property is `readonly`, so `[129]` is
/// `ZEND_ACC_PUBLIC | ZEND_ACC_READONLY` and `[132]` is `ZEND_ACC_PRIVATE | ZEND_ACC_READONLY`. A `set` reaches its
/// namespace at most, which the analyzer holds code to, so `name`'s runs as PHP's public set, `[1]`. An `init` property is
/// `protected(set)` without `readonly`, so a named constructor sets it again, and the analyzer refuses each write after
/// the object is created. PHP has no set visibility for that, so a plain PHP subclass can still write it.
#[test]
fn an_auto_property_is_a_property_with_its_set_visibility() {
    let lowered = Lowered::new(
        "public class Report\n{\n    public int views { get; private set; } = 0;\n    public string name { get; set; }\n    public int id { get; }\n    protected int total { get; set; }\n    private int hidden { get; }\n    public string title { get; init; }\n    public string tag { get; private init; }\n\n    public Report()\n    {\n        this.name = \"\";\n        this.id = 1;\n        this.total = 0;\n        this.hidden = 2;\n    }\n}\n",
    );
    let groups: Vec<(u32, String)> = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_PROP_GROUP)
        .map(|(index, node)| (node.attr, lowered.render(lowered.child(index as u32, 1))))
        .collect();

    assert_eq!(
        groups,
        [
            (4097, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"views\"\n    ZVAL 0\n    null\n    null\n".to_owned()),
            (1, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"name\"\n    null\n    null\n    null\n".to_owned()),
            (129, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"id\"\n    null\n    null\n    null\n".to_owned()),
            (2, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"total\"\n    null\n    null\n    null\n".to_owned()),
            (132, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"hidden\"\n    null\n    null\n    null\n".to_owned()),
            (2049, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"title\"\n    null\n    null\n    null\n".to_owned()),
            (4097, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"tag\"\n    null\n    null\n    null\n".to_owned()),
        ]
    );
}

/// The `PROP_GROUP` of each property a class declares, rendered.
fn property_groups(lowered: &Lowered) -> Vec<String> {
    assert_eq!(lowered.diagnostics(), Vec::<String>::new(), "the source lowers");

    lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_PROP_GROUP)
        .map(|(index, _)| lowered.render(index as u32))
        .collect()
}

/// ```php
/// public protected(set) int $a { get { if ($this->ready()) { return $this->a; } return 0; } }
/// ```
///
/// `field` in a nested block keeps a property backed, as php-src finds `$this->a` there, so the get-only property
/// takes `protected(set)`. `field` only in a lambda leaves a property virtual, and the checker refuses the lambda, so
/// the file lowers to the error and no nodes.
#[test]
fn field_in_a_nested_block_keeps_a_property_backed_and_field_only_in_a_lambda_is_refused() {
    let nested = Lowered::new(
        "public class Report\n{\n    public int a { get { if (this.ready()) { return field; } return 0; } }\n\n    public Report()\n    {\n        this.a = 1;\n    }\n\n    public bool ready()\n    {\n        return true;\n    }\n}\n",
    );
    let lambda =
        Lowered::new("class Report\n{\n    public int b { get { const read = () => field; return read(); } }\n}\n");

    assert_eq!(
        property_groups(&nested),
        [indoc! {r#"
            PROP_GROUP [2049]
              ZVAL [1] "int"
              PROP_DECL
                PROP_ELEM
                  ZVAL "a"
                  null
                  null
                  STMT_LIST
                    PROPERTY_HOOK "get" @3-3
                      null
                      null
                      STMT_LIST
                        IF
                          IF_ELEM
                            METHOD_CALL
                              VAR
                                ZVAL "this"
                              ZVAL "ready"
                              ARG_LIST
                            STMT_LIST
                              RETURN
                                PROP
                                  VAR
                                    ZVAL "this"
                                  ZVAL "a"
                        RETURN
                          ZVAL 0
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "Function<int()>"
                      null
              null
        "#}]
    );
    assert_eq!(
        lambda.diagnostics(),
        [
            "3:45 compile error: `field` cannot be used in a lambda: inside a lambda `field` isn't the property's storage.",
            "3:59 compile error: Could not infer a precise return type for property hook `Report.b.get`. Saw type `Any?`."
        ]
    );
    assert_eq!(lambda.nodes().len(), 0);
}

/// ```php
/// class Tally
/// {
///     public static function {'doubled#get'}(): int { return Tally::{'total#get'}() * 2; }
///     private static int $total = 0;
///     public static function {'total#get'}(): int { return self::$total; }
///     private static function {'total#set'}(int $value) { self::$total = $value + 1; }
///
///     public static function run(): int
///     {
///         Tally::{'total#set'}($value#1 = 4) ?? $value#1;
///         Tally::{'total#set'}($value#1 = Tally::{'total#get'}() + 2) ?? $value#1;
///         return (Tally::{'total#set'}(($old#1 = Tally::{'total#get'}()) + 1) ?? $old#1) + Tally::{'doubled#get'}();
///     }
/// }
/// ```
///
/// Decision 3: PHP has no hooks on a static, so a static computed property or one with an accessor body runs its
/// accessors as its class's hidden static methods, `name#get` at the property's level and `name#set` at its `set`'s,
/// `[17]` being `ZEND_ACC_PUBLIC | ZEND_ACC_STATIC` and `[20]` `ZEND_ACC_PRIVATE | ZEND_ACC_STATIC`. Its storage is a
/// private static only they reach, `[20]`. Every read calls `name#get`, and every write `name#set`, with the
/// value written held in a hidden variable, so the write's value is the value written, and a postfix `++` the value
/// read.
/// ```php
/// public static function {'twice#get'}(): int { return 2; }
/// private static int $hits = 0;
/// public static function {'hits#set'}(int $value) { Meter::log("hit"); self::$hits = $value; }
/// protected static function {'label#set'}(string $value) { self::$label = $value; Meter::log(self::$label); }
///
/// Meter::{'hits#set'}($value#1 = Meter::{'hits#get'}() + 1) ?? $value#1;
/// Meter::{'hits#set'}(($old#1 = Meter::{'hits#get'}()) - 1) ?? $old#1;
/// Meter::{'note#get'}() ?? (Meter::{'note#set'}($value#1 = "n") ?? $value#1);
/// Meter::{'label#set'}($value#1 = Meter::{'label#get'}() . "l") ?? $value#1;
///
/// private static function #statics(): void { self::$label = Words::of(1); }
/// ```
///
/// Decision 3, for each form a static property's accessors take: a `get` body of either form, `set;` and a narrower
/// `protected set`, and `willSet` before and `didSet` after the write. Prefix `++` and `--` give the value written and
/// postfix `--` the value read, `??=` writes only when the read is null, and `+=` on a string appends. A static's
/// initial value fills its storage, spec section 6.2: a constant one is its default, and any other a write of the
/// storage in `#statics`, which runs when a request first builds the class's statics, so it runs no observer. `run`
/// uses the statics, so it has the effects of the plain PHP `Words.of(1)`, which no `extern` declares here, and no
/// function type names it, so it carries its result alone, `: void`.
#[test]
fn a_static_property_runs_each_accessor_form_and_each_write_through_its_hidden_methods() {
    let lowered = Lowered::with(
        "public class Meter\n{\n    public static int twice { get => 2; }\n    public static int thrice { get { return 3; } }\n    public static int hits { get; set; willSet => Meter.log(\"hit\"); } = 0;\n    public static string label { get; private set; didSet => Meter.log(field); } = Words.of(1);\n    public static string? note { get; set; didSet => Meter.log(field); } = null;\n\n    public static void log(string? text)\n    {\n    }\n\n    public static void run()\n    {\n        ++Meter.hits;\n        --Meter.hits;\n        Meter.hits--;\n        Meter.note ??= \"n\";\n        Meter.label += \"l\";\n    }\n}\n",
        &[WORDS, ("src/Stubs/Words.sharp", "namespace Stubs;\n\nimport Words;\n\nextern Words uses none;\n")],
    );

    assert_eq!(
        lowered.tree(),
        indoc! {r##"
            STMT_LIST
              DECLARE
                CONST_DECL
                  CONST_ELEM
                    ZVAL "strict_types"
                    ZVAL 1
                    null
                null
              CLASS "Meter" @1-21
                null
                null
                STMT_LIST
                  METHOD [17] "twice#get" @3-3
                    PARAM_LIST
                    null
                    STMT_LIST
                      RETURN
                        ZVAL 2
                    SHARP_TYPE_ARGS
                      ZVAL [1] "int"
                      ZVAL "Function<int()>"
                    null
                  METHOD [17] "thrice#get" @4-4
                    PARAM_LIST
                    null
                    STMT_LIST
                      RETURN
                        ZVAL 3
                    SHARP_TYPE_ARGS
                      ZVAL [1] "int"
                      ZVAL "Function<int()>"
                    null
                  PROP_GROUP [20]
                    ZVAL [1] "int"
                    PROP_DECL
                      PROP_ELEM
                        ZVAL "hits"
                        ZVAL 0
                        null
                        null
                    null
                  METHOD [17] "hits#get" @5-5
                    PARAM_LIST
                    null
                    STMT_LIST
                      RETURN
                        STATIC_PROP
                          ZVAL [1] "self"
                          ZVAL "hits"
                    SHARP_TYPE_ARGS
                      ZVAL [1] "int"
                      ZVAL "Function<int()>"
                    null
                  METHOD [17] "hits#set" @5-5
                    PARAM_LIST
                      PARAM
                        ZVAL [1] "int"
                        ZVAL "value"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      STMT_LIST
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "log"
                          ARG_LIST
                            ZVAL "hit"
                      STMT_LIST
                        ASSIGN
                          STATIC_PROP
                            ZVAL [1] "self"
                            ZVAL "hits"
                          VAR
                            ZVAL "value"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Function<void(int)>"
                    null
                  PROP_GROUP [20]
                    SHARP_TYPE_ARGS
                      ZVAL [1] "string"
                      ZVAL "string"
                    PROP_DECL
                      PROP_ELEM
                        ZVAL "label"
                        null
                        null
                        null
                    null
                  METHOD [17] "label#get" @6-6
                    PARAM_LIST
                    null
                    STMT_LIST
                      RETURN
                        STATIC_PROP
                          ZVAL [1] "self"
                          ZVAL "label"
                    SHARP_TYPE_ARGS
                      ZVAL [1] "string"
                      ZVAL "Function<string()>"
                    null
                  METHOD [20] "label#set" @6-6
                    PARAM_LIST
                      PARAM
                        ZVAL [1] "string"
                        ZVAL "value"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      STMT_LIST
                        ASSIGN
                          STATIC_PROP
                            ZVAL [1] "self"
                            ZVAL "label"
                          VAR
                            ZVAL "value"
                      STMT_LIST
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "log"
                          ARG_LIST
                            STATIC_PROP
                              ZVAL [1] "self"
                              ZVAL "label"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Function<void(string)>"
                    null
                  PROP_GROUP [20]
                    SHARP_TYPE_ARGS
                      ZVAL [257] "string"
                      ZVAL "string?"
                    PROP_DECL
                      PROP_ELEM
                        ZVAL "note"
                        ZVAL null
                        null
                        null
                    null
                  METHOD [17] "note#get" @7-7
                    PARAM_LIST
                    null
                    STMT_LIST
                      RETURN
                        STATIC_PROP
                          ZVAL [1] "self"
                          ZVAL "note"
                    SHARP_TYPE_ARGS
                      ZVAL [257] "string"
                      ZVAL "Function<string?()>"
                    null
                  METHOD [17] "note#set" @7-7
                    PARAM_LIST
                      PARAM
                        ZVAL [257] "string"
                        ZVAL "value"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      STMT_LIST
                        ASSIGN
                          STATIC_PROP
                            ZVAL [1] "self"
                            ZVAL "note"
                          VAR
                            ZVAL "value"
                      STMT_LIST
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "log"
                          ARG_LIST
                            STATIC_PROP
                              ZVAL [1] "self"
                              ZVAL "note"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Function<void(string?)>"
                    null
                  METHOD [17] "log" @9-11
                    PARAM_LIST
                      PARAM
                        ZVAL [257] "string"
                        ZVAL "text"
                        null
                        null
                        null
                        null
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "string?"
                    null
                    STMT_LIST
                    SHARP_TYPE_ARGS
                      ZVAL [1] "void"
                      ZVAL "Function<void(string?)>"
                    null
                  METHOD [17] "run" @13-20
                    PARAM_LIST
                    null
                    STMT_LIST
                      COALESCE
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "hits#set"
                          ARG_LIST
                            ASSIGN
                              VAR
                                ZVAL "value#1"
                              BINARY_OP [1]
                                STATIC_CALL
                                  ZVAL "Meter"
                                  ZVAL "hits#get"
                                  ARG_LIST
                                ZVAL 1
                        VAR
                          ZVAL "value#1"
                      COALESCE
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "hits#set"
                          ARG_LIST
                            ASSIGN
                              VAR
                                ZVAL "value#1"
                              BINARY_OP [2]
                                STATIC_CALL
                                  ZVAL "Meter"
                                  ZVAL "hits#get"
                                  ARG_LIST
                                ZVAL 1
                        VAR
                          ZVAL "value#1"
                      COALESCE
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "hits#set"
                          ARG_LIST
                            BINARY_OP [2]
                              ASSIGN
                                VAR
                                  ZVAL "old#1"
                                STATIC_CALL
                                  ZVAL "Meter"
                                  ZVAL "hits#get"
                                  ARG_LIST
                              ZVAL 1
                        VAR
                          ZVAL "old#1"
                      COALESCE
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "note#get"
                          ARG_LIST
                        COALESCE
                          STATIC_CALL
                            ZVAL "Meter"
                            ZVAL "note#set"
                            ARG_LIST
                              ASSIGN
                                VAR
                                  ZVAL "value#1"
                                ZVAL "n"
                          VAR
                            ZVAL "value#1"
                      COALESCE
                        STATIC_CALL
                          ZVAL "Meter"
                          ZVAL "label#set"
                          ARG_LIST
                            ASSIGN
                              VAR
                                ZVAL "value#1"
                              BINARY_OP [8]
                                STATIC_CALL
                                  ZVAL "Meter"
                                  ZVAL "label#get"
                                  ARG_LIST
                                ZVAL "l"
                        VAR
                          ZVAL "value#1"
                    SHARP_TYPE_ARGS
                      ZVAL [1] "void"
                      ZVAL "Function<void()>"
                    null
                  METHOD [20] "#statics" @6-6
                    PARAM_LIST
                    null
                    STMT_LIST
                      ASSIGN
                        STATIC_PROP
                          ZVAL [1] "self"
                          ZVAL "label"
                        VERIFY_TYPE_ARGS
                          STATIC_CALL
                            ZVAL "Words"
                            ZVAL "of"
                            ARG_LIST
                              ZVAL 1
                          ZVAL "string"
                          ZVAL "Words::of()"
                    ZVAL [1] "void"
                    null
                  METHOD [20] "label#initial" @6-6
                    PARAM_LIST
                    null
                    STMT_LIST
                      RETURN
                        VERIFY_TYPE_ARGS
                          STATIC_CALL
                            ZVAL "Words"
                            ZVAL "of"
                            ARG_LIST
                              ZVAL 1
                          ZVAL "string"
                          ZVAL "Words::of()"
                    null
                    null
                  SHARP_CLASS_METADATA
                    null
                    null
                    null
                    ZVAL "\n$hits set internal: int\n$label set private: string\n$note set internal: string?\n$thrice: int\n$twice: int\nlog: Function<void(string?)>\nparse: Function<Sharp.Result<Meter, Sharp.ParseError>(Map<string, Any?>|Object)>\nrun: Function<void()>"
                null
                null
        "##}
    );
}

#[test]
fn a_static_property_with_accessors_runs_them_as_hidden_static_methods() {
    let lowered = Lowered::new(
        "public class Tally\n{\n    public static int doubled => Tally.total * 2;\n    public static int total { get; private set => field = value + 1; } = 0;\n\n    public static int run()\n    {\n        Tally.total = 4;\n        Tally.total += 2;\n        return Tally.total++ + Tally.doubled;\n    }\n}\n",
    );

    assert_eq!(
        lowered.render(lowered.child(lowered.root(), 1)),
        indoc! {r#"
            CLASS "Tally" @1-12
              null
              null
              STMT_LIST
                METHOD [17] "doubled#get" @3-3
                  PARAM_LIST
                  null
                  STMT_LIST
                    RETURN
                      BINARY_OP [3]
                        STATIC_CALL
                          ZVAL "Tally"
                          ZVAL "total#get"
                          ARG_LIST
                        ZVAL 2
                  SHARP_TYPE_ARGS
                    ZVAL [1] "int"
                    ZVAL "Function<int()>"
                  null
                PROP_GROUP [20]
                  ZVAL [1] "int"
                  PROP_DECL
                    PROP_ELEM
                      ZVAL "total"
                      ZVAL 0
                      null
                      null
                  null
                METHOD [17] "total#get" @4-4
                  PARAM_LIST
                  null
                  STMT_LIST
                    RETURN
                      STATIC_PROP
                        ZVAL [1] "self"
                        ZVAL "total"
                  SHARP_TYPE_ARGS
                    ZVAL [1] "int"
                    ZVAL "Function<int()>"
                  null
                METHOD [20] "total#set" @4-4
                  PARAM_LIST
                    PARAM
                      ZVAL [1] "int"
                      ZVAL "value"
                      null
                      null
                      null
                      null
                  null
                  STMT_LIST
                    ASSIGN
                      STATIC_PROP
                        ZVAL [1] "self"
                        ZVAL "total"
                      BINARY_OP [1]
                        VAR
                          ZVAL "value"
                        ZVAL 1
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<void(int)>"
                  null
                METHOD [17] "run" @6-11
                  PARAM_LIST
                  null
                  STMT_LIST
                    COALESCE
                      STATIC_CALL
                        ZVAL "Tally"
                        ZVAL "total#set"
                        ARG_LIST
                          ASSIGN
                            VAR
                              ZVAL "value#1"
                            ZVAL 4
                      VAR
                        ZVAL "value#1"
                    COALESCE
                      STATIC_CALL
                        ZVAL "Tally"
                        ZVAL "total#set"
                        ARG_LIST
                          ASSIGN
                            VAR
                              ZVAL "value#1"
                            BINARY_OP [1]
                              STATIC_CALL
                                ZVAL "Tally"
                                ZVAL "total#get"
                                ARG_LIST
                              ZVAL 2
                      VAR
                        ZVAL "value#1"
                    RETURN
                      BINARY_OP [1]
                        COALESCE
                          STATIC_CALL
                            ZVAL "Tally"
                            ZVAL "total#set"
                            ARG_LIST
                              BINARY_OP [1]
                                ASSIGN
                                  VAR
                                    ZVAL "old#1"
                                  STATIC_CALL
                                    ZVAL "Tally"
                                    ZVAL "total#get"
                                    ARG_LIST
                                ZVAL 1
                          VAR
                            ZVAL "old#1"
                        STATIC_CALL
                          ZVAL "Tally"
                          ZVAL "doubled#get"
                          ARG_LIST
                  SHARP_TYPE_ARGS
                    ZVAL [1] "int"
                    ZVAL "Function<int()>"
                  null
                SHARP_CLASS_METADATA
                  null
                  null
                  null
                  ZVAL "\n$doubled: int\n$total set private: int\nparse: Function<Sharp.Result<Tally, Sharp.ParseError>(Map<string, Any?>|Object)>\nrun: Function<int()>"
              null
              null
        "#}
    );
}

/// ```php
/// public function __clone(): void
/// {
///     if (\method_exists(parent::class, '__clone')) { parent::__clone(); }
///     $this->{'name#via0'} = new \App\Trimmed();
/// }
/// ```
///
/// Spec sections 6.4 and 16: a copy made with `with` or with plain PHP's `clone` gets a new instance of each behavior,
/// so the two never share a behavior's state. A parent's own `__clone` runs first, when it has one.
#[test]
fn a_copy_gets_new_behaviors_after_its_parent_s_copy_runs() {
    let behavior = BEHAVIOR_LIBRARY;
    let named = ("src/Named.sharp", "namespace App;\n\npublic abstract class Named\n{\n}\n");
    let trimmed = (
        "src/Trimmed.sharp",
        "namespace App;\n\nimport Sharp.Behavior;\n\npublic class Trimmed : Behavior<string>\n{\n    public string get(string value) => value;\n\n    public string set(string value) => \"[\" + value;\n}\n",
    );
    let lowered = Lowered::with(
        "namespace App;\n\npublic class Report : Named\n{\n    public string name { get; set; } via Trimmed = \"\";\n}\n",
        &[behavior, named, trimmed],
    );

    assert_eq!(
        lowered.declared("__clone"),
        indoc! {r#"
            METHOD [1] "__clone" @3-6
              PARAM_LIST
              null
              STMT_LIST
                IF
                  IF_ELEM
                    CALL
                      ZVAL "method_exists"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL [1] "parent"
                        ZVAL "__clone"
                    STMT_LIST
                      STATIC_CALL
                        ZVAL [1] "parent"
                        ZVAL "__clone"
                        ARG_LIST
                ASSIGN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "name#via0"
                  NEW
                    ZVAL "App\\Trimmed"
                    ARG_LIST
              ZVAL [1] "void"
              null
        "#}
    );
}

/// ```php
/// public function __construct(private int $count, public readonly int $id, protected string $name, int $extra) {}
/// ```
///
/// A parameter that declares a member carries the member's flags: `(1 << 15) | 4` is `ZEND_ACC_FIELD |
/// ZEND_ACC_PRIVATE`, because a parameter without accessors is a field, `129` is `ZEND_ACC_PUBLIC | ZEND_ACC_READONLY`,
/// and `2` is `ZEND_ACC_PROTECTED`.
#[test]
fn a_constructor_parameter_with_an_access_modifier_is_a_promoted_parameter() {
    let lowered = Lowered::new(
        "public class Report\n{\n    public Report(private int count, public int id { get; }, protected string name { get; set; }, int extra) {}\n}\n",
    );
    let parameters: Vec<(String, u32)> = lowered
        .written()
        .into_iter()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_PARAM)
        .map(|(index, node)| {
            assert_eq!(lowered.child(index as u32, 5), u32::MAX, "a promoted parameter has no hooks");

            (lowered.text(lowered.nodes()[lowered.child(index as u32, 1) as usize].text), node.attr)
        })
        .collect();

    assert_eq!(
        parameters,
        [("count".to_owned(), (1 << 15) | 4), ("id".to_owned(), 129), ("name".to_owned(), 2), ("extra".to_owned(), 0)]
    );
}

/// The base class's constructor `parent::__construct` calls can be one it inherits, for `: super(…)` and for the
/// constructor that runs the initial values.
#[test]
fn the_base_class_constructor_can_be_inherited() {
    let model = "<?php namespace Lib; class Model { public function __construct(int $id) {} } class Entity extends Model {} class Plain { public function __construct() {} public static function upper(string $text): string { return strtoupper($text); } } class Record extends Plain {}";
    for (code, body) in [
        (
            "namespace App.Tenant;\n\nimport Lib.Entity;\n\nclass Report : Entity\n{\n    public Report(int id) : super(id) { }\n}\n",
            "STMT_LIST\n  STATIC_CALL\n    ZVAL [1] \"parent\"\n    ZVAL \"__construct\"\n    ARG_LIST\n      VAR\n        ZVAL \"id\"\n",
        ),
        (
            "namespace App.Tenant;\n\nimport Lib.Record;\n\nclass Report : Record\n{\n    private string label = Record.upper(\"x\");\n}\n",
            "STMT_LIST\n  ASSIGN\n    PROP\n      VAR\n        ZVAL \"this\"\n      ZVAL \"label\"\n    VERIFY_TYPE_ARGS\n      STATIC_CALL\n        ZVAL \"Lib\\\\Record\"\n        ZVAL \"upper\"\n        ARG_LIST\n          ZVAL \"x\"\n      ZVAL \"string\"\n      ZVAL \"Lib\\\\Plain::upper()\"\n  STATIC_CALL\n    ZVAL [1] \"parent\"\n    ZVAL \"__construct\"\n    ARG_LIST\n",
        ),
    ] {
        let lowered = Lowered::with(code, &[("src/Lib/Model.php", model)]);

        assert_eq!(lowered.render(lowered.child(lowered.method_named("__construct"), 2)), body, "{code}");
    }
}

/// ```php
/// public function __construct() { parent::__construct(); }
/// ```
///
/// A PHP# base class without a constructor gets one for its initial values that are not constant, so `: super()` and
/// the constructor that runs a subclass's initial values call it, with the base class in another file or the same one.
#[test]
fn super_calls_the_constructor_a_base_class_gets_for_its_initial_values() {
    let base = (
        "src/Lib/Stamped.sharp",
        "namespace Lib;\n\npublic class Stamped\n{\n    public string stamp { get; set; } = Stamped.label(\"p\");\n\n    public static string label(string text) => text;\n}\n",
    );
    let own = (
        "src/App/Tenant/Stamped.sharp",
        "namespace App.Tenant;\n\nclass Stamped\n{\n    public string stamp { get; set; } = Stamped.label(\"q\");\n\n    public static string label(string text) => text;\n}\n",
    );
    let parent_construct = "  STATIC_CALL\n    ZVAL [1] \"parent\"\n    ZVAL \"__construct\"\n    ARG_LIST\n";
    for (code, library, body) in [
        (
            "namespace App.Tenant;\n\nimport Lib.Stamped;\n\nclass Report : Stamped\n{\n    public Report() : super() { }\n}\n",
            base,
            format!("STMT_LIST\n{parent_construct}"),
        ),
        (
            "namespace App.Tenant;\n\nclass Report : Stamped\n{\n    public Report() : super() { }\n}\n",
            own,
            format!("STMT_LIST\n{parent_construct}"),
        ),
        (
            "namespace App.Tenant;\n\nimport Lib.Stamped;\n\nclass Report : Stamped\n{\n    private string extra = Stamped.label(\"e\");\n}\n",
            base,
            format!(
                "STMT_LIST\n  ASSIGN\n    PROP\n      VAR\n        ZVAL \"this\"\n      ZVAL \"extra\"\n    STATIC_CALL\n      ZVAL \"Lib\\\\Stamped\"\n      ZVAL \"label\"\n      ARG_LIST\n        ZVAL \"e\"\n{parent_construct}"
            ),
        ),
    ] {
        let lowered = Lowered::with(code, &[library]);

        assert_eq!(lowered.diagnostics(), Vec::<String>::new(), "{code}");
        assert_eq!(lowered.render(lowered.child(lowered.method_named("__construct"), 2)), body, "{code}");
    }
}

/// `: super()` with no constructor above the class does nothing, as C#'s `: base()` on `object`.
#[test]
fn super_with_no_constructor_above_lowers_to_nothing() {
    for code in [
        "namespace App.Tenant;\n\nimport Lib.Entity;\n\nclass Report : Entity\n{\n    public Report() : super() { }\n}\n",
        "namespace App.Tenant;\n\nclass Report\n{\n    public Report() : super() { }\n}\n",
    ] {
        let lowered = Lowered::with(code, &[("src/Lib/Entity.php", "<?php namespace Lib; class Entity {}")]);

        assert_eq!(lowered.render(lowered.child(lowered.method_named("__construct"), 2)), "STMT_LIST\n", "{code}");
    }
}

/// ```php
/// public static function sized(int $size, string ...$notes): \App\Report
/// {
///     ${'this#1'} = new \App\Report($size);
///     \Sharp\Internal\build(${'this#1'}, function ($size, ...$notes) {
///         if ($size === 0) { return; }
///         $this->label = parent::describe();
///         $read = function () { return $this->label; };
///         $skip = function () { return; };
///     }, $size, ...$notes);
///     return ${'this#1'};
/// }
/// ```
///
/// Spec section 9.1: a named constructor is the static method it runs as. `: this(…)` creates the object with the
/// main constructor, and the body is a closure bound to it, so it runs as a method body on a real `$this`: `super.m()`
/// is `parent::m()`, `return;` and a lambda's `return;` return nothing, and a lambda reads `$this` as in a method. The
/// closure takes each parameter, a variadic one spread back out. The method returns the object after its body.
/// `\Sharp\Internal\build` binds the closure as `Closure::call` does while the object is still being built, so the
/// body's writes run no observer, spec section 6.2.
#[test]
fn a_named_constructor_without_an_access_modifier_is_a_private_static_method() {
    let lowered = Lowered::new(
        "namespace App;\n\nclass Report\n{\n    public Report(int size) { }\n\n    Report.empty() : this(0) { }\n}\n",
    );

    // `[20]` is `ZEND_ACC_PRIVATE | ZEND_ACC_STATIC`: a member with no access modifier is `private`, spec section 5.
    assert!(lowered.render(lowered.method_named("empty")).starts_with("METHOD [20] \"empty\""));
}

/// ```php
/// public static function track($item, /* type args: bounds "Any?", checks "#0" */): bool {
///     \Sharp\Internal\statics(\App\Counter::class, /* the text of "#0" */)['count']++;
///     \Sharp\Internal\add(\Sharp\Internal\statics(\App\Counter::class, /* the text of "#0" */)['items'], $item);
///     return /* $item is #0 */;
/// }
/// \App\Counter::track($order, /* type args "App.Order" */);
/// \App\Orders::track($order, /* type args "App.Order" */);
/// \Sharp\Internal\add(\Sharp\Internal\statics(\App\Counter::class, /* the text of "App.Order" */)['items'], $order);
/// \Sharp\Internal\statics(\App\Counter::class, /* the text of "App.Order" */)['count'] = 5;
/// ```
///
/// Spec section 11: a static method of a generic class has no `this` to read the class's type arguments from, so it
/// takes them as its own, as a named constructor does. `TItem` is the method's `#0`, and `Counter<Order>.track(order)`
/// passes `App.Order` after the arguments, as `Orders.track(order)` does from the header `Orders : Counter<Order>`. Each
/// type argument keeps its own statics, whose entry `\Sharp\Internal\statics` returns by reference for the text of the
/// type arguments, so `Orders.count` is the entry `Counter<Order>.count` is, also where a write before it makes its
/// type known. `items.add(item)` passes the entry by reference, so it changes the list where it lives.
#[test]
fn a_static_method_of_a_generic_class_takes_the_class_type_arguments_as_its_own() {
    let files = lowered_each(
        &[
            ("src/App/Order.sharp", "namespace App;\n\nclass Order\n{\n}\n"),
            (
                "src/App/Counter.sharp",
                "namespace App;\n\nclass Counter<TItem>\n{\n    public static int count { get; set; } = 0;\n\n    public static List<TItem> items { get; set; } = [];\n\n    public static bool track(TItem item)\n    {\n        Counter<TItem>.count++;\n        Counter<TItem>.items.add(item);\n\n        return item is TItem;\n    }\n}\n",
            ),
            ("src/App/Orders.sharp", "namespace App;\n\nclass Orders : Counter<Order>\n{\n}\n"),
            (
                "src/App/Report.sharp",
                "namespace App;\n\nclass Report\n{\n    public static int run(Order order)\n    {\n        Counter<Order>.track(order);\n        Orders.track(order);\n        Orders.items.add(order);\n        Orders.count = 5;\n\n        return Orders.count;\n    }\n}\n",
            ),
        ],
        &[],
    );
    let counter = class_in(&files, "Counter").0;
    let lowered = class_in(&files, "Report").0;
    let track = counter.method_named("track");

    assert_eq!(
        counter.render(counter.child(track, 0)),
        indoc! {r##"
            PARAM_LIST
              PARAM
                ZVAL [1] "mixed"
                ZVAL "item"
                null
                null
                null
                null
              SHARP_TYPE_ARGS
                ZVAL "Any?"
                ZVAL "#0"
        "##}
    );
    assert_eq!(
        counter.render(counter.child(track, 2)),
        indoc! {r##"
            STMT_LIST
              POST_INC
                DIM
                  CALL
                    ZVAL "Sharp\\Internal\\statics"
                    ARG_LIST
                      CLASS_NAME
                        ZVAL "App\\Counter"
                      SHARP_TYPE_OF [1]
                        ZVAL "#0"
                  ZVAL "count"
              CALL
                ZVAL "Sharp\\Internal\\add"
                ARG_LIST
                  DIM
                    CALL
                      ZVAL "Sharp\\Internal\\statics"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL "App\\Counter"
                        SHARP_TYPE_OF [1]
                          ZVAL "#0"
                    ZVAL "items"
                  VAR
                    ZVAL "item"
              RETURN
                SHARP_IS_TYPE
                  VAR
                    ZVAL "item"
                  ZVAL "#0"
        "##}
    );
    assert_eq!(
        lowered.body(),
        indoc! {r##"
            STMT_LIST
              STATIC_CALL
                ZVAL "App\\Counter"
                ZVAL "track"
                ARG_LIST
                  VAR
                    ZVAL "order"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "App.Order"
              STATIC_CALL
                ZVAL "App\\Orders"
                ZVAL "track"
                ARG_LIST
                  VAR
                    ZVAL "order"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "App.Order"
              CALL
                ZVAL "Sharp\\Internal\\add"
                ARG_LIST
                  DIM
                    CALL
                      ZVAL "Sharp\\Internal\\statics"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL "App\\Counter"
                        SHARP_TYPE_OF [1]
                          ZVAL "App.Order"
                    ZVAL "items"
                  VAR
                    ZVAL "order"
              ASSIGN
                DIM
                  CALL
                    ZVAL "Sharp\\Internal\\statics"
                    ARG_LIST
                      CLASS_NAME
                        ZVAL "App\\Counter"
                      SHARP_TYPE_OF [1]
                        ZVAL "App.Order"
                  ZVAL "count"
                ZVAL 5
              RETURN
                DIM
                  CALL
                    ZVAL "Sharp\\Internal\\statics"
                    ARG_LIST
                      CLASS_NAME
                        ZVAL "App\\Counter"
                      SHARP_TYPE_OF [1]
                        ZVAL "App.Order"
                  ZVAL "count"
        "##}
    );
}

/// ```php
/// private static function '#init'($"\0<sharp>\0types") {
///     \Sharp\Internal\statics(\App\Tally::class, /* the text of "#0" */)['made'] = \App\Tally::fresh(/* type args "#0" */);
/// }
/// // `Counter<T>`, whose initial values are all constant, declares no `#init`.
/// public static function 'doubled#get'(/* type args: bounds "App.Order" */): int {
///     return \Sharp\Internal\statics(\App\Tally::class, /* the text of "#0" */)['doubled'] * 2;
/// }
/// public static function 'once#get'(/* type args: bounds "App.Order" */): string {
///     return \Sharp\Internal\keep('App\Tally<' . /* the text of "#0" */ . '>::once',
///         static function () use (/* the type arguments */) { return /* the class value of "#0" */; });
/// }
/// \App\Tally::{'doubled#set'}(${'value#1'} = 3, /* type args "App.Order" */) ?? ${'value#1'};
/// return \App\Tally::{'doubled#get'}(/* type args "App.Order" */);
/// ```
///
/// Spec section 11: each type argument of a generic class has its own statics. The call of `\Sharp\Internal\statics`
/// that adds a type argument's entry runs the class's hidden `#init` with those type arguments in the hidden local a
/// method keeps its own in, and `#init` sets each initial value that runs as code. A static's accessors take the type
/// arguments as their own, as any static method of the class does, keep their storage in the entry, and the access
/// passes its type arguments as a static method call does. A `static lazy` value is kept under a key that holds them.
#[test]
fn a_generic_class_runs_its_statics_initial_values_and_accessors_with_its_type_arguments() {
    let order = ("src/App/Order.sharp", "namespace App;\n\nclass Order\n{\n}\n");
    let tally = (
        "src/App/Tally.sharp",
        "namespace App;\n\nclass Tally<T : Order>\n{\n    public static List<T> made { get; } = Tally<T>.fresh();\n\n    public static int doubled { get => field * 2; set => field = value; } = 1;\n\n    public static lazy Class<T> once => typeof(T);\n\n    public static List<T> fresh() => [];\n}\n",
    );
    let lowered = Lowered::with(tally.1, &[order]);
    let report = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public static int run()\n    {\n        Tally<Order>.doubled = 3;\n        return Tally<Order>.doubled;\n    }\n}\n",
        &[order, tally],
    );

    assert_eq!(
        lowered.declared("#init"),
        indoc! {r##"
            METHOD [20] "#init" @3-3
              PARAM_LIST
                PARAM
                  null
                  ZVAL "\0<sharp>\0types"
                  null
                  null
                  null
                  null
              null
              STMT_LIST
                ASSIGN
                  DIM
                    CALL
                      ZVAL "Sharp\\Internal\\statics"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL "App\\Tally"
                        SHARP_TYPE_OF [1]
                          ZVAL "#0"
                    ZVAL "made"
                  STATIC_CALL
                    ZVAL "App\\Tally"
                    ZVAL "fresh"
                    ARG_LIST
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "#0"
              null
              null
        "##}
    );
    // A class whose initial values are all constant has nothing to run when it adds an entry.
    let constant =
        Lowered::new("namespace App;\n\nclass Counter<T>\n{\n    public static int count { get; set; } = 0;\n}\n");
    assert!(!constant.tree().contains(r##""#init""##), "{}", constant.tree());
    assert_eq!(
        lowered.declared("doubled#get"),
        indoc! {r##"
            METHOD [17] "doubled#get" @7-7
              PARAM_LIST
                SHARP_TYPE_ARGS
                  ZVAL "App.Order"
                  null
              null
              STMT_LIST
                RETURN
                  BINARY_OP [3]
                    DIM
                      CALL
                        ZVAL "Sharp\\Internal\\statics"
                        ARG_LIST
                          CLASS_NAME
                            ZVAL "App\\Tally"
                          SHARP_TYPE_OF [1]
                            ZVAL "#0"
                      ZVAL "doubled"
                    ZVAL 2
              SHARP_TYPE_ARGS
                ZVAL [1] "int"
                ZVAL "Function<int()>"
              null
        "##}
    );
    assert_eq!(
        lowered.declared("once#get"),
        indoc! {r##"
            METHOD [17] "once#get" @9-9
              PARAM_LIST
                SHARP_TYPE_ARGS
                  ZVAL "App.Order"
                  null
              null
              STMT_LIST
                RETURN
                  CALL
                    ZVAL "Sharp\\Internal\\keep"
                    ARG_LIST
                      BINARY_OP [8]
                        BINARY_OP [8]
                          ZVAL "App\\Tally<"
                          SHARP_TYPE_OF [1]
                            ZVAL "#0"
                        ZVAL ">::once"
                      CLOSURE [16] "" @9-9
                        PARAM_LIST
                        CLOSURE_USES
                          ZVAL "\0<sharp>\0types"
                        STMT_LIST
                          RETURN
                            SHARP_TYPE_OF
                              ZVAL "#0"
                        null
                        null
              SHARP_TYPE_ARGS
                ZVAL [1] "string"
                ZVAL "Function<Class<#0>()>"
              null
        "##}
    );
    assert_eq!(
        report.body(),
        indoc! {r##"
            STMT_LIST
              COALESCE
                STATIC_CALL
                  ZVAL "App\\Tally"
                  ZVAL "doubled#set"
                  ARG_LIST
                    ASSIGN
                      VAR
                        ZVAL "value#1"
                      ZVAL 3
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "App.Order"
                VAR
                  ZVAL "value#1"
              RETURN
                STATIC_CALL
                  ZVAL "App\\Tally"
                  ZVAL "doubled#get"
                  ARG_LIST
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "App.Order"
        "##}
    );
}

/// ```php
/// \Sharp\Internal\statics(\App\Tally::class, /* the text of "App.Order" */)['made'] = 2;
/// \Sharp\Internal\statics(\App\Tally::class, /* the text of "App.Order" */, 'made')['made'] += 1;
/// return \Sharp\Internal\statics(\App\Tally::class, /* the text of "App.Order" */, 'made')['made']
///     + \Sharp\Internal\statics(\App\Tally::class, /* the text of "App.Order" */)['count'];
/// ```
///
/// Spec section 6: a throw in a static's initial value that runs as code leaves the static unset, and in a class that
/// isn't generic PHP throws its error on a read before it is set. So a read of such a static of a generic class, and a
/// compound assignment, `++` or `--`, which read it first, name it, and the engine throws that error when the entry
/// does not hold it. A write alone sets it. A static with a constant initial value is always in the entry.
#[test]
fn a_read_of_a_generic_static_whose_initial_value_runs_as_code_names_it_for_the_engine_to_check() {
    let lowered = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public static int run()\n    {\n        Tally<Order>.made = 2;\n        Tally<Order>.made += 1;\n        return Tally<Order>.made + Tally<Order>.count;\n    }\n}\n",
        &[
            ("src/App/Order.sharp", "namespace App;\n\nclass Order\n{\n}\n"),
            (
                "src/App/Tally.sharp",
                "namespace App;\n\nclass Tally<T>\n{\n    public static int count { get; set; } = 0;\n\n    public static int made { get; set; } = Tally<T>.count + 1;\n}\n",
            ),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r##"
            STMT_LIST
              ASSIGN
                DIM
                  CALL
                    ZVAL "Sharp\\Internal\\statics"
                    ARG_LIST
                      CLASS_NAME
                        ZVAL "App\\Tally"
                      SHARP_TYPE_OF [1]
                        ZVAL "App.Order"
                  ZVAL "made"
                ZVAL 2
              ASSIGN_OP [1]
                DIM
                  CALL
                    ZVAL "Sharp\\Internal\\statics"
                    ARG_LIST
                      CLASS_NAME
                        ZVAL "App\\Tally"
                      SHARP_TYPE_OF [1]
                        ZVAL "App.Order"
                      ZVAL "made"
                  ZVAL "made"
                ZVAL 1
              RETURN
                BINARY_OP [1]
                  DIM
                    CALL
                      ZVAL "Sharp\\Internal\\statics"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL "App\\Tally"
                        SHARP_TYPE_OF [1]
                          ZVAL "App.Order"
                        ZVAL "made"
                    ZVAL "made"
                  DIM
                    CALL
                      ZVAL "Sharp\\Internal\\statics"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL "App\\Tally"
                        SHARP_TYPE_OF [1]
                          ZVAL "App.Order"
                    ZVAL "count"
        "##}
    );
}

/// ```php
/// $type = /* the class value of "App.Box<App.Order>" */;
/// $made = new ($type)();
/// $page = new ($type)(/* type args "App.Order" */);
/// $plain = new (\App\Order::class)();
/// ```
///
/// Spec section 25: `typeof(Box<Order>)` is the class value of `Box<Order>`, which plain PHP reads as the class name.
/// `new (type)()` with no type arguments marks its `new` so the engine creates the class the value names with the type
/// arguments the value carries. `new (type)<Order>()` names its own, as `new Box<Order>()` does, and a class without
/// type arguments stays PHP's `Order::class`.
#[test]
fn new_through_a_class_value_creates_the_class_with_the_type_arguments_it_carries() {
    let lowered = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public static void run()\n    {\n        const type = typeof(Box<Order>);\n        const made = new (type)();\n        const page = new (type)<Order>();\n        const plain = new (typeof(Order))();\n    }\n}\n",
        &[
            ("src/App/Order.sharp", "namespace App;\n\nclass Order\n{\n    public required Order()\n    {\n    }\n}\n"),
            (
                "src/App/Box.sharp",
                "namespace App;\n\nclass Box<TItem>\n{\n    public required Box()\n    {\n    }\n}\n",
            ),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "type"
                SHARP_TYPE_OF
                  ZVAL "App.Box<App.Order>"
              ASSIGN
                VAR
                  ZVAL "made"
                NEW [1]
                  VAR
                    ZVAL "type"
                  ARG_LIST
              ASSIGN
                VAR
                  ZVAL "page"
                SHARP_TYPE_ARGS
                  NEW
                    VAR
                      ZVAL "type"
                    ARG_LIST
                  ZVAL "App.Order"
              ASSIGN
                VAR
                  ZVAL "plain"
                NEW [1]
                  CLASS_NAME
                    ZVAL "App\\Order"
                  ARG_LIST
        "#}
    );
}

/// ```php
/// public static function make(): void {}
/// private function hide() {}
/// protected function share() {}
/// public function open(): void {}
/// ```
///
/// The flags are `ZEND_ACC_PUBLIC | ZEND_ACC_STATIC`, `ZEND_ACC_PRIVATE`, `ZEND_ACC_PROTECTED` and `ZEND_ACC_PUBLIC`. A
/// method that is not `virtual` is closed, spec section 22, which the checker holds against every class it sees, and
/// runs as an ordinary method, as a `virtual` one does, so a test double generated while tests run replaces it.
#[test]
fn method_modifiers_become_the_method_flags() {
    let lowered = Lowered::new(
        "public class Report\n{\n    public static void make() {}\n    private void hide() {}\n    protected void share() {}\n    public virtual void open() {}\n}\n",
    );
    let methods: Vec<(String, u32)> = lowered
        .written()
        .into_iter()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_METHOD)
        .map(|(_, node)| (lowered.text(node.text), node.attr))
        .collect();

    assert_eq!(
        methods,
        [("make".to_owned(), 17), ("hide".to_owned(), 4), ("share".to_owned(), 2), ("open".to_owned(), 1)]
    );
}

/// ```php
/// public function run(\Sharp\Set|int|array $tags, \Sharp\Map|int|array $sizes, array|int $counts): int { return 1; }
/// ```
///
/// A union that holds a `Set` or a `Map` takes plain PHP's array too, so `array` joins the union's own types, as it
/// joins a lone `Set` or `Map`. A `List` is a PHP array already, so a union that holds one is the union as written.
#[test]
fn a_union_that_holds_a_set_or_a_map_takes_a_php_array_too() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int run(Set<string>|int tags, Map<string, int>|int sizes, List<int>|int counts) => 1;\n}\n",
    );
    let method = lowered.nodes().iter().position(|node| node.kind == sharp_kind::SHARP_AST_METHOD).expect("a method");

    assert_eq!(
        lowered.render(lowered.child(method as u32, 0)),
        indoc! {r#"
            PARAM_LIST
              PARAM
                TYPE_UNION
                  ZVAL "Sharp\\Set"
                  ZVAL [1] "int"
                  TYPE [7]
                ZVAL "tags"
                null
                null
                null
                null
              PARAM
                TYPE_UNION
                  ZVAL "Sharp\\Map"
                  ZVAL [1] "int"
                  TYPE [7]
                ZVAL "sizes"
                null
                null
                null
                null
              PARAM
                TYPE_UNION
                  TYPE [7]
                  ZVAL [1] "int"
                ZVAL "counts"
                null
                null
                null
                null
              SHARP_TYPE_ARGS
                null
                ZVAL "Set<string>|int, Map<string, int>|int, List<int>|int"
        "#}
    );
}

/// ```php
/// $defaults = \is_array($defaults) ? new \Sharp\Map<Lib.Calc, int>(\array_merge([], ...\array_map(fn ($key#1, $value#2) => [\Lib\Calc::from((string) $key#1), $value#2], \array_keys($defaults), $defaults))) : $defaults;
/// return new \Sharp\Map<Lib.Calc, int>([...\array_merge([], ...\array_map(null, $defaults->keys(), \iterator_to_array($defaults, false))), \Lib\Calc::Active, 1]);
/// ```
///
/// A `Map` spread puts in each key of the spread `Map` followed by its value, and a backed enum key beside it goes in
/// as its case. Plain PHP passes a backed enum key as its backing value, so the parameter takes each one back as its
/// case first.
#[test]
fn a_backed_enum_key_beside_a_map_spread_goes_in_as_its_case() {
    assert_eq!(
        body_in(
            "Map<Calc, int> run(Map<Calc, int> defaults)",
            "        return [...defaults, Calc.Active: 1];\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; enum Calc: string { case Active = 'a'; case Closed = 'c'; }")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "defaults"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "defaults"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        STATIC_CALL
                                          ZVAL "Lib\\Calc"
                                          ZVAL "from"
                                          ARG_LIST
                                            CAST [6]
                                              VAR
                                                ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "defaults"
                                  VAR
                                    ZVAL "defaults"
                    ZVAL "Lib.Calc, int"
                  VAR
                    ZVAL "defaults"
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Map"
                    ARG_LIST
                      ARRAY [3]
                        UNPACK
                          CALL
                            ZVAL "array_merge"
                            ARG_LIST
                              ARRAY [3]
                              UNPACK
                                CALL
                                  ZVAL "array_map"
                                  ARG_LIST
                                    ZVAL null
                                    METHOD_CALL
                                      VAR
                                        ZVAL "defaults"
                                      ZVAL "keys"
                                      ARG_LIST
                                    CALL
                                      ZVAL "iterator_to_array"
                                      ARG_LIST
                                        VAR
                                          ZVAL "defaults"
                                        ZVAL false
                        ARRAY_ELEM
                          CLASS_CONST
                            ZVAL "Lib\\Calc"
                            ZVAL "Active"
                          null
                        ARRAY_ELEM
                          ZVAL 1
                          null
                  ZVAL "Lib.Calc, int"
        "#}
    );
}

/// ```php
/// $counts = new \Sharp\Map<Lib.Calc, int>();
/// \Sharp\Internal\removeKey($counts, $status);
/// \Sharp\MapMembers::remove($counts, key: \Lib\Calc::Closed, 'Lib.Calc, int');
/// $maybe = $flag ? $counts : null;
/// return \Sharp\Internal\containsKey($counts, $status)
///     && ($maybe === null ? null : \Sharp\MapMembers::get($maybe, key: $status, 'Lib.Calc, int')) == null;
/// ```
///
/// A `Map`'s member on a local the empty literal `[:]` gives is the `Map`'s, spec section 12, and a key goes in as
/// itself. A call with a named argument runs the member's static method, which names its parameter, as a `List`'s
/// does.
#[test]
fn a_map_member_runs_on_the_map_and_a_named_argument_runs_its_static_method() {
    assert_eq!(
        body_in(
            "bool run(Calc status, bool flag)",
            "        Map<Calc, int> counts = [:];\n        counts.remove(status);\n        counts.remove(key: Calc.Closed);\n        Map<Calc, int>? maybe = flag ? counts : null;\n        return counts.has(status) && maybe?.get(key: status) == null;\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; enum Calc: string { case Active = 'a'; case Closed = 'c'; }")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "counts"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Map"
                    ARG_LIST
                  ZVAL "Lib.Calc, int"
              CALL
                ZVAL "Sharp\\Internal\\removeKey"
                ARG_LIST
                  VAR
                    ZVAL "counts"
                  VAR
                    ZVAL "status"
              STATIC_CALL
                ZVAL "Sharp\\MapMembers"
                ZVAL "remove"
                ARG_LIST
                  VAR
                    ZVAL "counts"
                  NAMED_ARG
                    ZVAL "key"
                    CLASS_CONST
                      ZVAL "Lib\\Calc"
                      ZVAL "Closed"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Lib.Calc, int"
              ASSIGN
                VAR
                  ZVAL "maybe"
                CONDITIONAL
                  VAR
                    ZVAL "flag"
                  VAR
                    ZVAL "counts"
                  ZVAL null
              RETURN
                AND
                  CALL
                    ZVAL "Sharp\\Internal\\containsKey"
                    ARG_LIST
                      VAR
                        ZVAL "counts"
                      VAR
                        ZVAL "status"
                  BINARY_OP [16]
                    CONDITIONAL [1]
                      BINARY_OP [16]
                        VAR
                          ZVAL "maybe"
                        ZVAL null
                      ZVAL null
                      STATIC_CALL
                        ZVAL "Sharp\\MapMembers"
                        ZVAL "get"
                        ARG_LIST
                          VAR
                            ZVAL "maybe"
                          NAMED_ARG
                            ZVAL "key"
                            VAR
                              ZVAL "status"
                          SHARP_TYPE_ARGS
                            null
                            ZVAL "Lib.Calc, int"
                    ZVAL null
        "#}
    );
}

/// ```php
/// $standings = $given;
/// \Sharp\Internal\add($standings, $status);
/// return $standings;
/// ```
///
/// `List.add` declares its parameter as the `List`'s element type, not a key type, so a case goes in as the case.
#[test]
fn a_backed_enum_value_goes_into_list_add_as_its_case() {
    assert_eq!(
        body_in(
            "List<Calc> run(List<Calc> given, Calc status)",
            "        let standings = given;\n        standings.add(status);\n        return standings;\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; enum Calc: string { case Active = 'a'; case Closed = 'c'; }")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "standings"
                VAR
                  ZVAL "given"
              CALL
                ZVAL "Sharp\\Internal\\add"
                ARG_LIST
                  VAR
                    ZVAL "standings"
                  VAR
                    ZVAL "status"
              RETURN
                VAR
                  ZVAL "standings"
        "#}
    );
}

/// ```php
/// $tags = new \Sharp\Set<string>(["vip", "new"]);
/// $states = new \Sharp\Set<Lib.Calc>([\Lib\Calc::Active, $status]);
/// $names = new \Sharp\Set<string>([\Lib\Calc::upper($name)]);
/// ```
///
/// Spec section 12: a `Set` literal is a new `Set` of its elements, each one as itself, a backed enum case too, made
/// with the type arguments of the `Set` it lands in.
#[test]
fn a_set_literal_is_a_new_set_of_its_elements() {
    assert_eq!(
        body_in(
            "void run(Calc status, string name)",
            "        Set<string> tags = [\"vip\", \"new\"];\n        Set<Calc> states = [Calc.Active, status];\n        Set<string> names = [Calc.upper(name)];\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; enum Calc: string { case Active = 'a'; case Closed = 'c'; public static function upper(string $text): string { return strtoupper($text); } }"
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "vip"
                          null
                        ARRAY_ELEM
                          ZVAL "new"
                          null
                  ZVAL "string"
              ASSIGN
                VAR
                  ZVAL "states"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          CLASS_CONST
                            ZVAL "Lib\\Calc"
                            ZVAL "Active"
                          null
                        ARRAY_ELEM
                          VAR
                            ZVAL "status"
                          null
                  ZVAL "Lib.Calc"
              ASSIGN
                VAR
                  ZVAL "names"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          VERIFY_TYPE_ARGS
                            STATIC_CALL
                              ZVAL "Lib\\Calc"
                              ZVAL "upper"
                              ARG_LIST
                                VAR
                                  ZVAL "name"
                            ZVAL "string"
                            ZVAL "Lib\\Calc::upper()"
                          null
                  ZVAL "string"
        "#}
    );
}

/// ```php
/// $given = …;
/// $named = $given;
/// $sets = [new \Sharp\Set<int>([1, 1]), new \Sharp\Set<int>([2])];
/// \Sharp\Internal\put($named, 'b', new \Sharp\Set<string>(['y']));
/// return $named;
/// ```
///
/// A list literal inside a literal whose elements are declared `Set`s, or written into a `Map` entry declared a
/// `Set`, is that `Set`.
#[test]
fn a_list_literal_inside_a_literal_of_sets_is_a_set() {
    assert_eq!(
        body_in(
            "Map<string, Set<string>> run(Map<string, Set<string>> given)",
            "        let named = given;\n        List<Set<int>> sets = [[1, 1], [2]];\n        named[\"b\"] = [\"y\"];\n        return named;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "given"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#2"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#3"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#2"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#3"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "given"
                                  CALL
                                    ZVAL "array_map"
                                    ARG_LIST
                                      ARROW_FUNC "" @7-7
                                        PARAM_LIST
                                          PARAM
                                            null
                                            ZVAL "element#1"
                                            null
                                            null
                                            null
                                            null
                                        null
                                        CONDITIONAL
                                          CALL
                                            ZVAL "is_array"
                                            ARG_LIST
                                              VAR
                                                ZVAL "element#1"
                                          SHARP_TYPE_ARGS
                                            NEW
                                              ZVAL "Sharp\\Set"
                                              ARG_LIST
                                                VAR
                                                  ZVAL "element#1"
                                            ZVAL "string"
                                          VAR
                                            ZVAL "element#1"
                                        null
                                        null
                                      VAR
                                        ZVAL "given"
                    ZVAL "string, Set<string>"
                  VAR
                    ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "named"
                VAR
                  ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "sets"
                ARRAY [3]
                  ARRAY_ELEM
                    SHARP_TYPE_ARGS
                      NEW
                        ZVAL "Sharp\\Set"
                        ARG_LIST
                          ARRAY [3]
                            ARRAY_ELEM
                              ZVAL 1
                              null
                            ARRAY_ELEM
                              ZVAL 1
                              null
                      ZVAL "int"
                    null
                  ARRAY_ELEM
                    SHARP_TYPE_ARGS
                      NEW
                        ZVAL "Sharp\\Set"
                        ARG_LIST
                          ARRAY [3]
                            ARRAY_ELEM
                              ZVAL 2
                              null
                      ZVAL "int"
                    null
              CALL
                ZVAL "Sharp\\Internal\\put"
                ARG_LIST
                  VAR
                    ZVAL "named"
                  ZVAL "b"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        ARRAY [3]
                          ARRAY_ELEM
                            ZVAL "y"
                            null
                    ZVAL "string"
              RETURN
                VAR
                  ZVAL "named"
        "#}
    );
}

/// ```php
/// $tags = new \Sharp\Set<string>([]);
/// $tags = new \Sharp\Set<string>(["b"]);
/// return $tags;
/// ```
///
/// A list literal assigned to a local declared `Set`, as its initial value or later, is that `Set`.
#[test]
fn a_list_literal_assigned_to_a_set_local_is_a_set() {
    assert_eq!(
        body_in(
            "Set<string> run(bool flag)",
            "        Set<string> tags = [];\n        tags = [\"b\"];\n        return tags;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                  ZVAL "string"
              ASSIGN
                VAR
                  ZVAL "tags"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "b"
                          null
                  ZVAL "string"
              RETURN
                VAR
                  ZVAL "tags"
        "#}
    );
}

/// ```php
/// $branch = new \Sharp\Set<string>([]);
/// if ($flag) { $branch = new \Sharp\Set<string>(["d"]); } else { $branch = new \Sharp\Set<string>(["e"]); }
/// return $branch;
/// ```
///
/// A list literal assigned in either branch of an `if` to a local declared `Set` is that `Set`.
#[test]
fn a_list_literal_assigned_in_each_branch_of_an_if_to_a_set_local_is_a_set() {
    assert_eq!(
        body_in(
            "Set<string> run(bool flag)",
            "        Set<string> branch = [];\n        if (flag) {\n            branch = [\"d\"];\n        } else {\n            branch = [\"e\"];\n        }\n        return branch;\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "branch"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                  ZVAL "string"
              IF
                IF_ELEM
                  VAR
                    ZVAL "flag"
                  STMT_LIST
                    ASSIGN
                      VAR
                        ZVAL "branch"
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "Sharp\\Set"
                          ARG_LIST
                            ARRAY [3]
                              ARRAY_ELEM
                                ZVAL "d"
                                null
                        ZVAL "string"
                IF_ELEM
                  null
                  STMT_LIST
                    ASSIGN
                      VAR
                        ZVAL "branch"
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "Sharp\\Set"
                          ARG_LIST
                            ARRAY [3]
                              ARRAY_ELEM
                                ZVAL "e"
                                null
                        ZVAL "string"
              RETURN
                VAR
                  ZVAL "branch"
        "#}
    );
}

/// ```php
/// $given = \is_array($given) ? new \Sharp\Set<string>($given) : $given;
/// $maybe = $given;
/// $maybe ??= new \Sharp\Set<string>(["c"]);
/// return $maybe;
/// ```
///
/// A list literal that `??=` assigns to a nullable `Set` is that `Set`.
#[test]
fn a_list_literal_that_coalescing_assigns_to_a_nullable_set_is_a_set() {
    assert_eq!(
        body_in(
            "Set<string>? run(Set<string>? given)",
            "        let maybe = given;\n        maybe ??= [\"c\"];\n        return maybe;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "given"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "given"
                    ZVAL "string"
                  VAR
                    ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "maybe"
                VAR
                  ZVAL "given"
              ASSIGN_COALESCE
                VAR
                  ZVAL "maybe"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "c"
                          null
                  ZVAL "string"
              RETURN
                VAR
                  ZVAL "maybe"
        "#}
    );
}

/// ```php
/// $owning = $maybe ?? new \Sharp\Set<string>([]);
/// ```
///
/// A list literal beside a `Set` in `??`, `? :` or a `match` is that `Set`, with no declared type, as it is beside a
/// `Set` in `==`.
#[test]
fn a_list_literal_beside_a_set_in_a_coalesce_a_conditional_or_a_match_is_a_set() {
    assert_eq!(
        body_in(
            "Set<string> run(Set<string>? maybe)",
            "        const owning = maybe ?? [];\n        return owning;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "maybe"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "maybe"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "maybe"
                    ZVAL "string"
                  VAR
                    ZVAL "maybe"
              ASSIGN
                VAR
                  ZVAL "owning"
                COALESCE
                  VAR
                    ZVAL "maybe"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        ARRAY [3]
                    ZVAL "string"
              RETURN
                VAR
                  ZVAL "owning"
        "#}
    );
    assert_eq!(
        body_in(
            "Set<string> run(Set<string> tags, bool flag)",
            "        const owning = flag ? tags : [];\n        return owning;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "tags"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "tags"
                    ZVAL "string"
                  VAR
                    ZVAL "tags"
              ASSIGN
                VAR
                  ZVAL "owning"
                CONDITIONAL
                  VAR
                    ZVAL "flag"
                  VAR
                    ZVAL "tags"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        ARRAY [3]
                    ZVAL "string"
              RETURN
                VAR
                  ZVAL "owning"
        "#}
    );
    assert_eq!(
        body_in(
            "Set<string> run(Set<string> tags, int extra)",
            "        const owning = match (extra) {\n            0 => [],\n            default => tags,\n        };\n        return owning;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "tags"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "tags"
                    ZVAL "string"
                  VAR
                    ZVAL "tags"
              ASSIGN
                VAR
                  ZVAL "owning"
                MATCH
                  ZVAL true
                  MATCH_ARM_LIST
                    MATCH_ARM
                      EXPR_LIST
                        BINARY_OP [16]
                          VAR
                            ZVAL "extra"
                          ZVAL 0
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "Sharp\\Set"
                          ARG_LIST
                            ARRAY [3]
                        ZVAL "string"
                    MATCH_ARM
                      null
                      VAR
                        ZVAL "tags"
              RETURN
                VAR
                  ZVAL "owning"
        "#}
    );
}

/// A list literal beside a `Map` is refused, as it is beside a `Map` in `==`. One beside both a `List` and a `Set`
/// could be either, so it is refused, and the error names the type to write.
#[test]
fn a_list_literal_beside_a_map_or_beside_both_a_list_and_a_set_is_refused_before_lowering() {
    let beside_map = Lowered::with(
        &method_with(
            "Any run(Map<string, int>? given)",
            "        const counts = given ?? [];\n        return counts;\n",
        ),
        &[],
    );
    let beside_both = Lowered::with(
        &method_with(
            "Any run(Set<string> tags, List<string> names, int extra)",
            "        const picked = match (extra) {\n            0 => tags,\n            1 => names,\n            default => [],\n        };\n        return picked;\n",
        ),
        &[],
    );

    assert_eq!(beside_map.diagnostics(), ["9:33 compile error: `[]` is an empty List. An empty Map is written `[:]`."]);
    assert_eq!(beside_map.nodes().len(), 0);
    assert_eq!(
        beside_both.diagnostics(),
        ["12:24 compile error: `[]` could be a `List<string>` or a `Set<string>` here. Declare the one it is, as in \
             `Set<string> values = [];`."]
    );
    assert_eq!(beside_both.nodes().len(), 0);
}

/// ```php
/// $owning = $maybe ?? $fallback;
/// ```
///
/// A `??` or a `match` bound for a `Set` or a `Map` crosses its value only where one of its sides may be a PHP array,
/// spec section 12, as a `? :` does, so a value whose every side holds the object runs with no `is_array` test, as
/// `a_plain_php_call_beside_a_map_in_a_coalesce_a_conditional_or_a_match_is_read_as_the_map` shows of a plain PHP side.
#[test]
fn a_coalesce_or_a_match_bound_for_a_collection_crosses_only_where_a_side_may_be_a_php_array() {
    let sets = "Set<string> run(Set<string>? maybe, Set<string> fallback, int extra)";
    let matched = body_in(
        sets,
        "        Set<string> owning = match (extra) {\n            0 => fallback,\n            default => maybe ?? fallback,\n        };\n        return owning;\n",
        &[],
    );

    assert_eq!(
        body_in(sets, "        Set<string> owning = maybe ?? fallback;\n        return owning;\n", &[]),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "maybe"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "maybe"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "maybe"
                    ZVAL "string"
                  VAR
                    ZVAL "maybe"
              ASSIGN
                VAR
                  ZVAL "fallback"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "fallback"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "fallback"
                    ZVAL "string"
                  VAR
                    ZVAL "fallback"
              ASSIGN
                VAR
                  ZVAL "owning"
                COALESCE
                  VAR
                    ZVAL "maybe"
                  VAR
                    ZVAL "fallback"
              RETURN
                VAR
                  ZVAL "owning"
        "#}
    );
    assert_eq!(matched.matches("ZVAL \"is_array\"\n").count(), 2, "{matched}");
    assert!(!matched.contains("crossing#"), "{matched}");

    let emptied = body_in(sets, "        Set<string> owning = maybe ?? [];\n        return owning;\n", &[]);
    assert!(!emptied.contains("crossing#"), "{emptied}");
    assert_eq!(emptied.matches("ZVAL \"Sharp\\\\Set\"\n").count(), 3, "{emptied}");
}

/// ```php
/// $named = $given ?? \Sharp\Internal\returned(\Lib\Calc::names(), null, '', 'Map<int, string>', 'Lib\Calc::names()');
/// ```
///
/// A plain PHP call on a side of `??`, in a branch of `? :` or in a `match` arm, bound for a `Map`, is read as the
/// `Map` the place declares, spec section 12, as the call bound there alone is, so it keeps the keys plain PHP gave it.
/// It is never renumbered as a `List` with `\array_values`, and the value runs with no `\is_array` test, since the call
/// already gives the object. A plain PHP property beside it, which nothing reads at the `Map` type, still crosses.
#[test]
fn a_plain_php_call_beside_a_map_in_a_coalesce_a_conditional_or_a_match_is_read_as_the_map() {
    let signature = "Map<int, string> run(Map<int, string>? given, bool empty, int extra)";
    let bodies = [
        "        Map<int, string> named = given ?? Calc.names();\n        return named;\n",
        "        Map<int, string> named = empty ? [:] : Calc.names();\n        return named;\n",
        "        Map<int, string> named = match (extra) {\n            0 => [:],\n            default => Calc.names(),\n        };\n        return named;\n",
    ];

    for statements in bodies {
        let lowered = body_in(signature, statements, &[ARRAYS]);

        assert!(!lowered.contains("array_values"), "{lowered}");
        assert!(!lowered.contains("crossing#"), "{lowered}");
        assert_eq!(lowered.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"\n").count(), 1, "{lowered}");
        assert_eq!(lowered.matches("ZVAL \"Map<int, string>\"\n").count(), 1, "{lowered}");
    }
    assert_eq!(
        body_in(signature, bodies[0], &[ARRAYS]),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "given"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                  STATIC_CALL
                    ZVAL "Sharp\\Map"
                    ZVAL "from"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                      ZVAL "int, string"
                  VAR
                    ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "named"
                COALESCE
                  VAR
                    ZVAL "given"
                  CALL
                    ZVAL "Sharp\\Internal\\returned"
                    ARG_LIST
                      STATIC_CALL
                        ZVAL "Lib\\Calc"
                        ZVAL "names"
                        ARG_LIST
                      ZVAL null
                      ZVAL ""
                      ZVAL "Map<int, string>"
                      ZVAL "Lib\\Calc::names()"
              RETURN
                VAR
                  ZVAL "named"
        "#}
    );

    let shelf = (
        "src/App/Tenant/Shelf.php",
        "<?php namespace App\\Tenant; final class Shelf { /** @var array<int, string> */ public array $names = []; }",
    );
    let property = body_in(
        "Map<int, string> run(Map<int, string>? given, Shelf shelf)",
        "        Map<int, string> named = given ?? shelf.names;\n        return named;\n",
        &[shelf],
    );
    assert!(property.contains("ZVAL \"crossing#1\"\n"), "{property}");
}

/// ```php
/// $this->tags = new \Sharp\Set<string>(["c"]);
/// \Report::$shared = new \Sharp\Set<string>(["d"]);
/// $this->hooked = new \Sharp\Set<string>(["e"]);
/// ```
///
/// A list literal assigned to a field, a static field or a property with accessors declared `Set` is that `Set`.
#[test]
fn a_list_literal_assigned_to_a_set_property_is_a_set() {
    let lowered = Lowered::new(
        "class Report\n{\n    private Set<string> tags = [];\n    private static Set<string> shared = [];\n    public Set<string> hooked { get; set; } = [];\n\n    public void run()\n    {\n        this.tags = [\"c\"];\n        Report.shared = [\"d\"];\n        this.hooked = [\"e\"];\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "tags"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "c"
                          null
                  ZVAL "string"
              ASSIGN
                STATIC_PROP
                  ZVAL "Report"
                  ZVAL "shared"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "d"
                          null
                  ZVAL "string"
              ASSIGN
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "hooked"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "e"
                          null
                  ZVAL "string"
        "#}
    );
}

/// ```php
/// public function run(): \Sharp\Set { return new \Sharp\Set<string>(["a"]); }
/// public function short(): \Sharp\Set { return new \Sharp\Set<string>(["b"]); }
/// ```
///
/// A list literal a method declared to return a `Set` returns, from a block or as its expression body, is that `Set`.
#[test]
fn a_list_literal_returned_where_a_set_is_declared_is_a_set() {
    let lowered = Lowered::new(
        "class Report\n{\n    public Set<string> run()\n    {\n        return [\"a\"];\n    }\n\n    public Set<string> short() => [\"b\"];\n}\n",
    );
    let body = |name: &str| lowered.render(lowered.child(lowered.method_named(name), 2));

    assert_eq!(
        body("run"),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "a"
                          null
                  ZVAL "string"
        "#}
    );
    assert_eq!(
        body("short"),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "b"
                          null
                  ZVAL "string"
        "#}
    );
}

/// ```php
/// public function run(\Sharp\Set|array $seed = new \Sharp\Set<string>(["a"])): int { … }
/// ```
///
/// A list literal that is the default of a parameter declared `Set` is that `Set`, made with its type arguments, which
/// the engine takes as a parameter's constant expression, so reflection reads it, spec section 25.
#[test]
fn a_list_literal_default_of_a_set_parameter_is_a_set() {
    let lowered = Lowered::new("class Report\n{\n    public int run(Set<string> seed = [\"a\"]) => seed.count();\n}\n");

    assert_eq!(
        lowered.render(lowered.child(lowered.method_named("run"), 0)),
        indoc! {r#"
            PARAM_LIST
              PARAM
                TYPE_UNION
                  ZVAL "Sharp\\Set"
                  TYPE [7]
                ZVAL "seed"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "a"
                          null
                  ZVAL "string"
                null
                null
                null
              SHARP_TYPE_ARGS
                null
                ZVAL "Set<string>"
        "#}
    );
}

/// ```php
/// $tags = new \Sharp\Set<string>([]);
/// $states = new \Sharp\Set<Lib.Calc>([]);
/// \Sharp\Internal\addKey($tags, $name);
/// ${'argument#1'} = \Lib\Calc::upper($name);
/// \Sharp\Internal\removeKey($tags, ${'argument#1'});
/// \Sharp\Internal\addKey($states, $status);
/// \Sharp\Internal\removeKey($states, \Lib\Calc::Closed);
/// \Sharp\Internal\clear($tags);
/// return \Sharp\Internal\containsKey($tags, $name) && \Sharp\Internal\containsKey($states, $status);
/// ```
///
/// A `Set`'s members are the standard library's, spec section 12, each the engine function of the set's table, which
/// takes the `Set` by reference where it changes it, after an argument that runs code. Each element goes in as itself.
#[test]
fn set_methods_run_on_the_set() {
    assert_eq!(
        body_in(
            "bool run(Calc status, string name)",
            "        Set<string> tags = [];\n        Set<Calc> states = [];\n        tags.add(name);\n        tags.remove(Calc.upper(name));\n        states.add(status);\n        states.remove(Calc.Closed);\n        tags.clear();\n        return tags.contains(name) && states.contains(status);\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; enum Calc: string { case Active = 'a'; case Closed = 'c'; public static function upper(string $text): string { return strtoupper($text); } }"
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                  ZVAL "string"
              ASSIGN
                VAR
                  ZVAL "states"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Set"
                    ARG_LIST
                      ARRAY [3]
                  ZVAL "Lib.Calc"
              CALL
                ZVAL "Sharp\\Internal\\addKey"
                ARG_LIST
                  VAR
                    ZVAL "tags"
                  VAR
                    ZVAL "name"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "argument#1"
                  VERIFY_TYPE_ARGS
                    STATIC_CALL
                      ZVAL "Lib\\Calc"
                      ZVAL "upper"
                      ARG_LIST
                        VAR
                          ZVAL "name"
                    ZVAL "string"
                    ZVAL "Lib\\Calc::upper()"
                CALL
                  ZVAL "Sharp\\Internal\\removeKey"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
                    VAR
                      ZVAL "argument#1"
              CALL
                ZVAL "Sharp\\Internal\\addKey"
                ARG_LIST
                  VAR
                    ZVAL "states"
                  VAR
                    ZVAL "status"
              CALL
                ZVAL "Sharp\\Internal\\removeKey"
                ARG_LIST
                  VAR
                    ZVAL "states"
                  CLASS_CONST
                    ZVAL "Lib\\Calc"
                    ZVAL "Closed"
              CALL
                ZVAL "Sharp\\Internal\\clear"
                ARG_LIST
                  VAR
                    ZVAL "tags"
              RETURN
                AND
                  CALL
                    ZVAL "Sharp\\Internal\\containsKey"
                    ARG_LIST
                      VAR
                        ZVAL "tags"
                      VAR
                        ZVAL "name"
                  CALL
                    ZVAL "Sharp\\Internal\\containsKey"
                    ARG_LIST
                      VAR
                        ZVAL "states"
                      VAR
                        ZVAL "status"
        "#}
    );
}

/// ```php
/// $tags = \is_array($tags) ? new \Sharp\Set<string>($tags) : $tags;
/// $prices = …;
/// $count = \Sharp\Internal\size($tags);
/// $kept = \Sharp\Internal\filterElements($tags, $keep);
/// $priced = \Sharp\Internal\filterEntries($prices, $positive);
/// \Sharp\Internal\any($tags, $keep);
/// return \Sharp\Internal\keys($tags);
/// ```
///
/// A `Set`'s and a `Map`'s members inline to the call their standard library body makes, spec section 12: the engine
/// function a `List` shares, or the one of a table. A `Set`'s `filter` and a `Map`'s keep the type arguments of the
/// one they filter, and a `Set`'s `toList()` is its table's keys.
#[test]
fn set_and_map_methods_are_the_collection_methods_of_their_names() {
    assert_eq!(
        body_in(
            "List<string> run(Set<string> tags, Function<bool(string)> keep, Map<string, int> prices, Function<bool(int)> positive)",
            "        const count = tags.count();\n        const kept = tags.filter(keep);\n        const priced = prices.filter(positive);\n        tags.any(keep);\n        return tags.toList();\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "tags"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "tags"
                    ZVAL "string"
                  VAR
                    ZVAL "tags"
              ASSIGN
                VAR
                  ZVAL "prices"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "prices"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "prices"
                                  VAR
                                    ZVAL "prices"
                    ZVAL "string, int"
                  VAR
                    ZVAL "prices"
              ASSIGN
                VAR
                  ZVAL "count"
                CALL
                  ZVAL "Sharp\\Internal\\size"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
              ASSIGN
                VAR
                  ZVAL "kept"
                CALL
                  ZVAL "Sharp\\Internal\\filterElements"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
                    VAR
                      ZVAL "keep"
              ASSIGN
                VAR
                  ZVAL "priced"
                CALL
                  ZVAL "Sharp\\Internal\\filterEntries"
                  ARG_LIST
                    VAR
                      ZVAL "prices"
                    VAR
                      ZVAL "positive"
              CALL
                ZVAL "Sharp\\Internal\\any"
                ARG_LIST
                  VAR
                    ZVAL "tags"
                  VAR
                    ZVAL "keep"
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\keys"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
        "#}
    );
}

/// ```php
/// return \count($this->lines) + \Sharp\Internal\size($counts);
/// ```
///
/// A `List`'s `count()` is PHP's `count` on the array, and a `Map`'s is the engine's `size` of its table, since PHP's
/// built-ins take a `Map` as the PHP array it crosses into.
#[test]
fn a_list_counts_with_php_count_and_a_map_with_its_size() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public List<int> lines { get; private set; } = [];\n\n    public int run(Map<string, int> counts)\n    {\n        return this.lines.count() + counts.count();\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "counts"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "counts"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "counts"
                                  VAR
                                    ZVAL "counts"
                    ZVAL "string, int"
                  VAR
                    ZVAL "counts"
              RETURN
                BINARY_OP [1]
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "lines"
                  CALL
                    ZVAL "Sharp\\Internal\\size"
                    ARG_LIST
                      VAR
                        ZVAL "counts"
        "#}
    );
}

/// ```php
/// $found = \Sharp\Internal\get($sizes, $extra);
/// $unique = \Sharp\Internal\toSet($sizes, 'int');
/// $copy = $sizes;
/// ```
///
/// Spec section 12: `getOrNull(i)` is the safe read, which gives null past either end, `toSet()` is the `Set` of the
/// elements, each once, with the type argument the call gives, and `toList()` is the list itself, which PHP copies on
/// a write.
#[test]
fn get_or_null_to_set_and_to_list_lower_to_php_on_the_array() {
    assert_eq!(
        body_in(
            "void run(List<int> sizes, int extra)",
            "        let found = sizes.getOrNull(extra);\n        let unique = sizes.toSet();\n        let copy = sizes.toList();\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "found"
                CALL
                  ZVAL "Sharp\\Internal\\get"
                  ARG_LIST
                    VAR
                      ZVAL "sizes"
                    VAR
                      ZVAL "extra"
              ASSIGN
                VAR
                  ZVAL "unique"
                CALL
                  ZVAL "Sharp\\Internal\\toSet"
                  ARG_LIST
                    VAR
                      ZVAL "sizes"
                    ZVAL "int"
              ASSIGN
                VAR
                  ZVAL "copy"
                VAR
                  ZVAL "sizes"
        "#}
    );
}

/// `parse` on a `Class<Object>` runs inlined as `\Sharp\Internal\parseAs($type, $value, false, 'Object,
/// Sharp.ParseError')`: the type arguments of the `Result` the call gives, so the engine makes a
/// `Result<Object, ParseError>` whatever class the value holds.
#[test]
fn parse_on_a_class_object_passes_the_result_type_it_gives() {
    // `ClassMembers.parse` alone, since the rest of `ClassMembers` reads types the test's library doesn't declare.
    let class_members = (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ClassMembers.sharp",
        "namespace Sharp;\n\nimport Sharp.Internal;\n\nextern Internal.parseAs uses none;\n\npublic static class ClassMembers\n{\n    extension<T>(Class<T> type)\n    {\n        public Result<T, ParseError> parse(Any? value)\n            => Internal.parseAs(type, value, false);\n    }\n}\n",
    );
    let code = method_with("void run(Class<Object> type)", "        let parsed = type.parse([:]);\n");
    let standard = [class_members, common::PARSE_LIBRARY[0], common::PARSE_LIBRARY[1], common::PARSE_LIBRARY[2]];
    let body = Lowered::inlining(&code, &[], &standard).body();

    assert!(body.contains(r#"ZVAL "Sharp\\Internal\\parseAs""#), "{body}");
    assert!(body.contains(r#"ZVAL "Object, Sharp.ParseError""#), "{body}");
}

/// ```php
/// $held = \Sharp\Internal\contains($tags, $tag);
/// $at = \Sharp\Internal\indexOf($tags, 'vip');
/// $next = \Sharp\Internal\indexOf($tags, $tag);
/// $found = (($maybe === null) ? null : \Sharp\Internal\contains($maybe, $tag)) ?? false;
/// return $held && $at !== $next && $found && \Sharp\Internal\contains($ratios, $ratio);
/// ```
///
/// Spec section 12's `contains` and `indexOf` are the engine functions of their names, which compare each element by
/// section 19's `==`. `indexOf` gives null where no element is equal. A null-safe search tests its receiver first.
#[test]
fn a_list_search_is_the_engine_function_of_its_name() {
    assert_eq!(
        body_in(
            "bool run(List<string> tags, string tag, List<float> ratios, float ratio, List<string>? maybe)",
            "        const held = tags.contains(tag);\n        const at = tags.indexOf(\"vip\");\n        const next = tags.indexOf(tag);\n        const found = maybe?.contains(tag) ?? false;\n        return held && at != next && found && ratios.contains(ratio);\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "held"
                CALL
                  ZVAL "Sharp\\Internal\\contains"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
                    VAR
                      ZVAL "tag"
              ASSIGN
                VAR
                  ZVAL "at"
                CALL
                  ZVAL "Sharp\\Internal\\indexOf"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
                    ZVAL "vip"
              ASSIGN
                VAR
                  ZVAL "next"
                CALL
                  ZVAL "Sharp\\Internal\\indexOf"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
                    VAR
                      ZVAL "tag"
              ASSIGN
                VAR
                  ZVAL "found"
                COALESCE
                  CONDITIONAL [1]
                    BINARY_OP [16]
                      VAR
                        ZVAL "maybe"
                      ZVAL null
                    ZVAL null
                    CALL
                      ZVAL "Sharp\\Internal\\contains"
                      ARG_LIST
                        VAR
                          ZVAL "maybe"
                        VAR
                          ZVAL "tag"
                  ZVAL false
              RETURN
                AND
                  AND
                    AND
                      VAR
                        ZVAL "held"
                      BINARY_OP [17]
                        VAR
                          ZVAL "at"
                        VAR
                          ZVAL "next"
                    VAR
                      ZVAL "found"
                  CALL
                    ZVAL "Sharp\\Internal\\contains"
                    ARG_LIST
                      VAR
                        ZVAL "ratios"
                      VAR
                        ZVAL "ratio"
        "#}
    );
}

/// ```php
/// $x = 1;
/// return \Sharp\Internal\contains(\Sharp\Internal\returned($this->bump($xs), $this, 'bump', …), $this->n)
///     && \Sharp\Internal\indexOf(\App\Tenant\Report::pick($xs, $x = 2), $x) === 0
///     && [${'receiver#1'} = $this->bumped(), ${'argument#2'} = $this->n,
///         \Sharp\Internal\remove(${'receiver#1'}->items, ${'argument#2'})][2];
///
/// return \Sharp\Internal\containsKey($this->bumped()->counts, $this->n)
///     && [${'receiver#1'} = $this->bumped(), ${'argument#2'} = $this->n,
///         \Sharp\Internal\removeKey(${'receiver#1'}->counts, ${'argument#2'})][2];
/// ```
///
/// A search runs its receiver before its value, as the call runs it: the engine function takes the list first, so
/// `this.bump(xs)` changes `this.n` before `contains` reads it, `Report.pick(xs, x = 2)` assigns `x` before `indexOf`
/// reads it, and `this.bumped()`, held once for the place `remove` changes, changes `this.n` before `remove` reads it.
/// The value `remove` takes runs next, before the place is taken by reference. A `Map`'s `has` and `remove` take the
/// `Map` first the same way.
#[test]
fn a_search_runs_its_receiver_before_its_value() {
    assert_eq!(
        Lowered::new(
            "namespace App.Tenant;\n\nclass Report\n{\n    private int n = 1;\n\n    public List<int> items { get; set; } = [];\n\n    public List<int> bump(List<int> xs)\n    {\n        this.n = this.n + 1;\n        return xs;\n    }\n\n    public Report bumped()\n    {\n        this.n = this.n + 1;\n        return this;\n    }\n\n    public static List<int> pick(List<int> xs, int ignored) => xs;\n\n    public bool run(List<int> xs)\n    {\n        let x = 1;\n        return this.bump(xs).contains(this.n) && Report.pick(xs, x = 2).indexOf(x) == 0 && this.bumped().items.remove(this.n);\n    }\n}\n"
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "x"
                ZVAL 1
              RETURN
                AND
                  AND
                    CALL
                      ZVAL "Sharp\\Internal\\contains"
                      ARG_LIST
                        CALL
                          ZVAL "Sharp\\Internal\\returned"
                          ARG_LIST
                            METHOD_CALL
                              VAR
                                ZVAL "this"
                              ZVAL "bump"
                              ARG_LIST
                                VAR
                                  ZVAL "xs"
                            VAR
                              ZVAL "this"
                            ZVAL "bump"
                            ZVAL "List<int>, List<Any?>"
                            ZVAL "App.Tenant.Report.bump()"
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "n"
                    BINARY_OP [16]
                      CALL
                        ZVAL "Sharp\\Internal\\indexOf"
                        ARG_LIST
                          STATIC_CALL
                            ZVAL "App\\Tenant\\Report"
                            ZVAL "pick"
                            ARG_LIST
                              VAR
                                ZVAL "xs"
                              ASSIGN
                                VAR
                                  ZVAL "x"
                                ZVAL 2
                          VAR
                            ZVAL "x"
                      ZVAL 0
                  DIM
                    ARRAY [3]
                      ARRAY_ELEM
                        ASSIGN
                          VAR
                            ZVAL "receiver#1"
                          METHOD_CALL
                            VAR
                              ZVAL "this"
                            ZVAL "bumped"
                            ARG_LIST
                        null
                      ARRAY_ELEM
                        ASSIGN
                          VAR
                            ZVAL "argument#2"
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "n"
                        null
                      ARRAY_ELEM
                        CALL
                          ZVAL "Sharp\\Internal\\remove"
                          ARG_LIST
                            PROP
                              VAR
                                ZVAL "receiver#1"
                              ZVAL "items"
                            VAR
                              ZVAL "argument#2"
                        null
                    ZVAL 2
        "#}
    );
    assert_eq!(
        Lowered::new(
            "namespace App.Tenant;\n\nclass Report\n{\n    private int n = 1;\n\n    public Map<int, int> counts { get; set; } = [:];\n\n    public Report bumped()\n    {\n        this.n = this.n + 1;\n        return this;\n    }\n\n    public bool run()\n    {\n        return this.bumped().counts.has(this.n) && this.bumped().counts.remove(this.n);\n    }\n}\n"
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                AND
                  CALL
                    ZVAL "Sharp\\Internal\\containsKey"
                    ARG_LIST
                      PROP
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "bumped"
                          ARG_LIST
                        ZVAL "counts"
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "n"
                  DIM
                    ARRAY [3]
                      ARRAY_ELEM
                        ASSIGN
                          VAR
                            ZVAL "receiver#1"
                          METHOD_CALL
                            VAR
                              ZVAL "this"
                            ZVAL "bumped"
                            ARG_LIST
                        null
                      ARRAY_ELEM
                        ASSIGN
                          VAR
                            ZVAL "argument#2"
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "n"
                        null
                      ARRAY_ELEM
                        CALL
                          ZVAL "Sharp\\Internal\\removeKey"
                          ARG_LIST
                            PROP
                              VAR
                                ZVAL "receiver#1"
                              ZVAL "counts"
                            VAR
                              ZVAL "argument#2"
                        null
                    ZVAL 2
        "#}
    );
}

/// ```php
/// $last = @\array_last(\Sharp\Internal\nonEmpty($sizes));
/// return $last + @\array_last(\Sharp\Internal\nonEmpty($this->make()));
/// ```
///
/// `last()` is the last element, and throws `OutOfRangeException` on an empty list, as Kotlin's `last()` throws.
/// `Sharp\Internal\nonEmpty` throws on an empty list rather than `\array_last` giving null, which a `List<int?>` may
/// hold last, and the receiver runs once. Its result is no generic call's to check: the list's elements are checked.
/// `Report` is `final`, so no override replaces `make` and its call reads no result of plain PHP.
#[test]
fn last_is_the_last_element_and_throws_on_an_empty_list() {
    assert_eq!(
        Lowered::new(
            "namespace App.Tenant;\n\nfinal class Report\n{\n    public List<int> make() => [1];\n\n    public int run(List<int> sizes)\n    {\n        const last = sizes.last();\n        return last + this.make().last();\n    }\n}\n"
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "last"
                SILENCE
                  CALL
                    ZVAL "array_last"
                    ARG_LIST
                      CALL
                        ZVAL "Sharp\\Internal\\nonEmpty"
                        ARG_LIST
                          VAR
                            ZVAL "sizes"
              RETURN
                BINARY_OP [1]
                  VAR
                    ZVAL "last"
                  SILENCE
                    CALL
                      ZVAL "array_last"
                      ARG_LIST
                        CALL
                          ZVAL "Sharp\\Internal\\nonEmpty"
                          ARG_LIST
                            METHOD_CALL
                              VAR
                                ZVAL "this"
                              ZVAL "make"
                              ARG_LIST
        "#}
    );
}

/// ```php
/// $stock = \is_array($stock) ? new \Sharp\Set<string>($stock) : $stock;
/// $held = $listed ? $names : $stock;
/// return (\is_array($held) ? \Sharp\Internal\contains($held, 'tea') : \Sharp\Internal\containsKey($held, 'tea'))
///     && (\is_array($held) ? \count($held) : \Sharp\Internal\size($held)) > 0;
/// ```
///
/// A member a `List` shares with a `Map` or a `Set` runs on a value that may be either, spec section 12: the `List`'s
/// member when the value is an array, and the other collection's member otherwise, each as its own call runs it.
#[test]
fn a_shared_list_method_on_a_value_that_may_be_another_collection_tests_for_the_list() {
    assert_eq!(
        Lowered::new(
            "namespace App.Tenant;\n\nclass Report\n{\n    public bool run(bool listed, List<string> names, Set<string> stock)\n    {\n        let held = listed ? names : stock;\n        return held.contains(\"tea\") && held.count() > 0;\n    }\n}\n"
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "stock"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "stock"
                    ZVAL "string"
                  VAR
                    ZVAL "stock"
              ASSIGN
                VAR
                  ZVAL "held"
                CONDITIONAL
                  VAR
                    ZVAL "listed"
                  VAR
                    ZVAL "names"
                  VAR
                    ZVAL "stock"
              RETURN
                AND
                  CONDITIONAL [1]
                    CALL
                      ZVAL "is_array"
                      ARG_LIST
                        VAR
                          ZVAL "held"
                    CALL
                      ZVAL "Sharp\\Internal\\contains"
                      ARG_LIST
                        VAR
                          ZVAL "held"
                        ZVAL "tea"
                    CALL
                      ZVAL "Sharp\\Internal\\containsKey"
                      ARG_LIST
                        VAR
                          ZVAL "held"
                        ZVAL "tea"
                  GREATER
                    CONDITIONAL [1]
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          VAR
                            ZVAL "held"
                      CALL
                        ZVAL "count"
                        ARG_LIST
                          VAR
                            ZVAL "held"
                      CALL
                        ZVAL "Sharp\\Internal\\size"
                        ARG_LIST
                          VAR
                            ZVAL "held"
                    ZVAL 0
        "#}
    );
    // A receiver that runs something runs once, before an argument that runs something:
    // `[$receiver#1 = $this->listed() ? $this->names : $this->stock, [$argument#2 = $this->wanted(), …][1]][1]`.
    let run = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private List<string> names = [];\n\n    private Set<string> stock = [];\n\n    public bool listed() => true;\n\n    public string wanted() => \"tea\";\n\n    public bool run() => (this.listed() ? this.names : this.stock).contains(this.wanted());\n}\n",
    )
    .body_of("run");
    let (receiver, argument) = (run.find(r##"ZVAL "receiver#1""##), run.find(r##"ZVAL "argument#2""##));
    assert!(receiver.is_some() && receiver < argument, "{run}");
    assert_eq!(run.matches(r#"ZVAL "listed""#).count(), 1, "{run}");
    // A change passes the place, the local, to both, and a named argument goes by its name to both, which then run as
    // static calls with the type arguments of their own kind.
    let body = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public bool run(bool listed, List<string> names, Set<string> stock)\n    {\n        let held = listed ? names : stock;\n        held.add(\"tea\");\n        return held.contains(value: \"tea\");\n    }\n}\n",
    )
    .body();
    let changes = &body[body.find("  CONDITIONAL [1]").expect("the change")..];
    assert_eq!(
        format!("STMT_LIST\n{changes}"),
        indoc! {r#"
            STMT_LIST
              CONDITIONAL [1]
                CALL
                  ZVAL "is_array"
                  ARG_LIST
                    VAR
                      ZVAL "held"
                CALL
                  ZVAL "Sharp\\Internal\\add"
                  ARG_LIST
                    VAR
                      ZVAL "held"
                    ZVAL "tea"
                CALL
                  ZVAL "Sharp\\Internal\\addKey"
                  ARG_LIST
                    VAR
                      ZVAL "held"
                    ZVAL "tea"
              RETURN
                CONDITIONAL [1]
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                  STATIC_CALL
                    ZVAL "Sharp\\ListMembers"
                    ZVAL "contains"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                      NAMED_ARG
                        ZVAL "value"
                        ZVAL "tea"
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "string"
                  STATIC_CALL
                    ZVAL "Sharp\\SetMembers"
                    ZVAL "contains"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                      NAMED_ARG
                        ZVAL "value"
                        ZVAL "tea"
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "string"
        "#}
    );
    assert_eq!(run.matches(r#"ZVAL "wanted""#).count(), 1, "{run}");
}

/// ```php
/// $counts = new \Sharp\Map<string, int>();
/// \Sharp\Internal\removeKey($counts, $key);
/// return $counts;
/// ```
///
/// Spec section 12: the empty literal `[:]` a `Map` local holds leaves it a `Map`, so `remove` is the `Map`'s member,
/// though an empty array the checker cannot place resolves to the `List`'s.
#[test]
fn an_empty_map_local_runs_the_maps_remove() {
    assert_eq!(
        body_in(
            "Map<string, int> run(string key)",
            "        Map<string, int> counts = [:];\n        counts.remove(key);\n        return counts;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "counts"
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Map"
                    ARG_LIST
                  ZVAL "string, int"
              CALL
                ZVAL "Sharp\\Internal\\removeKey"
                ARG_LIST
                  VAR
                    ZVAL "counts"
                  VAR
                    ZVAL "key"
              RETURN
                VAR
                  ZVAL "counts"
        "#}
    );
}

/// ```php
/// return \is_array($held) ? \count($held)
///     : ($held instanceof \Sharp\Map ? \Sharp\Internal\size($held)
///         : ($held instanceof \Sharp\Set ? \Sharp\Internal\size($held) : $held->count()));
/// ```
///
/// Spec section 12: a member of a value that may be any collection or an object tests the kind the value holds, a
/// `List` as an array and a `Map` and a `Set` as the object each runs as, and runs that kind's member, or the object's
/// own method by an ordinary method call.
#[test]
fn a_member_of_a_value_that_may_be_any_collection_or_an_object_tests_each_kind() {
    let body = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int count() => 7;\n\n    public int run(int pick, List<int> items, Map<string, int> counts, Set<int> tags)\n    {\n        let held = pick == 0 ? items : (pick == 1 ? counts : (pick == 2 ? tags : this));\n        return held.count();\n    }\n}\n",
    )
    .body_of("run");
    let returned = &body[body.find("  RETURN").expect("the return")..];

    assert_eq!(
        format!("STMT_LIST\n{returned}"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL [1]
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                  CONDITIONAL [1]
                    INSTANCEOF
                      VAR
                        ZVAL "held"
                      ZVAL "Sharp\\Map"
                    CALL
                      ZVAL "Sharp\\Internal\\size"
                      ARG_LIST
                        VAR
                          ZVAL "held"
                    CONDITIONAL [1]
                      INSTANCEOF
                        VAR
                          ZVAL "held"
                        ZVAL "Sharp\\Set"
                      CALL
                        ZVAL "Sharp\\Internal\\size"
                        ARG_LIST
                          VAR
                            ZVAL "held"
                      METHOD_CALL
                        VAR
                          ZVAL "held"
                        ZVAL "count"
                        ARG_LIST
        "#}
    );

    // The object's own method takes the arguments as the members do, a named one by its name.
    let body = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public bool contains(int value) => value == 7;\n\n    public bool run(bool boxed, Set<int> tags, int wanted)\n    {\n        let held = boxed ? this : tags;\n        return held.contains(value: wanted);\n    }\n}\n",
    )
    .body_of("run");
    let own = &body[body.find("METHOD_CALL").expect("the object's own method")..];

    assert_eq!(own.matches("NAMED_ARG").count(), 1, "{body}");
    assert!(own.contains(r#"ZVAL "value""#) && own.contains(r#"ZVAL "wanted""#), "{body}");
}

/// ```php
/// return \count([$receiver#1 = ($listed ? $items : $names),
///         \is_array($receiver#1) ? $receiver#1 : \Sharp\Internal\Sequence::from($receiver#1)->toList()][1])
///     + \count([$receiver#1 = ($listed ? $this : $names), $receiver#1 instanceof \App\Tenant\Report
///         ? \Sharp\Internal\returned($receiver#1->toList(), $receiver#1, 'tolist', 'List<int>, List<Any?>', …)
///         : \Sharp\Internal\Sequence::from($receiver#1)->toList()][1]);
/// ```
///
/// Spec section 12: a member of a value that may be a `List` or an `Iterable` runs the `List`'s member on a PHP array
/// and the `Iterable`'s on any other value, last, since an `Iterable` may be any value a loop reads. An object that runs
/// its own method is told apart by its class before the `Iterable`'s member, since an `Iterable` may be an object too.
/// An override may replace the object's own method, so it reads its result as its own type declares it.
#[test]
fn a_member_of_a_value_that_may_be_a_generic_object_or_an_iterable_reads_the_object_s_result_as_the_call_types_it() {
    let body = Lowered::with(
        "namespace App.Tenant;\n\nfinal class Report\n{\n    public int run(bool boxed, Box<int> box, Iterable<string> names) => (boxed ? box : names).toList().count();\n}\n",
        &[(
            "src/App/Tenant/Box.sharp",
            "namespace App.Tenant;\n\npublic class Box<T>\n{\n    public Box() { }\n\n    public List<T> toList() => [];\n}\n",
        )],
    )
    .body_of("run");

    // `List<T>` names the class's type parameter, which the caller's frame doesn't spell, so the call's type is read.
    assert!(body.contains("ZVAL \"List<int|string>, List<Any?>\"\n"), "{body}");
    assert!(body.contains("ZVAL \"App.Tenant.Box.toList()\"\n"), "{body}");
}

#[test]
fn a_member_of_a_value_that_may_be_a_list_or_an_iterable_runs_the_iterable_s_last() {
    let body = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public List<int> toList() => [];\n\n    public int run(bool listed, List<int> items, Iterable<string> names) => (listed ? items : names).toList().count() + (listed ? this : names).toList().count();\n}\n",
    )
    .body_of("run");

    assert_eq!(
        body,
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      DIM
                        ARRAY [3]
                          ARRAY_ELEM
                            ASSIGN
                              VAR
                                ZVAL "receiver#1"
                              CONDITIONAL [1]
                                VAR
                                  ZVAL "listed"
                                VAR
                                  ZVAL "items"
                                VAR
                                  ZVAL "names"
                            null
                          ARRAY_ELEM
                            CONDITIONAL [1]
                              CALL
                                ZVAL "is_array"
                                ARG_LIST
                                  VAR
                                    ZVAL "receiver#1"
                              VAR
                                ZVAL "receiver#1"
                              METHOD_CALL
                                STATIC_CALL
                                  ZVAL "Sharp\\Internal\\Sequence"
                                  ZVAL "from"
                                  ARG_LIST
                                    VAR
                                      ZVAL "receiver#1"
                                ZVAL "toList"
                                ARG_LIST
                            null
                        ZVAL 1
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      DIM
                        ARRAY [3]
                          ARRAY_ELEM
                            ASSIGN
                              VAR
                                ZVAL "receiver#1"
                              CONDITIONAL [1]
                                VAR
                                  ZVAL "listed"
                                VAR
                                  ZVAL "this"
                                VAR
                                  ZVAL "names"
                            null
                          ARRAY_ELEM
                            CONDITIONAL [1]
                              INSTANCEOF
                                VAR
                                  ZVAL "receiver#1"
                                ZVAL "App\\Tenant\\Report"
                              CALL
                                ZVAL "Sharp\\Internal\\returned"
                                ARG_LIST
                                  METHOD_CALL
                                    VAR
                                      ZVAL "receiver#1"
                                    ZVAL "toList"
                                    ARG_LIST
                                  VAR
                                    ZVAL "receiver#1"
                                  ZVAL "toList"
                                  ZVAL "List<int>, List<Any?>"
                                  ZVAL "App.Tenant.Report.toList()"
                              METHOD_CALL
                                STATIC_CALL
                                  ZVAL "Sharp\\Internal\\Sequence"
                                  ZVAL "from"
                                  ARG_LIST
                                    VAR
                                      ZVAL "receiver#1"
                                ZVAL "toList"
                                ARG_LIST
                            null
                        ZVAL 1
    "#}
    );
}

/// An object that runs its own method beside an `Iterable`'s member is told apart by its own class, once each, as
/// `$held instanceof \App\Crate || $held instanceof \App\High || $held instanceof \App\Low`, though `Low` and `High`
/// inherit `Shelf`'s, since a trait may declare the method too, and no value is an instance of a trait.
#[test]
fn an_object_of_several_classes_beside_an_iterable_is_told_apart_by_each_class_once() {
    let code = "namespace App;\n\nclass Report\n{\n    public int run(int pick, Low low, High high, Crate crate, Iterable<int> names) => (pick == 0 ? low : (pick == 1 ? high : (pick == 2 ? crate : names))).toList().count();\n}\n";
    let classes = [
        ("src/App/Shelf.sharp", "namespace App;\n\nclass Shelf\n{\n    public List<int> toList() => [];\n}\n"),
        ("src/App/Low.sharp", "namespace App;\n\nclass Low : Shelf\n{\n}\n"),
        ("src/App/High.sharp", "namespace App;\n\nclass High : Shelf\n{\n}\n"),
        ("src/App/Crate.sharp", "namespace App;\n\nclass Crate\n{\n    public List<int> toList() => [1];\n}\n"),
    ];
    let body = Lowered::with(code, &classes).body_of("run");

    assert_eq!(body.matches("INSTANCEOF").count(), 3, "{body}");
    assert_eq!(body.matches("OR\n").count(), 2, "{body}");
    for class in [r#"ZVAL "App\\Crate""#, r#"ZVAL "App\\High""#, r#"ZVAL "App\\Low""#] {
        assert!(body.contains(class), "{class} in {body}");
    }
    assert!(!body.contains(r#"ZVAL "App\\Shelf""#), "{body}");
}

/// ```php
/// return [$argument#1 = fn ($value) => 1, \is_array($held) ? \Sharp\Internal\associateBy($held, $argument#1, 'int, int')
///     : \Sharp\Internal\associateBy($held, $argument#1, 'int, string')][1];
/// ```
///
/// Spec section 12: each kind's member a value that may be a `List` or a `Map` runs makes the `Map` its own call on that
/// kind makes, of the type arguments the checker inferred for it, not of the union of both.
#[test]
fn a_member_of_each_kind_makes_the_map_of_its_own_type() {
    let body = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public Any run(bool listed, List<int> items, Map<string, string> names)\n    {\n        let held = listed ? items : names;\n        return held.associateBy(value => 1);\n    }\n}\n",
    )
    .body_of("run");

    assert_eq!(body.matches(r#"ZVAL "Sharp\\Internal\\associateBy""#).count(), 2, "{body}");
    assert_eq!(body.matches(r#"ZVAL "int, int""#).count(), 1, "{body}");
    assert_eq!(body.matches(r#"ZVAL "int, string""#).count(), 1, "{body}");
}

/// Spec section 12: a null-safe member of a value that may be a `List`, a `Set` or null skips the null as the chain's
/// test, and runs the member of the kind the value holds.
#[test]
fn a_null_safe_member_of_a_value_that_may_be_either_collection_tests_null_then_each_kind() {
    let body = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int? run(bool listed, bool missing, List<int> items, Set<int> tags)\n    {\n        let held = missing ? null : (listed ? items : tags);\n        return held?.count();\n    }\n}\n",
    )
    .body_of("run");
    let returned = &body[body.find("  RETURN").expect("the return")..];

    assert_eq!(
        format!("STMT_LIST\n{returned}"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "held"
                    ZVAL null
                  ZVAL null
                  CONDITIONAL [1]
                    CALL
                      ZVAL "is_array"
                      ARG_LIST
                        VAR
                          ZVAL "held"
                    CALL
                      ZVAL "count"
                      ARG_LIST
                        VAR
                          ZVAL "held"
                    CALL
                      ZVAL "Sharp\\Internal\\size"
                      ARG_LIST
                        VAR
                          ZVAL "held"
        "#}
    );
}

/// ```php
/// return @\max(\Sharp\Internal\nonEmpty($sizes)) + @\max(\Sharp\Internal\nonEmpty($this->make()));
/// ```
///
/// A `List<int>`'s `max()` and `min()` are its largest and smallest element, PHP's `\max` and `\min` on the array,
/// and throw `OutOfRangeException` on an empty list, as `last()` does, where PHP's throw a `ValueError`:
/// `Sharp\Internal\nonEmpty` gives the list it takes, and throws on an empty one. The receiver runs once. `Report` is
/// `final`, so no override replaces `make`.
#[test]
fn max_and_min_are_the_largest_and_smallest_element_and_throw_on_an_empty_list() {
    for method in ["max", "min"] {
        assert_eq!(
            Lowered::new(&format!(
                "namespace App.Tenant;\n\nfinal class Report\n{{\n    public List<int> make() => [1];\n\n    public int run(List<int> sizes) => sizes.{method}() + this.make().{method}();\n}}\n"
            ))
            .body(),
            format!(
                indoc! {r#"
                    STMT_LIST
                      RETURN
                        BINARY_OP [1]
                          SILENCE
                            CALL
                              ZVAL "{method}"
                              ARG_LIST
                                CALL
                                  ZVAL "Sharp\\Internal\\nonEmpty"
                                  ARG_LIST
                                    VAR
                                      ZVAL "sizes"
                          SILENCE
                            CALL
                              ZVAL "{method}"
                              ARG_LIST
                                CALL
                                  ZVAL "Sharp\\Internal\\nonEmpty"
                                  ARG_LIST
                                    METHOD_CALL
                                      VAR
                                        ZVAL "this"
                                      ZVAL "make"
                                      ARG_LIST
                "#},
                method = method
            ),
            "{method}"
        );
    }
}

/// ```php
/// $tags = $names;
/// $prices = $costs;
/// \Sharp\Internal\insert($tags, 0, 'a');
/// $removed = \Sharp\Internal\remove($tags, 'a');
/// \Sharp\Internal\clear($tags);
/// return $removed && \Sharp\Internal\remove($prices, $price);
/// ```
///
/// Spec section 12's changes to a `List` write it back where it lives: each is the engine function of its name, which
/// takes the list by reference. `remove(value)` removes the first element `==` the value, by spec section 19's `==`
/// of the element type, as `Money`'s `operator ==`, renumbers the list and gives whether it removed one.
#[test]
fn list_insert_remove_and_clear_change_the_list_where_it_lives() {
    assert_eq!(
        ledger_body(
            "bool run(List<string> names, List<Money> costs, Money price)",
            "        let tags = names;\n        let prices = costs;\n        tags.insert(0, \"a\");\n        const removed = tags.remove(\"a\");\n        tags.clear();\n        return removed && prices.remove(price);\n"
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                VAR
                  ZVAL "names"
              ASSIGN
                VAR
                  ZVAL "prices"
                VAR
                  ZVAL "costs"
              CALL
                ZVAL "Sharp\\Internal\\insert"
                ARG_LIST
                  VAR
                    ZVAL "tags"
                  ZVAL 0
                  ZVAL "a"
              ASSIGN
                VAR
                  ZVAL "removed"
                CALL
                  ZVAL "Sharp\\Internal\\remove"
                  ARG_LIST
                    VAR
                      ZVAL "tags"
                    ZVAL "a"
              CALL
                ZVAL "Sharp\\Internal\\clear"
                ARG_LIST
                  VAR
                    ZVAL "tags"
              RETURN
                AND
                  VAR
                    ZVAL "removed"
                  CALL
                    ZVAL "Sharp\\Internal\\remove"
                    ARG_LIST
                      VAR
                        ZVAL "prices"
                      VAR
                        ZVAL "price"
        "#}
    );
}

/// ```php
/// $stock = …;
/// (\array_key_exists(0, $this->grid) ? \Sharp\Internal\clear($this->grid[0]) : throw new \OutOfRangeException('Undefined array key ' . 0));
/// (\array_key_exists(0, $this->sets) ? \Sharp\Internal\addKey($this->sets[0], 4) : throw …);
/// (\array_key_exists(0, $this->maps) ? \Sharp\Internal\put($this->maps[0], 'c', 3) : throw …);
/// (\array_key_exists(0, $this->maps) ? \Sharp\Internal\get($this->maps[0], 'd')
///     ?? (\array_key_exists(0, $this->maps) ? \Sharp\Internal\put($this->maps[0], 'd', 4) : throw …) : throw …);
/// ${'index#1'} = $this->next();
/// (\array_key_exists(${'index#1'}, $this->grid) ? \Sharp\Internal\remove($this->grid[${'index#1'}], 2)
///     : throw new \OutOfRangeException('Undefined array key ' . ${'index#1'}));
/// return ((${'nullsafe#1'} = $stock['a'] ?? null) === null) ? null : \count(${'nullsafe#1'});
/// ```
///
/// Spec section 12 makes a `List` index a place. A member that changes an element, of a `List` or a `Set`, takes the
/// element by reference where it exists, since PHP's write to a missing one would add it, and a write into a `Map`
/// element is the `Map`'s `set` there, whose `??=` writes only for a missing key. An index that runs something is held
/// in a hidden variable, so it runs once. A null-safe call reads a missing `Map` key as null. A parameter first
/// renumbers each `List` a `Map` holds.
#[test]
fn a_change_through_a_list_index_runs_a_collection_method_on_the_index() {
    assert_eq!(
        Lowered::with(
            "namespace App.Tenant;\n\npublic class Report\n{\n    private List<List<int>> grid = [[1, 2]];\n\n    private List<Set<int>> sets = [[1]];\n\n    private List<Map<string, int>> maps = [[\"c\": 1]];\n\n    public int? run(Map<string, List<int>> stock)\n    {\n        this.grid[0].clear();\n        this.sets[0].add(4);\n        this.maps[0][\"c\"] = 3;\n        this.maps[0][\"d\"] ??= 4;\n        this.grid[this.next()].remove(2);\n        return stock[\"a\"]?.count();\n    }\n\n    private int next()\n    {\n        return 0;\n    }\n}\n",
            &[]
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "stock"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @11-11
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#2"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#3"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#2"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#3"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "stock"
                                  CALL
                                    ZVAL "array_map"
                                    ARG_LIST
                                      ARROW_FUNC "" @11-11
                                        PARAM_LIST
                                          PARAM
                                            null
                                            ZVAL "element#1"
                                            null
                                            null
                                            null
                                            null
                                        null
                                        CONDITIONAL
                                          CALL
                                            ZVAL "is_array"
                                            ARG_LIST
                                              VAR
                                                ZVAL "element#1"
                                          CALL
                                            ZVAL "array_values"
                                            ARG_LIST
                                              VAR
                                                ZVAL "element#1"
                                          VAR
                                            ZVAL "element#1"
                                        null
                                        null
                                      VAR
                                        ZVAL "stock"
                    ZVAL "string, List<int>"
                  VAR
                    ZVAL "stock"
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 0
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "grid"
                CALL
                  ZVAL "Sharp\\Internal\\clear"
                  ARG_LIST
                    DIM
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "grid"
                      ZVAL 0
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 0
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 0
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "sets"
                CALL
                  ZVAL "Sharp\\Internal\\addKey"
                  ARG_LIST
                    DIM
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "sets"
                      ZVAL 0
                    ZVAL 4
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 0
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 0
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "maps"
                CALL
                  ZVAL "Sharp\\Internal\\put"
                  ARG_LIST
                    DIM
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "maps"
                      ZVAL 0
                    ZVAL "c"
                    ZVAL 3
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 0
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 0
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "maps"
                COALESCE
                  CALL
                    ZVAL "Sharp\\Internal\\get"
                    ARG_LIST
                      DIM
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "maps"
                        ZVAL 0
                      ZVAL "d"
                  CONDITIONAL [1]
                    CALL
                      ZVAL "array_key_exists"
                      ARG_LIST
                        ZVAL 0
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "maps"
                    CALL
                      ZVAL "Sharp\\Internal\\put"
                      ARG_LIST
                        DIM
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "maps"
                          ZVAL 0
                        ZVAL "d"
                        ZVAL 4
                    THROW
                      NEW
                        ZVAL "OutOfRangeException"
                        ARG_LIST
                          BINARY_OP [8]
                            ZVAL "Undefined array key "
                            ZVAL 0
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 0
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "index#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "next"
                    ARG_LIST
                CONDITIONAL [1]
                  CALL
                    ZVAL "array_key_exists"
                    ARG_LIST
                      VAR
                        ZVAL "index#1"
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "grid"
                  CALL
                    ZVAL "Sharp\\Internal\\remove"
                    ARG_LIST
                      DIM
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "grid"
                        VAR
                          ZVAL "index#1"
                      ZVAL 2
                  THROW
                    NEW
                      ZVAL "OutOfRangeException"
                      ARG_LIST
                        BINARY_OP [8]
                          ZVAL "Undefined array key "
                          VAR
                            ZVAL "index#1"
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      COALESCE
                        DIM
                          VAR
                            ZVAL "stock"
                          ZVAL "a"
                        ZVAL null
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "nullsafe#1"
        "#}
    );
}

/// ```php
/// $maybe = $given;
/// (\array_key_exists(1, $maybe) ? (($maybe[1] === null) ? null : \Sharp\Internal\insert($maybe[1], 0, 6)) : throw …);
/// ${'receiver#1'} = $this->held;
/// ${'kept#2'} = ${'receiver#1'};
/// (\array_key_exists(0, ${'receiver#1'}) ? … : throw …);
/// ${'receiver#1'} === ${'kept#2'} || ($this->held = ${'receiver#1'});
/// ((${'nullsafe#1'} = $maybe[0]) === null) ? null : \Sharp\Internal\entries(${'nullsafe#1'}, 'int, int');
/// (\array_key_exists(2, $maybe) ? (($maybe[2] === null) ? null : \Sharp\Internal\clear($maybe[2])) : throw …);
/// return ((${'nullsafe#1'} = $maybe[3]) === null) ? null : \Sharp\Internal\contains(${'nullsafe#1'}, 4);
/// ```
///
/// Spec section 12 makes a `List` index a place, so a change after `?.` on one runs on the index itself, as a change
/// without `?.` does, and reaches the element the list stores, here a local's and a hooked property's, which PHP gives
/// no reference to, so the change runs on its value and its `set` stores it back once it changed. A missing index
/// throws, so `?.` skips only a null element. A read after `?.` tests the element it holds first.
#[test]
fn a_null_safe_change_through_a_list_index_runs_on_the_index() {
    assert_eq!(
        child_body(
            "bool? run(List<List<int>?> given)",
            "        let maybe = given;\n        maybe[1]?.insert(0, 6);\n        this.held[0]?.add(7);\n        maybe[0]?.entries();\n        maybe[2]?.clear();\n        return maybe[3]?.contains(4);\n",
            "<?php namespace App\\Tenant; class Base { /** @var list<list<int>|null> */ public array $held = [[1]] { set { $this->held = $value; } } }"
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "maybe"
                VAR
                  ZVAL "given"
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 1
                    VAR
                      ZVAL "maybe"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    DIM
                      VAR
                        ZVAL "maybe"
                      ZVAL 1
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "Sharp\\Internal\\insert"
                    ARG_LIST
                      DIM
                        VAR
                          ZVAL "maybe"
                        ZVAL 1
                      ZVAL 0
                      ZVAL 6
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 1
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "held"
                ASSIGN
                  VAR
                    ZVAL "kept#2"
                  VAR
                    ZVAL "receiver#1"
                CONDITIONAL [1]
                  CALL
                    ZVAL "array_key_exists"
                    ARG_LIST
                      ZVAL 0
                      VAR
                        ZVAL "receiver#1"
                  CONDITIONAL [1]
                    BINARY_OP [16]
                      DIM
                        VAR
                          ZVAL "receiver#1"
                        ZVAL 0
                      ZVAL null
                    ZVAL null
                    CALL
                      ZVAL "Sharp\\Internal\\add"
                      ARG_LIST
                        DIM
                          VAR
                            ZVAL "receiver#1"
                          ZVAL 0
                        ZVAL 7
                  THROW
                    NEW
                      ZVAL "OutOfRangeException"
                      ARG_LIST
                        BINARY_OP [8]
                          ZVAL "Undefined array key "
                          ZVAL 0
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#1"
                    VAR
                      ZVAL "kept#2"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "held"
                    VAR
                      ZVAL "receiver#1"
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    DIM
                      VAR
                        ZVAL "maybe"
                      ZVAL 0
                  ZVAL null
                ZVAL null
                CALL
                  ZVAL "Sharp\\Internal\\entries"
                  ARG_LIST
                    VAR
                      ZVAL "nullsafe#1"
                    ZVAL "int, int"
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 2
                    VAR
                      ZVAL "maybe"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    DIM
                      VAR
                        ZVAL "maybe"
                      ZVAL 2
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "Sharp\\Internal\\clear"
                    ARG_LIST
                      DIM
                        VAR
                          ZVAL "maybe"
                        ZVAL 2
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 2
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      DIM
                        VAR
                          ZVAL "maybe"
                        ZVAL 3
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "Sharp\\Internal\\contains"
                    ARG_LIST
                      VAR
                        ZVAL "nullsafe#1"
                      ZVAL 4
        "#}
    );
}

/// ```php
/// ((${'nullsafe#1'} = $other) === null) ? null : \Sharp\Internal\add(${'nullsafe#1'}->grid, [1]);
/// return ($rows === null) ? null : \count(\Sharp\Internal\removeLast($rows));
/// ```
///
/// A change after `?.` reaches the place below it as a change without `?.` does: `other?.grid.add([1])` adds to the
/// property of the object `other` holds, and `rows?.removeLast().count()` counts what `removeLast` removed. Each
/// skips the rest of its chain where the value before `?.` is null, one test around the whole chain.
#[test]
fn a_change_after_a_null_safe_link_reaches_the_place_below_it() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private List<List<int>> grid = [];\n\n    public int? run(Report? other, List<List<int>>? rows)\n    {\n        other?.grid.add([1]);\n        let rest = rows;\n        return rest?.removeLast().count();\n    }\n}\n",
    );

    assert_eq!(
        lowered.body_of("run"),
        indoc! {r#"
            STMT_LIST
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    VAR
                      ZVAL "other"
                  ZVAL null
                ZVAL null
                CALL
                  ZVAL "Sharp\\Internal\\add"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "nullsafe#1"
                      ZVAL "grid"
                    ARRAY [3]
                      ARRAY_ELEM
                        ZVAL 1
                        null
              ASSIGN
                VAR
                  ZVAL "rest"
                VAR
                  ZVAL "rows"
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "rest"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      CALL
                        ZVAL "Sharp\\Internal\\removeLast"
                        ARG_LIST
                          VAR
                            ZVAL "rest"
        "#}
    );
}

/// ```php
/// $receiver#1 = $this->sizes;
/// $kept#2 = $receiver#1;
/// $receiver#1['a'] = $extra;
/// $receiver#1 === $kept#2 || ($this->sizes = $receiver#1);
/// $this->sizes['b'] ?? [$receiver#1 = $this->sizes, $kept#2 = $receiver#1, $receiver#1['b'] = 2, …][2];
/// $receiver#1 = $this->me();
/// $receiver#1->sizes['c'] ?? [$receiver#2 = $receiver#1->sizes, $kept#3 = $receiver#2, $receiver#2['c'] = 3,
///     $receiver#2 === $kept#3 || ($receiver#1->sizes = $receiver#2)][2];
/// ```
///
/// PHP gives no reference to a hooked property, so a write into the `Map` one holds writes a hidden copy of it, which
/// its `set` hook then stores once the write changed it, as a member that changes the property does. A `??=` writes,
/// and reads the copy, only for a missing key, and an object that runs something is held once. A property without
/// hooks keeps PHP's write.
#[test]
fn a_write_into_a_map_a_hooked_property_holds_stores_it_through_the_property() {
    assert_eq!(
        child_body(
            "void run(int extra)",
            "        this.sizes[\"a\"] = extra;\n        this.sizes[\"b\"] ??= 2;\n        this.me().sizes[\"c\"] ??= 3;\n    }\n\n    private Report me()\n    {\n        return this;\n",
            "<?php namespace App\\Tenant; class Base { /** @var array<string, int> */ public array $sizes = ['a' => 0] { set { $this->sizes = $value; } } }"
        ),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "sizes"
                ASSIGN
                  VAR
                    ZVAL "kept#2"
                  VAR
                    ZVAL "receiver#1"
                ASSIGN
                  DIM
                    VAR
                      ZVAL "receiver#1"
                    ZVAL "a"
                  VAR
                    ZVAL "extra"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#1"
                    VAR
                      ZVAL "kept#2"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "sizes"
                    VAR
                      ZVAL "receiver#1"
              COALESCE
                DIM
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "sizes"
                  ZVAL "b"
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "receiver#1"
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "sizes"
                      null
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "kept#2"
                        VAR
                          ZVAL "receiver#1"
                      null
                    ARRAY_ELEM
                      ASSIGN
                        DIM
                          VAR
                            ZVAL "receiver#1"
                          ZVAL "b"
                        ZVAL 2
                      null
                    ARRAY_ELEM
                      OR
                        BINARY_OP [16]
                          VAR
                            ZVAL "receiver#1"
                          VAR
                            ZVAL "kept#2"
                        ASSIGN
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "sizes"
                          VAR
                            ZVAL "receiver#1"
                      null
                  ZVAL 2
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "me"
                    ARG_LIST
                COALESCE
                  DIM
                    PROP
                      VAR
                        ZVAL "receiver#1"
                      ZVAL "sizes"
                    ZVAL "c"
                  DIM
                    ARRAY [3]
                      ARRAY_ELEM
                        ASSIGN
                          VAR
                            ZVAL "receiver#2"
                          PROP
                            VAR
                              ZVAL "receiver#1"
                            ZVAL "sizes"
                        null
                      ARRAY_ELEM
                        ASSIGN
                          VAR
                            ZVAL "kept#3"
                          VAR
                            ZVAL "receiver#2"
                        null
                      ARRAY_ELEM
                        ASSIGN
                          DIM
                            VAR
                              ZVAL "receiver#2"
                            ZVAL "c"
                          ZVAL 3
                        null
                      ARRAY_ELEM
                        OR
                          BINARY_OP [16]
                            VAR
                              ZVAL "receiver#2"
                            VAR
                              ZVAL "kept#3"
                          ASSIGN
                            PROP
                              VAR
                                ZVAL "receiver#1"
                              ZVAL "sizes"
                            VAR
                              ZVAL "receiver#2"
                        null
                    ZVAL 2
        "#}
    );
}

/// ```php
/// $value#1 = $this->grown();
/// $receiver#2 = $this->sizes;
/// $kept#3 = $receiver#2;
/// $receiver#2['a'] = $value#1;
/// $receiver#2 === $kept#3 || ($this->sizes = $receiver#2);
/// ```
///
/// A value that runs code runs before the hidden copy of a hooked `Map` property is read, so a change the value makes
/// to the property stays in the copy the write stores.
#[test]
fn a_write_into_a_map_a_hooked_property_holds_runs_its_value_before_it_reads_the_property() {
    let body = child_body(
        "void run()",
        "        this.sizes[\"a\"] = this.grown();\n    }\n\n    private int grown()\n    {\n        this.sizes[\"z\"] = 9;\n        return 1;\n",
        "<?php namespace App\\Tenant; class Base { /** @var array<string, int> */ public array $sizes = ['a' => 0] { set { $this->sizes = $value; } } }",
    );

    assert!(
        body.starts_with(
            "STMT_LIST\n  STMT_LIST\n    ASSIGN\n      VAR\n        ZVAL \"value#1\"\n      METHOD_CALL\n"
        ),
        "{body}"
    );
    assert!(
        body.contains(
            "    ASSIGN\n      VAR\n        ZVAL \"receiver#2\"\n      PROP\n        VAR\n          ZVAL \"this\"\n"
        ),
        "{body}"
    );
}

/// ```php
/// $sizes = $given;
/// $grid = $rows;
/// \Sharp\Internal\set($sizes, 0, $extra);
/// (\array_key_exists($extra, $grid) ? \Sharp\Internal\set($grid[$extra], 1, 2)
///     : throw new \OutOfRangeException('Undefined array key ' . $extra));
/// return \count($sizes) + \count($grid);
/// ```
///
/// Spec section 12: `x[i] = v` on a `List` replaces the element at `i`, and throws `OutOfRangeException` past the end,
/// where PHP's write would append or leave a gap. So it is the standard library's `set` member, whose inline form
/// calls the engine's `set`, which takes the list's place by reference: a local, or an element of another `List` that
/// exists, since PHP's write to a missing one would add it.
#[test]
fn a_list_index_write_replaces_the_element_through_set() {
    assert_eq!(
        body_in(
            "int run(List<int> given, List<List<int>> rows, int extra)",
            "        let sizes = given;\n        let grid = rows;\n        sizes[0] = extra;\n        grid[extra][1] = 2;\n        return sizes.count() + grid.count();\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "sizes"
                VAR
                  ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "grid"
                VAR
                  ZVAL "rows"
              CALL
                ZVAL "Sharp\\Internal\\set"
                ARG_LIST
                  VAR
                    ZVAL "sizes"
                  ZVAL 0
                  VAR
                    ZVAL "extra"
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    VAR
                      ZVAL "extra"
                    VAR
                      ZVAL "grid"
                CALL
                  ZVAL "Sharp\\Internal\\set"
                  ARG_LIST
                    DIM
                      VAR
                        ZVAL "grid"
                      VAR
                        ZVAL "extra"
                    ZVAL 1
                    ZVAL 2
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        VAR
                          ZVAL "extra"
              RETURN
                BINARY_OP [1]
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "sizes"
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "grid"
        "#}
    );
}

/// Spec section 12: `map[key] = value` runs the standard library's `set` member of a `Map`, as `list[i] = v` runs a
/// `List`'s, whose inline form calls the engine's `put`, which takes the map's place by reference: a local, and an
/// element of a `List` that exists.
#[test]
fn a_map_index_write_runs_the_map_s_set_member() {
    assert_eq!(
        body_in(
            "int run(Map<string, int> given, List<Map<string, int>> table, int extra)",
            "        let counts = given;\n        let rows = table;\n        counts[\"a\"] = extra;\n        rows[0][\"b\"] = 2;\n        return counts.count() + rows.count();\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "given"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "given"
                                  VAR
                                    ZVAL "given"
                    ZVAL "string, int"
                  VAR
                    ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "table"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "table"
                  CALL
                    ZVAL "array_map"
                    ARG_LIST
                      ARROW_FUNC "" @7-7
                        PARAM_LIST
                          PARAM
                            null
                            ZVAL "element#1"
                            null
                            null
                            null
                            null
                        null
                        CONDITIONAL
                          CALL
                            ZVAL "is_array"
                            ARG_LIST
                              VAR
                                ZVAL "element#1"
                          SHARP_TYPE_ARGS
                            NEW
                              ZVAL "Sharp\\Map"
                              ARG_LIST
                                CALL
                                  ZVAL "array_merge"
                                  ARG_LIST
                                    ARRAY [3]
                                    UNPACK
                                      CALL
                                        ZVAL "array_map"
                                        ARG_LIST
                                          ARROW_FUNC "" @7-7
                                            PARAM_LIST
                                              PARAM
                                                null
                                                ZVAL "key#2"
                                                null
                                                null
                                                null
                                                null
                                              PARAM
                                                null
                                                ZVAL "value#3"
                                                null
                                                null
                                                null
                                                null
                                            null
                                            ARRAY [3]
                                              ARRAY_ELEM
                                                CAST [6]
                                                  VAR
                                                    ZVAL "key#2"
                                                null
                                              ARRAY_ELEM
                                                VAR
                                                  ZVAL "value#3"
                                                null
                                            null
                                            null
                                          CALL
                                            ZVAL "array_keys"
                                            ARG_LIST
                                              VAR
                                                ZVAL "element#1"
                                          VAR
                                            ZVAL "element#1"
                            ZVAL "string, int"
                          VAR
                            ZVAL "element#1"
                        null
                        null
                      VAR
                        ZVAL "table"
                  VAR
                    ZVAL "table"
              ASSIGN
                VAR
                  ZVAL "counts"
                VAR
                  ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "rows"
                VAR
                  ZVAL "table"
              CALL
                ZVAL "Sharp\\Internal\\put"
                ARG_LIST
                  VAR
                    ZVAL "counts"
                  ZVAL "a"
                  VAR
                    ZVAL "extra"
              CONDITIONAL [1]
                CALL
                  ZVAL "array_key_exists"
                  ARG_LIST
                    ZVAL 0
                    VAR
                      ZVAL "rows"
                CALL
                  ZVAL "Sharp\\Internal\\put"
                  ARG_LIST
                    DIM
                      VAR
                        ZVAL "rows"
                      ZVAL 0
                    ZVAL "b"
                    ZVAL 2
                THROW
                  NEW
                    ZVAL "OutOfRangeException"
                    ARG_LIST
                      BINARY_OP [8]
                        ZVAL "Undefined array key "
                        ZVAL 0
              RETURN
                BINARY_OP [1]
                  CALL
                    ZVAL "Sharp\\Internal\\size"
                    ARG_LIST
                      VAR
                        ZVAL "counts"
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "rows"
        "#}
    );
}

/// The index write runs the standard library's `set` member, as every member of a `List` runs its library member, so
/// the unit names that member's form among the forms it inlines, and a change to the form reaches the write.
#[test]
fn a_list_index_write_runs_the_standard_library_s_set_member() {
    let code = "namespace App.Tenant;\n\nclass Report\n{\n    public List<int> run(List<int> given)\n    {\n        let sizes = given;\n        sizes[0] = 1;\n        return sizes;\n    }\n}\n";
    let lowered = Lowered::new(code);
    let inlined: Vec<String> = lowered
        .unit()
        .expect("the source lowers")
        .inlined()
        .iter()
        .map(|read| String::from_utf8_lossy(read.name.as_bytes()).into_owned())
        .collect();

    assert_eq!(inlined, ["Sharp\\ListMembers::set"]);
}

/// ```php
/// $sizes = $given;
/// $names = $words;
/// ${'index#1'} = $this->at();
/// \Sharp\Internal\set($sizes, ${'index#1'}, $sizes[${'index#1'}] + $extra);
/// \Sharp\Internal\set($sizes, 0, $sizes[0] + 1);
/// \Sharp\Internal\set($names, 0, $names[0] . "s");
/// return \Sharp\Internal\set($sizes, 1, $sizes[1] - 1);
/// ```
///
/// `list[i] op= v`, `++list[i]` and `--list[i]` write what the operator gives on the element, through `set`, and `+=`
/// on a `List<string>` element joins the strings, spec section 24. An index that runs something runs once, in a hidden
/// variable, before the list is taken by reference. `list[i]++` and `list[i]--` give the element before the write,
/// which `set` gives, as Kotlin's does.
#[test]
fn a_compound_write_or_a_step_on_a_list_index_sets_what_the_operator_gives() {
    assert_eq!(
        body_in(
            "int run(List<int> given, int extra, List<string> words)",
            "        let sizes = given;\n        let names = words;\n        sizes[this.at()] += extra;\n        ++sizes[0];\n        names[0] += \"s\";\n        return sizes[1]--;\n    }\n\n    private int at()\n    {\n        return 0;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "sizes"
                VAR
                  ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "names"
                VAR
                  ZVAL "words"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "index#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "at"
                    ARG_LIST
                CALL
                  ZVAL "Sharp\\Internal\\set"
                  ARG_LIST
                    VAR
                      ZVAL "sizes"
                    VAR
                      ZVAL "index#1"
                    BINARY_OP [1]
                      DIM
                        VAR
                          ZVAL "sizes"
                        VAR
                          ZVAL "index#1"
                      VAR
                        ZVAL "extra"
              CALL
                ZVAL "Sharp\\Internal\\set"
                ARG_LIST
                  VAR
                    ZVAL "sizes"
                  ZVAL 0
                  BINARY_OP [1]
                    DIM
                      VAR
                        ZVAL "sizes"
                      ZVAL 0
                    ZVAL 1
              CALL
                ZVAL "Sharp\\Internal\\set"
                ARG_LIST
                  VAR
                    ZVAL "names"
                  ZVAL 0
                  BINARY_OP [8]
                    DIM
                      VAR
                        ZVAL "names"
                      ZVAL 0
                    ZVAL "s"
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\set"
                  ARG_LIST
                    VAR
                      ZVAL "sizes"
                    ZVAL 1
                    BINARY_OP [2]
                      DIM
                        VAR
                          ZVAL "sizes"
                        ZVAL 1
                      ZVAL 1
        "#}
    );
}

/// ```php
/// return \Sharp\Internal\set($this->sizes, 0, ${'stored#1'} = $extra) ? ${'stored#1'} : ${'stored#1'};
/// ```
///
/// `set` gives the element it replaced, as Kotlin's does, so a write whose value code reads gives the value it stores
/// from a hidden variable, as PHP has no expression that runs one and gives another. A write that is a statement of its
/// own gives nothing anyone reads, so it is the call alone.
#[test]
fn a_list_index_write_whose_value_is_read_gives_the_value_it_stores() {
    assert_eq!(
        Lowered::with(
            "namespace App.Tenant;\n\npublic class Report\n{\n    private List<int> sizes = [0];\n\n    public int run(int extra)\n    {\n        return this.sizes[0] = extra;\n    }\n}\n",
            &[]
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL [1]
                  CALL
                    ZVAL "Sharp\\Internal\\set"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "sizes"
                      ZVAL 0
                      ASSIGN
                        VAR
                          ZVAL "stored#1"
                        VAR
                          ZVAL "extra"
                  VAR
                    ZVAL "stored#1"
                  VAR
                    ZVAL "stored#1"
        "#}
    );
}

/// ```php
/// ${'index#1'} = $this->at();
/// \Sharp\ListMembers::set($this->sizes, ${'index#1'}, $extra);
/// ```
///
/// An index write lowers its index and its value before it runs `set`, so it copies only a form that reads its slots
/// in order before it calls anything. A `set` whose form calls first is a call of the library's member. The index runs
/// in a hidden variable before the list is taken by reference.
#[test]
fn a_list_index_write_calls_a_set_whose_form_calls_before_it_reads_every_slot() {
    let (path, members) = common::effect_classes::LIST_MEMBERS;
    let calls_first =
        members.replace("Internal.set(list, index, value)", "Internal.set(list, global.intval(index), value)");
    let forms: InlineForms = common::checked(path, &calls_first, &common::parsed_by(path), inline_forms)
        .expect("the library file is checked")
        .into_iter()
        .collect();
    let code = "namespace App.Tenant;\n\npublic class Report\n{\n    private List<int> sizes = [0];\n\n    public void run(int extra)\n    {\n        this.sizes[this.at()] = extra;\n    }\n\n    private int at()\n    {\n        return 0;\n    }\n}\n";
    let lowered = Lowered(common::checked_inlining(&common::sharp_files::type_file(code), code, &[], &forms, lower));

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "index#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "at"
                    ARG_LIST
                STATIC_CALL
                  ZVAL "Sharp\\ListMembers"
                  ZVAL "set"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "sizes"
                    VAR
                      ZVAL "index#1"
                    VAR
                      ZVAL "extra"
        "#}
    );
}

/// ```php
/// ${'receiver#1'} = $this->held;
/// ${'kept#2'} = ${'receiver#1'};
/// \Sharp\Internal\set(${'receiver#1'}, 0, $extra);
/// ${'receiver#1'} === ${'kept#2'} || ($this->held = ${'receiver#1'});
/// ${'receiver#1'} = $this->me();
/// ${'receiver#2'} = ${'receiver#1'}->held;
/// ${'kept#3'} = ${'receiver#2'};
/// \Sharp\Internal\set(${'receiver#2'}, 0, ${'receiver#2'}[0] * 2);
/// ${'receiver#2'} === ${'kept#3'} || (${'receiver#1'}->held = ${'receiver#2'});
/// ```
///
/// PHP gives no reference to a hooked property, so a write into the `List` one holds changes the value its `get`
/// gives, held in a hidden variable, and its `set` hook stores it back once it changed. An object that runs something
/// runs once, in a hidden variable too.
#[test]
fn a_write_into_a_list_a_hooked_property_holds_sets_it_through_the_property() {
    assert_eq!(
        child_body(
            "void run(int extra)",
            "        this.held[0] = extra;\n        this.me().held[0] *= 2;\n    }\n\n    private Report me()\n    {\n        return this;\n",
            "<?php namespace App\\Tenant; class Base { /** @var list<int> */ public array $held = [0] { set { $this->held = $value; } } }"
        ),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "held"
                ASSIGN
                  VAR
                    ZVAL "kept#2"
                  VAR
                    ZVAL "receiver#1"
                CALL
                  ZVAL "Sharp\\Internal\\set"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#1"
                    ZVAL 0
                    VAR
                      ZVAL "extra"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#1"
                    VAR
                      ZVAL "kept#2"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "held"
                    VAR
                      ZVAL "receiver#1"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "me"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#2"
                  PROP
                    VAR
                      ZVAL "receiver#1"
                    ZVAL "held"
                ASSIGN
                  VAR
                    ZVAL "kept#3"
                  VAR
                    ZVAL "receiver#2"
                CALL
                  ZVAL "Sharp\\Internal\\set"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#2"
                    ZVAL 0
                    BINARY_OP [3]
                      DIM
                        VAR
                          ZVAL "receiver#2"
                        ZVAL 0
                      ZVAL 2
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#2"
                    VAR
                      ZVAL "kept#3"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "receiver#1"
                      ZVAL "held"
                    VAR
                      ZVAL "receiver#2"
        "#}
    );
}

/// ```php
/// $lines = ($holder === null) ? null : \count($holder->lines);
/// $next = (($nullsafe#1 = $other->next) === null) ? null : \count($nullsafe#1->lines);
/// $made = ($holder === null) ? null : \count(\Sharp\Internal\returned($holder->make(), $holder, 'make', 'List<int>, …'));
/// $parenthesized = ($holder === null) ? null : \count($holder->lines);
/// ```
///
/// A collection method that runs as a PHP function after a `?.` link tests the link's receiver around the whole
/// chain, as `?->` cannot skip a function call, and reads the link plainly inside it, a call's result as the member
/// declares it, without the null of the `?.`. PHP's `?->` skips the chain past parentheses too, so a parenthesized link
/// is tested the same way.
#[test]
fn a_collection_method_after_a_null_safe_link_tests_the_link_around_the_function() {
    let holder = (
        "src/App/Tenant/Holder.sharp",
        "namespace App.Tenant;\n\nclass Holder\n{\n    public List<int> lines { get; private set; } = [];\n    public Holder? next { get; private set; } = null;\n\n    public List<int> make() => this.lines;\n}\n",
    );
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nclass Report\n{\n    public void run(Holder? holder, Holder other)\n    {\n        const lines = holder?.lines.count();\n        const next = other.next?.lines.count();\n        const made = holder?.make().count();\n        const parenthesized = (holder?.lines).count();\n    }\n}\n",
        &[holder],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "lines"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "holder"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "holder"
                        ZVAL "lines"
              ASSIGN
                VAR
                  ZVAL "next"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      PROP
                        VAR
                          ZVAL "other"
                        ZVAL "next"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "nullsafe#1"
                        ZVAL "lines"
              ASSIGN
                VAR
                  ZVAL "made"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "holder"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      CALL
                        ZVAL "Sharp\\Internal\\returned"
                        ARG_LIST
                          METHOD_CALL
                            VAR
                              ZVAL "holder"
                            ZVAL "make"
                            ARG_LIST
                          VAR
                            ZVAL "holder"
                          ZVAL "make"
                          ZVAL "List<int>, List<Any?>"
                          ZVAL "App.Tenant.Holder.make()"
              ASSIGN
                VAR
                  ZVAL "parenthesized"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "holder"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "holder"
                        ZVAL "lines"
        "#}
    );
}

/// ```php
/// $receiver#1 = $this->tags;
/// $kept#2 = $receiver#1;
/// \Sharp\Internal\addKey($receiver#1, 'vip');
/// $receiver#1 === $kept#2 || ($this->tags = $receiver#1);
/// $receiver#1 = $this->next();
/// $receiver#2 = $receiver#1->tags;
/// $kept#3 = $receiver#2;
/// \Sharp\Internal\removeKey($receiver#2, 'old');
/// $receiver#2 === $kept#3 || ($receiver#1->tags = $receiver#2);
/// … \Sharp\Internal\clear($receiver#2); …
/// return \Sharp\Internal\containsKey($this->names(), 'vip');
/// ```
///
/// A `Set` member that changes a property PHP gives no reference to, one with hooks, changes the `Set` in a hidden
/// variable, which its `set` then stores once it changed, and reads the property's object once.
#[test]
fn a_set_method_changes_a_property_through_the_property() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public Set<string> tags { get => field; set => field = value; } = [];\n\n    public bool run()\n    {\n        this.tags.add(\"vip\");\n        this.next().tags.remove(\"old\");\n        this.next().tags.clear();\n        return this.names().contains(\"vip\");\n    }\n\n    private Report next() => this;\n\n    private Set<string> names() => this.tags;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "tags"
                ASSIGN
                  VAR
                    ZVAL "kept#2"
                  VAR
                    ZVAL "receiver#1"
                CALL
                  ZVAL "Sharp\\Internal\\addKey"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#1"
                    ZVAL "vip"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#1"
                    VAR
                      ZVAL "kept#2"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "tags"
                    VAR
                      ZVAL "receiver#1"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "next"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#2"
                  PROP
                    VAR
                      ZVAL "receiver#1"
                    ZVAL "tags"
                ASSIGN
                  VAR
                    ZVAL "kept#3"
                  VAR
                    ZVAL "receiver#2"
                CALL
                  ZVAL "Sharp\\Internal\\removeKey"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#2"
                    ZVAL "old"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#2"
                    VAR
                      ZVAL "kept#3"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "receiver#1"
                      ZVAL "tags"
                    VAR
                      ZVAL "receiver#2"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "next"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#2"
                  PROP
                    VAR
                      ZVAL "receiver#1"
                    ZVAL "tags"
                ASSIGN
                  VAR
                    ZVAL "kept#3"
                  VAR
                    ZVAL "receiver#2"
                CALL
                  ZVAL "Sharp\\Internal\\clear"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#2"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#2"
                    VAR
                      ZVAL "kept#3"
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "receiver#1"
                      ZVAL "tags"
                    VAR
                      ZVAL "receiver#2"
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\containsKey"
                  ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "this"
                      ZVAL "names"
                      ARG_LIST
                    ZVAL "vip"
        "#}
    );
}

/// ```php
/// $index#1 = $this->label();
/// $value#2 = $this->at(1);
/// $receiver#3 = Report::{'counts#get'}();
/// $kept#4 = $receiver#3;
/// \Sharp\Internal\put($receiver#3, $index#1, $value#2);
/// $receiver#3 === $kept#4 || (Report::{'counts#set'}($value#5 = $receiver#3) ?? $value#5);
/// $argument#1 = $this->label();
/// … \Sharp\Internal\addKey($receiver#2, $argument#1); …
/// (($nullsafe#1 = $other) === null ? null
///     : [$argument#2 = $this->at(2), \Sharp\Internal\removeKey($nullsafe#1->memo, $argument#2)][1]);
/// \Sharp\Internal\get($this->memo, 3) ?? [$value#1 = $this->at(3), \Sharp\Internal\put($this->memo, 3, $value#1)][1];
/// $index#1 = $this->at(0);
/// $stored#2 = \App\Money::op_Addition($prices[$index#1], $extra);
/// \Sharp\Internal\set($prices, $index#1, $stored#2);
/// ```
///
/// A change runs its key, its value and its arguments before it takes the place it changes by reference, as PHP's own
/// write runs them, so code that changes the same place, as a memo's recursion does, runs first and the change lands on
/// the place as that code left it. Behind `?.` they run only where the place is not null, and `??=` runs its value
/// only where the key holds none. An operator a class declares runs before the place is taken too. A static that runs
/// accessors is changed through a hidden copy, which its hidden setter stores once it changed, as a hooked property's
/// `set` stores it.
#[test]
fn a_change_runs_its_values_before_it_takes_its_place() {
    let code = "namespace App;\n\nclass Report\n{\n    public static Map<string, int> counts { get => field; set => field = value; } = [:];\n\n    public static Set<string> tags { get => field; set => field = value; } = [];\n\n    public Map<int, int> memo { get; set; } = [:];\n\n    public void run(Report? other, List<Money> prices, Money extra)\n    {\n        Report.counts[this.label()] = this.at(1);\n        Report.tags.add(this.label());\n        other?.memo.remove(this.at(2));\n        this.memo[3] ??= this.at(3);\n        let held = prices;\n        held[this.at(0)] += extra;\n    }\n\n    private int at(int n) => n;\n\n    private string label() => \"a\";\n}\n";

    assert_eq!(
        Lowered::with(code, &[("src/App/Money.sharp", MONEY)]).body(),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "index#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "label"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "value#2"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "at"
                    ARG_LIST
                      ZVAL 1
                ASSIGN
                  VAR
                    ZVAL "receiver#3"
                  STATIC_CALL
                    ZVAL "App\\Report"
                    ZVAL "counts#get"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "kept#4"
                  VAR
                    ZVAL "receiver#3"
                CALL
                  ZVAL "Sharp\\Internal\\put"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#3"
                    VAR
                      ZVAL "index#1"
                    VAR
                      ZVAL "value#2"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#3"
                    VAR
                      ZVAL "kept#4"
                  COALESCE
                    STATIC_CALL
                      ZVAL "App\\Report"
                      ZVAL "counts#set"
                      ARG_LIST
                        ASSIGN
                          VAR
                            ZVAL "value#5"
                          VAR
                            ZVAL "receiver#3"
                    VAR
                      ZVAL "value#5"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "argument#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "label"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "receiver#2"
                  STATIC_CALL
                    ZVAL "App\\Report"
                    ZVAL "tags#get"
                    ARG_LIST
                ASSIGN
                  VAR
                    ZVAL "kept#3"
                  VAR
                    ZVAL "receiver#2"
                CALL
                  ZVAL "Sharp\\Internal\\addKey"
                  ARG_LIST
                    VAR
                      ZVAL "receiver#2"
                    VAR
                      ZVAL "argument#1"
                OR
                  BINARY_OP [16]
                    VAR
                      ZVAL "receiver#2"
                    VAR
                      ZVAL "kept#3"
                  COALESCE
                    STATIC_CALL
                      ZVAL "App\\Report"
                      ZVAL "tags#set"
                      ARG_LIST
                        ASSIGN
                          VAR
                            ZVAL "value#4"
                          VAR
                            ZVAL "receiver#2"
                    VAR
                      ZVAL "value#4"
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    VAR
                      ZVAL "other"
                  ZVAL null
                ZVAL null
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "argument#2"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "at"
                          ARG_LIST
                            ZVAL 2
                      null
                    ARRAY_ELEM
                      CALL
                        ZVAL "Sharp\\Internal\\removeKey"
                        ARG_LIST
                          PROP
                            VAR
                              ZVAL "nullsafe#1"
                            ZVAL "memo"
                          VAR
                            ZVAL "argument#2"
                      null
                  ZVAL 1
              COALESCE
                CALL
                  ZVAL "Sharp\\Internal\\get"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "memo"
                    ZVAL 3
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "value#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "at"
                          ARG_LIST
                            ZVAL 3
                      null
                    ARRAY_ELEM
                      CALL
                        ZVAL "Sharp\\Internal\\put"
                        ARG_LIST
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "memo"
                          ZVAL 3
                          VAR
                            ZVAL "value#1"
                      null
                  ZVAL 1
              ASSIGN
                VAR
                  ZVAL "held"
                VAR
                  ZVAL "prices"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "index#1"
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "at"
                    ARG_LIST
                      ZVAL 0
                STMT_LIST
                  ASSIGN
                    VAR
                      ZVAL "stored#2"
                    STATIC_CALL
                      ZVAL "App\\Money"
                      ZVAL "op_Addition"
                      ARG_LIST
                        DIM
                          VAR
                            ZVAL "held"
                          VAR
                            ZVAL "index#1"
                        VAR
                          ZVAL "extra"
                  CALL
                    ZVAL "Sharp\\Internal\\set"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                      VAR
                        ZVAL "index#1"
                      VAR
                        ZVAL "stored#2"
    "#}
    );
}

/// ```php
/// \Sharp\Internal\get($this->counts, 'a') ?? [$value#1 = $this->bump(), $receiver#2 = $this->counts, $kept#3 = $receiver#2,
///     \Sharp\Internal\put($receiver#2, 'a', $value#1), $receiver#2 === $kept#3 || ($this->counts = $receiver#2)][3];
/// \Sharp\Internal\get($this->totals, 'a') ?? [$value#1 = $this->bump(), \Sharp\Internal\put($this->totals, 'a', $value#1)][1];
/// ```
///
/// A `??=` into a `Map` a property holds runs its value only for a missing key, and before it takes the place, whether
/// the property has a `set` body or not, so what the value writes to the same property stays. PHP gives no reference
/// to a property with a `set` body, so its write goes through a copy, which is read after the value ran.
#[test]
fn a_coalescing_write_runs_its_value_before_it_takes_the_place_with_or_without_a_set_body() {
    let code = "namespace App;\n\nclass Report\n{\n    public Map<string, int> counts { get; set => field = value; } = [:];\n\n    public Map<string, int> totals { get; set; } = [:];\n\n    public void run()\n    {\n        this.counts[\"a\"] ??= this.bump();\n        this.totals[\"a\"] ??= this.bump();\n    }\n\n    private int bump()\n    {\n        this.counts[\"z\"] = 1;\n        this.totals[\"z\"] = 1;\n        return 1;\n    }\n}\n";

    assert_eq!(
        Lowered::new(code).body(),
        indoc! {r#"
            STMT_LIST
              COALESCE
                CALL
                  ZVAL "Sharp\\Internal\\get"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "counts"
                    ZVAL "a"
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "value#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "bump"
                          ARG_LIST
                      null
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "receiver#2"
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "counts"
                      null
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "kept#3"
                        VAR
                          ZVAL "receiver#2"
                      null
                    ARRAY_ELEM
                      CALL
                        ZVAL "Sharp\\Internal\\put"
                        ARG_LIST
                          VAR
                            ZVAL "receiver#2"
                          ZVAL "a"
                          VAR
                            ZVAL "value#1"
                      null
                    ARRAY_ELEM
                      OR
                        BINARY_OP [16]
                          VAR
                            ZVAL "receiver#2"
                          VAR
                            ZVAL "kept#3"
                        ASSIGN
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "counts"
                          VAR
                            ZVAL "receiver#2"
                      null
                  ZVAL 3
              COALESCE
                CALL
                  ZVAL "Sharp\\Internal\\get"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "totals"
                    ZVAL "a"
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "value#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "bump"
                          ARG_LIST
                      null
                    ARRAY_ELEM
                      CALL
                        ZVAL "Sharp\\Internal\\put"
                        ARG_LIST
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "totals"
                          ZVAL "a"
                          VAR
                            ZVAL "value#1"
                      null
                  ZVAL 1
        "#}
    );
}

/// ```php
/// \Sharp\Internal\set($rows, 0, new \Sharp\Map<string, int>(['a', 1]));
/// $value#1 = [...$numbers];
/// \Sharp\Internal\set($grid, 0, $value#1);
/// ($this->maybe === null ? null
///     : [$argument#1 = $this->at(4), \Sharp\Internal\removeKey($this->maybe, $argument#1)][1]);
/// ```
///
/// A change holds only a value that runs code: a collection literal of values that run nothing is written in place, a
/// spread, which reads a sequence, is held first, and behind `?.` an argument runs only where the place is not null,
/// as PHP runs a null-safe call's arguments.
#[test]
fn a_change_holds_only_a_value_that_runs_code() {
    let code = "namespace App;\n\nclass Report\n{\n    public Map<int, int>? maybe { get; set; } = null;\n\n    public int run(List<Map<string, int>> given, List<List<int>> cells, List<int> numbers)\n    {\n        let rows = given;\n        let grid = cells;\n        rows[0] = [\"a\": 1];\n        grid[0] = [...numbers];\n        this.maybe?.remove(this.at(4));\n        return rows.count() + grid.count();\n    }\n\n    private int at(int n) => n;\n}\n";

    assert_eq!(
        Lowered::new(code).body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "given"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                  CALL
                    ZVAL "array_map"
                    ARG_LIST
                      ARROW_FUNC "" @7-7
                        PARAM_LIST
                          PARAM
                            null
                            ZVAL "element#1"
                            null
                            null
                            null
                            null
                        null
                        CONDITIONAL
                          CALL
                            ZVAL "is_array"
                            ARG_LIST
                              VAR
                                ZVAL "element#1"
                          SHARP_TYPE_ARGS
                            NEW
                              ZVAL "Sharp\\Map"
                              ARG_LIST
                                CALL
                                  ZVAL "array_merge"
                                  ARG_LIST
                                    ARRAY [3]
                                    UNPACK
                                      CALL
                                        ZVAL "array_map"
                                        ARG_LIST
                                          ARROW_FUNC "" @7-7
                                            PARAM_LIST
                                              PARAM
                                                null
                                                ZVAL "key#2"
                                                null
                                                null
                                                null
                                                null
                                              PARAM
                                                null
                                                ZVAL "value#3"
                                                null
                                                null
                                                null
                                                null
                                            null
                                            ARRAY [3]
                                              ARRAY_ELEM
                                                CAST [6]
                                                  VAR
                                                    ZVAL "key#2"
                                                null
                                              ARRAY_ELEM
                                                VAR
                                                  ZVAL "value#3"
                                                null
                                            null
                                            null
                                          CALL
                                            ZVAL "array_keys"
                                            ARG_LIST
                                              VAR
                                                ZVAL "element#1"
                                          VAR
                                            ZVAL "element#1"
                            ZVAL "string, int"
                          VAR
                            ZVAL "element#1"
                        null
                        null
                      VAR
                        ZVAL "given"
                  VAR
                    ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "rows"
                VAR
                  ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "grid"
                VAR
                  ZVAL "cells"
              CALL
                ZVAL "Sharp\\Internal\\set"
                ARG_LIST
                  VAR
                    ZVAL "rows"
                  ZVAL 0
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        ARRAY [3]
                          ARRAY_ELEM
                            ZVAL "a"
                            null
                          ARRAY_ELEM
                            ZVAL 1
                            null
                    ZVAL "string, int"
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "value#1"
                  ARRAY [3]
                    UNPACK
                      VAR
                        ZVAL "numbers"
                CALL
                  ZVAL "Sharp\\Internal\\set"
                  ARG_LIST
                    VAR
                      ZVAL "grid"
                    ZVAL 0
                    VAR
                      ZVAL "value#1"
              CONDITIONAL [1]
                BINARY_OP [16]
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "maybe"
                  ZVAL null
                ZVAL null
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "argument#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "at"
                          ARG_LIST
                            ZVAL 4
                      null
                    ARRAY_ELEM
                      CALL
                        ZVAL "Sharp\\Internal\\removeKey"
                        ARG_LIST
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "maybe"
                          VAR
                            ZVAL "argument#1"
                      null
                  ZVAL 1
              RETURN
                BINARY_OP [1]
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "rows"
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "grid"
    "#}
    );
}

/// ```php
/// $names = \is_array($names) ? new \Sharp\Set<string>($names) : $names;
/// ($names === null ? null : \Sharp\Internal\addKey($names, 'vip'));
/// (($nullsafe#1 = $other) === null ? null
///     : ($nullsafe#1->tags === null ? null : \Sharp\Internal\removeKey($nullsafe#1->tags, 'old')));
/// return ($names === null ? null : \Sharp\Internal\containsKey($names, 'vip'));
/// ```
///
/// A null-safe `Set` member tests its receiver first and gives null for a null one, as any null-safe member of a
/// collection does. A member that changes the `Set` passes the place it tested.
#[test]
fn a_null_safe_set_method_tests_its_receiver_first() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private Set<string>? tags = null;\n\n    public bool? run(Set<string>? given, Report? other)\n    {\n        let names = given;\n        names?.add(\"vip\");\n        other?.tags?.remove(\"old\");\n        return names?.contains(\"vip\");\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "given"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "given"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "given"
                    ZVAL "string"
                  VAR
                    ZVAL "given"
              ASSIGN
                VAR
                  ZVAL "names"
                VAR
                  ZVAL "given"
              CONDITIONAL [1]
                BINARY_OP [16]
                  VAR
                    ZVAL "names"
                  ZVAL null
                ZVAL null
                CALL
                  ZVAL "Sharp\\Internal\\addKey"
                  ARG_LIST
                    VAR
                      ZVAL "names"
                    ZVAL "vip"
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    VAR
                      ZVAL "other"
                  ZVAL null
                ZVAL null
                CONDITIONAL [1]
                  BINARY_OP [16]
                    PROP
                      VAR
                        ZVAL "nullsafe#1"
                      ZVAL "tags"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "Sharp\\Internal\\removeKey"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "nullsafe#1"
                        ZVAL "tags"
                      ZVAL "old"
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "names"
                    ZVAL null
                  ZVAL null
                  CALL
                    ZVAL "Sharp\\Internal\\containsKey"
                    ARG_LIST
                      VAR
                        ZVAL "names"
                      ZVAL "vip"
        "#}
    );
}

/// ```php
/// #[\Sharp\Crossing(['set', null])]
/// public readonly \Sharp\Set $tags;
/// public function __construct(\Sharp\Set|array $tags, \Sharp\Set|array $ids)
/// {
///     $this->tags = \is_array($tags) ? new \Sharp\Set<string>($tags) : $tags;
///     $ids = \is_array($ids) ? new \Sharp\Set<int>($ids) : $ids;
/// }
/// ```
///
/// Plain PHP and a `List` argument pass a `Set` parameter any array of its elements, so a method with a body makes
/// each `Set` parameter a `Set` first. PHP sets a promoted property before the body runs, and a get-only one only
/// once, so a promoted `Set` parameter is a plain parameter beside the property it declares, `[129]`
/// `ZEND_ACC_PUBLIC | ZEND_ACC_READONLY`, which the body sets to the `Set`. A method without a body has no
/// statements.
/// A method without a body lowers its parameters' defaults as a method with one does, since the analysis types them
/// both: an interface's `Map` default is the `Map` literal a class's is.
#[test]
fn a_default_of_a_method_without_a_body_lowers_as_one_with_a_body() {
    let interface =
        Lowered::new("namespace App.Tenant;\n\ninterface Source\n{\n    int read(Map<string, int> limits = [:]);\n}\n");
    let class = Lowered::new(
        "namespace App.Tenant;\n\nclass Store\n{\n    public int read(Map<string, int> limits = [:]) => limits.count();\n}\n",
    );
    let parameters = |lowered: &Lowered| lowered.render(lowered.child(lowered.method_named("read"), 0));

    assert_eq!(parameters(&interface), parameters(&class));
}

#[test]
fn a_set_parameter_becomes_a_set_before_the_body_runs() {
    let interface =
        Lowered::new("namespace App.Tenant;\n\npublic interface Tagged\n{\n    void keep(Set<string> kept);\n}\n");
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\npublic class Order\n{\n    public Order(public Set<string> tags { get; }, Set<int> ids) {}\n}\n",
    );
    let body = |name: &str| lowered.render(lowered.child(lowered.method_named(name), 2));

    assert_eq!(
        property_groups(&lowered),
        [indoc! {r#"
            PROP_GROUP [129]
              SHARP_TYPE_ARGS
                ZVAL "Sharp\\Set"
                ZVAL "Set<string>"
              PROP_DECL
                PROP_ELEM
                  ZVAL "tags"
                  null
                  null
                  null
              ATTRIBUTE_LIST
                ATTRIBUTE_GROUP
                  ATTRIBUTE
                    ZVAL "Sharp\\Crossing"
                    ARG_LIST
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "set"
                          null
                        ARRAY_ELEM
                          ZVAL null
                          null
        "#}]
    );
    assert_eq!(
        lowered.render(lowered.child(lowered.method_named("__construct"), 0)),
        indoc! {r#"
            PARAM_LIST
              PARAM
                TYPE_UNION
                  ZVAL "Sharp\\Set"
                  TYPE [7]
                ZVAL "tags"
                null
                null
                null
                null
              PARAM
                TYPE_UNION
                  ZVAL "Sharp\\Set"
                  TYPE [7]
                ZVAL "ids"
                null
                null
                null
                null
              SHARP_TYPE_ARGS
                null
                ZVAL "Set<string>, Set<int>"
        "#}
    );
    assert_eq!(interface.render(interface.child(interface.method_named("keep"), 2)), "null\n");
    assert_eq!(
        body("__construct"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "tags"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "tags"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "tags"
                    ZVAL "string"
                  VAR
                    ZVAL "tags"
              ASSIGN
                VAR
                  ZVAL "ids"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "ids"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "ids"
                    ZVAL "int"
                  VAR
                    ZVAL "ids"
        "#}
    );
}

/// ```php
/// $prefix = "v";
/// $check = function (\Sharp\Set|array $tags) use ($prefix) { $tags = \is_array($tags) ? new \Sharp\Set<string>($tags) : $tags; return \Sharp\Internal\containsKey($tags, $prefix); };
/// $size = function (\Sharp\Set|array $tags) { $tags = \is_array($tags) ? new \Sharp\Set<string>($tags) : $tags; return \count($tags); };
/// return $check(new \Sharp\Set<string>(['a'])) ? $size(new \Sharp\Set<string>(['b'])) : 0;
/// ```
///
/// A list literal passed to a lambda's `Set` parameter is a `Set`, and plain PHP may pass a PHP array, so a lambda
/// makes each `Set` parameter a `Set` object first, as a method does. PHP's `fn` has no statements before its
/// expression, so a lambda with an expression body and a `Set` parameter is a `CLOSURE` whose `use` list captures what
/// the binder says it captures.
#[test]
fn a_lambda_with_a_set_parameter_is_a_closure_that_makes_it_a_set_first() {
    assert_eq!(
        body_in(
            "int run()",
            "        const prefix = \"v\";\n        const check = (Set<string> tags) => tags.contains(prefix);\n        const size = (Set<string> tags) => {\n            return tags.count();\n        };\n        return check([\"a\"]) ? size([\"b\"]) : 0;\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "prefix"
                ZVAL "v"
              ASSIGN
                VAR
                  ZVAL "check"
                CLOSURE "" @10-10
                  PARAM_LIST
                    PARAM
                      TYPE_UNION
                        ZVAL "Sharp\\Set"
                        TYPE [7]
                      ZVAL "tags"
                      null
                      null
                      null
                      null
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Set<string>"
                  CLOSURE_USES
                    ZVAL "prefix"
                  STMT_LIST
                    ASSIGN
                      VAR
                        ZVAL "tags"
                      CONDITIONAL
                        CALL
                          ZVAL "is_array"
                          ARG_LIST
                            VAR
                              ZVAL "tags"
                        SHARP_TYPE_ARGS
                          NEW
                            ZVAL "Sharp\\Set"
                            ARG_LIST
                              VAR
                                ZVAL "tags"
                          ZVAL "string"
                        VAR
                          ZVAL "tags"
                    RETURN
                      CALL
                        ZVAL "Sharp\\Internal\\containsKey"
                        ARG_LIST
                          VAR
                            ZVAL "tags"
                          VAR
                            ZVAL "prefix"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<bool(Set<string>)>"
                  null
              ASSIGN
                VAR
                  ZVAL "size"
                CLOSURE "" @11-13
                  PARAM_LIST
                    PARAM
                      TYPE_UNION
                        ZVAL "Sharp\\Set"
                        TYPE [7]
                      ZVAL "tags"
                      null
                      null
                      null
                      null
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Set<string>"
                  null
                  STMT_LIST
                    ASSIGN
                      VAR
                        ZVAL "tags"
                      CONDITIONAL
                        CALL
                          ZVAL "is_array"
                          ARG_LIST
                            VAR
                              ZVAL "tags"
                        SHARP_TYPE_ARGS
                          NEW
                            ZVAL "Sharp\\Set"
                            ARG_LIST
                              VAR
                                ZVAL "tags"
                          ZVAL "string"
                        VAR
                          ZVAL "tags"
                    RETURN
                      CALL
                        ZVAL "Sharp\\Internal\\size"
                        ARG_LIST
                          VAR
                            ZVAL "tags"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<int(Set<string>)>"
                  null
              RETURN
                CONDITIONAL
                  CALL
                    VAR
                      ZVAL "check"
                    ARG_LIST
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "Sharp\\Set"
                          ARG_LIST
                            ARRAY [3]
                              ARRAY_ELEM
                                ZVAL "a"
                                null
                        ZVAL "string"
                  CALL
                    VAR
                      ZVAL "size"
                    ARG_LIST
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "Sharp\\Set"
                          ARG_LIST
                            ARRAY [3]
                              ARRAY_ELEM
                                ZVAL "b"
                                null
                        ZVAL "string"
                  ZVAL 0
        "#}
    );
}

/// `App\Tenant\Order`, a plain PHP class whose rows a lazy chain reads.
const ORDER: (&str, &str) = (
    "src/App/Tenant/Order.php",
    "<?php\n\nnamespace App\\Tenant;\n\nfinal class Order\n{\n    public function __construct(public bool $paid, public string $number)\n    {\n    }\n}\n",
);

/// ```php
/// use Sharp\Internal\Sequence;
/// return Sequence::from(Sequence::from(Sequence::from(Sequence::from($orders)->filter(fn ($o) => $o->paid))
///     ->map(fn ($o) => $o->number))->take(100))->toList();
/// ```
///
/// A call of a lazy operation of `Iterable<T>`, spec section 12, runs the standard library's `IterableMembers` member
/// inline: the engine's `Sequence` of its receiver, then the operation on it. `from` gives a `Sequence` back as it is,
/// so a chain makes one `Sequence` from its receiver and each later operation calls the one before it gave. A receiver
/// that runs code, as the operation before it does, runs before the `from` call, as the member's call runs it.
#[test]
fn a_lazy_chain_runs_each_operation_inline_on_the_sequence_of_its_receiver() {
    assert_eq!(
        body_in(
            "List<string> run(Iterable<Order> orders)",
            "        return orders.filter(o => o.paid).map(o => o.number).take(100).toList();\n",
            &[ORDER]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                METHOD_CALL
                  STATIC_CALL
                    ZVAL "Sharp\\Internal\\Sequence"
                    ZVAL "from"
                    ARG_LIST
                      METHOD_CALL
                        STATIC_CALL
                          ZVAL "Sharp\\Internal\\Sequence"
                          ZVAL "from"
                          ARG_LIST
                            METHOD_CALL
                              STATIC_CALL
                                ZVAL "Sharp\\Internal\\Sequence"
                                ZVAL "from"
                                ARG_LIST
                                  METHOD_CALL
                                    STATIC_CALL
                                      ZVAL "Sharp\\Internal\\Sequence"
                                      ZVAL "from"
                                      ARG_LIST
                                        VAR
                                          ZVAL "orders"
                                    ZVAL "filter"
                                    ARG_LIST
                                      ARROW_FUNC "" @9-9
                                        PARAM_LIST
                                          PARAM
                                            null
                                            ZVAL "o"
                                            null
                                            null
                                            null
                                            null
                                        null
                                        PROP
                                          VAR
                                            ZVAL "o"
                                          ZVAL "paid"
                                        SHARP_TYPE_ARGS
                                          null
                                          ZVAL "Function<bool(App.Tenant.Order)>"
                                        null
                              ZVAL "map"
                              ARG_LIST
                                ARROW_FUNC "" @9-9
                                  PARAM_LIST
                                    PARAM
                                      null
                                      ZVAL "o"
                                      null
                                      null
                                      null
                                      null
                                  null
                                  PROP
                                    VAR
                                      ZVAL "o"
                                    ZVAL "number"
                                  SHARP_TYPE_ARGS
                                    null
                                    ZVAL "Function<string(App.Tenant.Order)>"
                                  null
                        ZVAL "take"
                        ARG_LIST
                          ZVAL 100
                  ZVAL "toList"
                  ARG_LIST
        "#}
    );
}

/// ```php
/// $held = $sizes;
/// $held = $sizes;
/// $small = \Sharp\Internal\Sequence::from($held)->filter(fn ($n) => $n < 10);
/// return \Sharp\Internal\Sequence::from(\Sharp\Internal\Sequence::from($small)->take(2))->toList();
/// ```
///
/// A `List` held as an `Iterable<T>` has the lazy operations, whatever was assigned to its place last, so its call
/// reads it through `from` too. A local that holds a chain's `Sequence` is read through `from` again, which gives that
/// `Sequence` back.
#[test]
fn a_list_held_as_an_iterable_and_a_local_holding_a_chain_are_read_through_from() {
    assert_eq!(
        body_in(
            "List<int> run(List<int> sizes)",
            "        Iterable<int> held = sizes;\n        held = sizes;\n        Iterable<int> small = held.filter(n => n < 10);\n        return small.take(2).toList();\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "held"
                VAR
                  ZVAL "sizes"
              ASSIGN
                VAR
                  ZVAL "held"
                VAR
                  ZVAL "sizes"
              ASSIGN
                VAR
                  ZVAL "small"
                METHOD_CALL
                  STATIC_CALL
                    ZVAL "Sharp\\Internal\\Sequence"
                    ZVAL "from"
                    ARG_LIST
                      VAR
                        ZVAL "held"
                  ZVAL "filter"
                  ARG_LIST
                    ARROW_FUNC "" @11-11
                      PARAM_LIST
                        PARAM
                          null
                          ZVAL "n"
                          null
                          null
                          null
                          null
                      null
                      BINARY_OP [20]
                        VAR
                          ZVAL "n"
                        ZVAL 10
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "Function<bool(int)>"
                      null
              RETURN
                METHOD_CALL
                  STATIC_CALL
                    ZVAL "Sharp\\Internal\\Sequence"
                    ZVAL "from"
                    ARG_LIST
                      METHOD_CALL
                        STATIC_CALL
                          ZVAL "Sharp\\Internal\\Sequence"
                          ZVAL "from"
                          ARG_LIST
                            VAR
                              ZVAL "small"
                        ZVAL "take"
                        ARG_LIST
                          ZVAL 2
                  ZVAL "toList"
                  ARG_LIST
        "#}
    );
}

/// ```php
/// return ($maybe === null ? null : \Sharp\Internal\Sequence::from($maybe)->filter(fn ($o) => $o->paid));
/// ```
///
/// PHP's `?->` cannot read a receiver through `from`, so a null-safe lazy operation is the conditional a null-safe
/// property call is, over the `Sequence` call. php-src writes each `null` as a `CONST`, which compiles to the same
/// value as the `ZVAL` the bridge writes.
#[test]
fn a_null_safe_lazy_operation_is_a_conditional_over_the_sequence_call() {
    assert_eq!(
        body_in(
            "Iterable<Order>? run(Iterable<Order>? maybe)",
            "        return maybe?.filter(o => o.paid);\n",
            &[ORDER]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "maybe"
                    ZVAL null
                  ZVAL null
                  METHOD_CALL
                    STATIC_CALL
                      ZVAL "Sharp\\Internal\\Sequence"
                      ZVAL "from"
                      ARG_LIST
                        VAR
                          ZVAL "maybe"
                    ZVAL "filter"
                    ARG_LIST
                      ARROW_FUNC "" @9-9
                        PARAM_LIST
                          PARAM
                            null
                            ZVAL "o"
                            null
                            null
                            null
                            null
                        null
                        PROP
                          VAR
                            ZVAL "o"
                          ZVAL "paid"
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "Function<bool(App.Tenant.Order)>"
                        null
        "#}
    );
}

/// ```php
/// public function many(\Sharp\Set|array ...$groups): int
/// {
///     $groups = \array_map(fn ($collection#1) => \is_array($collection#1) ? new \Sharp\Set<string>($collection#1) : $collection#1, $groups);
///     return \count($groups);
/// }
/// public static function op_Addition(\App\Tenant\Order $order, \Sharp\Set|array $tags): \App\Tenant\Order
/// {
///     $tags = \is_array($tags) ? new \Sharp\Set<string>($tags) : $tags;
///     return $order;
/// }
/// ```
///
/// A variadic `Set` parameter takes a list or a `Set` for each of its elements, so each list becomes a `Set`, under
/// its position or its name, and a null element of a nullable one stays null. An operator is a method, and makes each
/// `Set` parameter a `Set` first too.

#[test]
fn a_variadic_or_operator_set_parameter_becomes_a_set_before_the_body_runs() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Order\n{\n    public int many(Set<string> ...groups) => groups.count();\n\n    public static readonly Order operator +(Order order, Set<string> tags) => order;\n\n    public int maybe(Set<string>? ...groups) => groups.count();\n}\n",
    );
    let body = |name: &str| lowered.render(lowered.child(lowered.method_named(name), 2));

    assert_eq!(
        body("many"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "groups"
                CALL
                  ZVAL "array_map"
                  ARG_LIST
                    ARROW_FUNC "" @5-5
                      PARAM_LIST
                        PARAM
                          null
                          ZVAL "collection#1"
                          null
                          null
                          null
                          null
                      null
                      CONDITIONAL
                        CALL
                          ZVAL "is_array"
                          ARG_LIST
                            VAR
                              ZVAL "collection#1"
                        SHARP_TYPE_ARGS
                          NEW
                            ZVAL "Sharp\\Set"
                            ARG_LIST
                              VAR
                                ZVAL "collection#1"
                          ZVAL "string"
                        VAR
                          ZVAL "collection#1"
                      null
                      null
                    VAR
                      ZVAL "groups"
              RETURN
                CALL
                  ZVAL "count"
                  ARG_LIST
                    VAR
                      ZVAL "groups"
        "#}
    );
    assert_eq!(
        body("op_Addition"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "tags"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "tags"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Set"
                      ARG_LIST
                        VAR
                          ZVAL "tags"
                    ZVAL "string"
                  VAR
                    ZVAL "tags"
              RETURN
                VAR
                  ZVAL "order"
        "#}
    );
    assert_eq!(
        body("maybe"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "groups"
                CALL
                  ZVAL "array_map"
                  ARG_LIST
                    ARROW_FUNC "" @9-9
                      PARAM_LIST
                        PARAM
                          null
                          ZVAL "collection#1"
                          null
                          null
                          null
                          null
                      null
                      CONDITIONAL
                        CALL
                          ZVAL "is_array"
                          ARG_LIST
                            VAR
                              ZVAL "collection#1"
                        SHARP_TYPE_ARGS
                          NEW
                            ZVAL "Sharp\\Set"
                            ARG_LIST
                              VAR
                                ZVAL "collection#1"
                          ZVAL "string"
                        VAR
                          ZVAL "collection#1"
                      null
                      null
                    VAR
                      ZVAL "groups"
              RETURN
                CALL
                  ZVAL "count"
                  ARG_LIST
                    VAR
                      ZVAL "groups"
        "#}
    );
}

/// ```php
/// $standings = [$status];
/// $standings = [];
/// \Sharp\Internal\add($standings, $status);
/// return $standings;
/// ```
///
/// `standings = []` leaves the local a `List<Calc>`, whose `add` takes an element, so a case goes in as the case.
#[test]
fn a_backed_enum_value_goes_into_an_emptied_list_add_as_its_case() {
    assert_eq!(
        body_in(
            "List<Calc> run(Calc status)",
            "        List<Calc> standings = [status];\n        standings = [];\n        standings.add(status);\n        return standings;\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; enum Calc: string { case Active = 'a'; case Closed = 'c'; }")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "standings"
                ARRAY [3]
                  ARRAY_ELEM
                    VAR
                      ZVAL "status"
                    null
              ASSIGN
                VAR
                  ZVAL "standings"
                ARRAY [3]
              CALL
                ZVAL "Sharp\\Internal\\add"
                ARG_LIST
                  VAR
                    ZVAL "standings"
                  VAR
                    ZVAL "status"
              RETURN
                VAR
                  ZVAL "standings"
        "#}
    );
}

/// `sizes = []` leaves the local a `List<int>`, whose indexes come from `entries()`, so `[k, v]` is refused before
/// the lowering reads a key type.
#[test]
fn an_emptied_list_loop_by_key_and_value_is_refused_before_lowering() {
    let lowered = Lowered::with(
        &method_with(
            "int run(int extra)",
            "        let total = extra;\n        List<int> sizes = [1];\n        sizes = [];\n        for (const [index, size] of sizes) {\n            total += index + size;\n        }\n        return total;\n",
        ),
        &[],
    );

    assert_eq!(
        lowered.diagnostics(),
        ["12:37 compile error: `for (const [k, v] of x)` reads the keys of a `Map`, and this is a `List`."]
    );
    assert_eq!(lowered.nodes().len(), 0);
}

/// ```php
/// public function run(mixed $value, mixed $maybe) { $held = $maybe; return $value; }
/// ```
///
/// `Any` and `Any?` are both PHP's `mixed`, which already holds null and refuses `?`, so neither carries
/// `ZEND_TYPE_NULLABLE`. `[1]` is `ZEND_NAME_NOT_FQ`. An `Any` refuses null, spec section 24, so the parameter list
/// ends with the type texts a call from plain PHP is checked against, as for a generic class. A result of `mixed`
/// declares no PHP type, so a plain PHP method without one fits it, and it can hold a `Map` or a `Set`, so `[1]`,
/// `ZEND_SHARP_RESULT_CROSSES`, gives plain PHP the PHP array of one, spec section 12.
#[test]
fn any_and_nullable_any_are_mixed() {
    let lowered = Lowered::new(
        "class Report\n{\n    public Any run(Any value, Any? maybe)\n    {\n        Any? held = maybe;\n        return value;\n    }\n}\n",
    );
    let method = lowered.nodes().iter().position(|node| node.kind == sharp_kind::SHARP_AST_METHOD).expect("a method");

    assert_eq!(
        lowered.render(lowered.child(method as u32, 0)),
        indoc! {r#"
            PARAM_LIST
              PARAM
                ZVAL [1] "mixed"
                ZVAL "value"
                null
                null
                null
                null
              PARAM
                ZVAL [1] "mixed"
                ZVAL "maybe"
                null
                null
                null
                null
              SHARP_TYPE_ARGS
                null
                ZVAL "Any, Any?"
        "#}
    );
    assert_eq!(
        lowered.render(lowered.child(method as u32, 3)),
        indoc! {r#"
            SHARP_TYPE_ARGS [1]
              null
              ZVAL "Function<Any(Any, Any?)>"
        "#}
    );
    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "held"
                VAR
                  ZVAL "maybe"
              RETURN
                VAR
                  ZVAL "value"
        "#}
    );
}

/// ```php
/// public function run(int $extra): never
/// {
///     throw new \App\Tenant\Failure();
/// }
/// ```
///
/// Spec section 7: a `never` method is PHP's `never`, so PHP throws `TypeError` if it returns.
#[test]
fn a_never_method_is_php_never() {
    let lowered = Lowered::with(
        &method_with("never run(int extra)", "        throw new Failure();\n"),
        &[
            ("src/App/Tenant/Failure.php", "<?php namespace App\\Tenant; final class Failure extends \\Exception {}"),
            (
                "src/Stubs/Failure.sharp",
                "namespace Stubs;\n\nimport App.Tenant.Failure;\n\nextern Failure uses none;\n",
            ),
        ],
    );

    assert_eq!(
        member_in(&[lowered], "Report", &[0, 3]),
        "SHARP_TYPE_ARGS\n  ZVAL [1] \"never\"\n  ZVAL \"Function<never(int)>\"\n"
    );
}

/// ```php
/// public function run(\ValueError $error): never
/// {
///     throw $error;
/// }
/// ```
///
/// Spec sections 8 and 21: a `never` method's function type, which a closure of it keeps for `is`, has the result
/// `never`, which the engine fits within every result type.
#[test]
fn a_never_method_carries_a_never_result() {
    let lowered = Lowered::new(&method_with("never run(ValueError error)", "        throw error;\n"));

    assert_eq!(
        member_in(&[lowered], "Report", &[0, 3]),
        indoc! {r#"
            SHARP_TYPE_ARGS
              ZVAL [1] "never"
              ZVAL "Function<never(ValueError)>"
        "#}
    );
}

/// ```php
/// return fn () => throw $error;
/// ```
///
/// Spec sections 8 and 21: a lambda that always throws never returns, so its function type's result is `never`, and
/// `is` fits it within every function type's result, as a plain PHP `fn (): never` is.
#[test]
fn a_lambda_that_always_throws_carries_a_never_result() {
    let lowered = Lowered::new(&method_with("Any? run(ValueError error)", "        return () => throw error;\n"));
    let body = lowered.child(lowered.method_named("run"), 2);
    let lambda = lowered.child(lowered.child(body, 0), 0);

    assert_eq!(
        lowered.render(lowered.child(lambda, 3)),
        indoc! {r#"
            SHARP_TYPE_ARGS
              null
              ZVAL "Function<never()>"
        "#}
    );
}

/// Spec section 9: a parameter's default is any expression. One PHP takes as a constant expression stays as written,
/// and any other runs in a static closure the default calls, which the engine runs each time a call leaves the
/// argument out. PHP reads a property in a constant expression only of an enum case, so a property read runs in the
/// closure too.
///
/// ```php
/// public function run(int $at = (static function () { return \Words::distance("a", "b"); })(), int $step = 1 + 2): int
/// public function size(int $size = (static function () { return (new \Report())->count; })()): int
/// ```
#[test]
fn a_parameter_default_that_is_no_constant_expression_runs_in_a_static_closure() {
    let lowered = [Lowered::with(
        "class Report\n{\n    public int count { get; } = 7;\n\n    public int run(int at = Words.distance(\"a\", \"b\"), int step = 1 + 2)\n    {\n        return at + step;\n    }\n\n    public int size(int size = new Report().count) => size;\n}\n",
        &[WORDS],
    )];
    assert_eq!(
        member_in(&lowered, "Report", &[2, 0, 0, 2]),
        indoc! {r#"
            CALL
              CLOSURE [16] "" @10-10
                PARAM_LIST
                null
                STMT_LIST
                  RETURN
                    PROP
                      NEW
                        ZVAL "Report"
                        ARG_LIST
                      ZVAL "count"
                null
                null
              ARG_LIST
        "#}
    );

    assert_eq!(
        member_in(&lowered, "Report", &[1, 0, 0, 2]),
        indoc! {r#"
            CALL
              CLOSURE [16] "" @5-5
                PARAM_LIST
                null
                STMT_LIST
                  RETURN
                    STATIC_CALL
                      ZVAL "Words"
                      ZVAL "distance"
                      ARG_LIST
                        ZVAL "a"
                        ZVAL "b"
                null
                null
              ARG_LIST
        "#}
    );
    assert_eq!(member_in(&lowered, "Report", &[1, 0, 1, 2]), "BINARY_OP [1]\n  ZVAL 1\n  ZVAL 2\n");
}

/// ```php
/// public function run(): void
/// {
///     return;
/// }
/// ```
#[test]
fn a_void_method_returns_nothing() {
    let lowered = Lowered::new("class Report\n{\n    public void run()\n    {\n        return;\n    }\n}\n");

    assert_eq!(
        lowered.body(),
        indoc! {"
            STMT_LIST
              RETURN
                null
        "}
    );
}

/// ```php
/// public function find(int|string|null $id): \Lib\Calc|string|null { return null; }
/// ```
///
/// A union in parentheses with `?` after it is the `TYPE_UNION` list of its types in the order they are written,
/// then the name `null` with `ZEND_NAME_NOT_FQ`, as php-src's `union_type` rule builds `int|string|null`. The list
/// carries no `ZEND_TYPE_NULLABLE`, and `null` is on the line of the `?`.
#[test]
fn a_nullable_union_is_its_type_union_list_with_null_last() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Calc;\n\nclass Report\n{\n    public (Calc|string)? find(\n        (int|string)? id,\n    ) { return null; }\n}\n",
        &[("src/Lib/Calc.php", "<?php namespace Lib; final class Calc {}")],
    );
    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    let method = lowered.child(lowered.child(lowered.child(lowered.root(), 2), 2), 0);
    let parameters = lowered.child(method, 0);
    // The PHP return type, inside the `SHARP_TYPE_ARGS` that holds the method's function type.
    let return_type = lowered.child(lowered.child(method, 3), 0);

    assert_eq!(
        lowered.render(parameters),
        indoc! {r#"
            PARAM_LIST
              PARAM
                TYPE_UNION
                  ZVAL [1] "int"
                  ZVAL [1] "string"
                  ZVAL [1] "null"
                ZVAL "id"
                null
                null
                null
                null
              SHARP_TYPE_ARGS
                null
                ZVAL "(int|string)?"
        "#}
    );
    assert_eq!(
        lowered.render(return_type),
        indoc! {r#"
            TYPE_UNION
              ZVAL "Lib\\Calc"
              ZVAL [1] "string"
              ZVAL [1] "null"
        "#}
    );
    let parameter = lowered.child(lowered.child(parameters, 0), 0);
    let null_lines = [parameter, return_type].map(|union| lowered.nodes()[lowered.child(union, 2) as usize].line);
    assert_eq!(null_lines, [8, 7]);
}

/// ```php
/// $pick = fn(int|string $key, int|\Lib\Calc|null $fallback, int ...$rest) => count($rest);
/// return $pick(1, null, ...$extra);
/// ```
///
/// A lambda's parameters lower as a method's do: a union is a `TYPE_UNION`, a nullable union ends with `null`, and a
/// variadic parameter carries `ZEND_PARAM_VARIADIC`, which is 16. A spread into a local's lambda is an `UNPACK`.
#[test]
fn a_lambda_takes_union_and_variadic_parameters_and_a_spread_call() {
    assert_eq!(
        body_in(
            "int run(List<int> extra)",
            "        const pick = (int|string key, (int|Calc)? fallback, int ...rest) => rest.count();\n        return pick(1, null, ...extra);\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; final class Calc {}")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "pick"
                ARROW_FUNC "" @9-9
                  PARAM_LIST
                    PARAM
                      TYPE_UNION
                        ZVAL [1] "int"
                        ZVAL [1] "string"
                      ZVAL "key"
                      null
                      null
                      null
                      null
                    PARAM
                      TYPE_UNION
                        ZVAL [1] "int"
                        ZVAL "Lib\\Calc"
                        ZVAL [1] "null"
                      ZVAL "fallback"
                      null
                      null
                      null
                      null
                    PARAM [16]
                      ZVAL [1] "int"
                      ZVAL "rest"
                      null
                      null
                      null
                      null
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "int|string, Any?, Any?"
                  null
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "rest"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<int(int|string, (Lib.Calc|int)?, int)>"
                  null
              RETURN
                CALL
                  VAR
                    ZVAL "pick"
                  ARG_LIST
                    ZVAL 1
                    ZVAL null
                    UNPACK
                      VAR
                        ZVAL "extra"
        "#}
    );
}

/// ```php
/// $all = [...$extra, 1, ...<check List<int>>(\Lib\Calc::make())];
/// ```
///
/// A spread in a literal is an `UNPACK` of its value among the literal's elements, as php-src's grammar builds
/// `[...$extra]`. The list a plain PHP docblock claims is checked element by element first.
#[test]
fn a_spread_in_a_literal_is_an_unpack_among_its_elements() {
    assert_eq!(
        body_in(
            "int run(List<int> extra)",
            "        const all = [...extra, 1, ...Calc.make()];\n        return 1;\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { /** @return list<int> */ public static function make(): array { return []; } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "all"
                ARRAY [3]
                  UNPACK
                    VAR
                      ZVAL "extra"
                  ARRAY_ELEM
                    ZVAL 1
                    null
                  UNPACK
                    VERIFY_TYPE_ARGS
                      STATIC_CALL
                        ZVAL "Lib\\Calc"
                        ZVAL "make"
                        ARG_LIST
                      ZVAL "List<int>"
                      ZVAL "Lib\\Calc::make()"
              RETURN
                ZVAL 1
        "#}
    );
}

/// ```php
/// \Lib\Calc::sum(...$extra);
/// $this->run(1, ...$extra);
/// $made = new \Lib\Calc(...$extra);
/// return \Lib\largest($first, ...$extra);
/// ```
///
/// A spread argument is an `UNPACK` of its value, as php-src's grammar builds `...$extra`, into a static method, a
/// method, a constructor and a plain PHP function.
#[test]
fn a_spread_argument_is_an_unpack_of_its_value() {
    assert_eq!(
        Lowered::with(
            "namespace App.Tenant;\n\nimport Lib;\nimport Lib.Calc;\n\nclass Report\n{\n    public int run(int first, int ...extra)\n    {\n        Calc.sum(...extra);\n        this.run(1, ...extra);\n        const made = new Calc(...extra);\n        return Lib.largest(first, ...extra);\n    }\n}\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { public function __construct(int ...$n) {} public static function sum(int ...$n): int { return 0; } } function largest(int $first, int ...$rest): int { return max($first, ...$rest); }",
            )]
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              STATIC_CALL
                ZVAL "Lib\\Calc"
                ZVAL "sum"
                ARG_LIST
                  UNPACK
                    VAR
                      ZVAL "extra"
              METHOD_CALL
                VAR
                  ZVAL "this"
                ZVAL "run"
                ARG_LIST
                  ZVAL 1
                  UNPACK
                    VAR
                      ZVAL "extra"
              ASSIGN
                VAR
                  ZVAL "made"
                NEW
                  ZVAL "Lib\\Calc"
                  ARG_LIST
                    UNPACK
                      VAR
                        ZVAL "extra"
              RETURN
                CALL
                  ZVAL "Lib\\largest"
                  ARG_LIST
                    VAR
                      ZVAL "first"
                    UNPACK
                      VAR
                        ZVAL "extra"
        "#}
    );
}

/// ```php
/// return new \Lib\Calc($extra, rate: 2);
/// ```
///
/// The class is its full name with `ZEND_NAME_FQ`, which is 0.
#[test]
fn new_creates_the_imported_class_by_its_full_name() {
    assert_eq!(
        body_in(
            "Calc run(int extra)",
            "        return new Calc(extra, rate: 2);\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { public function __construct(int $start, int $rate) {} }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                NEW
                  ZVAL "Lib\\Calc"
                  ARG_LIST
                    VAR
                      ZVAL "extra"
                    NAMED_ARG
                      ZVAL "rate"
                      ZVAL 2
        "#}
    );
}

/// ```php
/// $page = new \Lib\PaginatedList($rows);
/// $payload = \Lib\Json::decode($body);
/// $found = $this->repository?->find($id);
/// $type = \Lib\PaginatedList::class;
/// ```
///
/// A plain PHP class's `@template` type arguments are erased, so those of its `new` and its `typeof` lower to nothing.
/// A call of its generic method, static or null-safe, carries them, since a PHP# method that overrides or implements it
/// reads them.
#[test]
fn type_arguments_of_a_plain_php_new_lower_to_nothing_and_of_a_call_to_its_type_arguments() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App.Tenant;

        import Lib.Json;
        import Lib.Order;
        import Lib.PaginatedList;
        import Lib.Repository;
        import Lib.WebhookPayload;

        class Report
        {
            private Repository? repository = null;

            public void run(List<Order> rows, string body, int id)
            {
                const page = new PaginatedList<Order>(rows);
                const payload = Json.decode<WebhookPayload>(body);
                const found = this.repository?.find<Order>(id);
                const type = typeof(PaginatedList<Order>);
            }
        }
    "},
        &[(
            "src/Lib/Json.php",
            "<?php namespace Lib; class Order {} class WebhookPayload {} /** @template T */ class PaginatedList { /** @param list<T> $rows */ public function __construct(array $rows) {} } final class Json { /** @template T @return T */ public static function decode(string $body): mixed { return null; } } interface Repository { /** @template T @return T|null */ public function find(int $id): mixed; }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "page"
                NEW
                  ZVAL "Lib\\PaginatedList"
                  ARG_LIST
                    VAR
                      ZVAL "rows"
              ASSIGN
                VAR
                  ZVAL "payload"
                STATIC_CALL
                  ZVAL "Lib\\Json"
                  ZVAL "decode"
                  ARG_LIST
                    VAR
                      ZVAL "body"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Lib.WebhookPayload"
              ASSIGN
                VAR
                  ZVAL "found"
                NULLSAFE_METHOD_CALL
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "repository"
                  ZVAL "find"
                  ARG_LIST
                    VAR
                      ZVAL "id"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Lib.Order"
              ASSIGN
                VAR
                  ZVAL "type"
                CLASS_NAME
                  ZVAL "Lib\\PaginatedList"
        "#}
    );
}

/// A bound that names a type parameter of its own class writes it as `Any?`: the bounds are the type arguments of an
/// object plain PHP creates, which has no type argument to give it, and a text that names one would be open.
#[test]
fn a_bound_writes_a_type_parameter_of_its_own_class_as_any() {
    let comparable = ("src/Demo/Comparable.sharp", "namespace Demo;\n\npublic interface Comparable<T>\n{\n}\n");
    let bounds = |declaration: &str| {
        let lowered = Lowered::with(&format!("namespace Demo;\n\n{declaration}"), &[comparable]);
        let members = lowered.child(lowered.child(lowered.root(), 2), 2);
        let metadata = lowered.child(members, lowered.nodes()[members as usize].child_count - 1);

        lowered.render(lowered.child(metadata, 1))
    };

    assert_eq!(
        [
            bounds("public class Sorted<TItem : Comparable<TItem>>\n{\n}\n"),
            bounds("public class Ranked<TKey, TItem : Comparable<TKey>>\n{\n}\n"),
        ],
        ["ZVAL \"Demo.Comparable<Any?>\"\n", "ZVAL \"Any?, Demo.Comparable<Any?>\"\n"]
    );
}

/// A call of a generic method carries the type arguments the checker found, written or inferred, as the last child of
/// its argument list: a `SHARP_TYPE_ARGS` without a `new`. A type parameter of the class the call is in is `$` and its
/// index, and one of the method the call is in is `#` and its index, which the engine reads from the method's own
/// call. A lambda writes them the same way, and the engine reads them from the method's call the lambda captured them
/// from: a lambda whose body, or a lambda in it, names a `#` is a `CLOSURE` whose `use` list ends with the method's
/// hidden local, by value. A method whose call needs its type arguments, or whose parameter names a PHP# class with type
/// arguments, a class value of one or of a type that is no class, or a type parameter, ends its parameter list with its metadata: a `SHARP_TYPE_ARGS` of the bounds of its
/// own type parameters and a type text list with each parameter's type, `Any?` for one the engine never checks. Plain
/// PHP's generics are erased, so a parameter of a plain PHP class with type arguments is never checked, and a call from
/// plain PHP gives a method's own type parameters none, so a parameter of one is never checked either.
#[test]
fn a_generic_call_carries_its_type_arguments_and_a_generic_method_its_metadata() {
    let entities = (
        "src/App/Entities.php",
        "<?php namespace App; abstract class DatabaseEntity {} final class Order extends DatabaseEntity {}",
    );
    let holder = (
        "src/App/Holder.php",
        "<?php namespace App; /** @template T */ final class Holder { /** @return T */ public function get(): mixed { return null; } }",
    );
    let r#box = ("src/App/Box.sharp", "namespace App;\n\npublic class Box<TValue>\n{\n    public Box() { }\n}\n");
    let pair =
        ("src/App/Pair.sharp", "namespace App;\n\npublic class Pair<TFirst, TSecond>\n{\n    public Pair() { }\n}\n");
    let paginated = (
        "src/App/PaginatedList.sharp",
        indoc! {"
        namespace App;

        public class PaginatedList<TItem : DatabaseEntity>
        {
            public PaginatedList() { }

            public Pair<TItem, TOther> pairWith<TOther>() => new Pair<TItem, TOther>();

            public Pair<TItem, TOther> again<TOther>() => this.pairWith<TOther>();

            public int checks<TOther>(Box<TOther> box, Box<TItem> own, Pair<Box<TOther>, Order> nested) => 1;
        }
    "},
    );
    let list = Lowered::with(paginated.1, &[entities, r#box, pair]);
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        public class Repository
        {
            public static List<T> repeat<T>(T value, int times) => [value];

            public List<Order> run(Order order) => Repository.repeat<Order>(order, 3);

            public List<Order> inferred(Order order) => Repository.repeat(order, 2);

            public List<T> forward<T : DatabaseEntity>(T item) => Repository.repeat<T>(item, 1);

            public Box<T> box<T : DatabaseEntity>() => new Box<T>();

            public Function<Box<T>()> later<T>() => () => new Box<T>();

            public Function<Function<List<T>()>()> nested<T>(T item) => () => () => Repository.repeat<T>(item, 1);

            public void show(PaginatedList<Order> page, int count) { }

            public void keep(Holder<Order> holder) { }

            public List<Any?> unbound() => Repository.repeat(new Holder<Any?>().get(), 4);

            public void kinds(Class<PaginatedList<Order>> pages, Class<PaginatedList> any, Class<Order> order, Class<Holder<Order>> holders) { }

            public void types(Class<int|string> either, Class<int> number, Class<Any> anything) { }
        }
    "},
        &[entities, holder, r#box, pair, paginated],
    );

    let call = |count: u32, type_arguments: &str| {
        format!(
            indoc! {r#"
                STMT_LIST
                  RETURN
                    STATIC_CALL
                      ZVAL "App\\Repository"
                      ZVAL "repeat"
                      ARG_LIST
                        VAR
                          ZVAL "{}"
                        ZVAL {}
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "{}"
            "#},
            if count == 1 { "item" } else { "order" },
            count,
            type_arguments,
        )
    };
    // Spec section 22: a call that gives a generic method its type arguments checks the result against the type they
    // give, and one that gives its own method's type parameter leaves the check to the call of that method.
    let checked = |count: u32| {
        format!(
            indoc! {r#"
                STMT_LIST
                  RETURN
                    VERIFY_TYPE_ARGS
                      STATIC_CALL
                        ZVAL "App\\Repository"
                        ZVAL "repeat"
                        ARG_LIST
                          VAR
                            ZVAL "order"
                          ZVAL {}
                          SHARP_TYPE_ARGS
                            null
                            ZVAL "App.Order"
                      ZVAL "List<Any?>, List<App.Order>"
                      ZVAL "App.Repository.repeat()"
            "#},
            count,
        )
    };
    assert_eq!(lowered.body(), checked(3));
    assert_eq!(lowered.body_of("inferred"), checked(2));
    // `new Holder()` binds no `T`, so `get()` gives a type argument nothing chose, which the engine takes as `Any?`.
    assert_eq!(
        lowered.body_of("unbound"),
        indoc! {r#"
            STMT_LIST
              RETURN
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "App\\Repository"
                    ZVAL "repeat"
                    ARG_LIST
                      METHOD_CALL
                        NEW
                          ZVAL "App\\Holder"
                          ARG_LIST
                        ZVAL "get"
                        ARG_LIST
                      ZVAL 4
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "Any?"
                  ZVAL "List<Any?>"
                  ZVAL "App.Repository.repeat()"
        "#}
    );
    assert_eq!(lowered.body_of("forward"), call(1, "#0"));
    assert_eq!(
        lowered.body_of("box"),
        indoc! {r##"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "App\\Box"
                    ARG_LIST
                  ZVAL "#0"
        "##}
    );
    assert_eq!(
        lowered.body_of("later"),
        indoc! {r##"
            STMT_LIST
              RETURN
                CLOSURE "" @15-15
                  PARAM_LIST
                  CLOSURE_USES
                    ZVAL "\0<sharp>\0types"
                  STMT_LIST
                    RETURN
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "App\\Box"
                          ARG_LIST
                        ZVAL "#0"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<App.Box<#0>()>"
                  null
        "##}
    );
    assert_eq!(
        lowered.body_of("nested"),
        indoc! {r##"
            STMT_LIST
              RETURN
                CLOSURE "" @17-17
                  PARAM_LIST
                  CLOSURE_USES
                    ZVAL "item"
                    ZVAL "\0<sharp>\0types"
                  STMT_LIST
                    RETURN
                      CLOSURE "" @17-17
                        PARAM_LIST
                        CLOSURE_USES
                          ZVAL "item"
                          ZVAL "\0<sharp>\0types"
                        STMT_LIST
                          RETURN
                            STATIC_CALL
                              ZVAL "App\\Repository"
                              ZVAL "repeat"
                              ARG_LIST
                                VAR
                                  ZVAL "item"
                                ZVAL 1
                                SHARP_TYPE_ARGS
                                  null
                                  ZVAL "#0"
                        SHARP_TYPE_ARGS [1]
                          null
                          ZVAL "Function<List<#0>()>"
                        null
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<Function<List<#0>()>()>"
                  null
        "##}
    );
    assert_eq!(
        list.body_of("pairWith"),
        indoc! {r##"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "App\\Pair"
                    ARG_LIST
                  ZVAL "$0, #0"
        "##}
    );
    assert_eq!(
        list.body_of("again"),
        indoc! {r##"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "this"
                      ZVAL "pairWith"
                      ARG_LIST
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "#0"
                    VAR
                      ZVAL "this"
                    ZVAL "pairWith"
                    ZVAL "App.Pair<$0, #0>"
                    ZVAL "App.PaginatedList.pairWith()"
        "##}
    );

    let metadata = |bounds: &str, parameters: &str| format!("  SHARP_TYPE_ARGS\n    {bounds}\n    {parameters}\n");
    // A call from plain PHP gives a method's own type parameter no type argument, so a parameter of one has no check.
    assert!(
        lowered.parameters_of("repeat").ends_with(&metadata(r#"ZVAL "Any?""#, "null")),
        "{}",
        lowered.parameters_of("repeat")
    );
    assert!(lowered.parameters_of("forward").ends_with(&metadata(r#"ZVAL "App.DatabaseEntity""#, "null")));
    // A class all of whose type arguments are the method's own takes any object of it, and one that holds such a class
    // as its type argument checks the class.
    assert!(
        list.parameters_of("checks")
            .ends_with(&metadata(r#"ZVAL "Any?""#, r##"ZVAL "Any?, App.Box<$0>, App.Pair<App.Box<#0>, App.Order>""##)),
        "{}",
        list.parameters_of("checks")
    );
    assert!(
        lowered.parameters_of("show").ends_with(&metadata("null", r#"ZVAL "App.PaginatedList<App.Order>, Any?""#)),
        "{}",
        lowered.parameters_of("show")
    );
    // PHP's `string` type checks no class value, so one of a PHP# class with type arguments is checked as its object is.
    assert!(
        lowered
            .parameters_of("kinds")
            .ends_with(&metadata("null", r#"ZVAL "Class<App.PaginatedList<App.Order>>, Any?, Any?, Any?""#)),
        "{}",
        lowered.parameters_of("kinds")
    );
    // A class value of a type that is no class is only the text `typeof` gives that type, which PHP's `string` type
    // doesn't check.
    assert!(
        lowered.parameters_of("types").ends_with(&metadata("null", r#"ZVAL "Class<int|string>, Class<int>, Any?""#)),
        "{}",
        lowered.parameters_of("types")
    );
    assert_eq!(list.parameters_of("pairWith"), format!("PARAM_LIST\n{}", metadata(r#"ZVAL "Any?""#, "null")));
    assert!(!lowered.parameters_of("run").contains("SHARP_TYPE_ARGS"));
    assert!(!list.parameters_of("__construct").contains("SHARP_TYPE_ARGS"));
    assert!(!lowered.parameters_of("keep").contains("SHARP_TYPE_ARGS"), "{}", lowered.parameters_of("keep"));
}

/// A value that enters PHP# from plain PHP is checked, as a parameter checks an argument from plain PHP: a call the
/// checker resolved to plain PHP checks its result in a `VERIFY_TYPE_ARGS` that names the call, wherever the value goes,
/// whether a typed local, a `let`, an argument, a return or a property write takes it. A property has its PHP# type
/// around its PHP type, which PHP's typed property check reads on each write plain PHP makes, and a write from PHP#
/// skips. A PHP# call's return, a call of a function a property holds and a type with nothing to check need none.
#[test]
fn a_value_from_plain_php_is_checked_where_it_enters_php_sharp() {
    let r#box = ("src/App/Box.sharp", "namespace App;\n\npublic class Box<TValue>\n{\n    public Box() { }\n}\n");
    let order = (
        "src/App/Order.sharp",
        "namespace App;\n\npublic class Order\n{\n    private static Box<Order>? latest = null;\n\n    public static Box<Order> make() => new Box<Order>();\n}\n",
    );
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        import Lib;
        import Lib.Pager;

        public class Shelf<TItem>
        {
            public Box<Order>? auto { get; set; } = null;

            public Box<TItem>? own { get; set; } = null;

            public Box<Order>? logged
            {
                get => field;
                set { field = value; }
            } = null;

            protected Box<Order>? inherited = null;

            private Box<Order>? hidden = null;

            public Box<Order>? fixed { get; private set; } = null;

            public Box<Order>? created
            {
                get => field;
                init { field = value; }
            }

            public int count { get; set; } = 0;

            private Function<Box<Order>()> maker = () => new Box<Order>();

            public Shelf(public Box<Order>? promoted { get; set; }, public Box<Order>? frozen { get; }) { }

            public void run()
            {
                Box<Order> box = Pager.orders();
                box = Pager.orders();
                this.keep(box);
                let untyped = Pager.orders();
                this.keep(Pager.orders());
                this.auto = Pager.orders();
                Box<Order> made = Order.make();
                Box<Order> held = this.maker();
                int count = Pager.count();
            }

            public Box<Order> give()
            {
                return Pager.orders();
            }

            public Box<Order> listed()
            {
                return Lib.orders();
            }

            public void keep(Box<Order> box) { }
        }
        "},
        &[
            r#box,
            order,
            (
                "src/Lib/Pager.php",
                "<?php\n\nnamespace Lib;\n\nuse App\\Box;\n\nfinal class Pager\n{\n    /** @return Box<\\App\\Order> */\n    public static function orders(): Box\n    {\n        return new Box();\n    }\n\n    public static function count(): int\n    {\n        return 1;\n    }\n}\n",
            ),
            (
                "src/Lib/orders.php",
                "<?php\n\n/** @return \\App\\Box<\\App\\Order> */\nfunction orders(): \\App\\Box\n{\n    return new \\App\\Box();\n}\n",
            ),
            ("src/Stubs/Externs.sharp", "namespace Stubs;\n\nextern namespace Lib for orders;\n"),
        ],
    );

    // `Pager.orders()`, checked, at the depth `depth`.
    let orders = |depth: usize| {
        let lines = [
            "VERIFY_TYPE_ARGS",
            "  STATIC_CALL",
            r#"    ZVAL "Lib\\Pager""#,
            r#"    ZVAL "orders""#,
            "    ARG_LIST",
            r#"  ZVAL "App.Box<App.Order>""#,
            r#"  ZVAL "Lib\\Pager::orders()""#,
        ];

        lines.map(|line| format!("{}{line}\n", "  ".repeat(depth))).concat()
    };
    let assign = |variable: &str| format!("  ASSIGN\n    VAR\n      ZVAL \"{variable}\"\n{}", orders(2));
    let unchecked = indoc! {r#"
          ASSIGN
            VAR
              ZVAL "made"
            STATIC_CALL
              ZVAL "App\\Order"
              ZVAL "make"
              ARG_LIST
          ASSIGN
            VAR
              ZVAL "held"
            CALL
              PROP
                VAR
                  ZVAL "this"
                ZVAL "maker"
              ARG_LIST
          ASSIGN
            VAR
              ZVAL "count"
            STATIC_CALL
              ZVAL "Lib\\Pager"
              ZVAL "count"
              ARG_LIST
    "#};
    assert_eq!(
        lowered.body(),
        [
            "STMT_LIST\n".to_owned(),
            assign("box"),
            assign("box"),
            "  METHOD_CALL\n    VAR\n      ZVAL \"this\"\n    ZVAL \"keep\"\n    ARG_LIST\n      VAR\n        ZVAL \"box\"\n".to_owned(),
            assign("untyped"),
            format!("  METHOD_CALL\n    VAR\n      ZVAL \"this\"\n    ZVAL \"keep\"\n    ARG_LIST\n{}", orders(3)),
            format!("  ASSIGN\n    PROP\n      VAR\n        ZVAL \"this\"\n      ZVAL \"auto\"\n{}", orders(2)),
            unchecked.lines().flat_map(|line| ["  ", line, "\n"]).collect(),
        ]
        .concat()
    );
    assert_eq!(lowered.body_of("give"), format!("STMT_LIST\n  RETURN\n{}", orders(2)));
    // A plain PHP function's result names the function.
    assert_eq!(
        lowered.body_of("listed"),
        indoc! {r#"
            STMT_LIST
              RETURN
                VERIFY_TYPE_ARGS
                  CALL
                    ZVAL "orders"
                    ARG_LIST
                  ZVAL "App.Box<App.Order>"
                  ZVAL "orders()"
        "#}
    );

    let tree = lowered.tree();
    // A property's PHP# type stands around its PHP type, whatever the property's visibility and accessors, with a type
    // parameter of its class as `$0`, and a promoted one's around its parameter's.
    let typed = |property: &str, text: &str| {
        format!(
            "SHARP_TYPE_ARGS\n          ZVAL [256] \"App\\\\Box\"\n          ZVAL \"{text}\"\n        PROP_DECL\n          PROP_ELEM\n            ZVAL \"{property}\"\n"
        )
    };
    for (property, text) in [
        ("auto", "App.Box<App.Order>?"),
        ("own", "App.Box<$0>?"),
        ("logged", "App.Box<App.Order>?"),
        ("inherited", "App.Box<App.Order>?"),
        ("hidden", "App.Box<App.Order>?"),
        ("fixed", "App.Box<App.Order>?"),
        ("created", "App.Box<App.Order>?"),
    ] {
        assert!(tree.contains(&typed(property, text)), "{property}: {tree}");
    }
    let static_tree = Lowered::with(order.1, &[r#box]).tree();
    assert!(static_tree.contains(&typed("latest", "App.Box<App.Order>?")), "latest: {static_tree}");
    for parameter in ["promoted", "frozen"] {
        let typed = format!(
            "SHARP_TYPE_ARGS\n              ZVAL [256] \"App\\\\Box\"\n              ZVAL \"App.Box<App.Order>?\"\n            ZVAL \"{parameter}\"\n"
        );
        assert!(tree.contains(&typed), "{parameter}: {tree}");
    }
    // Each of the seven properties of `Shelf` above, and no other: a method's result type holds its function type
    // instead.
    assert_eq!(
        tree.matches("SHARP_TYPE_ARGS\n          ZVAL [256] \"App\\\\Box\"\n          ZVAL \"App.").count(),
        7,
        "{tree}"
    );
    // PHP's typed property check runs the check, so a property takes no `set` hook for it: only a written `set` or
    // `init` body is a hook.
    assert!(!tree.contains("VERIFY_TYPE_ARGS ["), "{tree}");
    assert_eq!(tree.matches("PROPERTY_HOOK \"set\"").count(), 2, "{tree}");
    assert_eq!(tree.matches("PROPERTY_HOOK \"get\"").count(), 2, "{tree}");
}

/// A collection the project's plain PHP returns is checked element by element where it enters PHP#, since its type is
/// a docblock nothing checks. Plain PHP's `array-key` arrives as `int|string`, and an array keyed by it is a `List` or
/// a `Map`, spec section 12, so an `array<array-key, int>` is checked as a `List<int>|Map<int|string, int>` and a bare
/// `array` as a `List<Any?>|Map<int|string, Any?>`, each keeping the PHP array plain PHP gave. A collection PHP's
/// internal functions return, which the standard library alone calls, is not: the engine guarantees their types.
/// Neither is a `List` whose elements take any value.
#[test]
fn a_collection_the_project_returns_from_plain_php_is_checked_element_by_element() {
    let body = Lowered(common::checked(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Report.sharp",
        "namespace Sharp;\n\nimport Lib.Calc;\n\nclass Report\n{\n    public int run()\n    {\n        let ints = Calc.ints();\n        let keyed = Calc.keyed();\n        let untyped = Calc.untyped();\n        let anything = Calc.anything();\n        let letters = global.str_split(\"ab\");\n        return 1;\n    }\n}\n",
        &[(
            "src/Lib/Calc.php",
            "<?php namespace Lib; final class Calc { /** @return list<int> */ public static function ints(): array { return []; } /** @return array<array-key, int> */ public static function keyed(): array { return []; } public static function untyped(): array { return []; } /** @return list<mixed> */ public static function anything(): array { return []; } }",
        )],
        lower,
    ))
    .body();

    assert_eq!(body.matches("VERIFY_TYPE_ARGS").count(), 3, "{body}");
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"").count(), 0, "{body}");
    assert!(body.contains("ZVAL \"List<int>\"\n      ZVAL \"Lib\\\\Calc::ints()\""), "{body}");
    assert!(body.contains("ZVAL \"List<int>|Map<int|string, int>\"\n      ZVAL \"Lib\\\\Calc::keyed()\""), "{body}");
    assert!(
        body.contains("ZVAL \"List<Any?>|Map<int|string, Any?>\"\n      ZVAL \"Lib\\\\Calc::untyped()\""),
        "{body}"
    );
}

/// A type argument a plain PHP value fixes as a refinement PHP# writes as a wider type carries that type's text:
/// `list<int>` is `List<int>`, `array{a: int}` is `Map<string, int>`, `non-empty-string` is `string`, `positive-int` is
/// `int` and `class-string` is `Class<Object>`. A list or map literal carries its collection's text, as `[1, 2]` does
/// `List<int>`, and keeps a `Set` in it a `Set`. A written type argument carries its own text.
#[test]
fn a_type_argument_a_plain_php_refinement_fixes_carries_its_php_sharp_text() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        import Lib.Pager;

        public class Registry
        {
            public static T keep<T>(T value) => value;

            public void run(Set<string> tags)
            {
                Registry.keep(Pager.list());
                Registry.keep(Pager.text());
                Registry.keep(Pager.count());
                Registry.keep(Pager.class());
                Registry.keep<Map<string, int>>(Pager.shape());
                Registry.keep<int|string>(Pager.key());
                Registry.keep(Pager.shape());
                Registry.keep([1, 2]);
                Registry.keep([\"k\": [1]]);
                Registry.keep([tags]);
            }
        }
        "},
        &[(
            "src/Lib/Pager.php",
            "<?php\n\nnamespace Lib;\n\nfinal class Pager\n{\n    /** @return list<int> */\n    public static function list(): array\n    {\n        return [1];\n    }\n\n    /** @return non-empty-string */\n    public static function text(): string\n    {\n        return 'a';\n    }\n\n    /** @return positive-int */\n    public static function count(): int\n    {\n        return 1;\n    }\n\n    /** @return class-string */\n    public static function class(): string\n    {\n        return self::class;\n    }\n\n    /** @return array{a: int} */\n    public static function shape(): array\n    {\n        return ['a' => 1];\n    }\n\n    /** @return array-key */\n    public static function key(): int|string\n    {\n        return 1;\n    }\n}\n",
        )],
    );

    let body = lowered.body();
    assert_eq!(body.matches("SHARP_TYPE_ARGS").count(), 12, "{body}");
    assert_eq!(body.matches("VERIFY_TYPE_ARGS").count(), 13, "{body}");
    for (text, calls) in [
        // Two type arguments, and the check of the list `Pager.list()` returns.
        ("List<int>", 3),
        // A type argument, and the check of the result of the call that gives it, spec section 22, which reads a
        // collection alone and names the type argument. The `Set` the parameter `tags` makes takes `string` too, and
        // the `string` `Pager.text()` returns is checked as text, spec section 18.
        ("string", 4),
        ("int", 2),
        ("Class<Object>", 2),
        ("Map<string, int>", 2),
        ("Map<Any?, Any?>, Map<string, int>", 2),
        // The check of the `int|string` `Pager.key()` returns is one, since it may be text, spec section 18.
        ("int|string", 3),
        // The `Map` the literal makes, with its own type, since its place names the method's type parameter.
        ("string, List<int>", 1),
        ("Map<string, List<int>>", 1),
        ("List<Set<string>>", 1),
        ("List<Any?>, List<Set<string>>", 1),
    ] {
        assert_eq!(body.matches(&format!("ZVAL \"{text}\"\n")).count(), calls, "{text}: {body}");
    }
}

/// A test of a class with type arguments or of a type parameter, in `is`, `as` and a `match` arm, and `typeof` of a type
/// parameter, read the type arguments while the code runs: a `SHARP_IS_TYPE` of the value and the type text, which binds
/// the local a `match` arm tests to itself, and a `SHARP_TYPE_OF` of the type text, written as `new` writes its type
/// arguments. None runs as `instanceof` a class named for a type parameter, which no value is.
#[test]
fn a_test_and_typeof_of_a_type_with_type_arguments_read_them_while_the_code_runs() {
    let entities = (
        "src/App/Entities.php",
        "<?php namespace App; abstract class DatabaseEntity {} final class Order extends DatabaseEntity {}",
    );
    let r#box = (
        "src/App/Box.sharp",
        "namespace App;\n\npublic class Box<TValue>\n{\n    public Box() { }\n\n    public bool holds(Any value) => value is TValue;\n}\n",
    );
    let generic = Lowered::with(r#box.1, &[entities]);
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        public class Shelf
        {
            public bool boxed(Any value) => value is Box<Order>;

            public bool kept<T>(Any value) => value is T;

            public T? cast<T>(Any value) => value as T;

            public int arm<T>(Any value) => match (value) { T => 1, default => 0 };

            public Class<T> kind<T>() => typeof(T);
        }
    "},
        &[entities, r#box],
    );

    let test = |text: &str| {
        format!("STMT_LIST\n  RETURN\n    SHARP_IS_TYPE\n      VAR\n        ZVAL \"value\"\n      ZVAL \"{text}\"\n")
    };

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert_eq!(generic.body_of("holds"), test("$0"));
    assert_eq!(lowered.body_of("boxed"), test("App.Box<App.Order>"));
    assert_eq!(lowered.body_of("kept"), test("#0"));
    assert_eq!(
        lowered.body_of("cast"),
        "STMT_LIST\n  RETURN\n    CONDITIONAL\n      SHARP_IS_TYPE\n        ASSIGN\n          VAR\n            ZVAL \"as#1\"\n          VAR\n            ZVAL \"value\"\n        ZVAL \"#0\"\n      VAR\n        ZVAL \"as#1\"\n      ZVAL null\n"
    );
    assert_eq!(
        lowered.body_of("arm"),
        "STMT_LIST\n  RETURN\n    MATCH\n      ZVAL true\n      MATCH_ARM_LIST\n        MATCH_ARM\n          EXPR_LIST\n            SHARP_IS_TYPE\n              ASSIGN\n                VAR\n                  ZVAL \"value\"\n                VAR\n                  ZVAL \"value\"\n              ZVAL \"#0\"\n          ZVAL 1\n        MATCH_ARM\n          null\n          ZVAL 0\n"
    );
    assert_eq!(lowered.body_of("kind"), "STMT_LIST\n  RETURN\n    SHARP_TYPE_OF\n      ZVAL \"#0\"\n");
}

/// `typeof` of a type that is no class is a `SHARP_TYPE_OF` of its type text, as `typeof(T)` is when `T` runs as that
/// type, so the engine gives its class value. A nullable or union type is one type, spelled whole. `typeof(Self)` is
/// PHP's `static::class`, as a static call through `Self` is PHP's `static::method()`.
#[test]
fn typeof_of_a_type_that_is_no_class_spells_its_type() {
    let lowered = Lowered::new(indoc! {"
        namespace App;

        public class Order
        {
            public static string defaultTag() => \"div\";

            public static Any whole() => typeof(int);

            public static Any nullable() => typeof(int?);

            public static Any either() => typeof(string|int);

            public static Any held() => typeof((Order|int)?);

            public static Any orders() => typeof(List<Order>);

            public static Any counts() => typeof(Map<string, int>);

            public static Any numbers() => typeof(Set<int>);

            public static Any own() => typeof(Self);

            public static string tag() => Self.defaultTag();
        }
    "});
    let type_of = |text: &str| format!("STMT_LIST\n  RETURN\n    SHARP_TYPE_OF\n      ZVAL \"{text}\"\n");

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert_eq!(lowered.body_of("whole"), type_of("int"));
    assert_eq!(lowered.body_of("nullable"), type_of("int?"));
    assert_eq!(lowered.body_of("either"), type_of("int|string"));
    assert_eq!(lowered.body_of("held"), type_of("(App.Order|int)?"));
    assert_eq!(lowered.body_of("orders"), type_of("List<App.Order>"));
    assert_eq!(lowered.body_of("counts"), type_of("Map<string, int>"));
    assert_eq!(lowered.body_of("numbers"), type_of("Set<int>"));
    assert_eq!(lowered.body_of("own"), "STMT_LIST\n  RETURN\n    CLASS_NAME\n      ZVAL [1] \"static\"\n");
    assert_eq!(
        lowered.body_of("tag"),
        "STMT_LIST\n  RETURN\n    STATIC_CALL\n      ZVAL [1] \"static\"\n      ZVAL \"defaultTag\"\n      ARG_LIST\n"
    );
}

/// `new TItem(…)` is a `NEW` that names no class under the `SHARP_TYPE_ARGS` of `TItem`'s text, so the engine creates
/// the type argument with its own type arguments. A static member of `TItem` is read on the class `SHARP_TYPE_OF`
/// gives, as PHP's `$class::member` reads one, and a static method of it is never inlined, since the type argument may
/// declare its own.
#[test]
fn new_and_a_static_member_of_a_type_parameter_read_its_class_while_the_code_runs() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        public class Builder<TItem : Maker>
        {
            public Builder() { }

            public TItem create() => new TItem(TItem.LIMIT);

            public int made<TOther : Maker>() => TOther.make();

            public void counted()
            {
                TItem.count = 2;
            }
        }
    "},
        &[(
            "src/App/Maker.sharp",
            "namespace App;\n\npublic abstract class Maker\n{\n    public const int LIMIT = 3;\n\n    public static int count { get; set; } = 0;\n\n    public required Maker(public int size { get; }) { }\n\n    public static int make() => 1;\n}\n",
        )],
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert_eq!(
        lowered.body_of("create"),
        "STMT_LIST\n  RETURN\n    SHARP_TYPE_ARGS\n      NEW\n        null\n        ARG_LIST\n          CLASS_CONST\n            SHARP_TYPE_OF\n              ZVAL \"$0\"\n            ZVAL \"LIMIT\"\n      ZVAL \"$0\"\n"
    );
    assert_eq!(
        lowered.body_of("made"),
        "STMT_LIST\n  RETURN\n    STATIC_CALL\n      SHARP_TYPE_OF\n        ZVAL \"#0\"\n      ZVAL \"make\"\n      ARG_LIST\n"
    );
    assert_eq!(
        lowered.body_of("counted"),
        "STMT_LIST\n  ASSIGN\n    STATIC_PROP\n      SHARP_TYPE_OF\n        ZVAL \"$0\"\n      ZVAL \"count\"\n    ZVAL 2\n"
    );
}

/// A list's generic member such as `map` runs as the engine function it inlines to, which takes no type arguments, as a
/// call of any built-in function does.
#[test]
fn a_generic_member_call_on_a_list_carries_no_type_arguments() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        public class Prices
        {
            public static List<string> labels(List<int> prices) => prices.map(price => (string) price);
        }
    "},
        &[],
    );

    // A call with type arguments is a `SHARP_TYPE_ARGS` around the call. The lambda's own holds its function type.
    assert!(
        lowered
            .body_of("labels")
            .starts_with("STMT_LIST\n  RETURN\n    CALL\n      ZVAL \"Sharp\\\\Internal\\\\map\"\n"),
        "{}",
        lowered.body_of("labels")
    );
}

/// A PHP# generic class ends with its metadata, a `SHARP_TYPE_ARGS` without a `new` whose second text is its bounds:
/// the type text of each type parameter's bound, `Any?` for one without a bound. It declares its hidden type-argument
/// slot from it. A class without type parameters, whose header gives no type arguments, has no metadata. `new` of the
/// class is a `SHARP_TYPE_ARGS` over the `NEW`, whose text is the type arguments the checker found, each in its full
/// dotted name. `new Self` gives the new object `this`'s type arguments, so its text is null. A type argument
/// that names a type parameter of the class writes it as `$` and its index, and the engine gives it `this`'s type
/// argument at that index. One that names a method's own type parameter writes it as `#` and its index, and the engine
/// gives it the method's own type argument at that index.
#[test]
fn new_of_a_generic_php_sharp_class_carries_its_type_arguments() {
    let files = lowered_each(
        &[
            (
                "src/App/PaginatedList.sharp",
                indoc! {"
                namespace App;

                public class PaginatedList<TItem : DatabaseEntity, TKey>
                {
                    public required PaginatedList(private List<TItem> rows)
                    {
                    }

                    public PaginatedList<TItem, TKey> copy() => new Self(this.rows);

                    public PaginatedList<TItem, List<TKey>?> nested() => new PaginatedList<TItem, List<TKey>?>(this.rows);
                }
            "},
            ),
            (
                "src/App/Report.sharp",
                indoc! {"
                namespace App;

                public class Report
                {
                    public PaginatedList<Order, int> run(List<Order> rows) => new PaginatedList<Order, int>(rows);

                    public PaginatedList<TItem, int> open<TItem : DatabaseEntity>(List<TItem> rows) => new PaginatedList<TItem, int>(rows);
                }
            "},
            ),
        ],
        &[(
            "src/App/Entities.php",
            "<?php namespace App; abstract class DatabaseEntity {} final class Order extends DatabaseEntity {}",
        )],
    );
    let list = class_in(&files, "PaginatedList").0;
    let lowered = class_in(&files, "Report").0;
    let last_member = |lowered: &Lowered| {
        let members = lowered.child(lowered.child(lowered.root(), 2), 2);

        lowered.child(members, lowered.nodes()[members as usize].child_count - 1)
    };

    assert_eq!(
        list.render(last_member(list)),
        indoc! {r#"
            SHARP_CLASS_METADATA
              null
              ZVAL "App.DatabaseEntity, Any?"
              null
              ZVAL "TItem, TKey\n$rows set private: List<$0>\n__construct: Function<Any?(List<$0>)>\ncopy: Function<App.PaginatedList<$0, $1>()>\nnested: Function<App.PaginatedList<$0, List<$1>?>()>\nparse: Function<Sharp.Result<App.PaginatedList<$0, $1>, Sharp.ParseError>(Map<string, Any?>|Object)>"
        "#}
    );
    // A class without type parameters has no bounds, so no slot for type arguments.
    assert_eq!(lowered.render(lowered.child(last_member(lowered), 1)), "null\n");
    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "App\\PaginatedList"
                    ARG_LIST
                      VAR
                        ZVAL "rows"
                  ZVAL "App.Order, int"
        "#}
    );
    assert_eq!(
        list.body_of("copy"),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL [1] "static"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "rows"
                  null
        "#}
    );
    assert_eq!(
        list.body_of("nested"),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "App\\PaginatedList"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "rows"
                  ZVAL "$0, List<$1>?"
        "#}
    );
    assert_eq!(
        lowered.body_of("open"),
        indoc! {r##"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "App\\PaginatedList"
                    ARG_LIST
                      VAR
                        ZVAL "rows"
                  ZVAL "#0, int"
        "##}
    );
}

/// PHP has no class visibility, so a `public` class is a plain class, and an `internal` one, as a class is unless it is
/// `public`, carries `ZEND_ACC_SHARP_INTERNAL`, 1 << 30, by which only code of its namespace runs `new` of it, spec
/// section 5.
#[test]
fn a_public_class_is_a_class_and_an_internal_one_carries_the_engine_flag() {
    let public = Lowered::new("namespace App.Tenant;\n\npublic class Report\n{\n}\n");
    let internal = Lowered::new("namespace App.Tenant;\n\nclass Report\n{\n}\n");

    assert_eq!(internal.tree(), public.tree().replace("CLASS \"Report\"", "CLASS [1073741824] \"Report\""));
}

/// PHP has no enum visibility, so a `public` enum is the same enum.
#[test]
fn a_public_enum_is_an_enum() {
    let public = Lowered::new("namespace App.Tenant;\n\npublic enum Suit\n{\n    case Hearts;\n}\n");
    let internal = Lowered::new("namespace App.Tenant;\n\nenum Suit\n{\n    case Hearts;\n}\n");

    assert_eq!(public.tree(), internal.tree());
}

/// The checker refuses an `extern` method in a project file, so `check` refuses the file and nothing lowers it. `Text\Text`
/// would otherwise reach `Sharp\Text\Text`'s native body.
#[test]
fn an_extern_method_outside_the_library_is_refused_before_lowering() {
    for namespace in ["App", "Text"] {
        let lowered = Lowered::named(
            "src/Text.sharp",
            &format!(
                "namespace {namespace};\n\npublic static class Text\n{{\n    public static extern string slug(string title);\n}}\n"
            ),
        );

        assert_eq!(
            lowered.diagnostics(),
            ["5:33 compile error: Only the standard library declares native bodies: give `slug` a body."],
            "{namespace}"
        );
        assert!(lowered.nodes().is_empty(), "{namespace}");
    }
}

/// A call from plain PHP gives a method's own type parameters no type arguments, spec section 11, so a parameter whose
/// type is one of them, alone or nullable, checks the type parameter's bound: `boxed<TBox : Box<Order>>(TBox box)`
/// checks `App.Box<App.Order>`, and `add<TSub : TItem>(TSub item)` the class's `$0`. A static method reads the class's
/// type parameters as its own leading ones, `#0`, in its bounds as in its checks. A bound PHP's own type checks, as a
/// plain class, needs none, and so does a type parameter nested in a type, as `Box<TOther>`, which takes any type
/// argument.
#[test]
fn a_parameter_of_a_methods_own_type_parameter_checks_its_bound_from_plain_php() {
    let lowered = Lowered::with(
        "namespace App;\n\npublic class Rack<TItem>\n{\n    public string add<TSub : TItem>(TSub item) => \"added\";\n\n    public string boxed<TBox : Box<Order>>(TBox box) => \"boxed\";\n\n    public string maybe<TBox : Box<Order>>(TBox? box) => \"maybe\";\n\n    public string plain<TOrder : Order>(TOrder order) => \"plain\";\n\n    public string nested<TOther : Order>(Box<TOther> box) => \"nested\";\n\n    public static string put<TSub : TItem>(TSub item) => \"put\";\n\n    public static string held<TBox : Box<TItem>>(TBox box) => \"held\";\n}\n",
        &[
            ("src/App/Order.sharp", "namespace App;\n\npublic class Order\n{\n}\n"),
            ("src/App/Box.sharp", "namespace App;\n\npublic class Box<T>\n{\n}\n"),
        ],
    );
    let metadata = |bounds: &str, parameters: &str| format!("  SHARP_TYPE_ARGS\n    {bounds}\n    {parameters}\n");

    for (method, bounds, parameters) in [
        ("put", r##"ZVAL "Any?, #0""##, r##"ZVAL "#0""##),
        ("held", r##"ZVAL "Any?, App.Box<#0>""##, r##"ZVAL "App.Box<#0>""##),
        ("add", r#"ZVAL "$0""#, r#"ZVAL "$0""#),
        ("boxed", r#"ZVAL "App.Box<App.Order>""#, r#"ZVAL "App.Box<App.Order>""#),
        ("maybe", r#"ZVAL "App.Box<App.Order>""#, r#"ZVAL "App.Box<App.Order>?""#),
        ("plain", r#"ZVAL "App.Order""#, "null"),
        ("nested", r#"ZVAL "App.Order""#, "null"),
    ] {
        assert!(
            lowered.parameters_of(method).ends_with(&metadata(bounds, parameters)),
            "{method}: {}",
            lowered.parameters_of(method)
        );
    }
}

/// Spec section 15: an `on` clause adds nothing to its class, because `mago compile` lists each listener in
/// `.sharp/registry.json`, so a listener lowers to its method alone.
#[test]
fn a_listener_lowers_to_its_method_alone() {
    let library = [
        ("src/App/OrderEvent.sharp", "namespace App;\n\npublic interface OrderEvent\n{\n    int orderId { get; }\n}\n"),
        ("src/App/OrderPaid.sharp", "namespace App;\n\npublic event OrderPaid(int orderId) : OrderEvent;\n"),
    ];
    let code = "namespace App;\n\npublic class Notices\n{\n    public void send(OrderEvent e) on OrderPaid { }\n\n    public void refresh() on OrderPaid, OrderEvent => this.send(new OrderPaid(1));\n}\n";

    assert_eq!(
        Lowered::with(code, &library).tree(),
        Lowered::with(&code.replace(" on OrderPaid, OrderEvent", "").replace(" on OrderPaid", ""), &library).tree()
    );
}

/// ```php
/// \Sharp\Internal\emit(new \App\OrderPaid(1), 'Sharp\Dispatcher');
/// \Sharp\Internal\emit($paid, 'Sharp\Dispatcher');
/// ```
///
/// Spec section 15: `emit` raises the event its expression gives, through the one function the engine adds, which hands
/// it to the app's binding of the dispatcher, the interface the standard library marks `DispatchesEmits`, with every
/// listener of the event before it returns.
#[test]
fn emit_is_a_call_of_the_engine_emit() {
    let lowered = Lowered::with(
        "namespace App;\n\npublic class Order\n{\n    public void run(OrderPaid paid)\n    {\n        emit new OrderPaid(1);\n        emit paid;\n    }\n}\n",
        &[("src/OrderPaid.sharp", "namespace App;\n\npublic event OrderPaid(int orderId);\n"), DISPATCHER_LIBRARY],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              CALL
                ZVAL "Sharp\\Internal\\emit"
                ARG_LIST
                  NEW
                    ZVAL "App\\OrderPaid"
                    ARG_LIST
                      ZVAL 1
                  ZVAL "Sharp\\Dispatcher"
              CALL
                ZVAL "Sharp\\Internal\\emit"
                ARG_LIST
                  VAR
                    ZVAL "paid"
                  ZVAL "Sharp\\Dispatcher"
        "#}
    );
}

/// ```php
/// #[\Override] protected $casts = (static fn() => \Sharp\Internal\arrayOf(new \Sharp\Map<string, string>(…)))();
/// #[\Override] protected array $formats = …;   // with the type text "Map<string, string>"
/// return \Sharp\Internal\get(\is_array($crossing#1 = $this->casts) ? new \Sharp\Map<string, string>(…) : …, $key);
/// $this->formats = \Sharp\Internal\arrayOf(new \Sharp\Map<string, string>(…));
/// ```
///
/// Spec section 12: a property plain PHP declares, on the class or a parent, holds what a parameter of its type takes,
/// so an override of a plain PHP parent's property, typed or not, keeps the parent's storage, the PHP array the parent's
/// code reads, as Eloquent's `Model` reads `$casts`. Its initial value and each PHP# write store the PHP array, with no
/// `#[\Sharp\Crossing]`, and a PHP# read crosses it in, as it reads a plain PHP property it inherits.
#[test]
fn an_override_of_a_plain_php_property_keeps_its_storage() {
    let lowered = Lowered::with(
        "class Invoice : Model\n{\n    protected override Map<string, string> casts { get; set; } = [\"paid\": \"bool\"];\n    protected override Map<string, string> formats { get; set; } = [\"total\": \"%.2f\"];\n\n    public string? castOf(string key) => this.casts.get(key);\n\n    public void format() { this.formats = [\"total\": \"%.3f\"]; }\n}\n",
        &[(
            "src/Model.php",
            "<?php class Model { /** @var array<string, string> */ protected $casts = []; /** @var array<string, string> */ protected array $formats = []; }",
        )],
    );
    let tree = lowered.tree();

    assert!(!tree.contains("Sharp\\\\Crossing"), "{tree}");
    assert_eq!(tree.matches("ZVAL \"Sharp\\\\Internal\\\\arrayOf\"").count(), 3, "{tree}");
    assert!(tree.contains("ZVAL \"crossing#1\""), "{tree}");
}

/// ```php
/// #[\Override] public function errors(): array { return \Sharp\Internal\arrayOf(new \Sharp\Map<string, List<string>>(…)); }
/// public function count(): int {
///     return \Sharp\Internal\count(\Sharp\Internal\returned($this->errors(), null, '', 'Map<…>, Any?', 'Form.errors()'));
/// }
/// ```
///
/// Spec section 12: an override of a plain PHP method keeps that method's PHP result, as an override of its property
/// keeps the storage, so the engine links the class: `array`, not the `\Sharp\Map|array` PHP refuses under it. The
/// method returns the PHP array to every caller, with no result crossing of its own, and a PHP# call of it crosses the
/// array in, as it crosses a plain PHP call's result. The method made the array, so the crossing checks nothing.
#[test]
fn an_override_of_a_plain_php_method_keeps_its_result() {
    let lowered = Lowered::with(
        "final class Form : Checker\n{\n    public override Map<string, List<string>> errors() => [\"name\": [\"required\"]];\n\n    public int count() => this.errors().count();\n}\n",
        &[("src/Checker.php", "<?php abstract class Checker { public function errors(): array { return []; } }")],
    );
    let errors = lowered.render(lowered.method_named("errors"));
    let count = lowered.body_of("count");

    assert!(errors.contains("SHARP_TYPE_ARGS\n    TYPE [7]\n"), "{errors}");
    assert!(!errors.contains("Sharp\\\\Map\"\n      TYPE [7]"), "{errors}");
    assert!(errors.contains("ZVAL \"Sharp\\\\Internal\\\\arrayOf\""), "{errors}");
    assert!(
        count.contains("ZVAL \"Map<string, List<string>>, Any?\"\n            ZVAL \"Form.errors()\"\n"),
        "{count}"
    );
}

/// ```php
/// $payload = new \Sharp\Map(…, ...\Sharp\verify($feed->payload(), 'List<Any?>|Map<int|string, Any?>', …)…);
/// ```
///
/// Spec section 12: a call of plain PHP crosses where it is written, so a spread of its result into a collection
/// literal reads the `Map` or the `List` it declares, as an argument and a literal's element do.
#[test]
fn a_spread_of_a_plain_php_result_reads_the_collection_it_declares() {
    let feed = (
        "src/App/Tenant/Feed.php",
        "<?php namespace App\\Tenant; interface Feed { public function payload(): array; /** @return list<string> */ public function names(): array; }",
    );
    let payload = body_in(
        "int run(Feed feed)",
        "        Map<int|string, Any?> payload = [...feed.payload(), \"extra\": \"kept\"];\n        return payload.count();\n",
        &[feed],
    );
    let names = body_in(
        "int run(Feed feed)",
        "        List<string> names = [...feed.names(), \"third\"];\n        return names.count();\n",
        &[feed],
    );

    assert!(payload.contains("VERIFY_TYPE_ARGS"), "{payload}");
    assert!(payload.contains("ZVAL \"List<Any?>|Map<int|string, Any?>\""), "{payload}");
    assert!(names.contains("UNPACK"), "{names}");
}

/// ```php
/// \Lib\Calc::keep(\Sharp\Internal\returned($owner->relate('tags'), $owner, 'relate', 'App.Tenant.Relation', …));
/// \Lib\Calc::keep(\Lib\Calc::own());
/// ```
///
/// Spec section 22: the result of a call whose method may be plain PHP's is read where the call is written, an argument
/// of plain PHP too, so plain PHP takes the checked value. Plain PHP takes its own call's value as the call gave it.
#[test]
fn a_result_plain_php_takes_is_read_where_the_call_is_written() {
    let body = body_in(
        "void run(Taggable owner)",
        "        Calc.keep(owner.relate(\"tags\"));\n        Calc.keep(Calc.own());\n",
        &[
            (
                "src/App/Tenant/Taggable.sharp",
                "namespace App.Tenant;\n\npublic interface Taggable\n{\n    Relation relate(string name);\n}\n",
            ),
            (
                "src/App/Tenant/Relation.sharp",
                "namespace App.Tenant;\n\npublic class Relation\n{\n    public Relation() { }\n}\n",
            ),
            (
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { public static function keep(mixed $value): void {} /** @return array<string, int> */ public static function own(): array { return []; } }",
            ),
        ],
    );

    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"").count(), 1, "{body}");
    assert!(body.contains("ZVAL \"App.Tenant.Taggable.relate()\""), "{body}");
}

/// Spec section 22: a call that runs one PHP# method alone reads its result as it is: `super.` runs the parent's own
/// method, and a static method its class names runs that method. Plain PHP's array shape, which PHP# can't write, is
/// read where a place that declares its type takes it, as the generic method's parameter here. That method's result is
/// the `Map` the checker writes for the shape, read as an override may give it.
#[test]
fn a_call_that_runs_one_php_sharp_method_or_gives_a_shape_reads_its_result_as_it_is() {
    let base = (
        "src/App/Tenant/Shelf.sharp",
        "namespace App.Tenant;\n\npublic class Shelf\n{\n    public Shelf() { }\n\n    public virtual List<int> sizes() => [1];\n\n    public static List<int> shared() => [2];\n\n    public static virtual List<int> made() => [3];\n\n    public T pick<T>(T value) => value;\n}\n",
    );
    let calc = (
        "src/Lib/Calc.php",
        "<?php namespace Lib; final class Calc { /** @return array{a: int} */ public static function shape(): array { return ['a' => 1]; } }",
    );
    let body = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Calc;\n\npublic class Pantry : Shelf\n{\n    public Pantry() : super() { }\n\n    public override List<int> sizes() => super.sizes();\n\n    public int run()\n    {\n        const shared = Shelf.shared();\n        const picked = this.pick(Calc.shape());\n        const late = Self.made();\n        return shared.count();\n    }\n}\n",
        &[base, calc],
    )
    .tree();

    // `Self.` reads the method on `static::class`.
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"").count(), 2, "{body}");
    assert!(body.contains("CLASS_NAME\n                  ZVAL [1] \"static\"\n"), "{body}");
    assert_eq!(body.matches("ZVAL \"App.Tenant.Shelf.made()\"").count(), 1, "{body}");
    assert!(
        body.contains(
            "ZVAL \"Map<string, int>, Map<Any?, Any?>\"\n                  ZVAL \"App.Tenant.Shelf.pick()\"\n"
        ),
        "{body}"
    );
}

/// A PHP# method that overrides a method of a plain PHP trait its class uses keeps its own result,
/// `\Sharp\Map|array`, since PHP checks a class's method against no method of a trait but an abstract one.
#[test]
fn an_override_of_a_plain_php_trait_method_keeps_its_own_result() {
    let lowered = Lowered::with(
        "final class Form : Listing\n{\n    public override Map<string, List<string>> errors() => [\"name\": [\"required\"]];\n}\n",
        &[("src/Listing.php", "<?php trait Listing { public function errors(): array { return []; } }")],
    );
    let errors = lowered.render(lowered.method_named("errors"));

    assert!(errors.contains("Sharp\\\\Map\""), "{errors}");
    assert!(!errors.contains("ZVAL \"Sharp\\\\Internal\\\\arrayOf\""), "{errors}");
}

/// A `public` member of an `internal` class reaches no further than its class, spec section 5, so it carries
/// `ZEND_ACC_SHARP_INTERNAL`, 1 << 30, as the class does. A member that replaces a member of a parent class or an
/// interface that reaches further carries none, since code reaches it through that member: `name()` replaces plain
/// PHP's `Model::name()`, and `price()` the method of the `public` interface `Priced`. A `protected` member carries
/// none.
#[test]
fn a_public_member_of_an_internal_class_carries_the_engine_flag_unless_it_replaces_a_wider_member() {
    let lowered = Lowered::with(
        "namespace App;\n\nimport Lib.Model;\n\nclass Shop : Model, Priced\n{\n    public const int MAX = 3;\n    public int stock { get; set; } = 0;\n\n    public int price() => 1;\n    public override string name() => \"shop\";\n    protected int kept() => 2;\n    public int total() => 3;\n}\n",
        &[
            ("src/Lib/Model.php", "<?php namespace Lib; class Model { public function name(): string { return ''; } }"),
            ("src/App/Priced.sharp", "namespace App;\n\npublic interface Priced\n{\n    int price();\n}\n"),
        ],
    );
    let declared: Vec<(String, u32)> = lowered
        .written()
        .into_iter()
        .filter_map(|(_, node)| match node.kind {
            sharp_kind::SHARP_AST_CLASS | sharp_kind::SHARP_AST_METHOD => Some((lowered.text(node.text), node.attr)),
            sharp_kind::SHARP_AST_CLASS_CONST_GROUP => Some(("MAX".to_owned(), node.attr)),
            sharp_kind::SHARP_AST_PROP_GROUP => Some(("stock".to_owned(), node.attr)),
            _ => None,
        })
        .collect();

    assert_eq!(
        declared,
        [
            ("MAX".to_owned(), (1 << 30) | 1),
            ("stock".to_owned(), (1 << 30) | 1),
            ("price".to_owned(), 1),
            ("name".to_owned(), 1),
            ("kept".to_owned(), 2),
            ("total".to_owned(), (1 << 30) | 1),
            ("Shop".to_owned(), 1 << 30),
        ]
    );
}

/// ```php
/// return \Sharp\verify(parent::pick($order), 'App.Order', 'App.Base.pick()');
/// ```
///
/// A generic `super` call carries its type arguments when PHP# declares the method, though the parent between is a plain
/// PHP class that inherits it, and checks the result against the type they give, spec section 22.
#[test]
fn a_generic_super_call_through_a_plain_php_parent_carries_its_type_arguments() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        public class Report : Plain
        {
            public Order run(Order order) => super.pick<Order>(order);
        }
    "},
        &[
            (
                "src/App/Base.sharp",
                "namespace App;\n\npublic class Base\n{\n    public T pick<T>(T item) => item;\n}\n",
            ),
            ("src/App/Plain.php", "<?php namespace App; class Plain extends Base {}"),
            ("src/App/Order.php", "<?php namespace App; final class Order {}"),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL [1] "parent"
                    ZVAL "pick"
                    ARG_LIST
                      VAR
                        ZVAL "order"
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "App.Order"
                  ZVAL "App.Order"
                  ZVAL "App.Base.pick()"
        "#}
    );
}

/// The body of `run`, which calls `wrapper.wrap(order)` through `Wrapper`, the plain PHP class-like `plain` declares,
/// whose `@template` method `wrap` the PHP# method `wrap` declares again in `SharpWrapper`.
fn a_call_through_plain_php(wrap: &str, plain: &str) -> String {
    let sharp_wrapper = format!(
        "namespace App;\n\npublic class SharpWrapper : Wrapper\n{{\n    {wrap} Box<T> wrap<T>(T item) => new Box<T>();\n}}\n"
    );

    Lowered::with(
        "namespace App;\n\npublic class Report\n{\n    public Box<Order> run(Wrapper wrapper, Order order) => wrapper.wrap(order);\n}\n",
        &[
            ("src/App/SharpWrapper.sharp", &sharp_wrapper),
            ("src/App/Box.sharp", "namespace App;\n\npublic class Box<TValue>\n{\n    public Box() { }\n}\n"),
            ("src/App/Wrapper.php", plain),
            ("src/App/Order.php", "<?php namespace App; final class Order {}"),
        ],
    )
    .body_of("run")
}

/// The call resolves to plain PHP, so its result is checked too.
const CALL_WITH_TYPE_ARGUMENTS: &str = indoc! {r#"
    STMT_LIST
      RETURN
        VERIFY_TYPE_ARGS
          METHOD_CALL
            VAR
              ZVAL "wrapper"
            ZVAL "wrap"
            ARG_LIST
              VAR
                ZVAL "order"
              SHARP_TYPE_ARGS
                null
                ZVAL "App.Order"
          ZVAL "App.Box<App.Order>"
          ZVAL "App\\Wrapper::wrap()"
"#};

/// A generic call through a plain PHP `@template` interface carries the type arguments the checker found, since the
/// PHP# class that implements it reads them.
#[test]
fn a_generic_call_through_a_plain_php_interface_carries_its_type_arguments() {
    assert_eq!(
        a_call_through_plain_php(
            "public",
            "<?php namespace App; interface Wrapper {\n/**\n * @template T\n * @param T $item\n * @return Box<T>\n */\npublic function wrap(mixed $item): Box; }",
        ),
        CALL_WITH_TYPE_ARGUMENTS
    );
}

/// A generic call through a plain PHP parent's `@template` method carries the type arguments the checker found, since
/// the PHP# class that overrides it reads them.
#[test]
fn a_generic_call_through_a_plain_php_parent_carries_its_type_arguments() {
    assert_eq!(
        a_call_through_plain_php(
            "public override",
            "<?php namespace App; class Wrapper {\n/**\n * @template T\n * @param T $item\n * @return Box<T>\n */\npublic function wrap(mixed $item): Box { return new Box(); } }",
        ),
        CALL_WITH_TYPE_ARGUMENTS
    );
}

/// ```php
/// return \Lib\Calc::class;
/// ```
///
/// The class is its full name with `ZEND_NAME_FQ`, which is 0.
#[test]
fn typeof_is_the_class_name_of_the_imported_class() {
    assert_eq!(
        body_in(
            "string run(int extra)",
            "        return typeof(Calc);\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; final class Calc {}")]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                CLASS_NAME
                  ZVAL "Lib\\Calc"
        "#}
    );
}

/// ```php
/// return 'total';
/// ```
///
/// `nameof(X.y)` is the string `'y'`: the checker proved `X` has the property or the method, so the running program
/// needs its name alone. `nameof(X)` is the class's own name, spec section 25.
#[test]
fn nameof_is_the_name_of_the_member_or_the_class() {
    let calc = [(
        "src/Lib/Calc.php",
        "<?php namespace Lib; final class Calc { public int $total = 0; public function run(): void {} }",
    )];
    let returns = |name: &str| format!("STMT_LIST\n  RETURN\n    ZVAL {name:?}\n");

    assert_eq!(body_in("string run(int extra)", "        return nameof(Calc.total);\n", &calc), returns("total"));
    assert_eq!(body_in("string run(int extra)", "        return nameof(Calc.run);\n", &calc), returns("run"));
    assert_eq!(body_in("string run(int extra)", "        return nameof(Calc);\n", &calc), returns("Calc"));
}

/// ```php
/// public const array COPY = \App\Tenant\Report::LIMITS;
/// public const array NESTED = ['inner' => \App\Tenant\Report::LIMITS];
/// #[\Sharp\Crossing(['map', 'string', null])] private \Sharp\Map $limits = \App\Tenant\Report::LIMITS;
/// public function sized(\Sharp\Map|array $given = \App\Tenant\Report::LIMITS) …
/// ```
///
/// PHP evaluates a constant's value, an attribute's arguments and a default as a constant expression, which takes no
/// call, so a `Map` constant's read there is the bare constant, its PHP array. The property's crossing and the
/// parameter's make the object of it, spec section 12.
#[test]
fn a_map_constant_read_in_a_constant_expression_is_the_bare_constant() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public const Map<string, int> LIMITS = [\"card\": 100];\n\n    public const Map<string, int> COPY = Report.LIMITS;\n\n    public const Map<string, Map<string, int>> NESTED = [\"inner\": Report.LIMITS];\n\n    private Map<string, int> limits = Report.LIMITS;\n\n    public int sized(Map<string, int> given = Report.LIMITS) => given.count();\n}\n",
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    let bare_reads = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(index, node)| {
            node.kind == sharp_kind::SHARP_AST_CLASS_CONST
                && lowered.text(lowered.nodes()[lowered.child(*index as u32, 1) as usize].text) == "LIMITS"
        })
        .count();
    let kept_reads = lowered
        .nodes()
        .iter()
        .filter(|node| node.kind == sharp_kind::SHARP_AST_ZVAL && lowered.text(node.text).ends_with("#constant"))
        .count();
    assert_eq!((bare_reads, kept_reads), (4, 0));
}

/// ```php
/// public function shape(): mixed { return null; }
/// public function raw() { return null; }
/// ```
///
/// A result PHP# types as `Any?` erases to `mixed` and declares no PHP type, so a plain PHP parent's untyped method
/// fits it. An override of a plain PHP method that declares a type, as `JsonSerializable::jsonSerialize(): mixed`,
/// declares `mixed`, which PHP requires of it. Each carries the function type the engine reads for its method value,
/// and `[1]`, `ZEND_SHARP_RESULT_CROSSES`, since an `Any?` can hold a `Map` or a `Set`, spec section 12.
#[test]
fn an_any_result_declares_mixed_only_where_a_typed_plain_php_method_requires_it() {
    let lowered = Lowered::with(
        "namespace App;\n\npublic class Report : Shaped\n{\n    public override Any? shape() => null;\n\n    public Any? raw() => null;\n}\n",
        &[(
            "src/App/Shaped.php",
            "<?php namespace App; abstract class Shaped { abstract public function shape(): mixed; }",
        )],
    );

    assert_eq!(
        lowered.render(lowered.child(lowered.method_named("shape"), 3)),
        "SHARP_TYPE_ARGS [1]\n  ZVAL [1] \"mixed\"\n  ZVAL \"Function<Any?()>\"\n"
    );
    assert_eq!(
        lowered.render(lowered.child(lowered.method_named("raw"), 3)),
        "SHARP_TYPE_ARGS [1]\n  null\n  ZVAL \"Function<Any?()>\"\n"
    );
}

/// ```php
/// private static int $made = 0;
/// public private(set) static string $last = "none";
/// ```
///
/// A static member's initial value is constant, so it is the default. `[32788]` is `ZEND_ACC_PRIVATE | ZEND_ACC_STATIC
/// | ZEND_ACC_FIELD`, and `[4113]` is `ZEND_ACC_PUBLIC | ZEND_ACC_STATIC | ZEND_ACC_PRIVATE_SET`.
#[test]
fn a_static_field_or_property_is_a_static_property_group() {
    let lowered = Lowered::new(
        "public class Report\n{\n    private static int made = 0;\n    public static string last { get; private set; } = \"none\";\n}\n",
    );
    let groups: Vec<(u32, String)> = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_PROP_GROUP)
        .map(|(index, node)| (node.attr, lowered.render(lowered.child(index as u32, 1))))
        .collect();

    assert_eq!(
        groups,
        [
            (32788, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"made\"\n    ZVAL 0\n    null\n    null\n".to_owned()),
            (4113, "PROP_DECL\n  PROP_ELEM\n    ZVAL \"last\"\n    ZVAL \"none\"\n    null\n    null\n".to_owned()),
        ]
    );
}

/// ```php
/// #[\Lib\Field(\Lib\Mode::Write)] public const int MAX = \Lib\Calc::MAX;
/// private \Lib\Mode $mode = \Lib\Mode::Read;
/// public function run(\Lib\Mode $extra = \Lib\Mode::Read)
/// ```
///
/// A constant expression reads only constants and enum cases, as PHP's does, so a class member read in a constant's
/// value, a constant initial value, a parameter default and an attribute argument is a class constant fetch.
#[test]
fn a_class_member_read_in_a_constant_expression_is_a_class_constant() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Lib.Field;\nimport Lib.Mode;\n\nclass Report\n{\n    public const int MAX = Calc.MAX;\n    private Mode mode = Mode.Read;\n\n    [Field(Mode.Write)]\n    public int run(Mode extra = Mode.Read)\n    {\n        return 1;\n    }\n}\n",
        &[
            ("src/Lib/Calc.php", "<?php namespace Lib; final class Calc { public const int MAX = 3; }"),
            ("src/Lib/Mode.php", "<?php namespace Lib; enum Mode { case Read; case Write; }"),
            common::FIELD,
        ],
    );

    let class_constants = lowered.nodes().iter().filter(|node| node.kind == sharp_kind::SHARP_AST_CLASS_CONST).count();

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert_eq!(class_constants, 4);
}

/// ```php
/// $add = $calc->add(...);
/// $again = $this->count(...);
/// return ($this->scale)($extra) + $add(1, 2) + $again() + $calc->add(1, 2) + $calc->base;
/// ```
///
/// A member named without a call is the property the checker found, or else the method as a first-class callable. A
/// call is the method the checker found, or else a call of the function its property holds.
#[test]
fn a_member_is_the_property_or_method_the_checker_found_on_the_receiver() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Calc;\n\nclass Report\n{\n    private Function<int(int)> scale;\n\n    public Report(int factor)\n    {\n        this.scale = n => n * factor;\n    }\n\n    public int run(Calc calc, int extra)\n    {\n        const Function<int(int, int)> add = calc.add;\n        const Function<int()> again = this.count;\n        return this.scale(extra) + add(1, 2) + again() + calc.add(1, 2) + calc.base;\n    }\n\n    private int count() => 1;\n}\n",
        &[(
            "src/Lib/Calc.php",
            "<?php namespace Lib; final class Calc { public int $base = 0; public function add(int $a, int $b): int { return $a + $b; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "add"
                METHOD_CALL
                  VAR
                    ZVAL "calc"
                  ZVAL "add"
                  CALLABLE_CONVERT
              ASSIGN
                VAR
                  ZVAL "again"
                METHOD_CALL
                  VAR
                    ZVAL "this"
                  ZVAL "count"
                  CALLABLE_CONVERT
              RETURN
                BINARY_OP [1]
                  BINARY_OP [1]
                    BINARY_OP [1]
                      BINARY_OP [1]
                        CALL
                          PROP
                            VAR
                              ZVAL "this"
                            ZVAL "scale"
                          ARG_LIST
                            VAR
                              ZVAL "extra"
                        CALL
                          VAR
                            ZVAL "add"
                          ARG_LIST
                            ZVAL 1
                            ZVAL 2
                      CALL
                        VAR
                          ZVAL "again"
                        ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "calc"
                      ZVAL "add"
                      ARG_LIST
                        ZVAL 1
                        ZVAL 2
                  PROP
                    VAR
                      ZVAL "calc"
                    ZVAL "base"
        "#}
    );
}

/// ```php
/// return $bag->size + $bag->count() + \Lib\Bag::measure($bag->other);
/// ```
///
/// A member a PHP class's `__get` serves is a property, whether a `@property` tag names it or not, and one a `@method`
/// tag declares on a class with `__call` is a method.
#[test]
fn a_magic_property_and_a_magic_method_of_a_php_class_are_a_property_and_a_method() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Bag;\n\nclass Report\n{\n    public int run(Bag bag)\n    {\n        return bag.size + bag.count() + Bag.measure(bag.other);\n    }\n}\n",
        &[(
            "src/Lib/Bag.php",
            "<?php namespace Lib; /** @property int $size\n * @method int count() */ final class Bag { public function __get(string $name): mixed { return 1; } public function __call(string $name, array $arguments): mixed { return 1; } public static function measure(mixed $value): int { return 1; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  BINARY_OP [1]
                    PROP
                      VAR
                        ZVAL "bag"
                      ZVAL "size"
                    METHOD_CALL
                      VAR
                        ZVAL "bag"
                      ZVAL "count"
                      ARG_LIST
                  STATIC_CALL
                    ZVAL "Lib\\Bag"
                    ZVAL "measure"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "bag"
                        ZVAL "other"
        "#}
    );
}

/// ```php
/// $again = ($other === null ? null : $other->count(...));
/// return (($nullsafe#1 = $this->next()) === null ? null : ($nullsafe#1->scale)(1)->count());
/// ```
///
/// PHP's `?->` cannot take a method as a first-class callable or call a property's function, so a null-safe method
/// value or property call is a conditional on the receiver. It wraps the rest of the chain, which a null receiver skips
/// as `?->` does. A receiver other than a local goes into a hidden variable, so it runs once.
#[test]
fn a_null_safe_method_value_or_property_call_is_a_conditional_over_the_rest_of_the_chain() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private Function<Report(int)> scale;\n\n    public Report()\n    {\n        this.scale = n => this;\n    }\n\n    public int? run(Report? other)\n    {\n        const Function<int()>? again = other?.count;\n        return this.next()?.scale(1).count();\n    }\n\n    private Report? next() => null;\n\n    private int count() => 1;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "again"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "other"
                    ZVAL null
                  ZVAL null
                  METHOD_CALL
                    VAR
                      ZVAL "other"
                    ZVAL "count"
                    CALLABLE_CONVERT
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      METHOD_CALL
                        VAR
                          ZVAL "this"
                        ZVAL "next"
                        ARG_LIST
                    ZVAL null
                  ZVAL null
                  METHOD_CALL
                    CALL
                      PROP
                        VAR
                          ZVAL "nullsafe#1"
                        ZVAL "scale"
                      ARG_LIST
                        ZVAL 1
                    ZVAL "count"
                    ARG_LIST
        "#}
    );
}

/// ```php
/// $a = ($doubler === null ? null : $doubler(4));
/// return (($nullsafe#1 = $this->next()) === null ? null : $nullsafe#1($a ?? 0));
/// ```
///
/// Spec section 14.4: PHP has no `?->` that calls a function, so `f?.(x)` is a conditional on `f`, as a null-safe
/// property call is. A function other than a local goes into a hidden variable, so it runs once.
#[test]
fn a_null_safe_function_call_is_a_conditional_on_the_function() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int? run(Function<int(int)>? doubler)\n    {\n        const a = doubler?.(4);\n        return this.next()?.(a ?? 0);\n    }\n\n    private Function<int(int)>? next() => null;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "doubler"
                    ZVAL null
                  ZVAL null
                  CALL
                    VAR
                      ZVAL "doubler"
                    ARG_LIST
                      ZVAL 4
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      METHOD_CALL
                        VAR
                          ZVAL "this"
                        ZVAL "next"
                        ARG_LIST
                    ZVAL null
                  ZVAL null
                  CALL
                    VAR
                      ZVAL "nullsafe#1"
                    ARG_LIST
                      COALESCE
                        VAR
                          ZVAL "a"
                        ZVAL 0
        "#}
    );
}

/// ```php
/// return (($nullsafe#1 = (($nullsafe#2 = $this->next()) === null ? null : ($nullsafe#2->scale)(1))) === null
///     ? null : ($nullsafe#1->scale)(2));
/// ```
///
/// A null-safe property call whose receiver is another one tests each receiver in its own hidden variable.
#[test]
fn nested_null_safe_property_calls_each_get_their_own_hidden_variable() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private Function<Report?(int)> scale;\n\n    public Report()\n    {\n        this.scale = n => null;\n    }\n\n    public Report? run()\n    {\n        return this.next()?.scale(1)?.scale(2);\n    }\n\n    private Report? next() => null;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      CONDITIONAL [1]
                        BINARY_OP [16]
                          ASSIGN
                            VAR
                              ZVAL "nullsafe#2"
                            METHOD_CALL
                              VAR
                                ZVAL "this"
                              ZVAL "next"
                              ARG_LIST
                          ZVAL null
                        ZVAL null
                        CALL
                          PROP
                            VAR
                              ZVAL "nullsafe#2"
                            ZVAL "scale"
                          ARG_LIST
                            ZVAL 1
                    ZVAL null
                  ZVAL null
                  CALL
                    PROP
                      VAR
                        ZVAL "nullsafe#1"
                      ZVAL "scale"
                    ARG_LIST
                      ZVAL 2
        "#}
    );
}

/// ```php
/// (($nullsafe#1 = $other) === null ? null : $nullsafe#1->note = 'gift');
/// (($nullsafe#1 = $this->next()) === null ? null : $nullsafe#1->total += 1);
/// (($nullsafe#1 = $other?->parent) === null ? null : $nullsafe#1->total++);
/// ```
///
/// PHP's `?->` never writes, so a write through `?.`, spec section 14.4, is a conditional on the receiver of its highest
/// null-safe link that wraps the whole write, its value included. The receiver goes into a hidden variable, so it runs
/// once, and the write goes to the object it tested even when the value assigns a local receiver, which PHP reads
/// after the value.
#[test]
fn a_null_safe_write_is_a_conditional_on_its_receiver() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string note { get; set; } = \"\";\n    public int total { get; set; } = 0;\n    public Report? parent { get; set; } = null;\n\n    public void run(Report? other)\n    {\n        other?.note = \"gift\";\n        this.next()?.total += 1;\n        other?.parent?.total++;\n    }\n\n    private Report? next() => null;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    VAR
                      ZVAL "other"
                  ZVAL null
                ZVAL null
                ASSIGN
                  PROP
                    VAR
                      ZVAL "nullsafe#1"
                    ZVAL "note"
                  ZVAL "gift"
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    METHOD_CALL
                      VAR
                        ZVAL "this"
                      ZVAL "next"
                      ARG_LIST
                  ZVAL null
                ZVAL null
                ASSIGN_OP [1]
                  PROP
                    VAR
                      ZVAL "nullsafe#1"
                    ZVAL "total"
                  ZVAL 1
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    NULLSAFE_PROP
                      VAR
                        ZVAL "other"
                      ZVAL "parent"
                  ZVAL null
                ZVAL null
                POST_INC
                  PROP
                    VAR
                      ZVAL "nullsafe#1"
                    ZVAL "total"
        "#}
    );
}

/// ```php
/// (($nullsafe#1 = $other) === null ? null
///     : $nullsafe#1->prices = \Sharp\Internal\returned(\Lib\Calc::prices(), null, '', 'Map<string, int>', …));
/// ```
///
/// Spec section 14.4: a write through `?.` writes its value as a write through `.` does, so a plain PHP array written
/// to a `Map` property becomes the `\Sharp\Map` first.
#[test]
fn a_null_safe_write_takes_its_value_as_a_write_through_a_dot() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Calc;\n\nclass Report\n{\n    public Map<string, int> prices { get; set; } = [:];\n\n    public void run(Report? other)\n    {\n        other?.prices = Calc.prices();\n    }\n}\n",
        &[(
            "src/Lib/Calc.php",
            "<?php namespace Lib;\nfinal class Calc { /** @return array<string, int> */ public static function prices(): array { return []; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    VAR
                      ZVAL "other"
                  ZVAL null
                ZVAL null
                ASSIGN
                  PROP
                    VAR
                      ZVAL "nullsafe#1"
                    ZVAL "prices"
                  CALL
                    ZVAL "Sharp\\Internal\\returned"
                    ARG_LIST
                      STATIC_CALL
                        ZVAL "Lib\\Calc"
                        ZVAL "prices"
                        ARG_LIST
                      ZVAL null
                      ZVAL ""
                      ZVAL "Map<string, int>"
                      ZVAL "Lib\\Calc::prices()"
        "#}
    );
}

/// ```php
/// (($nullsafe#1 = $other) === null ? null : [$receiver#2 = $nullsafe#1->stock, $kept#3 = $receiver#2,
///     \Sharp\Internal\put($receiver#2, 'a', 1), $receiver#2 === $kept#3 || ($nullsafe#1->stock = $receiver#2)][2]);
/// ```
///
/// Spec section 14.4: a write into the `Map` a hooked property holds, through `?.`, runs the `Map`'s `set` on a hidden
/// copy that the property's `set` then stores, as a write through `.` does, since PHP gives no reference to a hooked
/// property.
#[test]
fn a_null_safe_write_into_a_hooked_map_stores_it_through_the_property() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nclass Report\n{\n    public Map<string, int> stock { get; set { field = value; } } = [:];\n\n    public void run(Report? other)\n    {\n        other?.stock[\"a\"] = 1;\n    }\n}\n",
        &[],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              CONDITIONAL [1]
                BINARY_OP [16]
                  ASSIGN
                    VAR
                      ZVAL "nullsafe#1"
                    VAR
                      ZVAL "other"
                  ZVAL null
                ZVAL null
                DIM
                  ARRAY [3]
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "receiver#2"
                        PROP
                          VAR
                            ZVAL "nullsafe#1"
                          ZVAL "stock"
                      null
                    ARRAY_ELEM
                      ASSIGN
                        VAR
                          ZVAL "kept#3"
                        VAR
                          ZVAL "receiver#2"
                      null
                    ARRAY_ELEM
                      CALL
                        ZVAL "Sharp\\Internal\\put"
                        ARG_LIST
                          VAR
                            ZVAL "receiver#2"
                          ZVAL "a"
                          ZVAL 1
                      null
                    ARRAY_ELEM
                      OR
                        BINARY_OP [16]
                          VAR
                            ZVAL "receiver#2"
                          VAR
                            ZVAL "kept#3"
                        ASSIGN
                          PROP
                            VAR
                              ZVAL "nullsafe#1"
                            ZVAL "stock"
                          VAR
                            ZVAL "receiver#2"
                      null
                  ZVAL 2
        "#}
    );
}

/// ```php
/// $greeting = 'Hi ' . $name;
/// $greeting .= '!';
/// $half = \intdiv($count, 2);
/// $total = $count;
/// $total = \intdiv($total, 2);
/// $ratio = $rate / 2;
/// return $greeting;
/// ```
///
/// `+` on two strings joins them, as PHP's `.` does. `/` on two ints divides toward zero, as `\intdiv` does, and
/// `/=` on an int writes that quotient back. Any other `/` is PHP's.
#[test]
fn string_plus_is_a_concatenation_and_int_division_is_intdiv() {
    assert_eq!(
        body_in(
            "string run(string name, int count, float rate)",
            "        string greeting = \"Hi \" + name;\n        greeting += \"!\";\n        const half = count / 2;\n        int total = count;\n        total /= 2;\n        const ratio = rate / 2;\n        return greeting;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "greeting"
                BINARY_OP [8]
                  ZVAL "Hi "
                  VAR
                    ZVAL "name"
              ASSIGN_OP [8]
                VAR
                  ZVAL "greeting"
                ZVAL "!"
              ASSIGN
                VAR
                  ZVAL "half"
                CALL
                  ZVAL "intdiv"
                  ARG_LIST
                    VAR
                      ZVAL "count"
                    ZVAL 2
              ASSIGN
                VAR
                  ZVAL "total"
                VAR
                  ZVAL "count"
              ASSIGN
                VAR
                  ZVAL "total"
                CALL
                  ZVAL "intdiv"
                  ARG_LIST
                    VAR
                      ZVAL "total"
                    ZVAL 2
              ASSIGN
                VAR
                  ZVAL "ratio"
                BINARY_OP [4]
                  VAR
                    ZVAL "rate"
                  ZVAL 2
              RETURN
                VAR
                  ZVAL "greeting"
        "#}
    );
}

/// ```php
/// return 'Class: ' . \App\Tenant\Order::class;
/// ```
///
/// A class value is a string, so `+` joins it to a string, as the checker accepts it. `[8]` is `ZEND_CONCAT`.
#[test]
fn a_string_plus_a_class_value_is_a_concatenation() {
    assert_eq!(
        body_in(
            "string run()",
            "        return \"Class: \" + typeof(Order);\n",
            &[("src/App/Tenant/Order.php", "<?php namespace App\\Tenant; final class Order {}")]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  ZVAL "Class: "
                  CLASS_NAME
                    ZVAL "App\\Tenant\\Order"
        "#}
    );
}

/// ```php
/// $label = 'Class: ';
/// $label .= \App\Tenant\Order::class;
/// return $label;
/// ```
///
/// `+=` of a class value on a string joins them, as `+` does. `[8]` is `ZEND_CONCAT`.
#[test]
fn a_string_plus_equals_a_class_value_is_a_concatenating_assignment() {
    assert_eq!(
        body_in(
            "string run()",
            "        string label = \"Class: \";\n        label += typeof(Order);\n        return label;\n",
            &[("src/App/Tenant/Order.php", "<?php namespace App\\Tenant; final class Order {}")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "label"
                ZVAL "Class: "
              ASSIGN_OP [8]
                VAR
                  ZVAL "label"
                CLASS_NAME
                  ZVAL "App\\Tenant\\Order"
              RETURN
                VAR
                  ZVAL "label"
        "#}
    );
}

/// ```php
/// $this->total = \intdiv($this->total, 2);
/// $receiver#1->total = \intdiv(($receiver#1 = $this->next())->total, 2);
/// ```
///
/// `/=` on an int property reads and writes the property once each. A receiver that is not a local or `this` goes
/// into a hidden variable, which the read sets and the write reads, so the receiver runs once. PHP refuses an
/// assignment as the object of a written property, and reads the variable it writes through after the value.
#[test]
fn int_division_assignment_to_a_property_runs_its_receiver_once() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int total { get => field; set => field = value; } = 8;\n\n    public void run()\n    {\n        this.total /= 2;\n        this.next().total /= 2;\n    }\n\n    private Report next() => this;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "total"
                CALL
                  ZVAL "intdiv"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "total"
                    ZVAL 2
              ASSIGN
                PROP
                  VAR
                    ZVAL "receiver#1"
                  ZVAL "total"
                CALL
                  ZVAL "intdiv"
                  ARG_LIST
                    PROP
                      ASSIGN
                        VAR
                          ZVAL "receiver#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "next"
                          ARG_LIST
                      ZVAL "total"
                    ZVAL 2
        "#}
    );
}

/// ```php
/// $this->next()->total += 2;
/// $this->next()->total %= 3;
/// $this->next()->total |= 4;
/// $receiver#1->total = \intdiv(
///     ($receiver#1 = $this->next())->total,
///     $receiver#2->total = \intdiv(($receiver#2 = $this->next())->total, 2),
/// );
/// ```
///
/// Only `/=` on ints lowers to an assignment of its own. Every other compound operator on an int is PHP's own, which
/// runs a call receiver once. A `/=` inside the value of another keeps its own hidden variable, so the outer write
/// goes through the receiver the outer read set.
#[test]
fn a_compound_assignment_on_a_call_receiver_writes_through_the_receiver_its_read_set() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int total { get => field; set => field = value; } = 8;\n\n    public void run()\n    {\n        this.next().total += 2;\n        this.next().total %= 3;\n        this.next().total |= 4;\n        this.next().total /= (this.next().total /= 2);\n    }\n\n    private Report next() => this;\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN_OP [1]
                PROP
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "next"
                    ARG_LIST
                  ZVAL "total"
                ZVAL 2
              ASSIGN_OP [5]
                PROP
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "next"
                    ARG_LIST
                  ZVAL "total"
                ZVAL 3
              ASSIGN_OP [9]
                PROP
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "next"
                    ARG_LIST
                  ZVAL "total"
                ZVAL 4
              ASSIGN
                PROP
                  VAR
                    ZVAL "receiver#1"
                  ZVAL "total"
                CALL
                  ZVAL "intdiv"
                  ARG_LIST
                    PROP
                      ASSIGN
                        VAR
                          ZVAL "receiver#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "next"
                          ARG_LIST
                      ZVAL "total"
                    ASSIGN
                      PROP
                        VAR
                          ZVAL "receiver#2"
                        ZVAL "total"
                      CALL
                        ZVAL "intdiv"
                        ARG_LIST
                          PROP
                            ASSIGN
                              VAR
                                ZVAL "receiver#2"
                              METHOD_CALL
                                VAR
                                  ZVAL "this"
                                ZVAL "next"
                                ARG_LIST
                            ZVAL "total"
                          ZVAL 2
        "#}
    );
}

/// ```php
/// $save = $order->save(...);
/// return ($order->handler)($save());
/// ```
///
/// A member the class declares wins over one its `__get` or `__call` would serve, so a declared method is a method
/// value and a declared property holding a function is called as that function.
#[test]
fn a_declared_member_wins_over_a_magic_one() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Order;\n\nclass Report\n{\n    public int run(Order order)\n    {\n        const Function<int()> save = order.save;\n        return order.handler(save());\n    }\n}\n",
        &[(
            "src/Lib/Order.php",
            "<?php namespace Lib; final class Order { /** @var \\Closure(int): int */ public \\Closure $handler; public function __construct() { $this->handler = fn (int $n): int => $n; } public function save(): int { return 1; } public function __get(string $name): mixed { return null; } public function __call(string $name, array $arguments): mixed { return null; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "save"
                VERIFY_TYPE_ARGS
                  METHOD_CALL
                    VAR
                      ZVAL "order"
                    ZVAL "save"
                    CALLABLE_CONVERT
                  ZVAL "Function<int()>"
                  ZVAL "Lib\\Order::save()"
              RETURN
                CALL
                  PROP
                    VAR
                      ZVAL "order"
                    ZVAL "handler"
                  ARG_LIST
                    CALL
                      VAR
                        ZVAL "save"
                      ARG_LIST
        "#}
    );
}

/// ```php
/// return \Lib\Bag::size($bag->handler()) + \Lib\Bag::size($bag->untagged());
/// ```
///
/// A call of a method a `@method` tag declares is a method call of its name, as the analysis checked it, even beside a
/// private property of that name, which the call cannot read.
#[test]
fn a_call_a_method_tag_declares_is_a_method_call_beside_a_private_property_of_its_name() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Bag;\n\nclass Report\n{\n    public int run(Bag bag)\n    {\n        return Bag.size(bag.handler()) + Bag.size(bag.untagged());\n    }\n}\n",
        &[(
            "src/Lib/Bag.php",
            "<?php namespace Lib; /** @method int handler()\n * @method int untagged() */ final class Bag { private \\Closure $handler; public function __construct() { $this->handler = fn (): int => 1; } public function __call(string $name, array $arguments): mixed { return 1; } public static function size(mixed $value): int { return 1; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  STATIC_CALL
                    ZVAL "Lib\\Bag"
                    ZVAL "size"
                    ARG_LIST
                      METHOD_CALL
                        VAR
                          ZVAL "bag"
                        ZVAL "handler"
                        ARG_LIST
                  STATIC_CALL
                    ZVAL "Lib\\Bag"
                    ZVAL "size"
                    ARG_LIST
                      METHOD_CALL
                        VAR
                          ZVAL "bag"
                        ZVAL "untagged"
                        ARG_LIST
        "#}
    );
}

/// ```php
/// \Lib\Order::where($extra);
/// ```
///
/// A static call of a method a `@method static` tag declares is a static call of its name, as the analysis checked
/// it, as a subclass's `__callStatic` serves it.
#[test]
fn a_static_call_a_method_tag_declares_is_a_static_call_of_its_name() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Order;\n\nclass Report\n{\n    public void run(int extra)\n    {\n        Order.where(extra);\n    }\n}\n",
        &[("src/Lib/Order.php", "<?php namespace Lib; /** @method static int where(int $id) */ class Order {}")],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              STATIC_CALL
                ZVAL "Lib\\Order"
                ZVAL "where"
                ARG_LIST
                  VAR
                    ZVAL "extra"
        "#}
    );
}

/// ```php
/// return ($holder->handler)($extra) + ($this->scale)($extra);
/// ```
///
/// A call of a property holding a function calls the function the property holds, as the analysis checked it, whether
/// the property is a PHP `\Closure` an interface declares or a PHP# `Function` the class declares.
#[test]
fn a_call_of_a_property_holding_a_function_calls_the_function() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.HasHandler;\n\nclass Report\n{\n    private Function<int(int)> scale;\n\n    public Report()\n    {\n        this.scale = n => n;\n    }\n\n    public int run(HasHandler holder, int extra)\n    {\n        return holder.handler(extra) + this.scale(extra);\n    }\n}\n",
        &[(
            "src/Lib/HasHandler.php",
            "<?php namespace Lib; interface HasHandler { /** @var \\Closure(int): int */ public \\Closure $handler { get; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  CALL
                    PROP
                      VAR
                        ZVAL "holder"
                      ZVAL "handler"
                    ARG_LIST
                      VAR
                        ZVAL "extra"
                  CALL
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "scale"
                    ARG_LIST
                      VAR
                        ZVAL "extra"
        "#}
    );
}

/// ```php
/// return (\App\Tenant\Report::$round)($extra);
/// ```
///
/// Spec section 14.3: a call through the class of a static field holding a function calls the function the field holds.
#[test]
fn a_call_of_a_static_field_holding_a_function_calls_the_function() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private static Function<int(int)> round = (int n) => n - 1;\n\n    public int run(int extra)\n    {\n        return Report.round(extra);\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  STATIC_PROP
                    ZVAL "App\\Tenant\\Report"
                    ZVAL "round"
                  ARG_LIST
                    VAR
                      ZVAL "extra"
        "#}
    );
}

/// ```php
/// return (\Sharp\Internal\statics(\App\Tenant\Holder::class, <T>, 'shared')['shared'])($value);
/// ```
///
/// A call through a generic class of its static field calls the function the field holds for the call's type
/// arguments, read as every read of that field is, spec section 11, and passes no type arguments of its own.
#[test]
fn a_call_of_a_generic_class_s_static_field_calls_the_function_of_its_type_arguments() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Holder<T>\n{\n    private static Function<T(T)> shared = (T value) => value;\n\n    public static T run(T value)\n    {\n        return Holder<T>.shared(value);\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r##"
            STMT_LIST
              RETURN
                CALL
                  DIM
                    CALL
                      ZVAL "Sharp\\Internal\\statics"
                      ARG_LIST
                        CLASS_NAME
                          ZVAL "App\\Tenant\\Holder"
                        SHARP_TYPE_OF [1]
                          ZVAL "#0"
                        ZVAL "shared"
                    ZVAL "shared"
                  ARG_LIST
                    VAR
                      ZVAL "value"
        "##}
    );
}

/// ```php
/// return ($steps[0])($extra) + (\Sharp\Internal\returned($this->make(), …))($extra) + (fn (int $a) => $a)($extra);
/// ```
///
/// Spec section 14: any expression that gives a function is called as PHP calls what the expression gives, as
/// `f?.(x)` is. An override may replace `make`, so its result is read as `Lowering::returned_call` says.
#[test]
fn a_call_of_any_expression_that_gives_a_function_calls_what_it_gives() {
    let tree = body_in(
        "int run(List<Function<int(int)>> steps, int extra)",
        "        return steps[0](extra) + this.make()(extra) + ((int a) => a)(extra);\n    }\n\n    public Function<int(int)> make()\n    {\n        return n => n;\n",
        &[],
    );

    assert_eq!(
        tree,
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  BINARY_OP [1]
                    CALL
                      DIM
                        VAR
                          ZVAL "steps"
                        ZVAL 0
                      ARG_LIST
                        VAR
                          ZVAL "extra"
                    CALL
                      CALL
                        ZVAL "Sharp\\Internal\\returned"
                        ARG_LIST
                          METHOD_CALL
                            VAR
                              ZVAL "this"
                            ZVAL "make"
                            ARG_LIST
                          VAR
                            ZVAL "this"
                          ZVAL "make"
                          ZVAL "Function<int(int)>"
                          ZVAL "App.Tenant.Report.make()"
                      ARG_LIST
                        VAR
                          ZVAL "extra"
                  CALL
                    ARROW_FUNC "" @9-9
                      PARAM_LIST
                        PARAM
                          ZVAL [1] "int"
                          ZVAL "a"
                          null
                          null
                          null
                          null
                      null
                      VAR
                        ZVAL "a"
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "Function<int(int)>"
                      null
                    ARG_LIST
                      VAR
                        ZVAL "extra"
        "#}
    );
}

/// ```php
/// return ($this->format)($amount);
/// ```
///
/// A property holding an object whose class declares `__invoke` is called as that property, though the analysis also
/// records the `__invoke` it runs.
#[test]
fn a_call_of_a_property_holding_an_invokable_object_calls_the_property() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Formatter;\n\nclass Report\n{\n    private Formatter format;\n\n    public Report(Formatter format)\n    {\n        this.format = format;\n    }\n\n    public int run(int amount)\n    {\n        return this.format(amount);\n    }\n}\n",
        &[(
            "src/Lib/Formatter.php",
            "<?php namespace Lib; final class Formatter { public function __invoke(int $amount): int { return $amount; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "format"
                  ARG_LIST
                    VAR
                      ZVAL "amount"
        "#}
    );
}

/// ```php
/// $total = $doc->total(...);
/// return $total() + $doc->count();
/// ```
///
/// A receiver that can be one of several classes reads the member each of them declares, when it is the same kind of
/// member on every one.
#[test]
fn a_member_of_a_union_receiver_is_the_kind_every_class_declares() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Invoice;\nimport Lib.Order;\n\nclass Report\n{\n    public int run(Order|Invoice doc)\n    {\n        const Function<int()> total = doc.total;\n        return total() + doc.count();\n    }\n}\n",
        &[
            (
                "src/Lib/Order.php",
                "<?php namespace Lib; final class Order { public function total(): int { return 1; } public function count(): int { return 1; } }",
            ),
            (
                "src/Lib/Invoice.php",
                "<?php namespace Lib; final class Invoice { public function total(): int { return 2; } public function count(): int { return 2; } }",
            ),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "total"
                METHOD_CALL
                  VAR
                    ZVAL "doc"
                  ZVAL "total"
                  CALLABLE_CONVERT
              RETURN
                BINARY_OP [1]
                  CALL
                    VAR
                      ZVAL "total"
                    ARG_LIST
                  METHOD_CALL
                    VAR
                      ZVAL "doc"
                    ZVAL "count"
                    ARG_LIST
        "#}
    );
}

/// ```php
/// return (function ($receiver) {
///     return function (\Lib\Order $item) use ($receiver) {
///         return $receiver->box($item, <Lib.Order>);
///     };
/// })($this);
/// ```
///
/// A method value of a generic method is a closure that calls the method with the type arguments the checker took
/// from its function type, on the receiver read once where the value is read. PHP's `$this->box(...)` would call it
/// with none. The closure takes the method's parameters by name with the types the function type gives them, so plain
/// PHP that reads them by reflection finds what the method declares.
#[test]
fn a_generic_method_value_is_a_closure_that_calls_the_method_with_its_type_arguments() {
    let lowered = Lowered::with(
        "namespace App;\n\nimport Lib.Order;\n\nclass Report\n{\n    public Box<T> box<T>(T item) => new Box<T>();\n\n    public Function<Box<Order>(Order)> run() => this.box;\n}\n",
        &[
            ("src/Lib/Order.php", "<?php namespace Lib; final class Order {}"),
            ("src/App/Box.sharp", "namespace App;\n\npublic class Box<T>\n{\n    public T? item() => null;\n}\n"),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  CLOSURE "" @9-9
                    PARAM_LIST
                      PARAM
                        null
                        ZVAL "receiver"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      RETURN
                        CLOSURE "" @9-9
                          PARAM_LIST
                            PARAM
                              ZVAL "Lib\\Order"
                              ZVAL "item"
                              null
                              null
                              null
                              null
                          CLOSURE_USES
                            ZVAL "receiver"
                          STMT_LIST
                            RETURN
                              METHOD_CALL
                                VAR
                                  ZVAL "receiver"
                                ZVAL "box"
                                ARG_LIST
                                  VAR
                                    ZVAL "item"
                                  SHARP_TYPE_ARGS
                                    null
                                    ZVAL "Lib.Order"
                          null
                          null
                    null
                    null
                  ARG_LIST
                    VAR
                      ZVAL "this"
        "#}
    );

    // Inside a generic method, the value passes the method's own type argument on, so both closures capture the method's
    // hidden local.
    let generic = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public Box<T> box<T>(T item) => new Box<T>();\n\n    public Function<Box<T>(T)> boxer<T>() => this.box;\n}\n",
        &[("src/App/Box.sharp", "namespace App;\n\npublic class Box<T>\n{\n    public T? item() => null;\n}\n")],
    );
    let boxer = generic.body_of("boxer");

    assert_eq!(boxer.matches(r#"ZVAL "\0<sharp>\0types""#).count(), 2, "{boxer}");
    assert!(boxer.contains("SHARP_TYPE_ARGS\n"), "{boxer}");
    assert!(boxer.contains(r##"ZVAL "#0""##), "{boxer}");
}

/// A literal whose place names the type parameter of the method it runs in is made with the call's type argument, as
/// `new \Sharp\Map<string, #0>()`: a local's, and a parameter's of a method it calls with that type argument.
#[test]
fn a_literal_in_a_generic_method_takes_the_methods_own_type_arguments() {
    let lowered = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public void build<TItem>(TItem item)\n    {\n        Map<string, TItem> made = [:];\n        Map<string, TItem> held = [\"k\": item];\n        this.take<TItem>([:]);\n    }\n\n    public void take<TValue>(Map<string, TValue> given) {}\n}\n",
        &[],
    );
    let build = lowered.body_of("build");

    assert_eq!(build.matches(r##"ZVAL "string, #0""##).count(), 3, "{build}");
    assert_eq!(build.matches("SHARP_TYPE_ARGS\n").count(), 4, "{build}");
}

/// A literal in a lambda written in a generic method takes the method's type arguments, as a C# closure sees them: the
/// lambda captures the method's hidden local of them, and makes its empty `Map` with `string, #0`.
#[test]
fn a_literal_in_a_lambda_takes_its_methods_type_arguments() {
    let lowered = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public static Map<string, T> keyed<T>()\n    {\n        Function<Map<string, T>()> make = () => [:];\n        return make();\n    }\n}\n",
        &[],
    );
    let keyed = lowered.body_of("keyed");

    assert_eq!(keyed.matches(r#"ZVAL "\0<sharp>\0types""#).count(), 1, "{keyed}");
    assert_eq!(keyed.matches(r##"ZVAL "string, #0""##).count(), 1, "{keyed}");
}

/// Every other form of such a lambda makes its literal with the method's type arguments too: one that returns another
/// lambda, whose inner lambda captures the types from the outer one, one with a block body, and a literal with an
/// entry. A PHP# lambda declares no result, section 14.2, so its literal always takes the function type that takes it.
#[test]
fn a_literal_in_each_form_of_lambda_takes_its_methods_type_arguments() {
    for (form, body, captures) in [
        (
            "a nested lambda",
            "Function<Function<Map<string, T>()>()> make = () => () => [:];\n        return make()();",
            2,
        ),
        ("a block body", "Function<Map<string, T>()> make = () => { return [:]; };\n        return make();", 1),
        ("an entry", "Function<Map<string, T>()> make = () => [\"k\": item];\n        return make();", 1),
    ] {
        let lowered = Lowered::with(
            &format!(
                "namespace App;\n\nclass Report\n{{\n    public static Map<string, T> keyed<T>(T item)\n    {{\n        {body}\n    }}\n}}\n"
            ),
            &[],
        );
        let keyed = lowered.body_of("keyed");

        assert_eq!(keyed.matches(r#"ZVAL "\0<sharp>\0types""#).count(), captures, "{form}: {keyed}");
        assert_eq!(keyed.matches(r##"ZVAL "string, #0""##).count(), 1, "{form}: {keyed}");
    }
}

/// The value of a `List` member that makes a `Map` passes the member its type arguments, as
/// `\Sharp\ListMembers::entries($receiver, /* type args "string" */)`, and the member's own call of the engine function
/// passes the `Map`'s, `int, #0`, which the engine reads from them.
#[test]
fn a_method_value_that_makes_a_map_passes_its_type_arguments() {
    let lowered = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public int run(List<string> items)\n    {\n        const made = items.entries;\n\n        return made().count();\n    }\n}\n",
        &[],
    );
    let run = lowered.body_of("run");

    assert_eq!(run.matches(r#"ZVAL "entries""#).count(), 1, "{run}");
    assert!(
        run.contains("SHARP_TYPE_ARGS\n                        null\n                        ZVAL \"string\"\n"),
        "{run}"
    );

    let (path, code) = common::effect_classes::LIST_MEMBERS;
    let entries = Lowered::named(path, code).body_of("entries");
    assert!(entries.contains(r##"ZVAL "int, #0""##), "{entries}");
}

/// ```php
/// $pick = $this->pick(...);
/// return $pick(5);
/// ```
///
/// A method value of a method that isn't generic stays PHP's first-class callable.
#[test]
fn a_method_value_of_a_method_that_is_not_generic_is_a_first_class_callable() {
    let lowered = Lowered::new(
        "namespace App;\n\nclass Report\n{\n    public int pick(int value) => value;\n\n    public int run()\n    {\n        let pick = this.pick;\n        return pick(5);\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "pick"
                METHOD_CALL
                  VAR
                    ZVAL "this"
                  ZVAL "pick"
                  CALLABLE_CONVERT
              RETURN
                CALL
                  VAR
                    ZVAL "pick"
                  ARG_LIST
                    ZVAL 5
        "#}
    );
}

/// ```php
/// return (function ($receiver) {
///     return function (int $value) use ($receiver) { return \Sharp\ListMembers::contains($receiver, $value, /* type args "int" */); };
/// })($ids);
/// return (function ($receiver) {
///     return function (string $key) use ($receiver) { return $receiver->has($key); };
/// })($this->prices);
/// return (function ($receiver) {
///     return function () use ($receiver) { return \Sharp\ListMembers::count($receiver, /* type args "int" */); };
/// })($ids);
/// ```
///
/// Spec section 14.3: a collection method's value is a closure over the collection, read once where the value is read,
/// so it holds the collection as it was then, as PHP copies an array into a parameter. A `List`'s member runs as the
/// static method of `Sharp\ListMembers`, as any extension method's value does, and a `Map`'s method runs on the `Map`.
/// Either way the closure takes the method's parameters by name, with the types the collection's type gives them.
/// A `List`'s member value that goes into a plain PHP `\Closure` parameter takes the element type its receiver gives
/// it, as a value that goes into a function type does, so plain PHP reads `int $value`, and the call passes `int`.
#[test]
fn a_list_member_value_a_plain_php_closure_parameter_takes_keeps_its_parameter_types() {
    let lowered = child_body(
        "string run(List<int> ids)",
        "        return this.describe(ids.contains);\n",
        "<?php namespace App\\Tenant; class Base { public function describe(\\Closure $callback): string { return ''; } }",
    );

    assert!(
        lowered.contains("PARAM\n                        ZVAL [1] \"int\"\n                        ZVAL \"value\""),
        "{lowered}"
    );
    assert!(
        lowered.contains(
            "SHARP_TYPE_ARGS\n                              null\n                              ZVAL \"int\""
        ),
        "{lowered}"
    );
}

/// ```php
/// return \Lib\Shapes::named()->name;
/// ```
///
/// A plain PHP object shape names no class, so a read of its property is a property read, and never a method value.
#[test]
fn a_property_of_a_plain_php_object_shape_is_a_property_read() {
    let lowered = Lowered::with(
        "namespace App;\n\nimport Lib.Shapes;\n\nclass Report\n{\n    public string run() => Shapes.named().name;\n}\n",
        &[(
            "src/Lib/Shapes.php",
            "<?php namespace Lib; final class Shapes { /** @return object{name: string} */ public static function named(): object { return (object) ['name' => 'a']; } }",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                PROP
                  STATIC_CALL
                    ZVAL "Lib\\Shapes"
                    ZVAL "named"
                    ARG_LIST
                  ZVAL "name"
        "#}
    );
}

/// ```php
/// return $status->label(...);
/// ```
///
/// An enum value's method value is the method's first-class callable, as a class value's is, not a read of a property
/// of that name.
#[test]
fn a_method_value_of_an_enum_value_is_a_first_class_callable() {
    let lowered = Lowered::with(
        "namespace App;\n\nclass Report\n{\n    public Function<string()> run(Status status) => status.label;\n}\n",
        &[(
            "src/App/Status.sharp",
            "namespace App;\n\nenum Status\n{\n    case Active;\n\n    public string label() => \"active\";\n}\n",
        )],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                METHOD_CALL
                  VAR
                    ZVAL "status"
                  ZVAL "label"
                  CALLABLE_CONVERT
        "#}
    );
}

/// ```php
/// return new \Sharp\Map<string, int>([...\array_merge([], ...\array_map(null, $defaults->keys(), \iterator_to_array($defaults, false))), 'root', 0, ...…]);
/// ```
///
/// A `Map` literal with a spread is a new `Map` of each key followed by its value, each spread `Map`'s and each
/// entry's in order, so every key stays and a later one wins.
#[test]
fn a_map_spread_puts_each_key_and_value_of_the_literal_parts_in_order() {
    assert_eq!(
        body_in(
            "Map<string, int> run(Map<string, int> defaults, Map<string, int> overrides)",
            "        return [...defaults, \"root\": 0, ...overrides];\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "defaults"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "defaults"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "defaults"
                                  VAR
                                    ZVAL "defaults"
                    ZVAL "string, int"
                  VAR
                    ZVAL "defaults"
              ASSIGN
                VAR
                  ZVAL "overrides"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "overrides"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "overrides"
                                  VAR
                                    ZVAL "overrides"
                    ZVAL "string, int"
                  VAR
                    ZVAL "overrides"
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Map"
                    ARG_LIST
                      ARRAY [3]
                        UNPACK
                          CALL
                            ZVAL "array_merge"
                            ARG_LIST
                              ARRAY [3]
                              UNPACK
                                CALL
                                  ZVAL "array_map"
                                  ARG_LIST
                                    ZVAL null
                                    METHOD_CALL
                                      VAR
                                        ZVAL "defaults"
                                      ZVAL "keys"
                                      ARG_LIST
                                    CALL
                                      ZVAL "iterator_to_array"
                                      ARG_LIST
                                        VAR
                                          ZVAL "defaults"
                                        ZVAL false
                        ARRAY_ELEM
                          ZVAL "root"
                          null
                        ARRAY_ELEM
                          ZVAL 0
                          null
                        UNPACK
                          CALL
                            ZVAL "array_merge"
                            ARG_LIST
                              ARRAY [3]
                              UNPACK
                                CALL
                                  ZVAL "array_map"
                                  ARG_LIST
                                    ZVAL null
                                    METHOD_CALL
                                      VAR
                                        ZVAL "overrides"
                                      ZVAL "keys"
                                      ARG_LIST
                                    CALL
                                      ZVAL "iterator_to_array"
                                      ARG_LIST
                                        VAR
                                          ZVAL "overrides"
                                        ZVAL false
                  ZVAL "string, int"
        "#}
    );
}

/// A PHP class whose `__get` and `__callStatic` serve undeclared members, with a static property and a static method.
const MAGIC_ORDER: (&str, &str) = (
    "src/Lib/Order.php",
    "<?php namespace Lib; final class Order { public static int $max = 3; public static function twice(int $n): int { return $n * 2; } public function __get(string $name): mixed { return null; } public static function __callStatic(string $name, array $arguments): mixed { return null; } }",
);

/// ```php
/// \Lib\Order::where($extra);
/// ```
///
/// `Order.where(x)` calls the static method a `@method static` tag declares, though `__get` would serve a property
/// read of the same name, as PHP runs `Order::where($x)`. So the call lowers to a static call of its name, and a
/// standard library method whose body is that call gives an inline form.
#[test]
fn a_static_call_beside_a_get_is_the_static_method_a_tag_declares() {
    let order = MAGIC_ORDER.1.replacen("final class", "/** @method static mixed where(int $id) */ final class", 1);
    let tagged = (MAGIC_ORDER.0, order.as_str());
    let library = "namespace Sharp;\n\nimport Lib.Order;\n\npublic class Text\n{\n    public static Any? found(int id) => Order.where(id);\n}\n";
    let forms: Vec<String> = common::checked(TEXT.0, library, &[tagged], inline_forms)
        .expect("the library file is checked")
        .into_iter()
        .map(|(name, _)| String::from_utf8_lossy(&name).into_owned())
        .collect();

    assert_eq!(forms, ["Sharp\\Text::found"]);
    assert_eq!(
        Lowered::with(
            "namespace App.Tenant;\n\nimport Lib.Order;\n\nclass Report\n{\n    public void run(int extra)\n    {\n        Order.where(extra);\n    }\n}\n",
            &[tagged],
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              STATIC_CALL
                ZVAL "Lib\\Order"
                ZVAL "where"
                ARG_LIST
                  VAR
                    ZVAL "extra"
        "#}
    );
}

/// `Class.y` reads only a member the class declares. One its `__callStatic` would serve is refused, so the lowering of
/// `Class.y` never meets a magic member.
#[test]
fn a_static_member_only_a_magic_method_serves_is_refused() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Order;\n\nclass Report\n{\n    public void run()\n    {\n        const where = Order.where;\n    }\n}\n",
        &[MAGIC_ORDER],
    );

    assert_eq!(lowered.diagnostics(), ["9:29 compile error: `Order.where` does not exist."]);
}

/// ```php
/// public function run(int $limit = (static function () { return \Lib\Order::$max; })()): int
/// ```
///
/// A parameter default is any expression, spec section 7, so one that reads a static property or takes a static
/// method runs in a static closure, as any default PHP's constant expression cannot hold does.
#[test]
fn a_static_property_or_method_in_a_parameter_default_runs_in_a_static_closure() {
    let property = [Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Order;\n\nclass Report\n{\n    public int run(int limit = Order.max)\n    {\n        return limit;\n    }\n}\n",
        &[MAGIC_ORDER],
    )];
    let method = [Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Order;\n\nclass Report\n{\n    public int run(Function<int(int)> twice = Order.twice)\n    {\n        return twice(1);\n    }\n}\n",
        &[MAGIC_ORDER],
    )];

    assert_eq!(
        member_in(&property, "Report", &[0, 0, 0, 2]),
        indoc! {r#"
            CALL
              CLOSURE [16] "" @7-7
                PARAM_LIST
                null
                STMT_LIST
                  RETURN
                    STATIC_PROP
                      ZVAL "Lib\\Order"
                      ZVAL "max"
                null
                null
              ARG_LIST
        "#}
    );
    assert_eq!(
        member_in(&method, "Report", &[0, 0, 0, 2]),
        indoc! {r#"
            CALL
              CLOSURE [16] "" @7-7
                PARAM_LIST
                null
                STMT_LIST
                  RETURN
                    STATIC_CALL
                      ZVAL "Lib\\Order"
                      ZVAL "twice"
                      CALLABLE_CONVERT
                null
                null
              ARG_LIST
        "#}
    );
}

/// ```php
/// return \Sharp\Int::parse($extra)->unwrap() + \Sharp\Float::parse($extra)->unwrap();
/// ```
#[test]
fn int_and_float_are_the_classes_of_the_sharp_namespace() {
    assert_eq!(
        body_in(
            "float run(string extra)",
            "        return Int.parse(extra).unwrap() + Float.parse(extra).unwrap();\n",
            &[common::INT, common::FLOAT, common::PARSE_LIBRARY[0], common::PARSE_LIBRARY[1], common::PARSE_LIBRARY[2]]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  METHOD_CALL
                    STATIC_CALL
                      ZVAL "Sharp\\Int"
                      ZVAL "parse"
                      ARG_LIST
                        VAR
                          ZVAL "extra"
                    ZVAL "unwrap"
                    ARG_LIST
                  METHOD_CALL
                    STATIC_CALL
                      ZVAL "Sharp\\Float"
                      ZVAL "parse"
                      ARG_LIST
                        VAR
                          ZVAL "extra"
                    ZVAL "unwrap"
                    ARG_LIST
        "#}
    );
}

/// ```php
/// public function __construct()
/// {
///     $this->created = new \Sharp\Position(__FILE__, 5, 32, 'App.Tenant.Report.Report');
///     $here = new \Sharp\Position(__FILE__, 9, 22, 'App.Tenant.Report.Report');
/// }
/// public function run(): int
/// {
///     return (new \Sharp\Position(__FILE__, 14, 16, 'App.Tenant.Report.run'))->line;
/// }
/// ```
///
/// A written constructor and its initial values name the constructor, and the method after it names itself.
#[test]
fn position_current_in_a_written_constructor_and_its_initial_values_names_the_constructor() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    private Position created = Position.current();\n\n    public Report()\n    {\n        const here = Position.current();\n    }\n\n    public int run()\n    {\n        return Position.current().line;\n    }\n}\n",
    );
    let members = lowered.child(lowered.child(lowered.root(), 2), 2);

    assert_eq!(
        lowered.render(lowered.child(lowered.child(members, 1), 2)),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "created"
                NEW
                  ZVAL "Sharp\\Position"
                  ARG_LIST
                    MAGIC_CONST [347]
                    ZVAL 5
                    ZVAL 32
                    ZVAL "App.Tenant.Report.Report"
              ASSIGN
                VAR
                  ZVAL "here"
                NEW
                  ZVAL "Sharp\\Position"
                  ARG_LIST
                    MAGIC_CONST [347]
                    ZVAL 9
                    ZVAL 22
                    ZVAL "App.Tenant.Report.Report"
        "#}
    );
    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                PROP
                  NEW
                    ZVAL "Sharp\\Position"
                    ARG_LIST
                      MAGIC_CONST [347]
                      ZVAL 14
                      ZVAL 16
                      ZVAL "App.Tenant.Report.run"
                  ZVAL "line"
        "#}
    );
}

/// ```php
/// public string $folder { get => (new \Sharp\Position(__FILE__, 5, 29, 'App.Tenant.Report.folder'))->directory; }
/// public function line(): int { return (new \Sharp\Position(__FILE__, 12, 26, 'App.Tenant.Status.line'))->line; }
/// ```
///
/// A computed property's body names the property, and an enum's method names the enum and the method.
#[test]
fn position_current_in_a_computed_property_or_an_enum_method_names_its_member() {
    let class = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string folder => Position.current().directory;\n}\n",
    );
    let r#enum = Lowered::new(
        "namespace App.Tenant;\n\nenum Status\n{\n    case Active;\n\n    public int line() => Position.current().line;\n}\n",
    );

    assert_eq!(positions(&class), ["5:29 App.Tenant.Report.folder"]);
    assert_eq!(positions(&r#enum), ["7:26 App.Tenant.Status.line"]);
}

/// ```php
/// public string $slug { get { return (new \Sharp\Position(__FILE__, 5, 39, 'App.Tenant.Report.slug'))->function; } }
/// ```
///
/// A `get` body names its property, as C#'s `[CallerMemberName]` names a property for code in its accessors.
#[test]
fn position_current_in_a_get_body_names_its_property() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string slug { get { return Position.current().function; } }\n}\n",
    );

    assert_eq!(positions(&lowered), ["5:39 App.Tenant.Report.slug"]);
}

/// ```php
/// public string $folder { get => (new \Sharp\Position(__FILE__, 5, 29, 'App.Tenant.Report.folder'))->directory; }
/// public string $title { set { $this->title = (new \Sharp\Position(__FILE__, 6, 46, 'App.Tenant.Report.title'))->function; } }
/// ```
///
/// A `set` body names its property, and the computed property before it does not leak its name into it.
#[test]
fn position_current_in_a_set_body_names_its_property() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string folder => Position.current().directory;\n    public string title { get; set { field = Position.current().function; } }\n\n    public Report()\n    {\n        this.title = \"\";\n    }\n}\n",
    );

    assert_eq!(positions(&lowered), ["5:29 App.Tenant.Report.folder", "6:46 App.Tenant.Report.title"]);
}

/// ```php
/// public function __construct()
/// {
///     $this->created = new \Sharp\Position(__FILE__, 6, 32, 'App.Tenant.Report.Report');
/// }
/// ```
///
/// An initial value declared after a computed property still runs in the constructor, so it names the constructor. The
/// `created#initial` that reflection's `Property.defaultValue()` runs names the property.
#[test]
fn position_current_in_an_initial_value_after_a_computed_property_names_the_constructor() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string folder => Position.current().directory;\n    private Position created = Position.current();\n}\n",
    );

    assert_eq!(
        positions(&lowered),
        ["6:32 App.Tenant.Report.Report", "5:29 App.Tenant.Report.folder", "6:32 App.Tenant.Report.created"]
    );
}

/// Each new `Position` as `line:column function`, in the order the bridge lowers them.
fn positions(lowered: &Lowered) -> Vec<String> {
    assert_eq!(lowered.diagnostics(), Vec::<String>::new(), "the source lowers");

    lowered
        .written()
        .into_iter()
        .filter(|(index, node)| {
            node.kind == sharp_kind::SHARP_AST_NEW
                && lowered.text(lowered.nodes()[lowered.child(*index as u32, 0) as usize].text) == "Sharp\\Position"
        })
        .map(|(index, node)| {
            let arguments = lowered.child(index as u32, 1);
            let argument = |index| &lowered.nodes()[lowered.child(arguments, index) as usize];

            format!("{}:{} {}", node.line, argument(2).long_value, lowered.text(argument(3).text))
        })
        .collect()
}

/// ```php
/// public static function logSlow(string $message, \Sharp\Position $caller = new \Sharp\Position(__FILE__, 5, 66, 'App.Reports.logSlow')): void {}
/// public function run(): void
/// {
///     \App\Reports::logSlow('slow query', caller: new \Sharp\Position(__FILE__, 9, 9, 'App.Reports.run'));
///     \App\Reports::logSlow('named', caller: new \Sharp\Position(__FILE__, 10, 42, 'App.Reports.run'));
///     $log = \App\Reports::logSlow(...);
///     $log('through a value');
/// }
/// ```
///
/// Spec section 27: as a parameter's default, `Position.current()` gives the caller's position, so a PHP# call that
/// leaves the parameter out passes the start of the call, and one that names it passes its own. A call through a
/// function value has no call the bridge knows, so it gets the default, the position of the declaration, as a plain PHP
/// caller does.
#[test]
fn a_position_current_default_takes_the_position_of_the_php_sharp_call() {
    let lowered = Lowered::new(
        "namespace App;\n\nclass Reports\n{\n    public static void logSlow(string message, Position caller = Position.current()) { }\n\n    public void run()\n    {\n        Reports.logSlow(\"slow query\");\n        Reports.logSlow(\"named\", caller: Position.current());\n        const log = Reports.logSlow;\n        log(\"through a value\");\n    }\n}\n",
    );

    assert_eq!(positions(&lowered), ["5:66 App.Reports.logSlow", "9:9 App.Reports.run", "10:42 App.Reports.run"]);
}

/// Spec section 6.6: an indexer runs as PHP's `ArrayAccess`, which the class implements: `offsetGet` and
/// `offsetExists` call its hidden `#get`, `offsetSet` its `#set`, and the method of an accessor it doesn't declare, as
/// `offsetUnset` always, throws `LogicException` with the reason. A struct's indexer runs the same way.
#[test]
fn an_indexer_runs_as_array_access() {
    let rows = Lowered::new(
        "namespace App;\n\npublic class Rows\n{\n    private List<int> lines = [];\n\n    public int this[int index]\n    {\n        get => this.lines[index];\n        set => this.lines[index] = value;\n    }\n}\n",
    );
    let tree = rows.tree();
    assert!(tree.contains("ZVAL \"ArrayAccess\"\n"), "{tree}");
    let exists = rows.body_of("offsetExists");
    assert!(exists.contains("ZVAL \"#get\"\n") && exists.contains("BINARY_OP"), "{exists}");
    assert!(rows.body_of("offsetSet").contains("ZVAL \"#set\"\n"));
    assert!(rows.body_of("offsetUnset").contains("`App.Rows`'s indexer has no unset, as a C# indexer has none."));

    let read_only = Lowered::new(
        "namespace App;\n\npublic struct Pair\n{\n    public Pair(public int first { get; }) { }\n\n    public int this[int index]\n    {\n        get => this.first + index;\n    }\n}\n",
    );
    let set = read_only.body_of("offsetSet");
    assert!(set.contains("`App.Pair`'s indexer has no set, as a C# indexer has none."), "{set}");
}

/// Spec section 18: a template shows a `bool` as `true` or `false`, and a union that holds one tests the value each
/// time it runs, so `${flag}` of an `int|bool` shows an `int` as the number.
#[test]
fn a_template_shows_the_bool_of_a_union_as_its_text() {
    let lowered = Lowered::new(
        "namespace App;\n\npublic class Shown\n{\n    public string show(int|bool flag) => `flag: ${flag}`;\n}\n",
    );

    let show = lowered.body_of("show");
    assert!(show.contains("ZVAL \"is_bool\"\n") && show.contains("CONDITIONAL"), "{show}");
}

/// Spec section 12: a struct that names `Iterable<T>` in its header is PHP's `IteratorAggregate`, as a class is.
#[test]
fn a_struct_that_names_iterable_is_an_iterator_aggregate() {
    let lowered = Lowered::new(
        "namespace App;\n\npublic struct Digits : Iterable<int>\n{\n    public Digits(public int count { get; }) { }\n\n    public Iterable<int> elements()\n    {\n        yield this.count;\n    }\n}\n",
    );

    let tree = lowered.tree();
    assert!(tree.contains("ZVAL \"IteratorAggregate\"\n"), "{tree}");
}

/// Spec section 27: a default that reads one field of the caller's position, as `Position.current().line`, takes that
/// field of the position of the PHP# call that leaves the parameter out.
#[test]
fn a_caller_position_field_default_takes_that_field_of_the_callers_position() {
    let lowered = Lowered::new(
        "namespace App;\n\nclass Reports\n{\n    public static void logSlow(string message, int line = Position.current().line) { }\n\n    public void run()\n    {\n        Reports.logSlow(\"slow query\");\n    }\n}\n",
    );

    let run = lowered.body_of("run");
    assert!(run.contains("NAMED_ARG\n") && run.contains("PROP\n") && run.contains("ZVAL \"line\"\n"), "{run}");
}

/// A call that spreads a list of known length that doesn't reach the parameter passes the caller's position, as a
/// call that writes its arguments does.
#[test]
fn a_spread_that_cannot_fill_the_position_takes_the_position_of_the_call() {
    let lowered = Lowered::new(
        "namespace App;\n\nclass Reports\n{\n    public static void logSlow(string message, Position caller = Position.current()) { }\n\n    public void run()\n    {\n        Reports.logSlow(...[\"slow query\"]);\n    }\n}\n",
    );

    assert_eq!(positions(&lowered), ["5:66 App.Reports.logSlow", "9:9 App.Reports.run"]);
}

/// ```php
/// public function __construct(\Sharp\Position $made = new \Sharp\Position(__FILE__, 5, 33, 'App.Note.Note')) {}
/// public function seen(int $times, \Sharp\Position $where = new \Sharp\Position(__FILE__, 7, 49, 'App.Note.seen')): int {}
/// public static function make(): \App\Note
/// {
///     $note = new \App\Note(made: new \Sharp\Position(__FILE__, 14, 22, 'App.Note.make'));
///     $note->seen(1, where: new \Sharp\Position(__FILE__, 15, 9, 'App.Note.make'));
///     return $note;
/// }
/// ```
///
/// A constructor's parameter and an instance method's take the caller's position as a static method's does.
#[test]
fn a_position_current_default_of_a_constructor_or_an_instance_method_takes_the_callers_position() {
    let lowered = Lowered::new(
        "namespace App;\n\nclass Note\n{\n    public Note(Position made = Position.current()) { }\n\n    public int seen(int times, Position where = Position.current())\n    {\n        return times;\n    }\n\n    public static Note make()\n    {\n        const note = new Note();\n        note.seen(1);\n        return note;\n    }\n}\n",
    );

    assert_eq!(
        positions(&lowered),
        ["5:33 App.Note.Note", "7:49 App.Note.seen", "14:22 App.Note.make", "15:9 App.Note.make"]
    );
}

/// A compiled file runs on other machines than the one that compiled it, so one workspace file lowers to the same bytes
/// from any workspace root, and no text of it names the file: `Position.current()` reads the file where it runs.
#[test]
fn a_file_lowers_to_the_same_bytes_from_any_workspace_root_and_names_no_path() {
    let code = method("        const here = Position.current();\n        return 1;\n");
    let encoded = ["/home/ci/build", "/srv/app/releases/42"].map(|root| {
        let file = File::new(
            Cow::Borrowed(b"src/Report.sharp"),
            FileType::Host,
            Some(Path::new(root).join("src/Report.sharp")),
            Cow::Owned(code.clone().into_bytes()),
        );
        let unit = common::checked_file(&file, &[], &InlineForms::default(), lower).expect("the source lowers");
        assert!(
            !unit.texts().windows(b"Report.sharp".len()).any(|text| text == b"Report.sharp"),
            "no text names the file"
        );

        encode(&unit, file.contents(), [0; 16], [0; 16], &[])
    });

    assert_eq!(encoded[0], encoded[1]);
}

/// ```php
/// \App\Position::current();
/// ```
///
/// Only the standard library's `Position` gives a position. An imported or declared `Position` is the file's own class.
#[test]
fn an_imported_or_declared_position_is_an_ordinary_static_call() {
    let imported = Lowered::with(
        "namespace App.Tenant;\n\nimport App.Position;\n\nclass Report\n{\n    public int run()\n    {\n        Position.current();\n        return 1;\n    }\n}\n",
        &[(
            "src/App/Position.php",
            "<?php namespace App; final class Position { public static function current(): int { return 1; } }",
        )],
    );
    let declared = Lowered::with(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int run()\n    {\n        Position.current();\n        return 1;\n    }\n}\n",
        &[(
            "src/App/Tenant/Position.sharp",
            "namespace App.Tenant;\n\nclass Position\n{\n    public static int current() => 1;\n}\n",
        )],
    );

    for (lowered, class) in [(imported, r#""App\\Position""#), (declared, r#""App\\Tenant\\Position""#)] {
        assert_eq!(
            lowered.body(),
            format!(
                "STMT_LIST\n  STATIC_CALL\n    ZVAL {class}\n    ZVAL \"current\"\n    ARG_LIST\n  RETURN\n    ZVAL 1\n"
            )
        );
    }
}

/// ```php
/// $b = $a === $a; $b = $a !== $a; $b = $calc === $calc; $b = $calc !== $calc; $b = $a < $a; $b = $a <= $a;
/// $b = $a > $a; $b = $a >= $a;
/// ```
///
/// `==` and `!=` compare values strictly, so they are `ZEND_IS_IDENTICAL` and `ZEND_IS_NOT_IDENTICAL`, `[16]` and
/// `[17]`, as `===` and `!==` on a class instance are. `[20]` and `[21]` are `ZEND_IS_SMALLER` and
/// `ZEND_IS_SMALLER_OR_EQUAL`. `>` and `>=` have kinds of their own.
#[test]
fn comparison_operators_are_the_kinds_php_gives_them() {
    let tree = body_in(
        "int run(Calc calc)",
        "        let a = 1;\n        let b = a == a;\n        b = a != a;\n        b = calc === calc;\n        b = calc !== calc;\n        b = a < a;\n        b = a <= a;\n        b = a > a;\n        b = a >= a;\n        return b ? a : 0;\n",
        &[("src/Lib/Calc.php", "<?php namespace Lib; final class Calc {}")],
    );

    assert_eq!(
        assigned_values(&tree),
        [
            "ZVAL 1",
            "BINARY_OP [16]",
            "BINARY_OP [17]",
            "BINARY_OP [16]",
            "BINARY_OP [17]",
            "BINARY_OP [20]",
            "BINARY_OP [21]",
            "GREATER",
            "GREATER_EQUAL",
        ]
    );
}

/// The kind of the value each top-level assignment of a body's tree assigns, in order.
fn assigned_values(tree: &str) -> Vec<&str> {
    let lines: Vec<&str> = tree.lines().collect();

    lines.windows(4).filter(|window| window[0] == "  ASSIGN").map(|window| window[3].trim_start()).collect()
}

/// ```php
/// $a = $extra; $b = $a === null; $b = null !== $a; $b = $a === $a;
/// ```
///
/// `==` and `!=` on a nullable value are lifted: null equals only null, so `0 == null` is false. `[16]` and `[17]` are
/// `ZEND_IS_IDENTICAL` and `ZEND_IS_NOT_IDENTICAL`, which compare `null` that way.
#[test]
fn equality_with_null_is_identity() {
    let tree = body_in(
        "int run(int? extra)",
        "        let a = extra;\n        let b = a == null;\n        b = null != a;\n        b = a == a;\n        return b ? 1 : 0;\n",
        &[],
    );

    assert_eq!(assigned_values(&tree), ["VAR", "BINARY_OP [16]", "BINARY_OP [17]", "BINARY_OP [16]"]);
}

/// ```php
/// $b = $text === "01"; $b = $text !== "01"; $b = $total === 1; $b = $status === Status::Open;
/// ```
///
/// Spec section 19: `==` compares values strictly, so `"1" == "01"` and `"1e3" == "1000"` are false, as PHP's `===`
/// makes them. `[16]` and `[17]` are `ZEND_IS_IDENTICAL` and `ZEND_IS_NOT_IDENTICAL`.
#[test]
fn equality_of_strings_ints_and_enums_is_identity() {
    let tree = body_in(
        "int run(string text, int total, Status status)",
        "        let b = text == \"01\";\n        b = text != \"01\";\n        b = total == 1;\n        b = status == Status.Open;\n        return b ? 1 : 0;\n",
        &[("src/App/Tenant/Status.php", "<?php namespace App\\Tenant; enum Status { case Open; case Closed; }")],
    );

    assert_eq!(assigned_values(&tree), ["BINARY_OP [16]", "BINARY_OP [17]", "BINARY_OP [16]", "BINARY_OP [16]"]);
}

/// ```php
/// $b = \Sharp\Internal\equals($either, $tags); $b = !\Sharp\Internal\equals($either, 1);
/// return $b && \Sharp\Internal\equals($tuple, 1);
///
/// return \Sharp\Internal\contains($rows, $either);
/// ```
///
/// Spec section 19: a value that may be a collection or another type compares by what it holds, which only the running
/// value tells, so `==` on it runs the engine's `\Sharp\Internal\equals`, and `!=` is its `!`.
#[test]
fn equality_of_a_union_that_holds_a_collection_compares_by_what_it_holds() {
    let body = body_in(
        "bool run(Set<int>|int either, Set<int> tags, int|[int, string] tuple)",
        "        let b = either == tags;\n        b = either != 1;\n        return b && tuple == 1;\n",
        &[],
    );
    let comparisons = &body[body.find("  ASSIGN\n    VAR\n      ZVAL \"b\"").expect("the comparisons")..];

    assert_eq!(
        format!("STMT_LIST\n{comparisons}"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                CALL
                  ZVAL "Sharp\\Internal\\equals"
                  ARG_LIST
                    VAR
                      ZVAL "either"
                    VAR
                      ZVAL "tags"
              ASSIGN
                VAR
                  ZVAL "b"
                UNARY_OP [14]
                  CALL
                    ZVAL "Sharp\\Internal\\equals"
                    ARG_LIST
                      VAR
                        ZVAL "either"
                      ZVAL 1
              RETURN
                AND
                  VAR
                    ZVAL "b"
                  CALL
                    ZVAL "Sharp\\Internal\\equals"
                    ARG_LIST
                      VAR
                        ZVAL "tuple"
                      ZVAL 1
        "#}
    );
    // A search is the engine's, which compares each element as `==` does, never with `\in_array`'s `===`.
    let search = body_in(
        "bool run(List<Set<int>|int> rows, Set<int>|int either)",
        "        return rows.contains(either);\n",
        &[],
    );
    assert_eq!(
        format!("STMT_LIST\n{}", &search[search.find("  RETURN").expect("the search")..]),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\contains"
                  ARG_LIST
                    VAR
                      ZVAL "rows"
                    VAR
                      ZVAL "either"
        "#}
    );
}

/// ```php
/// $b = \Sharp\Internal\equals($raw, $counts); $b = !\Sharp\Internal\equals($raw, 1.5); $b = $raw === "pro";
/// return $b && $raw === null;
/// ```
///
/// Spec section 24: an unchecked `Any?` compares by value with whatever it holds, so `==` on it runs the engine's
/// `\Sharp\Internal\equals`, which compares a `Map` by its entries and an `int` with a `float` as two floats, and `!=`
/// is its `!`. A string, a `bool` and `null` equal only the same one, so `===` tests them. The body starts with the
/// statement that makes `counts` a `Map`.
#[test]
fn equality_of_an_unchecked_any_compares_by_value() {
    let body = body_in(
        "bool run(Any? raw, Map<string, int> counts)",
        "        let b = raw == counts;\n        b = raw != 1.5;\n        b = raw == \"pro\";\n        return b && raw == null;\n",
        &[],
    );
    let comparisons = &body[body.find("  ASSIGN\n    VAR\n      ZVAL \"b\"").expect("the comparisons")..];

    assert_eq!(
        format!("STMT_LIST\n{comparisons}"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                CALL
                  ZVAL "Sharp\\Internal\\equals"
                  ARG_LIST
                    VAR
                      ZVAL "raw"
                    VAR
                      ZVAL "counts"
              ASSIGN
                VAR
                  ZVAL "b"
                UNARY_OP [14]
                  CALL
                    ZVAL "Sharp\\Internal\\equals"
                    ARG_LIST
                      VAR
                        ZVAL "raw"
                      ZVAL 1.5
              ASSIGN
                VAR
                  ZVAL "b"
                BINARY_OP [16]
                  VAR
                    ZVAL "raw"
                  ZVAL "pro"
              RETURN
                AND
                  VAR
                    ZVAL "b"
                  BINARY_OP [16]
                    VAR
                      ZVAL "raw"
                    ZVAL null
        "#}
    );
}

/// ```php
/// return [$f(2), $holder->onTotal(2), $count(2), ($steps[0])(2)];
/// ```
///
/// Spec section 24: a function value may hold a plain PHP closure, which returns an `int` where the function type says
/// `float`. So a call of a function value whose result holds a `float` checks its result, as a call into plain PHP
/// does, and the check converts the `int`, whether the value is a local, a property or any other expression, which
/// the check names as the file writes it. A result with no `float` needs no check.
#[test]
fn a_call_of_a_function_value_checks_a_float_result() {
    assert_eq!(
        Lowered::with(
            &method_with(
                "List<Any> run(Function<float(int)> f, Holder holder, Function<int(int)> count, List<Function<float(int)>> steps)",
                "        return [f(2), holder.onTotal(2), count(2), steps[0](2)];\n",
            ),
            &[("src/App/Tenant/Holder.sharp", "namespace App.Tenant;\n\npublic class Holder\n{\n    public Function<List<float>(int)> onTotal { get; } = (int n) => [1.5];\n}\n")],
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                ARRAY [3]
                  ARRAY_ELEM
                    VERIFY_TYPE_ARGS
                      CALL
                        VAR
                          ZVAL "f"
                        ARG_LIST
                          ZVAL 2
                      ZVAL "float"
                      ZVAL "f()"
                    null
                  ARRAY_ELEM
                    VERIFY_TYPE_ARGS
                      CALL
                        PROP
                          VAR
                            ZVAL "holder"
                          ZVAL "onTotal"
                        ARG_LIST
                          ZVAL 2
                      ZVAL "List<float>"
                      ZVAL "onTotal()"
                    null
                  ARRAY_ELEM
                    CALL
                      VAR
                        ZVAL "count"
                      ARG_LIST
                        ZVAL 2
                    null
                  ARRAY_ELEM
                    VERIFY_TYPE_ARGS
                      CALL
                        DIM
                          VAR
                            ZVAL "steps"
                          ZVAL 0
                        ARG_LIST
                          ZVAL 2
                      ZVAL "float"
                      ZVAL "steps[0]()"
                    null
        "#}
    );
}

/// ```php
/// $read = \Sharp\Internal\returned($source->read(), $source, 'read', 'Any', 'App.Tenant.Source.read()');
/// return \Sharp\Internal\map($numbers, $f);
/// ```
///
/// Spec section 24: a plain PHP class may implement a PHP# interface, and the engine runs the function value a
/// collection method takes and keeps what it returns, so a call of either checks a result that holds an `Any` or a
/// `float`, the interface member's through `\Sharp\Internal\returned`. A lambda written in PHP# returns what its type says, so the collection method given one checks nothing,
/// and a PHP# method given a function value checks its own result where it returns.
#[test]
fn an_interface_method_and_a_collection_method_given_a_function_value_check_their_results() {
    let body = Lowered::with(
        &method_with(
            "List<float> run(Source source, List<int> numbers, Function<float(int)> f)",
            "        Any read = source.read();\n        List<float> doubled = numbers.map((int n) => n * 2.0);\n        List<float> applied = Doubler.apply(f);\n        return numbers.map(f);\n",
        ),
        &[
            ("src/App/Tenant/Source.sharp", "namespace App.Tenant;\n\npublic interface Source\n{\n    Any read();\n}\n"),
            (
                "src/App/Tenant/Doubler.sharp",
                "namespace App.Tenant;\n\npublic static class Doubler\n{\n    public static List<float> apply(Function<float(int)> f) => [f(1)];\n}\n",
            ),
        ],
    )
    .body();

    assert!(
        body.contains("ZVAL \"read\"\n        ZVAL \"Any\"\n        ZVAL \"App.Tenant.Source.read()\"\n"),
        "{body}"
    );
    assert!(body.contains("      ZVAL \"List<float>\"\n      ZVAL \"map()\"\n"), "{body}");
    assert!(body.contains("ZVAL \"apply\""), "{body}");
    assert_eq!(body.matches("VERIFY_TYPE_ARGS").count(), 1, "{body}");
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"").count(), 1, "{body}");
}

/// Spec section 22: each PHP# call of a PHP# interface's instance member checks its result, so `[2]`,
/// `ZEND_SHARP_RESULT_CALLER_CHECKED`, marks each such member's PHP return type, and the engine links a plain PHP method
/// that declares none under it, a `void` or `never` member's included.
#[test]
fn an_interface_member_marks_its_return_type_as_checked_by_each_call() {
    let lowered = Lowered::with(
        "namespace App;\n\nimport Lib.Relation;\n\npublic interface Taggable\n{\n    Relation relate(string name);\n\n    List<int> ids();\n\n    void touch();\n\n    never fail(string reason);\n}\n",
        &[("src/Lib/Relation.php", "<?php namespace Lib; class Relation {}")],
    );
    let marked = |name: &str| lowered.render(lowered.child(lowered.method_named(name), 3));

    assert_eq!(
        marked("relate"),
        "SHARP_TYPE_ARGS [2]\n  ZVAL \"Lib\\\\Relation\"\n  ZVAL \"Function<Lib.Relation(string)>\"\n"
    );
    assert_eq!(marked("ids"), "SHARP_TYPE_ARGS [2]\n  TYPE [7]\n  ZVAL \"Function<List<int>()>\"\n");
    assert_eq!(marked("touch"), "SHARP_TYPE_ARGS [2]\n  ZVAL [1] \"void\"\n  ZVAL \"Function<void()>\"\n");
    assert_eq!(marked("fail"), "SHARP_TYPE_ARGS [2]\n  ZVAL [1] \"never\"\n  ZVAL \"Function<never(string)>\"\n");
}

/// ```php
/// $tags = \Sharp\Internal\returned($owner->relate('tags'), $owner, 'relate', 'App.Relation', 'App.Taggable.relate()');
/// ```
///
/// Spec section 22: a plain PHP class implements a PHP# interface's member with a method that may declare no return
/// type, so each PHP# call of the member reads its result through `\Sharp\Internal\returned`, as does a call of its
/// method value, named as PHP# writes the member. The result of plain PHP's method crosses into the type the call reads
/// and is checked as a collection alone, `List<Any?>`, inside a tuple too, and as the type argument of a generic
/// interface's member. A null-safe call reads the type the member declares, since the engine gives its null back where
/// the receiver is null. A result of any value, a `void` or `never` one and a call of a PHP# class's own method take
/// none.
#[test]
fn a_call_of_an_interface_member_checks_its_result() {
    let body = Lowered::with(
        &method_with(
            "void run(Taggable owner, Taggable? maybe, Source<Relation> source, Relation relation)",
            "        Relation tags = owner.relate(\"tags\");\n        List<int> ids = owner.ids();\n        Set<string> names = owner.names();\n        Map<string, int> counts = owner.counts();\n        Iterable<int> stream = owner.stream();\n        [List<int>, string] pair = owner.pair();\n        Relation? maybeTags = maybe?.relate(\"maybe\");\n        Relation read = source.read();\n        Any? raw = owner.raw();\n        owner.touch();\n        Relation again = relation.again();\n        const relate = owner.relate;\n        Relation named = relate(\"named\");\n        owner.fail(\"stopped\");\n",
        ),
        &[
            (
                "src/App/Tenant/Taggable.sharp",
                "namespace App.Tenant;\n\npublic interface Taggable\n{\n    Relation relate(string name);\n\n    List<int> ids();\n\n    Set<string> names();\n\n    Map<string, int> counts();\n\n    Iterable<int> stream();\n\n    [List<int>, string] pair();\n\n    Any? raw();\n\n    void touch();\n\n    never fail(string reason);\n}\n",
            ),
            ("src/App/Tenant/Source.sharp", "namespace App.Tenant;\n\npublic interface Source<T>\n{\n    T read();\n}\n"),
            (
                "src/App/Tenant/Relation.sharp",
                "namespace App.Tenant;\n\npublic class Relation\n{\n    public Relation() { }\n\n    public Relation again() => this;\n}\n",
            ),
        ],
    )
    .body();

    let flat = body.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    let returned = |method: &str, types: &str, target: &str| {
        flat.matches(&format!("ZVAL \"{method}\"\nZVAL \"{types}\"\nZVAL \"App.Tenant.{target}()\"\n")).count()
    };

    // The relate of the call, of the null-safe call and of the method value's call.
    assert_eq!(returned("relate", "App.Tenant.Relation", "Taggable.relate"), 3, "{body}");
    assert_eq!(returned("ids", "List<int>, List<Any?>", "Taggable.ids"), 1, "{body}");
    assert_eq!(returned("names", "Set<string>, Set<Any?>", "Taggable.names"), 1, "{body}");
    assert_eq!(returned("counts", "Map<string, int>, Map<Any?, Any?>", "Taggable.counts"), 1, "{body}");
    assert_eq!(returned("stream", "Iterable<int>, Iterable<Any?>", "Taggable.stream"), 1, "{body}");
    assert_eq!(returned("pair", "[List<int>, string], [List<Any?>, string]", "Taggable.pair"), 1, "{body}");
    assert_eq!(returned("read", "App.Tenant.Relation", "Source.read"), 1, "{body}");
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"").count(), 9, "{body}");
    assert!(!body.contains("VERIFY_TYPE_ARGS"), "{body}");
}

/// ```php
/// $names = \Sharp\Internal\returned($owner->names(), $owner, 'names', 'Set<string>, Set<Any?>', …);
/// return \Sharp\Internal\containsKey(\Sharp\Internal\returned($owner->names(), …), 'b')
///     && \Sharp\Internal\containsKey(\Sharp\Internal\returned($owner->counts(), …), 'a')
///     && \Lib\Calc::total(\Sharp\Internal\arrayOf(\Sharp\Internal\returned($owner->counts(), …))) > 0
///     && \Sharp\Internal\containsKey($names, 'd');
/// ```
///
/// Spec section 22: a plain PHP class may implement a PHP# interface's member, so the `Set` or the `Map` a call of the
/// member gives may be the PHP array it crosses into. The call makes it the object where it is written, as a call of
/// plain PHP does, so a typed local holds the object, each member runs on it and a key keeps its type. The result plain
/// PHP takes still crosses out as its PHP array.
#[test]
fn a_set_or_a_map_an_interface_member_gives_becomes_the_object() {
    let body = Lowered::with(
        &method_with(
            "bool run(Taggable owner)",
            "        Set<string> names = owner.names();\n        names.add(\"d\");\n        return owner.names().contains(\"b\") && owner.counts().has(\"a\") && Calc.total(owner.counts()) > 0 && names.contains(\"d\");\n",
        ),
        &[
            (
                "src/App/Tenant/Taggable.sharp",
                "namespace App.Tenant;\n\npublic interface Taggable\n{\n    Set<string> names();\n\n    Map<string, int> counts();\n}\n",
            ),
            (
                "src/Lib/Calc.php",
                "<?php namespace Lib;\nfinal class Calc { /** @param array<string, int> $counts */ public static function total(array $counts): int { return 0; } }",
            ),
        ],
    )
    .body();

    assert_eq!(body.matches("ZVAL \"Set<string>, Set<Any?>\"\n").count(), 2, "{body}");
    assert_eq!(body.matches("ZVAL \"Map<string, int>, Map<Any?, Any?>\"\n").count(), 2, "{body}");
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"\n").count(), 4, "{body}");
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\arrayOf\"\n").count(), 1, "{body}");
}

/// ```php
/// return \Sharp\Internal\get(\Sharp\Internal\returned($source->status(), $source, 'status', 'Map<string, string>', …), 'status');
/// ```
///
/// Spec section 22: a plain PHP class may override a PHP# class's method, and PHPUnit's or Mockery's test double of the
/// class overrides each one, a method that is not `virtual` included, so the `Map` a call gives may be the PHP array it
/// crosses into, as an interface member's may. The call reads its result through `\Sharp\Internal\returned`, which
/// makes such an array the object. A `static` method its class names, a `private` method, and a method of a `final`
/// class, has no override, so its call holds the object.
#[test]
fn a_map_a_class_method_gives_becomes_the_object_where_a_plain_override_may_give_it() {
    let source = (
        "src/App/Tenant/Source.sharp",
        "namespace App.Tenant;\n\npublic class Source\n{\n    public virtual Map<string, string> status() => [\"status\": \"active\"];\n\n    public Map<string, string> closed() => [\"status\": \"closed\"];\n\n    public static Map<string, string> shared() => [\"status\": \"shared\"];\n\n    public string? own() => this.kept().get(\"status\");\n\n    private Map<string, string> kept() => [\"status\": \"kept\"];\n}\n",
    );
    let fixed = (
        "src/App/Tenant/Fixed.sharp",
        "namespace App.Tenant;\n\npublic final class Fixed\n{\n    public Map<string, string> status() => [\"status\": \"fixed\"];\n}\n",
    );
    let crossed = |statements: &str| {
        let body = body_in("string? run(Source source, Fixed fixed)", statements, &[source, fixed]);

        body.contains("ZVAL \"Sharp\\\\Internal\\\\returned\"") || body.contains("ZVAL \"crossing#")
    };

    assert!(crossed("        return source.status().get(\"status\");\n"));
    assert!(crossed("        const status = source.status();\n        return status.get(\"status\");\n"));
    assert!(crossed("        Map<string, string> status = source.closed();\n        return status.get(\"status\");\n"));
    assert!(!crossed("        return Source.shared().get(\"status\");\n"));
    assert!(!crossed("        return fixed.status().get(\"status\");\n"));
    let own = Lowered::with(
        "namespace App.Tenant;\n\npublic final class Reader\n{\n    public string? run(Source source) => source.own();\n}\n",
        &[source],
    )
    .body();
    assert!(!own.contains("crossing#") && !own.contains("returned"), "{own}");
}

/// ```php
/// return \Sharp\Internal\returned($source->heldStatus(), $source, 'heldStatus', 'Map<string, string>', …);
/// ```
///
/// Spec section 22: `\Sharp\Internal\returned` looks the method up in the class's `function_table`, which keys a PHP#
/// class's method by its exact name, spec section 24, so the call names a camelCase method as declared, and the engine
/// gives the PHP# method's result as it is.
#[test]
fn a_camel_case_method_s_result_is_read_by_its_declared_name() {
    let source = (
        "src/App/Tenant/Source.sharp",
        "namespace App.Tenant;\n\npublic class Source\n{\n    public virtual Map<string, string> heldStatus() => [\"status\": \"active\"];\n}\n",
    );
    let body = body_in("Map<string, string> run(Source source)", "        return source.heldStatus();\n", &[source]);

    assert_eq!(
        body,
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "source"
                      ZVAL "heldStatus"
                      ARG_LIST
                    VAR
                      ZVAL "source"
                    ZVAL "heldStatus"
                    ZVAL "Map<string, string>, Map<Any?, Any?>"
                    ZVAL "App.Tenant.Source.heldStatus()"
        "#}
    );
}

/// ```php
/// class Bag implements \IteratorAggregate { public function getIterator(): \Traversable { return \Sharp\Internal\elements($this, false); } }
/// class Tally implements \IteratorAggregate { public function getIterator(): \Traversable { return \Sharp\Internal\elements($this, true); } }
/// ```
///
/// Spec section 19: an interface that extends `Equatable` has `==`, and `Equatable` is no type the running code checks,
/// so the interface's list of the interfaces it extends leaves it out and names the others.
#[test]
fn an_interface_that_extends_equatable_extends_its_other_interfaces_alone() {
    let files = lowered_each(
        &[
            ("src/App/Shown.sharp", "namespace App;\n\npublic interface Shown\n{\n}\n"),
            ("src/App/Failure.sharp", "namespace App;\n\npublic interface Failure : Shown, Equatable\n{\n}\n"),
        ],
        &[],
    );
    let (lowered, interface) = class_in(&files, "Failure");

    assert_eq!(lowered.render(lowered.child(interface, 1)), "NAME_LIST\n  ZVAL \"App\\\\Shown\"\n");
}

/// Spec section 12: a class whose header names `Iterable<T>` is PHP's `\IteratorAggregate`, whose `getIterator()` reads
/// its `elements()` through the engine, and `true` gives plain PHP each `[key, value]` tuple as its key and value.
#[test]
fn a_class_whose_header_names_iterable_is_an_iterator_aggregate_of_its_elements() {
    let files = lowered_each(
        &[
            (
                "src/App/Bag.sharp",
                "namespace App;\n\npublic class Bag : Iterable<string>\n{\n    public Iterable<string> elements() => [\"tea\"];\n}\n",
            ),
            (
                "src/App/Tally.sharp",
                "namespace App;\n\npublic class Tally : Iterable<[string, int]>\n{\n    public Iterable<[string, int]> elements() => [\"tea\": 3];\n}\n",
            ),
        ],
        &[],
    );

    for (name, pairs) in [("Bag", "false"), ("Tally", "true")] {
        let (lowered, class) = class_in(&files, name);
        let interfaces = lowered.render(lowered.child(class, 1));
        let iterator = lowered.render(lowered.method_named("getIterator"));

        assert_eq!(interfaces, "NAME_LIST\n  ZVAL \"IteratorAggregate\"\n");
        assert!(iterator.contains("ZVAL \"Sharp\\\\Internal\\\\elements\""), "{iterator}");
        assert!(iterator.contains(&format!("ZVAL {pairs}")), "{iterator}");
        assert!(iterator.contains("ZVAL \"Traversable\""), "{iterator}");
    }
}

/// ```php
/// return (($as#1 = $folder->records) instanceof Map<string, Any?> ? $as#1 : null) != null;
/// ```
///
/// Spec section 12: plain PHP's `?array` arrives as a `List<Any?>` or a `Map<int|string, Any?>`, or null, and keeps the
/// PHP array plain PHP gave, whose keys decide what `as` and `is` see, and one it declares `list<…>` arrives as a
/// `List`. A pattern's variable holds the value it tests as it arrives, so `as`, `is` and `match` test the value a
/// local holding it holds: plain PHP's own array, or the `List` it crosses into.
#[test]
fn a_pattern_tests_plain_php_s_array_as_it_arrives() {
    let folder = (
        "src/App/Tenant/Folder.php",
        "<?php namespace App\\Tenant; final class Folder { public ?array $records = null; /** @var list<array<string, ?string>>|null */ public ?array $listed = null; }",
    );
    let records =
        body_in("bool run(Folder folder)", "        return folder.records as Map<string, Any?> != null;\n", &[folder]);
    let held = body_in(
        "bool run(Folder folder)",
        "        return folder.records is Map<int|string, Any?> records && records.has(0);\n",
        &[folder],
    );
    let listed = body_in(
        "bool run(Folder folder)",
        "        return folder.listed as List<Map<string, string?>> != null;\n",
        &[folder],
    );

    assert!(
        records.contains(
            "ZVAL \"as#1\"\n            PROP\n              VAR\n                ZVAL \"folder\"\n              ZVAL \"records\""
        ),
        "{records}"
    );
    assert!(!records.contains("ZVAL \"from\""), "{records}");
    assert!(!held.contains("ZVAL \"from\""), "{held}");
    assert!(
        listed
            .contains("ZVAL \"as#1\"\n            CONDITIONAL\n              CALL\n                ZVAL \"is_array\""),
        "{listed}"
    );
    assert!(listed.contains("ZVAL \"string, string?\""), "{listed}");
}

/// ```php
/// $tags = \Sharp\Internal\returned($contact->relate('tags'), $contact, 'relate', 'App.Tenant.Relation', 'App.Tenant.Taggable.relate()');
/// ```
///
/// Spec section 22: a call of a plain PHP class's method that declares no return type, under a PHP# interface's member
/// the class implements, is a call of the member: the checker types it by the member, and the call checks the result
/// of the method that ran. A PHP# subclass's call on `this` is one too.
#[test]
fn a_call_of_a_plain_class_method_under_an_interface_member_checks_its_result() {
    let library = [
        (
            "src/App/Tenant/Taggable.sharp",
            "namespace App.Tenant;\n\npublic interface Taggable\n{\n    Relation relate(string name);\n}\n",
        ),
        (
            "src/App/Tenant/Relation.sharp",
            "namespace App.Tenant;\n\npublic class Relation\n{\n    public Relation() { }\n}\n",
        ),
        (
            "src/App/Tenant/Contact.php",
            "<?php namespace App\\Tenant; abstract class Model { public function relate($name) { return new Relation(); } } class Contact extends Model implements Taggable {}",
        ),
    ];
    let body = body_in("Relation run(Contact contact)", "        return contact.relate(\"tags\");\n", &library);
    let subclass = Lowered::with(
        "namespace App.Tenant;\n\npublic class Article : Contact\n{\n    public Article() { }\n\n    public Relation run() => this.relate(\"this\");\n}\n",
        &library,
    )
    .body();

    for body in [body, subclass] {
        assert!(body.contains("ZVAL \"Sharp\\\\Internal\\\\returned\""), "{body}");
        assert!(
            body.contains(
                "ZVAL \"relate\"\n        ZVAL \"App.Tenant.Relation\"\n        ZVAL \"App.Tenant.Taggable.relate()\"\n"
            ),
            "{body}"
        );
    }
}

/// ```php
/// $value = \Sharp\verify(Generic::readFrom($source, <int>), 'int', 'App.Tenant.Generic.readFrom()');
/// ```
///
/// Spec section 22: a check in a generic method's body, or in a generic class's static method's, reads the type
/// parameter as any type, `#0`, so the call that gives the type argument checks the result against it, as Java checks
/// an erased generic method's result where its caller gives the type. A call that gives a type parameter of the method
/// it is in leaves the check to the call of that method, and a call of a method whose result names no type parameter
/// the call gives checks nothing.
#[test]
fn a_call_of_a_generic_method_checks_its_result_against_the_type_it_gives() {
    let library = [
        ("src/App/Tenant/Source.sharp", "namespace App.Tenant;\n\npublic interface Source<T>\n{\n    T read();\n}\n"),
        (
            "src/App/Tenant/Generic.sharp",
            "namespace App.Tenant;\n\npublic static class Generic\n{\n    public static T readFrom<T>(Source<T> source) => source.read();\n\n    public static T again<T>(Source<T> source) => Generic.readFrom(source);\n\n    public static int plain(Source<int> source) => 1;\n}\n",
        ),
    ];
    let again = Lowered::with(library[1].1, &[library[0]]).body_of("again");
    let body = body_in(
        "int run(Source<int> source)",
        "        int value = Generic.readFrom(source);\n        int first = Repo<int>.first(source);\n        return Generic.plain(source);\n",
        &[
            library[0],
            library[1],
            (
                "src/App/Tenant/Repo.sharp",
                "namespace App.Tenant;\n\npublic class Repo<T>\n{\n    public Repo() { }\n\n    public static T first(Source<T> source) => source.read();\n}\n",
            ),
        ],
    );
    let repo = Lowered::with(
        "namespace App.Tenant;\n\npublic class Repo<T>\n{\n    public Repo() { }\n\n    public static T first(Source<T> source) => source.read();\n}\n",
        &[library[0]],
    )
    .body_of("first");

    assert!(body.contains("      ZVAL \"int\"\n      ZVAL \"App.Tenant.Generic.readFrom()\"\n"), "{body}");
    assert!(body.contains("      ZVAL \"int\"\n      ZVAL \"App.Tenant.Repo.first()\"\n"), "{body}");
    assert_eq!(body.matches("VERIFY_TYPE_ARGS").count(), 2, "{body}");
    assert!(!again.contains("VERIFY_TYPE_ARGS"), "{again}");
    assert_eq!(
        repo,
        indoc! {r##"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "source"
                      ZVAL "read"
                      ARG_LIST
                    VAR
                      ZVAL "source"
                    ZVAL "read"
                    ZVAL "#0"
                    ZVAL "App.Tenant.Source.read()"
        "##}
    );
}

/// ```php
/// $total = $maybe === null ? null : $maybe(2); return $totals();
/// ```
///
/// A `?.(…)` call of a function value checks its result as a plain call does, and a `Map` whose values are `float`s
/// is checked too.
#[test]
fn a_null_safe_call_and_a_map_of_floats_check_their_results() {
    assert_eq!(
        body_in(
            "Map<string, float> run(Function<float(int)>? maybe, Function<Map<string, float>()> totals)",
            "        const total = maybe?.(2);\n        return totals();\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "total"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "maybe"
                    ZVAL null
                  ZVAL null
                  VERIFY_TYPE_ARGS
                    CALL
                      VAR
                        ZVAL "maybe"
                      ARG_LIST
                        ZVAL 2
                    ZVAL "float?"
                    ZVAL "maybe()"
              RETURN
                VERIFY_TYPE_ARGS
                  CALL
                    VAR
                      ZVAL "totals"
                    ARG_LIST
                  ZVAL "Map<string, float>"
                  ZVAL "totals()"
        "#}
    );
}

/// ```php
/// $b = \Sharp\Internal\equals($kind, $other); $b = !\Sharp\Internal\equals($kind, $other);
/// return $b && \Sharp\Internal\contains($kinds, $kind);
/// ```
///
/// Spec section 25: `==` compares two class values by their whole type, type arguments included, as C# compares two
/// `Type`s, so `typeof(Box<Order>) == typeof(Box<Invoice>)` is false though both name `App\Box`. The engine's
/// `\Sharp\Internal\equals` compares them, `!=` is its `!`, and the engine's search compares each element as `==` does.
#[test]
fn equality_of_class_values_compares_their_whole_types() {
    assert_eq!(
        body_in(
            "bool run(Class<Order> kind, Class<Order> other, List<Class<Order>> kinds)",
            "        let b = kind == other;\n        b = kind != other;\n        return b && kinds.contains(kind);\n",
            &[("src/App/Tenant/Order.php", "<?php namespace App\\Tenant; final class Order {}")],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                CALL
                  ZVAL "Sharp\\Internal\\equals"
                  ARG_LIST
                    VAR
                      ZVAL "kind"
                    VAR
                      ZVAL "other"
              ASSIGN
                VAR
                  ZVAL "b"
                UNARY_OP [14]
                  CALL
                    ZVAL "Sharp\\Internal\\equals"
                    ARG_LIST
                      VAR
                        ZVAL "kind"
                      VAR
                        ZVAL "other"
              RETURN
                AND
                  VAR
                    ZVAL "b"
                  CALL
                    ZVAL "Sharp\\Internal\\contains"
                    ARG_LIST
                      VAR
                        ZVAL "kinds"
                      VAR
                        ZVAL "kind"
        "#}
    );
}

/// Spec section 19: two values of an interface that extends `Equatable` are equal when they are the same type and that
/// type's `==` holds, which only the running values tell, so `==` on them runs the engine's `\Sharp\Internal\equals`,
/// `!=` is its `!`, and two `List`s of them compare element by element through it, where PHP's `===` would tell two
/// equal structs apart.
#[test]
fn equality_of_an_interface_that_extends_equatable_compares_by_each_value_s_own_type() {
    assert_eq!(
        body_in(
            "bool run(Failure failure, Failure other, List<Failure> failures, List<Failure> others)",
            "        let b = failure == other;\n        b = failure != other;\n        return b && failures == others;\n",
            &[(
                "src/App/Tenant/Failure.sharp",
                "namespace App.Tenant;\n\npublic interface Failure : Equatable\n{\n}\n"
            )],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                CALL
                  ZVAL "Sharp\\Internal\\equals"
                  ARG_LIST
                    VAR
                      ZVAL "failure"
                    VAR
                      ZVAL "other"
              ASSIGN
                VAR
                  ZVAL "b"
                UNARY_OP [14]
                  CALL
                    ZVAL "Sharp\\Internal\\equals"
                    ARG_LIST
                      VAR
                        ZVAL "failure"
                      VAR
                        ZVAL "other"
              RETURN
                AND
                  VAR
                    ZVAL "b"
                  CALL
                    ARROW_FUNC "" @11-11
                      PARAM_LIST
                        PARAM
                          null
                          ZVAL "lhs#1"
                          null
                          null
                          null
                          null
                        PARAM
                          null
                          ZVAL "rhs#2"
                          null
                          null
                          null
                          null
                      null
                      AND
                        BINARY_OP [16]
                          CALL
                            ZVAL "count"
                            ARG_LIST
                              VAR
                                ZVAL "lhs#1"
                          CALL
                            ZVAL "count"
                            ARG_LIST
                              VAR
                                ZVAL "rhs#2"
                        CALL
                          ZVAL "array_all"
                          ARG_LIST
                            VAR
                              ZVAL "lhs#1"
                            ARROW_FUNC "" @11-11
                              PARAM_LIST
                                PARAM
                                  null
                                  ZVAL "element#3"
                                  null
                                  null
                                  null
                                  null
                                PARAM
                                  null
                                  ZVAL "key#4"
                                  null
                                  null
                                  null
                                  null
                              null
                              AND
                                CALL
                                  ZVAL "array_key_exists"
                                  ARG_LIST
                                    VAR
                                      ZVAL "key#4"
                                    VAR
                                      ZVAL "rhs#2"
                                CALL
                                  ZVAL "Sharp\\Internal\\equals"
                                  ARG_LIST
                                    VAR
                                      ZVAL "element#3"
                                    DIM
                                      VAR
                                        ZVAL "rhs#2"
                                      VAR
                                        ZVAL "key#4"
                              null
                              null
                      null
                      null
                    ARG_LIST
                      VAR
                        ZVAL "failures"
                      VAR
                        ZVAL "others"
        "#}
    );
}

/// Spec sections 11 and 19: two `List`s of a type parameter bounded by `Equatable` compare element by element, each
/// pair by the `==` of the type the value is, through `\Sharp\Internal\equals`, where PHP's `===` on the two arrays
/// would tell two equal structs apart.
#[test]
fn two_lists_of_an_equatable_type_parameter_compare_element_by_element() {
    let body =
        body_in("bool run<T : Equatable>(List<T> first, List<T> second)", "        return first == second;\n", &[]);

    assert!(body.contains("ZVAL \"array_all\"\n"), "{body}");
    assert!(body.contains("ZVAL \"Sharp\\\\Internal\\\\equals\"\n"), "{body}");
}

/// ```php
/// $b = (float) $count === $ratio; $b = $ratio !== (float) $count;
/// ```
///
/// Spec section 19: numbers compare by value, so `1 == 1.0` is true. A side that may hold an int is cast to float, and
/// the floats compare with `===`. `[5]` is `IS_DOUBLE`.
#[test]
fn equality_of_an_int_and_a_float_compares_them_as_floats() {
    assert_eq!(
        body_in(
            "int run(int count, float ratio)",
            "        let b = count == ratio;\n        b = ratio != count;\n        return b ? 1 : 0;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                BINARY_OP [16]
                  CAST [5]
                    VAR
                      ZVAL "count"
                  VAR
                    ZVAL "ratio"
              ASSIGN
                VAR
                  ZVAL "b"
                BINARY_OP [17]
                  VAR
                    ZVAL "ratio"
                  CAST [5]
                    VAR
                      ZVAL "count"
              RETURN
                CONDITIONAL
                  VAR
                    ZVAL "b"
                  ZVAL 1
                  ZVAL 0
        "#}
    );
}

/// A value pattern compares as `==` does, so an int subject matches the float `1.0` as a float.
#[test]
fn an_int_subject_matches_a_float_pattern_as_a_float() {
    assert_eq!(
        body_in(
            "int run(int count)",
            "        return match (count) {\n            == 1.0 => 1,\n            default => 2,\n        };\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                MATCH
                  ZVAL true
                  MATCH_ARM_LIST
                    MATCH_ARM
                      EXPR_LIST
                        BINARY_OP [16]
                          CAST [5]
                            VAR
                              ZVAL "count"
                          ZVAL 1.0
                      ZVAL 1
                    MATCH_ARM
                      null
                      ZVAL 2
        "#}
    );
}

/// ```php
/// $b = (($operand#1 = $count) === null) === (($operand#2 = $ratio) === null)
///     && ($operand#1 === null || (float) $operand#1 === $operand#2);
/// $b = !((($operand#1 = $count) === null) === (($operand#2 = 1.5) === null)
///     && ($operand#1 === null || (float) $operand#1 === $operand#2));
/// ```
///
/// A nullable side is lifted: null equals only null, and `(float) null` never compares. Each side runs once into a
/// hidden `$operand#N`, so `int? == float` with a null int is false and two nulls are equal.
#[test]
fn equality_of_a_nullable_int_and_a_float_compares_null_before_the_floats() {
    assert_eq!(
        body_in(
            "int run(int? count, float? ratio)",
            "        let b = count == ratio;\n        b = count != 1.5;\n        return b ? 1 : 0;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                AND
                  BINARY_OP [16]
                    BINARY_OP [16]
                      ASSIGN
                        VAR
                          ZVAL "operand#1"
                        VAR
                          ZVAL "count"
                      ZVAL null
                    BINARY_OP [16]
                      ASSIGN
                        VAR
                          ZVAL "operand#2"
                        VAR
                          ZVAL "ratio"
                      ZVAL null
                  OR
                    BINARY_OP [16]
                      VAR
                        ZVAL "operand#1"
                      ZVAL null
                    BINARY_OP [16]
                      CAST [5]
                        VAR
                          ZVAL "operand#1"
                      VAR
                        ZVAL "operand#2"
              ASSIGN
                VAR
                  ZVAL "b"
                UNARY_OP [14]
                  AND
                    BINARY_OP [16]
                      BINARY_OP [16]
                        ASSIGN
                          VAR
                            ZVAL "operand#1"
                          VAR
                            ZVAL "count"
                        ZVAL null
                      BINARY_OP [16]
                        ASSIGN
                          VAR
                            ZVAL "operand#2"
                          ZVAL 1.5
                        ZVAL null
                    OR
                      BINARY_OP [16]
                        VAR
                          ZVAL "operand#1"
                        ZVAL null
                      BINARY_OP [16]
                        CAST [5]
                          VAR
                            ZVAL "operand#1"
                        VAR
                          ZVAL "operand#2"
              RETURN
                CONDITIONAL
                  VAR
                    ZVAL "b"
                  ZVAL 1
                  ZVAL 0
        "#}
    );
}

/// ```php
/// return (($operand#1 = $a) === null) === (($operand#2 = ((($operand#3 = $b) === null) === (($operand#4 = $c) === null)
///     && ($operand#3 === null || (float) $operand#3 === $operand#4)) ? 1 : 2.5) === null)
///     && ($operand#1 === null || (float) $operand#1 === (float) $operand#2);
/// ```
///
/// An int/float `==` inside another one's operand takes its own `$operand#N`s, so it never overwrites the outer `a`.
#[test]
fn a_nested_nullable_int_and_float_equality_takes_its_own_hidden_variables() {
    assert_eq!(
        body_in("bool run(int? a, int? b, float c)", "        return a == (b == c ? 1 : 2.5);\n", &[]),
        indoc! {r#"
            STMT_LIST
              RETURN
                AND
                  BINARY_OP [16]
                    BINARY_OP [16]
                      ASSIGN
                        VAR
                          ZVAL "operand#1"
                        VAR
                          ZVAL "a"
                      ZVAL null
                    BINARY_OP [16]
                      ASSIGN
                        VAR
                          ZVAL "operand#2"
                        CONDITIONAL [1]
                          AND
                            BINARY_OP [16]
                              BINARY_OP [16]
                                ASSIGN
                                  VAR
                                    ZVAL "operand#3"
                                  VAR
                                    ZVAL "b"
                                ZVAL null
                              BINARY_OP [16]
                                ASSIGN
                                  VAR
                                    ZVAL "operand#4"
                                  VAR
                                    ZVAL "c"
                                ZVAL null
                            OR
                              BINARY_OP [16]
                                VAR
                                  ZVAL "operand#3"
                                ZVAL null
                              BINARY_OP [16]
                                CAST [5]
                                  VAR
                                    ZVAL "operand#3"
                                VAR
                                  ZVAL "operand#4"
                          ZVAL 1
                          ZVAL 2.5
                      ZVAL null
                  OR
                    BINARY_OP [16]
                      VAR
                        ZVAL "operand#1"
                      ZVAL null
                    BINARY_OP [16]
                      CAST [5]
                        VAR
                          ZVAL "operand#1"
                      CAST [5]
                        VAR
                          ZVAL "operand#2"
        "#}
    );
}

/// ```php
/// $b = \strcmp($text, "9") < 0; $b = \strcmp($text, $other) >= 0; $b = $total < 9;
/// ```
///
/// PHP's `<` compares two numeric strings as numbers, so `"10" < "9"` is false. PHP# orders two strings by their
/// bytes, which is the sign of `\strcmp`. Numbers keep PHP's `<`.
#[test]
fn string_ordering_is_strcmp_compared_with_zero() {
    assert_eq!(
        body_in(
            "int run(string text, string other, int total)",
            "        let b = text < \"9\";\n        b = text >= other;\n        b = total < 9;\n        return b ? 1 : 0;\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "b"
                BINARY_OP [20]
                  CALL
                    ZVAL "strcmp"
                    ARG_LIST
                      VAR
                        ZVAL "text"
                      ZVAL "9"
                  ZVAL 0
              ASSIGN
                VAR
                  ZVAL "b"
                GREATER_EQUAL
                  CALL
                    ZVAL "strcmp"
                    ARG_LIST
                      VAR
                        ZVAL "text"
                      VAR
                        ZVAL "other"
                  ZVAL 0
              ASSIGN
                VAR
                  ZVAL "b"
                BINARY_OP [20]
                  VAR
                    ZVAL "total"
                  ZVAL 9
              RETURN
                CONDITIONAL
                  VAR
                    ZVAL "b"
                  ZVAL 1
                  ZVAL 0
        "#}
    );
}

/// ```php
/// return $a && $a || !$a;
/// ```
///
/// `[14]` is `ZEND_BOOL_NOT`.
#[test]
fn logical_operators_are_and_or_and_bool_not() {
    assert_eq!(
        body_in("bool run(int extra)", "        let a = true;\n        return a && a || !a;\n", &[]),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                ZVAL true
              RETURN
                OR
                  AND
                    VAR
                      ZVAL "a"
                    VAR
                      ZVAL "a"
                  UNARY_OP [14]
                    VAR
                      ZVAL "a"
        "#}
    );
}

/// ```php
/// -$a; +$a; ++$a; --$a; $a++; $a--;
/// ```
#[test]
fn unary_operators_are_the_kinds_php_gives_them() {
    let tree = body(
        "        let a = 1;\n        -a;\n        +a;\n        ++a;\n        --a;\n        a++;\n        a--;\n        return a;\n",
    );
    let operators: Vec<&str> = tree.lines().filter(|line| line.starts_with("  ") && !line.starts_with("   ")).collect();

    assert_eq!(
        operators,
        ["  ASSIGN", "  UNARY_MINUS", "  UNARY_PLUS", "  PRE_INC", "  PRE_DEC", "  POST_INC", "  POST_DEC", "  RETURN"]
    );
}

/// ```php
/// $a -= 1; $a *= 2; $a = \intdiv($a, 3); $a **= 4;
/// ```
///
/// `[2]`, `[3]` and `[12]` are `ZEND_SUB`, `ZEND_MUL` and `ZEND_POW`. `/=` on an int assigns the `\intdiv` quotient.
#[test]
fn compound_assignments_are_assign_ops() {
    let tree = body(
        "        let a = 1;\n        a -= 1;\n        a *= 2;\n        a /= 3;\n        a **= 4;\n        return a;\n",
    );
    let operators: Vec<&str> = tree.lines().filter(|line| line.starts_with("  ") && !line.starts_with("   ")).collect();

    assert_eq!(
        operators,
        ["  ASSIGN", "  ASSIGN_OP [2]", "  ASSIGN_OP [3]", "  ASSIGN", "  ASSIGN_OP [12]", "  RETURN"]
    );
}

/// ```php
/// $b = $extra | $extra; $b = $extra & $extra; $b = $extra ^ $extra; $b = $extra << $extra; $b = $extra >> $extra;
/// $b = ~$extra;
/// ```
///
/// `[9]`, `[10]`, `[11]`, `[6]` and `[7]` are `ZEND_BW_OR`, `ZEND_BW_AND`, `ZEND_BW_XOR`, `ZEND_SL` and `ZEND_SR`, and
/// `[13]` is `ZEND_BW_NOT`, in php-src's `Zend/zend_vm_opcodes.h`. PHP throws `ArithmeticError` for a negative shift
/// count, and `<<` drops the bits it shifts out, as spec section 19 has them.
#[test]
fn bitwise_operators_are_the_binary_and_unary_ops_php_gives_them() {
    let tree = body(
        "        let b = extra | extra;\n        b = extra & extra;\n        b = extra ^ extra;\n        b = extra << extra;\n        b = extra >> extra;\n        b = ~extra;\n        return b;\n",
    );

    assert_eq!(
        assigned_values(&tree),
        ["BINARY_OP [9]", "BINARY_OP [10]", "BINARY_OP [11]", "BINARY_OP [6]", "BINARY_OP [7]", "UNARY_OP [13]"]
    );
}

/// ```php
/// $a |= 1; $a &= 2; $a ^= 4; $a <<= 1; $a >>= 1; $a %= 3;
/// ```
///
/// Each compound form applies the opcode of its operator: `[9]`, `[10]`, `[11]`, `[6]`, `[7]` and `[5]` are
/// `ZEND_BW_OR`, `ZEND_BW_AND`, `ZEND_BW_XOR`, `ZEND_SL`, `ZEND_SR` and `ZEND_MOD`.
#[test]
fn bitwise_and_modulo_compound_assignments_are_assign_ops() {
    let tree = body(
        "        let a = extra;\n        a |= 1;\n        a &= 2;\n        a ^= 4;\n        a <<= 1;\n        a >>= 1;\n        a %= 3;\n        return a;\n",
    );
    let operators: Vec<&str> = tree.lines().filter(|line| line.starts_with("  ") && !line.starts_with("   ")).collect();

    assert_eq!(
        operators,
        [
            "  ASSIGN",
            "  ASSIGN_OP [9]",
            "  ASSIGN_OP [10]",
            "  ASSIGN_OP [11]",
            "  ASSIGN_OP [6]",
            "  ASSIGN_OP [7]",
            "  ASSIGN_OP [5]",
            "  RETURN",
        ]
    );
}

/// ```php
/// return $extra ?? $this->total() ?? 0;
/// ```
///
/// `??` is right-associative, as php-src's grammar declares it.
#[test]
fn null_coalescing_is_coalesce() {
    assert_eq!(
        child_body(
            "int run(int? extra)",
            "        return extra ?? this.total() ?? 0;\n",
            "<?php namespace App\\Tenant; class Base { public function total(): ?int { return null; } }",
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                COALESCE
                  VAR
                    ZVAL "extra"
                  COALESCE
                    METHOD_CALL
                      VAR
                        ZVAL "this"
                      ZVAL "total"
                      ARG_LIST
                    ZVAL 0
        "#}
    );
}

/// ```php
/// $class = $event;
/// return $class + ${'@this'};
/// ```
///
/// A name written with `@`, spec section 2, runs as the PHP variable of its word, so `@event` is `$event`, as a plain PHP
/// parent names its parameter. `@this` keeps its `@`, a variable name PHP code never writes, since PHP forbids `$this`.
#[test]
fn a_name_written_with_at_runs_as_the_variable_of_its_word() {
    assert_eq!(
        body_in(
            "int run(int @event, int @this)",
            "        const @class = @event;\n        return @class + @this;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "class"
                VAR
                  ZVAL "event"
              RETURN
                BINARY_OP [1]
                  VAR
                    ZVAL "class"
                  VAR
                    ZVAL "@this"
        "#}
    );
}

/// ```php
/// ${'@_GET'} = ${'@GLOBALS'};
/// return $this->run(GLOBALS: ${'@_GET'});
/// ```
///
/// A local or a parameter named as one of PHP's superglobals runs as `@` before its name, which PHP code never writes,
/// so it never reads or replaces PHP's, and a named argument reaches it by that name.
#[test]
fn a_local_named_as_a_superglobal_runs_under_a_hidden_name() {
    assert_eq!(
        body_in(
            "int run(int GLOBALS)",
            "        const _GET = GLOBALS;\n        return this.run(GLOBALS: _GET);\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "@_GET"
                VAR
                  ZVAL "@GLOBALS"
              RETURN
                METHOD_CALL
                  VAR
                    ZVAL "this"
                  ZVAL "run"
                  ARG_LIST
                    NAMED_ARG
                      ZVAL "@GLOBALS"
                      VAR
                        ZVAL "@_GET"
        "#}
    );
}

/// ```php
/// $cents = (int)($extra * 1.5); return (string)(float)$cents;
/// ```
///
/// A cast's attr is the type it converts to, `IS_LONG`, `IS_DOUBLE` or `IS_STRING`, as php-src's grammar builds it.
#[test]
fn casts_between_numbers_are_casts_to_their_types() {
    assert_eq!(
        body_in(
            "string run(int extra)",
            "        const cents = (int)(extra * 1.5);\n        return (string)(float)cents;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "cents"
                CAST [4]
                  BINARY_OP [3]
                    VAR
                      ZVAL "extra"
                    ZVAL 1.5
              RETURN
                CAST [6]
                  CAST [5]
                    VAR
                      ZVAL "cents"
        "#}
    );
}

/// ```php
/// $extra = $given; $extra ??= 1; $this->count ??= $extra;
/// ```
#[test]
fn null_coalescing_assignment_is_assign_coalesce() {
    assert_eq!(
        child_body(
            "int run(int? given)",
            "        let extra = given;\n        extra ??= 1;\n        this.count ??= extra;\n        return extra;\n",
            "<?php namespace App\\Tenant; class Base { public ?int $count = null; }",
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              ASSIGN_COALESCE
                VAR
                  ZVAL "extra"
                ZVAL 1
              ASSIGN_COALESCE
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "count"
                VAR
                  ZVAL "extra"
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// return (${'nullsafe#1'} = $base?->total($extra)) === null ? null : ${'nullsafe#1'}->value->cents;
/// ```
///
/// Spec section 14.4: a null-safe link with a link after it tests its receiver around the whole rest of the chain, and
/// a null-safe link that ends its chain is PHP's `?->`.
#[test]
fn null_safe_calls_and_reads_are_nullsafe_kinds() {
    assert_eq!(
        child_body(
            "int? run(Base? base, int extra)",
            "        return base?.total(extra)?.value.cents;\n",
            "<?php namespace App\\Tenant; final class Money { public int $cents = 0; } final class Total { public Money $value; } class Base { public function total(int $a): ?Total { return null; } }",
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL [1]
                  BINARY_OP [16]
                    ASSIGN
                      VAR
                        ZVAL "nullsafe#1"
                      NULLSAFE_METHOD_CALL
                        VAR
                          ZVAL "base"
                        ZVAL "total"
                        ARG_LIST
                          VAR
                            ZVAL "extra"
                    ZVAL null
                  ZVAL null
                  PROP
                    PROP
                      VAR
                        ZVAL "nullsafe#1"
                      ZVAL "value"
                    ZVAL "cents"
        "#}
    );
}

/// ```php
/// return \is_int(${'match#1'} = $sizes[0]) && \is_int(${'match#1'} = $counts['a'] ?? null);
/// ```
///
/// Spec section 12: a `List` index a pattern tests is a bare read, which throws on a missing index, and a `Map` index
/// reads a missing key as null, as `??` does.
#[test]
fn a_tested_list_index_is_read_bare_and_a_tested_map_key_quietly() {
    assert_eq!(
        body_in(
            "bool run(List<int?> sizes, Map<string, int> counts)",
            "        return sizes[0] is int && counts[\"a\"] is int;\n",
            &[]
        )
        .lines()
        .skip_while(|line| line.trim() != "RETURN")
        .map(str::trim_start)
        .collect::<Vec<_>>(),
        [
            "RETURN",
            "AND",
            "CALL",
            "ZVAL \"is_int\"",
            "ARG_LIST",
            "ASSIGN",
            "VAR",
            "ZVAL \"match#1\"",
            "DIM",
            "VAR",
            "ZVAL \"sizes\"",
            "ZVAL 0",
            "CALL",
            "ZVAL \"is_int\"",
            "ARG_LIST",
            "ASSIGN",
            "VAR",
            "ZVAL \"match#1\"",
            "COALESCE",
            "DIM",
            "VAR",
            "ZVAL \"counts\"",
            "ZVAL \"a\"",
            "ZVAL null",
        ]
    );
}

/// ```php
/// return $extra[0]?->value ?? $extra[1]?->total() ?? ($named['a'] ?? null)?->value;
/// ```
///
/// `?.` reads a missing key of the `Map` index directly before it as null, as `??` does (spec section 12), so that
/// index is the left side of a `COALESCE`. A `List` index is the bare index itself, which throws on a missing index.
#[test]
fn null_safe_access_reads_a_missing_map_key_as_null_and_a_list_index_bare() {
    assert_eq!(
        body_in(
            "int? run(List<Calc?> extra, Map<string, Calc?> named)",
            "        return extra[0]?.value ?? (extra[1])?.total() ?? named[\"a\"]?.value;\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { public int $value = 0; public function total(): int { return 0; } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "named"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "named"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "named"
                                  VAR
                                    ZVAL "named"
                    ZVAL "string, Lib.Calc?"
                  VAR
                    ZVAL "named"
              RETURN
                COALESCE
                  NULLSAFE_PROP
                    DIM
                      VAR
                        ZVAL "extra"
                      ZVAL 0
                    ZVAL "value"
                  COALESCE
                    NULLSAFE_METHOD_CALL
                      DIM
                        VAR
                          ZVAL "extra"
                        ZVAL 1
                      ZVAL "total"
                      ARG_LIST
                    NULLSAFE_PROP
                      COALESCE
                        DIM
                          VAR
                            ZVAL "named"
                          ZVAL "a"
                        ZVAL null
                      ZVAL "value"
        "#}
    );
}

/// ```php
/// {
///     $inner = \Vendor\Pdf\DEFAULT_DPI;
///     $own = LIMIT;
/// }
/// ```
///
/// `Pdf.DEFAULT_DPI` names the library's constant by its full name, `ZEND_NAME_FQ`, which is 0, spec section 23. A
/// bare name is the code's own constant, and `[1]` on its name is `ZEND_NAME_NOT_FQ`: the engine looks it up in the
/// file's namespace.
#[test]
fn a_block_is_a_statement_list_and_a_constant_is_looked_up_by_the_name_it_is_read_by() {
    let limit = ("src/App/Tenant/constants.php", "<?php\n\nnamespace App\\Tenant;\n\nconst LIMIT = 3;\n");
    let pdf = ("src/Vendor/Pdf/constants.php", "<?php namespace Vendor\\Pdf; const DEFAULT_DPI = 300;");

    assert_eq!(
        Lowered::with(
            "namespace App.Tenant;\n\nimport Vendor.Pdf;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        {\n            let inner = Pdf.DEFAULT_DPI;\n            let own = LIMIT;\n        }\n        return 1;\n    }\n}\n",
            &[limit, pdf]
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  VAR
                    ZVAL "inner"
                  CONST
                    ZVAL "Vendor\\Pdf\\DEFAULT_DPI"
                ASSIGN
                  VAR
                    ZVAL "own"
                  CONST
                    ZVAL [1] "LIMIT"
              RETURN
                ZVAL 1
        "#}
    );
}

/// ```php
/// $extra = $given;
/// while ($extra > 0) {
///     $extra -= 1;
/// }
/// do {
///     $extra += 1;
/// } while ($extra < 3);
/// ```
///
/// `WHILE` takes its condition first, and `DO_WHILE` its body first.
#[test]
fn while_and_do_while_are_their_php_kinds() {
    assert_eq!(
        body_in(
            "int run(int given)",
            "        let extra = given;\n        while (extra > 0) {\n            extra -= 1;\n        }\n        do {\n            extra += 1;\n        } while (extra < 3);\n        return extra;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              WHILE
                GREATER
                  VAR
                    ZVAL "extra"
                  ZVAL 0
                STMT_LIST
                  ASSIGN_OP [2]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
              DO_WHILE
                STMT_LIST
                  ASSIGN_OP [1]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
                BINARY_OP [20]
                  VAR
                    ZVAL "extra"
                  ZVAL 3
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// while ($again) {
///     continue;
/// }
/// while (true) {
///     break;
/// }
/// ```
///
/// A `break` or `continue` without a level has a null depth.
#[test]
fn break_and_continue_have_a_null_depth() {
    assert_eq!(
        body_in(
            "int run(bool again)",
            "        while (again) {\n            continue;\n        }\n        while (true) {\n            break;\n        }\n        return 1;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              WHILE
                VAR
                  ZVAL "again"
                STMT_LIST
                  CONTINUE
                    null
              WHILE
                ZVAL true
                STMT_LIST
                  BREAK
                    null
              RETURN
                ZVAL 1
        "#}
    );
}

/// ```php
/// $extra = $given;
/// foreach ([1, 2] as $order) {
///     while ($extra > 0) {
///         if ($extra == 1) { continue 2; }
///         if ($extra == 2) { break 2; }
///         if ($extra == 3) { break; }
///         $extra -= 1;
///     }
/// }
/// ```
///
/// Spec section 17: a `break` or `continue` that names a loop leaves as many PHP loops as hold it inside that loop,
/// and that loop, as PHP's level, so naming the innermost loop is a null depth. The name itself lowers to nothing.
#[test]
fn a_named_break_or_continue_has_the_depth_of_the_loop_it_names() {
    assert_eq!(
        body_in(
            "int run(int given)",
            "        let extra = given;\n        orders: for (const order of [1, 2]) {\n            rows: while (extra > 0) {\n                if (extra == 1) { continue orders; }\n                if (extra == 2) { break orders; }\n                if (extra == 3) { break rows; }\n                extra -= 1;\n            }\n        }\n        return extra;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              FOREACH
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL 1
                    null
                  ARRAY_ELEM
                    ZVAL 2
                    null
                VAR
                  ZVAL "order"
                null
                STMT_LIST
                  WHILE
                    GREATER
                      VAR
                        ZVAL "extra"
                      ZVAL 0
                    STMT_LIST
                      IF
                        IF_ELEM
                          BINARY_OP [16]
                            VAR
                              ZVAL "extra"
                            ZVAL 1
                          STMT_LIST
                            CONTINUE
                              ZVAL 2
                      IF
                        IF_ELEM
                          BINARY_OP [16]
                            VAR
                              ZVAL "extra"
                            ZVAL 2
                          STMT_LIST
                            BREAK
                              ZVAL 2
                      IF
                        IF_ELEM
                          BINARY_OP [16]
                            VAR
                              ZVAL "extra"
                            ZVAL 3
                          STMT_LIST
                            BREAK
                              null
                      ASSIGN_OP [2]
                        VAR
                          ZVAL "extra"
                        ZVAL 1
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// $extra = $given;
/// for ($step = 0; $step < $extra; $step++, $extra--) {
/// }
/// for (;;) {
///     break;
/// }
/// ```
///
/// Each part of the header is an `EXPR_LIST`, or null when it is empty. A `let` counter is the assignment of its
/// value.
#[test]
fn for_loops_are_for_nodes_with_an_expression_list_per_part() {
    assert_eq!(
        body_in(
            "int run(int given)",
            "        let extra = given;\n        for (let step = 0; step < extra; step++, extra--) {\n        }\n        for (;;) {\n            break;\n        }\n        return extra;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              FOR
                EXPR_LIST
                  ASSIGN
                    VAR
                      ZVAL "step"
                    ZVAL 0
                EXPR_LIST
                  BINARY_OP [20]
                    VAR
                      ZVAL "step"
                    VAR
                      ZVAL "extra"
                EXPR_LIST
                  POST_INC
                    VAR
                      ZVAL "step"
                  POST_DEC
                    VAR
                      ZVAL "extra"
                STMT_LIST
              FOR
                null
                null
                null
                STMT_LIST
                  BREAK
                    null
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// $extra = $given;
/// foreach (\Sharp\verify(\Lib\Calc::make(2), 'List<int>|Map<int|string, int>', …) as $key#1 => $value#2) {
///     $entry = [$key#1, $value#2];
///     $extra += $entry[1];
/// }
/// foreach (\Sharp\verify(\Lib\Calc::make(3), …) as $key => $value) {
/// }
/// ```
///
/// `FOREACH` takes the collection, the value variable, the key variable or null, and the body. The `List` or `Map` a
/// plain PHP docblock claims is checked entry by entry first, and one loop variable over it is each entry.
#[test]
fn for_of_loops_are_foreach_nodes_with_the_value_before_the_key() {
    assert_eq!(
        body_in(
            "int run(int given)",
            "        let extra = given;\n        for (const entry of Calc.make(2)) {\n            extra += entry[1];\n        }\n        for (let [key, value] of Calc.make(3)) {\n        }\n        return extra;\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { /** @return array<int|string, int> */ public static function make(int $n): array { return [$n => $n]; } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              FOREACH
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "make"
                    ARG_LIST
                      ZVAL 2
                  ZVAL "List<int>|Map<int|string, int>"
                  ZVAL "Lib\\Calc::make()"
                VAR
                  ZVAL "value#2"
                VAR
                  ZVAL "key#1"
                STMT_LIST
                  ASSIGN
                    VAR
                      ZVAL "entry"
                    ARRAY [3]
                      ARRAY_ELEM
                        VAR
                          ZVAL "key#1"
                        null
                      ARRAY_ELEM
                        VAR
                          ZVAL "value#2"
                        null
                  STMT_LIST
                    ASSIGN_OP [1]
                      VAR
                        ZVAL "extra"
                      DIM
                        VAR
                          ZVAL "entry"
                        ZVAL 1
              FOREACH
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "make"
                    ARG_LIST
                      ZVAL 3
                  ZVAL "List<int>|Map<int|string, int>"
                  ZVAL "Lib\\Calc::make()"
                VAR
                  ZVAL "value"
                VAR
                  ZVAL "key"
                STMT_LIST
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// return \Sharp\Internal\containsKey(\Sharp\Internal\returned(\Lib\Calc::prices(), null, '', 'Map<string, int>', …), $key)
///     && (($nullsafe#1 = \Sharp\Internal\returned(\Lib\Calc::maybe(), …)) === null ? null
///         : \Sharp\Internal\containsKey(\is_array($crossing#2 = $nullsafe#1) ? … : $crossing#2, $key)) == true;
/// ```
///
/// Spec section 12: a plain PHP array a `Map` member reads becomes the `\Sharp\Map` first, as it does where a typed
/// local holds it, null-safe or not, so the member runs on the `Map` and a key keeps its type. The project's
/// `array<string, int>` is checked as a `Map<string, int>`, and its `Map` takes those type arguments. The call runs
/// once: the hidden local a null-safe link holds it in takes the result as the call reads it.
#[test]
fn a_plain_php_array_becomes_the_map_a_map_method_reads() {
    assert_eq!(
        body_in(
            "bool run(string key)",
            "        return Calc.prices().has(key) && Calc.maybe()?.has(key) == true;\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib;\nfinal class Calc { /** @return array<string, int> */ public static function prices(): array { return []; } /** @return array<string, int>|null */ public static function maybe(): ?array { return null; } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                AND
                  CALL
                    ZVAL "Sharp\\Internal\\containsKey"
                    ARG_LIST
                      CALL
                        ZVAL "Sharp\\Internal\\returned"
                        ARG_LIST
                          STATIC_CALL
                            ZVAL "Lib\\Calc"
                            ZVAL "prices"
                            ARG_LIST
                          ZVAL null
                          ZVAL ""
                          ZVAL "Map<string, int>"
                          ZVAL "Lib\\Calc::prices()"
                      VAR
                        ZVAL "key"
                  BINARY_OP [16]
                    CONDITIONAL [1]
                      BINARY_OP [16]
                        ASSIGN
                          VAR
                            ZVAL "nullsafe#1"
                          CALL
                            ZVAL "Sharp\\Internal\\returned"
                            ARG_LIST
                              STATIC_CALL
                                ZVAL "Lib\\Calc"
                                ZVAL "maybe"
                                ARG_LIST
                              ZVAL null
                              ZVAL ""
                              ZVAL "Map<string, int>?"
                              ZVAL "Lib\\Calc::maybe()"
                        ZVAL null
                      ZVAL null
                      CALL
                        ZVAL "Sharp\\Internal\\containsKey"
                        ARG_LIST
                          CONDITIONAL
                            CALL
                              ZVAL "is_array"
                              ARG_LIST
                                ASSIGN
                                  VAR
                                    ZVAL "crossing#2"
                                  VAR
                                    ZVAL "nullsafe#1"
                            SHARP_TYPE_ARGS
                              NEW
                                ZVAL "Sharp\\Map"
                                ARG_LIST
                                  CALL
                                    ZVAL "array_merge"
                                    ARG_LIST
                                      ARRAY [3]
                                      UNPACK
                                        CALL
                                          ZVAL "array_map"
                                          ARG_LIST
                                            ARROW_FUNC "" @9-9
                                              PARAM_LIST
                                                PARAM
                                                  null
                                                  ZVAL "key#3"
                                                  null
                                                  null
                                                  null
                                                  null
                                                PARAM
                                                  null
                                                  ZVAL "value#4"
                                                  null
                                                  null
                                                  null
                                                  null
                                              null
                                              ARRAY [3]
                                                ARRAY_ELEM
                                                  CAST [6]
                                                    VAR
                                                      ZVAL "key#3"
                                                  null
                                                ARRAY_ELEM
                                                  VAR
                                                    ZVAL "value#4"
                                                  null
                                              null
                                              null
                                            CALL
                                              ZVAL "array_keys"
                                              ARG_LIST
                                                VAR
                                                  ZVAL "crossing#2"
                                            VAR
                                              ZVAL "crossing#2"
                              ZVAL "string, int"
                            VAR
                              ZVAL "crossing#2"
                          VAR
                            ZVAL "key"
                    ZVAL true
        "#}
    );
}

/// ```php
/// foreach (\Sharp\Internal\returned(\Lib\Calc::prices(), null, '', 'Map<string, int>', 'Lib\Calc::prices()')
///     as $sku => $count) {}
/// foreach (\Sharp\verify(\Lib\Calc::counts(), 'List<int>|Map<int|string, int>', …) as $id => $count) {}
/// ```
///
/// Spec section 12: PHP holds an all-digit `string` key as an `int`, so a loop over a plain PHP array keyed by `string`
/// runs over the `\Sharp\Map` that takes each key back as its `string`. One keyed by `array-key`, which arrives as
/// `int|string`, is a `List` or a `Map<int|string, …>` that keeps the PHP array and its keys, and is checked as the
/// project's collection is.
#[test]
fn a_loop_over_a_plain_php_array_keyed_by_string_takes_its_keys_back() {
    assert_eq!(
        body_in(
            "void run()",
            "        for (const [sku, count] of Calc.prices()) {\n        }\n        for (const [id, count] of Calc.counts()) {\n        }\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib;\nfinal class Calc { /** @return array<string, int> */ public static function prices(): array { return []; } /** @return array<array-key, int> */ public static function counts(): array { return []; } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              FOREACH
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    STATIC_CALL
                      ZVAL "Lib\\Calc"
                      ZVAL "prices"
                      ARG_LIST
                    ZVAL null
                    ZVAL ""
                    ZVAL "Map<string, int>"
                    ZVAL "Lib\\Calc::prices()"
                VAR
                  ZVAL "count"
                VAR
                  ZVAL "sku"
                STMT_LIST
              FOREACH
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "counts"
                    ARG_LIST
                  ZVAL "List<int>|Map<int|string, int>"
                  ZVAL "Lib\\Calc::counts()"
                VAR
                  ZVAL "count"
                VAR
                  ZVAL "id"
                STMT_LIST
        "#}
    );
}

/// ```php
/// $names = \VERIFY_TYPE_ARGS(\Lib\Calc::lazy(), 'Iterable<string>', 'Lib\Calc::lazy()');
/// return Report::tally(\VERIFY_TYPE_ARGS(\Lib\Calc::lazy(), …)) + \Lib\Calc::lazy()->count();
/// ```
///
/// Spec section 12: a lazy plain PHP source is checked element by element as it is read. A call that gives an object
/// of a plain PHP class that is a `Traversable`, as a generator or Laravel's `LazyCollection`, is checked in a
/// `VERIFY_TYPE_ARGS` of the place's type where an `Iterable<T>` holds it, a local or a PHP# parameter, which puts a
/// checking `Sequence` in its place. The engine checks the arguments of a call from plain PHP only, so a call from
/// PHP# checks the one it passes. Until then the value keeps its own class, so a call of its own `count` takes no check.
#[test]
fn a_lazy_plain_php_source_is_checked_where_an_iterable_holds_it() {
    assert_eq!(
        body_in(
            "int run()",
            "        Iterable<string> names = Calc.lazy();\n        return Report.tally(Calc.lazy()) + Calc.lazy().count();\n    }\n\n    private static int tally(Iterable<string> names)\n    {\n        return 0;\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib;\n/**\n * @template TKey of array-key\n * @template TValue\n * @implements \\IteratorAggregate<TKey, TValue>\n */\nfinal class Lazy implements \\IteratorAggregate { public function getIterator(): \\Generator { yield 'a'; } public function count(): int { return 1; } }\nfinal class Calc { /** @return Lazy<int, string> */ public static function lazy(): Lazy { return new Lazy(); } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "names"
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "lazy"
                    ARG_LIST
                  ZVAL "Iterable<string>"
                  ZVAL "Lib\\Calc::lazy()"
              RETURN
                BINARY_OP [1]
                  STATIC_CALL
                    ZVAL "App\\Tenant\\Report"
                    ZVAL "tally"
                    ARG_LIST
                      VERIFY_TYPE_ARGS
                        STATIC_CALL
                          ZVAL "Lib\\Calc"
                          ZVAL "lazy"
                          ARG_LIST
                        ZVAL "Iterable<string>"
                        ZVAL "Lib\\Calc::lazy()"
                  METHOD_CALL
                    STATIC_CALL
                      ZVAL "Lib\\Calc"
                      ZVAL "lazy"
                      ARG_LIST
                    ZVAL "count"
                    ARG_LIST
        "#}
    );
}

/// ```php
/// $columns = \Sharp\Internal\returned(\Lib\Calc::from(new Box()), null, '', 'Map<int|string, Any?>', 'Lib\Calc::from()');
/// ```
///
/// Spec section 12: plain PHP's `array-key` is PHP#'s `int|string`. A plain PHP generic whose key type no argument
/// fixes, as an object passed where an `array<TKey, TValue>` or an object is taken leaves it, takes the key type's
/// default `array-key` as its type argument, which the call carries as `int|string`, and its result enters the `Map`
/// the local declares.
#[test]
fn a_plain_php_array_key_enters_php_sharp_as_int_or_string() {
    assert_eq!(
        body_in(
            "void run()",
            "        Map<int|string, Any?> columns = Calc.from(new Box());\n",
            &[
                (
                    "src/Lib/Calc.php",
                    "<?php namespace Lib;\nfinal class Calc {\n/**\n * @template TKey of array-key = array-key\n * @template TValue = mixed\n * @param array<TKey, TValue>|\\WeakMap<object, TValue>|\\Traversable<TKey, TValue>|object $items\n * @return ($items is \\WeakMap ? list<TValue> : array<TKey, TValue>)\n */\npublic static function from($items) { return (array) $items; } }",
                ),
                ("src/App/Tenant/Box.sharp", "namespace App.Tenant;\n\nclass Box\n{\n}\n"),
            ]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "columns"
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    STATIC_CALL
                      ZVAL "Lib\\Calc"
                      ZVAL "from"
                      ARG_LIST
                        NEW
                          ZVAL "App\\Tenant\\Box"
                          ARG_LIST
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "int|string, Any?"
                    ZVAL null
                    ZVAL ""
                    ZVAL "Map<int|string, Any?>"
                    ZVAL "Lib\\Calc::from()"
        "#}
    );
}

/// A call carries the type arguments of a plain PHP method a project's class declares, which a PHP# override may run,
/// so one PHP# can't write, as the `scalar` a template's default gives, is refused before lowering, as a PHP# method's
/// is.
#[test]
fn a_plain_php_type_argument_php_sharp_can_t_write_is_refused_before_lowering() {
    let lowered = Lowered::with(
        &method_with("void run()", "        List<Any?> values = Calc.from(new Box());\n"),
        &[
            (
                "src/Lib/Calc.php",
                "<?php namespace Lib;\nfinal class Calc {\n/**\n * @template TValue of scalar = scalar\n * @param list<TValue>|object $items\n * @return list<TValue>\n */\npublic static function from($items) { return []; } }",
            ),
            ("src/App/Tenant/Box.sharp", "namespace App.Tenant;\n\nclass Box\n{\n}\n"),
        ],
    );

    assert_eq!(
        lowered.diagnostics(),
        [
            "9:29 compile error: The type argument `TValue` of the call to `Calc.from` would be `scalar`, which PHP# can't write."
        ]
    );
}

/// ```php
/// $pair = [1, 'a']; [$count, $label] = $pair;
/// ```
///
/// Spec section 30: a tuple is a PHP list while the code runs, so a tuple literal is a list literal, and unpacking one
/// is PHP's list assignment, an `ASSIGN` of an `ARRAY` of `ARRAY_ELEM`s, as php-src's grammar builds `[$a, $b] = $c`.
#[test]
fn an_unpacked_tuple_is_a_list_assignment() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public void run()\n    {\n        [int, string] pair = [1, \"a\"];\n        const [count, label] = pair;\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "pair"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL 1
                    null
                  ARRAY_ELEM
                    ZVAL "a"
                    null
              ASSIGN
                ARRAY [3]
                  ARRAY_ELEM
                    VAR
                      ZVAL "count"
                    null
                  ARRAY_ELEM
                    VAR
                      ZVAL "label"
                    null
                VAR
                  ZVAL "pair"
        "#}
    );
}

/// ```php
/// foreach ($plans as $key#1 => $value#2) { $entry = [$key#1, $value#2]; }
/// foreach ($rows as [$name, $count]) { }
/// foreach ($plans as $name => $plan) { }
/// ```
///
/// Spec sections 17 and 30: a loop variable is each element, and a `Map`'s element is its entry, so one variable over a
/// `Map` is the tuple of each key and value, which a `Sharp\Map` and a PHP array both give a `foreach` of both. `[a, b]`
/// unpacks each two-element tuple of any other collection, as PHP's `foreach ($rows as [$a, $b])` does, and reads a
/// `Map`'s key and value.
#[test]
fn a_loop_over_a_map_reads_each_entry_and_a_loop_unpacks_each_tuple() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public void run(Map<string, int> plans, List<[string, int]> rows)\n    {\n        for (const entry of plans) {\n        }\n        for (const [name, count] of rows) {\n        }\n        for (const [name, plan] of plans) {\n        }\n    }\n}\n",
    );

    // The class's generated `parse` loops over the fields after them.
    let loops: Vec<String> = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_FOREACH)
        .map(|(index, _)| lowered.render(index as u32))
        .take(3)
        .collect();

    assert_eq!(
        loops,
        [
            indoc! {r#"
                FOREACH
                  VAR
                    ZVAL "plans"
                  VAR
                    ZVAL "value#2"
                  VAR
                    ZVAL "key#1"
                  STMT_LIST
                    ASSIGN
                      VAR
                        ZVAL "entry"
                      ARRAY [3]
                        ARRAY_ELEM
                          VAR
                            ZVAL "key#1"
                          null
                        ARRAY_ELEM
                          VAR
                            ZVAL "value#2"
                          null
                    STMT_LIST
            "#},
            indoc! {r#"
                FOREACH
                  VAR
                    ZVAL "rows"
                  ARRAY [3]
                    ARRAY_ELEM
                      VAR
                        ZVAL "name"
                      null
                    ARRAY_ELEM
                      VAR
                        ZVAL "count"
                      null
                  null
                  STMT_LIST
            "#},
            indoc! {r#"
                FOREACH
                  VAR
                    ZVAL "plans"
                  VAR
                    ZVAL "plan"
                  VAR
                    ZVAL "name"
                  STMT_LIST
            "#},
        ]
    );
}

/// ```php
/// return 1;
/// yield from \Sharp\Internal\Sequence::from($plans);
/// return $plans;
/// $kept = $plans;
/// foreach (($entries#1 = $entries) instanceof \Sharp\Map ? \Sharp\Internal\Sequence::from($entries#1) : $entries#1 as [$key, $count]) { }
/// ```
///
/// Spec section 12: a `Map<TKey, TValue>` is an `Iterable<[TKey, TValue]>` of its entries, so a reader of an `Iterable`
/// reads a `Map` as its entries: `yield ...` of a `Map`, and a loop over an `Iterable` that holds one when it runs. A
/// `Map` that lands in an `Iterable` place, a parameter, a return or a local, stays the `Map`, so `is Map` holds there.
#[test]
fn a_map_that_lands_in_an_iterable_stays_the_map_and_its_readers_read_its_entries() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public int count(Iterable<[string, int]> entries) { return 1; }\n\n    public Iterable<[string, int]> all(Map<string, int> plans) { yield ...plans; }\n\n    public Iterable<[string, int]> some(Map<string, int> plans) { return plans; }\n\n    public void run(Map<string, int> plans)\n    {\n        Iterable<[string, int]> kept = plans;\n    }\n\n    public void each(Iterable<[string, int]> entries)\n    {\n        for (const [key, count] of entries) { }\n    }\n\n    public void any(Iterable<Any?> values)\n    {\n        for (const value of values) { }\n    }\n}\n",
    );

    assert_eq!(lowered.body_of("count"), "STMT_LIST\n  RETURN\n    ZVAL 1\n");
    let entries = concat!(
        "    STATIC_CALL\n",
        "      ZVAL \"Sharp\\\\Internal\\\\Sequence\"\n",
        "      ZVAL \"from\"\n",
        "      ARG_LIST\n",
        "        VAR\n",
        "          ZVAL \"plans\"\n",
    );
    let all = lowered.body_of("all");
    assert!(all.contains(&format!("  FOREACH\n{entries}")), "all:\n{all}");
    for (method, statement) in [("some", "  RETURN\n"), ("run", "  ASSIGN\n    VAR\n      ZVAL \"kept\"\n")] {
        let body = lowered.body_of(method);

        assert!(body.contains(&format!("{statement}    VAR\n      ZVAL \"plans\"\n")), "{method}:\n{body}");
        assert!(!body.contains("Sequence"), "{method}:\n{body}");
    }
    for method in ["each", "any"] {
        let body = lowered.body_of(method);

        assert!(
            body.starts_with("STMT_LIST\n  FOREACH\n    CONDITIONAL\n      INSTANCEOF\n        ASSIGN\n"),
            "{method}:\n{body}"
        );
        assert!(body.contains("ZVAL \"Sharp\\\\Map\""), "{method}:\n{body}");
    }
}

/// ```php
/// return $summary[1] . $pair[0];
/// ```
///
/// Spec section 30: a named element of a tuple, which runs as a PHP list, is the index read of its position, and an
/// index read of a tuple is one already.
#[test]
fn a_named_tuple_element_is_an_index_read_of_its_position() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string run([int total, string label] summary, [string, int] pair)\n    {\n        return summary.label + pair[0];\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  DIM
                    VAR
                      ZVAL "summary"
                    ZVAL 1
                  DIM
                    VAR
                      ZVAL "pair"
                    ZVAL 0
        "#}
    );
}

/// ```php
/// foreach ($pending as $element#1) { yield $element#1; } yield $latest; yield fn(int $x) => $x; return;
/// ```
///
/// `yield value;` is a `YIELD` of its value and a null key, alone as a statement, as php-src's grammar builds
/// `yield $value;`. `yield ...other;` is a loop that yields each element of `other`, so each takes the generator's
/// next automatic key, where PHP's `yield from` would give the keys of `other`. `yield (int x) => x;` yields a lambda,
/// because `=>` is the lambda arrow in PHP#.
#[test]
fn yield_is_a_yield_statement_and_yield_spread_is_a_loop_that_yields_each_element() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass OrderImport\n{\n    public Iterable<Any> run(List<int> pending, int latest)\n    {\n        yield ...pending;\n        yield latest;\n        yield (int x) => x;\n        return;\n    }\n}\n",
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              FOREACH
                VAR
                  ZVAL "pending"
                VAR
                  ZVAL "element#1"
                null
                STMT_LIST
                  YIELD
                    VAR
                      ZVAL "element#1"
                    null
              YIELD
                VAR
                  ZVAL "latest"
                null
              YIELD
                ARROW_FUNC "" @9-9
                  PARAM_LIST
                    PARAM
                      ZVAL [1] "int"
                      ZVAL "x"
                      null
                      null
                      null
                      null
                  null
                  VAR
                    ZVAL "x"
                  SHARP_TYPE_ARGS
                    null
                    ZVAL "Function<int(int)>"
                  null
                null
              RETURN
                null
        "#}
    );
}

/// A method that yields is a generator: `[16777217]` is `ZEND_ACC_PUBLIC | ZEND_ACC_GENERATOR`, which php-src's grammar
/// puts on a function whose body holds a `yield`, so the engine compiles it to start with `GENERATOR_CREATE`. A yield
/// nested in a loop or an `if` counts, and a method that returns an `Iterable<T>` without a yield stays `[1]`.
#[test]
fn a_method_that_yields_is_a_generator() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\npublic class OrderImport\n{\n    public Iterable<int> lines(List<int> rows)\n    {\n        for (const row of rows) {\n            if (row > 0) {\n                yield row;\n            }\n        }\n    }\n\n    public Iterable<int> all(List<int> rows)\n    {\n        yield ...rows;\n    }\n\n    public Iterable<int> kept(List<int> rows)\n    {\n        return rows;\n    }\n}\n",
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    let methods: Vec<String> = lowered
        .nodes()
        .iter()
        .filter(|node| node.kind == sharp_kind::SHARP_AST_METHOD)
        .map(|node| format!("{} [{}]", lowered.text(node.text), node.attr))
        .collect();
    assert_eq!(methods, ["lines [16777217]", "all [16777217]", "kept [1]", "#fields [17]", "parse [17]", "#json [1]"]);
}

/// A function whose result can hold a `Map` or a `Set`, at any depth, as `Any`, a type parameter or an `Iterable` can,
/// carries `ZEND_SHARP_RESULT_CROSSES`, `1`, as the attr of its result's type, so each of its returns and yields emits
/// the `ZEND_SHARP_RETURN_ARRAY` that gives a plain PHP caller the PHP array, spec section 12, and its PHP type takes
/// `array` beside the class. A lambda carries it by its result as the analysis gives it. A result of any other type, as
/// `List<int>` or a function, carries none, nor does one that holds a `Map` keyed by a type no PHP array holds, as
/// `List<int>`, which plain PHP gets as the object. A `Map` keyed by `int|string` crosses, and throws when it runs if
/// two of its keys are one PHP array key.
#[test]
fn a_function_whose_result_holds_a_map_or_a_set_gives_plain_php_its_array() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Shelf\n{\n    public Map<string, int> sizes() => [:];\n\n    public Set<string> tags() => [];\n\n    public List<Map<string, int>> rows() => [];\n\n    public List<int> counts() => [];\n\n    public Function<Map<string, int>()> sizer() => () => [:];\n\n    public Any? anything() => null;\n\n    public T held<T>(T value) => value;\n\n    public Iterable<Map<string, int>> streamed(List<Map<string, int>> rows) => rows;\n\n    public Map<int|string, int> mixed() => [:];\n\n    public List<Map<List<int>, int>> listed() => [];\n}\n",
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    let results: Vec<String> = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(index, node)| {
            node.kind == sharp_kind::SHARP_AST_METHOD && !lowered.generated().contains(&(*index as u32))
        })
        .map(|(index, node)| {
            let mut result = lowered.child(index as u32, 3);
            let mut crosses = false;
            if lowered
                .nodes()
                .get(result as usize)
                .is_some_and(|node| node.kind == sharp_kind::SHARP_AST_SHARP_TYPE_ARGS)
            {
                crosses = lowered.nodes()[result as usize].attr == 1;
                result = lowered.child(result, 0);
            }
            let php_type = lowered.render(result);
            format!(
                "{} {}: {}",
                lowered.text(node.text),
                crosses,
                php_type.lines().map(str::trim).collect::<Vec<_>>().join(" ")
            )
        })
        .collect();
    assert_eq!(
        results,
        [
            "sizes true: TYPE_UNION ZVAL \"Sharp\\\\Map\" TYPE [7]",
            "tags true: TYPE_UNION ZVAL \"Sharp\\\\Set\" TYPE [7]",
            "rows true: TYPE [7]",
            "counts false: TYPE [7]",
            "sizer false: ZVAL \"Closure\"",
            "anything true: null",
            "held true: null",
            "streamed true: ZVAL [1] \"iterable\"",
            "mixed true: TYPE_UNION ZVAL \"Sharp\\\\Map\" TYPE [7]",
            "listed false: TYPE [7]",
        ]
    );
    // The lambda declares no PHP result type, and its result crosses as a method's does.
    assert!(lowered.body_of("sizer").contains("    SHARP_TYPE_ARGS [1]\n"), "{}", lowered.body_of("sizer"));
}

/// ```php
/// $extra = $given;
/// try {
///     $extra += 1;
/// } catch (\Lib\Calc | \App\Tenant\Missing $failure) {
///     throw $failure;
/// } catch (\App\Tenant\Broken) {
/// } finally {
///     $extra -= 1;
/// }
/// ```
///
/// `TRY` takes the try block, a `CATCH_LIST` and the finally block or null. Each `CATCH` takes a `NAME_LIST` of
/// classes, the variable's name or null, and its block.
#[test]
fn try_is_a_try_node_with_a_catch_list_and_a_finally_block() {
    assert_eq!(
        body_in(
            "int run(int given)",
            "        let extra = given;\n        try {\n            extra += 1;\n        } catch (Calc | Missing failure) {\n            throw failure;\n        } catch (Broken) {\n        } finally {\n            extra -= 1;\n        }\n        return extra;\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; final class Calc extends \\Exception {}"), common::FAILURES]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              TRY
                STMT_LIST
                  ASSIGN_OP [1]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
                CATCH_LIST
                  CATCH
                    NAME_LIST
                      ZVAL "Lib\\Calc"
                      ZVAL "App\\Tenant\\Missing"
                    ZVAL "failure"
                    STMT_LIST
                      THROW
                        VAR
                          ZVAL "failure"
                  CATCH
                    NAME_LIST
                      ZVAL "App\\Tenant\\Broken"
                    null
                    STMT_LIST
                STMT_LIST
                  ASSIGN_OP [2]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// `App\Failure`, a generic exception class.
const FAILURE: (&str, &str) = (
    "src/App/Failure.sharp",
    "namespace App;\n\nimport RuntimeException;\n\npublic class Failure<TItem> : RuntimeException\n{\n}\n",
);

/// ```php
/// try {
///     $extra += 1;
/// } catch (\Throwable $caught#1) {
///     if (sharp_is_type($caught#1, 'App.Failure<int>')) {
///         $numbers = $caught#1;
///         { $extra = 1; }
///     } elseif (sharp_is_type($caught#1, 'App.Failure<string>') || $caught#1 instanceof \LogicException) {
///         $texts = $caught#1;
///         { throw $texts; }
///     } elseif ($caught#1 instanceof \Exception) {
///         $extra = 0;
///     } else {
///         throw $caught#1;
///     }
/// } finally {
///     $extra -= 1;
/// }
/// ```
///
/// A `try` with a catch clause of a generic class catches every `Throwable` into a hidden variable, then tests each
/// clause in the order the code writes them, with the `SHARP_IS_TYPE` an `is` of a generic class runs. The first that
/// matches gives its variable the value and runs its block. When none matches, the value is thrown again, so a `try`
/// around this one still catches it.
#[test]
fn a_try_with_a_generic_catch_clause_catches_throwable_and_tests_each_clause_in_order() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        import Exception;
        import LogicException;

        public class Report
        {
            public int run(int given)
            {
                let extra = given;
                try {
                    extra += 1;
                } catch (Failure<int> numbers) {
                    extra = 1;
                } catch (Failure<string> | LogicException texts) {
                    throw texts;
                } catch (Exception) {
                    extra = 0;
                } finally {
                    extra -= 1;
                }
                return extra;
            }
        }
    "},
        &[FAILURE],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              TRY
                STMT_LIST
                  ASSIGN_OP [1]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
                CATCH_LIST
                  CATCH
                    NAME_LIST
                      ZVAL "Throwable"
                    ZVAL "caught#1"
                    STMT_LIST
                      IF
                        IF_ELEM
                          SHARP_IS_TYPE
                            VAR
                              ZVAL "caught#1"
                            ZVAL "App.Failure<int>"
                          STMT_LIST
                            ASSIGN
                              VAR
                                ZVAL "numbers"
                              VAR
                                ZVAL "caught#1"
                            STMT_LIST
                              ASSIGN
                                VAR
                                  ZVAL "extra"
                                ZVAL 1
                        IF_ELEM
                          OR
                            SHARP_IS_TYPE
                              VAR
                                ZVAL "caught#1"
                              ZVAL "App.Failure<string>"
                            INSTANCEOF
                              VAR
                                ZVAL "caught#1"
                              ZVAL "LogicException"
                          STMT_LIST
                            ASSIGN
                              VAR
                                ZVAL "texts"
                              VAR
                                ZVAL "caught#1"
                            STMT_LIST
                              THROW
                                VAR
                                  ZVAL "texts"
                        IF_ELEM
                          INSTANCEOF
                            VAR
                              ZVAL "caught#1"
                            ZVAL "Exception"
                          STMT_LIST
                            ASSIGN
                              VAR
                                ZVAL "extra"
                              ZVAL 0
                        IF_ELEM
                          null
                          STMT_LIST
                            THROW
                              VAR
                                ZVAL "caught#1"
                STMT_LIST
                  ASSIGN_OP [2]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// A `try` without a catch clause of a generic class lowers as it does in a file that has none, beside a `try` that
/// has one: the choice is made for each `try`.
#[test]
fn a_try_without_a_generic_catch_clause_keeps_its_catch_list_beside_one_with_it() {
    let source = |guarded: &str| {
        format!(
            "namespace App;\n\nimport Exception;\nimport RuntimeException;\n\npublic class Report\n{{\n    public int plain(int given)\n    {{\n        let extra = given;\n        try {{\n            extra += 1;\n        }} catch (RuntimeException failure) {{\n            throw failure;\n        }} catch (Exception) {{\n        }}\n        return extra;\n    }}\n{guarded}}}\n"
        )
    };
    let guarded = "\n    public int guarded(int given)\n    {\n        let extra = given;\n        try {\n            extra += 1;\n        } catch (Failure<int>) {\n        }\n        return extra;\n    }\n";
    let alone = Lowered::with(&source(""), &[FAILURE]);

    assert_eq!(Lowered::with(&source(guarded), &[FAILURE]).body_of("plain"), alone.body_of("plain"));
    assert!(alone.body_of("plain").contains("CATCH\n        NAME_LIST\n          ZVAL \"RuntimeException\""));
}

/// A catch clause of a type parameter tests the type argument the method runs with, as `is` does, written as `new`
/// writes a method's type argument.
#[test]
fn a_catch_clause_of_a_type_parameter_tests_its_type_argument() {
    let lowered = Lowered::new(indoc! {"
        namespace App;

        import RuntimeException;

        public class Report
        {
            public int run<TError : RuntimeException>(int given)
            {
                let extra = given;
                try {
                    extra += 1;
                } catch (TError) {
                    extra = 0;
                }
                return extra;
            }
        }
    "});

    assert!(
        lowered.body_of("run").contains(
            "IF_ELEM\n              SHARP_IS_TYPE\n                VAR\n                  ZVAL \"caught#1\"\n                ZVAL \"#0\"\n"
        ),
        "{}",
        lowered.body_of("run")
    );
}

/// ```php
/// return \measure(\Vendor\Pdf\render(\pad("x", length: $extra)));
/// ```
///
/// Spec section 23 calls a plain PHP function through its namespace: `Pdf.render(…)` after `import Vendor.Pdf;` a
/// function of that namespace, and `Pdf.measure(…)` and `Pdf.pad(…)` the functions the library declares in PHP's root
/// namespace beside its classes, as Laravel declares `abort()`. Each is a call of the function by its full name, with
/// `ZEND_NAME_FQ`, which is 0.
#[test]
fn a_call_through_a_namespace_is_a_call_of_its_plain_php_function() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Vendor.Pdf;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        return Pdf.measure(Pdf.render(Pdf.pad(\"x\", length: extra)));\n    }\n}\n",
        &[
            (
                "src/Vendor/Pdf/functions.php",
                "<?php namespace Vendor\\Pdf; function render(string $html): string { return $html; }",
            ),
            (
                "src/Vendor/Pdf/helpers.php",
                "<?php function measure(string $text): int { return strlen($text); } function pad(string $text, int $length): string { return str_pad($text, $length); }",
            ),
            ("src/Vendor/Pdf/Document.php", "<?php namespace Vendor\\Pdf; final class Document {}"),
            (
                "src/Stubs/Externs.sharp",
                "namespace Stubs;\n\nimport Vendor.Pdf;\n\nextern namespace Pdf for measure;\n",
            ),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "measure"
                  ARG_LIST
                    VERIFY_TYPE_ARGS
                      CALL
                        ZVAL "Vendor\\Pdf\\render"
                        ARG_LIST
                          VERIFY_TYPE_ARGS
                            CALL
                              ZVAL "pad"
                              ARG_LIST
                                ZVAL "x"
                                NAMED_ARG
                                  ZVAL "length"
                                  VAR
                                    ZVAL "extra"
                            ZVAL "string"
                            ZVAL "pad()"
                      ZVAL "string"
                      ZVAL "Vendor\\Pdf\\render()"
        "#}
    );
}

/// Spec section 12: a `List` a plain PHP call gives crosses into PHP# with its elements checked, whether the call is the
/// project's own plain PHP or a library's installed in `vendor/`, as `Collection::first()` gives `TValue`. A built-in's,
/// as `str_split`'s, crosses as it is, since its types describe the engine's own code.
#[test]
fn a_list_a_vendored_call_gives_is_checked_element_by_element_and_a_built_ins_is_not() {
    let lowered = Lowered(common::checked(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Report.sharp",
        "namespace Sharp;\n\nimport Acme.Sizes;\n\nclass Report\n{\n    public int run(string text)\n    {\n        List<string> pieces = global.str_split(text);\n        List<int> sizes = Sizes.all();\n        return pieces.count() + sizes.count();\n    }\n}\n",
        &[(
            "vendor/acme/sizes/src/Sizes.php",
            "<?php namespace Acme; final class Sizes { /** @return list<int> */ public static function all(): array { return [3, 7]; } }",
        )],
        lower,
    ));

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "pieces"
                CALL
                  ZVAL "str_split"
                  ARG_LIST
                    VAR
                      ZVAL "text"
              ASSIGN
                VAR
                  ZVAL "sizes"
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "Acme\\Sizes"
                    ZVAL "all"
                    ARG_LIST
                  ZVAL "List<int>"
                  ZVAL "Acme\\Sizes::all()"
              RETURN
                BINARY_OP [1]
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "pieces"
                  CALL
                    ZVAL "count"
                    ARG_LIST
                      VAR
                        ZVAL "sizes"
        "#}
    );
}

/// ```php
/// $size = \strlen($text);
/// $starts = \str_starts_with($text, "a");
/// $decoded = \is_string(${'match#1'} = \Vendor\Pdf\decode($text));
/// $called = \call_user_func(\strlen(...), $text);
/// return \is_string(${'match#1'} = @\iconv("UTF-8", "ASCII", $text));
/// ```
///
/// The standard library reads a built-in's failure from its value, so a call of one whose declared return type holds
/// `false` or `null`, as `iconv`'s `string|false` does, runs without PHP's warning for the same failure. A call of a
/// built-in that cannot fail, as `strlen`, of a pure one that returns a `bool`, as `str_starts_with`, whose `false` is
/// its answer, of one that runs a function it is given, as `call_user_func`, and of a plain PHP library's own function
/// keep their warnings.
#[test]
fn a_call_of_a_built_in_that_returns_its_failure_runs_without_its_warning() {
    let lowered = Lowered(common::checked(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Report.sharp",
        "namespace Sharp;\n\nimport Vendor.Pdf;\n\nclass Report\n{\n    public bool run(string text)\n    {\n        int size = global.strlen(text);\n        bool starts = global.str_starts_with(text, \"a\");\n        bool decoded = Pdf.decode(text) is string;\n        Any? called = global.call_user_func(global.strlen, text);\n        return global.iconv(\"UTF-8\", \"ASCII\", text) is string;\n    }\n}\n",
        &[(
            "src/Vendor/Pdf/functions.php",
            "<?php namespace Vendor\\Pdf; function decode(string $text): string|false { return $text; }",
        )],
        lower,
    ));

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "size"
                CALL
                  ZVAL "strlen"
                  ARG_LIST
                    VAR
                      ZVAL "text"
              ASSIGN
                VAR
                  ZVAL "starts"
                CALL
                  ZVAL "str_starts_with"
                  ARG_LIST
                    VAR
                      ZVAL "text"
                    ZVAL "a"
              ASSIGN
                VAR
                  ZVAL "decoded"
                CALL
                  ZVAL "is_string"
                  ARG_LIST
                    ASSIGN
                      VAR
                        ZVAL "match#1"
                      VERIFY_TYPE_ARGS
                        CALL
                          ZVAL "Vendor\\Pdf\\decode"
                          ARG_LIST
                            VAR
                              ZVAL "text"
                        ZVAL "bool|string"
                        ZVAL "Vendor\\Pdf\\decode()"
              ASSIGN
                VAR
                  ZVAL "called"
                CALL
                  ZVAL "call_user_func"
                  ARG_LIST
                    CALL
                      ZVAL "strlen"
                      CALLABLE_CONVERT
                    VAR
                      ZVAL "text"
              RETURN
                CALL
                  ZVAL "is_string"
                  ARG_LIST
                    ASSIGN
                      VAR
                        ZVAL "match#1"
                      SILENCE
                        CALL
                          ZVAL "iconv"
                          ARG_LIST
                            ZVAL "UTF-8"
                            ZVAL "ASCII"
                            VAR
                              ZVAL "text"
        "#}
    );
}

/// ```php
/// $count = $archive->count();
/// $result = $method->invoke(null);
/// $declared = @$method->getReturnType();
/// return @$archive->close();
/// ```
///
/// The standard library reads a built-in method's failure from its value too, so a call of one whose declared return
/// type holds `false` or `null`, as `ZipArchive::close`'s `bool` and `ReflectionMethod::getReturnType`'s
/// `?ReflectionType` do, runs without PHP's warning for the same failure.
/// A method that cannot fail, as `ZipArchive::count`, and one that returns `mixed`, as `ReflectionMethod::invoke`,
/// which runs the class's own code, keep their warnings.
#[test]
fn a_standard_library_call_of_a_built_in_method_that_returns_its_failure_runs_without_its_warning() {
    let lowered = Lowered(common::checked(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Packer.sharp",
        "namespace Sharp;\n\nimport ReflectionMethod;\nimport ZipArchive;\n\nclass Packer\n{\n    public bool run(ZipArchive archive, ReflectionMethod method)\n    {\n        int count = archive.count();\n        Any? result = method.invoke(null);\n        Any? declared = method.getReturnType();\n        return archive.close();\n    }\n}\n",
        &[],
        lower,
    ));

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "count"
                METHOD_CALL
                  VAR
                    ZVAL "archive"
                  ZVAL "count"
                  ARG_LIST
              ASSIGN
                VAR
                  ZVAL "result"
                METHOD_CALL
                  VAR
                    ZVAL "method"
                  ZVAL "invoke"
                  ARG_LIST
                    ZVAL null
              ASSIGN
                VAR
                  ZVAL "declared"
                SILENCE
                  METHOD_CALL
                    VAR
                      ZVAL "method"
                    ZVAL "getReturnType"
                    ARG_LIST
              RETURN
                SILENCE
                  METHOD_CALL
                    VAR
                      ZVAL "archive"
                    ZVAL "close"
                    ARG_LIST
        "#}
    );
}

/// ```php
/// return \Vendor\Pdf\DEFAULT_DPI + \PDF_VERSION;
/// ```
///
/// Spec section 23 reads a plain PHP constant through its namespace, as it calls a function: `Pdf.DEFAULT_DPI` after
/// `import Vendor.Pdf;`, and `Pdf.PDF_VERSION`, the one the library declares in PHP's root namespace beside its classes.
/// Each is a read of the constant by its full name, with `ZEND_NAME_FQ`, which is 0.
#[test]
fn a_read_through_a_namespace_is_a_read_of_its_plain_php_constant() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Vendor.Pdf;\n\nclass Report\n{\n    public int run()\n    {\n        return Pdf.DEFAULT_DPI + Pdf.PDF_VERSION;\n    }\n}\n",
        &[
            ("src/Vendor/Pdf/constants.php", "<?php namespace Vendor\\Pdf; const DEFAULT_DPI = 300;"),
            ("src/Vendor/Pdf/version.php", "<?php const PDF_VERSION = 2;"),
            ("src/Vendor/Pdf/Document.php", "<?php namespace Vendor\\Pdf; final class Document {}"),
            (
                "src/Stubs/Externs.sharp",
                "namespace Stubs;\n\nimport Vendor.Pdf;\n\nextern namespace Pdf for PDF_VERSION;\n",
            ),
        ],
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  CONST
                    ZVAL "Vendor\\Pdf\\DEFAULT_DPI"
                  CONST
                    ZVAL "PDF_VERSION"
        "#}
    );
}

/// ```php
/// return \run($extra);
/// ```
///
/// Spec section 4 writes every member as `this.m()` or `Class.m()`, so `Jobs.run(extra)` inside `run` calls the plain
/// PHP function `run` a library declares in PHP's root namespace beside `Vendor\Jobs`'s classes, not the method.
#[test]
fn a_namespace_call_named_like_a_method_of_its_class_is_a_call_of_the_plain_php_function() {
    assert_eq!(
        Lowered::with(
            "namespace App.Tenant;\n\nimport Vendor.Jobs;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        return Jobs.run(extra);\n    }\n}\n",
            &[
                ("src/Vendor/Jobs/run.php", "<?php function run(int $extra): int { return $extra; }"),
                ("src/Vendor/Jobs/Queue.php", "<?php namespace Vendor\\Jobs; final class Queue {}"),
                ("src/Stubs/Externs.sharp", "namespace Stubs;\n\nimport Vendor.Jobs;\n\nextern namespace Jobs for run;\n"),
            ]
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "run"
                  ARG_LIST
                    VAR
                      ZVAL "extra"
        "#}
    );
}

/// ```php
/// exit($extra);
/// ```
///
/// PHP 8.4 makes `exit` a function, so `global.exit(…)` is a call of the global function `exit`, named with
/// `ZEND_NAME_FQ`, which is 0, as php-src's grammar builds `exit(…)`. Only the standard library calls it, as
/// `Process.exit` does.
#[test]
fn exit_is_a_call_of_the_global_function_exit() {
    let halt = "namespace Sharp;\n\npublic class Halt\n{\n    public void run(int extra)\n    {\n        global.exit(extra);\n    }\n}\n";

    assert_eq!(
        Lowered::named("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Halt.sharp", halt).body(),
        indoc! {r#"
            STMT_LIST
              CALL
                ZVAL "exit"
                ARG_LIST
                  VAR
                    ZVAL "extra"
        "#}
    );
}

/// Spec section 12: plain PHP's `array<int, T>` arrives as a `List<T>`, renumbered where PHP# reads it with
/// `\array_values`. A `List` of `Map`s crosses through `\Sharp\Internal\returned`, which renumbers it as it makes each
/// `Map`. A `Map` place keeps its keys and makes the `Map` of them, an argument of plain PHP takes the array as plain PHP
/// gave it, and a value plain PHP declares a list is one already. A conditional return renumbers where the branch the
/// call resolves is keyed, as `unpack`'s `int`-keyed shape and `array_slice`'s `array<int, V>` for `$preserve_keys`
/// `true` are, and never where it is a list.
#[test]
fn a_plain_php_int_keyed_array_is_renumbered_where_it_arrives() {
    let ids = (
        "src/App/Tenant/Ids.php",
        "<?php namespace App\\Tenant; final class Ids { /** @return array<int, int> */ public static function all(): array { return [5 => 1]; } /** @return ($format is 'J' ? array{1: int} : array<string, int>) */ public static function unpacked(string $format): array { return [1 => 7]; } /**\n * @template K of array-key\n * @template V\n * @param array<K, V> $array\n * @return ($array is list<V> ? ($preserve_keys is true ? array<int, V> : list<V>) : array<K, V>)\n */ public static function sliced(array $array, bool $preserve_keys): array { return array_slice($array, 1, null, $preserve_keys); } /** @return list<int> */ public static function listed(): array { return [1]; } /** @return array<int, array<string, int>> */ public static function rows(): array { return []; } public static function sum(array $values): int { return array_sum($values); } }",
    );
    let lowered = |statements: &str| body_in(RUN, statements, &[ids]);

    assert!(lowered("        List<int> all = Ids.all();\n        return all[0];\n").contains("ZVAL \"array_values\""));
    assert!(
        lowered("        List<int> one = Ids.unpacked(\"J\");\n        return one[0];\n")
            .contains("ZVAL \"array_values\"")
    );
    assert!(
        lowered("        List<int> kept = Ids.sliced([1, 2, 3], true);\n        return kept[0];\n")
            .contains("ZVAL \"array_values\"")
    );
    assert!(
        !lowered("        List<int> numbered = Ids.sliced([1, 2, 3], false);\n        return numbered[0];\n")
            .contains("ZVAL \"array_values\"")
    );
    assert!(
        lowered("        List<Map<string, int>> rows = Ids.rows();\n        return rows.count();\n")
            .contains("ZVAL \"Sharp\\\\Internal\\\\returned\"")
    );
    assert!(
        !lowered("        Map<int, int> byId = Ids.all();\n        return byId.count();\n")
            .contains("ZVAL \"array_values\"")
    );
    assert!(!lowered("        return Ids.sum(Ids.all());\n").contains("ZVAL \"array_values\""));
    assert!(
        !lowered("        List<int> listed = Ids.listed();\n        return listed[0];\n")
            .contains("ZVAL \"array_values\"")
    );
}

/// ```php
/// $users->names = \is_array($renumbered#1 = $users->names) ? \array_values($renumbered#1) : $renumbered#1;
/// \Sharp\Internal\add($users->names, 'cy');
/// $receiver#1 = \App\Tenant\Users::make();
/// $receiver#1->names = …;
/// \Sharp\Internal\add($receiver#1->names, 'x');
/// $users->names = ['p', 'q'];
/// ```
///
/// Spec section 12: a plain PHP property PHP# reads as a `List` is a `List` everywhere, writes included. A change in
/// place sets the renumbered list back first and then changes the property, through a method that changes the list, an
/// index and `++`, whose object runs once. A write of the whole property sets it, and a method that reads the list
/// reads it renumbered.
#[test]
fn a_write_through_a_plain_php_property_read_as_a_list_changes_it_renumbered() {
    let users = (
        "src/App/Tenant/Users.php",
        "<?php namespace App\\Tenant; class Users { /** @var array<int, string> */ public array $names = []; /** @var array<int, int> */ public array $scores = []; /** @var array<int, string> */ public static array $tags = []; /** @var array<int, string>|null */ public ?array $aliases = null; public static function make(): Users { return new Users(); } }",
    );
    let lowered = |statements: &str| body_in("int run(Users users)", statements, &[users]);

    assert_eq!(
        lowered("        users.names.add(\"cy\");\n        return 1;\n"),
        indoc! {r#"
            STMT_LIST
              STMT_LIST
                ASSIGN
                  PROP
                    VAR
                      ZVAL "users"
                    ZVAL "names"
                  CONDITIONAL
                    CALL
                      ZVAL "is_array"
                      ARG_LIST
                        ASSIGN
                          VAR
                            ZVAL "renumbered#1"
                          PROP
                            VAR
                              ZVAL "users"
                            ZVAL "names"
                    CALL
                      ZVAL "array_values"
                      ARG_LIST
                        VAR
                          ZVAL "renumbered#1"
                    VAR
                      ZVAL "renumbered#1"
                CALL
                  ZVAL "Sharp\\Internal\\add"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "users"
                      ZVAL "names"
                    ZVAL "cy"
              RETURN
                ZVAL 1
        "#}
    );
    for (statement, place) in [
        ("users.names.add(\"cy\")", "PROP"),
        ("users.names[0] = \"zed\"", "PROP"),
        ("users.scores[1]++", "PROP"),
        ("users.names.remove(\"ada\")", "PROP"),
        ("Users.tags.add(\"z\")", "STATIC_PROP"),
        ("Users.make().names.add(\"x\")", "PROP"),
        ("users.aliases?.add(\"al\")", "PROP"),
    ] {
        let body = lowered(&format!("        {statement};\n        return 1;\n"));
        assert!(body.starts_with("STMT_LIST\n  STMT_LIST\n"), "{statement}\n{body}");
        assert!(body.contains(&format!("ASSIGN\n      {place}\n")), "{statement}\n{body}");
        assert!(body.contains("ZVAL \"array_values\""), "{statement}\n{body}");
    }
    assert!(
        lowered("        Users.make().names.add(\"x\");\n        return 1;\n")
            .contains("ASSIGN\n      VAR\n        ZVAL \"receiver#1\"\n      STATIC_CALL\n")
    );
    assert_eq!(
        lowered("        users.names = [\"p\", \"q\"];\n        return 1;\n"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                PROP
                  VAR
                    ZVAL "users"
                  ZVAL "names"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL "p"
                    null
                  ARRAY_ELEM
                    ZVAL "q"
                    null
              RETURN
                ZVAL 1
        "#}
    );
    assert!(
        lowered("        string? first = users.names.getOrNull(0);\n        return 1;\n")
            .contains("CALL\n      ZVAL \"Sharp\\\\Internal\\\\get\"\n      ARG_LIST\n        CONDITIONAL\n")
    );
}

/// Spec section 18 shows an object in a template by what its `toString()` returns, so the part calls it, which an enum
/// case needs, since PHP gives an enum no string conversion.
#[test]
fn an_object_in_a_template_shows_what_its_to_string_returns() {
    assert_eq!(
        body_in(
            "string run(Sku sku)",
            "        return `Sku: ${sku}`;\n",
            &[(
                "src/App/Tenant/Sku.sharp",
                "namespace App.Tenant;\n\nclass Sku\n{\n    public string toString() => \"A-12\";\n}\n"
            )]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                ENCAPS_LIST
                  ZVAL "Sku: "
                  METHOD_CALL
                    VAR
                      ZVAL "sku"
                    ZVAL "toString"
                    ARG_LIST
        "#}
    );
}

/// Spec section 18: a plain PHP class without `toString()` shows its `__toString()`, which PHP's string conversion runs,
/// in a template and in a call of `toString()`.
#[test]
fn a_plain_php_object_shows_its_to_string_through_a_string_conversion() {
    let email = (
        "src/Lib/Email.php",
        "<?php\n\nnamespace Lib;\n\nclass Email\n{\n    public function __toString(): string\n    {\n        return 'a@b.c';\n    }\n}\n",
    );
    let report = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib.Email;\n\nclass Report\n{\n    public string run(Email email) => `To: ${email}`;\n\n    public string text(Email email) => email.toString();\n}\n",
        &[email],
    );

    assert_eq!(
        report.body_of("run"),
        indoc! {r#"
            STMT_LIST
              RETURN
                ENCAPS_LIST
                  ZVAL "To: "
                  CAST [6]
                    VAR
                      ZVAL "email"
        "#}
    );
    assert_eq!(
        report.body_of("text"),
        indoc! {r#"
            STMT_LIST
              RETURN
                VERIFY_TYPE_ARGS
                  CAST [6]
                    VAR
                      ZVAL "email"
                  ZVAL "string"
                  ZVAL "Lib\\Email::__toString()"
        "#}
    );
}

/// ```php
/// public function __toString(): string { return $this->toString(); }
/// ```
///
/// Spec section 18: plain PHP converts an object of a class that declares `toString()` to the text it returns, so the
/// class gets PHP's `__toString()`, which calls it.
#[test]
fn a_class_that_declares_to_string_gets_php_s_string_conversion() {
    let conversion = |lines: &str| {
        format!(
            "METHOD [1] \"__toString\" @{lines}\n  PARAM_LIST\n  null\n  STMT_LIST\n    RETURN\n      METHOD_CALL\n        VAR\n          ZVAL \"this\"\n        ZVAL \"toString\"\n        ARG_LIST\n  ZVAL [1] \"string\"\n  null\n"
        )
    };
    assert_eq!(
        Lowered::new("namespace App.Tenant;\n\nclass Sku\n{\n    public string toString() => \"A-12\";\n}\n")
            .declared("__toString"),
        conversion("5-6")
    );

    // A class, or an event, that takes `toString()` from an interface's default body gets it too, from its body's start,
    // and the trait of the body declares none.
    let named = (
        "src/App/Tenant/Named.sharp",
        "namespace App.Tenant;\n\npublic interface Named\n{\n    string toString() => \"named\";\n}\n",
    );
    assert_eq!(
        Lowered::with("namespace App.Tenant;\n\nclass Widget : Named\n{\n}\n", &[named]).declared("__toString"),
        conversion("4-5")
    );
    assert_eq!(
        Lowered::with("namespace App.Tenant;\n\npublic event Shipped(int order) : Named;\n", &[named])
            .declared("__toString"),
        conversion("3-3")
    );
    let interface = Lowered::named("src/App/Tenant/Named.sharp", named.1);
    assert!(!interface.tree().contains("__toString"), "{}", interface.tree());
}

/// ```php
/// return "Paid: {["false", "true"][$paid]} of {$extra} for {$name} {["false", "true"][true]}";
/// ```
///
/// Spec section 18 shows a `bool` in a template as `true` or `false`, where PHP's string conversion gives `1` or
/// nothing, so a `bool` part reads its text from `["false", "true"]`, where PHP reads `false` as the index 0 and
/// `true` as the index 1. The optimizer keeps the read as one `FETCH_DIM_R` of a constant array, where
/// `$paid ? "true" : "false"` takes four instructions. An `int` and a `string` part lower as before.
#[test]
fn a_bool_in_a_template_is_its_text_read_by_the_bool() {
    assert_eq!(
        body_in(
            "string run(bool paid, int extra, string name)",
            "        return `Paid: ${paid} of ${extra} for ${name} ${true}`;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                ENCAPS_LIST
                  ZVAL "Paid: "
                  DIM
                    ARRAY [3]
                      ARRAY_ELEM
                        ZVAL "false"
                        null
                      ARRAY_ELEM
                        ZVAL "true"
                        null
                    VAR
                      ZVAL "paid"
                  ZVAL " of "
                  VAR
                    ZVAL "extra"
                  ZVAL " for "
                  VAR
                    ZVAL "name"
                  ZVAL " "
                  DIM
                    ARRAY [3]
                      ARRAY_ELEM
                        ZVAL "false"
                        null
                      ARRAY_ELEM
                        ZVAL "true"
                        null
                    ZVAL true
        "#}
    );
}

/// ```php
/// foreach ($values as $value#1) { { unset($value); $value = $value#1; } $value += 1; $read = function () use (&$value) { return $value; }; }
/// ```
///
/// Spec sections 3 and 14.2: each loop pass has its own loop variable, and a lambda captures the variable itself. PHP's
/// `foreach` reuses one variable, so a loop variable a lambda captures by reference takes each element through a
/// hidden variable, and is unset before it is assigned, as a captured `let` in a loop body is.
#[test]
fn a_for_of_variable_a_lambda_captures_by_reference_is_fresh_in_each_pass() {
    assert_eq!(
        body_in(
            "void run(List<int> values)",
            "        for (let value of values) {\n            value += 1;\n            const read = () => value;\n        }\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              FOREACH
                VAR
                  ZVAL "values"
                VAR
                  ZVAL "value#1"
                null
                STMT_LIST
                  STMT_LIST
                    STMT_LIST
                      UNSET
                        VAR
                          ZVAL "value"
                    ASSIGN
                      VAR
                        ZVAL "value"
                      VAR
                        ZVAL "value#1"
                  STMT_LIST
                    ASSIGN_OP [1]
                      VAR
                        ZVAL "value"
                      ZVAL 1
                    ASSIGN
                      VAR
                        ZVAL "read"
                      CLOSURE "" @11-11
                        PARAM_LIST
                        CLOSURE_USES
                          ZVAL [1] "value"
                        STMT_LIST
                          RETURN
                            VAR
                              ZVAL "value"
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "Function<int()>"
                        null
        "#}
    );
}

/// ```php
/// for ($step = 0; $step < $extra; $step++) {
///     do { if ($step == 1) { continue; } if ($step == 5) { break 2; } $show = function () use (&$step) { return $step; }; } while (false);
///     $step#1 = $step; unset($step); $step = $step#1;
/// }
/// ```
///
/// Spec sections 3 and 14.2: each pass of `for (let step = …; …; step++)` has its own `step`, which starts as the last
/// pass left it, as JavaScript copies a `let` counter. PHP's increments take expressions and `unset` is a statement, so
/// the body runs inside `do { … } while (false)` and the counter moves into a fresh variable after it: a `continue`
/// leaves the `do` and reaches the move, and a `break` leaves both.
#[test]
fn a_for_counter_a_lambda_captures_by_reference_is_fresh_in_each_pass() {
    assert_eq!(
        body_in(
            "void run(int extra)",
            "        for (let step = 0; step < extra; step++) {\n            if (step == 1) { continue; }\n            if (step == 5) { break; }\n            const show = () => step;\n        }\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              FOR
                EXPR_LIST
                  ASSIGN
                    VAR
                      ZVAL "step"
                    ZVAL 0
                EXPR_LIST
                  BINARY_OP [20]
                    VAR
                      ZVAL "step"
                    VAR
                      ZVAL "extra"
                EXPR_LIST
                  POST_INC
                    VAR
                      ZVAL "step"
                STMT_LIST
                  DO_WHILE
                    STMT_LIST
                      IF
                        IF_ELEM
                          BINARY_OP [16]
                            VAR
                              ZVAL "step"
                            ZVAL 1
                          STMT_LIST
                            CONTINUE
                              null
                      IF
                        IF_ELEM
                          BINARY_OP [16]
                            VAR
                              ZVAL "step"
                            ZVAL 5
                          STMT_LIST
                            BREAK
                              ZVAL 2
                      ASSIGN
                        VAR
                          ZVAL "show"
                        CLOSURE "" @12-12
                          PARAM_LIST
                          CLOSURE_USES
                            ZVAL [1] "step"
                          STMT_LIST
                            RETURN
                              VAR
                                ZVAL "step"
                          SHARP_TYPE_ARGS
                            null
                            ZVAL "Function<int()>"
                          null
                    ZVAL false
                  ASSIGN
                    VAR
                      ZVAL "step#1"
                    VAR
                      ZVAL "step"
                  STMT_LIST
                    UNSET
                      VAR
                        ZVAL "step"
                  ASSIGN
                    VAR
                      ZVAL "step"
                    VAR
                      ZVAL "step#1"
        "#}
    );
}

/// ```php
/// $extra = $given;
/// for ($step = 0; $step < $extra; $step++) {
///     do { while ($extra > 2) { if ($step == 1) { continue 2; } if ($step == 3) { break 3; } $extra -= 1; } $show = function () use (&$step) { return $step; }; } while (false);
///     $step#1 = $step; unset($step); $step = $step#1;
/// }
/// ```
///
/// A `for` whose counter moves into a fresh variable runs its body in a second PHP loop, so `continue steps;` from a
/// loop inside it leaves that loop and continues the `do`, which reaches the move, and `break steps;` leaves all three.
#[test]
fn a_named_jump_to_a_for_with_a_fresh_counter_reaches_the_counter_move() {
    assert_eq!(
        body_in(
            "void run(int given)",
            "        let extra = given;\n        steps: for (let step = 0; step < extra; step++) {\n            while (extra > 2) {\n                if (step == 1) { continue steps; }\n                if (step == 3) { break steps; }\n                extra -= 1;\n            }\n            const show = () => step;\n        }\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              FOR
                EXPR_LIST
                  ASSIGN
                    VAR
                      ZVAL "step"
                    ZVAL 0
                EXPR_LIST
                  BINARY_OP [20]
                    VAR
                      ZVAL "step"
                    VAR
                      ZVAL "extra"
                EXPR_LIST
                  POST_INC
                    VAR
                      ZVAL "step"
                STMT_LIST
                  DO_WHILE
                    STMT_LIST
                      WHILE
                        GREATER
                          VAR
                            ZVAL "extra"
                          ZVAL 2
                        STMT_LIST
                          IF
                            IF_ELEM
                              BINARY_OP [16]
                                VAR
                                  ZVAL "step"
                                ZVAL 1
                              STMT_LIST
                                CONTINUE
                                  ZVAL 2
                          IF
                            IF_ELEM
                              BINARY_OP [16]
                                VAR
                                  ZVAL "step"
                                ZVAL 3
                              STMT_LIST
                                BREAK
                                  ZVAL 3
                          ASSIGN_OP [2]
                            VAR
                              ZVAL "extra"
                            ZVAL 1
                      ASSIGN
                        VAR
                          ZVAL "show"
                        CLOSURE "" @16-16
                          PARAM_LIST
                          CLOSURE_USES
                            ZVAL [1] "step"
                          STMT_LIST
                            RETURN
                              VAR
                                ZVAL "step"
                          SHARP_TYPE_ARGS
                            null
                            ZVAL "Function<int()>"
                          null
                    ZVAL false
                  ASSIGN
                    VAR
                      ZVAL "step#1"
                    VAR
                      ZVAL "step"
                  STMT_LIST
                    UNSET
                      VAR
                        ZVAL "step"
                  ASSIGN
                    VAR
                      ZVAL "step"
                    VAR
                      ZVAL "step#1"
        "#}
    );
}

/// ```php
/// $extra = $given;
/// while ($extra > 0) {
///     $extra -= 1;
///     { unset($step); }
///     for ($step = 0; $step < $extra; $step++) {
///         do { if ($step == 1) { continue; } if ($step == 3) { break 2; } $show = function () use (&$step) { return $step; }; } while (false);
///         $step#1 = $step; unset($step); $step = $step#1;
///     }
/// }
/// ```
///
/// A `for` inside a loop gives its captured counter a fresh variable on each pass of the outer loop too, since a
/// `break` leaves the inner loop before the counter moves, and a lambda of that pass keeps it. A header takes only
/// expressions, so the `unset` runs as a statement before the `for`.
#[test]
fn a_for_counter_a_lambda_captures_inside_a_loop_is_unset_before_the_for() {
    assert_eq!(
        body_in(
            "void run(int given)",
            "        let extra = given;\n        while (extra > 0) {\n            extra -= 1;\n            for (let step = 0; step < extra; step++) {\n                if (step == 1) { continue; }\n                if (step == 3) { break; }\n                const show = () => step;\n            }\n        }\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              WHILE
                GREATER
                  VAR
                    ZVAL "extra"
                  ZVAL 0
                STMT_LIST
                  ASSIGN_OP [2]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
                  STMT_LIST
                    STMT_LIST
                      UNSET
                        VAR
                          ZVAL "step"
                    FOR
                      EXPR_LIST
                        ASSIGN
                          VAR
                            ZVAL "step"
                          ZVAL 0
                      EXPR_LIST
                        BINARY_OP [20]
                          VAR
                            ZVAL "step"
                          VAR
                            ZVAL "extra"
                      EXPR_LIST
                        POST_INC
                          VAR
                            ZVAL "step"
                      STMT_LIST
                        DO_WHILE
                          STMT_LIST
                            IF
                              IF_ELEM
                                BINARY_OP [16]
                                  VAR
                                    ZVAL "step"
                                  ZVAL 1
                                STMT_LIST
                                  CONTINUE
                                    null
                            IF
                              IF_ELEM
                                BINARY_OP [16]
                                  VAR
                                    ZVAL "step"
                                  ZVAL 3
                                STMT_LIST
                                  BREAK
                                    ZVAL 2
                            ASSIGN
                              VAR
                                ZVAL "show"
                              CLOSURE "" @15-15
                                PARAM_LIST
                                CLOSURE_USES
                                  ZVAL [1] "step"
                                STMT_LIST
                                  RETURN
                                    VAR
                                      ZVAL "step"
                                SHARP_TYPE_ARGS
                                  null
                                  ZVAL "Function<int()>"
                                null
                          ZVAL false
                        ASSIGN
                          VAR
                            ZVAL "step#1"
                          VAR
                            ZVAL "step"
                        STMT_LIST
                          UNSET
                            VAR
                              ZVAL "step"
                        ASSIGN
                          VAR
                            ZVAL "step"
                          VAR
                            ZVAL "step#1"
        "#}
    );
}

/// ```php
/// $extra = $given;
/// while ($extra > 0) {
///     { unset($seen); $seen = $extra; }
///     $mark = function () use (&$seen) { $seen += 1; };
///     $mark();
///     $extra -= 1;
/// }
/// return $extra;
/// ```
///
/// Spec section 3 gives each loop pass its own `let`. PHP reuses one variable across passes, so a `let` declared in a
/// loop body that a lambda captures by reference is unset before its assignment, and the lambda of each pass keeps
/// its own. php-src's grammar builds `unset($seen);` as a statement list of one `UNSET`.
#[test]
fn a_let_in_a_loop_captured_by_reference_is_unset_before_its_assignment() {
    assert_eq!(
        body_in(
            "int run(int given)",
            "        let extra = given;\n        while (extra > 0) {\n            let seen = extra;\n            const mark = () => {\n                seen += 1;\n            };\n            mark();\n            extra -= 1;\n        }\n        return extra;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "extra"
                VAR
                  ZVAL "given"
              WHILE
                GREATER
                  VAR
                    ZVAL "extra"
                  ZVAL 0
                STMT_LIST
                  STMT_LIST
                    STMT_LIST
                      UNSET
                        VAR
                          ZVAL "seen"
                    ASSIGN
                      VAR
                        ZVAL "seen"
                      VAR
                        ZVAL "extra"
                  ASSIGN
                    VAR
                      ZVAL "mark"
                    CLOSURE "" @12-14
                      PARAM_LIST
                      CLOSURE_USES
                        ZVAL [1] "seen"
                      STMT_LIST
                        ASSIGN_OP [1]
                          VAR
                            ZVAL "seen"
                          ZVAL 1
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "Function<void()>"
                      null
                  CALL
                    VAR
                      ZVAL "mark"
                    ARG_LIST
                  ASSIGN_OP [2]
                    VAR
                      ZVAL "extra"
                    ZVAL 1
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// A `let` the lambda declares in its own body lives in each call's own frame, so it is never unset, even when the
/// lambda sits in a loop.
#[test]
fn a_let_declared_inside_a_lambda_in_a_loop_is_not_unset() {
    let tree = body_in(
        "int run(int given)",
        "        let extra = given;\n        while (extra > 0) {\n            const step = () => {\n                let inner = 1;\n                const again = () => {\n                    inner += 1;\n                };\n                again();\n            };\n            step();\n            extra -= 1;\n        }\n        return extra;\n",
        &[],
    );

    assert!(!tree.contains("UNSET"), "{tree}");
}

/// php-src takes a list's line from its first child, and each piece of text's from where it starts.
#[test]
fn a_template_over_several_lines_keeps_the_line_of_each_part() {
    let lowered = Lowered::new(&method_with("string run(int extra)", "        return `total:\n${extra} more`;\n"));
    let list = lowered.nodes().iter().position(|node| node.kind == sharp_kind::SHARP_AST_ENCAPS_LIST).expect("a list");
    let lines: Vec<u32> =
        (0..3).map(|index| lowered.nodes()[lowered.child(list as u32, index) as usize].line).collect();

    assert_eq!(lowered.nodes()[list].line, 9);
    assert_eq!(lines, [9, 10, 10]);
}

/// ```php
/// #[\Lib\Entity(label: "Orders", order: 2 * 3), \App\Tenant\Searchable]
/// #[\Lib\Entity(null)]
/// class Report
/// {
///     #[\Lib\Field] private int $count = 0;
///
///     public function __construct(#[\Lib\Field(-1.5)] public readonly int $total)
///     {
///     }
///
///     #[\Lib\Entity(true, \Lib\TOP)]
///     public function run(#[\Lib\Field] int $extra): void
///     {
///     }
/// }
/// ```
///
/// Each `#[...]` is an `ATTRIBUTE_GROUP`, and a declaration's groups are one `ATTRIBUTE_LIST` in the child
/// `zend_ast_with_attributes` gives it: the 4th of a class, the 5th of a method, the 3rd of a property group and the
/// 4th of a parameter.
#[test]
fn attributes_are_attribute_lists_of_attribute_groups_on_their_declarations() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nimport Lib;\nimport Lib.Field;\nimport Lib.Entity;\n\n[Entity(label: \"Orders\", order: 2 * 3), Searchable]\n[Entity(null)]\npublic class Report\n{\n    [Field] private int count = 0;\n\n    public Report([Field(-1.5)] public int total { get; })\n    {\n    }\n\n    [Entity(true, Lib.TOP)]\n    public void run([Field] int extra)\n    {\n    }\n}\n",
        &[
            common::FIELD,
            common::ENTITY,
            common::SEARCHABLE,
            ("src/Lib/constants.php", "<?php namespace Lib; const TOP = 9;"),
        ],
    );

    assert_eq!(
        lowered.render(lowered.child(lowered.root(), 2)),
        indoc! {r#"
            CLASS "Report" @9-21
              null
              null
              STMT_LIST
                PROP_GROUP [32772]
                  ZVAL [1] "int"
                  PROP_DECL
                    PROP_ELEM
                      ZVAL "count"
                      ZVAL 0
                      null
                      null
                  ATTRIBUTE_LIST
                    ATTRIBUTE_GROUP
                      ATTRIBUTE
                        ZVAL "Lib\\Field"
                        null
                METHOD [1] "__construct" @13-15
                  PARAM_LIST
                    PARAM [129]
                      ZVAL [1] "int"
                      ZVAL "total"
                      null
                      ATTRIBUTE_LIST
                        ATTRIBUTE_GROUP
                          ATTRIBUTE
                            ZVAL "Lib\\Field"
                            ARG_LIST
                              UNARY_MINUS
                                ZVAL 1.5
                      null
                      null
                  null
                  STMT_LIST
                  null
                  null
                METHOD [1] "run" @18-20
                  PARAM_LIST
                    PARAM
                      ZVAL [1] "int"
                      ZVAL "extra"
                      null
                      ATTRIBUTE_LIST
                        ATTRIBUTE_GROUP
                          ATTRIBUTE
                            ZVAL "Lib\\Field"
                            null
                      null
                      null
                  null
                  STMT_LIST
                  SHARP_TYPE_ARGS
                    ZVAL [1] "void"
                    ZVAL "Function<void(int)>"
                  ATTRIBUTE_LIST
                    ATTRIBUTE_GROUP
                      ATTRIBUTE
                        ZVAL "Lib\\Entity"
                        ARG_LIST
                          ZVAL true
                          CONST
                            ZVAL "Lib\\TOP"
                SHARP_CLASS_METADATA
                  null
                  null
                  null
                  ZVAL "\n$count set private: int\n$total: int\n__construct: Function<Any?(int)>\nparse: Function<Sharp.Result<App.Tenant.Report, Sharp.ParseError>(Map<string, Any?>|Object)>\nrun: Function<void(int)>"
              ATTRIBUTE_LIST
                ATTRIBUTE_GROUP
                  ATTRIBUTE
                    ZVAL "Lib\\Entity"
                    ARG_LIST
                      NAMED_ARG
                        ZVAL "label"
                        ZVAL "Orders"
                      NAMED_ARG
                        ZVAL "order"
                        BINARY_OP [3]
                          ZVAL 2
                          ZVAL 3
                  ATTRIBUTE
                    ZVAL "App\\Tenant\\Searchable"
                    null
                ATTRIBUTE_GROUP
                  ATTRIBUTE
                    ZVAL "Lib\\Entity"
                    ARG_LIST
                      ZVAL null
              null
        "#}
    );
}

/// ```php
/// interface Labeled {
///     #[\Lib\Field('shown in lists')] public function label(): string;
///     #[\Lib\Entity('shown in headings')] public function title(): string;
/// }
/// trait Labeled\Defaults { #[\Lib\Entity('shown in headings')] public function title(): string { … } }
/// ```
///
/// ```php
/// #[\Lib\Field('sized')] interface Sized { #[\Lib\Field('size')] public int $size { get; } }
/// #[\Lib\Field('paid')] final class Paid { … }
/// final class Limits {
///     #[\Lib\Field('max')] public const int MAX = 3;
///     … #[\Lib\Field('twice')] static fn (int $n): int => $n * 2 …
/// }
/// ```
///
/// Spec section 1: an attribute on an interface, an interface property, an event, a constant or a lambda is where
/// php-src's grammar holds it: the 4th child of a class, the 3rd of a property group, the 2nd of a constant group and
/// the 5th of a closure.
#[test]
fn attributes_on_an_interface_its_property_an_event_a_constant_and_a_lambda_lower_where_php_holds_them() {
    let files = lowered_each(
        &[
            (
                "src/App/Sized.sharp",
                "namespace App;\n\nimport Lib.Field;\n\n[Field(\"sized\")]\npublic interface Sized\n{\n    [Field(\"size\")]\n    int size { get; }\n}\n",
            ),
            (
                "src/App/Paid.sharp",
                "namespace App;\n\nimport Lib.Field;\n\n[Field(\"paid\")]\npublic event Paid(int orderId);\n",
            ),
            (
                "src/App/Limits.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic class Limits\n{\n    [Field(\"max\")]\n    public const int MAX = 3;\n\n    public Function<int(int)> twice() => [Field(\"twice\")] (int n) => n * 2;\n}\n",
            ),
        ],
        &[common::FIELD],
    );
    let attribute = |text: &str| {
        format!(
            "ATTRIBUTE_LIST\n  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Lib\\\\Field\"\n      ARG_LIST\n        ZVAL {text:?}\n"
        )
    };
    let class_attributes = |name: &str| {
        let (lowered, class) = class_in(&files, name);

        lowered.render(lowered.child(class, 3))
    };
    let (limits, _) = class_in(&files, "Limits");
    let closure = limits
        .nodes()
        .iter()
        .position(|node| node.kind == sharp_kind::SHARP_AST_CLOSURE || node.kind == sharp_kind::SHARP_AST_ARROW_FUNC)
        .expect("Limits declares a lambda") as u32;

    assert_eq!(class_attributes("Sized"), attribute("sized"));
    assert_eq!(member_in(&files, "Sized", &[0, 2]), attribute("size"));
    assert_eq!(class_attributes("Paid"), attribute("paid"));
    assert_eq!(member_in(&files, "Limits", &[0, 1]), attribute("max"));
    assert_eq!(limits.render(limits.child(closure, 4)), attribute("twice"));
}

/// ```php
/// public int $count = 0 { #[\Lib\Field("get")] get => $this->count; #[\Lib\Field("set")] set(#[\Lib\Field("value")] int $value) { $this->count = $value; } }
/// ```
///
/// Spec section 1: an accessor's attributes go on its hook, and a `param:` one on the value `set` takes, which the hook
/// then declares. An auto accessor with attributes is the hook over the storage. A static property's accessor carries
/// them on its hidden method, and a promoted parameter's `param:` ones stay on the parameter, beside the property
/// that takes its `property:` ones.
#[test]
fn an_accessor_carries_its_attributes_on_its_hook_and_a_target_picks_the_part() {
    let files = lowered_each(
        &[
            (
                "src/App/Report.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic class Report\n{\n    public int count { [Field(\"get\")] get; [param: Field(\"value\")] [Field(\"set\")] set; } = 0;\n\n    public static int total { [Field(\"read\")] get => 1; }\n\n    public Report([param: Field(\"in\")] [property: Field(\"kept\")] public int id { get; }) { }\n}\n",
            ),
            (
                "src/App/Sized.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic interface Sized\n{\n    int size { [Field(\"measured\")] get; }\n}\n",
            ),
        ],
        &[common::FIELD],
    );

    let attribute = |text: &str| {
        format!(
            "ATTRIBUTE_LIST\n  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Lib\\\\Field\"\n      ARG_LIST\n        ZVAL {text:?}\n"
        )
    };
    let member = |path: &[u32]| member_in(&files, "Report", path);
    let hooks = [0, 1, 0, 3];

    assert_eq!(
        member(&[hooks.as_slice(), &[0, 2]].concat()),
        "PROPERTY_HOOK_SHORT_BODY\n  PROP\n    VAR\n      ZVAL \"this\"\n    ZVAL \"count\"\n"
    );
    assert_eq!(member(&[hooks.as_slice(), &[0, 4]].concat()), attribute("get"));
    assert_eq!(member(&[hooks.as_slice(), &[1, 4]].concat()), attribute("set"));
    assert_eq!(member(&[hooks.as_slice(), &[1, 0, 0, 0]].concat()), "ZVAL [1] \"int\"\n");
    assert_eq!(member(&[hooks.as_slice(), &[1, 0, 0, 3]].concat()), attribute("value"));
    assert_eq!(member(&[1, 4]), attribute("read"));
    assert_eq!(member(&[2, 2]), attribute("kept"));
    assert_eq!(member(&[3, 0, 0, 3]), attribute("in"));
    assert_eq!(member_in(&files, "Sized", &[0, 1, 0, 3, 0, 4]), attribute("measured"));
}

/// ```php
/// public int $balance = 0 { set { … } #[\Lib\Field("set")] #[\Lib\Field("will")] #[\Lib\Field("did")] }
/// #[\Lib\Field("dated")] public static function days#set(int $value) { … }
/// ```
///
/// Spec section 1: `willSet` and `didSet` run inside the `set` hook, so their attributes go on it, after its own, and
/// on a static's hidden `name#set` method. `method:` is their one target.
#[test]
fn an_observer_carries_its_attributes_on_the_set_it_runs_inside() {
    let files = lowered_each(
        &[(
            "src/App/Report.sharp",
            "namespace App;\n\nimport Lib.Field;\n\npublic class Report\n{\n    public int balance { get; [Field(\"set\")] set; [Field(\"will\")] willSet => this.touch(); [method: Field(\"did\")] didSet => this.touch(); } = 0;\n\n    public static int days { get; set; [Field(\"dated\")] didSet => Report.tick(); } = 0;\n\n    private void touch() { }\n\n    private static void tick() { }\n}\n",
        )],
        &[common::FIELD],
    );
    let attributes = |texts: &[&str]| {
        let mut list = "ATTRIBUTE_LIST\n".to_owned();
        for text in texts {
            let _ = write!(
                list,
                "  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Lib\\\\Field\"\n      ARG_LIST\n        ZVAL {text:?}\n"
            );
        }

        list
    };

    assert_eq!(member_in(&files, "Report", &[0, 1, 0, 3, 1, 4]), attributes(&["set", "will", "did"]));
    assert_eq!(member_in(&files, "Report", &[3, 4]), attributes(&["dated"]));
}

/// Spec section 1: every accessor form takes attributes. A static auto-property's accessors with attributes run as its
/// hidden methods over the storage, and a get-only auto-property's `get;` with attributes is a hook, so the property is
/// `protected(set)`, as `readonly` takes no hooks. An event's and a data case's parameters declare properties, so a
/// targeted list declares each property beside its parameter, which the constructor sets.
#[test]
fn every_accessor_form_takes_attributes_and_an_event_parameter_targets_its_part() {
    let files = lowered_each(
        &[
            (
                "src/App/Counter.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic class Counter\n{\n    public static int counter { [Field(\"counted\")] get; set; } = 0;\n\n    public string code { [Field(\"coded\")] get; }\n\n    public Counter()\n    {\n        this.code = \"c\";\n    }\n}\n",
            ),
            (
                "src/App/Settled.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic event Settled([param: Field(\"order\")] int orderId, [property: Field(\"amount\")] int amount);\n",
            ),
            (
                "src/App/Payment.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic enum Payment\n{\n    case Paid([param: Field(\"given\")] string id);\n    case Open;\n}\n",
            ),
            (
                "src/App/Tagged.sharp",
                "namespace App;\n\nimport Lib.Field;\n\npublic event Tagged([param: Field(\"tags\")] Set<string> tags);\n",
            ),
        ],
        &[common::FIELD],
    );

    let attribute = |text: &str| {
        format!(
            "ATTRIBUTE_LIST\n  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Lib\\\\Field\"\n      ARG_LIST\n        ZVAL {text:?}\n"
        )
    };
    let counter = |path: &[u32]| member_in(&files, "Counter", path);
    let settled = |path: &[u32]| member_in(&files, "Settled", path);
    let set_by_constructor = |name: &str| {
        format!("ASSIGN\n  PROP\n    VAR\n      ZVAL \"this\"\n    ZVAL {name:?}\n  VAR\n    ZVAL {name:?}\n")
    };

    assert_eq!(counter(&[1, 4]), attribute("counted"));
    assert!(counter(&[0]).starts_with("PROP_GROUP [20]\n"), "the storage is a private static");
    assert!(counter(&[3]).starts_with("PROP_GROUP [2049]\n"), "a public protected(set) property, not readonly");
    assert_eq!(counter(&[3, 1, 0, 3, 0, 4]), attribute("coded"));
    assert_eq!(settled(&[0, 2]), "null\n");
    assert_eq!(settled(&[1, 2]), attribute("amount"));
    assert_eq!(settled(&[2, 0, 0, 3]), attribute("order"));
    assert_eq!(settled(&[2, 0, 1, 3]), "null\n");
    assert_eq!(settled(&[2, 2, 0]), set_by_constructor("orderId"));
    assert_eq!(settled(&[2, 2, 1]), set_by_constructor("amount"));
    let paid = |path: &[u32]| member_in(&files, "Payment\\Paid", path);
    assert_eq!(paid(&[0, 2]), "null\n");
    assert_eq!(paid(&[1, 0, 0, 3]), attribute("given"));
    assert_eq!(paid(&[1, 2, 0]), set_by_constructor("id"));
    let tagged = |path: &[u32]| member_in(&files, "Tagged", path);
    assert_eq!(tagged(&[1, 0, 0, 3]), attribute("tags"));
    assert_eq!(
        tagged(&[1, 2, 0]),
        "ASSIGN\n  VAR\n    ZVAL \"tags\"\n  CONDITIONAL\n    CALL\n      ZVAL \"is_array\"\n      ARG_LIST\n        VAR\n          ZVAL \"tags\"\n    SHARP_TYPE_ARGS\n      NEW\n        ZVAL \"Sharp\\\\Set\"\n        ARG_LIST\n          VAR\n            ZVAL \"tags\"\n      ZVAL \"string\"\n    VAR\n      ZVAL \"tags\"\n"
    );
    assert_eq!(tagged(&[1, 2, 1]), set_by_constructor("tags"));
}

/// ```php
/// public \Sharp\Map $stock;    #[\Sharp\Crossing(['map', 'string', null])]
/// public \Sharp\Map $names;    #[\Sharp\Crossing(['map', null, null])]
/// public \Sharp\Map $counts;   #[\Sharp\Crossing(['map', 'App\Tenant\Status', null])]
/// public ?\Sharp\Map $spare;   #[\Sharp\Crossing(['map', 'string', null])]
/// public static \Sharp\Set $tags;   #[\Sharp\Crossing(['set', null])]
/// public \Sharp\Map $shelves;  #[\Sharp\Crossing(['map', 'string', ['list', ['set', null]]])]
/// public int $count;           no attribute
/// ```
///
/// A property PHP# declares a `Map` or a `Set` carries `#[\Sharp\Crossing]`, the plan the engine crosses a PHP array
/// plain PHP writes there by: an `int` key back as a `string` for a key type of `string`, a backing value back as its
/// case, and each `Map` or `Set` it holds, at any depth, crossed too.
#[test]
fn a_map_or_set_property_carries_the_plan_a_php_array_crosses_by() {
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nclass Ledger\n{\n    public Map<string, int> stock { get; set; } = [:];\n    public Map<int, string> names { get; set; } = [:];\n    public Map<Status, int> counts { get; set; } = [:];\n    public Map<string, int>? spare { get; set; } = null;\n    public static Set<string> tags { get; set; } = [];\n    public Map<string, List<Set<int>>> shelves { get; set; } = [:];\n    public int count { get; set; } = 0;\n}\n",
        &[(
            "src/App/Tenant/Status.sharp",
            "namespace App.Tenant;\n\nenum Status : string\n{\n    case Open = \"open\";\n}\n",
        )],
    );
    // The attribute list of `#[\Sharp\Crossing(plan)]`, with the plan's rendering indented under its `ARG_LIST`.
    let crossing = |plan: &str| {
        let mut attribute = String::from(
            "ATTRIBUTE_LIST\n  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Sharp\\\\Crossing\"\n      ARG_LIST\n",
        );
        for line in plan.lines() {
            attribute.push_str("        ");
            attribute.push_str(line);
            attribute.push('\n');
        }

        attribute
    };
    let map_by_string = indoc! {r#"
        ARRAY [3]
          ARRAY_ELEM
            ZVAL "map"
            null
          ARRAY_ELEM
            ZVAL "string"
            null
          ARRAY_ELEM
            ZVAL null
            null
    "#};
    let attributes: Vec<String> = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_PROP_GROUP)
        .map(|(index, _)| lowered.render(lowered.child(index as u32, 2)))
        .collect();

    assert_eq!(lowered.diagnostics(), Vec::<String>::new(), "the source lowers");
    assert_eq!(
        attributes,
        [
            crossing(map_by_string),
            crossing(indoc! {r#"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL "map"
                    null
                  ARRAY_ELEM
                    ZVAL null
                    null
                  ARRAY_ELEM
                    ZVAL null
                    null
            "#}),
            crossing(indoc! {r#"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL "map"
                    null
                  ARRAY_ELEM
                    ZVAL "App\\Tenant\\Status"
                    null
                  ARRAY_ELEM
                    ZVAL null
                    null
            "#}),
            crossing(map_by_string),
            crossing(indoc! {r#"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL "set"
                    null
                  ARRAY_ELEM
                    ZVAL null
                    null
            "#}),
            crossing(indoc! {r#"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL "map"
                    null
                  ARRAY_ELEM
                    ZVAL "string"
                    null
                  ARRAY_ELEM
                    ARRAY [3]
                      ARRAY_ELEM
                        ZVAL "list"
                        null
                      ARRAY_ELEM
                        ARRAY [3]
                          ARRAY_ELEM
                            ZVAL "set"
                            null
                          ARRAY_ELEM
                            ZVAL null
                            null
                        null
                    null
            "#}),
            "null\n".to_string(),
        ]
    );
}

/// ```php
/// ```php
/// public \Sharp\Map $mixed;   #[\Sharp\Crossing(['map', null, null])]
/// public \Sharp\Map $listed;  #[\Sharp\Crossing(['map', null, null], false)]
/// public mixed $loose;        #[\Sharp\Crossing(null)]
/// public iterable $shelved;   #[\Sharp\Crossing(null)]
/// public mixed $held;         #[\Sharp\Crossing(null)]
/// public \Sharp\Map $anyValues;  #[\Sharp\Crossing(['map', 'string', false])]
/// ```
///
/// Plain PHP reads a property whose type can hold a `Map` or a `Set` with each one as its PHP array, spec section 12, so
/// an `Any?`, an `Iterable` or a type parameter carries `#[\Sharp\Crossing]` with no plan, since nothing it holds
/// crosses back. A `Map` keyed by `int|string` reads as its PHP array too, which throws when it runs if two of its keys
/// are one PHP array key. A `Map` keyed by a type no PHP array holds, as `List<int>`, crosses in by its plan, and its
/// `false` keeps it the object plain PHP reads. A plan's part that may hold a `Map` no plan rebuilds, as the values of a
/// `Map<string, Any>` may, is false, so the engine keeps the object a plain PHP reference to the property holds.
#[test]
fn a_property_that_can_hold_a_map_carries_whether_plain_php_reads_its_array() {
    let lowered = Lowered::new(
        "namespace App.Tenant;\n\nclass Ledger<T>\n{\n    public Map<int|string, int> mixed { get; set; } = [:];\n    public Map<List<int>, int> listed { get; set; } = [:];\n    public Any? loose { get; set; } = null;\n    public Iterable<Map<string, int>> shelved { get; set; } = [[\"s\": 1]];\n    public T? held { get; set; } = null;\n    public Map<string, Any> anyValues { get; set; } = [:];\n}\n",
    );
    let attributes: Vec<String> = lowered
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_PROP_GROUP)
        .map(|(index, _)| lowered.render(lowered.child(index as u32, 2)))
        .collect();

    // The attribute list of `#[\Sharp\Crossing(arguments)]`, with the arguments' rendering indented under its `ARG_LIST`.
    let crossing = |arguments: &str| {
        let mut attribute = String::from(
            "ATTRIBUTE_LIST\n  ATTRIBUTE_GROUP\n    ATTRIBUTE\n      ZVAL \"Sharp\\\\Crossing\"\n      ARG_LIST\n",
        );
        for line in arguments.lines() {
            attribute.push_str("        ");
            attribute.push_str(line);
            attribute.push('\n');
        }

        attribute
    };
    let unplanned = crossing("ZVAL null\n");
    let keyed = indoc! {r#"
        ARRAY [3]
          ARRAY_ELEM
            ZVAL "map"
            null
          ARRAY_ELEM
            ZVAL null
            null
          ARRAY_ELEM
            ZVAL null
            null
    "#};

    assert_eq!(lowered.diagnostics(), Vec::<String>::new(), "the source lowers");
    assert_eq!(
        attributes,
        [
            crossing(keyed),
            crossing(&format!("{keyed}ZVAL false\n")),
            unplanned.clone(),
            unplanned.clone(),
            unplanned,
            crossing(indoc! {r#"
                ARRAY [3]
                  ARRAY_ELEM
                    ZVAL "map"
                    null
                  ARRAY_ELEM
                    ZVAL "string"
                    null
                  ARRAY_ELEM
                    ZVAL false
                    null
            "#}),
        ]
    );
}

/// `Lib\Calc`, a plain PHP class whose methods take and give PHP arrays and closures that take them.
const ARRAYS: (&str, &str) = (
    "src/Lib/Calc.php",
    "<?php namespace Lib; final class Calc {
        public static function total(?array $items): int { return 0; }
        public static function sum(array ...$items): int { return 0; }
        /** @param array<int, string> $items */
        public static function sort(array &$items): void {}
        /** @param-out array<int, string> $value */
        public static function fill(&$value): void {}
        /** @param-out int $value */
        public static function bump(&$value): void {}
        /** @return array<int, string> */
        public static function names(): array { return []; }
        /** @return \\Closure(array $items, array ...$rest): int */
        public static function counter(): \\Closure { return fn (array $items, array ...$rest): int => 0; }
        public static function plain(): \\Closure { return fn () => 0; }
    }",
);

/// The `extern` line that states the type of the function `Calc.counter` gives (spec section 21).
const COUNTER_LINE: (&str, &str) = (
    "src/Stubs/Calc.sharp",
    "namespace Stubs;\n\nimport Lib.Calc;\n\nextern Function<int(Map<int, string>)> Calc.counter() uses none;\n",
);

/// The `extern` line of `Lib\Doubler`, whose `__invoke` takes an array.
const DOUBLER_LINE: (&str, &str) =
    ("src/Stubs/Doubler.sharp", "namespace Stubs;\n\nimport Lib.Doubler;\n\nextern Doubler uses none;\n");

/// The statements of `run` at `positions` in `code`, lowered beside `ARRAYS` and the `library` files.
fn statements_at(code: &str, library: &[(&str, &str)], positions: std::ops::Range<u32>) -> Vec<String> {
    let files: Vec<(&str, &str)> = std::iter::once(ARRAYS).chain(library.iter().copied()).collect();
    let lowered = Lowered::with(code, &files);
    let body = lowered.child(lowered.method_named("run"), 2);

    positions.map(|position| lowered.render(lowered.child(body, position))).collect()
}

/// ```php
/// \Lib\Hooks::add_action('deleted_post', $handler, priority: 10, accepted_args: 1);
/// \Lib\Hooks::add_action('save_post', $handler, 20, accepted_args: 1);
/// \Lib\Hooks::add_action('init', $handler, 30, 2);
/// ```
///
/// Spec section 23: a call that leaves out a parameter its `extern` line gives a default passes that default to plain
/// PHP, by the name plain PHP declares, whatever default plain PHP declares, and a function value goes into a
/// `callable` parameter as the closure it holds.
#[test]
fn a_call_passes_the_default_an_extern_line_states_for_each_parameter_it_leaves_out() {
    let hooks = (
        "src/Lib/Hooks.php",
        "<?php namespace Lib; final class Hooks { public static function add_action(string $hook_name, callable $callback, int $priority, int $accepted_args = 5): bool { return true; } }",
    );
    let stubs = (
        "src/Stubs/Hooks.sharp",
        "namespace Stubs;\n\nimport Lib.Hooks;\n\nextern bool Hooks.add_action(string hookName, callable callback, int priority = 10, int acceptedArgs = 1) uses none;\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Hooks;\n\nclass Report\n{\n    public void run(Function<void(int)> handler)\n    {\n        Hooks.add_action(\"deleted_post\", handler);\n        Hooks.add_action(\"save_post\", handler, 20);\n        Hooks.add_action(\"init\", handler, 30, 2);\n    }\n}\n";

    assert_eq!(
        statements_at(code, &[hooks, stubs], 0..3),
        [
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Hooks"
                  ZVAL "add_action"
                  ARG_LIST
                    ZVAL "deleted_post"
                    VAR
                      ZVAL "handler"
                    NAMED_ARG
                      ZVAL "priority"
                      ZVAL 10
                    NAMED_ARG
                      ZVAL "accepted_args"
                      ZVAL 1
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Hooks"
                  ZVAL "add_action"
                  ARG_LIST
                    ZVAL "save_post"
                    VAR
                      ZVAL "handler"
                    ZVAL 20
                    NAMED_ARG
                      ZVAL "accepted_args"
                      ZVAL 1
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Hooks"
                  ZVAL "add_action"
                  ARG_LIST
                    ZVAL "init"
                    VAR
                      ZVAL "handler"
                    ZVAL 30
                    ZVAL 2
            "#},
        ]
    );
}

/// ```php
/// $url = \Lib\Routing\route($name->value);
/// return $url . \Lib\Routing\label($maybe?->value) . \Lib\Routing\keep($name);
/// ```
///
/// Spec section 23: a backed case goes into a plain PHP parameter that natively declares only scalars as its value,
/// read with `?->` when it may be null, as the parameter its `extern` line states takes the case. A parameter that
/// declares no type takes the case itself.
#[test]
fn a_backed_case_goes_into_a_scalar_plain_php_parameter_as_its_value() {
    let routing = (
        "src/Lib/Routing/functions.php",
        "<?php namespace Lib\\Routing; function route(string $name): string { return $name; } function label(?string $name): string { return (string) $name; } function keep($name): string { return 'kept'; }",
    );
    let stubs = (
        "src/Stubs/Routing.sharp",
        "namespace Stubs;\n\nimport App.Tenant.RouteName;\nimport Lib.Routing;\n\nextern string Routing.route(RouteName name) uses none;\nextern string Routing.label(RouteName? name) uses none;\nextern string Routing.keep(RouteName name) uses none;\n",
    );
    let route_name = (
        "src/App/Tenant/RouteName.sharp",
        "namespace App.Tenant;\n\npublic enum RouteName : string\n{\n    case Checkout = \"checkout\";\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Routing;\n\nclass Report\n{\n    public string run(RouteName name, RouteName? maybe)\n    {\n        string url = Routing.route(name);\n        return url + Routing.label(maybe) + Routing.keep(name);\n    }\n}\n";

    assert_eq!(
        statements_at(code, &[routing, stubs, route_name], 0..2),
        [
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "url"
                  VERIFY_TYPE_ARGS
                    CALL
                      ZVAL "Lib\\Routing\\route"
                      ARG_LIST
                        PROP
                          VAR
                            ZVAL "name"
                          ZVAL "value"
                    ZVAL "string"
                    ZVAL "Lib\\Routing\\route()"
            "#},
            indoc! {r#"
                RETURN
                  BINARY_OP [8]
                    BINARY_OP [8]
                      VAR
                        ZVAL "url"
                      VERIFY_TYPE_ARGS
                        CALL
                          ZVAL "Lib\\Routing\\label"
                          ARG_LIST
                            NULLSAFE_PROP
                              VAR
                                ZVAL "maybe"
                              ZVAL "value"
                        ZVAL "string"
                        ZVAL "Lib\\Routing\\label()"
                    VERIFY_TYPE_ARGS
                      CALL
                        ZVAL "Lib\\Routing\\keep"
                        ARG_LIST
                          VAR
                            ZVAL "name"
                      ZVAL "string"
                      ZVAL "Lib\\Routing\\keep()"
            "#},
        ]
    );
}

/// ```php
/// \Lib\Calc::sum(\Sharp\Internal\arrayOf($stock), extra: \Sharp\Internal\arrayOf($stock));
/// ```
///
/// Spec section 16: a named argument that matches no other parameter of a plain PHP method fills its `...` parameter,
/// so a `Map` goes in under its name as its PHP array, as it goes in by position.
#[test]
fn a_map_named_into_a_plain_php_variadic_goes_in_as_its_php_array() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<string, int> stock = this.stock();\n        return Calc.sum(stock, extra: stock);\n    }\n\n    private Map<string, int> stock() => [:];\n}\n";

    assert_eq!(
        statements_at(code, &[], 1..2),
        [indoc! {r#"
            RETURN
              STATIC_CALL
                ZVAL "Lib\\Calc"
                ZVAL "sum"
                ARG_LIST
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
                  NAMED_ARG
                    ZVAL "extra"
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "stock"
        "#}]
    );
}

/// ```php
/// $typed = $gadget->label(...);
/// $held = $gadget->format;
/// ```
///
/// A plain PHP class's method is the value of a read of its name, where the class also declares a property of that
/// name, when the code takes the read as a function the property's type does not fit, spec section 14.3. The engine
/// would read the property, so the read is PHP's first-class callable. A property whose type fits keeps the read.
#[test]
fn a_plain_php_method_of_a_property_s_name_read_as_a_function_is_a_first_class_callable() {
    let gadget = (
        "src/Lib/Gadget.php",
        "<?php\n\nnamespace Lib;\n\nfinal class Gadget\n{\n    public string $label = 'gadget';\n\n    /** @var Closure(string): string */\n    public \\Closure $format;\n\n    public function label(string $prefix): string\n    {\n        return $prefix . $this->label;\n    }\n\n    public function format(string $text): string\n    {\n        return $text;\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Gadget;\nextern Gadget.label uses none;\n\nclass Report\n{\n    public string run(Gadget gadget)\n    {\n        Function<string(string)> typed = gadget.label;\n        Function<string(string)> held = gadget.format;\n        return typed(\"a\") + held(\"b\");\n    }\n}\n";

    assert_eq!(
        statements_at(code, &[gadget], 0..2),
        [
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "typed"
                  VERIFY_TYPE_ARGS
                    METHOD_CALL
                      VAR
                        ZVAL "gadget"
                      ZVAL "label"
                      CALLABLE_CONVERT
                    ZVAL "Function<string(string)>"
                    ZVAL "Lib\\Gadget::label()"
            "#},
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "held"
                  PROP
                    VAR
                      ZVAL "gadget"
                    ZVAL "format"
            "#},
        ]
    );
}

/// ```php
/// $owner = $this->owner;
/// $relation = $this->owner(...);
/// ```
///
/// A PHP# class whose plain PHP parent defines `__get`, as a PHP# Eloquent model is, has the properties the parent's
/// `@property` lines declare, spec section 14.3, so a read of its own method's name reads such a property, and takes
/// the method where the code takes a function.
#[test]
fn a_read_of_a_property_a_plain_php_parent_declares_reads_the_property() {
    let model = (
        "src/Lib/Model.php",
        "<?php\n\nnamespace Lib;\n\n/** @property-read mixed $owner */\nabstract class Model\n{\n    public function __get(string $name): mixed\n    {\n        return $name;\n    }\n\n    public static function measure(string $text): int\n    {\n        return strlen($text);\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Model;\n\nclass Row : Model\n{\n    public Row() : super() { }\n\n    public string owner() => \"relation\";\n\n    public int run()\n    {\n        const owner = this.owner;\n        Function<string()> relation = this.owner;\n        return Model.measure(relation()) + (owner is string ? 1 : 0);\n    }\n}\n";
    let lowered = Lowered::with(code, &[model]);
    let run = member_in(std::slice::from_ref(&lowered), "Row", &[2, 2]);

    assert_eq!(
        run,
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "owner"
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "owner"
              ASSIGN
                VAR
                  ZVAL "relation"
                METHOD_CALL
                  VAR
                    ZVAL "this"
                  ZVAL "owner"
                  CALLABLE_CONVERT
              RETURN
                BINARY_OP [1]
                  STATIC_CALL
                    ZVAL "Lib\\Model"
                    ZVAL "measure"
                    ARG_LIST
                      CALL
                        VAR
                          ZVAL "relation"
                        ARG_LIST
                  CONDITIONAL [1]
                    CALL
                      ZVAL "is_string"
                      ARG_LIST
                        VAR
                          ZVAL "owner"
                    ZVAL 1
                    ZVAL 0
        "#}
    );
}

/// ```php
/// $this->__set('total_cents', $value#1 = 5) ?? $value#1;
/// $this->__set('email', $value#1 = 'a@b.co') ?? $value#1;
/// ```
///
/// An `extern` property with `set` writes what plain PHP's `__set` stores, spec section 14.3, and reads what `__get`
/// gives, under the key `[Key("…")]` names, so `totalCents` reaches the column `total_cents`. Each is a call of
/// `__get` or `__set`, so no member the class declares takes the write.
#[test]
fn an_extern_property_reaches_get_and_set_under_its_key() {
    let model = (
        "src/Lib/Model.php",
        "<?php\n\nnamespace Lib;\n\nabstract class Model\n{\n    /** @var array<string, mixed> */\n    private array $attributes = [];\n\n    public function __get(string $key): mixed\n    {\n        return $this->attributes[$key] ?? null;\n    }\n\n    public function __set(string $key, mixed $value): void\n    {\n        $this->attributes[$key] = $value;\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Model;\n\nclass Row : Model\n{\n    [Key(\"total_cents\")]\n    public extern int totalCents { get; set; }\n\n    public extern string email { get; set; }\n\n    public Row() : super() { }\n\n    public void run()\n    {\n        this.totalCents = 5;\n        this.email = \"a@b.co\";\n    }\n\n    public int total() => this.totalCents;\n}\n";
    let lowered = Lowered::with(code, &[model, KEY]);

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              COALESCE
                METHOD_CALL
                  VAR
                    ZVAL "this"
                  ZVAL "__set"
                  ARG_LIST
                    ZVAL "total_cents"
                    ASSIGN
                      VAR
                        ZVAL "value#1"
                      ZVAL 5
                VAR
                  ZVAL "value#1"
              COALESCE
                METHOD_CALL
                  VAR
                    ZVAL "this"
                  ZVAL "__set"
                  ARG_LIST
                    ZVAL "email"
                    ASSIGN
                      VAR
                        ZVAL "value#1"
                      ZVAL "a@b.co"
                VAR
                  ZVAL "value#1"
        "#}
    );
    assert_eq!(
        lowered.body_of("total"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "this"
                      ZVAL "__get"
                      ARG_LIST
                        ZVAL "total_cents"
                    ZVAL null
                    ZVAL ""
                    ZVAL "int"
                    ZVAL "App.Tenant.Row.totalCents"
        "#}
    );
}

/// ```php
/// $this->__set('total_cents', $value#1 = \Sharp\Internal\returned($this->__get('total_cents'), null, '', 'int', 'App.Tenant.Row.totalCents') + 1) ?? $value#1;
/// return ($row === null ? null : \Sharp\Internal\returned($row->__get('total_cents'), null, '', 'int', 'App.Tenant.Row.totalCents'));
/// ```
///
/// Every read of an `extern` property crosses in through `\Sharp\Internal\returned` as its declared type, spec section
/// 14.3: the read a compound assignment makes before it writes through `__set`, and a read through `?.`, which a
/// conditional tests the receiver of, since the `__get` call ends PHP's `?->` chain, spec section 14.4. So a null
/// `__get` gives for a non-null property throws `TypeError` where it enters, and only a null receiver gives null.
#[test]
fn an_extern_property_read_through_a_compound_assignment_or_a_null_safe_access_crosses_in() {
    let model = (
        "src/Lib/Model.php",
        "<?php\n\nnamespace Lib;\n\nabstract class Model\n{\n    /** @var array<string, mixed> */\n    private array $attributes = [];\n\n    public function __get(string $key): mixed\n    {\n        return $this->attributes[$key] ?? null;\n    }\n\n    public function __set(string $key, mixed $value): void\n    {\n        $this->attributes[$key] = $value;\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Model;\n\nclass Row : Model\n{\n    [Key(\"total_cents\")]\n    public extern int totalCents { get; set; }\n\n    public Row() : super() { }\n\n    public void run()\n    {\n        this.totalCents += 1;\n    }\n\n    public static int? total(Row? row) => row?.totalCents;\n}\n";
    let lowered = Lowered::with(code, &[model, KEY]);
    let returned = "ZVAL \"Sharp\\\\Internal\\\\returned\"";

    for body in [lowered.body(), lowered.body_of("total")] {
        assert_eq!(body.matches(returned).count(), 1, "{body}");
        assert_eq!(body.matches("ZVAL \"__get\"").count(), 1, "{body}");
        assert!(body.contains("ZVAL \"int\""), "{body}");
    }
    assert!(lowered.body().contains("ZVAL \"__set\""), "{}", lowered.body());
    let total = lowered.body_of("total");
    assert!(total.contains("CONDITIONAL") && !total.contains("NULLSAFE"), "{total}");
}

/// ```php
/// [${'receiver#1'} = \Sharp\Internal\returned($this->__get('counts'), null, '', 'Map<string, int>', …),
///     ${'kept#2'} = ${'receiver#1'}, \Sharp\Internal\put(${'receiver#1'}, $key, 5),
///     ${'receiver#1'} === ${'kept#2'} || ($this->__set('counts', $value#3 = ${'receiver#1'}) ?? $value#3)][2];
/// ```
///
/// A key write into an `extern` `Map` property, spec section 14.3, reads the property once through `__get` into a hidden
/// copy, writes the key into the copy, and stores the copy back through `__set`, as a write into a computed property's
/// value does in Swift. A write that changes nothing stores nothing.
#[test]
fn a_key_write_into_an_extern_map_property_changes_a_copy_that_set_stores() {
    let model = (
        "src/Lib/Model.php",
        "<?php\n\nnamespace Lib;\n\nabstract class Model\n{\n    /** @var array<string, mixed> */\n    private array $attributes = [];\n\n    public function __get(string $key): mixed\n    {\n        return $this->attributes[$key] ?? null;\n    }\n\n    public function __set(string $key, mixed $value): void\n    {\n        $this->attributes[$key] = $value;\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Model;\n\nclass Row : Model\n{\n    public extern Map<string, int> counts { get; set; }\n\n    public Row() : super() { }\n\n    public void run(string key)\n    {\n        this.counts[key] = 5;\n    }\n}\n";
    let body = Lowered::with(code, &[model]).body();

    assert_eq!(body.matches("ZVAL \"__get\"").count(), 1, "{body}");
    assert_eq!(body.matches("ZVAL \"Sharp\\\\Internal\\\\returned\"").count(), 1, "{body}");
    assert_eq!(body.matches("ZVAL \"__set\"").count(), 1, "{body}");
    assert!(body.contains("ZVAL \"receiver#1\""), "{body}");
    assert!(body.contains("ZVAL \"kept#2\""), "{body}");
}

/// An `extern` property of a PHP# class whose plain PHP parent defines `__get` is the property `__get` gives, spec
/// section 14.3: the class declares no PHP property of its name, only the hidden static `owner#extern` that holds its key
/// and its access, beside its line `$owner extern: string`, by which reflection lists it. The read calls `__get` with
/// the key inside `\Sharp\Internal\returned`, so the value crosses in as the declared type and is checked against it
/// where it enters PHP#, as a plain PHP call's result is, beside the method of its name.
#[test]
fn an_extern_property_is_a_hidden_static_and_its_read_calls_get_checked_where_it_enters() {
    let model = (
        "src/Lib/Model.php",
        "<?php\n\nnamespace Lib;\n\nabstract class Model\n{\n    public function __get(string $name): mixed\n    {\n        return $name;\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Model;\n\npublic class Row : Model\n{\n    public extern string owner { get; }\n\n    public Row() : super() { }\n\n    public string owner() => \"relation\";\n\n    public string run() => this.owner;\n}\n";
    let lowered = Lowered::with(code, &[model]);

    assert_eq!(
        member_in(std::slice::from_ref(&lowered), "Row", &[]),
        indoc! {r#"
            STMT_LIST
              PROP_GROUP [17]
                null
                PROP_DECL
                  PROP_ELEM
                    ZVAL "owner#extern"
                    ZVAL "owner"
                    null
                    null
                null
              METHOD [1] "__construct" @9-9
                PARAM_LIST
                null
                STMT_LIST
                null
                null
              METHOD [1] "owner" @11-11
                PARAM_LIST
                null
                STMT_LIST
                  RETURN
                    ZVAL "relation"
                SHARP_TYPE_ARGS
                  ZVAL [1] "string"
                  ZVAL "Function<string()>"
                null
              METHOD [1] "run" @13-13
                PARAM_LIST
                null
                STMT_LIST
                  RETURN
                    CALL
                      ZVAL "Sharp\\Internal\\returned"
                      ARG_LIST
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "__get"
                          ARG_LIST
                            ZVAL "owner"
                        ZVAL null
                        ZVAL ""
                        ZVAL "string"
                        ZVAL "App.Tenant.Row.owner"
                SHARP_TYPE_ARGS
                  ZVAL [1] "string"
                  ZVAL "Function<string()>"
                null
              SHARP_CLASS_METADATA
                null
                null
                null
                ZVAL "\n$owner extern: string\n__construct: Function<Any?()>\nowner: Function<string()>\nparse: Function<Sharp.Result<App.Tenant.Row, Sharp.ParseError>(Map<string, Any?>|Object)>\nrun: Function<string()>"
        "#}
    );
}

/// ```php
/// $contact = $row->contact;
/// $owner = $row->owner;
/// $relation = $row->owner(...);
/// $called = $row->owner();
/// ```
///
/// A plain PHP class that defines `__get` has the properties it reads, spec section 14.3, so a read of a name it also
/// has a method of reads the property, typed by an `@property-read` line or not. The method is the value where the code
/// takes a function, and a call calls it.
#[test]
fn a_read_of_a_plain_php_class_with_get_reads_the_property_and_takes_the_method_as_a_function() {
    let row = (
        "src/Lib/Row.php",
        "<?php\n\nnamespace Lib;\n\n/** @property-read Contact $contact */\nclass Row\n{\n    public function contact(): Contact\n    {\n        return new Contact();\n    }\n\n    public function owner(): Contact\n    {\n        return new Contact();\n    }\n\n    public function __get(string $name): mixed\n    {\n        return new Contact();\n    }\n}\n",
    );
    let contact = ("src/Lib/Contact.php", "<?php\n\nnamespace Lib;\n\nfinal class Contact\n{\n}\n");
    let code = "namespace App.Tenant;\n\nimport Lib.Contact;\nimport Lib.Row;\nextern Row.owner uses none;\n\nclass Report\n{\n    public int run(Row row)\n    {\n        const contact = row.contact;\n        const owner = row.owner;\n        Function<Contact()> relation = row.owner;\n        const called = row.owner();\n        return [contact, relation(), called].count() + (owner is Contact ? 1 : 0);\n    }\n}\n";

    assert_eq!(
        statements_at(code, &[row, contact], 0..4),
        [
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "contact"
                  PROP
                    VAR
                      ZVAL "row"
                    ZVAL "contact"
            "#},
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "owner"
                  PROP
                    VAR
                      ZVAL "row"
                    ZVAL "owner"
            "#},
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "relation"
                  VERIFY_TYPE_ARGS
                    METHOD_CALL
                      VAR
                        ZVAL "row"
                      ZVAL "owner"
                      CALLABLE_CONVERT
                    ZVAL "Function<Lib.Contact()>"
                    ZVAL "Lib\\Row::owner()"
            "#},
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "called"
                  METHOD_CALL
                    VAR
                      ZVAL "row"
                    ZVAL "owner"
                    ARG_LIST
            "#},
        ]
    );
}

/// ```php
/// return \Lib\Calc::total(\Sharp\Internal\arrayOf($stock));
/// return \Lib\Calc::sum(...\Sharp\Internal\arrayOf([$stock]));
/// ```
///
/// A `Map` keyed by a backed enum goes into a plain PHP parameter that takes `array` through
/// `\Sharp\Internal\arrayOf`, which keys it by each case's backing value, spec section 12, as the keys a PHP array
/// holds, and so does each `Map` a spread passes.
#[test]
fn a_map_keyed_by_a_backed_enum_goes_into_a_plain_php_array_with_backing_values_as_keys() {
    let level = ("src/Lib/Level.php", "<?php namespace Lib; enum Level: string { case Low = 'low'; }");
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Lib.Level;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<Level, int> stock = this.stock();\n        return Calc.total(stock);\n    }\n\n    private Map<Level, int> stock() => [Level.Low: 1];\n}\n";

    assert_eq!(
        statements_at(code, &[level], 1..2),
        [indoc! {r#"
            RETURN
              STATIC_CALL
                ZVAL "Lib\\Calc"
                ZVAL "total"
                ARG_LIST
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
        "#}]
    );
    assert_eq!(
        statements_at(&code.replace("Calc.total(stock)", "Calc.sum(...[stock])"), &[level], 1..2),
        [indoc! {r#"
            RETURN
              STATIC_CALL
                ZVAL "Lib\\Calc"
                ZVAL "sum"
                ARG_LIST
                  UNPACK
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        ARRAY [3]
                          ARRAY_ELEM
                            VAR
                              ZVAL "stock"
                            null
        "#}]
    );
}

/// ```php
/// \Lib\Calc::total(\Sharp\Internal\arrayOf($stock));
/// \Lib\Calc::total(\Sharp\Internal\arrayOf($tags));
/// \Lib\Calc::total(\Sharp\Internal\arrayOf($spare));
/// \Lib\Calc::sum(...\Sharp\Internal\arrayOf($shelves));
/// \Vendor\Csv\join(",", \Sharp\Internal\arrayOf($tags));
/// return \Lib\Calc::total(items: \Sharp\Internal\arrayOf($stock));
/// ```
///
/// A `Map` or a `Set` goes into a plain PHP parameter that takes `array` as its PHP array, spec section 12, and a `Set`
/// as the list of its elements, whether a method or a function called through its namespace takes it, as
/// `\Sharp\Internal\arrayOf` gives them. A value that is null goes in as it is, and each `Map` of a spread `List` goes
/// in as its PHP array.
#[test]
fn a_map_or_set_goes_into_a_plain_php_array_parameter_as_its_php_array() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Vendor.Csv;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<string, int> stock = this.stock();\n        Set<string> tags = this.tags();\n        Map<string, int>? spare = this.spare();\n        List<Map<string, int>> shelves = this.shelves();\n        Calc.total(stock);\n        Calc.total(tags);\n        Calc.total(spare);\n        Calc.sum(...shelves);\n        Csv.join(\",\", tags);\n        return Calc.total(items: stock);\n    }\n\n    private Map<string, int> stock() => [:];\n\n    private Set<string> tags() => [];\n\n    private Map<string, int>? spare() => null;\n\n    private List<Map<string, int>> shelves() => [];\n}\n";
    let csv = (
        "src/Vendor/Csv/functions.php",
        "<?php namespace Vendor\\Csv; function join(string $glue, array $parts): string { return implode($glue, $parts); }",
    );

    assert_eq!(
        statements_at(code, &[csv], 4..10),
        [
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "total"
                  ARG_LIST
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "stock"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "total"
                  ARG_LIST
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "tags"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "total"
                  ARG_LIST
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "spare"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "sum"
                  ARG_LIST
                    UNPACK
                      CALL
                        ZVAL "Sharp\\Internal\\arrayOf"
                        ARG_LIST
                          VAR
                            ZVAL "shelves"
            "#},
            indoc! {r#"
                VERIFY_TYPE_ARGS
                  CALL
                    ZVAL "Vendor\\Csv\\join"
                    ARG_LIST
                      ZVAL ","
                      CALL
                        ZVAL "Sharp\\Internal\\arrayOf"
                        ARG_LIST
                          VAR
                            ZVAL "tags"
                  ZVAL "string"
                  ZVAL "Vendor\\Csv\\join()"
            "#},
            indoc! {r#"
                RETURN
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "total"
                    ARG_LIST
                      NAMED_ARG
                        ZVAL "items"
                        CALL
                          ZVAL "Sharp\\Internal\\arrayOf"
                          ARG_LIST
                            VAR
                              ZVAL "stock"
            "#},
        ]
    );
}

/// ```php
/// \Lib\Calc::total(\Sharp\Internal\arrayOf($either));
/// \Lib\Calc::total(\Sharp\Internal\arrayOf($listed));
/// \Sharp\Internal\returned(\Lib\Takers::counted($stock), null, '', 'Map<string, int>', 'Lib\Takers::counted()');
/// return \Lib\Takers::kept(\Sharp\Internal\arrayOf($stock));
/// ```
///
/// A value that may be one of several collections, as `Map<string, int>|Set<string>` or `List<int>|Map<string, int>`,
/// goes into a plain PHP parameter that takes `array` as the PHP array of the one it holds, spec section 12. A plain
/// PHP type parameter takes the array as its bound does: one bounded by `\Countable` takes the `Map` itself, and one
/// without a bound takes its PHP array.
#[test]
fn a_value_that_may_be_several_collections_and_a_type_parameter_take_the_php_array_as_section_12_says() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Lib.Takers;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<string, int> stock = this.stock();\n        Set<string> tags = this.tags();\n        List<int> sizes = this.sizes();\n        let either = extra > 0 ? stock : tags;\n        let listed = extra > 0 ? sizes : stock;\n        Calc.total(either);\n        Calc.total(listed);\n        Takers.counted(stock);\n        return Takers.kept(stock);\n    }\n\n    private Map<string, int> stock() => [:];\n\n    private Set<string> tags() => [];\n\n    private List<int> sizes() => [];\n}\n";
    let takers = (
        "src/Lib/Takers.php",
        "<?php namespace Lib; final class Takers {
            /**
             * @template T of \\Countable
             * @param T $items
             * @return T
             */
            public static function counted($items) { return $items; }
            /**
             * @template T
             * @param T $items
             */
            public static function kept($items): int { return 0; }
        }",
    );

    assert_eq!(
        statements_at(code, &[takers], 5..9),
        [
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "total"
                  ARG_LIST
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "either"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "total"
                  ARG_LIST
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "listed"
            "#},
            indoc! {r#"
                CALL
                  ZVAL "Sharp\\Internal\\returned"
                  ARG_LIST
                    STATIC_CALL
                      ZVAL "Lib\\Takers"
                      ZVAL "counted"
                      ARG_LIST
                        VAR
                          ZVAL "stock"
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "Map<string, int>"
                    ZVAL null
                    ZVAL ""
                    ZVAL "Map<string, int>"
                    ZVAL "Lib\\Takers::counted()"
            "#},
            indoc! {r#"
                RETURN
                  STATIC_CALL
                    ZVAL "Lib\\Takers"
                    ZVAL "kept"
                    ARG_LIST
                      CALL
                        ZVAL "Sharp\\Internal\\arrayOf"
                        ARG_LIST
                          VAR
                            ZVAL "stock"
                      SHARP_TYPE_ARGS
                        null
                        ZVAL "Map<string, int>"
            "#},
        ]
    );
}

/// ```php
/// $context->payload = \Sharp\Internal\arrayOf($stock);
/// \Lib\Context::$registry = \Sharp\Internal\arrayOf($stock);
/// $context->payloads['first'] = \Sharp\Internal\arrayOf($stock);
/// $context->counted = $stock;
/// $this->own = $stock;
/// ```
///
/// A `Map` written into a property plain PHP declares, or an element of one, goes in as the PHP array a parameter of
/// the property's type takes, spec section 12: as its PHP array where the type takes an array, and as itself where it
/// takes only objects, as `\Countable` does. A property PHP# declares keeps the `Map`.
#[test]
fn a_map_written_into_plain_php_storage_goes_in_as_a_parameter_of_the_property_s_type_takes_it() {
    let context = (
        "src/Lib/Context.php",
        "<?php namespace Lib; class Context { public array $payload = []; public static array $registry = []; public array $payloads = []; public ?\\Countable $counted = null; }",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Context;\n\nclass Report\n{\n    public Map<string, int> own { get; set; } = [:];\n\n    public void run(Context context)\n    {\n        Map<string, int> stock = this.stock();\n        context.payload = stock;\n        Context.registry = stock;\n        context.payloads[\"first\"] = stock;\n        context.counted = stock;\n        this.own = stock;\n    }\n\n    private Map<string, int> stock() => [:];\n}\n";

    assert_eq!(
        statements_at(code, &[context], 1..6),
        [
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "context"
                    ZVAL "payload"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  STATIC_PROP
                    ZVAL "Lib\\Context"
                    ZVAL "registry"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  DIM
                    PROP
                      VAR
                        ZVAL "context"
                      ZVAL "payloads"
                    ZVAL "first"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "context"
                    ZVAL "counted"
                  VAR
                    ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "own"
                  VAR
                    ZVAL "stock"
            "#},
        ]
    );
}

/// ```php
/// $this->payload = \Sharp\Internal\arrayOf($stock);
/// \App\Tenant\Job::$registry = \Sharp\Internal\arrayOf($stock);
/// $this->rows[0]['shelf'] = \Sharp\Internal\arrayOf($stock);
/// $context->kept = \is_array($renumbered#1 = $context->kept) ? \array_values($renumbered#1) : $renumbered#1;
/// $context->kept[0]['shelf'] = \Sharp\Internal\arrayOf($stock);
/// $this->payload += \Sharp\Internal\arrayOf($stock);
/// $attributes->meta = \Sharp\Internal\arrayOf($stock);
/// ```
///
/// A property a plain PHP parent declares takes a `Map` as a property its class declares does, and so does an
/// element of an element of a list it declares, which is PHP's own write, after the list is renumbered where the
/// checker reads plain PHP's `array<int, …>` as a `List`. A compound assignment takes it the same way, and so does a
/// name the class declares no property for, which its `__set` takes as its `mixed` value parameter does.
#[test]
fn a_map_written_into_a_plain_php_parent_s_or_set_s_storage_goes_in_as_its_type_takes_it() {
    let library = (
        "src/Lib/BaseJob.php",
        "<?php namespace Lib; abstract class BaseJob { public array $payload = []; public static array $registry = []; /** @var list<array<string, mixed>> */ public array $rows = []; }
        final class Context { /** @var array<int, array<string, mixed>> */ public array $kept = []; }
        final class Attributes { public function __set(string $name, mixed $value): void {} }",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Attributes;\nimport Lib.BaseJob;\nimport Lib.Context;\n\nclass Job : BaseJob\n{\n    public void run(Context context, Attributes attributes)\n    {\n        Map<string, int> stock = this.stock();\n        this.payload = stock;\n        Job.registry = stock;\n        this.rows[0][\"shelf\"] = stock;\n        context.kept[0][\"shelf\"] = stock;\n        this.payload += stock;\n        attributes.meta = stock;\n    }\n\n    private Map<string, int> stock() => [:];\n}\n";

    assert_eq!(
        statements_at(code, &[library], 1..7),
        [
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "payload"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  STATIC_PROP
                    ZVAL "App\\Tenant\\Job"
                    ZVAL "registry"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  DIM
                    DIM
                      PROP
                        VAR
                          ZVAL "this"
                        ZVAL "rows"
                      ZVAL 0
                    ZVAL "shelf"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                STMT_LIST
                  ASSIGN
                    PROP
                      VAR
                        ZVAL "context"
                      ZVAL "kept"
                    CONDITIONAL
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          ASSIGN
                            VAR
                              ZVAL "renumbered#1"
                            PROP
                              VAR
                                ZVAL "context"
                              ZVAL "kept"
                      CALL
                        ZVAL "array_values"
                        ARG_LIST
                          VAR
                            ZVAL "renumbered#1"
                      VAR
                        ZVAL "renumbered#1"
                  ASSIGN
                    DIM
                      DIM
                        PROP
                          VAR
                            ZVAL "context"
                          ZVAL "kept"
                        ZVAL 0
                      ZVAL "shelf"
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN_OP [1]
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "payload"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "attributes"
                    ZVAL "meta"
                  CALL
                    ZVAL "Sharp\\Internal\\arrayOf"
                    ARG_LIST
                      VAR
                        ZVAL "stock"
            "#},
        ]
    );
}

/// ```php
/// \Sharp\Internal\add($context->rows, \Sharp\Internal\arrayOf($stock));
/// \Sharp\ListMembers::add($context->rows, value: \Sharp\Internal\arrayOf($stock), /* type args "Any?" */);
/// \Sharp\ListMembers::insert($context->rows, index: 0, value: \Sharp\Internal\arrayOf($stock), /* type args "Any?" */);
/// ```
///
/// A `Map` a `List` member stores in a list plain PHP declares goes in as an element of it takes it, spec section 12,
/// whether the argument is positional, in the member's inline form, or named, in the call of its static method.
#[test]
fn a_map_a_method_stores_in_a_plain_php_collection_goes_in_as_its_element_takes_it() {
    let context = (
        "src/Lib/Context.php",
        "<?php namespace Lib; class Context { /** @var list<mixed> */ public array $rows = []; }",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Context;\n\nclass Report\n{\n    public void run(Context context)\n    {\n        Map<string, int> stock = this.stock();\n        context.rows.add(stock);\n        context.rows.add(value: stock);\n        context.rows.insert(index: 0, value: stock);\n    }\n\n    private Map<string, int> stock() => [:];\n}\n";
    assert_eq!(
        statements_at(code, &[context], 1..4),
        [
            indoc! {r#"
                CALL
                  ZVAL "Sharp\\Internal\\add"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "context"
                      ZVAL "rows"
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "stock"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Sharp\\ListMembers"
                  ZVAL "add"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "context"
                      ZVAL "rows"
                    NAMED_ARG
                      ZVAL "value"
                      CALL
                        ZVAL "Sharp\\Internal\\arrayOf"
                        ARG_LIST
                          VAR
                            ZVAL "stock"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Any?"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Sharp\\ListMembers"
                  ZVAL "insert"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "context"
                      ZVAL "rows"
                    NAMED_ARG
                      ZVAL "index"
                      ZVAL 0
                    NAMED_ARG
                      ZVAL "value"
                      CALL
                        ZVAL "Sharp\\Internal\\arrayOf"
                        ARG_LIST
                          VAR
                            ZVAL "stock"
                    SHARP_TYPE_ARGS
                      null
                      ZVAL "Any?"
            "#},
        ]
    );
}

/// ```php
/// $this->stock = \Sharp\Internal\returned(\Lib\Prices::all(), null, '', 'Map<string, int>', 'Lib\Prices::all()');
/// $this->names = \is_array($renumbered = \Lib\Calc::names()) ? \array_values($renumbered) : $renumbered;
/// ```
///
/// Plain PHP's array a PHP# subclass writes into a property its PHP# base declares crosses as the property's declared
/// type says, as it does into a property the class declares itself: into a `Map` as the `Map` of its entries, and into
/// a `List` renumbered.
#[test]
fn plain_php_s_array_written_into_a_php_sharp_base_s_property_crosses_as_its_type_declares() {
    let base = (
        "src/App/Tenant/Shelf.sharp",
        "namespace App.Tenant;\n\npublic abstract class Shelf\n{\n    public Map<string, int> stock { get; set; } = [:];\n\n    public List<string> names { get; set; } = [];\n}\n",
    );
    let prices = (
        "src/Lib/Prices.php",
        "<?php namespace Lib; final class Prices { /** @return array<string, int> */ public static function all(): array { return []; } }",
    );
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Lib.Prices;\n\nclass Pantry : Shelf\n{\n    public void run()\n    {\n        this.stock = Prices.all();\n        this.names = Calc.names();\n    }\n}\n";

    assert_eq!(
        statements_at(code, &[base, prices], 0..2),
        [
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "stock"
                  CALL
                    ZVAL "Sharp\\Internal\\returned"
                    ARG_LIST
                      STATIC_CALL
                        ZVAL "Lib\\Prices"
                        ZVAL "all"
                        ARG_LIST
                      ZVAL null
                      ZVAL ""
                      ZVAL "Map<string, int>"
                      ZVAL "Lib\\Prices::all()"
            "#},
            indoc! {r#"
                ASSIGN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "names"
                  VERIFY_TYPE_ARGS
                    CONDITIONAL
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          ASSIGN
                            VAR
                              ZVAL "renumbered#1"
                            STATIC_CALL
                              ZVAL "Lib\\Calc"
                              ZVAL "names"
                              ARG_LIST
                      CALL
                        ZVAL "array_values"
                        ARG_LIST
                          VAR
                            ZVAL "renumbered#1"
                      VAR
                        ZVAL "renumbered#1"
                    ZVAL "List<string>"
                    ZVAL "Lib\\Calc::names()"
            "#},
        ]
    );
}

/// ```php
/// $named = \Sharp\Internal\arrayOf($named);
/// \ksort($named);
/// $named = \is_array($named)
///     ? new \Sharp\Map(\array_merge([], ...\array_map(fn ($key, $value) => [(string) $key, $value], \array_keys($named), $named)))
///     : $named;
/// $staged = \Sharp\Internal\arrayOf($staged);
/// \ksort($staged);
/// $staged = \is_array($staged)
///     ? new \Sharp\Map(\array_merge([], ...\array_map(fn ($key, $value) => [\Lib\Status::from((string) $key), $value], \array_keys($staged), $staged)))
///     : $staged;
/// ```
///
/// A local declared with `let` that holds a `Map` has the one type the checker inferred for it, its first value's
/// made general, so it goes into `ksort`'s reference parameter as a typed local does: as its PHP array, keyed by a
/// backed enum's values, and back as the `Map` of what `ksort` wrote, each key made the `string` or the case of that
/// type again, as a literal's own keys, `"5"` or `Status.Open|Status.Shut`, would not say.
#[test]
fn a_let_local_crosses_into_and_back_from_a_plain_php_reference_parameter() {
    let code = "namespace Sharp;\n\nimport Lib.Status;\n\nclass Report\n{\n    public int run()\n    {\n        let named = [\"tea\": 2, \"5\": 1];\n        let staged = [Status.Open: 1, Status.Shut: 2];\n        global.ksort(named);\n        global.ksort(staged);\n        return named.count() + staged.count();\n    }\n}\n";
    let status =
        ("src/Lib/Status.php", "<?php namespace Lib; enum Status: string { case Open = 'open'; case Shut = 'shut'; }");
    let lowered = Lowered(common::checked(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Report.sharp",
        code,
        &[status],
        lower,
    ));
    let body = lowered.child(lowered.method_named("run"), 2);

    // Each call passes the local as its PHP array, then makes what `ksort` wrote the `Map` again: with each `int` key
    // back as its `string`, or each backing value back as its `Lib\Status` case.
    let statements: Vec<String> = (2..4).map(|position| lowered.render(lowered.child(body, position))).collect();
    for (statement, (name, key, types)) in statements.iter().zip([
        ("named", "CAST [6]", "string, int"),
        ("staged", "STATIC_CALL\n                              ZVAL \"Lib\\\\Status\"", "Lib.Status, int"),
    ]) {
        assert!(
            statement.starts_with(&formatdoc! {r#"
                STMT_LIST
                  ASSIGN
                    VAR
                      ZVAL "{name}"
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "{name}"
                  CALL
                    ZVAL "ksort"
                    ARG_LIST
                      VAR
                        ZVAL "{name}"
                  ASSIGN
                    VAR
                      ZVAL "{name}"
                    CONDITIONAL
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          VAR
                            ZVAL "{name}"
                      SHARP_TYPE_ARGS
                        NEW
                          ZVAL "Sharp\\Map"
            "#}),
            "{statement}"
        );
        assert!(statement.contains(&format!("ARRAY_ELEM\n                            {key}")), "{statement}");
        assert!(statement.contains(&format!("ZVAL \"{types}\"")), "{statement}");
    }
}

/// ```php
/// $sorted = \Sharp\Internal\arrayOf($sorted);
/// \Lib\Calc::sort($sorted);
/// $sorted = \is_array($sorted) ? \Sharp\Map::from($sorted, 'int, string') : $sorted;
/// $filled = \Sharp\Internal\arrayOf($filled);
/// \Lib\Calc::fill($filled);
/// $filled = \is_array($filled) ? \Sharp\Map::from($filled, 'int, string') : $filled;
/// \Lib\Calc::bump($count);
/// ```
///
/// A typed local that holds a `Map` or a `Set` goes into a plain PHP reference parameter and comes back as the object
/// of what plain PHP wrote there: as its PHP array first where the parameter takes an array, as `array` and an
/// untyped one do, and as itself otherwise. A local of any other type goes in as it is.
#[test]
fn a_typed_local_crosses_into_and_back_from_a_plain_php_reference_parameter() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<int, string> sorted = this.names();\n        Map<int, string> filled = this.names();\n        int count = 0;\n        Calc.sort(sorted);\n        Calc.fill(filled);\n        Calc.bump(count);\n        return count;\n    }\n\n    private Map<int, string> names() => [:];\n}\n";

    assert_eq!(
        statements_at(code, &[], 3..6),
        [
            indoc! {r#"
                STMT_LIST
                  ASSIGN
                    VAR
                      ZVAL "sorted"
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "sorted"
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "sort"
                    ARG_LIST
                      VAR
                        ZVAL "sorted"
                  ASSIGN
                    VAR
                      ZVAL "sorted"
                    CONDITIONAL
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          VAR
                            ZVAL "sorted"
                      STATIC_CALL
                        ZVAL "Sharp\\Map"
                        ZVAL "from"
                        ARG_LIST
                          VAR
                            ZVAL "sorted"
                          ZVAL "int, string"
                      VAR
                        ZVAL "sorted"
            "#},
            indoc! {r#"
                STMT_LIST
                  ASSIGN
                    VAR
                      ZVAL "filled"
                    CALL
                      ZVAL "Sharp\\Internal\\arrayOf"
                      ARG_LIST
                        VAR
                          ZVAL "filled"
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "fill"
                    ARG_LIST
                      VAR
                        ZVAL "filled"
                  ASSIGN
                    VAR
                      ZVAL "filled"
                    CONDITIONAL
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          VAR
                            ZVAL "filled"
                      STATIC_CALL
                        ZVAL "Sharp\\Map"
                        ZVAL "from"
                        ARG_LIST
                          VAR
                            ZVAL "filled"
                          ZVAL "int, string"
                      VAR
                        ZVAL "filled"
            "#},
            indoc! {r#"
                STATIC_CALL
                  ZVAL "Lib\\Calc"
                  ZVAL "bump"
                  ARG_LIST
                    VAR
                      ZVAL "count"
            "#},
        ]
    );
}

/// ```php
/// $count(\Sharp\Internal\arrayOf($names, $count));
/// $doubler(\Sharp\Internal\arrayOf($names));
/// ```
///
/// A call of a closure a local holds crosses each `Map` by the parameters of the closure's signature, as a call of a
/// plain PHP method does, once the `extern` line of the call that gives it states its type (spec section 21).
/// `\Sharp\Internal\arrayOf` reads the closure, and keeps the object for a closure of PHP#, spec section 12. A plain
/// PHP object a local holds crosses each by its `__invoke`.
#[test]
fn a_call_of_a_plain_php_callable_a_local_holds_crosses_each_map_by_its_parameters() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Lib.Doubler;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<int, string> names = this.names();\n        const count = Calc.counter();\n        const doubler = new Doubler();\n        count(names);\n        doubler(names);\n        return 0;\n    }\n\n    private Map<int, string> names() => [:];\n}\n";
    let doubler = (
        "src/Lib/Doubler.php",
        "<?php namespace Lib; final class Doubler { public function __invoke(array $items): int { return 0; } }",
    );
    // The tree of `\Sharp\Internal\arrayOf($names, $local)`, or of `\Sharp\Internal\arrayOf($names)` without a local.
    let crossed = |local: Option<&str>| {
        let receiver = local.map_or(String::new(), |local| format!("    VAR\n      ZVAL \"{local}\"\n"));

        format!("CALL\n  ZVAL \"Sharp\\\\Internal\\\\arrayOf\"\n  ARG_LIST\n    VAR\n      ZVAL \"names\"\n{receiver}")
    };
    let counted = crossed(Some("count"));
    // The tree of `$local(…)` with `arguments`, each a rendered node, below its `ARG_LIST`.
    let called = |local: &str, arguments: &[&str]| {
        let mut call = format!("CALL\n  VAR\n    ZVAL \"{local}\"\n  ARG_LIST\n");
        for argument in arguments {
            call.push_str(&nested(argument, 2));
        }

        call
    };

    assert_eq!(
        statements_at(code, &[doubler, COUNTER_LINE, DOUBLER_LINE], 3..5),
        [called("count", &[&counted]), called("doubler", &[&crossed(None)])]
    );
}

/// ```php
/// ($function#1 = \Lib\Calc::counter())(\Sharp\Internal\arrayOf($names, $function#1));
/// ```
///
/// A call of any other expression that gives a closure holds the closure first, so `\Sharp\Internal\arrayOf` reads it
/// as it reads a closure a local holds, spec section 12. The `extern` line of `Calc.counter` states the function's
/// type, which a call of it needs (spec section 21).
#[test]
fn a_call_of_a_closure_an_expression_gives_holds_it_for_each_map_it_crosses() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\n\nclass Report\n{\n    public int run(int extra)\n    {\n        Map<int, string> names = this.names();\n        Calc.counter()(names);\n        return 0;\n    }\n\n    private Map<int, string> names() => [:];\n}\n";

    assert_eq!(
        statements_at(code, &[COUNTER_LINE], 1..2),
        [indoc! {r#"
            CALL
              ASSIGN
                VAR
                  ZVAL "function#1"
                VERIFY_TYPE_ARGS
                  STATIC_CALL
                    ZVAL "Lib\\Calc"
                    ZVAL "counter"
                    ARG_LIST
                  ZVAL "Function<int(Map<int, string>)>"
                  ZVAL "Lib\\Calc::counter()"
              ARG_LIST
                CALL
                  ZVAL "Sharp\\Internal\\arrayOf"
                  ARG_LIST
                    VAR
                      ZVAL "names"
                    VAR
                      ZVAL "function#1"
        "#}]
    );
}

/// `tree`, a rendered node, as it renders `levels` below its parent.
fn nested(tree: &str, levels: usize) -> String {
    let mut nested = String::new();
    for line in tree.lines() {
        nested.push_str(&"  ".repeat(levels));
        nested.push_str(line);
        nested.push('\n');
    }

    nested
}

/// ```php
/// $levels = \is_array($levels) ? new \Sharp\Map<Lib.Level, int>(\array_merge([], ...\array_map(fn ($key#1, $value#2) => [\Lib\Level::from($key#1), $value#2], \array_keys($levels), $levels))) : $levels;
/// $names = \Sharp\Internal\returned(\Lib\Calc::names(), null, '', 'Map<int, string>', 'Lib\Calc::names()');
/// return \Sharp\Internal\returned(\Lib\Calc::names(), null, '', 'Map<int, string>', 'Lib\Calc::names()');
/// ```
///
/// A value plain PHP gives enters PHP# with each `Map` it holds made the object, spec section 12: a parameter, a typed
/// local and a `return`. A call's result is made the object and checked in `\Sharp\Internal\returned`. A `Map` keyed by
/// an `int`-backed enum takes each backing value back as its case as it is, where a `string`-backed one casts it first,
/// as `a_backed_enum_key_beside_a_map_spread_goes_in_as_its_case` shows.
#[test]
fn a_value_plain_php_gives_enters_php_sharp_as_the_object() {
    let code = "namespace App.Tenant;\n\nimport Lib.Calc;\nimport Lib.Level;\n\nclass Report\n{\n    public Map<int, string> run(Map<Level, int> levels)\n    {\n        Map<int, string> names = Calc.names();\n        return Calc.names();\n    }\n}\n";
    let level = ("src/Lib/Level.php", "<?php namespace Lib; enum Level: int { case Low = 1; }");
    let crossing = indoc! {r#"
        CALL
          ZVAL "Sharp\\Internal\\returned"
          ARG_LIST
            STATIC_CALL
              ZVAL "Lib\\Calc"
              ZVAL "names"
              ARG_LIST
            ZVAL null
            ZVAL ""
            ZVAL "Map<int, string>"
            ZVAL "Lib\\Calc::names()"
    "#};

    assert_eq!(
        statements_at(code, &[level], 0..3),
        [
            indoc! {r#"
                ASSIGN
                  VAR
                    ZVAL "levels"
                  CONDITIONAL
                    CALL
                      ZVAL "is_array"
                      ARG_LIST
                        VAR
                          ZVAL "levels"
                    SHARP_TYPE_ARGS
                      NEW
                        ZVAL "Sharp\\Map"
                        ARG_LIST
                          CALL
                            ZVAL "array_merge"
                            ARG_LIST
                              ARRAY [3]
                              UNPACK
                                CALL
                                  ZVAL "array_map"
                                  ARG_LIST
                                    ARROW_FUNC "" @8-8
                                      PARAM_LIST
                                        PARAM
                                          null
                                          ZVAL "key#1"
                                          null
                                          null
                                          null
                                          null
                                        PARAM
                                          null
                                          ZVAL "value#2"
                                          null
                                          null
                                          null
                                          null
                                      null
                                      ARRAY [3]
                                        ARRAY_ELEM
                                          STATIC_CALL
                                            ZVAL "Lib\\Level"
                                            ZVAL "from"
                                            ARG_LIST
                                              VAR
                                                ZVAL "key#1"
                                          null
                                        ARRAY_ELEM
                                          VAR
                                            ZVAL "value#2"
                                          null
                                      null
                                      null
                                    CALL
                                      ZVAL "array_keys"
                                      ARG_LIST
                                        VAR
                                          ZVAL "levels"
                                    VAR
                                      ZVAL "levels"
                      ZVAL "Lib.Level, int"
                    VAR
                      ZVAL "levels"
            "#}
            .to_owned(),
            format!("ASSIGN\n  VAR\n    ZVAL \"names\"\n{}", nested(crossing, 1)),
            format!("RETURN\n{}", nested(crossing, 1)),
        ]
    );
}

/// ```php
/// $a = $extra instanceof \Lib\Calc; $b = \is_int($extra); $c = \is_string($extra);
/// $d = (${'match#1'} = $this->total()) instanceof \Lib\Calc;
/// ```
///
/// A class is tested with `instanceof` on its full name, and a built-in type with the global `is_` function the
/// engine compiles to `TYPE_CHECK`. A value that is not a local or a parameter is tested through a variable PHP#
/// cannot name, so the analyzer never narrows a property.
#[test]
fn is_without_a_name_is_instanceof_or_a_type_check() {
    assert_eq!(
        child_body(
            "Calc|int|string run(Calc|int|string extra)",
            "        const a = extra is Calc;\n        const b = extra is int;\n        const c = extra is string;\n        const d = this.total() is Calc;\n        return extra;\n",
            "<?php namespace App\\Tenant { class Base { public function total(): ?object { return null; } } } namespace Lib { final class Calc {} }",
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                INSTANCEOF
                  VAR
                    ZVAL "extra"
                  ZVAL "Lib\\Calc"
              ASSIGN
                VAR
                  ZVAL "b"
                CALL
                  ZVAL "is_int"
                  ARG_LIST
                    VAR
                      ZVAL "extra"
              ASSIGN
                VAR
                  ZVAL "c"
                CALL
                  ZVAL "is_string"
                  ARG_LIST
                    VAR
                      ZVAL "extra"
              ASSIGN
                VAR
                  ZVAL "d"
                INSTANCEOF
                  ASSIGN
                    VAR
                      ZVAL "match#1"
                    METHOD_CALL
                      VAR
                        ZVAL "this"
                      ZVAL "total"
                      ARG_LIST
                  ZVAL "Lib\\Calc"
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// if (($calc = $extra) instanceof \Lib\Calc) { return 1; }
/// if (!\is_int($count = $extra)) { return 0; }
/// return $count;
/// ```
///
/// A pattern's variable is assigned the tested value before the test. The binder lets code read it only where the
/// test holds, so the assignment is never seen where it fails.
#[test]
fn is_with_a_name_assigns_the_name_before_the_test() {
    assert_eq!(
        body_in(
            "int run(Calc|int|string extra)",
            "        if (extra is Calc calc) {\n            return 1;\n        }\n        if (extra is not int count) {\n            return 0;\n        }\n        return count;\n",
            &[("src/Lib/Calc.php", "<?php namespace Lib; final class Calc {}")]
        ),
        indoc! {r#"
            STMT_LIST
              IF
                IF_ELEM
                  INSTANCEOF
                    ASSIGN
                      VAR
                        ZVAL "calc"
                      VAR
                        ZVAL "extra"
                    ZVAL "Lib\\Calc"
                  STMT_LIST
                    RETURN
                      ZVAL 1
              IF
                IF_ELEM
                  UNARY_OP [14]
                    CALL
                      ZVAL "is_int"
                      ARG_LIST
                        ASSIGN
                          VAR
                            ZVAL "count"
                          VAR
                            ZVAL "extra"
                  STMT_LIST
                    RETURN
                      ZVAL 0
              RETURN
                VAR
                  ZVAL "count"
        "#}
    );
}

/// ```php
/// return \is_string($extra) ? 1 : 0;
/// ```
///
/// A `?` after the type that `is` tests starts a `? :`, as in C#, so it lowers as the same test in parentheses does.
#[test]
fn is_before_a_question_mark_is_the_condition_of_a_conditional() {
    let tree = body_in("int run(int|string extra)", "        return extra is string ? 1 : 0;\n", &[]);

    assert_eq!(tree, body_in("int run(int|string extra)", "        return (extra is string) ? 1 : 0;\n", &[]));
    assert_eq!(
        tree,
        indoc! {r#"
            STMT_LIST
              RETURN
                CONDITIONAL
                  CALL
                    ZVAL "is_string"
                    ARG_LIST
                      VAR
                        ZVAL "extra"
                  ZVAL 1
                  ZVAL 0
        "#}
    );
}

/// ```php
/// $calc = (${'as#1'} = $extra) instanceof \Lib\Calc ? ${'as#1'} : null;
/// $made = (${'as#1'} = \Lib\Calc::make()) instanceof \Lib\Calc ? ${'as#1'} : null;
/// ```
///
/// `as` tests a copy of its value in a variable PHP# cannot name, so the value runs once and a local it reads keeps
/// its own value.
#[test]
fn as_is_a_conditional_that_gives_the_value_or_null() {
    assert_eq!(
        body_in(
            "Calc|int run(Calc|int extra)",
            "        const calc = extra as Calc;\n        const made = Calc.make() as Calc;\n        return extra;\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { public static function make(): object { return new self(); } }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "calc"
                CONDITIONAL
                  INSTANCEOF
                    ASSIGN
                      VAR
                        ZVAL "as#1"
                      VAR
                        ZVAL "extra"
                    ZVAL "Lib\\Calc"
                  VAR
                    ZVAL "as#1"
                  ZVAL null
              ASSIGN
                VAR
                  ZVAL "made"
                CONDITIONAL
                  INSTANCEOF
                    ASSIGN
                      VAR
                        ZVAL "as#1"
                      STATIC_CALL
                        ZVAL "Lib\\Calc"
                        ZVAL "make"
                        ARG_LIST
                    ZVAL "Lib\\Calc"
                  VAR
                    ZVAL "as#1"
                  ZVAL null
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// A `match` without arms has no PHP, so the checker refuses it before the lowering meets it.
#[test]
fn a_match_without_arms_is_refused_before_lowering() {
    let lowered = Lowered::new(&method_with("void run(Any? extra)", "        match (extra) {}\n"));

    assert_eq!(lowered.diagnostics(), ["9:9 compile error: A `match` needs a `default` arm."]);
}

/// Spec section 21: a function type is tested as any type is, by the engine's test of its type text, its effects
/// included, which compares a closure's own function type with it.
#[test]
fn a_test_of_a_function_type_is_the_engine_test_of_its_type_text() {
    assert_eq!(
        body_in("bool run(Any? extra)", "        return extra is Function<int(int) uses Http>;\n", &[]),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Function<int(int) uses Sharp.Net.Http>"
        "#}
    );
}

#[test]
fn a_test_of_a_function_type_that_uses_none_is_the_engine_test_of_the_pure_type_text() {
    assert_eq!(
        body_in("bool run(Any? extra)", "        return extra is Function<int(int) uses none>;\n", &[]),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Function<int(int)>"
        "#}
    );
}

/// A plain PHP class's objects carry no type arguments while the code runs, so `is` and `as` that give one type
/// arguments are refused before the lowering would test the class alone. The class alone is its `instanceof`.
#[test]
fn is_and_as_that_give_a_plain_php_class_type_arguments_are_refused_before_lowering() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App.Tenant;

        import Lib.Collection;
        import Lib.Order;

        class Report
        {
            public void run(Any extra)
            {
                const tested = extra is Collection<Order>;
                const kept = extra as List<Collection<Order>>;
            }
        }
    "},
        &[(
            "src/Lib/Collection.php",
            "<?php namespace Lib; class Order {} /** @template T */ final class Collection { /** @param list<T> $items */ public function __construct(array $items) {} }",
        )],
    );

    assert_eq!(
        lowered.diagnostics(),
        [
            "10:33 compile error: `Collection<Order>` can't be tested: `Collection` is a plain PHP class, so its objects carry no type arguments while the code runs.",
            "11:36 compile error: `Collection<Order>` can't be tested: `Collection` is a plain PHP class, so its objects carry no type arguments while the code runs.",
        ]
    );
}

/// ```php
/// $present = <is Any>($extra);
/// $either = <is int|string>(${'as#1'} = $extra) ? ${'as#1'} : null;
/// ```
///
/// `is` and `as` of `Any` and of a union are the engine's test of the type, as a collection's are.
#[test]
fn is_and_as_of_any_or_a_union_are_the_engine_test_of_its_type() {
    assert_eq!(
        body_in(
            "void run(Any? extra)",
            "        const present = extra is Any;\n        const either = extra as int|string;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "present"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Any"
              ASSIGN
                VAR
                  ZVAL "either"
                CONDITIONAL
                  SHARP_IS_TYPE
                    ASSIGN
                      VAR
                        ZVAL "as#1"
                      VAR
                        ZVAL "extra"
                    ZVAL "int|string"
                  VAR
                    ZVAL "as#1"
                  ZVAL null
        "#}
    );
}

/// ```php
/// $pair = <is [int, string]>(${'as#1'} = $extra) ? ${'as#1'} : null;
/// $type = <is Class<App.Tenant.Report>>($extra);
/// $object = <is Object|int>($extra);
/// $boxed = <is Class<App.Tenant.Box<int>>>($extra);
/// $box = <is Class<App.Tenant.Box>>($extra);
/// ```
///
/// `is` and `as` of a tuple, of a class value and of `Object` are the engine's test of the type, as a collection's are,
/// which checks a tuple's count and each element and finds the class a class value names. A generic class written
/// without type arguments in `Class<Box>` is the class alone, which takes it with any type arguments.
#[test]
fn is_and_as_of_a_tuple_a_class_value_or_object_are_the_engine_test_of_its_type() {
    assert_eq!(
        body_in(
            "void run(Any? extra)",
            "        const pair = extra as [int, string];\n        const type = extra is Class<Report>;\n        const object = extra is int|Object;\n        const boxed = extra is Class<Box<int>>;\n        const box = extra is Class<Box>;\n",
            &[("src/App/Tenant/Box.sharp", "namespace App.Tenant;\n\npublic class Box<TItem>\n{\n}\n")]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "pair"
                CONDITIONAL
                  SHARP_IS_TYPE
                    ASSIGN
                      VAR
                        ZVAL "as#1"
                      VAR
                        ZVAL "extra"
                    ZVAL "[int, string]"
                  VAR
                    ZVAL "as#1"
                  ZVAL null
              ASSIGN
                VAR
                  ZVAL "type"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Class<App.Tenant.Report>"
              ASSIGN
                VAR
                  ZVAL "object"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Object|int"
              ASSIGN
                VAR
                  ZVAL "boxed"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Class<App.Tenant.Box<int>>"
              ASSIGN
                VAR
                  ZVAL "box"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Class<App.Tenant.Box>"
        "#}
    );
}

/// ```php
/// $numbers = <is List<int>>($extra);
/// $kept = <is Map<string, int>>(${'as#1'} = $extra) ? ${'as#1'} : null;
/// $tags = <is Set<string>>($extra);
/// ```
///
/// `is` and `as` of a `List`, a `Map` or a `Set` are the engine's test of the type, as a generic class's are, which
/// walks every element. The test passes a PHP array whose elements fit, and gives the copy an `as` tests as the `Map`,
/// so the local the `as` gives it to takes no other crossing.
#[test]
fn is_and_as_of_a_collection_are_the_engine_test_of_its_type() {
    assert_eq!(
        body_in(
            "void run(Any? extra)",
            "        const numbers = extra is List<int>;\n        const kept = extra as Map<string, int>;\n        const tags = extra is Set<string>;\n",
            &[],
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "numbers"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "List<int>"
              ASSIGN
                VAR
                  ZVAL "kept"
                CONDITIONAL
                  SHARP_IS_TYPE
                    ASSIGN
                      VAR
                        ZVAL "as#1"
                      VAR
                        ZVAL "extra"
                    ZVAL "Map<string, int>"
                  VAR
                    ZVAL "as#1"
                  ZVAL null
              ASSIGN
                VAR
                  ZVAL "tags"
                SHARP_IS_TYPE
                  VAR
                    ZVAL "extra"
                  ZVAL "Set<string>"
        "#}
    );
}

/// ```php
/// if (\is_int($count = $counts[$key] ?? null)) { return $count; }
/// $price = \is_int(${'as#1'} = $counts[$key] ?? null) ? ${'as#1'} : null;
/// ```
///
/// An index a pattern tests reads a missing key as null, as `??` does, so the index is the left side of a
/// `COALESCE`, and a missing key reaches the test as null instead of a warning.
#[test]
fn an_index_a_pattern_tests_coalesces_a_missing_key_to_null() {
    assert_eq!(
        body_in(
            "int? run(Map<string, int> counts, string key)",
            "        if (counts[key] is int count) {\n            return count;\n        }\n        const price = counts[key] as int;\n        return price;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "counts"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "counts"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "counts"
                                  VAR
                                    ZVAL "counts"
                    ZVAL "string, int"
                  VAR
                    ZVAL "counts"
              IF
                IF_ELEM
                  CALL
                    ZVAL "is_int"
                    ARG_LIST
                      ASSIGN
                        VAR
                          ZVAL "count"
                        COALESCE
                          DIM
                            VAR
                              ZVAL "counts"
                            VAR
                              ZVAL "key"
                          ZVAL null
                  STMT_LIST
                    RETURN
                      VAR
                        ZVAL "count"
              ASSIGN
                VAR
                  ZVAL "price"
                CONDITIONAL
                  CALL
                    ZVAL "is_int"
                    ARG_LIST
                      ASSIGN
                        VAR
                          ZVAL "as#1"
                        COALESCE
                          DIM
                            VAR
                              ZVAL "counts"
                            VAR
                              ZVAL "key"
                          ZVAL null
                  VAR
                    ZVAL "as#1"
                  ZVAL null
              RETURN
                VAR
                  ZVAL "price"
        "#}
    );
}

/// ```php
/// $a = \is_int($extra) && $extra === 200;
/// $b = \is_int($extra) && ($extra >= 1 && $extra < 10 || !($extra === -1));
/// $c = \is_object($extra) && (${'match#1'} = $extra->count) > 0 && \is_string($label = $extra->name);
/// ```
///
/// A value is compared with `===`, a comparison keeps its operator, and `and`, `or` and `not` are `&&`, `||` and
/// `!`. A properties pattern tests that the value is an object, then reads each property once. A value pattern
/// compares a `Calc`, which declares no `operator ==`, and a comparison orders one, which declares no `operator <=>`,
/// only once `int` has ruled it out: a value pattern's `==` is the code's own, so `extra is 200` is refused as
/// `extra == 200` is.
#[test]
fn values_comparisons_and_properties_are_the_php_comparisons_they_name() {
    let calc = (
        "src/Lib/Calc.php",
        "<?php namespace Lib; final class Calc { public int $count = 0; public ?string $name = null; }",
    );
    assert_eq!(
        body_in(
            "Calc|int run(Calc|int extra)",
            "        const a = extra is int and 200;\n        const b = extra is int and (>= 1 and < 10 or (not -1));\n        const c = extra is { count: > 0, name: string label };\n        return extra;\n",
            &[calc]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                AND
                  CALL
                    ZVAL "is_int"
                    ARG_LIST
                      VAR
                        ZVAL "extra"
                  BINARY_OP [16]
                    VAR
                      ZVAL "extra"
                    ZVAL 200
              ASSIGN
                VAR
                  ZVAL "b"
                AND
                  CALL
                    ZVAL "is_int"
                    ARG_LIST
                      VAR
                        ZVAL "extra"
                  OR
                    AND
                      GREATER_EQUAL
                        VAR
                          ZVAL "extra"
                        ZVAL 1
                      BINARY_OP [20]
                        VAR
                          ZVAL "extra"
                        ZVAL 10
                    UNARY_OP [14]
                      BINARY_OP [16]
                        VAR
                          ZVAL "extra"
                        UNARY_MINUS
                          ZVAL 1
              ASSIGN
                VAR
                  ZVAL "c"
                AND
                  AND
                    CALL
                      ZVAL "is_object"
                      ARG_LIST
                        VAR
                          ZVAL "extra"
                    GREATER
                      ASSIGN
                        VAR
                          ZVAL "match#1"
                        PROP
                          VAR
                            ZVAL "extra"
                          ZVAL "count"
                      ZVAL 0
                  CALL
                    ZVAL "is_string"
                    ARG_LIST
                      ASSIGN
                        VAR
                          ZVAL "label"
                        PROP
                          VAR
                            ZVAL "extra"
                          ZVAL "name"
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
    assert_eq!(
        Lowered::with(&method_with("bool run(Calc|int extra)", "        return extra is 200;\n"), &[calc])
            .diagnostics(),
        ["9:16 compile error: `==` cannot compare `int|Calc` with `int`: `Calc` declares no `operator ==`."]
    );
}

/// ```php
/// $a = ($big = $extra) instanceof \Lib\Calc && (${'match#1'} = $big->count) > 1000;
/// $b = (${'match#1'} = $this->calc()) instanceof \Lib\Calc && (${'match#2'} = ${'match#1'}->count) > 0;
/// ```
///
/// Spec section 21: a type pattern with properties tests the type, then each property on the value the name holds, or
/// on the subject's hidden variable when it has no name. Each property is read once, as in a properties pattern.
/// `a ?? return`, `a ?? continue` and `a ?? break` lower to a RETURN, CONTINUE or BREAK node in the place of the right side
/// of `??`, which the engine compiles in the middle of the expression. PHP has no spelling for it.
#[test]
fn a_leave_after_null_coalesce_is_its_statement_inside_the_expression() {
    assert_eq!(
        body_in(
            "int run(Map<int, int> values)",
            "        const a = values[0] ?? return -1;\n        for (int i = 0; i < 2; i++) {\n            const b = values[i] ?? continue;\n            const c = values[i + 1] ?? break;\n        }\n        return a;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "values"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "values"
                  STATIC_CALL
                    ZVAL "Sharp\\Map"
                    ZVAL "from"
                    ARG_LIST
                      VAR
                        ZVAL "values"
                      ZVAL "int, int"
                  VAR
                    ZVAL "values"
              ASSIGN
                VAR
                  ZVAL "a"
                COALESCE
                  DIM
                    VAR
                      ZVAL "values"
                    ZVAL 0
                  RETURN
                    UNARY_MINUS
                      ZVAL 1
              FOR
                EXPR_LIST
                  ASSIGN
                    VAR
                      ZVAL "i"
                    ZVAL 0
                EXPR_LIST
                  BINARY_OP [20]
                    VAR
                      ZVAL "i"
                    ZVAL 2
                EXPR_LIST
                  POST_INC
                    VAR
                      ZVAL "i"
                STMT_LIST
                  ASSIGN
                    VAR
                      ZVAL "b"
                    COALESCE
                      DIM
                        VAR
                          ZVAL "values"
                        VAR
                          ZVAL "i"
                      CONTINUE
                        null
                  ASSIGN
                    VAR
                      ZVAL "c"
                    COALESCE
                      DIM
                        VAR
                          ZVAL "values"
                        BINARY_OP [1]
                          VAR
                            ZVAL "i"
                          ZVAL 1
                      BREAK
                        null
              RETURN
                VAR
                  ZVAL "a"
            "#}
    );
}

/// ```php
/// $a = \is_array($values) && \count($values) === 0;
/// $b = \is_array($values) && \count($values) >= 1 && \is_int($first = $values[0])
///     && ($rest = \array_slice($values, 1)) is List<int>;
/// ```
///
/// The rest is tested as a typed element is, by the engine's test of its type, so `...List<Circle> rest` holds only
/// circles.
#[test]
fn a_list_pattern_tests_the_count_then_each_element_then_takes_the_rest() {
    assert_eq!(
        body_in(
            "int run(List<int> values)",
            "        const a = values is [];\n        const b = values is [int first, ...List<int> rest];\n        return 0;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                AND
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "values"
                  BINARY_OP [16]
                    CALL
                      ZVAL "count"
                      ARG_LIST
                        VAR
                          ZVAL "values"
                    ZVAL 0
              ASSIGN
                VAR
                  ZVAL "b"
                AND
                  AND
                    AND
                      CALL
                        ZVAL "is_array"
                        ARG_LIST
                          VAR
                            ZVAL "values"
                      GREATER_EQUAL
                        CALL
                          ZVAL "count"
                          ARG_LIST
                            VAR
                              ZVAL "values"
                        ZVAL 1
                    CALL
                      ZVAL "is_int"
                      ARG_LIST
                        ASSIGN
                          VAR
                            ZVAL "first"
                          DIM
                            VAR
                              ZVAL "values"
                            ZVAL 0
                  SHARP_IS_TYPE
                    ASSIGN
                      VAR
                        ZVAL "rest"
                      CALL
                        ZVAL "array_slice"
                        ARG_LIST
                          VAR
                            ZVAL "values"
                          ZVAL 1
                    ZVAL "List<int>"
              RETURN
                ZVAL 0
            "#}
    );
}

/// ```php
/// return match (true) {
///     \is_array($values) && \count($values) === 0 => 0,
///     \is_array($values) && \count($values) >= 1 && \is_int($first = $values[0]) => $first,
/// };
///
/// $total = 0;
/// if (\is_array($values) && \count($values) === 0) { $total = 1; }
/// else if (\is_array($values) && \count($values) >= 1 && \is_int($first = $values[0])) { $total = $first; }
/// return $total;
/// ```
///
/// A `match` on a List whose arms handle every length has no `default`, and its PHP has none, as an expression or as
/// a statement with block arms.
#[test]
fn a_match_on_a_list_whose_arms_handle_every_length_lowers_with_no_default() {
    let lowered = Lowered::with(
        &method_with(
            "int run(List<int> values)",
            "        return match (values) {\n            [] => 0,\n            [int first, ...] => first,\n        };\n",
        ),
        &[],
    );

    assert_eq!(lowered.diagnostics(), Vec::<String>::new());
    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                MATCH
                  ZVAL true
                  MATCH_ARM_LIST
                    MATCH_ARM
                      EXPR_LIST
                        AND
                          CALL
                            ZVAL "is_array"
                            ARG_LIST
                              VAR
                                ZVAL "values"
                          BINARY_OP [16]
                            CALL
                              ZVAL "count"
                              ARG_LIST
                                VAR
                                  ZVAL "values"
                            ZVAL 0
                      ZVAL 0
                    MATCH_ARM
                      EXPR_LIST
                        AND
                          AND
                            CALL
                              ZVAL "is_array"
                              ARG_LIST
                                VAR
                                  ZVAL "values"
                            GREATER_EQUAL
                              CALL
                                ZVAL "count"
                                ARG_LIST
                                  VAR
                                    ZVAL "values"
                              ZVAL 1
                          CALL
                            ZVAL "is_int"
                            ARG_LIST
                              ASSIGN
                                VAR
                                  ZVAL "first"
                                DIM
                                  VAR
                                    ZVAL "values"
                                  ZVAL 0
                      VAR
                        ZVAL "first"
            "#}
    );

    let statement = Lowered::with(
        &method_with(
            "int run(List<int> values)",
            "        let total = 0;\n        match (values) {\n            [] => { total = 1; },\n            [int first, ...] => { total = first; },\n        }\n        return total;\n",
        ),
        &[],
    );

    assert_eq!(statement.diagnostics(), Vec::<String>::new());
    assert_eq!(
        statement.body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "total"
                ZVAL 0
              IF
                IF_ELEM
                  AND
                    CALL
                      ZVAL "is_array"
                      ARG_LIST
                        VAR
                          ZVAL "values"
                    BINARY_OP [16]
                      CALL
                        ZVAL "count"
                        ARG_LIST
                          VAR
                            ZVAL "values"
                      ZVAL 0
                  STMT_LIST
                    ASSIGN
                      VAR
                        ZVAL "total"
                      ZVAL 1
                IF_ELEM
                  null
                  IF
                    IF_ELEM
                      AND
                        AND
                          CALL
                            ZVAL "is_array"
                            ARG_LIST
                              VAR
                                ZVAL "values"
                          GREATER_EQUAL
                            CALL
                              ZVAL "count"
                              ARG_LIST
                                VAR
                                  ZVAL "values"
                            ZVAL 1
                        CALL
                          ZVAL "is_int"
                          ARG_LIST
                            ASSIGN
                              VAR
                                ZVAL "first"
                              DIM
                                VAR
                                  ZVAL "values"
                                ZVAL 0
                      STMT_LIST
                        ASSIGN
                          VAR
                            ZVAL "total"
                          VAR
                            ZVAL "first"
              RETURN
                VAR
                  ZVAL "total"
            "#}
    );
}

/// ```php
/// $a = ($value = $value) is List<Any?> && \count($value) === 1 && \is_int($one = $value[0]);
/// ```
///
/// A value that may be a list or anything else is tested with the engine's test of `List<Any?>` first, where a `List`
/// needs only `\is_array`.
#[test]
fn a_list_pattern_on_any_value_tests_it_is_a_list_first() {
    assert_eq!(
        body_in("int run(Any value)", "        const a = value is [int one];\n        return 0;\n", &[]),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                AND
                  AND
                    SHARP_IS_TYPE
                      ASSIGN
                        VAR
                          ZVAL "value"
                        VAR
                          ZVAL "value"
                      ZVAL "List<Any?>"
                    BINARY_OP [16]
                      CALL
                        ZVAL "count"
                        ARG_LIST
                          VAR
                            ZVAL "value"
                      ZVAL 1
                  CALL
                    ZVAL "is_int"
                    ARG_LIST
                      ASSIGN
                        VAR
                          ZVAL "one"
                        DIM
                          VAR
                            ZVAL "value"
                          ZVAL 0
              RETURN
                ZVAL 0
            "#}
    );
}

#[test]
fn a_type_with_properties_tests_the_type_then_each_property() {
    assert_eq!(
        body_in(
            "Calc|int run(Calc|int extra)",
            "        const a = extra is Calc { count: > 1000 } big;\n        const b = this.calc() is Calc { count: > 0 };\n        return extra;\n    }\n\n    public Calc calc()\n    {\n        return new Calc();\n",
            &[(
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Calc { public int $count = 0; public ?string $name = null; }",
            )]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                AND
                  INSTANCEOF
                    ASSIGN
                      VAR
                        ZVAL "big"
                      VAR
                        ZVAL "extra"
                    ZVAL "Lib\\Calc"
                  GREATER
                    ASSIGN
                      VAR
                        ZVAL "match#1"
                      PROP
                        VAR
                          ZVAL "big"
                        ZVAL "count"
                    ZVAL 1000
              ASSIGN
                VAR
                  ZVAL "b"
                AND
                  INSTANCEOF
                    ASSIGN
                      VAR
                        ZVAL "match#1"
                      METHOD_CALL
                        VAR
                          ZVAL "this"
                        ZVAL "calc"
                        ARG_LIST
                    ZVAL "Lib\\Calc"
                  GREATER
                    ASSIGN
                      VAR
                        ZVAL "match#2"
                      PROP
                        VAR
                          ZVAL "match#1"
                        ZVAL "count"
                    ZVAL 0
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// ```php
/// if ($extra === 0) {
///     return 1;
/// } else if (\is_int($n = $extra) && $n > 9) $this->run($n); else {
/// }
/// ```
///
/// A `match` that starts a statement is `if`, `else if` per arm, and `else` for `default`. An arm that is an
/// expression is its expression statement.
#[test]
fn a_match_that_starts_a_statement_is_an_if_list() {
    assert_eq!(
        body(
            "        match (extra) {\n            0 => {\n                return 1;\n            },\n            int n when n > 9 => this.run(n),\n            default => {},\n        }\n        return extra;\n"
        ),
        indoc! {r#"
            STMT_LIST
              IF
                IF_ELEM
                  BINARY_OP [16]
                    VAR
                      ZVAL "extra"
                    ZVAL 0
                  STMT_LIST
                    RETURN
                      ZVAL 1
                IF_ELEM
                  null
                  IF
                    IF_ELEM
                      AND
                        CALL
                          ZVAL "is_int"
                          ARG_LIST
                            ASSIGN
                              VAR
                                ZVAL "n"
                              VAR
                                ZVAL "extra"
                        GREATER
                          VAR
                            ZVAL "n"
                          ZVAL 9
                      METHOD_CALL
                        VAR
                          ZVAL "this"
                        ZVAL "run"
                        ARG_LIST
                          VAR
                            ZVAL "n"
                    IF_ELEM
                      null
                      STMT_LIST
              RETURN
                VAR
                  ZVAL "extra"
        "#}
    );
}

/// php-src gives the jump after a branch the line of its `IF_ELEM`, so each arm's `if` is on its pattern's line, as
/// its PHP twin's is, and coverage never counts the line of the arm before it.
#[test]
fn each_arm_of_a_match_that_starts_a_statement_is_on_its_pattern_line() {
    let lowered = Lowered::new(&method(
        "        match (extra) {\n            0 => {},\n            1 => {},\n            default => {},\n        }\n        return extra;\n",
    ));
    let mut lines: Vec<u32> = lowered
        .written()
        .into_iter()
        .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_IF_ELEM)
        .map(|(_, node)| node.line)
        .collect();
    lines.sort_unstable();

    assert_eq!(lines, [10, 11, 11, 12]);
}

/// ```php
/// case Paused = \Lib\Registry::PAUSED;
/// public const \App\Tenant\Status Default = \App\Tenant\Status::Active;
/// return $this === \App\Tenant\Status::Active;
/// public function run(\App\Tenant\Status $status = \App\Tenant\Status::Active): string
/// if ($status === \App\Tenant\Status::Active) { return \App\Tenant\Status::Active->label(); }
/// return \App\Tenant\Status::Default->label();
/// ```
///
/// A case read is a class constant fetch in every place: a case's value, a constant and a parameter default, which are
/// constant expressions, and a method body. A method called on a case is an instance call on that fetch.
#[test]
fn a_case_read_is_a_class_constant_in_every_place() {
    let registry =
        ("src/Lib/Registry.php", "<?php namespace Lib; final class Registry { public const string PAUSED = 'p'; }");
    let status = (
        "src/App/Tenant/Status.sharp",
        "namespace App.Tenant;\n\nimport Lib.Registry;\n\npublic enum Status : string\n{\n    case Active = \"a\";\n    case Paused = Registry.PAUSED;\n\n    public const Status Default = Status.Active;\n\n    public bool active() => this == Status.Active;\n\n    public string label() => this.name;\n}\n",
    );
    let r#enum = Lowered::with(status.1, &[registry]);
    let lowered = Lowered::with(
        "namespace App.Tenant;\n\nclass Report\n{\n    public string run(Status status = Status.Active)\n    {\n        if (status == Status.Active) {\n            return Status.Active.label();\n        }\n        return Status.Default.label();\n    }\n}\n",
        &[registry, status],
    );
    let reads = |lowered: &Lowered| -> Vec<String> {
        lowered
            .nodes()
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind == sharp_kind::SHARP_AST_CLASS_CONST)
            .map(|(index, _)| lowered.render(lowered.child(index as u32, 1)).trim_end().to_owned())
            .collect()
    };

    assert_eq!(reads(&r#enum), ["ZVAL \"PAUSED\"", "ZVAL \"Active\"", "ZVAL \"Active\""]);
    assert_eq!(reads(&lowered), ["ZVAL \"Active\"", "ZVAL \"Active\"", "ZVAL \"Active\"", "ZVAL \"Default\""]);
    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              IF
                IF_ELEM
                  BINARY_OP [16]
                    VAR
                      ZVAL "status"
                    CLASS_CONST
                      ZVAL "App\\Tenant\\Status"
                      ZVAL "Active"
                  STMT_LIST
                    RETURN
                      METHOD_CALL
                        CLASS_CONST
                          ZVAL "App\\Tenant\\Status"
                          ZVAL "Active"
                        ZVAL "label"
                        ARG_LIST
              RETURN
                METHOD_CALL
                  CLASS_CONST
                    ZVAL "App\\Tenant\\Status"
                    ZVAL "Default"
                  ZVAL "label"
                  ARG_LIST
        "#}
    );
}

/// The child count `zend_ast_get_num_children` gives a fixed-size kind, or 5 for a declaration. `None` for a list.
fn fixed_child_count(kind: sharp_kind) -> Option<u32> {
    const IS_LIST: u32 = 1 << 7;
    const NUM_CHILDREN_SHIFT: u32 = 8;

    let value = kind as u32;
    if value & IS_LIST != 0 {
        None
    } else if kind == sharp_kind::SHARP_AST_ZVAL {
        Some(0)
    } else if (sharp_kind::SHARP_AST_FUNC_DECL as u32..=sharp_kind::SHARP_AST_PROPERTY_HOOK as u32).contains(&value) {
        Some(5)
    } else {
        Some(value >> NUM_CHILDREN_SHIFT)
    }
}

/// The fixtures hold every construct the checker accepts, one file per type, the standard library's own under the
/// namespace `Sharp`, so the bridge lowers all of them, each with the others scanned, and each fixed-size node has the
/// child count of its kind.
#[test]
fn every_construct_of_the_slice_lowers_into_nodes_of_their_kinds_child_count() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../semantics/tests/fixtures/slice");
    let slice: Vec<(String, String)> = std::fs::read_dir(folder)
        .expect("the slice fixtures")
        .map(|entry| {
            let path = entry.expect("a slice fixture").path();
            let name = path.file_name().expect("a file name").to_string_lossy().into_owned();

            (format!("src/App/Tenant/{name}"), std::fs::read_to_string(&path).expect("a readable slice fixture"))
        })
        .collect();
    let files: Vec<(&str, &str)> = slice.iter().map(|(path, code)| (path.as_str(), code.as_str())).collect();
    let mut lowered = lowered_each(
        &files,
        &[
            (
                "src/Lib/Calc.php",
                "<?php namespace Lib; final class Money { public int $cents = 0; } final class Calc extends \\Exception { public const int MAX = 3; public static Money $standard; public ?float $rate = null; public Money $price; public function __construct(int|float|Calc $start = 0, int $rate = 1, int ...$more) {} public static function make(): Calc { return new Calc(); } public function add(int ...$amounts): Calc { return $this; } /** @return array<int|string, int> */ public static function values(): array { return []; } }",
            ),
            (
                "src/Lib/helpers.php",
                "<?php const TOP = PHP_INT_MAX; function capitalize(string $text): string { return ucfirst($text); } function clean(string $text): string { return trim($text); } function measure(string $text): int { return strlen($text); } function format(string $format, mixed ...$values): string { return sprintf($format, ...$values); } function largest(int ...$values): int { return max(0, ...$values); } /** @param list<int> $values */ function total(array $values): int { return array_sum($values); } /**\n * @param list<int> $values\n * @param callable(int, int): int $step\n */\nfunction fold(array $values, callable $step, int $start): int { return array_reduce($values, $step, $start); }",
            ),
            ("src/Lib/Externs.sharp", "namespace Lib;\n\nextern namespace Lib for capitalize;\n"),
            (
                "src/App/Tenant/Access.php",
                "<?php namespace App\\Tenant; #[\\Attribute] final class Access { public function __construct(string $class) {} }",
            ),
            common::ENTITY,
            common::FIELD,
            common::SEARCHABLE,
            common::HAS_LABEL,
            common::FAILURES,
            common::INT,
            common::FLOAT,
            common::PARSE_LIBRARY[0],
            common::PARSE_LIBRARY[1],
            common::PARSE_LIBRARY[2],
            DISPATCHER_LIBRARY,
        ],
    );
    lowered.push(Lowered::named(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/Text.sharp",
        include_str!("../../semantics/tests/fixtures/library.sharp"),
    ));

    assert_eq!(lowered.len(), 23, "the slice's 22 files and the library's");
    let paths = files.iter().map(|(path, _)| *path).chain(["library.sharp"]);
    for (lowered, path) in lowered.iter().zip(paths) {
        assert_eq!(lowered.diagnostics(), Vec::<String>::new(), "{path}");

        let wrong: Vec<String> = lowered
            .nodes()
            .iter()
            .filter(|node| fixed_child_count(node.kind).is_some_and(|count| count != node.child_count))
            .map(|node| format!("{:?} has {} children", node.kind, node.child_count))
            .collect();

        assert_eq!(wrong, Vec::<String>::new());
    }
}

#[test]
fn each_node_carries_the_line_of_its_first_token() {
    let lowered = Lowered::new(&method("        let total =\n            extra;\n        return total;\n"));
    let lines: Vec<(String, u32)> = lowered
        .nodes()
        .iter()
        .filter(|node| node.kind == sharp_kind::SHARP_AST_ZVAL && node.value == sharp_value::SHARP_STRING)
        .map(|node| (lowered.text(node.text), node.line))
        .filter(|(name, _)| name == "total" || name == "extra")
        .collect();

    assert_eq!(
        lines,
        [("extra".to_owned(), 7), ("total".to_owned(), 9), ("extra".to_owned(), 10), ("total".to_owned(), 11)]
    );
}

/// The keys of the inline forms the standard library file `(path, code)` gives, in the order its methods are declared.
fn form_names((path, code): (&str, &str)) -> Vec<String> {
    common::checked(path, code, &[], inline_forms)
        .expect("the library file is checked")
        .into_iter()
        .map(|(name, _)| String::from_utf8_lossy(&name).into_owned())
        .collect()
}

/// A standard library class whose methods each make one call of a plain PHP function, with a float, `true` and
/// `false`, a named argument, and a spread, and whose methods from `starts` on branch on a parameter with a default.
const CALLS: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Calls.sharp",
    "namespace Sharp;\n\npublic class Calls\n{\n    public static float remainder(float value) => global.fmod(value, 1.5);\n\n    public static string broken(string text) => global.nl2br(text, true);\n\n    public static string plain(string text) => global.nl2br(text, false);\n\n    public static string named(string text) => global.nl2br(text, use_xhtml: false);\n\n    public static string formatted(string format, List<int> values) => global.sprintf(format, ...values);\n\n    public static bool starts(string text, string prefix, bool folded = false) => folded ? global.str_starts_with(global.strtolower(text), global.strtolower(prefix)) : global.str_starts_with(text, prefix);\n\n    public static bool folds(string text, bool folded = false) => folded ? global.ctype_lower(text) : global.ctype_lower(global.strtolower(text) + text);\n\n    public static bool trues(string text, bool folded = true) => folded ? global.ctype_lower(text) : global.ctype_upper(text);\n\n    public static bool negated(string text, bool folded = false) => !folded ? global.ctype_lower(text) : global.ctype_upper(text);\n\n    public static string limited(string text, string? suffix = null) => suffix == null ? global.strtoupper(text) : global.strtoupper(text + suffix);\n\n    public static string shouted(string text, bool quiet = false)\n    {\n        if (!quiet) {\n            return global.strtoupper(text);\n        }\n        return global.strtolower(text);\n    }\n\n    public static string sized(string text, int width = 3) => width > 2 ? global.strtoupper(text) : global.strtolower(text);\n\n    public static string wrapped(string text, bool loud = false) => (loud ? global.strtoupper(text) : global.strtolower(text));\n\n    public static string spoken(string text, bool quiet = false)\n    {\n        if (quiet) {\n            return global.strtolower(text);\n        } else if (!(quiet)) {\n            return global.strtoupper(text);\n        }\n        return global.strtolower(text);\n    }\n\n    public static string muted(string text, bool quiet = false)\n    {\n        if (quiet) {\n            return global.strtolower(text);\n        }\n        return global.strtoupper(text);\n    }\n\n    public static string reversed(string text, string? suffix = null) => null == suffix ? global.strtoupper(text) : global.strtoupper(text + suffix);\n\n    public static string capped(string text, int count = 3) => count == global.PHP_INT_MAX ? global.strtoupper(text) : global.strtolower(text);\n}\n",
);

/// A form whose body is one call of a plain PHP function gives that call, which the converter compares a PHP call
/// with: each argument a slot, or a literal as PHP reads it. A named argument passes no plain value, so the
/// form gives no call, and a spread no form at all. `InlineForms::iter` names each form's class and member.
///
/// A call that leaves out parameters whose defaults are literals takes those defaults, so it has a form of its own
/// that folds each `?:` and `if` they decide, through `!`, parentheses and `==` either way round: the `bool` defaults
/// of `starts`, `trues`, `negated`, `wrapped`, `shouted`, whose block leaves one `return`, `spoken`, whose `else if`
/// it folds in turn, and `muted`, whose `if` it skips, and the `null` default of `limited` and `reversed`. A
/// branch that reads a slot twice, as `folds` reads `text`, gives no form, and neither does `sized`, whose `>` no
/// default decides, nor `capped`, which compares its default with a constant, nor any call that passes every argument
/// and reads a slot in both branches.
#[test]
fn an_inline_form_gives_the_plain_php_call_its_body_makes() {
    use mago_sharp_bridge::PhpCallArgument;

    let forms: InlineForms = common::checked(CALLS.0, CALLS.1, &[], inline_forms)
        .expect("the library file is checked")
        .into_iter()
        .collect();
    let mut calls: Vec<(String, String, Option<Vec<PhpCallArgument>>, usize)> = forms
        .iter()
        .map(|(class, member, form)| {
            (
                String::from_utf8_lossy(class).into_owned(),
                String::from_utf8_lossy(member).into_owned(),
                form.php_call().map(|call| call.arguments.clone()),
                form.in_order(),
            )
        })
        .collect();
    calls.sort_by(|a, b| a.1.cmp(&b.1));

    let literal = |text: &str| PhpCallArgument::Literal(text.as_bytes().to_vec());
    assert_eq!(
        calls,
        [
            ("Sharp\\Calls".to_owned(), "broken".to_owned(), Some(vec![PhpCallArgument::Slot(0), literal("true")]), 1),
            ("Sharp\\Calls".to_owned(), "limited".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            ("Sharp\\Calls".to_owned(), "muted".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            ("Sharp\\Calls".to_owned(), "named".to_owned(), None, 1),
            ("Sharp\\Calls".to_owned(), "negated".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            ("Sharp\\Calls".to_owned(), "plain".to_owned(), Some(vec![PhpCallArgument::Slot(0), literal("false")]), 1),
            (
                "Sharp\\Calls".to_owned(),
                "remainder".to_owned(),
                Some(vec![PhpCallArgument::Slot(0), literal("1.5")]),
                1
            ),
            ("Sharp\\Calls".to_owned(), "reversed".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            ("Sharp\\Calls".to_owned(), "shouted".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            ("Sharp\\Calls".to_owned(), "spoken".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            (
                "Sharp\\Calls".to_owned(),
                "starts".to_owned(),
                Some(vec![PhpCallArgument::Slot(0), PhpCallArgument::Slot(1)]),
                2
            ),
            ("Sharp\\Calls".to_owned(), "trues".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
            ("Sharp\\Calls".to_owned(), "wrapped".to_owned(), Some(vec![PhpCallArgument::Slot(0)]), 1),
        ]
    );
}

/// A public method gives an inline form when it returns the value of one expression built only from calls of public
/// members, literals and reads of its receiver and parameters, each read exactly once. `twice` reads `text` twice,
/// `trimmed` has two statements, `make` creates an object, and `label` never reads its receiver. `secret` calls a
/// private method and `quiet` a protected one, which the caller's class cannot call. `echoed` can be overridden, and
/// `again` calls `Self`, which names the caller's class once copied there. `hidden` and `muted` are not public.
#[test]
fn a_method_whose_body_is_one_call_reading_each_slot_once_gives_an_inline_form() {
    assert_eq!(form_names(TEXT), ["Sharp\\Text::capitalized", "Sharp\\Text::padded", "Sharp\\Text::wrapped"]);
}

/// ```php
/// return \array_sum(\Sharp\Internal\map($numbers, fn ($n) => $n * 2));
/// return \array_sum(\Sharp\ListMembers::map($numbers, transform: fn ($n) => $n * 2));
/// ```
///
/// A `List`'s member whose type argument only a PHP docblock writes, as `array_sum`'s `array<numeric>` parameter gives
/// `map`'s result, runs its form, which takes none, and its static method without them, as a plain PHP caller calls it.
#[test]
fn a_list_member_with_a_type_argument_php_sharp_cannot_write_passes_none() {
    let lowered = |call: &str| {
        let code = format!(
            "namespace Sharp;\n\npublic static class Summed\n{{\n    public static int|float run(List<int> numbers) => global.array_sum({call});\n}}\n"
        );

        Lowered::named("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Summed.sharp", &code).body_of("run")
    };

    let inlined = lowered("numbers.map(n => n * 2)");
    assert!(inlined.contains("ZVAL \"Sharp\\\\Internal\\\\map\"\n"), "{inlined}");
    let named = lowered("numbers.map(transform: n => n * 2)");
    assert!(named.contains("ZVAL \"Sharp\\\\ListMembers\"\n"), "{named}");
    assert_eq!(named.matches("SHARP_TYPE_ARGS").count(), 1, "{named}");
}

/// A `void` method whose body is one call gives an inline form, as `ListMembers.add` does, and a constructor with an
/// expression body gives none: it declares no return type, and a call runs it through `new`.
#[test]
fn a_void_method_gives_an_inline_form_and_a_constructor_none() {
    let code = "namespace Sharp;\n\npublic class Counter\n{\n    private string name;\n\n    public Counter(string name) => this.name = name;\n\n    public static void log(string text) => global.error_log(text);\n}\n";

    assert_eq!(
        form_names(("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Counter.sharp", code)),
        ["Sharp\\Counter::log"]
    );
}

/// `Position.current()` in a standard library method is the position in the library's file, inside that method. Copied
/// into a caller, it would give the caller's file with the library's line, so a method that runs it gives no form.
#[test]
fn a_method_that_runs_position_current_gives_no_inline_form() {
    assert_eq!(
        form_names((
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Here.sharp",
            "namespace Sharp;\n\npublic class Here\n{\n    public static Position now() => Position.current();\n\n    public static string capitalized(string text) => global.ucfirst(text);\n}\n"
        )),
        ["Sharp\\Here::capitalized"]
    );
}

/// ```php
/// return \ucfirst($text->label());
/// ```
///
/// A form that reads every slot in order before its first call runs its arguments in the order the call would, so
/// it inlines whatever its arguments are.
#[test]
fn a_form_that_reads_its_slots_in_order_first_inlines_with_any_arguments() {
    assert_eq!(
        inlined_body("string run(Text text)", "        return Text.capitalized(text.label());\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "ucfirst"
                  ARG_LIST
                    METHOD_CALL
                      VAR
                        ZVAL "text"
                      ZVAL "label"
                      ARG_LIST
        "#}
    );
}

/// `Sharp\Padding` at the standard library's path, with a method whose body reads PHP's constant `STR_PAD_LEFT`.
const PADDING: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Padding.sharp",
    "namespace Sharp;\n\npublic class Padding\n{\n    public static string left(string text, int width) => global.str_pad(text, width, \" \", global.STR_PAD_LEFT);\n\n    public static string after(string text, int start) => global.substr(text, start, null);\n}\n",
);

/// The statements of `run`, declared with `signature` and holding `statements` in a class of `namespace` that imports
/// `Sharp.Padding`, lowered with the inline forms of `PADDING`.
fn padded_body(namespace: &str, signature: &str, statements: &str) -> String {
    let code = format!(
        "namespace {namespace};\n\nimport Sharp.Padding;\n\nclass Report\n{{\n    public {signature}\n    {{\n{statements}    }}\n}}\n"
    );

    Lowered::inlining(&code, &[], &[PADDING]).body()
}

/// ```php
/// return \str_pad($name, 4, ' ', \STR_PAD_LEFT);
/// ```
///
/// A form may read PHP's constant through `global`, as it reads a literal. `global.STR_PAD_LEFT` names the constant by
/// its full name, `ZEND_NAME_FQ`, which is 0, so the copy of the form in the caller's namespace reads the same one.
#[test]
fn a_form_that_reads_a_global_constant_names_it_by_its_full_name() {
    assert_eq!(
        padded_body("App.Tenant", "string run(string name)", "        return Padding.left(name, 4);\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "str_pad"
                  ARG_LIST
                    VAR
                      ZVAL "name"
                    ZVAL 4
                    ZVAL " "
                    CONST
                      ZVAL "STR_PAD_LEFT"
        "#}
    );
}

/// ```php
/// return \substr($name, 2, null);
/// ```
///
/// `null`, `true` and `false` are literals, never constant reads, so a form that passes one inlines it as its value.
#[test]
fn a_form_that_passes_null_inlines_it_as_a_literal() {
    assert_eq!(
        padded_body("App.Tenant", "string run(string name)", "        return Padding.after(name, 2);\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "substr"
                  ARG_LIST
                    VAR
                      ZVAL "name"
                    ZVAL 2
                    ZVAL null
        "#}
    );
}

/// PHP reads `\null`, `\true` and `\false` as constants, which the codebase declares no metadata for. PHP# refuses a
/// `\` name, so a standard library form never holds one, and only the literals `null`, `true` and `false` reach it.
#[test]
fn a_fully_qualified_null_true_or_false_in_a_library_body_is_refused() {
    for value in ["\\null", "\\true", "\\false"] {
        let library = format!(
            "namespace Sharp;\n\npublic class Padding\n{{\n    public static Any? tail(Any? value) => {value};\n}}\n"
        );
        let refusal = common::checked(PADDING.0, &library, &[], inline_forms)
            .map(|_| ())
            .expect_err("PHP# refuses a `\\` name in a library body");

        assert_eq!(refusal.len(), 1, "{refusal:?}");
        assert!(refusal[0].contains(&format!("parse error: Unexpected `{value}`")), "{refusal:?}");
    }
}

/// A form's constant names the same constant in every namespace that calls it, so its tree is the same in each.
#[test]
fn a_form_that_reads_a_global_constant_inlines_the_same_tree_in_any_namespace() {
    let [library, tenant] = ["Lib.Reports", "App.Tenant"]
        .map(|namespace| padded_body(namespace, "string run(string name)", "        return Padding.left(name, 4);\n"));

    assert!(tenant.contains("CONST\n          ZVAL \"STR_PAD_LEFT\"\n"), "{tenant}");
    assert_eq!(library, tenant);
}

/// ```php
/// return \str_pad($name, WIDTH, ' ', \STR_PAD_LEFT);
/// ```
///
/// A constant of its own the caller passes keeps the caller's short name, `[1]` `ZEND_NAME_NOT_FQ`, which the engine
/// looks up in the caller's namespace, as the caller wrote it. The form's PHP constant keeps its full name.
#[test]
fn a_constant_the_caller_passes_keeps_its_short_name_beside_the_forms_full_name() {
    let width = ("src/App/Tenant/constants.php", "<?php\n\nnamespace App\\Tenant;\n\nconst WIDTH = 4;\n");
    let code = "namespace App.Tenant;\n\nimport Sharp.Padding;\n\nclass Report\n{\n    public string run(string name)\n    {\n        return Padding.left(name, WIDTH);\n    }\n}\n";

    assert_eq!(
        Lowered::inlining(code, &[width], &[PADDING]).body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "str_pad"
                  ARG_LIST
                    VAR
                      ZVAL "name"
                    CONST
                      ZVAL [1] "WIDTH"
                    ZVAL " "
                    CONST
                      ZVAL "STR_PAD_LEFT"
        "#}
    );
}

/// ```php
/// return \str_pad(\trim($name), 4);
/// ```
///
/// `padded` calls `trim` before it reads `width`, which the call would have read first. With arguments that do
/// nothing when read, the order cannot show, so it inlines.
#[test]
fn a_form_that_calls_before_its_last_slot_read_inlines_with_pure_arguments() {
    assert_eq!(
        inlined_body("string run(string name)", "        return Text.padded(name, 4);\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "str_pad"
                  ARG_LIST
                    CALL
                      ZVAL "trim"
                      ARG_LIST
                        VAR
                          ZVAL "name"
                    ZVAL 4
        "#}
    );
}

/// ```php
/// return \str_pad(\trim($name), 8);
/// ```
///
/// A call that leaves out an argument whose default is a literal inlines with that literal in its slot, as the method
/// would run it, so `"  sku ".trim()` runs `mb_trim($text, null)` where `trim(string? characters = null)` declares one.
#[test]
fn a_call_that_leaves_out_a_literal_default_inlines_with_the_default() {
    assert_eq!(
        inlined_body("string run(string name)", "        return Text.padded(name);\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "str_pad"
                  ARG_LIST
                    CALL
                      ZVAL "trim"
                      ARG_LIST
                        VAR
                          ZVAL "name"
                    ZVAL 8
        "#}
    );
}

/// ```php
/// return \Sharp\Text::padded($name, \count($widths));
/// ```
///
/// Inlined, `trim` would run before `widths.count()`. The call runs it first, so it stays a call.
#[test]
fn a_form_that_calls_before_its_last_slot_read_keeps_the_call_with_an_impure_argument() {
    assert_eq!(
        inlined_body(
            "string run(string name, List<int> widths)",
            "        return Text.padded(name, widths.count());\n"
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                STATIC_CALL
                  ZVAL "Sharp\\Text"
                  ZVAL "padded"
                  ARG_LIST
                    VAR
                      ZVAL "name"
                    CALL
                      ZVAL "count"
                      ARG_LIST
                        VAR
                          ZVAL "widths"
        "#}
    );
}

/// ```php
/// return \str_pad(\trim($text->label()), 4);
/// ```
///
/// `padded` reads `text` before any call, so inlined, `label()` still runs first, as the call runs it.
#[test]
fn a_form_inlines_an_impure_argument_in_a_slot_it_reads_before_any_call() {
    assert_eq!(
        inlined_body("string run(Text text)", "        return Text.padded(text.label(), 4);\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ZVAL "str_pad"
                  ARG_LIST
                    CALL
                      ZVAL "trim"
                      ARG_LIST
                        METHOD_CALL
                          VAR
                            ZVAL "text"
                          ZVAL "label"
                          ARG_LIST
                    ZVAL 4
        "#}
    );
}

/// ```php
/// return \sprintf($name, $text->label()) . \Sharp\Text::make()->wrapped($name);
/// ```
///
/// `wrapped` reads `format` before its receiver. With a receiver that does nothing when read it inlines, and with
/// `Text.make()` as its receiver it stays a call, because inlined, `make()` would run after `name` is read.
#[test]
fn a_form_that_reads_its_slots_out_of_order_keeps_the_call_with_an_impure_receiver() {
    assert_eq!(
        inlined_body(
            "string run(Text text, string name)",
            "        return text.wrapped(name) + Text.make().wrapped(name);\n"
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  CALL
                    ZVAL "sprintf"
                    ARG_LIST
                      VAR
                        ZVAL "name"
                      METHOD_CALL
                        VAR
                          ZVAL "text"
                        ZVAL "label"
                        ARG_LIST
                  METHOD_CALL
                    STATIC_CALL
                      ZVAL "Sharp\\Text"
                      ZVAL "make"
                      ARG_LIST
                    ZVAL "wrapped"
                    ARG_LIST
                      VAR
                        ZVAL "name"
        "#}
    );
}

/// A named argument, a method without a form and a method of a project file each keep the call:
/// a body that calls a private or a protected method, calls `Self`, or can be overridden has no form.
#[test]
fn a_call_the_inlining_rule_does_not_take_keeps_its_call() {
    let static_call = |class: &str, method: &str, arguments: &str| {
        format!(
            "STMT_LIST\n  RETURN\n    STATIC_CALL\n      ZVAL \"{class}\"\n      ZVAL \"{method}\"\n      ARG_LIST\n{arguments}"
        )
    };
    let method_call = |method: &str| {
        format!(
            "STMT_LIST\n  RETURN\n    METHOD_CALL\n      VAR\n        ZVAL \"text\"\n      ZVAL \"{method}\"\n      ARG_LIST\n        VAR\n          ZVAL \"name\"\n"
        )
    };
    let name = "        VAR\n          ZVAL \"name\"\n";
    let named = "        NAMED_ARG\n          ZVAL \"text\"\n          VAR\n            ZVAL \"name\"\n";
    let cases = [
        ("Text.capitalized(text: name)", static_call("Sharp\\\\Text", "capitalized", named)),
        ("Text.twice(name)", static_call("Sharp\\\\Text", "twice", name)),
        ("Text.trimmed(name)", static_call("Sharp\\\\Text", "trimmed", name)),
        ("Loud.capitalized(name)", static_call("Lib\\\\Loud", "capitalized", name)),
        ("Text.quiet(name)", static_call("Sharp\\\\Text", "quiet", name)),
        ("Text.again(name)", static_call("Sharp\\\\Text", "again", name)),
        ("text.secret(name)", method_call("secret")),
        ("text.echoed(name)", method_call("echoed")),
    ];

    for (call, tree) in cases {
        assert_eq!(
            inlined_body("string run(Text text, string name)", &format!("        return {call};\n")),
            tree,
            "{call}"
        );
    }
}

const COUNTER: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Counter.sharp",
    "namespace Sharp;\n\npublic class Counter\n{\n    public Counter(public int count { get; }) { }\n\n    private int raw() => this.count;\n\n    public int current() => this.raw();\n}\n",
);

/// ```php
/// return $counter->current();
/// return $this->rank() >= $other->rank();
/// ```
///
/// No subclass overrides a private method or an enum's method, and each still lowers as its call: a library method
/// whose body calls a private method of its class gives no form, since a copy in another class could not call it, and
/// an enum's method calls its private method on `this`.
#[test]
fn a_call_of_a_private_method_or_an_enum_s_method_lowers_as_its_call() {
    let code = "namespace App.Tenant;\n\nimport Sharp.Counter;\n\nclass Report\n{\n    public int run(Counter counter) => counter.current();\n}\n";
    let level = "enum Level\n{\n    case Low;\n    case High;\n\n    private int rank() => match (this) {\n        Level.Low => 1,\n        Level.High => 2,\n    };\n\n    public bool meets(Level other) => this.rank() >= other.rank();\n}\n";

    assert_eq!(
        Lowered::inlining(code, &[], &[COUNTER]).body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                METHOD_CALL
                  VAR
                    ZVAL "counter"
                  ZVAL "current"
                  ARG_LIST
        "#}
    );
    assert_eq!(
        Lowered::new(level).body_of("meets"),
        indoc! {r#"
            STMT_LIST
              RETURN
                GREATER_EQUAL
                  METHOD_CALL
                    VAR
                      ZVAL "this"
                    ZVAL "rank"
                    ARG_LIST
                  METHOD_CALL
                    VAR
                      ZVAL "other"
                    ZVAL "rank"
                    ARG_LIST
        "#}
    );
}

/// A call of a method the standard library marks `LeanFunction`, as `Math.max`, names the Lean function a law's proof
/// reads it as. A call of an unmarked method, as `Math.sqrt`, and of a plain PHP function through its namespace, as
/// `Lib.capitalize`, name none.
#[test]
fn a_call_names_the_lean_function_its_method_is_marked_with() {
    let code = "namespace App;\n\nimport Lib;\n\nclass Bounds\n{\n    public int largest(int a, int b) => Math.max(a, b);\n\n    public float root(float x) => Math.sqrt(x);\n\n    public string loud(string text) => Lib.capitalize(text);\n}\n";
    let functions = common::checked("src/App/Bounds.sharp", code, &[LOUD, LOUD_HELPERS, LOUD_EXTERNS], |checked| {
        Node::Program(checked.program()).filter_map(|node| match node {
            Node::Expression(expression @ Expression::Call(Call::Method(_))) => {
                Some(checked.types().lean_function(expression).map(|function| function.to_string()))
            }
            _ => None,
        })
    })
    .expect("Bounds is checked");

    assert_eq!(functions, [Some("max".to_owned()), None, None]);
}

/// The unit names each form it inlines once, with the form's fingerprint, which `Reads::inlined` takes.
#[test]
fn the_unit_names_each_form_it_inlines_with_its_fingerprint() {
    let forms = common::checked(TEXT.0, TEXT.1, &[], inline_forms).expect("the library file is checked");
    let (_, capitalized) =
        forms.iter().find(|(name, _)| name == b"Sharp\\Text::capitalized").expect("capitalized has a form");
    let code = "namespace App.Tenant;\n\nimport Sharp.Text;\n\nclass Report\n{\n    public string run(string name) => Text.capitalized(name) + Text.capitalized(name);\n}\n";
    let lowered = Lowered::inlining(code, &[], &[TEXT]);
    let inlined: Vec<(String, u64)> = lowered
        .unit()
        .expect("the source lowers")
        .inlined()
        .iter()
        .map(|read| (String::from_utf8_lossy(read.name.as_bytes()).into_owned(), read.fingerprint))
        .collect();

    assert_eq!(inlined, [("Sharp\\Text::capitalized".to_owned(), capitalized.fingerprint())]);
}

/// The fingerprint `function_type_fingerprint` gives a function type whose effects are `effects`, sorted: the xxh3-64
/// of a mark, then each effect's name and a zero byte.
fn effects_fingerprint(effects: &[&str]) -> u64 {
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hasher.update(&[1]);
    for effect in effects {
        hasher.update(effect.as_bytes());
        hasher.update(&[0]);
    }

    hasher.digest()
}

/// The unit names the function type of each method its file declares with the fingerprint of the effects it lists,
/// which `Reads::function_types` takes, since those effects come from other files. The `parse` spec section 10 gives
/// the class carries its own too, which lists no effect.
#[test]
fn the_unit_names_each_function_type_with_the_fingerprint_of_its_effects() {
    let code = "namespace App.Tenant;\n\nclass Report\n{\n    public int twice(int x) => x * 2;\n}\n";
    let lowered = Lowered::new(code);
    let function_types: Vec<(String, u64)> = lowered
        .unit()
        .expect("the source lowers")
        .function_types()
        .iter()
        .map(|read| (String::from_utf8_lossy(read.name.as_bytes()).into_owned(), read.fingerprint))
        .collect();

    assert_eq!(
        function_types,
        [
            ("App\\Tenant\\Report::parse".to_owned(), effects_fingerprint(&[])),
            ("App\\Tenant\\Report::twice".to_owned(), effects_fingerprint(&[])),
        ]
    );
}

/// Spec sections 25 and 29: each accessor with a body carries its whole type as a method does, which
/// `Method.createDelegate` reads its effects from: a `get` gives the property's type, and a `set` takes it and gives
/// `void`, with the effects of its body and of the observers that run inside it, and a static property's hidden `get`
/// and `set` carry theirs too. A method without a body carries the effects its `uses` lists, which hold each
/// implementation, and an abstract accessor carries none, since each implementation carries its own.
#[test]
fn each_accessor_and_each_method_without_a_body_names_its_function_type() {
    let meter = (
        "src/App/Tenant/Meter.sharp",
        "namespace App.Tenant;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n",
    );
    let code = "namespace App.Tenant;\n\npublic abstract class Report\n{\n    public Report(private Meter meter) { }\n\n    public int doubled => this.meter.now() * 2;\n\n    public int total { get; set => field = value; didSet => this.meter.now(); } = 0;\n\n    public static int stock { get => field; set => field = value; } = 5;\n\n    public abstract int read() uses Meter;\n\n    public abstract string kind { get; }\n}\n";
    let lowered = Lowered::with(code, &[meter]);
    let function_types: Vec<(String, u64)> = lowered
        .unit()
        .expect("the source lowers")
        .function_types()
        .iter()
        .map(|read| (String::from_utf8_lossy(read.name.as_bytes()).into_owned(), read.fingerprint))
        .collect();

    assert_eq!(
        function_types,
        [
            ("App\\Tenant\\Report::$doubled::get".to_owned(), effects_fingerprint(&["App.Tenant.Meter"])),
            ("App\\Tenant\\Report::$stock::get".to_owned(), effects_fingerprint(&[])),
            ("App\\Tenant\\Report::$stock::set".to_owned(), effects_fingerprint(&[])),
            ("App\\Tenant\\Report::$total::set".to_owned(), effects_fingerprint(&["App.Tenant.Meter"])),
            ("App\\Tenant\\Report::read".to_owned(), effects_fingerprint(&["App.Tenant.Meter"])),
        ]
    );
}

/// A compile keeps a file whose function types still list the effects its unit names them with: the fingerprint
/// `function_type_fingerprint` gives each name, from the effects of a method, an accessor or a lambda the compile
/// solves, is the one the lowering gave it.
#[test]
fn the_fingerprint_of_each_function_type_s_name_is_the_one_its_lowering_gave() {
    let meter = (
        "src/App/Tenant/Meter.sharp",
        "namespace App.Tenant;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n",
    );
    let code = "namespace App.Tenant;\n\npublic class Report\n{\n    public Report(private Meter meter) { }\n\n    public int doubled => this.meter.now() * 2;\n\n    public int twice(int x) => x * 2;\n\n    public Function<int(int) uses Meter> scaled() => (int x) => x * this.meter.now();\n}\n";

    let named =
        common::checked_with_effects("src/App/Tenant/Report.sharp", code, &[meter], |checked, codebase, effects| {
            lower(checked)
                .function_types()
                .iter()
                .map(|read| {
                    let name = String::from_utf8_lossy(read.name.as_bytes()).into_owned();
                    (name, read.fingerprint, function_type_fingerprint(codebase, effects, read.name.as_bytes()))
                })
                .collect::<Vec<_>>()
        })
        .expect("the source lowers");

    for kind in ["{closure:", "::$doubled::get", "::twice"] {
        assert!(named.iter().any(|(name, _, _)| name.contains(kind)), "{kind} in {named:?}");
    }
    for (name, lowered, fingerprint) in &named {
        assert_eq!(fingerprint, lowered, "{name}");
    }
    assert!(named.iter().any(|(_, lowered, _)| *lowered == effects_fingerprint(&["App.Tenant.Meter"])), "{named:?}");
}

/// Each node an inlined form copies takes the line of its call, as the call's own nodes would, and each value keeps
/// its own line.
#[test]
fn an_inlined_form_runs_on_the_line_of_its_call() {
    let code = "namespace App.Tenant;\n\nimport Sharp.Text;\n\nclass Report\n{\n    public string run(string name)\n    {\n        return Text.padded(\n            name,\n            4\n        );\n    }\n}\n";
    let lowered = Lowered::inlining(code, &[], &[TEXT]);
    let unit = lowered.unit().expect("the source lowers");
    let lines: Vec<(String, u32)> = unit
        .nodes()
        .iter()
        .filter(|node| node.kind == sharp_kind::SHARP_AST_ZVAL)
        .map(|node| match node.value {
            sharp_value::SHARP_STRING => (String::from_utf8_lossy(unit.text(node.text)).into_owned(), node.line),
            _ => (node.long_value.to_string(), node.line),
        })
        .filter(|(text, _)| ["str_pad", "trim", "name", "4"].contains(&text.as_str()))
        .collect();

    assert_eq!(
        lines,
        [
            ("name".to_owned(), 7),
            ("name".to_owned(), 10),
            ("4".to_owned(), 11),
            ("str_pad".to_owned(), 9),
            ("trim".to_owned(), 9)
        ]
    );
}

/// A form's fingerprint changes with what it runs, and not with the line the library writes it on, because each
/// inlined node takes the line of its call.
#[test]
fn a_form_fingerprint_follows_its_body_and_not_its_lines() {
    let fingerprint = |code: &str| {
        common::checked(TEXT.0, code, &[], inline_forms)
            .expect("the library file is checked")
            .into_iter()
            .find(|(name, _)| name == b"Sharp\\Text::capitalized")
            .map(|(_, form)| form.fingerprint())
            .expect("capitalized has a form")
    };

    assert_eq!(fingerprint(&TEXT.1.replacen("{\n", "{\n\n\n", 1)), fingerprint(TEXT.1));
    assert_ne!(fingerprint(&TEXT.1.replace("ucfirst", "lcfirst")), fingerprint(TEXT.1));
}

/// `Money`, which declares `==`, `+`, unary `-` and `<=>` on lines 7, 9, 11 and 13.
const MONEY: &str = "namespace App;\n\npublic class Money\n{\n    public int hash() => 1;\n\n    public static bool operator ==(Money a, Money b) => true;\n\n    public static Money operator +(Money a, Money b) => new Money();\n\n    public static Money operator -(Money a) => new Money();\n\n    public static int operator <=>(Money a, Money b) => 0;\n}\n";

/// `App\Order`, which extends `Money` and declares no operator.
const ORDER_OF_MONEY: (&str, &str) = ("src/App/Order.sharp", "namespace App;\n\npublic class Order : Money\n{\n}\n");

/// The statements of `run`, declared with `signature` and holding `statements`, in `App\Ledger`, whose `total` holds a
/// `Money` and whose `current()` returns it, lowered beside `Money` and `Order`.
fn ledger_body(signature: &str, statements: &str) -> String {
    let code = format!(
        "namespace App;\n\nclass Ledger\n{{\n    public Money total {{ get; set; }}\n\n    public Ledger(Money total)\n    {{\n        this.total = total;\n    }}\n\n    public Ledger current() => this;\n\n    public {signature}\n    {{\n{statements}    }}\n}}\n"
    );

    Lowered::with(&code, &[("src/App/Money.sharp", MONEY), ORDER_OF_MONEY]).body()
}

/// ```php
/// if ($c === null) { return \App\Money::op_Equality($a, $b); }
/// return !\App\Money::op_Equality($a, $c);
/// ```
///
/// `==` on instances calls the `operator ==` their class declares, and `!=` is its `!`, which is `ZEND_BOOL_NOT`, 14.
/// The method lifts a nullable side itself. `== null` tests for null with `===`, which is 16, and calls nothing.
#[test]
fn equality_of_instances_calls_op_equality_and_inequality_negates_it() {
    assert_eq!(
        ledger_body(
            "bool run(Money a, Money b, Money? c)",
            "        if (c == null) {\n            return a == b;\n        }\n        return a != c;\n"
        ),
        indoc! {r#"
            STMT_LIST
              IF
                IF_ELEM
                  BINARY_OP [16]
                    VAR
                      ZVAL "c"
                    ZVAL null
                  STMT_LIST
                    RETURN
                      STATIC_CALL
                        ZVAL "App\\Money"
                        ZVAL "op_Equality"
                        ARG_LIST
                          VAR
                            ZVAL "a"
                          VAR
                            ZVAL "b"
              RETURN
                UNARY_OP [14]
                  STATIC_CALL
                    ZVAL "App\\Money"
                    ZVAL "op_Equality"
                    ARG_LIST
                      VAR
                        ZVAL "a"
                      VAR
                        ZVAL "c"
        "#}
    );
}

/// ```php
/// if (\App\Money::op_Comparison($a, $b) < 0) { return \App\Money::op_Comparison($a, $b); }
/// return 0;
/// ```
///
/// An ordering compares what `operator <=>` returns with 0, and `<=>` is the call itself. `<` is `ZEND_IS_SMALLER`, 20.
#[test]
fn ordering_instances_compares_op_comparison_with_zero() {
    assert_eq!(
        ledger_body(
            "int run(Money a, Money b)",
            "        if (a < b) {\n            return a <=> b;\n        }\n        return 0;\n"
        ),
        indoc! {r#"
            STMT_LIST
              IF
                IF_ELEM
                  BINARY_OP [20]
                    STATIC_CALL
                      ZVAL "App\\Money"
                      ZVAL "op_Comparison"
                      ARG_LIST
                        VAR
                          ZVAL "a"
                        VAR
                          ZVAL "b"
                    ZVAL 0
                  STMT_LIST
                    RETURN
                      STATIC_CALL
                        ZVAL "App\\Money"
                        ZVAL "op_Comparison"
                        ARG_LIST
                          VAR
                            ZVAL "a"
                          VAR
                            ZVAL "b"
              RETURN
                ZVAL 0
        "#}
    );
}

/// ```php
/// return \App\Money::op_UnaryNegation(\App\Money::op_Addition($a, $b));
/// ```
#[test]
fn arithmetic_on_instances_calls_the_declared_operators() {
    assert_eq!(
        ledger_body("Money run(Money a, Money b)", "        return -(a + b);\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                STATIC_CALL
                  ZVAL "App\\Money"
                  ZVAL "op_UnaryNegation"
                  ARG_LIST
                    STATIC_CALL
                      ZVAL "App\\Money"
                      ZVAL "op_Addition"
                      ARG_LIST
                        VAR
                          ZVAL "a"
                        VAR
                          ZVAL "b"
        "#}
    );
}

/// ```php
/// $this->total = \App\Money::op_Addition($this->total, $price);
/// $receiver#1->total = \App\Money::op_Addition(($receiver#1 = $this->current())->total, $price);
/// ```
///
/// `+=` on an instance assigns what `operator +` returns. A receiver that is not a local or `this` goes into a hidden
/// variable, which the read sets and the write reads, so the receiver runs once.
#[test]
fn a_compound_assignment_to_an_instance_assigns_the_operator_result_and_runs_its_receiver_once() {
    assert_eq!(
        ledger_body("void run(Money price)", "        this.total += price;\n        this.current().total += price;\n"),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                PROP
                  VAR
                    ZVAL "this"
                  ZVAL "total"
                STATIC_CALL
                  ZVAL "App\\Money"
                  ZVAL "op_Addition"
                  ARG_LIST
                    PROP
                      VAR
                        ZVAL "this"
                      ZVAL "total"
                    VAR
                      ZVAL "price"
              ASSIGN
                PROP
                  VAR
                    ZVAL "receiver#1"
                  ZVAL "total"
                STATIC_CALL
                  ZVAL "App\\Money"
                  ZVAL "op_Addition"
                  ARG_LIST
                    PROP
                      ASSIGN
                        VAR
                          ZVAL "receiver#1"
                        METHOD_CALL
                          VAR
                            ZVAL "this"
                          ZVAL "current"
                          ARG_LIST
                      ZVAL "total"
                    VAR
                      ZVAL "price"
        "#}
    );
}

/// ```php
/// return (\strcmp($x, $y) <=> 0) + ($m <=> $n);
/// ```
///
/// `<=>` orders two strings by their bytes, as the other orderings do, and two numbers as PHP's `<=>`, which is
/// `ZEND_SPACESHIP`, 170.
#[test]
fn spaceship_orders_strings_by_their_bytes_and_numbers_as_php() {
    assert_eq!(
        body_in("int run(string x, string y, int m, int n)", "        return (x <=> y) + (m <=> n);\n", &[]),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  BINARY_OP [170]
                    CALL
                      ZVAL "strcmp"
                      ARG_LIST
                        VAR
                          ZVAL "x"
                        VAR
                          ZVAL "y"
                    ZVAL 0
                  BINARY_OP [170]
                    VAR
                      ZVAL "m"
                    VAR
                      ZVAL "n"
        "#}
    );
}

/// ```php
/// return \App\Money::op_Equality($order, $other);
/// ```
///
/// `Order` inherits `operator ==` from `Money`, so the call names the class that declares it.
#[test]
fn equality_of_a_subclass_calls_the_operator_its_parent_declares() {
    assert_eq!(
        ledger_body("bool run(Order order, Order other)", "        return order == other;\n"),
        indoc! {r#"
            STMT_LIST
              RETURN
                STATIC_CALL
                  ZVAL "App\\Money"
                  ZVAL "op_Equality"
                  ARG_LIST
                    VAR
                      ZVAL "order"
                    VAR
                      ZVAL "other"
        "#}
    );
}

/// ```php
/// return \App\Money::op_Comparison(\App\Money::op_Addition(\App\Money::op_UnaryNegation($order), $order), $money) < 0
///     && \App\Money::op_Equality($maybe, $money)
///     && !\App\Money::op_Equality($maybe, $other)
///     && \App\Money::op_Comparison($money, $order) <= 0;
/// ```
///
/// The bridge calls the class the checker chose for every operand shape it accepts: an operator `Order` inherits, unary
/// and binary, a `Money` against an `Order`, a nullable left side of `==`, and two nullable sides of `!=`.
#[test]
fn every_operand_shape_the_checker_accepts_calls_the_class_that_declares_the_operator() {
    assert_eq!(
        ledger_body(
            "bool run(Order order, Money money, Order? maybe, Money? other)",
            "        return (-order + order) < money && maybe == money && maybe != other && money <= order;\n"
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                AND
                  AND
                    AND
                      BINARY_OP [20]
                        STATIC_CALL
                          ZVAL "App\\Money"
                          ZVAL "op_Comparison"
                          ARG_LIST
                            STATIC_CALL
                              ZVAL "App\\Money"
                              ZVAL "op_Addition"
                              ARG_LIST
                                STATIC_CALL
                                  ZVAL "App\\Money"
                                  ZVAL "op_UnaryNegation"
                                  ARG_LIST
                                    VAR
                                      ZVAL "order"
                                VAR
                                  ZVAL "order"
                            VAR
                              ZVAL "money"
                        ZVAL 0
                      STATIC_CALL
                        ZVAL "App\\Money"
                        ZVAL "op_Equality"
                        ARG_LIST
                          VAR
                            ZVAL "maybe"
                          VAR
                            ZVAL "money"
                    UNARY_OP [14]
                      STATIC_CALL
                        ZVAL "App\\Money"
                        ZVAL "op_Equality"
                        ARG_LIST
                          VAR
                            ZVAL "maybe"
                          VAR
                            ZVAL "other"
                  BINARY_OP [21]
                    STATIC_CALL
                      ZVAL "App\\Money"
                      ZVAL "op_Comparison"
                      ARG_LIST
                        VAR
                          ZVAL "money"
                        VAR
                          ZVAL "order"
                    ZVAL 0
        "#}
    );
}

/// Spec section 19: two lists whose elements may each be a list or a string compare element by element, each pair by
/// the running values, since only the running value tells a list from a string.
/// ```php
/// return (fn (${'lhs#1'}, ${'rhs#2'}) => \count(${'lhs#1'}) === \count(${'rhs#2'})
///     && \array_all(${'lhs#1'}, fn (${'element#3'}, ${'key#4'}) => \array_key_exists(${'key#4'}, ${'rhs#2'})
///         && \Sharp\Internal\equals(${'element#3'}, ${'rhs#2'}[${'key#4'}])))($a, $b);
/// ```
#[test]
fn equality_of_lists_whose_elements_may_be_a_list_or_a_string_compares_each_pair_when_the_code_runs() {
    assert_eq!(
        body_in("bool run(List<List<int>|string> a, List<List<int>|string> b)", "        return a == b;\n", &[]),
        indoc! {r#"
            STMT_LIST
              RETURN
                CALL
                  ARROW_FUNC "" @9-9
                    PARAM_LIST
                      PARAM
                        null
                        ZVAL "lhs#1"
                        null
                        null
                        null
                        null
                      PARAM
                        null
                        ZVAL "rhs#2"
                        null
                        null
                        null
                        null
                    null
                    AND
                      BINARY_OP [16]
                        CALL
                          ZVAL "count"
                          ARG_LIST
                            VAR
                              ZVAL "lhs#1"
                        CALL
                          ZVAL "count"
                          ARG_LIST
                            VAR
                              ZVAL "rhs#2"
                      CALL
                        ZVAL "array_all"
                        ARG_LIST
                          VAR
                            ZVAL "lhs#1"
                          ARROW_FUNC "" @9-9
                            PARAM_LIST
                              PARAM
                                null
                                ZVAL "element#3"
                                null
                                null
                                null
                                null
                              PARAM
                                null
                                ZVAL "key#4"
                                null
                                null
                                null
                                null
                            null
                            AND
                              CALL
                                ZVAL "array_key_exists"
                                ARG_LIST
                                  VAR
                                    ZVAL "key#4"
                                  VAR
                                    ZVAL "rhs#2"
                              CALL
                                ZVAL "Sharp\\Internal\\equals"
                                ARG_LIST
                                  VAR
                                    ZVAL "element#3"
                                  DIM
                                    VAR
                                      ZVAL "rhs#2"
                                    VAR
                                      ZVAL "key#4"
                            null
                            null
                    null
                    null
                  ARG_LIST
                    VAR
                      ZVAL "a"
                    VAR
                      ZVAL "b"
        "#}
    );
}

/// Spec section 10: the struct `Point`, whose `==` compares an `int`, a `float` and a nullable `Money`.
/// ```php
/// $a = …;
/// $b = …;
/// return $a == $b
///     && !(fn (${'lhs#1'}, ${'rhs#2'}) => ${'lhs#1'} === null || ${'rhs#2'} === null ? ${'lhs#1'} === ${'rhs#2'}
///         : \count(${'lhs#1'}) === \count(${'rhs#2'}) && \array_all(${'lhs#1'}, fn (${'element#3'}, ${'key#4'}) =>
///             \array_key_exists(${'key#4'}, ${'rhs#2'}) && (float) ${'element#3'} === ${'rhs#2'}[${'key#4'}]))($c, $d)
///     && $c === $e;
/// ```
///
/// Spec section 19 compares two collections element by element, each with its element's own `==`. Two `Map`s are
/// PHP's `==` on the objects, which the engine runs key by key in any order with each value's `==`. An int list
/// compared with a float list compares each pair as two floats, and a side that may be null equals only null. Two lists
/// whose elements compare by `===` are one `===`, which PHP runs on arrays in order.
#[test]
fn equality_of_two_collections_compares_each_element_with_its_own_equality() {
    assert_eq!(
        body_in(
            "bool run(Map<string, int> a, Map<string, int> b, List<int> c, List<float>? d, List<int>? e)",
            "        return a == b && c != d && c == e;\n",
            &[]
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "a"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "a"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "a"
                                  VAR
                                    ZVAL "a"
                    ZVAL "string, int"
                  VAR
                    ZVAL "a"
              ASSIGN
                VAR
                  ZVAL "b"
                CONDITIONAL
                  CALL
                    ZVAL "is_array"
                    ARG_LIST
                      VAR
                        ZVAL "b"
                  SHARP_TYPE_ARGS
                    NEW
                      ZVAL "Sharp\\Map"
                      ARG_LIST
                        CALL
                          ZVAL "array_merge"
                          ARG_LIST
                            ARRAY [3]
                            UNPACK
                              CALL
                                ZVAL "array_map"
                                ARG_LIST
                                  ARROW_FUNC "" @7-7
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "key#1"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "value#2"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    ARRAY [3]
                                      ARRAY_ELEM
                                        CAST [6]
                                          VAR
                                            ZVAL "key#1"
                                        null
                                      ARRAY_ELEM
                                        VAR
                                          ZVAL "value#2"
                                        null
                                    null
                                    null
                                  CALL
                                    ZVAL "array_keys"
                                    ARG_LIST
                                      VAR
                                        ZVAL "b"
                                  VAR
                                    ZVAL "b"
                    ZVAL "string, int"
                  VAR
                    ZVAL "b"
              RETURN
                AND
                  AND
                    BINARY_OP [18]
                      VAR
                        ZVAL "a"
                      VAR
                        ZVAL "b"
                    UNARY_OP [14]
                      CALL
                        ARROW_FUNC "" @9-9
                          PARAM_LIST
                            PARAM
                              null
                              ZVAL "lhs#1"
                              null
                              null
                              null
                              null
                            PARAM
                              null
                              ZVAL "rhs#2"
                              null
                              null
                              null
                              null
                          null
                          CONDITIONAL
                            OR
                              BINARY_OP [16]
                                VAR
                                  ZVAL "lhs#1"
                                ZVAL null
                              BINARY_OP [16]
                                VAR
                                  ZVAL "rhs#2"
                                ZVAL null
                            BINARY_OP [16]
                              VAR
                                ZVAL "lhs#1"
                              VAR
                                ZVAL "rhs#2"
                            AND
                              BINARY_OP [16]
                                CALL
                                  ZVAL "count"
                                  ARG_LIST
                                    VAR
                                      ZVAL "lhs#1"
                                CALL
                                  ZVAL "count"
                                  ARG_LIST
                                    VAR
                                      ZVAL "rhs#2"
                              CALL
                                ZVAL "array_all"
                                ARG_LIST
                                  VAR
                                    ZVAL "lhs#1"
                                  ARROW_FUNC "" @9-9
                                    PARAM_LIST
                                      PARAM
                                        null
                                        ZVAL "element#3"
                                        null
                                        null
                                        null
                                        null
                                      PARAM
                                        null
                                        ZVAL "key#4"
                                        null
                                        null
                                        null
                                        null
                                    null
                                    AND
                                      CALL
                                        ZVAL "array_key_exists"
                                        ARG_LIST
                                          VAR
                                            ZVAL "key#4"
                                          VAR
                                            ZVAL "rhs#2"
                                      BINARY_OP [16]
                                        CAST [5]
                                          VAR
                                            ZVAL "element#3"
                                        DIM
                                          VAR
                                            ZVAL "rhs#2"
                                          VAR
                                            ZVAL "key#4"
                                    null
                                    null
                          null
                          null
                        ARG_LIST
                          VAR
                            ZVAL "c"
                          VAR
                            ZVAL "d"
                  BINARY_OP [16]
                    VAR
                      ZVAL "c"
                    VAR
                      ZVAL "e"
        "#}
    );
}

/// `App\Order`, a PHP class, `App\RushOrder`, its subclass with its own `total`, and `App\Receipt`, a final class.
const ORDERS: (&str, &str) = (
    "src/App/Order.php",
    "<?php namespace App; class Order { public int $amount = 0; } class RushOrder extends Order { public function total(int $extra): int { return 9; } } final class Receipt { public int $amount = 0; }",
);

/// `App\Text\Extensions`, a project's extensions on `string`, on `App\Order`, on `App\Receipt` and on `Any`.
const EXTENSIONS: (&str, &str) = (
    "src/App/Text/Extensions.sharp",
    "namespace App.Text;\n\nimport App.Order;\nimport App.Receipt;\n\npublic static class Extensions\n{\n    extension(string value)\n    {\n        public string slug(string separator) => value + separator;\n\n        public bool isBlank => value == \"\";\n    }\n\n    extension(Order order)\n    {\n        public int total(int extra) => order.amount + extra;\n\n        public bool isEmpty => order.amount == 0;\n    }\n\n    extension(Receipt receipt)\n    {\n        public int paid() => receipt.amount;\n    }\n\n    extension(Any value)\n    {\n        public string kind => \"value\";\n    }\n}\n",
);

/// The statements of `run`, declared with `signature` and holding `statements`, in a class that imports `Order`,
/// `Receipt` and the extensions on them, lowered beside them.
fn extension_body(signature: &str, statements: &str) -> String {
    let code = format!(
        "namespace App.Tenant;\n\nimport App.Order;\nimport App.Receipt;\nimport App.Text.Extensions;\n\nclass Report\n{{\n    public {signature}\n    {{\n{statements}    }}\n}}\n"
    );

    Lowered::with(&code, &[ORDERS, EXTENSIONS]).body()
}

/// ```php
/// return \App\Text\Extensions::slug($title, '-') . \App\Text\Extensions::isBlank($title)
///     . \App\Text\Extensions::paid($receipt) . \App\Text\Extensions::total($order, 2)
///     . \App\Text\Extensions::isEmpty($order) . \App\Text\Extensions::kind($value);
/// ```
///
/// Spec section 26: a member an extension adds runs as the static call of its method with the receiver first, for a
/// method and a computed property alike, on any receiver: a `string`, an object of a final class or of a class a
/// subclass can extend, and a value of `Any`. The checker chose it from the type the code shows. Called through its
/// class, as `Extensions.total(order, 2)`, it is that static call already, as in C#.
#[test]
fn an_extension_member_is_the_static_call_of_its_method() {
    assert_eq!(
        extension_body(
            "string run(string title, Receipt receipt, Order order, Any value)",
            "        return title.slug(\"-\") + (title.isBlank ? \"y\" : \"n\") + (string) receipt.paid()\n            + (string) order.total(2) + (order.isEmpty ? \"y\" : \"n\") + value.kind;\n"
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  BINARY_OP [8]
                    BINARY_OP [8]
                      BINARY_OP [8]
                        BINARY_OP [8]
                          STATIC_CALL
                            ZVAL "App\\Text\\Extensions"
                            ZVAL "slug"
                            ARG_LIST
                              VAR
                                ZVAL "title"
                              ZVAL "-"
                          CONDITIONAL [1]
                            STATIC_CALL
                              ZVAL "App\\Text\\Extensions"
                              ZVAL "isBlank"
                              ARG_LIST
                                VAR
                                  ZVAL "title"
                            ZVAL "y"
                            ZVAL "n"
                        CAST [6]
                          STATIC_CALL
                            ZVAL "App\\Text\\Extensions"
                            ZVAL "paid"
                            ARG_LIST
                              VAR
                                ZVAL "receipt"
                      CAST [6]
                        STATIC_CALL
                          ZVAL "App\\Text\\Extensions"
                          ZVAL "total"
                          ARG_LIST
                            VAR
                              ZVAL "order"
                            ZVAL 2
                    CONDITIONAL [1]
                      STATIC_CALL
                        ZVAL "App\\Text\\Extensions"
                        ZVAL "isEmpty"
                        ARG_LIST
                          VAR
                            ZVAL "order"
                      ZVAL "y"
                      ZVAL "n"
                  STATIC_CALL
                    ZVAL "App\\Text\\Extensions"
                    ZVAL "kind"
                    ARG_LIST
                      VAR
                        ZVAL "value"
        "#}
    );
    assert_eq!(
        extension_body(
            "string run(Order order)",
            "        return (string) Extensions.total(order, 2) + (Extensions.isEmpty(order) ? \"y\" : \"n\");\n"
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  CAST [6]
                    STATIC_CALL
                      ZVAL "App\\Text\\Extensions"
                      ZVAL "total"
                      ARG_LIST
                        VAR
                          ZVAL "order"
                        ZVAL 2
                  CONDITIONAL [1]
                    STATIC_CALL
                      ZVAL "App\\Text\\Extensions"
                      ZVAL "isEmpty"
                      ARG_LIST
                        VAR
                          ZVAL "order"
                    ZVAL "y"
                    ZVAL "n"
        "#}
    );
}

/// ```php
/// return match (true) {
///     ($q = $p) instanceof \App\Point && \App\Point::op_Equality($q, $origin) => "origin",
///     default => "elsewhere",
/// };
/// ```
///
/// A pattern takes types and constants only, so a local's value is compared in `when`, spec section 21. Its `==` is
/// section 19's, so a struct subject matches an equal struct through the struct's `op_Equality`.
#[test]
fn a_struct_compared_in_when_runs_its_op_equality() {
    assert_eq!(
        Lowered::with(
            "namespace App;\n\nclass Report\n{\n    public string run(Point p, Point origin)\n    {\n        return match (p) {\n            Point q when q == origin => \"origin\",\n            default => \"elsewhere\",\n        };\n    }\n}\n",
            &[("src/App/Point.sharp", POINT), ("src/App/Money.sharp", MONEY)]
        )
        .body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                MATCH
                  ZVAL true
                  MATCH_ARM_LIST
                    MATCH_ARM
                      EXPR_LIST
                        AND
                          INSTANCEOF
                            ASSIGN
                              VAR
                                ZVAL "q"
                              VAR
                                ZVAL "p"
                            ZVAL "App\\Point"
                          STATIC_CALL
                            ZVAL "App\\Point"
                            ZVAL "op_Equality"
                            ARG_LIST
                              VAR
                                ZVAL "q"
                              VAR
                                ZVAL "origin"
                      ZVAL "origin"
                    MATCH_ARM
                      null
                      ZVAL "elsewhere"
        "#}
    );
}

/// ```php
/// $order = new \App\RushOrder();
/// $rush = new \App\RushOrder();
/// return \App\Text\Extensions::total($order, 2) + $rush->total(2);
/// ```
///
/// Spec section 26: the type the code shows chooses the member, as in C# and Kotlin. On a value shown as an `Order`,
/// the extension runs though the object is a `RushOrder` with its own `total`. On a value shown as a `RushOrder`, its
/// own `total` runs.
#[test]
fn the_type_the_code_shows_chooses_between_an_extension_and_a_subclass_member() {
    let code = "namespace App.Tenant;\n\nimport App.Order;\nimport App.RushOrder;\nimport App.Text.Extensions;\n\nclass Report\n{\n    public int run()\n    {\n        Order order = new RushOrder();\n        RushOrder rush = new RushOrder();\n        return order.total(2) + rush.total(2);\n    }\n}\n";

    assert_eq!(
        Lowered::with(code, &[ORDERS, EXTENSIONS]).body(),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "order"
                NEW
                  ZVAL "App\\RushOrder"
                  ARG_LIST
              ASSIGN
                VAR
                  ZVAL "rush"
                NEW
                  ZVAL "App\\RushOrder"
                  ARG_LIST
              RETURN
                BINARY_OP [1]
                  STATIC_CALL
                    ZVAL "App\\Text\\Extensions"
                    ZVAL "total"
                    ARG_LIST
                      VAR
                        ZVAL "order"
                      ZVAL 2
                  METHOD_CALL
                    VAR
                      ZVAL "rush"
                    ZVAL "total"
                    ARG_LIST
                      ZVAL 2
        "#}
    );
}

/// `Sharp\Key`, the attribute the standard library declares, as php-sharp writes it.
const KEY: (&str, &str) = (
    "src/Sharp/Key.sharp",
    "namespace Sharp;\n\nimport Attribute;\n\n[Attribute(Attribute.TARGET_PARAMETER | Attribute.TARGET_PROPERTY)]\npublic class Key\n{\n    public Key(public string name { get; }) { }\n}\n",
);

/// ```php
/// public static function '#fields'(): array
/// {
///     return [['id', 'ticket_id', 'int', true, false], ['seats', 'seats', 'int', true, true], ['note', 'note', 'string', false, true], ['owner', 'owner', 'string?', false, false]];
/// }
///
/// public static function parse(array|object $value): \Sharp\Result
/// {
///     return \Sharp\Internal\parseAs('App\Ticket', $value, false);
/// }
/// ```
///
/// Spec section 10: the engine's reader builds a struct by the rows of its `#fields`: each main constructor parameter
/// under its key, which `[Key]` renames, then each other stored property, each with whether a missing
/// key leaves it to its default. It records every bad or missing field, gives them all in one `Err`, and passes the
/// parameters by name, so a missing key takes its parameter's default, and a missing `T?` property is null. A
/// parameter that reads the key of a property the main constructor doesn't set is refused, so `parse` never leaves
/// that property unset.
#[test]
fn a_struct_parses_each_field_from_its_key_and_creates_itself_through_its_main_constructor() {
    let lowered = Lowered::with(
        "namespace App;\n\nimport Sharp.Key;\n\npublic struct Ticket\n{\n    public Ticket([Key(\"ticket_id\")] public int id { get; }, public int seats { get; } = 1) { }\n\n    public string note { get; init; } = \"\";\n\n    public string? owner { get; init; }\n}\n",
        &[KEY],
    );

    assert_eq!(
        [lowered.declared("#fields"), lowered.declared("parse")].join("\n"),
        indoc! {r##"
            METHOD [17] "#fields" @5-5
              PARAM_LIST
              null
              STMT_LIST
                RETURN
                  ARRAY [3]
                    ARRAY_ELEM
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "id"
                          null
                        ARRAY_ELEM
                          ZVAL "ticket_id"
                          null
                        ARRAY_ELEM
                          ZVAL "int"
                          null
                        ARRAY_ELEM
                          ZVAL true
                          null
                        ARRAY_ELEM
                          ZVAL false
                          null
                        ARRAY_ELEM
                          ZVAL "App\\Ticket"
                          null
                      null
                    ARRAY_ELEM
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "seats"
                          null
                        ARRAY_ELEM
                          ZVAL "seats"
                          null
                        ARRAY_ELEM
                          ZVAL "int"
                          null
                        ARRAY_ELEM
                          ZVAL true
                          null
                        ARRAY_ELEM
                          ZVAL true
                          null
                        ARRAY_ELEM
                          ZVAL "App\\Ticket"
                          null
                      null
                    ARRAY_ELEM
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "note"
                          null
                        ARRAY_ELEM
                          ZVAL "note"
                          null
                        ARRAY_ELEM
                          ZVAL "string"
                          null
                        ARRAY_ELEM
                          ZVAL false
                          null
                        ARRAY_ELEM
                          ZVAL true
                          null
                        ARRAY_ELEM
                          ZVAL "App\\Ticket"
                          null
                      null
                    ARRAY_ELEM
                      ARRAY [3]
                        ARRAY_ELEM
                          ZVAL "owner"
                          null
                        ARRAY_ELEM
                          ZVAL "owner"
                          null
                        ARRAY_ELEM
                          ZVAL "string?"
                          null
                        ARRAY_ELEM
                          ZVAL false
                          null
                        ARRAY_ELEM
                          ZVAL false
                          null
                        ARRAY_ELEM
                          ZVAL "App\\Ticket"
                          null
                      null
              null
              null

            METHOD [17] "parse" @5-5
              PARAM_LIST
                PARAM
                  TYPE_UNION
                    TYPE [7]
                    ZVAL [1] "object"
                  ZVAL "value"
                  null
                  null
                  null
                  null
              null
              STMT_LIST
                RETURN
                  CALL
                    ZVAL "Sharp\\Internal\\parseAs"
                    ARG_LIST
                      ZVAL "App\\Ticket"
                      VAR
                        ZVAL "value"
                      ZVAL false
              SHARP_TYPE_ARGS
                ZVAL "Sharp\\Result"
                ZVAL "Function<Sharp.Result<App.Ticket, Sharp.ParseError>(Map<string, Any?>|Object)>"
              null
        "##}
    );
    assert_eq!(
        Lowered::new(
            "namespace App;\n\npublic struct Split\n{\n    public Split(int celsius) { this.reading = celsius; }\n\n    public int celsius { get; init; }\n\n    public int reading { get; init; }\n\n    public static Split read(Map<string, Any?> input) => Split.parse(input).unwrap();\n}\n"
        )
        .diagnostics(),
        [
            "11:58 compile error: `celsius` is read twice in `Split`: by the main constructor parameter `celsius` and the property `celsius`."
        ]
    );
}

/// Spec section 10: no input holds a function, so a struct with a function field, also in a list or a tuple, lowers
/// with no `parse`, which the checker refuses where it is called. A struct with a pure enum field keeps it, as the enum
/// has a type text, and the checker refuses that call too.
#[test]
fn a_struct_that_holds_a_function_has_no_parse() {
    let methods = |code: &str| {
        let lowered = Lowered::with(
            code,
            &[("src/App/Mood.sharp", "namespace App;\n\npublic enum Mood\n{\n    case Calm;\n}\n")],
        );

        lowered
            .nodes()
            .iter()
            .filter(|node| node.kind == sharp_kind::SHARP_AST_METHOD)
            .map(|node| lowered.text(node.text))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        methods(
            "namespace App;\n\npublic struct Rule\n{\n    public Rule(public Function<bool(int)> check { get; }) { }\n\n    public bool allows(int value) => this.check(value);\n}\n"
        ),
        ["__construct", "allows", "op_Equality", "#json"]
    );
    assert_eq!(
        methods(
            "namespace App;\n\npublic struct Makers\n{\n    public Makers(public List<Function<int()>> builders { get; }) { }\n}\n"
        ),
        ["__construct", "op_Equality", "#json"]
    );
    assert_eq!(
        methods(
            "namespace App;\n\npublic struct Hooks\n{\n    public Hooks(public [string, Function<int()>] named { get; }) { }\n}\n"
        ),
        ["__construct", "op_Equality", "#json"]
    );
    assert_eq!(
        methods("namespace App;\n\npublic struct Feeling\n{\n    public Feeling(public Mood mood { get; }) { }\n}\n"),
        ["__construct", "op_Equality", "#fields", "parse", "#json"]
    );
}

const POINT: &str = "namespace App;\n\npublic struct Point\n{\n    public Point(public int x { get; }, public float y { get; }, public Money? total { get; }) { }\n\n    public Point moved(int dx) => new Point(this.x + dx, this.y, this.total);\n}\n";

/// ```php
/// final class Point implements \Sharp\Struct
/// {
///     public function __construct(public readonly int $x, public readonly float $y, public readonly ?\App\Money $total) {}
///
///     public function moved(int $dx): \App\Point { return new \App\Point($this->x + $dx, $this->y, $this->total); }
///
///     public static function op_Equality(mixed $a, mixed $b): bool
///     {
///         if ($a instanceof \App\Point && $b instanceof \App\Point) {
///             return $a->x === $b->x && $a->y === $b->y && \App\Money::op_Equality($a->total, $b->total);
///         }
///         return $a === $b;
///     }
/// }
/// ```
///
/// A struct is a final class, `ZEND_ACC_FINAL` being 32, that implements its header's interfaces and `\Sharp\Struct`,
/// which the engine lets only a `.sharp` class implement, and whose get-only properties are `readonly`, 128. Its `==` is the
/// `op_Equality` the bridge writes: two instances of the struct are equal when each property equals its pair by the
/// property's own `==`, and any other pair, `null` included, is equal only when identical. The parameters take `mixed`,
/// so an `Any?` compares with a struct. A static field and a computed property hold no part of the value, so `==`
/// compares neither. The static field `made` is `[32788]`, `ZEND_ACC_FIELD | ZEND_ACC_STATIC | ZEND_ACC_PRIVATE`. A struct that declares `operator ==` gets no `op_Equality` of the bridge's: `==` calls its own,
/// whatever it holds.
#[test]
fn a_struct_is_a_final_class_whose_op_equality_compares_each_property() {
    assert_eq!(
        Lowered::with(
            &POINT.replace("public struct Point\n", "public struct Point : Shape\n").replace(
                "    public Point moved(",
                "    private static int made = 0;\n\n    public float sum { get => this.x + this.y; }\n\n    public Point moved("
            ),
            &[
                ("src/App/Money.sharp", MONEY),
                ("src/App/Shape.sharp", "namespace App;\n\npublic interface Shape\n{\n}\n")
            ]
        )
        .tree(),
        indoc! {r#"
            STMT_LIST
              DECLARE
                CONST_DECL
                  CONST_ELEM
                    ZVAL "strict_types"
                    ZVAL 1
                    null
                null
              NAMESPACE
                ZVAL "App"
                null
              CLASS [32] "Point" @3-12
                null
                NAME_LIST
                  ZVAL "App\\Shape"
                  ZVAL "Sharp\\Struct"
                STMT_LIST
                  METHOD [1] "__construct" @5-5
                    PARAM_LIST
                      PARAM [129]
                        ZVAL [1] "int"
                        ZVAL "x"
                        null
                        null
                        null
                        null
                      PARAM [129]
                        ZVAL [1] "float"
                        ZVAL "y"
                        null
                        null
                        null
                        null
                      PARAM [129]
                        ZVAL [256] "App\\Money"
                        ZVAL "total"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                    null
                    null
                  PROP_GROUP [32788]
                    ZVAL [1] "int"
                    PROP_DECL
                      PROP_ELEM
                        ZVAL "made"
                        ZVAL 0
                        null
                        null
                    null
                  PROP_GROUP [1]
                    ZVAL [1] "float"
                    PROP_DECL
                      PROP_ELEM
                        ZVAL "sum"
                        null
                        null
                        STMT_LIST
                          PROPERTY_HOOK "get" @9-9
                            null
                            null
                            PROPERTY_HOOK_SHORT_BODY
                              BINARY_OP [1]
                                PROP
                                  VAR
                                    ZVAL "this"
                                  ZVAL "x"
                                PROP
                                  VAR
                                    ZVAL "this"
                                  ZVAL "y"
                            SHARP_TYPE_ARGS
                              null
                              ZVAL "Function<float()>"
                            null
                    null
                  METHOD [1] "moved" @11-11
                    PARAM_LIST
                      PARAM
                        ZVAL [1] "int"
                        ZVAL "dx"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      RETURN
                        NEW
                          ZVAL "App\\Point"
                          ARG_LIST
                            BINARY_OP [1]
                              PROP
                                VAR
                                  ZVAL "this"
                                ZVAL "x"
                              VAR
                                ZVAL "dx"
                            PROP
                              VAR
                                ZVAL "this"
                              ZVAL "y"
                            PROP
                              VAR
                                ZVAL "this"
                              ZVAL "total"
                    SHARP_TYPE_ARGS
                      ZVAL "App\\Point"
                      ZVAL "Function<App.Point(int)>"
                    null
                  METHOD [17] "op_Equality" @3-3
                    PARAM_LIST
                      PARAM
                        ZVAL [1] "mixed"
                        ZVAL "a"
                        null
                        null
                        null
                        null
                      PARAM
                        ZVAL [1] "mixed"
                        ZVAL "b"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      IF
                        IF_ELEM
                          AND
                            INSTANCEOF
                              VAR
                                ZVAL "a"
                              ZVAL "App\\Point"
                            INSTANCEOF
                              VAR
                                ZVAL "b"
                              ZVAL "App\\Point"
                          STMT_LIST
                            RETURN
                              AND
                                AND
                                  BINARY_OP [16]
                                    PROP
                                      VAR
                                        ZVAL "a"
                                      ZVAL "x"
                                    PROP
                                      VAR
                                        ZVAL "b"
                                      ZVAL "x"
                                  BINARY_OP [16]
                                    PROP
                                      VAR
                                        ZVAL "a"
                                      ZVAL "y"
                                    PROP
                                      VAR
                                        ZVAL "b"
                                      ZVAL "y"
                                STATIC_CALL
                                  ZVAL "App\\Money"
                                  ZVAL "op_Equality"
                                  ARG_LIST
                                    PROP
                                      VAR
                                        ZVAL "a"
                                      ZVAL "total"
                                    PROP
                                      VAR
                                        ZVAL "b"
                                      ZVAL "total"
                      RETURN
                        BINARY_OP [16]
                          VAR
                            ZVAL "a"
                          VAR
                            ZVAL "b"
                    ZVAL [1] "bool"
                    null
                  SHARP_CLASS_METADATA
                    null
                    null
                    null
                    ZVAL "\n$made set private: int\n$sum: float\n$total: App.Money?\n$x: int\n$y: float\n__construct: Function<Any?(int, float, App.Money?)>\nmoved: Function<App.Point(int)>\nop_Equality: Function<bool(Any?, Any?)>\nparse: Function<Sharp.Result<App.Point, Sharp.ParseError>(Map<string, Any?>|Object)>"
                null
                null
        "#}
    );

    let declared = Lowered::new(
        "namespace App;\n\npublic struct Rule\n{\n    public Rule(public string name { get; }, public Function<bool(int)> check { get; }) { }\n\n    public static bool operator ==(Rule a, Rule b) => a.name == b.name;\n\n    public int hash() => 7;\n\n    public bool run(Rule other) => this == other;\n}\n",
    );
    assert_eq!(
        declared
            .nodes()
            .iter()
            .filter(|node| node.kind == sharp_kind::SHARP_AST_METHOD)
            .map(|node| declared.text(node.text))
            .collect::<Vec<_>>(),
        ["__construct", "op_Equality", "hash", "run", "#json"]
    );
    assert_eq!(
        declared.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                STATIC_CALL
                  ZVAL "App\\Rule"
                  ZVAL "op_Equality"
                  ARG_LIST
                    VAR
                      ZVAL "this"
                    VAR
                      ZVAL "other"
        "#}
    );
}

/// ```php
/// public static function op_Equality(mixed $a, mixed $b): bool
/// {
///     if ($a instanceof \App\Seat && $b instanceof \App\Seat) {
///         return $a->label === $b->label && $a->row === $b->row && \App\Spot::op_Equality($a->spot, $b->spot)
///             && $a->kind === $b->kind;
///     }
///     return $a === $b;
/// }
/// ```
///
/// Spec section 19: a field is part of a struct's value as a property is, so the struct's `op_Equality` compares each
/// field by the field's own `==`, in the order the struct declares them, a main constructor's property before the
/// fields after it: a nested struct through its `op_Equality`, and a `string`, an `int` and an enum case by `===`. A
/// field whose type has no `==`, as a class that declares no `operator ==`, gives the struct none, so `==` on it is
/// refused before lowering and never runs as `===`.
#[test]
fn a_struct_s_op_equality_compares_each_field_by_its_own_equality() {
    let seat = "namespace App;\n\npublic struct Seat\n{\n    public Seat(public string label { get; }, int row, Spot spot, Size kind)\n    {\n        this.row = row;\n        this.spot = spot;\n        this.kind = kind;\n    }\n\n    private int row;\n\n    private Spot spot;\n\n    private Size kind;\n\n    public bool run(Seat other) => this == other;\n}\n";
    let library = [
        (
            "src/App/Spot.sharp",
            "namespace App;\n\npublic struct Spot\n{\n    private int x;\n\n    public Spot(int x)\n    {\n        this.x = x;\n    }\n}\n",
        ),
        ("src/App/Size.sharp", "namespace App;\n\npublic enum Size : string\n{\n    case Big = \"big\";\n}\n"),
        ("src/App/Plan.sharp", "namespace App;\n\npublic class Plan\n{\n}\n"),
    ];
    let lowered = Lowered::with(seat, &library);

    assert_eq!(
        lowered.declared("op_Equality"),
        indoc! {r#"
            METHOD [17] "op_Equality" @3-3
              PARAM_LIST
                PARAM
                  ZVAL [1] "mixed"
                  ZVAL "a"
                  null
                  null
                  null
                  null
                PARAM
                  ZVAL [1] "mixed"
                  ZVAL "b"
                  null
                  null
                  null
                  null
              null
              STMT_LIST
                IF
                  IF_ELEM
                    AND
                      INSTANCEOF
                        VAR
                          ZVAL "a"
                        ZVAL "App\\Seat"
                      INSTANCEOF
                        VAR
                          ZVAL "b"
                        ZVAL "App\\Seat"
                    STMT_LIST
                      RETURN
                        AND
                          AND
                            AND
                              BINARY_OP [16]
                                PROP
                                  VAR
                                    ZVAL "a"
                                  ZVAL "label"
                                PROP
                                  VAR
                                    ZVAL "b"
                                  ZVAL "label"
                              BINARY_OP [16]
                                PROP
                                  VAR
                                    ZVAL "a"
                                  ZVAL "row"
                                PROP
                                  VAR
                                    ZVAL "b"
                                  ZVAL "row"
                            STATIC_CALL
                              ZVAL "App\\Spot"
                              ZVAL "op_Equality"
                              ARG_LIST
                                PROP
                                  VAR
                                    ZVAL "a"
                                  ZVAL "spot"
                                PROP
                                  VAR
                                    ZVAL "b"
                                  ZVAL "spot"
                          BINARY_OP [16]
                            PROP
                              VAR
                                ZVAL "a"
                              ZVAL "kind"
                            PROP
                              VAR
                                ZVAL "b"
                              ZVAL "kind"
                RETURN
                  BINARY_OP [16]
                    VAR
                      ZVAL "a"
                    VAR
                      ZVAL "b"
              ZVAL [1] "bool"
              null
        "#}
    );
    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                STATIC_CALL
                  ZVAL "App\\Seat"
                  ZVAL "op_Equality"
                  ARG_LIST
                    VAR
                      ZVAL "this"
                    VAR
                      ZVAL "other"
        "#}
    );

    assert_eq!(
        Lowered::with(&seat.replace("Size", "Plan"), &library).diagnostics(),
        ["18:36 compile error: `Seat` can't compare by value: `kind` is a `Plan`, which declares no `operator ==`."]
    );
}

/// ```php
/// return \App\Rush\Ranks::rank($rush) + \App\Text\Ranks::rank($order);
/// ```
///
/// Spec section 26: of two imported extensions that fit, the one whose receiver is the most specific runs, as in C# and
/// Kotlin: `Rush.Ranks` on a value shown as a `RushOrder`, and `Text.Ranks` on one shown as an `Order`.
#[test]
fn the_extension_with_the_most_specific_receiver_runs() {
    let orders = (
        "src/App/Text/Ranks.sharp",
        "namespace App.Text;\n\nimport App.Order;\n\npublic static class Ranks\n{\n    extension(Order order)\n    {\n        public int rank() => 1;\n    }\n}\n",
    );
    let rush = (
        "src/App/Rush/Ranks.sharp",
        "namespace App.Rush;\n\nimport App.RushOrder;\n\npublic static class Ranks\n{\n    extension(RushOrder order)\n    {\n        public int rank() => 2;\n    }\n}\n",
    );
    let code = "namespace App.Tenant;\n\nimport App.Order;\nimport App.RushOrder;\nimport App.Rush.Ranks as RushRanks;\nimport App.Text.Ranks;\n\nclass Report\n{\n    public int run(RushOrder rush, Order order)\n    {\n        return rush.rank() + order.rank();\n    }\n}\n";

    assert_eq!(
        Lowered::with(code, &[ORDERS, orders, rush]).body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [1]
                  STATIC_CALL
                    ZVAL "App\\Rush\\Ranks"
                    ZVAL "rank"
                    ARG_LIST
                      VAR
                        ZVAL "rush"
                  STATIC_CALL
                    ZVAL "App\\Text\\Ranks"
                    ZVAL "rank"
                    ARG_LIST
                      VAR
                        ZVAL "order"
        "#}
    );
}

/// ```php
/// return \App\Text\Extensions::slug($title, separator: '-')
///     . (string) \App\Text\Extensions::total($order, extra: 2);
/// ```
///
/// Spec section 26: a named argument passes to the extension's method by its name, as it does to any call.
#[test]
fn an_extension_member_passes_a_named_argument_by_its_name() {
    assert_eq!(
        extension_body(
            "string run(string title, Order order)",
            "        return title.slug(separator: \"-\") + (string) order.total(extra: 2);\n"
        ),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  STATIC_CALL
                    ZVAL "App\\Text\\Extensions"
                    ZVAL "slug"
                    ARG_LIST
                      VAR
                        ZVAL "title"
                      NAMED_ARG
                        ZVAL "separator"
                        ZVAL "-"
                  CAST [6]
                    STATIC_CALL
                      ZVAL "App\\Text\\Extensions"
                      ZVAL "total"
                      ARG_LIST
                        VAR
                          ZVAL "order"
                        NAMED_ARG
                          ZVAL "extra"
                          ZVAL 2
        "#}
    );
}

/// `Sharp\Text\TextExtensions` at the standard library's path, beside a constant: its extension on `string` wraps
/// `trim` with a method, `strlen` with a computed property and `mb_strtoupper` with a method whose block returns it.
const TEXT_EXTENSIONS: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/TextExtensions.sharp",
    "namespace Sharp.Text;\n\npublic static class TextExtensions\n{\n    public const int LIMIT = 80;\n\n    extension(string text)\n    {\n        public string trim() => global.trim(text);\n\n        public int length => global.strlen(text);\n\n        public string uppercase()\n        {\n            return global.mb_strtoupper(text, \"UTF-8\");\n        }\n    }\n}\n",
);

/// ```php
/// return trim($name) . strlen(trim($name)) . mb_strtoupper($name, 'UTF-8');
/// ```
///
/// Spec section 8: a standard library extension member whose body is one call inlines as that call, so `name.trim()`
/// runs as `trim($name)`, with no call of the library's method. Every file has the library's extensions.
#[test]
fn a_standard_library_extension_member_inlines_as_the_call_its_body_makes() {
    let code = "namespace App.Tenant;\n\nclass Report\n{\n    public string run(string name)\n    {\n        return name.trim() + (string) name.trim().length + name.uppercase();\n    }\n}\n";

    assert_eq!(
        Lowered::inlining(code, &[], &[TEXT_EXTENSIONS]).body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                BINARY_OP [8]
                  BINARY_OP [8]
                    CALL
                      ZVAL "trim"
                      ARG_LIST
                        VAR
                          ZVAL "name"
                    CAST [6]
                      CALL
                        ZVAL "strlen"
                        ARG_LIST
                          CALL
                            ZVAL "trim"
                            ARG_LIST
                              VAR
                                ZVAL "name"
                  CALL
                    ZVAL "mb_strtoupper"
                    ARG_LIST
                      VAR
                        ZVAL "name"
                      ZVAL "UTF-8"
        "#}
    );
}

/// ```php
/// $total = ($order === null ? null : \App\Text\Extensions::total($order, 2)) ?? 0;
/// $blank = ($title === null ? null : \App\Text\Extensions::isBlank($title)) ?? false;
/// $kind = $order === null ? null : \App\Text\Extensions::kind($order->amount);
/// return $blank ? ($title === null ? null : \App\Text\Extensions::slug($title, '-')) : (string) $total;
/// ```
///
/// Spec section 26: `?.` reaches an extension's member only when the receiver is not null, as it does any member, so
/// the call runs under the conditional that tests the receiver. A member read with `.` later in the chain runs under
/// it too, since PHP's `?->` would skip only its own link and pass `null` to the static call.
#[test]
fn a_null_safe_extension_member_runs_only_on_a_receiver_that_is_not_null() {
    assert_eq!(
        extension_body(
            "string? run(string? title, Order? order)",
            "        const total = order?.total(2) ?? 0;\n        const blank = title?.isBlank ?? false;\n        const kind = order?.amount.kind;\n        return blank ? title?.slug(\"-\") : (string) total;\n"
        ),
        indoc! {r#"
            STMT_LIST
              ASSIGN
                VAR
                  ZVAL "total"
                COALESCE
                  CONDITIONAL [1]
                    BINARY_OP [16]
                      VAR
                        ZVAL "order"
                      ZVAL null
                    ZVAL null
                    STATIC_CALL
                      ZVAL "App\\Text\\Extensions"
                      ZVAL "total"
                      ARG_LIST
                        VAR
                          ZVAL "order"
                        ZVAL 2
                  ZVAL 0
              ASSIGN
                VAR
                  ZVAL "blank"
                COALESCE
                  CONDITIONAL [1]
                    BINARY_OP [16]
                      VAR
                        ZVAL "title"
                      ZVAL null
                    ZVAL null
                    STATIC_CALL
                      ZVAL "App\\Text\\Extensions"
                      ZVAL "isBlank"
                      ARG_LIST
                        VAR
                          ZVAL "title"
                  ZVAL false
              ASSIGN
                VAR
                  ZVAL "kind"
                CONDITIONAL [1]
                  BINARY_OP [16]
                    VAR
                      ZVAL "order"
                    ZVAL null
                  ZVAL null
                  STATIC_CALL
                    ZVAL "App\\Text\\Extensions"
                    ZVAL "kind"
                    ARG_LIST
                      PROP
                        VAR
                          ZVAL "order"
                        ZVAL "amount"
              RETURN
                CONDITIONAL
                  VAR
                    ZVAL "blank"
                  CONDITIONAL [1]
                    BINARY_OP [16]
                      VAR
                        ZVAL "title"
                      ZVAL null
                    ZVAL null
                    STATIC_CALL
                      ZVAL "App\\Text\\Extensions"
                      ZVAL "slug"
                      ARG_LIST
                        VAR
                          ZVAL "title"
                        ZVAL "-"
                  CAST [6]
                    VAR
                      ZVAL "total"
        "#}
    );
}

/// Spec section 13: `readonly` is a promise the checker keeps about PHP# code, so the engine runs a readonly type as
/// the type and a readonly method as the method. A constructor's readonly parameter declares no property, and a
/// readonly `Set` parameter still makes its `Set` before the body runs.
#[test]
fn readonly_lowers_to_the_same_php_as_without_it() {
    let order = (
        "src/Order.sharp",
        "namespace App;\n\npublic class Order\n{\n    public int paid { get; set; } = 0;\n\n    public static bool operator ==(Order a, Order b) => a.paid == b.paid;\n\n    public int hash() => this.paid;\n}\n",
    );
    let shop = |readonly: &str, marker: &str| {
        format!(
            "namespace App;\n\npublic class Shop\n{{\n    private Order kept = new Order();\n\n    public Shop({readonly}Order order, {readonly}List<Order> orders) {{ }}\n\n    public {readonly}Order customer => this.kept;\n\n    public {readonly}Order? pick({readonly}Order order, {readonly}Set<Order> ids, Function<int({readonly}Order)> paid){marker}\n    {{\n        {readonly}Order held = order;\n        const count = ({readonly}Order o) => o.paid;\n        return ids.contains(held) && count(held) > 0 ? held : null;\n    }}\n}}\n"
        )
    };

    let marked = Lowered::with(&shop("readonly ", " readonly"), &[order]);
    let plain = Lowered::with(&shop("", ""), &[order]);

    // The container fills `orders` with the service its PHP type, `array`, drops, and builds `ids` as a `Set`.
    assert!(plain.tree().contains(r#"ZVAL "list<App\\Order>""#), "{}", plain.tree());
    assert_eq!(marked.tree(), plain.tree());
}

/// An enum declares no static member, and a file declares one type, so a case value reads a static member only of a
/// class another file declares. The analyzer finds no constant of that name there.
#[test]
fn a_static_member_read_in_an_enum_case_value_is_an_error() {
    let report = (
        "src/App/Tenant/Report.sharp",
        "namespace App.Tenant;\n\nclass Report\n{\n    public static int count = 0;\n}\n",
    );
    let lowered =
        Lowered::with("namespace App.Tenant;\n\nenum Tier : int\n{\n    case Low = Report.count;\n}\n", &[report]);

    assert_eq!(
        lowered.diagnostics(),
        [
            "5:23 compile error: Class-like constant `count` does not exist.",
            "5:16 compile error: Invalid case value for `Tier.Low`. Expected `int`, but got `never`.",
        ]
    );
}

/// The standard library's `Result` and `Error`, and an enum of failures that implements `Error`, spec section 31.
const RESULTS: [(&str, &str); 3] = [
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Result.sharp",
        "namespace Sharp;\n\npublic enum Result<out T, out TError : Error>\n{\n    case Ok(T value);\n    case Err(TError error);\n}\n",
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Error.sharp",
        "namespace Sharp;\n\npublic interface Error { string message { get; } }\n",
    ),
    (
        "src/App/ChargeError.sharp",
        "namespace App;\n\npublic enum ChargeError : Error\n{\n    case Declined(string reason);\n\n    public string message => \"declined\";\n}\n",
    ),
];

/// Spec section 31: `try result` reads `result` once into a hidden local, and when it is an `Err`, returns a new `Err`
/// holding its error with the type arguments of the method's `Result`, as
/// `($try#1 = $result) instanceof \Sharp\Result\Err ? return new \Sharp\Result\Err<int, App.ChargeError>($try#1->error)
/// : $try#1->value`. The `return` inside the expression is a leave, as `?? return` is. A case factory of a generic enum
/// creates its case with the type arguments the call fixed.
#[test]
fn try_returns_the_err_and_gives_the_ok_value() {
    let lowered = Lowered::with(
        "namespace App;\n\npublic class Report\n{\n    public Result<int, ChargeError> run(Result<int, ChargeError> result) => Result.Ok(try result + 1);\n}\n",
        &RESULTS,
    );

    assert_eq!(
        lowered.body(),
        indoc! {r#"
            STMT_LIST
              RETURN
                SHARP_TYPE_ARGS
                  NEW
                    ZVAL "Sharp\\Result\\Ok"
                    ARG_LIST
                      BINARY_OP [1]
                        CONDITIONAL [1]
                          INSTANCEOF
                            ASSIGN
                              VAR
                                ZVAL "try#1"
                              VAR
                                ZVAL "result"
                            ZVAL "Sharp\\Result\\Err"
                          RETURN
                            SHARP_TYPE_ARGS
                              NEW
                                ZVAL "Sharp\\Result\\Err"
                                ARG_LIST
                                  PROP
                                    VAR
                                      ZVAL "try#1"
                                    ZVAL "error"
                              ZVAL "int, App.ChargeError"
                          PROP
                            VAR
                              ZVAL "try#1"
                            ZVAL "value"
                        ZVAL 1
                  ZVAL "int, App.ChargeError"
        "#}
    );
}

/// Spec section 31: a plain case of a generic enum is one object for each list of type arguments, which its class keeps
/// as a static field of its own, as a generic class keeps each static field, spec section 11. A read passes the type
/// arguments it gives the case to `instance()`, as a static call of a generic class passes the class's.
#[test]
fn a_plain_case_of_a_generic_enum_is_the_object_of_its_type_arguments() {
    let lookup = "namespace App;\n\nenum Lookup<T>\n{\n    case Found(T value);\n    case Missing;\n}\n";
    let lowered = Lowered::with(
        "namespace App;\n\npublic class Report\n{\n    public Lookup<int> run() => Lookup.Missing;\n\n    public Lookup<T> forward<T>() => Lookup<T>.Missing;\n}\n",
        &[("src/Lookup.sharp", lookup)],
    );

    let read = |type_arguments: &str| {
        format!(
            indoc! {r#"
                STMT_LIST
                  RETURN
                    STATIC_CALL
                      ZVAL "App\\Lookup\\Missing"
                      ZVAL "instance"
                      ARG_LIST
                        SHARP_TYPE_ARGS
                          null
                          ZVAL "{}"
            "#},
            type_arguments
        )
    };
    assert_eq!(lowered.body(), read("int"));
    assert_eq!(lowered.body_of("forward"), read("#0"));
    assert_eq!(
        Lowered::new(lookup).declared("instance"),
        indoc! {r##"
            METHOD [17] "instance" @6-6
              PARAM_LIST
                SHARP_TYPE_ARGS
                  ZVAL "Any?"
                  null
              null
              STMT_LIST
                RETURN
                  ASSIGN_COALESCE
                    DIM
                      CALL
                        ZVAL "Sharp\\Internal\\statics"
                        ARG_LIST
                          CLASS_NAME
                            ZVAL "App\\Lookup\\Missing"
                          SHARP_TYPE_OF [1]
                            ZVAL "#0"
                      ZVAL "instance"
                    SHARP_TYPE_ARGS
                      NEW
                        ZVAL [1] "self"
                        ARG_LIST
                      ZVAL "#0"
              ZVAL [1] "self"
              null
        "##}
    );
}

/// ```php
/// return [['inner', 'inner', 'App.Pair<int, string>', true, false]];
/// ```
///
/// Spec section 10: a field of a union of scalars writes them in the order its declaration writes them, as a field of a
/// union of classes does, so the reader tries `string` before `int`, while a scalar a generic type takes, as the `int`
/// of `List<int>`, is no union's member and adds no order.
#[test]
fn a_field_of_a_union_of_scalars_writes_the_order_it_declares() {
    let lowered = Lowered::with(
        "namespace App;\n\npublic struct Setting\n{\n    public Setting(public (string|int|float|bool)? default { get; }, public int|string size { get; }, public List<int> counts { get; }) { }\n}\n",
        &[],
    );
    let fields = lowered.declared("#fields");

    for written in [
        "ZVAL \"(bool|float|int|string)?\"",
        "ZVAL \"string, int, float, bool\"",
        "ZVAL \"int|string\"",
        "ZVAL \"int, string\"",
        "ZVAL \"List<int>\"",
    ] {
        assert!(fields.contains(written), "{written}\n{fields}");
    }
    assert_eq!(fields.matches(", ").count(), 4, "{fields}");
}

/// Spec section 10: a backed struct with no fields holds its value in a `public readonly` property that its constructor
/// sets before its body checks it, a declared constructor and one the struct declares none of alike. Its `parse` runs
/// that constructor, and `#json` writes the value.
#[test]
fn a_backed_struct_with_no_fields_holds_the_value_its_constructor_takes() {
    let email = Lowered::new(
        "namespace App;\n\npublic struct Email : string\n{\n    public Email(string value)\n    {\n        if (value == \"\") {\n            throw new ValueError(\"empty\");\n        }\n    }\n}\n",
    );
    let user = Lowered::new("namespace App;\n\npublic struct UserId : int\n{\n}\n");

    assert_eq!(email.diagnostics(), Vec::<String>::new());
    assert_eq!(user.diagnostics(), Vec::<String>::new());
    assert_eq!(
        email.declared("__construct"),
        indoc! {r##"
            METHOD [1] "__construct" @5-10
              PARAM_LIST
                PARAM
                  ZVAL [1] "string"
                  ZVAL "value"
                  null
                  null
                  null
                  null
                SHARP_TYPE_ARGS
                  null
                  ZVAL "string"
              null
              STMT_LIST
                ASSIGN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "value"
                  VAR
                    ZVAL "value"
                IF
                  IF_ELEM
                    BINARY_OP [16]
                      VAR
                        ZVAL "value"
                      ZVAL ""
                    STMT_LIST
                      THROW
                        NEW
                          ZVAL "ValueError"
                          ARG_LIST
                            ZVAL "empty"
              null
              null
        "##}
    );
    assert_eq!(
        user.tree(),
        indoc! {r##"
            STMT_LIST
              DECLARE
                CONST_DECL
                  CONST_ELEM
                    ZVAL "strict_types"
                    ZVAL 1
                    null
                null
              NAMESPACE
                ZVAL "App"
                null
              CLASS [32] "UserId" @3-5
                null
                NAME_LIST
                  ZVAL "Sharp\\Struct"
                STMT_LIST
                  METHOD [1] "__construct" @3-5
                    PARAM_LIST
                      PARAM
                        ZVAL [1] "int"
                        ZVAL "value"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      ASSIGN
                        PROP
                          VAR
                            ZVAL "this"
                          ZVAL "value"
                        VAR
                          ZVAL "value"
                    null
                    null
                  METHOD [17] "op_Equality" @3-3
                    PARAM_LIST
                      PARAM
                        ZVAL [1] "mixed"
                        ZVAL "a"
                        null
                        null
                        null
                        null
                      PARAM
                        ZVAL [1] "mixed"
                        ZVAL "b"
                        null
                        null
                        null
                        null
                    null
                    STMT_LIST
                      IF
                        IF_ELEM
                          AND
                            INSTANCEOF
                              VAR
                                ZVAL "a"
                              ZVAL "App\\UserId"
                            INSTANCEOF
                              VAR
                                ZVAL "b"
                              ZVAL "App\\UserId"
                          STMT_LIST
                            RETURN
                              BINARY_OP [16]
                                PROP
                                  VAR
                                    ZVAL "a"
                                  ZVAL "value"
                                PROP
                                  VAR
                                    ZVAL "b"
                                  ZVAL "value"
                      RETURN
                        BINARY_OP [16]
                          VAR
                            ZVAL "a"
                          VAR
                            ZVAL "b"
                    ZVAL [1] "bool"
                    null
                  PROP_GROUP [129]
                    ZVAL [1] "int"
                    PROP_DECL
                      PROP_ELEM
                        ZVAL "value"
                        null
                        null
                        null
                    null
                  SHARP_CLASS_METADATA
                    null
                    null
                    null
                    ZVAL "\n$value: int\n__construct: Function<void(int)>\nop_Equality: Function<bool(Any?, Any?)>\nparse: Function<Sharp.Result<App.UserId, Sharp.ParseError>(int)>"
                null
                null
        "##}
    );
    assert_eq!(
        user.declared("parse"),
        indoc! {r##"
            METHOD [17] "parse" @3-3
              PARAM_LIST
                PARAM
                  ZVAL [1] "int"
                  ZVAL "value"
                  null
                  null
                  null
                  null
              null
              STMT_LIST
                RETURN
                  CALL
                    ZVAL "Sharp\\Internal\\parseHeld"
                    ARG_LIST
                      ZVAL "App\\UserId"
                      VAR
                        ZVAL "value"
              SHARP_TYPE_ARGS
                ZVAL "Sharp\\Result"
                ZVAL "Function<Sharp.Result<App.UserId, Sharp.ParseError>(int)>"
              null
        "##}
    );
    assert_eq!(
        user.declared("#json"),
        indoc! {r##"
            METHOD [1] "#json" @3-3
              PARAM_LIST
              null
              STMT_LIST
                RETURN
                  PROP
                    VAR
                      ZVAL "this"
                    ZVAL "value"
              null
              null
        "##}
    );
}

/// Spec section 10: a value read into a union tries its members in the order the type writes them. A call whose type
/// arguments hold a union written in an order other than its sorted type text gives that order as the first child of
/// its `SHARP_TYPE_ARGS`, each type argument's split by `; `. A call with no such union lowers as before, with none,
/// and so does a wrapper's call that passes its own type parameter on, whose order the engine reads from its caller.
#[test]
fn a_call_whose_type_arguments_write_a_union_out_of_order_gives_the_written_order() {
    let lowered = Lowered::with(
        indoc! {"
        namespace App;

        public class Reads
        {
            public static List<T> all<T>(List<T> items) => items;

            public static List<B> pair<A, B>(List<A> first, List<B> second) => second;

            public List<(string|int|float|bool)?> written() => Reads.all<(string|int|float|bool)?>([]);

            public List<(float|int)?> sorted() => Reads.all<(float|int)?>([]);

            public List<List<T>> wrapper<T>() => Reads.all<List<T>>([]);

            public List<(int|float)?> second() => Reads.pair<string, (int|float)?>([], []);
        }
    "},
        &[],
    );
    // The two children of the call's SHARP_TYPE_ARGS: its written order, or null, and its type text.
    let children = |name: &str| {
        let body = lowered.body_of(name);
        let lines: Vec<&str> = body.lines().map(str::trim).collect();
        let at = lines.iter().position(|line| *line == "SHARP_TYPE_ARGS").unwrap_or_else(|| panic!("{body}"));

        (lines[at + 1].to_owned(), lines[at + 2].to_owned())
    };

    assert_eq!(children("written").0, r#"ZVAL "string, int, float, bool""#);
    assert_eq!(children("sorted").0, "null");
    assert_eq!(children("wrapper").0, "null");
    assert_eq!(children("second").0, r#"ZVAL "; int, float""#);
    // The type text stays sorted, so `int|float` and `float|int` stay one type.
    assert!(children("written").1.contains("bool|float|int|string"), "{}", children("written").1);
}

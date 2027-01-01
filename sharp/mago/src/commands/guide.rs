use std::cmp::Reverse;
use std::process::ExitCode;
use std::sync::LazyLock;

use clap::Parser;
use mago_reporting::IssueCollection;
use mago_reporting::Level;

use crate::commands::show::nearest;

/// The language's description, as the version that is installed has it.
const SPEC: &str = include_str!("../../../../docs/spec.md");

/// The longest line the list gives a topic, in characters.
const LINE: usize = 80;

/// The topics a failed build names, at most.
const NAMED: usize = 3;

/// The topic of each error code of a language rule. A type error that any rule can give, such as `invalid-argument`, has
/// none.
const CODE_TOPICS: &[(&str, &str)] = &[
    ("imprecise-type", "a-public-member-names-its-types"),
    ("ambiguous-inherited-member", "interface-default-bodies"),
    ("ambiguous-object-property-access", "map-keys-names-and-object"),
    ("async-escapes-finally", "time-limits"),
    ("async-needs-await", "async"),
    ("async-not-awaited", "async"),
    ("async-shared-state", "async-parallel-and-synchronized"),
    ("await-of-value", "async"),
    ("borrowed-disposable", "using-and-disposable-values"),
    ("await-outside-async", "async"),
    ("const-local-change", "parameters-never-change"),
    ("discarded-result", "reading-and-discarding-a-result"),
    ("duplicate-definition", "extension-methods"),
    ("function-import", "plain-php-functions-and-namespaces"),
    ("getter-writes-this", "get-bodies-and-accessor-effects"),
    ("import-cycle", "namespaces-and-imports"),
    ("impossible-condition", "is-and-as"),
    ("impossible-type-comparison", "is-and-as"),
    ("incompatible-async-modifier", "async"),
    ("incompatible-effects", "effects-in-function-types"),
    ("incompatible-parameter-count", "required-constructors"),
    ("incompatible-parameter-name", "virtual-and-override"),
    ("incompatible-property-access", "overriding-a-plain-php-property"),
    ("incompatible-property-type", "overriding-a-plain-php-property"),
    ("incompatible-property-visibility", "stored-properties-and-held-functions"),
    ("incompatible-readonly-modifier", "readonly"),
    ("internal-access", "access-modifiers"),
    ("invalid-array-access", "indexing-collections"),
    ("invalid-array-element", "collection-literals"),
    ("invalid-array-index", "indexing-collections"),
    ("invalid-binding", "scopes-and-environment-modules"),
    ("invalid-callable", "testing-function-and-generic-types"),
    ("invalid-class-string-expression", "creating-from-a-class-value"),
    ("invalid-effect", "effects-in-tests"),
    ("invalid-event", "listening-with-on"),
    ("invalid-extend", "inheritance"),
    ("invalid-implement", "equality-comparison-and-operators"),
    ("invalid-iterator", "loops"),
    ("invalid-machine", "machines"),
    ("invalid-method-access", "typed-property-references"),
    ("invalid-named-argument", "naming-a-value"),
    ("invalid-operand", "strings"),
    ("invalid-parameter-default-value", "nullable-and-union-types"),
    ("invalid-parent-type", "interface-default-bodies"),
    ("invalid-pass-by-reference", "methods-as-values"),
    ("invalid-property-default-value", "nullable-and-union-types"),
    ("invalid-property-write", "readonly-methods"),
    ("invalid-template-parameter", "variance"),
    ("law-missing-case", "laws-that-call-themselves"),
    ("law-recursion", "laws-that-call-themselves"),
    ("law-unproven", "laws-that-call-themselves"),
    ("match-not-exhaustive", "pattern-matching"),
    ("method-name-case", "built-in-types-and-any"),
    ("mismatched-array-index", "indexing-collections"),
    ("missing-constructor", "self-and-named-constructors-on-type-parameters"),
    ("missing-extern", "effects-in-function-types"),
    ("missing-magic-method", "properties-behind-get-and-set"),
    ("missing-override-attribute", "virtual-and-override"),
    ("missing-readonly-marker", "readonly"),
    ("missing-required-property", "structs"),
    ("missing-return-statement", "unreachable-code-and-never"),
    ("missing-service", "missing-services-and-imports"),
    ("missing-super-call", "named-constructors"),
    ("missing-template-parameter", "writing-type-arguments"),
    ("mixed-argument", "map-keys-names-and-object"),
    ("mixed-operand", "any"),
    ("mixed-property-access", "any"),
    ("no-value", "function-types"),
    ("non-existent-class-like", "namespaces-and-imports"),
    ("non-existent-constant", "exports-and-plain-php-constants"),
    ("non-existent-function", "functions"),
    ("non-existent-use-import", "namespaces-and-imports"),
    ("override-final-method", "virtual-and-override"),
    ("parameter-change", "parameters-never-change"),
    ("php-exception-name", "exception-types"),
    ("possible-method-access-on-null", "null-operators"),
    ("possibly-null-property-access", "null-operators"),
    ("production-uses-test-code", "missing-services-and-imports"),
    ("redundant-comparison", "null-operators"),
    ("redundant-condition", "is-and-as"),
    ("redundant-logical-operation", "is-and-as"),
    ("redundant-null-coalesce", "null-operators"),
    ("replaced-by-syntax", "patterns"),
    ("template-constraint-violation", "declaring-type-parameters"),
    ("too-wide-member", "members-too-wide-or-too-narrow"),
    ("unavailable-class-constant", "self"),
    ("unevaluated-code", "unreachable-code-and-never"),
    ("unimplemented-abstract-method", "iterable-t"),
    ("unimplemented-abstract-property-hook", "enums"),
    ("uninitialized-property", "initial-values"),
    ("unknown-function-type", "testing-function-and-generic-types"),
    ("unlisted-import", "missing-services-and-imports"),
    ("unowned-disposable", "using-and-disposable-values"),
    ("unresolvable-class-constant", "constants"),
    ("unsafe-instantiation", "self-and-named-constructors-on-type-parameters"),
    ("unshown-condition", "when-conditions"),
    ("unused-class", "internal-at-run-time-and-unused-classes"),
    ("unused-property", "internal-at-run-time-and-unused-classes"),
    ("unused-statement", "reading-and-discarding-a-result"),
    ("using-not-disposable", "using-and-disposable-values"),
    ("where-constraint-violation", "joining-csv-and-sorted-collections"),
    ("write-only-local", "parameters-never-change"),
    ("write-only-property", "parameters-never-change"),
];

/// Prints how a part of the language works.
#[derive(Parser, Debug)]
#[command(name = "guide", about = "Print how a part of the language works")]
pub struct GuideCommand {
    /// The topic, as the list names it. With none, it lists the topics.
    pub topic: Option<String>,
}

impl GuideCommand {
    #[must_use]
    pub fn execute(&self) -> ExitCode {
        let Some(wanted) = &self.topic else {
            for topic in TOPICS.iter() {
                println!("{}  {}", topic.name, topic.line);
            }

            return ExitCode::SUCCESS;
        };
        let Some(at) = TOPICS.iter().position(|topic| &topic.name == wanted) else {
            let near = nearest(TOPICS.iter().map(|topic| topic.name.clone()), wanted);
            if near.is_empty() {
                eprintln!("No topic `{wanted}`. `sharp guide` lists them.");
            } else {
                eprintln!("No topic `{wanted}`. The nearest are: {}.", near.join(", "));
            }

            return ExitCode::FAILURE;
        };
        println!("{}", page(at));

        ExitCode::SUCCESS
    }
}

/// The line a failed build ends with, which names the pages for its errors: the one with most errors first. `None` when
/// no error has a page.
pub(crate) fn to_read(issues: &IssueCollection) -> Option<String> {
    let codes = issues.iter().filter(|issue| issue.level == Level::Error).filter_map(|issue| issue.code.as_deref());

    named(codes, CODE_TOPICS)
}

/// The line that names the topics `table` gives the codes.
fn named<'c>(codes: impl Iterator<Item = &'c str>, table: &[(&str, &str)]) -> Option<String> {
    let mut counted: Vec<(&str, usize)> = Vec::new();
    for code in codes {
        let Some((_, topic)) = table.iter().find(|(of, _)| *of == code) else {
            continue;
        };
        match counted.iter_mut().find(|(name, _)| name == topic) {
            Some((_, count)) => *count += 1,
            None => counted.push((topic, 1)),
        }
    }

    // A stable sort, so two topics with as many errors stay in the order of the errors.
    counted.sort_by_key(|(_, count)| Reverse(*count));
    let pages: Vec<String> = counted.iter().take(NAMED).map(|(topic, _)| format!("sharp guide {topic}")).collect();
    let these = match pages.len() {
        0 => return None,
        1 => "this works",
        _ => "these work",
    };

    Some(format!("To read how {these}: {}", pages.join(", ")))
}

/// One heading of the spec, and the text under it up to the next heading.
struct Topic {
    name: String,
    title: &'static str,
    line: String,
    level: usize,
    body: String,
}

static TOPICS: LazyLock<Vec<Topic>> = LazyLock::new(|| topics(SPEC));

/// The page of the topic: its title, its text, and the names of its parts.
fn page(at: usize) -> String {
    let topic = &TOPICS[at];
    let parts: Vec<&str> = TOPICS[at + 1..]
        .iter()
        .take_while(|part| part.level > topic.level)
        .filter(|part| part.level == topic.level + 1)
        .map(|part| part.name.as_str())
        .collect();
    let mut page = format!("# {}\n\n{}", topic.title, topic.body.trim_end());
    if !parts.is_empty() {
        page.push_str("\n\nParts: ");
        page.push_str(&parts.join(", "));
    }

    page
}

/// The topics of the document, in its order. The markers that only the spec's check reads are left out.
fn topics(document: &'static str) -> Vec<Topic> {
    let mut topics: Vec<Topic> = Vec::new();
    let (mut fenced, mut marked) = (false, false);
    for line in document.lines() {
        if marked || (!fenced && line.starts_with("<!--")) {
            marked = !line.trim_end().ends_with("-->");
            continue;
        }

        if line.starts_with("```") {
            fenced = !fenced;
        } else if !fenced && line.starts_with('#') {
            let title = line.trim_start_matches('#');
            let level = line.len() - title.len();
            let title = unnumbered(title.trim_start());
            topics.push(Topic { name: name(title), title, line: String::new(), level, body: String::new() });
            continue;
        }

        let Some(topic) = topics.last_mut() else {
            continue;
        };
        // A marker leaves the empty line before it and the one after it, and a page holds one.
        if line.is_empty() && (topic.body.is_empty() || topic.body.ends_with("\n\n")) {
            continue;
        }

        if topic.line.is_empty() && !fenced && !line.is_empty() && !line.starts_with(['`', '|']) {
            topic.line = first_sentence(line);
        }

        topic.body.push_str(line);
        topic.body.push('\n');
    }

    topics
}

/// The title without the number of its section, as `29. Effects` or `6.1 Property features` has one.
fn unnumbered(title: &str) -> &str {
    match title.split_once(' ') {
        Some((number, rest)) if number.starts_with(|first: char| first.is_ascii_digit()) => rest,
        _ => title,
    }
}

/// The heading in lowercase, with a hyphen for each run of other characters.
fn name(title: &str) -> String {
    title
        .to_lowercase()
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// The first sentence of the line, without the marks of its list item and its bold text, cut at [`LINE`] characters.
fn first_sentence(line: &str) -> String {
    let text = line.strip_prefix("- ").unwrap_or(line).replace("**", "");
    let sentence = match text.find(". ") {
        Some(end) => &text[..=end],
        None => &text,
    };
    if sentence.chars().count() <= LINE {
        return sentence.to_owned();
    }

    let cut: String = sentence.chars().take(LINE - 1).collect();

    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCUMENT: &str = "# Title\n\nThe whole.\n\n## 2. Things\n\n<!-- example one\nsetup\n-->\n\n```csharp\n\
                            # not a heading\n```\n\n**A thing is made with `new`.** It has no name.\n\n\
                            ### `async` things\n\nThey wait.\n";

    #[test]
    fn each_code_names_a_topic_that_is_there() {
        for (code, topic) in CODE_TOPICS {
            assert!(TOPICS.iter().any(|named| named.name == *topic), "{code} names no topic: {topic}");
        }
    }

    #[test]
    fn a_failed_build_names_three_topics_at_most_the_one_with_most_errors_first() {
        let table = [("a", "one"), ("b", "two"), ("c", "three"), ("d", "four")];
        let read = |codes: &[&str]| named(codes.iter().copied(), &table);

        assert_eq!(read(&["unknown"]), None);
        assert_eq!(read(&["a", "a"]).as_deref(), Some("To read how this works: sharp guide one"));
        assert_eq!(
            read(&["a", "b", "c", "c", "d"]).as_deref(),
            Some("To read how these work: sharp guide three, sharp guide one, sharp guide two")
        );
    }

    #[test]
    fn a_topic_is_a_heading_with_the_text_under_it_and_no_marker() {
        let topics = topics(DOCUMENT);
        let names: Vec<&str> = topics.iter().map(|topic| topic.name.as_str()).collect();
        let body = "```csharp\n# not a heading\n```\n\n**A thing is made with `new`.** It has no name.\n\n";

        assert_eq!(names, ["title", "things", "async-things"]);
        assert_eq!(topics[1].title, "Things");
        assert_eq!(topics[1].line, "A thing is made with `new`.");
        assert_eq!(topics[1].body, body);
    }
}

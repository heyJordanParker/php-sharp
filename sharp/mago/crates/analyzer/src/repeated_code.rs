//! Refuses code that already stands in another method: a whole method, or a block of [`BLOCK`] tokens. Spec section 5.
//!
//! [`repeated_code`] runs once the whole project is analyzed, beside the too-wide members, over the code each file's
//! declarations hold, so a save computes it only for the file it changed.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::method_code::BLOCK;
use mago_codex::method_code::CodeToken;
use mago_codex::method_code::MethodCode;
use mago_codex::method_code::SHORTEST_METHOD;
use mago_codex::visibility::Visibility;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_span::Span;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::word;

use crate::code::IssueCode;
use crate::statement::class_like::shape::MIGRATION;
use crate::utils::names::sharp_class_like_name;

/// One method of the project, with its code.
#[derive(Clone, Copy)]
struct Written<'codebase> {
    file: FileId,
    class: Word,
    method: Word,
    code: &'codebase MethodCode,
}

/// The errors of the methods of `files` that hold code an earlier one holds.
///
/// The caller gives the project's own files in the order of their names, so the later of two places is the one refused.
/// A test file is not among them, since a test states its case whole, nor is one of an installed package, which nobody
/// edits. A migration is left out too, since one that ran on a database is never edited.
#[must_use]
pub fn repeated_code(codebase: &CodebaseMetadata, files: &[FileId]) -> IssueCollection {
    let methods = written(codebase, files);
    let mut issues = IssueCollection::default();
    let same = same_methods(codebase, &methods, &mut issues);
    same_blocks(codebase, &methods, &same, &mut issues);

    issues
}

/// The methods of `files` that have a body and stand in no migration, in that order and then as each file writes them.
fn written<'codebase>(codebase: &'codebase CodebaseMetadata, files: &[FileId]) -> Vec<Written<'codebase>> {
    let mut methods = Vec::new();
    for &file in files {
        let Some(signature) = codebase.get_file_signature(&file) else {
            continue;
        };
        for class in &signature.ast_nodes {
            if codebase.is_instance_of(class.name, word(MIGRATION)) {
                continue;
            }
            for member in &class.children {
                if let Some(code) = &member.code {
                    methods.push(Written { file, class: class.name, method: member.name, code });
                }
            }
        }
    }

    methods
}

/// Refuses each method whose whole code an earlier one has, and gives the pairs it refused. An override, a method that
/// implements an interface's, and a method under [`SHORTEST_METHOD`] tokens each have to be there, so none is refused.
fn same_methods(
    codebase: &CodebaseMetadata,
    methods: &[Written<'_>],
    issues: &mut IssueCollection,
) -> HashSet<(usize, usize)> {
    let mut places: HashMap<u64, Vec<usize>> = HashMap::default();
    for (index, written) in methods.iter().enumerate() {
        if written.code.length >= SHORTEST_METHOD {
            places.entry(written.code.hash).or_default().push(index);
        }
    }

    // A save reads the metadata of no method whose code stands once.
    let mut repeated: Vec<Vec<usize>> = places.into_values().filter(|places| places.len() > 1).collect();
    repeated.sort_unstable();

    let mut same = HashSet::default();
    for places in repeated {
        let mut needed = places.iter().filter_map(|index| {
            let written = &methods[*index];
            let (class, method) = declared(codebase, written)?;
            let overrides = class.overridden_method_ids.contains_key(&class.method_key(written.method));

            (!overrides).then_some((*index, class, method))
        });
        let Some((first, first_class, first_method)) = needed.next() else {
            continue;
        };
        let mut earlier = vec![first];
        for (index, class, method) in needed {
            let Some(span) = method.name_span else {
                continue;
            };
            let kept = member_name(codebase, first_class, first_method);
            let mut help = "Keep one of them, and call it from both places.".to_string();
            if is_private(first_method) && first_class.name != class.name {
                let fix = "so declare it `internal`, or move it to a class that both use.";
                help = format!("{help} `{kept}` is private, {fix}");
            }

            let message = format!("`{}` has the same code as `{kept}`.", member_name(codebase, class, method));
            issues.push(
                Issue::error(message)
                    .with_code(IssueCode::SameMethod)
                    .with_annotation(Annotation::primary(span))
                    .with_help(help),
            );
            same.extend(earlier.iter().map(|other| (*other, index)));
            earlier.push(index);
        }
    }

    same
}

fn is_private(method: &FunctionLikeMetadata) -> bool {
    method.method_metadata.as_ref().is_some_and(|data| data.visibility == Visibility::Private)
}

/// Refuses each run of at least [`BLOCK`] tokens that an earlier method also holds, once, as long as the two share it.
/// Two methods of `same` are one error already.
fn same_blocks(
    codebase: &CodebaseMetadata,
    methods: &[Written<'_>],
    same: &HashSet<(usize, usize)>,
    issues: &mut IssueCollection,
) {
    let mut places: HashMap<u64, Vec<(usize, usize)>> = HashMap::default();
    for (index, written) in methods.iter().enumerate() {
        // Where the tokens the method's last error covers end.
        let mut refused = 0;
        for &(hash, first) in &written.code.blocks {
            let first = first as usize;
            let earlier = places.entry(hash).or_default();
            if first >= refused {
                let longest = earlier
                    .iter()
                    .filter(|(other, _)| *other != index && !same.contains(&(*other, index)))
                    .map(|&(other, at)| (shared(&methods[other].code.body[at..], &written.code.body[first..]), other))
                    .max_by_key(|(length, other)| (*length, usize::MAX - *other));
                if let Some((length, other)) = longest.filter(|(length, _)| *length >= BLOCK) {
                    issues.extend(same_block(codebase, written, &methods[other], first, length));
                    refused = first + length;
                }
            }
            earlier.push((index, first));
        }
    }
}

/// How many tokens `one` and `other` share from their starts, where the parameters and locals of one stand for those of
/// the other, each for the same one all through.
fn shared(one: &[CodeToken], other: &[CodeToken]) -> usize {
    let mut forward: HashMap<u32, u32> = HashMap::default();
    let mut back: HashMap<u32, u32> = HashMap::default();

    one.iter()
        .zip(other)
        .take_while(|(one, other)| {
            one.text == other.text
                && (one.local == 0) == (other.local == 0)
                && (one.local == 0
                    || (*forward.entry(one.local).or_insert(other.local) == other.local
                        && *back.entry(other.local).or_insert(one.local) == one.local))
        })
        .count()
}

/// The error of the `length` tokens of `written` from `first`, which `other` holds too.
fn same_block(
    codebase: &CodebaseMetadata,
    written: &Written<'_>,
    other: &Written<'_>,
    first: usize,
    length: usize,
) -> Option<Issue> {
    let (class, method) = declared(codebase, written)?;
    let (other_class, other_method) = declared(codebase, other)?;
    let name = method.name_span?;
    let run = &written.code.body[first..first + length];
    let (start, end) = (run.first()?, run.last()?);
    let span = Span::new(written.file, name.start.forward(start.offset), name.start.forward(end.offset + 1));
    let message = format!(
        "these {} lines of `{}` also stand in `{}`.",
        end.line - start.line + 1,
        member_name(codebase, class, method),
        member_name(codebase, other_class, other_method),
    );

    Some(
        Issue::error(message)
            .with_code(IssueCode::SameBlock)
            .with_annotation(Annotation::primary(span))
            .with_help("Move them into one method, and call it from both places."),
    )
}

/// The declaration of `written`, when the codebase holds the one its file writes.
fn declared<'codebase>(
    codebase: &'codebase CodebaseMetadata,
    written: &Written<'_>,
) -> Option<(&'codebase ClassLikeMetadata, &'codebase FunctionLikeMetadata)> {
    let class = codebase.get_class_like(written.class)?;
    let method = codebase.get_method(written.class, written.method)?;

    (method.span.file_id == written.file).then_some((class, method))
}

fn member_name(codebase: &CodebaseMetadata, class: &ClassLikeMetadata, method: &FunctionLikeMetadata) -> String {
    let class = sharp_class_like_name(codebase, &WordMap::default(), class.name);

    format!("{class}.{}", method.original_name)
}

use mago_database::GlobSettings;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashMapExt;
use mago_span::Span;

use mago_reporting::*;

/// A suppression hides an extension host's error in a PHP# file, and never the language's own.
#[test]
pub fn a_hosts_error_in_a_sharp_file_may_be_suppressed_and_the_languages_may_not() {
    let host = Issue::error("A class reaches another module.").with_code("acme/module-boundary");
    let language = Issue::error("Invalid return.").with_code("invalid-return-statement");

    assert!(host.can_be_suppressed_in(b"app/Plan.sharp"));
    assert!(!language.can_be_suppressed_in(b"app/Plan.sharp"));
    assert!(language.can_be_suppressed_in(b"app/Plan.php"));
}

#[test]
pub fn test_highest_collection_level() {
    let mut collection = IssueCollection::from(vec![]);
    assert_eq!(collection.get_highest_level(), None);

    collection.push(Issue::note("note"));
    assert_eq!(collection.get_highest_level(), Some(Level::Note));

    collection.push(Issue::help("help"));
    assert_eq!(collection.get_highest_level(), Some(Level::Help));

    collection.push(Issue::warning("warning"));
    assert_eq!(collection.get_highest_level(), Some(Level::Warning));

    collection.push(Issue::error("error"));
    assert_eq!(collection.get_highest_level(), Some(Level::Error));
}

#[test]
pub fn test_level_downgrade() {
    assert_eq!(Level::Error.downgrade(), Level::Warning);
    assert_eq!(Level::Warning.downgrade(), Level::Help);
    assert_eq!(Level::Help.downgrade(), Level::Note);
    assert_eq!(Level::Note.downgrade(), Level::Note);
}

#[test]
pub fn test_issue_collection_with_maximum_level() {
    let mut collection = IssueCollection::from(vec![
        Issue::error("error"),
        Issue::warning("warning"),
        Issue::help("help"),
        Issue::note("note"),
    ]);

    collection = collection.with_maximum_level(Level::Warning);
    assert_eq!(collection.len(), 3);
    assert_eq!(
        collection.iter().map(|issue| issue.level).collect::<Vec<_>>(),
        vec![Level::Warning, Level::Help, Level::Note]
    );
}

#[test]
pub fn test_issue_collection_with_minimum_level() {
    let mut collection = IssueCollection::from(vec![
        Issue::error("error"),
        Issue::warning("warning"),
        Issue::help("help"),
        Issue::note("note"),
    ]);

    collection = collection.with_minimum_level(Level::Warning);
    assert_eq!(collection.len(), 2);
    assert_eq!(collection.iter().map(|issue| issue.level).collect::<Vec<_>>(), vec![Level::Error, Level::Warning,]);
}

#[test]
pub fn test_issue_collection_has_minimum_level() {
    let mut collection = IssueCollection::from(vec![]);

    assert!(!collection.has_minimum_level(Level::Error));
    assert!(!collection.has_minimum_level(Level::Warning));
    assert!(!collection.has_minimum_level(Level::Help));
    assert!(!collection.has_minimum_level(Level::Note));

    collection.push(Issue::note("note"));

    assert!(!collection.has_minimum_level(Level::Error));
    assert!(!collection.has_minimum_level(Level::Warning));
    assert!(!collection.has_minimum_level(Level::Help));
    assert!(collection.has_minimum_level(Level::Note));

    collection.push(Issue::help("help"));

    assert!(!collection.has_minimum_level(Level::Error));
    assert!(!collection.has_minimum_level(Level::Warning));
    assert!(collection.has_minimum_level(Level::Help));
    assert!(collection.has_minimum_level(Level::Note));

    collection.push(Issue::warning("warning"));

    assert!(!collection.has_minimum_level(Level::Error));
    assert!(collection.has_minimum_level(Level::Warning));
    assert!(collection.has_minimum_level(Level::Help));
    assert!(collection.has_minimum_level(Level::Note));

    collection.push(Issue::error("error"));

    assert!(collection.has_minimum_level(Level::Error));
    assert!(collection.has_minimum_level(Level::Warning));
    assert!(collection.has_minimum_level(Level::Help));
    assert!(collection.has_minimum_level(Level::Note));
}

#[test]
pub fn test_issue_collection_level_count() {
    let mut collection = IssueCollection::from(vec![]);

    assert_eq!(collection.get_level_count(Level::Error), 0);
    assert_eq!(collection.get_level_count(Level::Warning), 0);
    assert_eq!(collection.get_level_count(Level::Help), 0);
    assert_eq!(collection.get_level_count(Level::Note), 0);

    collection.push(Issue::error("error"));

    assert_eq!(collection.get_level_count(Level::Error), 1);
    assert_eq!(collection.get_level_count(Level::Warning), 0);
    assert_eq!(collection.get_level_count(Level::Help), 0);
    assert_eq!(collection.get_level_count(Level::Note), 0);

    collection.push(Issue::warning("warning"));

    assert_eq!(collection.get_level_count(Level::Error), 1);
    assert_eq!(collection.get_level_count(Level::Warning), 1);
    assert_eq!(collection.get_level_count(Level::Help), 0);
    assert_eq!(collection.get_level_count(Level::Note), 0);

    collection.push(Issue::help("help"));

    assert_eq!(collection.get_level_count(Level::Error), 1);
    assert_eq!(collection.get_level_count(Level::Warning), 1);
    assert_eq!(collection.get_level_count(Level::Help), 1);
    assert_eq!(collection.get_level_count(Level::Note), 0);

    collection.push(Issue::note("note"));

    assert_eq!(collection.get_level_count(Level::Error), 1);
    assert_eq!(collection.get_level_count(Level::Warning), 1);
    assert_eq!(collection.get_level_count(Level::Help), 1);
    assert_eq!(collection.get_level_count(Level::Note), 1);
}

#[test]
pub fn test_primary_span_is_deterministic() {
    let file = FileId::zero();
    let span_later = Span::new(file, 20u32.into(), 25u32.into());
    let span_earlier = Span::new(file, 5u32.into(), 10u32.into());

    let issue = Issue::error("x")
        .with_annotation(Annotation::primary(span_later))
        .with_annotation(Annotation::primary(span_earlier));

    assert_eq!(issue.primary_span(), Some(span_earlier));
}

fn ignore_fixture() -> (IssueCollection, HashMap<FileId, &'static [u8]>) {
    let file_id = |name: &[u8]| FileId::new(name);

    let paths: [&[u8]; 4] =
        [b"src/App.php", b"tests/Unit/FooTest.php", b"modules/auth/views/login.tpl", b"types/user/form.tpl"];

    let mut mapping = HashMap::new();
    let issues: Vec<Issue> = paths
        .iter()
        .map(|p| {
            let id = file_id(p);
            mapping.insert(id, *p);
            Issue::error("oops").with_code("invalid-global").with_annotation(Annotation::primary(Span::new(
                id,
                0u32.into(),
                1u32.into(),
            )))
        })
        .collect();

    (IssueCollection::from(issues), mapping)
}

fn resolve<'mapping>(
    mapping: &'mapping HashMap<FileId, &'static [u8]>,
) -> impl Fn(FileId) -> Option<String> + 'mapping {
    move |id| mapping.get(&id).map(|s| String::from_utf8_lossy(s).into_owned())
}

fn remaining_paths(collection: &IssueCollection, mapping: &HashMap<FileId, &'static [u8]>) -> Vec<String> {
    collection
        .iter()
        .filter_map(|issue| issue.primary_span().and_then(|s| mapping.get(&s.file_id)).copied())
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .collect()
}

#[test]
pub fn test_filter_out_ignored_with_plain_prefix() {
    let (mut collection, mapping) = ignore_fixture();
    let entries = vec![IgnoreEntry::Scoped { code: "invalid-global".to_string(), paths: vec!["tests/".to_string()] }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(
        remaining_paths(&collection, &mapping),
        vec!["src/App.php".to_string(), "modules/auth/views/login.tpl".to_string(), "types/user/form.tpl".to_string(),]
    );
}

#[test]
pub fn test_filter_out_ignored_with_glob_pattern() {
    let (mut collection, mapping) = ignore_fixture();
    let entries = vec![IgnoreEntry::Scoped {
        code: "invalid-global".to_string(),
        paths: vec!["modules/*/*/*.tpl".to_string(), "types/*/*.tpl".to_string()],
    }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(
        remaining_paths(&collection, &mapping),
        vec!["src/App.php".to_string(), "tests/Unit/FooTest.php".to_string()]
    );
}

#[test]
pub fn test_filter_out_ignored_mixes_plain_and_glob() {
    let (mut collection, mapping) = ignore_fixture();
    let entries = vec![IgnoreEntry::Scoped {
        code: "invalid-global".to_string(),
        paths: vec!["tests/".to_string(), "modules/*/*/*.tpl".to_string(), "types/*/*.tpl".to_string()],
    }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(remaining_paths(&collection, &mapping), vec!["src/App.php".to_string()]);
}

#[test]
pub fn test_filter_out_ignored_respects_code_scope() {
    let (mut collection, mapping) = ignore_fixture();
    let entries = vec![IgnoreEntry::Scoped { code: "different-code".to_string(), paths: vec!["**/*".to_string()] }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(collection.len(), 4);
}

fn pattern_fixture() -> (IssueCollection, HashMap<FileId, &'static [u8]>) {
    let paths: [&[u8]; 3] = [b"src/App.php", b"src/Bridge/Symfony.php", b"tests/Unit/FooTest.php"];
    let mut mapping = HashMap::new();
    let mut issues: Vec<Issue> = Vec::new();

    let id0 = FileId::new(blake3::hash(paths[0]).as_bytes());
    mapping.insert(id0, paths[0]);
    issues.push(
        Issue::error("Saw type `mixed` in Symfony bridge.")
            .with_code("mixed-assignment")
            .with_annotation(Annotation::primary(Span::new(id0, 0u32.into(), 1u32.into()))),
    );

    let id1 = FileId::new(blake3::hash(paths[1]).as_bytes());
    mapping.insert(id1, paths[1]);
    issues.push(
        Issue::error("Could not infer a precise return type.")
            .with_code("mixed-assignment")
            .with_note("Originates from Symfony vendor stubs.")
            .with_annotation(Annotation::primary(Span::new(id1, 0u32.into(), 1u32.into()))),
    );

    let id2 = FileId::new(blake3::hash(paths[2]).as_bytes());
    mapping.insert(id2, paths[2]);
    issues.push(
        Issue::error("Unused variable.").with_code("unused-variable").with_annotation(Annotation::primary(Span::new(
            id2,
            0u32.into(),
            1u32.into(),
        ))),
    );

    (IssueCollection::from(issues), mapping)
}

#[test]
pub fn test_pattern_matches_title_and_note() {
    let (mut collection, mapping) = pattern_fixture();
    let entries = vec![IgnoreEntry::Pattern {
        pattern: "Symfony".to_string(),
        code: Some("mixed-assignment".to_string()),
        paths: None,
    }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(remaining_paths(&collection, &mapping), vec!["tests/Unit/FooTest.php".to_string()]);
}

#[test]
pub fn test_pattern_without_code_matches_across_codes() {
    let (mut collection, mapping) = pattern_fixture();
    let entries = vec![IgnoreEntry::Pattern { pattern: "Symfony".to_string(), code: None, paths: None }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(remaining_paths(&collection, &mapping), vec!["tests/Unit/FooTest.php".to_string()]);
}

#[test]
pub fn test_pattern_with_path_scope() {
    let (mut collection, mapping) = pattern_fixture();
    let entries = vec![IgnoreEntry::Pattern {
        pattern: "Symfony".to_string(),
        code: None,
        paths: Some(vec!["src/Bridge/".to_string()]),
    }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(
        remaining_paths(&collection, &mapping),
        vec!["src/App.php".to_string(), "tests/Unit/FooTest.php".to_string()]
    );
}

#[test]
pub fn test_pattern_case_insensitive_with_flag() {
    let (mut collection, mapping) = pattern_fixture();
    let entries = vec![IgnoreEntry::Pattern { pattern: "(?i)symfony".to_string(), code: None, paths: None }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(remaining_paths(&collection, &mapping), vec!["tests/Unit/FooTest.php".to_string()]);
}

#[test]
pub fn test_pattern_invalid_regex_is_skipped() {
    let (mut collection, mapping) = pattern_fixture();
    let entries = vec![
        IgnoreEntry::Pattern { pattern: "[unterminated".to_string(), code: None, paths: None },
        IgnoreEntry::Code("unused-variable".to_string()),
    ];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    assert_eq!(set.len(), 1);

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert_eq!(
        remaining_paths(&collection, &mapping),
        vec!["src/App.php".to_string(), "src/Bridge/Symfony.php".to_string()]
    );
}

#[test]
pub fn test_pattern_matches_help_message() {
    let id = FileId::new(blake3::hash(b"src/foo.php").as_bytes());
    let mut mapping: HashMap<FileId, &'static [u8]> = HashMap::new();
    mapping.insert(id, &b"src/foo.php"[..]);
    let mut collection = IssueCollection::from(vec![
        Issue::error("Title.")
            .with_code("some-code")
            .with_help("Consider migrating off legacy Symfony bridge.")
            .with_annotation(Annotation::primary(Span::new(id, 0u32.into(), 1u32.into()))),
    ]);

    let entries = vec![IgnoreEntry::Pattern { pattern: "Symfony".to_string(), code: None, paths: None }];
    let set = CompiledIgnoreSet::compile(&entries, GlobSettings::default());

    collection.filter_out_ignored(&set, resolve(&mapping));

    assert!(collection.is_empty());
}

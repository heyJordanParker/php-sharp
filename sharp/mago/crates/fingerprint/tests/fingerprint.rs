use indoc::indoc;
use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::resolver::NameResolver;
use mago_syntax::parser::parse_file;
use std::borrow::Cow;
use std::hash::BuildHasher;
use std::hash::Hasher;

use mago_fingerprint::Fingerprintable;

use mago_fingerprint::*;

pub(crate) fn fingerprint_code(code: &'static str) -> u64 {
    let arena = LocalArena::new();
    let file = File::ephemeral(Cow::Borrowed(b"code.php"), Cow::Borrowed(code.as_bytes()));
    let program = parse_file(&arena, &file);
    assert!(!program.has_errors(), "Failed to parse code, errors: {:?}", program.errors);
    let resolved_names = NameResolver::new(&arena).resolve(program);
    let options = FingerprintOptions::default();

    let mut hasher = foldhash::fast::FixedState::default().build_hasher();
    program.fingerprint_with_hasher(&mut hasher, &resolved_names, &options);
    hasher.finish()
}

#[test]
fn test_important_comment_detection() {
    let opts = FingerprintOptions::default();

    assert!(opts.is_important_comment(b"// @mago-ignore"));
    assert!(opts.is_important_comment(b"/** @return string */"));
    assert!(!opts.is_important_comment(b"// Regular comment"));
    assert!(!opts.is_important_comment(b"/* Block comment */"));
}

#[test]
fn test_use_statement() {
    let fp1 = fingerprint_code(indoc! {"
        <?php

        use Foo\\Bar;

        $_ = new Bar();
    "});

    let fp2 = fingerprint_code(indoc! {"
        <?php

        $_ = new \\Foo\\Bar;
    "});

    let fp3 = fingerprint_code(indoc! {"
        <?php

        use Foo\\Bar; // Brrrr

        $_ = new \\Foo\\Bar;
    "});

    let fp4 = fingerprint_code(indoc! {"
        <?php

        # Some comment
        $_ = new Foo\\Bar();
    "});

    assert_eq!(fp1, fp2);
    assert_eq!(fp1, fp3);
    assert_eq!(fp1, fp4);
}

#[test]
fn test_docblock_comments_included() {
    let code_with_doc = "<?php\n/** @return string */\nfunction foo() { return 'x'; }";
    let code_without_doc = "<?php\nfunction foo() { return 'x'; }";

    let fp1 = fingerprint_code(code_with_doc);
    let fp2 = fingerprint_code(code_without_doc);

    assert_ne!(fp1, fp2, "docblock comments with @ should change fingerprint");
}

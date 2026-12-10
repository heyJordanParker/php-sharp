#![allow(clippy::unwrap_used)]

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_syntax::comments::docblock::get_docblock_before_position;
use mago_syntax::parser::parse_file_content;

#[test]
fn whitespace_between_docblock_and_class_is_trivia() {
    // The parser emits WhiteSpace trivia for all whitespace, so there is no
    // code gap between the docblock's end offset and the class's start offset.
    // This verifies the assumption that strict trivia contiguity == no code gap.
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), b"<?php\n\n/** @return int */\n\nclass Foo {}");
    // statements[0] is the <?php opening tag; statements[1] is the class.
    let class_start = program.statements.iter().nth(1).unwrap().span().start.offset;
    let docblock = get_docblock_before_position(program.trivia.as_slice(), class_start);
    assert!(docblock.is_some(), "expected docblock to be found across whitespace");
    assert!(memchr::memmem::find(docblock.unwrap().value, b"@return int").is_some());
}

#[test]
fn code_between_docblock_and_function_blocks_attribution() {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), b"<?php\n/** @return int */\necho 1;\nfunction foo() {}");
    // statements: [0]=OpeningTag, [1]=Echo, [2]=Function
    let func_start = program.statements.iter().nth(2).unwrap().span().start.offset;
    let docblock = get_docblock_before_position(program.trivia.as_slice(), func_start);
    assert!(docblock.is_none(), "expected no docblock when code intervenes");
}

//! CST inspection command implementation.
//!
//! This module implements the `mago cst` command, which provides detailed inspection
//! of how Mago parses PHP code. This is a diagnostic and educational tool that reveals
//! the internal structure of PHP code at various levels.
//!
//! # Inspection Modes
//!
//! The command supports three different inspection modes:
//!
//! - **CST Mode** (default): Displays the complete Concrete Syntax Tree
//! - **Token Mode** (`--tokens`): Shows the lexer's token stream, or each word of a `.sharp` file with what it is
//! - **Names Mode** (`--names`): Displays resolved symbol names
//!
//! # Output Formats
//!
//! Each mode supports multiple output formats:
//!
//! - **Tree Format** (default): Human-readable tree structure with colors
//! - **JSON Format** (`--json`): Machine-parseable structured output
//! - **Debug Format** (`--debug`): Rust debug representation
//!
//! # Use Cases
//!
//! - **Parser Debugging**: Verify how code is being parsed
//! - **Learning**: Understand PHP's syntactic structure
//! - **Tool Development**: Build tools that work with Mago's CST
//! - **Issue Reporting**: Provide detailed context for parser bugs
//!
//! # CST Structure
//!
//! The CST (Concrete Syntax Tree) represents the hierarchical structure of PHP code
//! after parsing. It includes:
//!
//! - Program structure (namespaces, classes, functions)
//! - Statements (if, while, foreach, etc.)
//! - Expressions (calls, operations, literals)
//! - Type hints and declarations
//!
//! # Name Resolution
//!
//! The `--names` mode shows how identifiers are resolved to fully-qualified names,
//! taking into account use statements and namespace context.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;
use colored::Colorize;
use mago_allocator::LocalArena;
use mago_syntax::parser::parse_file_with_settings;
use serde::Serialize;
use serde_json::json;
use termtree::Tree;
use unicode_width::UnicodeWidthStr;

use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_names::resolver::NameResolver;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::*;
use mago_syntax::lexer::Lexer;
use mago_syntax::token::TokenKind;
use mago_syntax::token::is_sharp_keyword;
use mago_syntax_core::input::Input;

use crate::commands::args::reporting::ReportingArgs;
use crate::config::Configuration;
use crate::error::Error;
use crate::utils::create_orchestrator;

/// Maximum width for value columns in tree output.
const VALUE_COLUMN_WIDTH: usize = 50;

/// Command for inspecting the structure of PHP code.
///
/// This command provides multiple views into how Mago parses and processes PHP code,
/// from the token level up to the complete Concrete Syntax Tree. It's essential for
/// debugging parser issues and understanding code structure.
///
/// This command can tokenize a file, parse it into an Concrete Syntax Tree (CST),
/// and display the results in various formats. It's an essential utility for
/// debugging the parser, understanding code structure, or for integration with other tools.
#[derive(Parser, Debug)]
#[command(
    name = "cst",
    aliases = ["ast"],
    about = "Inspect the lexical and syntactical structure of a PHP file.",
    long_about = "Analyze and display the internal structure of PHP code.\n\n\
                  This command helps you understand how Mago parses your PHP code by showing:\n\
                  - The Concrete Syntax Tree (CST) structure (default)\n\
                  - Token stream from the lexer (--tokens)\n\
                  - Each word of a .sharp file with what it is (--tokens)\n\
                  - Resolved symbol names (--names)\n\n\
                  Use this for debugging parsing issues, understanding code structure,\n\
                  or integrating with other development tools."
)]
pub struct CstCommand {
    /// The PHP file to analyze and display.
    ///
    /// This should be a valid PHP file that you want to inspect.
    /// The file will be parsed and its structure displayed according to the selected options.
    #[arg(required = true)]
    pub file: PathBuf,

    /// Show the token stream instead of the CST.
    ///
    /// This displays the sequence of tokens (keywords, operators, identifiers, etc.)
    /// that the lexer generates from your PHP code. Useful for understanding
    /// how the code is broken down into basic elements. For a `.sharp` file it
    /// displays each word with what its place in the CST makes it.
    #[arg(long)]
    pub tokens: bool,

    /// Output in machine-readable JSON format.
    ///
    /// Instead of the human-readable tree format, output structured JSON
    /// that can be processed by other tools or scripts.
    #[arg(long)]
    pub json: bool,

    /// Show resolved symbol names and their scope information.
    ///
    /// This displays how Mago resolves symbol names (classes, functions, constants)
    /// within their proper namespaces and scope contexts. Cannot be used with --tokens.
    #[arg(long, conflicts_with = "tokens")]
    pub names: bool,

    #[clap(flatten)]
    pub reporting: ReportingArgs,
}

impl CstCommand {
    /// Executes the CST inspection command.
    pub fn execute(self, mut configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let arena = LocalArena::new();
        let file = File::read(&configuration.source.workspace, &self.file, FileType::Host)?;

        let sharp = file.name.ends_with(b".sharp");
        if self.tokens && !sharp {
            return self.print_tokens(configuration, color_choice, file);
        }

        let program = parse_file_with_settings(&arena, &file, configuration.parser.to_settings());
        let exit_code = if program.has_errors() {
            let issues = IssueCollection::from(program.errors.iter().map(Issue::from).collect::<Vec<_>>());
            let config = DatabaseConfiguration::new(Path::new("/"), vec![], vec![], vec![], vec![]).into_static();
            let mut database = Database::single(file, config);
            let editor_url = configuration.editor_url.take();
            let orchestrator = create_orchestrator(&configuration, color_choice, true, false);

            let (exit_code, _) = self
                .reporting
                .get_processor(color_choice, editor_url, Level::Error, &configuration.source.workspace)
                .process_issues(&orchestrator, &mut database, issues)?;

            exit_code
        } else {
            ExitCode::SUCCESS
        };

        if self.tokens {
            print_words(program, self.json)?;
        } else if self.json {
            print_cst_json(program)?;
        } else if self.names {
            print_names(&arena, program)?;
        } else {
            print_cst_tree(program);
        }

        Ok(exit_code)
    }

    /// Prints the list of tokens from a file, either as a table or as JSON.
    fn print_tokens(
        self,
        mut configuration: Configuration,
        color_choice: ColorChoice,
        file: File,
    ) -> Result<ExitCode, Error> {
        let mut lexer = Lexer::new(Input::from_file(&file), configuration.parser.to_settings().lexer);
        let mut tokens = Vec::new();
        loop {
            match lexer.advance() {
                Some(Ok(token)) => tokens.push(token),
                Some(Err(err)) => {
                    let issue = Into::<Issue>::into(&err);
                    let config =
                        DatabaseConfiguration::new(Path::new("/"), vec![], vec![], vec![], vec![]).into_static();
                    let mut database = Database::single(file, config);
                    let editor_url = configuration.editor_url.take();
                    let orchestrator = create_orchestrator(&configuration, color_choice, true, false);

                    let (exit_code, _) = self
                        .reporting
                        .get_processor(color_choice, editor_url, Level::Error, &configuration.source.workspace)
                        .process_issues(&orchestrator, &mut database, IssueCollection::from([issue]))?;

                    return Ok(exit_code);
                }
                None => break,
            }
        }

        if self.json {
            println!("{}", serde_json::to_string_pretty(&tokens)?);
        } else {
            println!();
            println!("  {}", "Tokens".bold().underline());
            println!();
            println!("  {: <25} {: <50} {}", "Kind".bold(), "Value".bold(), "Span".bold());
            println!("  {0:─<25} {0:─<50} {0:─<20}", "");
            for token in tokens {
                let display_str = String::from_utf8_lossy(token.value);
                let end_byte_index = display_str.char_indices().nth(48).map_or(display_str.len(), |(i, _)| i);
                let value_for_display = format!("{:?}", &display_str[..end_byte_index]);
                let visual_width = UnicodeWidthStr::width(value_for_display.as_str());
                let padding_needed = VALUE_COLUMN_WIDTH.saturating_sub(visual_width);

                let value_str = format!("{}{}", value_for_display, " ".repeat(padding_needed)).bright_black();
                let kind_str = format!("{:?}", token.kind).cyan();

                println!(
                    "  {: <25} {} {}",
                    kind_str,
                    value_str,
                    format!("[{}..{}]", token.start, token.start.offset + token.value.len() as u32).dimmed()
                );
            }
            println!();
        }

        Ok(ExitCode::SUCCESS)
    }
}

/// A word of a `.sharp` file, with what it is: one of the Language Server Protocol's semantic token types.
#[derive(Serialize)]
pub(crate) struct Word<'source> {
    pub(crate) r#type: &'static str,
    pub(crate) text: Cow<'source, str>,
    pub(crate) start: u32,
    pub(crate) end: u32,
}

/// Prints each word of a `.sharp` file with what it is, as lines or as JSON.
fn print_words(program: &Program, json: bool) -> Result<(), Error> {
    let words = words(program).into_iter().filter(|word| word.r#type != PUNCTUATION).collect::<Vec<_>>();
    if json {
        println!("{}", serde_json::to_string_pretty(&words)?);
    } else {
        for word in words {
            println!("{} {}", word.r#type, word.text);
        }
    }

    Ok(())
}

/// The type of a bracket, a comma, a colon or a semicolon, which no highlighter colors.
const PUNCTUATION: &str = "punctuation";

/// Each word of a `.sharp` file with what it is, in order, without its whitespace.
pub(crate) fn words<'source>(program: &Program<'source>) -> Vec<Word<'source>> {
    let mut names = BTreeMap::new();
    name_types(Node::Program(program), NodeKind::Program, NodeKind::Program, &mut names);

    let source = program.source_text;
    let mut lexer = Lexer::sharp(Input::new(program.file_id, source), Default::default());
    let mut words = Vec::new();
    // The parser has reported each token the lexer can't read, so the words stop at the first one.
    while let Some(Ok(token)) = lexer.advance() {
        let start = token.start.offset;
        let end = start + token.value.len() as u32;
        // `int(int)` in a type reads as PHP's cast `(int)` to the lexer, and holds the name `int`.
        if token.kind.is_cast()
            && let Some((&name_start, &(name_end, r#type))) = names.range(start + 1..end).next()
        {
            let text = String::from_utf8_lossy(&source[name_start as usize..name_end as usize]);
            words.push(Word { r#type, text, start: name_start, end: name_end });
            continue;
        }

        let name = names.range(..=start).next_back().filter(|(_, (name_end, _))| start < *name_end);
        let r#type = match token.kind {
            TokenKind::Whitespace => continue,
            TokenKind::LeftBrace
            | TokenKind::RightBrace
            | TokenKind::DollarLeftBrace
            | TokenKind::LeftBracket
            | TokenKind::RightBracket
            | TokenKind::LeftParenthesis
            | TokenKind::RightParenthesis
            | TokenKind::Semicolon
            | TokenKind::Comma
            | TokenKind::Colon => PUNCTUATION,
            TokenKind::InlineShebang => "comment",
            kind if kind.is_comment() => "comment",
            TokenKind::LiteralString
            | TokenKind::PartialLiteralString
            | TokenKind::StringPart
            | TokenKind::Backtick
            | TokenKind::DocumentStart(_)
            | TokenKind::DocumentEnd => "string",
            TokenKind::LiteralInteger | TokenKind::LiteralFloat => "number",
            kind => match name {
                // A dot of a dotted name is an operator, as any other dot is.
                Some((_, (_, r#type))) if kind != TokenKind::Dot => r#type,
                _ if kind.is_cast() => "keyword",
                _ if !token.value.first().is_some_and(|first| first.is_ascii_alphabetic() || *first == b'_') => {
                    "operator"
                }
                _ if kind.is_keyword() || is_sharp_keyword(token.value) => "keyword",
                _ => "variable",
            },
        };

        words.push(Word { r#type, text: String::from_utf8_lossy(token.value), start, end });
    }

    words
}

/// Records what each name below `node` is, from the node that holds it and the one above that.
fn name_types(node: Node, holder: NodeKind, above: NodeKind, names: &mut BTreeMap<u32, (u32, &'static str)>) {
    let r#type = match node {
        Node::Keyword(_) => "keyword",
        Node::DirectVariable(_) => match holder {
            NodeKind::PropertyAbstractItem | NodeKind::PropertyConcreteItem | NodeKind::ComputedProperty => "property",
            _ => "variable",
        },
        Node::LocalIdentifier(identifier) => match holder {
            NodeKind::ConstantAccess if is_sharp_keyword(identifier.value) => "keyword",
            _ => name_type(holder, above),
        },
        Node::QualifiedIdentifier(_) | Node::FullyQualifiedIdentifier(_) | Node::DottedIdentifier(_) => {
            name_type(holder, above)
        }
        // `extern string Foundation.route(RouteName name);` states a method's signature, so the name before its
        // parameters is a method, spec section 29.
        Node::Extern(line) if line.parameter_list.is_some() => {
            for child in node.children() {
                name_types(child, NodeKind::Extern, holder, names);
            }
            match line.member {
                Some(member) => name_last_part(member.span(), member.value, "method", names),
                None => name_last_part(line.target.span(), line.target.value(), "method", names),
            }

            return;
        }
        // `nameof(Order.total)` names a member of `Order`, and `nameof(total)` a variable.
        Node::NameOf(name) => {
            for child in node.children() {
                name_types(child, NodeKind::NameOf, holder, names);
            }
            let class = name.class.value();
            if let Some(member) = &name.member {
                name_last_part(member.name.span, member.name.value, "property", names);
            } else if class.contains(&b'.') {
                name_last_part(name.class.span(), class, "property", names);
            } else if class.first().is_some_and(u8::is_ascii_lowercase) {
                name_last_part(name.class.span(), class, "variable", names);
            }

            return;
        }
        _ => {
            let (holder, above) = match node.kind() {
                NodeKind::Expression
                | NodeKind::Statement
                | NodeKind::Identifier
                | NodeKind::Variable
                | NodeKind::Terminator => (holder, above),
                kind => (kind, holder),
            };
            for child in node.children() {
                name_types(child, holder, above, names);
            }

            return;
        }
    };

    let span = node.span();
    names.insert(span.start.offset, (span.end.offset, r#type));
}

/// Records that the part after the last `.` of the dotted name `value`, at `span`, is a `type`, and ends the name
/// recorded before it there.
fn name_last_part(span: Span, value: &[u8], r#type: &'static str, names: &mut BTreeMap<u32, (u32, &'static str)>) {
    let part = value.rsplit(|byte| *byte == b'.').next().unwrap_or(value);
    let start = span.end.offset - part.len() as u32;
    if let Some((end, _)) = names.range_mut(..start).next_back().map(|(_, name)| name)
        && *end > start
    {
        *end = start;
    }

    names.insert(start, (span.end.offset, r#type));
}

/// What an identifier is in `holder`, which `above` holds.
fn name_type(holder: NodeKind, above: NodeKind) -> &'static str {
    match holder {
        NodeKind::Method
        | NodeKind::NamedConstructor
        | NodeKind::Law
        | NodeKind::ConstructorName
        | NodeKind::FunctionCall => "method",
        NodeKind::ClassLikeMemberSelector => match above {
            NodeKind::MethodCall | NodeKind::NullSafeMethodCall => "method",
            _ => "property",
        },
        NodeKind::EnumCaseUnitItem
        | NodeKind::EnumCaseBackedItem
        | NodeKind::EnumCaseDataItem
        | NodeKind::ClassLikeConstantItem
        | NodeKind::PropertyPattern
        | NodeKind::NamedValue => "property",
        NodeKind::PropertyHook | NodeKind::IndexerAccessor => "keyword",
        NodeKind::ConstantAccess if above == NodeKind::GenericClass => "type",
        NodeKind::ConstantAccess
        | NodeKind::LocalTarget
        | NodeKind::ForOfVariable
        | NodeKind::LocalUnpack
        | NodeKind::Label
        | NodeKind::Break
        | NodeKind::Continue
        | NodeKind::RestPattern
        | NodeKind::NamedArgument
        | NodeKind::TupleElementHint
        | NodeKind::TypePattern
        | NodeKind::MagicConstant => "variable",
        _ => "type",
    }
}

/// Prints the CST as a rich, human-readable tree.
fn print_cst_tree(program: &Program) {
    let tree = node_to_tree(Node::Program(program));
    println!();
    println!("{}", tree);
    println!();
}

/// Prints the CST in a machine-readable, pretty-printed JSON format.
fn print_cst_json(program: &Program) -> Result<(), Error> {
    let result = json!({
        "program": program,
    });

    println!("{}", serde_json::to_string_pretty(&result)?);

    Ok(())
}

/// Prints the list of resolved symbol names from the CST.
fn print_names<'arena>(arena: &'arena LocalArena, program: &Program<'arena>) -> Result<(), Error> {
    let resolver = NameResolver::new(arena);
    let names = resolver.resolve(program);

    println!();
    println!("  {}", "Resolved Names".bold().underline());
    println!();
    println!("  {: <10} {: <50} {}", "Offset".bold(), "Name".bold(), "Imported".bold());
    println!("  {0:─<10} {0:─<50} {0:─<10}", "");

    for (start, end, name, is_imported) in names.iter() {
        let imported_str = if is_imported { "✅".green() } else { "❌".red() };
        let name_str = String::from_utf8_lossy(name);
        println!("  {: <10} {: <50} {}", format!("@{start}..{end}").dimmed(), name_str.cyan(), imported_str);
    }
    println!();
    Ok(())
}

/// Recursively converts an CST `Node` into a rich `termtree::Tree`.
fn node_to_tree(node: Node) -> Tree<String> {
    let label = match node {
        // Semicolons!
        Node::Statement(Statement::Noop(_)) => {
            format!("{} {}", "Statement".bold().underline(), ";".red().bold())
        }
        Node::Terminator(Terminator::Semicolon(_)) => {
            format!("{} {}", "Terminator".dimmed(), ";".red().bold())
        }
        Node::Terminator(Terminator::Missing(_)) => {
            format!("{} {}", "Terminator".dimmed(), "<missing>".red().bold())
        }
        // Structural nodes
        Node::Program(_) => "Program".bold().underline().to_string(),
        Node::Statement(_) => "Statement".bold().underline().to_string(),
        Node::Expression(_) => "Expression".bold().underline().to_string(),
        // Literals
        Node::LiteralString(s) => {
            let value = s.value.map(|v| String::from_utf8_lossy(v).into_owned()).unwrap_or_default();
            format!("{} {}", "LiteralString".green(), format!("{:?}", value).yellow())
        }
        Node::LiteralInteger(i) => {
            format!("{} {}", "LiteralInteger".green(), i.value.map_or("?".to_string(), |v| v.to_string()).yellow())
        }
        Node::LiteralFloat(f) => format!("{} {}", "LiteralFloat".green(), f.value.to_string().yellow()),
        // Identifiers
        Node::LocalIdentifier(id) => {
            format!("{} {}", "LocalIdentifier".cyan(), String::from_utf8_lossy(id.value).bright_black())
        }
        Node::QualifiedIdentifier(id) => {
            format!("{} {}", "QualifiedIdentifier".cyan(), String::from_utf8_lossy(id.value).bright_black())
        }
        Node::FullyQualifiedIdentifier(id) => {
            format!("{} {}", "FullyQualifiedIdentifier".cyan(), String::from_utf8_lossy(id.value).bright_black())
        }
        // Variables
        Node::DirectVariable(var) => {
            format!("{} {}", "DirectVariable".cyan(), String::from_utf8_lossy(var.name).yellow())
        }
        // Operators
        Node::BinaryOperator(op) => {
            format!("{} {}", "BinaryOperator".magenta(), String::from_utf8_lossy(op.as_bytes()).bold())
        }
        Node::UnaryPrefixOperator(op) => {
            format!("{} {}", "UnaryPrefixOperator".magenta(), String::from_utf8_lossy(op.as_bytes()).bold())
        }
        Node::UnaryPostfixOperator(op) => format!("{} {}", "UnaryPostfixOperator".magenta(), op.as_str().bold()),
        Node::AssignmentOperator(op) => format!("{} {}", "AssignmentOperator".magenta(), op.as_str().bold()),
        Node::ClassLikeMemberMissingSelector(_) | Node::ClassLikeConstantMissingSelector(_) => {
            "<missing>".bold().underline().red().to_string()
        }
        Node::Error(_) => "<error>".bold().underline().red().to_string(),
        // Everything else -> Dimmed
        _ => format!("{}", node.kind().to_string().dimmed()),
    };

    let mut tree = Tree::new(label);
    for child in node.children() {
        tree.push(node_to_tree(child));
    }

    tree
}

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::binding::LocalKind;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Block;
use mago_syntax::cst::Closure;
use mago_syntax::cst::ConstantAccess;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Function;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::Method;
use mago_syntax::cst::Program;
use mago_syntax::cst::Return;
use mago_syntax::walker::Walker;
use mago_word::Word;
use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;
use crate::utils::quoted_source;

/// Spec section 2: a value that borrows a `using` local can't leave the block that disposes it, as Rust's E0597
/// ("borrowed value does not live long enough") decides for a `Disposable` alone. The local under another name, a
/// lambda that reads it, and an object whose constructor keeps it in a field, or hands it to one that does, borrow it.
/// A `return`, a field and a local declared outside the block take the value out of the block, and each is refused.
/// Returning the local itself stays: its caller is its owner.
pub(crate) fn check_borrowed_disposables<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &AnalysisArtifacts,
    program: &Program<'arena>,
) {
    let mut walk = Borrows {
        codebase: context.codebase,
        names: context.resolved_names,
        artifacts,
        blocks: Vec::new(),
        frames: Vec::new(),
        usings: Vec::new(),
        aliases: HashMap::default(),
        found: Vec::new(),
    };
    BorrowWalker.walk_program(program, &mut walk);

    for escape in walk.found {
        let using = &walk.usings[escape.using];
        let quoted = quoted_source(context, escape.span);
        let disposer = &using.frame_name;
        let owned = &using.type_name;
        let message = match &escape.how {
            How::Itself => format!(
                "`{quoted}` keeps `{}` past its block, and {disposer} disposes it when that block ends.",
                using.name
            ),
            How::Alias => format!(
                "`{quoted}` is `{}` under another name, and {disposer} disposes it when its block ends.",
                using.name
            ),
            How::Lambda => {
                format!("`{quoted}` reads `{}`, and {disposer} disposes it when its block ends.", using.name)
            }
            How::Keeps(_) => {
                format!("`{quoted}` keeps `{}` in a field, and {disposer} disposes it when its block ends.", using.name)
            }
        };
        let help = match &escape.how {
            How::Itself | How::Alias => format!("Return the {owned} itself, or keep it inside the block."),
            How::Lambda => format!("Call it inside the block, or return the {owned} itself."),
            How::Keeps(made) => format!("Return the {owned} itself, or keep the {made} inside the block."),
        };
        context.collector.report_with_code(
            IssueCode::BorrowedDisposable,
            Issue::error(message)
                .with_annotation(Annotation::primary(escape.span).with_message("Leaves the block here."))
                .with_annotation(
                    Annotation::secondary(using.declaration).with_message("Disposed when this block ends."),
                )
                .with_help(help),
        );
    }
}

enum How {
    /// The `using` local itself, where only a `return` may hand it out.
    Itself,
    Alias,
    Lambda,
    /// An object its constructor keeps the local in, by its type's name.
    Keeps(String),
}

struct Borrow {
    using: usize,
    how: How,
}

struct UsingLocal {
    name: String,
    /// The name in the declaration, which every use of the local binds to.
    declaration: Span,
    /// The block that disposes it.
    block: Span,
    /// The function-like the block stands in.
    frame: u32,
    /// What disposes it, as the message names it: `open`, or `a lambda`.
    frame_name: String,
    type_name: String,
}

struct Escape {
    using: usize,
    span: Span,
    how: How,
}

struct Frame {
    start: u32,
    name: String,
}

struct Borrows<'walk, 'arena> {
    codebase: &'walk CodebaseMetadata,
    names: &'walk ResolvedNames<'arena>,
    artifacts: &'walk AnalysisArtifacts,
    blocks: Vec<Span>,
    frames: Vec<Frame>,
    usings: Vec<UsingLocal>,
    /// The `using` local each local that borrows one holds, by the offset of its declaration.
    aliases: HashMap<u32, usize>,
    found: Vec<Escape>,
}

impl Borrows<'_, '_> {
    fn frame(&self) -> u32 {
        self.frames.last().map_or(0, |frame| frame.start)
    }

    /// The `using` local a local is, or borrows, by its declaration.
    fn using_of(&self, declaration: Span, kind: LocalKind) -> Option<usize> {
        if matches!(kind, LocalKind::Using) {
            return self.usings.iter().position(|using| using.declaration == declaration);
        }
        self.aliases.get(&declaration.start.offset).copied()
    }

    /// The `using` local `expression` borrows, and how.
    fn borrow(&self, expression: &Expression<'_>) -> Option<Borrow> {
        match expression {
            Expression::Parenthesized(parenthesized) => self.borrow(parenthesized.expression),
            Expression::Conditional(conditional) => {
                conditional.then.and_then(|then| self.borrow(then)).or_else(|| self.borrow(conditional.r#else))
            }
            Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::NullCoalesce(_)) => {
                self.borrow(binary.lhs).or_else(|| self.borrow(binary.rhs))
            }
            Expression::ConstantAccess(access) => {
                let Some(Binding::Local(local)) = self.names.binding(&access.name) else {
                    return None;
                };
                let using = self.using_of(local.declaration, local.kind)?;
                let how = if matches!(local.kind, LocalKind::Using) { How::Itself } else { How::Alias };

                Some(Borrow { using, how })
            }
            Expression::Closure(closure) => {
                let mut read = Vec::new();
                Mentions { names: self.names }.walk_block(&closure.body, &mut read);
                self.read_lambda(&read)
            }
            Expression::ArrowFunction(arrow) => {
                let mut read = Vec::new();
                Mentions { names: self.names }.walk_expression(arrow.expression, &mut read);
                self.read_lambda(&read)
            }
            Expression::Instantiation(instantiation) => self.kept_by(instantiation),
            _ => None,
        }
    }

    fn read_lambda(&self, read: &[(Span, LocalKind)]) -> Option<Borrow> {
        read.iter()
            .find_map(|(declaration, kind)| self.using_of(*declaration, *kind))
            .map(|using| Borrow { using, how: How::Lambda })
    }

    /// The `using` local `instantiation` gives to a constructor that keeps it.
    fn kept_by(&self, instantiation: &Instantiation<'_>) -> Option<Borrow> {
        let made = self.artifacts.get_expression_type(instantiation)?;
        let class = made.types.iter().find_map(|atomic| match atomic {
            TAtomic::Object(TObject::Named(named)) => Some(named.name),
            _ => None,
        })?;
        let constructor = self.codebase.get_declaring_method(class, word(b"__construct"))?;
        let arguments = instantiation.argument_list.as_ref()?;
        for (position, argument) in arguments.arguments.iter().enumerate() {
            let (index, value) = match argument {
                Argument::Positional(argument) => (Some(position), argument.value),
                Argument::Named(argument) => (
                    constructor.parameters.iter().position(|parameter| {
                        let written = parameter.name.0.as_bytes();
                        written.strip_prefix(b"$").unwrap_or(written) == argument.name.value
                    }),
                    argument.value,
                ),
            };
            let Some(index) = index else {
                continue;
            };
            let Some(borrow) = self.borrow(value) else {
                continue;
            };
            if self.keeps(class, index, &mut HashSet::default()) {
                return Some(Borrow { using: borrow.using, how: How::Keeps(short(class)) });
            }
        }

        None
    }

    /// Whether the constructor of `class` keeps its parameter `index` in a field, or hands it to one that does.
    fn keeps(&self, class: Word, index: usize, seen: &mut HashSet<(Word, usize)>) -> bool {
        if !seen.insert((class, index)) {
            return false;
        }
        let Some(constructor) = self.codebase.get_declaring_method(class, word(b"__construct")) else {
            return false;
        };

        constructor.kept_parameters.iter().filter(|kept| usize::from(kept.parameter) == index).any(|kept| {
            match kept.handed_to {
                None => true,
                Some((inner, position)) => self.keeps(inner, usize::from(position), seen),
            }
        })
    }

    /// Records `how` as an escape of the `using` local `expression` borrows, in the frame it is declared in.
    fn refuse(&mut self, expression: &Expression<'_>, itself_allowed: bool) {
        let Some(borrow) = self.borrow(expression) else {
            return;
        };
        if self.usings[borrow.using].frame != self.frame() || (itself_allowed && matches!(borrow.how, How::Itself)) {
            return;
        }
        self.found.push(Escape { using: borrow.using, span: expression.span(), how: borrow.how });
    }
}

fn short(class: Word) -> String {
    let full = class.to_string();
    full.rsplit('\\').next().unwrap_or(&full).to_owned()
}

/// The locals a lambda's body reads, by their declarations.
struct Mentions<'walk, 'arena> {
    names: &'walk ResolvedNames<'arena>,
}

impl<'ast, 'arena> Walker<'ast, 'arena, Vec<(Span, LocalKind)>> for Mentions<'_, 'arena> {
    fn walk_in_constant_access(&self, access: &'ast ConstantAccess<'arena>, read: &mut Vec<(Span, LocalKind)>) {
        if let Some(Binding::Local(local)) = self.names.binding(&access.name) {
            read.push((local.declaration, local.kind));
        }
    }
}

struct BorrowWalker;

impl<'ast, 'arena> Walker<'ast, 'arena, Borrows<'_, 'arena>> for BorrowWalker {
    fn walk_in_block(&self, block: &'ast Block<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.blocks.push(block.span());
    }

    fn walk_out_block(&self, _block: &'ast Block<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.blocks.pop();
    }

    fn walk_in_method(&self, method: &'ast Method<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        let name = format!("`{}`", String::from_utf8_lossy(method.name.value));
        borrows.frames.push(Frame { start: method.span().start.offset, name });
    }

    fn walk_out_method(&self, _method: &'ast Method<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.frames.pop();
    }

    fn walk_in_function(&self, function: &'ast Function<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        let name = format!("`{}`", String::from_utf8_lossy(function.name.value));
        borrows.frames.push(Frame { start: function.span().start.offset, name });
    }

    fn walk_out_function(&self, _function: &'ast Function<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.frames.pop();
    }

    fn walk_in_closure(&self, closure: &'ast Closure<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.frames.push(Frame { start: closure.span().start.offset, name: "the lambda".to_owned() });
    }

    fn walk_out_closure(&self, _closure: &'ast Closure<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.frames.pop();
    }

    fn walk_in_arrow_function(&self, arrow: &'ast ArrowFunction<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.frames.push(Frame { start: arrow.span().start.offset, name: "the lambda".to_owned() });
    }

    fn walk_out_arrow_function(&self, _arrow: &'ast ArrowFunction<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.frames.pop();
    }

    fn walk_in_local_declaration(
        &self,
        declaration: &'ast LocalDeclaration<'arena>,
        borrows: &mut Borrows<'_, 'arena>,
    ) {
        let LocalTarget::Name(name) = &declaration.target else {
            return;
        };
        if declaration.is_using() {
            let Some(block) = borrows.blocks.last().copied() else {
                return;
            };
            let type_name = borrows
                .artifacts
                .get_expression_type(declaration.value)
                .and_then(|value| {
                    value.types.iter().find_map(|atomic| match atomic {
                        TAtomic::Object(TObject::Named(named)) => Some(short(named.name)),
                        _ => None,
                    })
                })
                .unwrap_or_else(|| "value".to_owned());
            let frame_name = borrows.frames.last().map_or_else(|| "its block".to_owned(), |frame| frame.name.clone());
            borrows.usings.push(UsingLocal {
                name: String::from_utf8_lossy(name.value).into_owned(),
                declaration: name.span,
                block,
                frame: borrows.frame(),
                frame_name,
                type_name,
            });
        } else if let Some(borrow) = borrows.borrow(declaration.value) {
            borrows.aliases.insert(name.span.start.offset, borrow.using);
        }
    }

    fn walk_in_return(&self, r#return: &'ast Return<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        if let Some(value) = r#return.value {
            borrows.refuse(value, true);
        }
    }

    fn walk_in_assignment(&self, assignment: &'ast Assignment<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        if !matches!(assignment.operator, AssignmentOperator::Assign(_)) {
            return;
        }
        match assignment.lhs.unparenthesized() {
            Expression::Access(Access::Property(_)) => borrows.refuse(assignment.rhs, false),
            Expression::ConstantAccess(target) => {
                let Some(Binding::Local(local)) = borrows.names.binding(&target.name) else {
                    return;
                };
                let Some(borrow) = borrows.borrow(assignment.rhs) else {
                    return;
                };
                if local.declaration.start.offset < borrows.usings[borrow.using].block.start.offset {
                    borrows.refuse(assignment.rhs, false);
                } else {
                    borrows.aliases.insert(local.declaration.start.offset, borrow.using);
                }
            }
            _ => {}
        }
    }
}

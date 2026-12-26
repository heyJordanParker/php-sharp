//! Spec section 2: no borrow of a `using` local leaves the block that disposes it.

use mago_codex::borrow::Borrow;
use mago_codex::borrow::Constructor;
use mago_codex::borrow::Handed;
use mago_codex::borrow::Passed;
use mago_codex::borrow::borrowed;
use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::Block;
use mago_syntax::cst::Closure;
use mago_syntax::cst::Expression;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::NamedConstructor;
use mago_syntax::cst::ObjectInitializer;
use mago_syntax::cst::Program;
use mago_syntax::cst::Return;
use mago_syntax::walker::Walker;
use mago_word::Word;
use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;
use crate::utils::quoted_source;

/// Refuses a `return`, a field write and a write to a local of an outer block that would keep a borrow of a `using`
/// local after its block disposes it, as Rust refuses a borrow that outlives its value. A value borrows the local when
/// it is the local under another name, a lambda that reads it, or an object whose constructor keeps it.
pub(crate) fn check_escaping_borrows<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &AnalysisArtifacts,
    program: &Program<'arena>,
) {
    let mut walk = Borrows {
        codebase: context.codebase,
        names: context.resolved_names,
        artifacts,
        blocks: Vec::new(),
        functions: Vec::new(),
        usings: HashMap::default(),
        locals: HashMap::default(),
        escapes: Vec::new(),
    };
    BorrowWalker.walk_program(program, &mut walk);

    for escape in walk.escapes {
        let value = quoted_source(context, escape.value);
        let Escape { using, function, .. } = &escape;
        let Using { name, class, .. } = using;
        let disposes = format!("`{function}` disposes it when its block ends.");
        let (message, kept) = match &escape.borrower {
            Borrower::Itself => (format!("`{function}` disposes `{name}` when its block ends."), format!("`{name}`")),
            Borrower::Name => (format!("`{value}` is `{name}`, and {disposes}"), format!("`{value}`")),
            Borrower::Lambda => (format!("`{value}` reads `{name}`, and {disposes}"), "the lambda".to_owned()),
            Borrower::Object(borrower) => {
                (format!("`{value}` keeps `{name}` in a field, and {disposes}"), format!("the {borrower}"))
            }
        };
        let help = if escape.returned && !matches!(escape.borrower, Borrower::Itself) {
            format!("Return the {class} itself, or keep {kept} inside the block.")
        } else {
            format!("Keep {kept} inside the block.")
        };

        context.collector.report_with_code(
            IssueCode::EscapingBorrow,
            Issue::error(format!("{message} {help}"))
                .with_annotation(Annotation::primary(escape.value).with_message("It leaves the block here."))
                .with_annotation(Annotation::secondary(using.span).with_message("Disposed when this block ends.")),
        );
    }
}

/// A `using` local, and where its block starts.
#[derive(Clone)]
struct Using {
    name: String,
    /// The short name of its value's class.
    class: String,
    block: u32,
    span: Span,
}

enum Borrower {
    Itself,
    Name,
    Lambda,
    /// The short name of the outermost class that keeps it.
    Object(String),
}

struct Escape {
    value: Span,
    borrower: Borrower,
    using: Using,
    /// The name of the method whose block it is.
    function: String,
    returned: bool,
}

struct Borrows<'walk, 'arena> {
    codebase: &'walk CodebaseMetadata,
    names: &'walk ResolvedNames<'arena>,
    artifacts: &'walk AnalysisArtifacts,
    /// Where each block the walk is in starts, innermost last.
    blocks: Vec<u32>,
    /// Where each method and lambda the walk is in starts, with its method's name, innermost last.
    functions: Vec<(u32, String)>,
    /// Each `using` local by the offset it is declared at.
    usings: HashMap<u32, Using>,
    /// What each local borrows, by the offset it is declared at.
    locals: HashMap<u32, Vec<Borrow>>,
    escapes: Vec<Escape>,
}

/// Where a value leaves to.
#[derive(Clone, Copy)]
enum Exit {
    Return,
    Field,
    /// A local declared at this offset.
    Local(u32),
}

fn short_name(class: Word) -> String {
    let class = String::from_utf8_lossy(class.as_bytes());

    class.rsplit('\\').next().unwrap_or_default().to_owned()
}

impl Borrows<'_, '_> {
    fn value(&self, expression: &Expression<'_>) -> Vec<Borrow> {
        borrowed(self.names, expression, &|declaration| self.locals.get(&declaration).cloned().unwrap_or_default())
    }

    /// Records the escape when `expression`, leaving through `exit`, borrows a `using` local whose block it leaves.
    /// Returns what it borrows, for a local that stays inside.
    fn leave(&mut self, expression: &Expression<'_>, exit: Exit) -> Vec<Borrow> {
        let borrows = self.value(expression);
        let escaping = borrows.iter().find_map(|borrow| {
            let using = self.usings.get(&borrow.origin)?;
            let leaves = match exit {
                Exit::Return => self.functions.last().is_none_or(|(start, _)| borrow.origin >= *start),
                Exit::Field => true,
                Exit::Local(declaration) => declaration < using.block,
            };
            let kept = leaves && borrow.handed.iter().all(|handed| self.keeps(*handed, None, &mut HashSet::default()));

            kept.then(|| (borrow, using.clone()))
        });

        if let Some((borrow, using)) = escaping {
            let borrower = match borrow.handed.last().map(|handed| handed.constructor) {
                Some(Constructor::Of { class, .. }) => Borrower::Object(short_name(class)),
                _ if borrow.lambda => Borrower::Lambda,
                _ if self.is_local(expression, borrow.origin) => Borrower::Itself,
                _ => Borrower::Name,
            };
            self.escapes.push(Escape {
                value: expression.span(),
                borrower,
                using,
                function: self.functions.last().map(|(_, name)| name.clone()).unwrap_or_default(),
                returned: matches!(exit, Exit::Return),
            });
        }

        borrows
    }

    /// Whether `expression` is the local declared at `offset`.
    fn is_local(&self, expression: &Expression<'_>, offset: u32) -> bool {
        let Expression::ConstantAccess(access) = expression.unparenthesized() else {
            return false;
        };
        let Some(Binding::Local(local)) = self.names.binding(&access.name) else {
            return false;
        };

        local.declaration.start.offset == offset
    }

    /// Whether the constructor `handed` names keeps the value it is handed, where `within` is the class whose
    /// constructor hands it over.
    fn keeps(&self, handed: Handed, within: Option<Word>, seen: &mut HashSet<(Word, Word, u32)>) -> bool {
        let main = word(b"__construct");
        let (class, method) = match handed.constructor {
            Constructor::Of { class, name } => (Some(class), name.unwrap_or(main)),
            Constructor::Super => {
                let parent = within.and_then(|class| self.codebase.get_class_like(class)?.direct_parent_class);

                (parent, main)
            }
            Constructor::This => (within, main),
        };
        let Some(class) = class else {
            return false;
        };
        let Some(metadata) = self.codebase.get_declaring_method(class, method) else {
            return false;
        };
        let place = match handed.passed {
            Passed::Place(place) => Some(place),
            Passed::Named(name) => metadata
                .parameters
                .iter()
                .position(|parameter| parameter.name.0.as_bytes().strip_prefix(b"$") == Some(name.as_bytes()))
                .map(|place| place as u32),
        };
        let Some(place) = place else {
            return false;
        };
        if !seen.insert((class, method, place)) {
            return false;
        }
        let declaring = self.codebase.get_declaring_method_identifier(&MethodIdentifier::new(class, method));

        metadata.kept_borrows.iter().any(|(kept, further)| {
            *kept == place && further.iter().all(|handed| self.keeps(*handed, Some(declaring.get_class_name()), seen))
        })
    }

    /// Enters a lambda, which is named for the method it is written in, whose reader sees the block.
    fn enter_lambda(&mut self, start: u32) {
        let name = self.functions.last().map(|(_, name)| name.clone()).unwrap_or_default();
        self.functions.push((start, name));
    }
}

struct BorrowWalker;

impl<'ast, 'arena> Walker<'ast, 'arena, Borrows<'_, 'arena>> for BorrowWalker {
    fn walk_in_method(&self, method: &'ast Method<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        let name = String::from_utf8_lossy(method.name.value).into_owned();
        borrows.functions.push((method.span().start.offset, name));
        if let MethodBody::Expression(body) = &method.body {
            borrows.leave(body.expression, Exit::Return);
        }
    }

    fn walk_out_method(&self, _method: &'ast Method<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.functions.pop();
    }

    fn walk_in_named_constructor(&self, named: &'ast NamedConstructor<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        let name = String::from_utf8_lossy(named.name.value).into_owned();
        borrows.functions.push((named.span().start.offset, name));
    }

    fn walk_out_named_constructor(&self, _named: &'ast NamedConstructor<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.functions.pop();
    }

    fn walk_in_arrow_function(&self, arrow: &'ast ArrowFunction<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.enter_lambda(arrow.span().start.offset);
        borrows.leave(arrow.expression, Exit::Return);
    }

    fn walk_out_arrow_function(&self, _arrow: &'ast ArrowFunction<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.functions.pop();
    }

    fn walk_in_closure(&self, closure: &'ast Closure<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.enter_lambda(closure.span().start.offset);
    }

    fn walk_out_closure(&self, _closure: &'ast Closure<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.functions.pop();
    }

    fn walk_in_block(&self, block: &'ast Block<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.blocks.push(block.left_brace.start.offset);
    }

    fn walk_out_block(&self, _block: &'ast Block<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        borrows.blocks.pop();
    }

    fn walk_in_local_declaration(&self, declared: &'ast LocalDeclaration<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        let [local] = declared.target.names()[..] else {
            return;
        };
        let offset = local.span.start.offset;
        if !declared.is_using() {
            let value = borrows.value(declared.value);
            borrows.locals.insert(offset, value);

            return;
        }

        let class = borrows.artifacts.get_expression_type(declared.value).and_then(|value_type| {
            value_type.types.iter().find_map(|atomic| match atomic {
                TAtomic::Object(TObject::Named(named)) => Some(short_name(named.name)),
                _ => None,
            })
        });
        let using = Using {
            name: String::from_utf8_lossy(local.value).into_owned(),
            class: class.unwrap_or_else(|| "value".to_owned()),
            block: borrows.blocks.last().copied().unwrap_or_default(),
            span: local.span,
        };
        borrows.usings.insert(offset, using);
        borrows.locals.insert(offset, vec![Borrow { origin: offset, handed: Vec::new(), lambda: false }]);
    }

    fn walk_in_return(&self, r#return: &'ast Return<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        if let Some(value) = r#return.value {
            borrows.leave(value, Exit::Return);
        }
    }

    fn walk_in_assignment(&self, assignment: &'ast Assignment<'arena>, borrows: &mut Borrows<'_, 'arena>) {
        let mut target = assignment.lhs;
        loop {
            target = match target {
                Expression::ArrayAccess(access) => access.array,
                Expression::ArrayAppend(append) => append.array,
                Expression::Parenthesized(parenthesized) => parenthesized.expression,
                _ => break,
            };
        }
        match target {
            Expression::Access(_) => {
                borrows.leave(assignment.rhs, Exit::Field);
            }
            Expression::ConstantAccess(access) => match borrows.names.binding(&access.name) {
                Some(Binding::Local(local)) => {
                    let offset = local.declaration.start.offset;
                    let value = borrows.leave(assignment.rhs, Exit::Local(offset));
                    borrows.locals.entry(offset).or_default().extend(value);
                }
                Some(Binding::Member) => {
                    borrows.leave(assignment.rhs, Exit::Field);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn walk_in_object_initializer(
        &self,
        initializer: &'ast ObjectInitializer<'arena>,
        borrows: &mut Borrows<'_, 'arena>,
    ) {
        for value in initializer.values.iter() {
            borrows.leave(value.value, Exit::Field);
        }
    }
}

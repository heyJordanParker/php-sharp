//! Writes what a page prints in a row as one text.
//!
//! A `.sharphtml` file gives a method that calls `markup.text(…)` for each piece of the page, which looks at what the piece
//! is and adds it to the text before it. The compiler knows what each piece is, so the pieces that stand in a row are the
//! parts of one text here, and the page grows once for all of them. What a page writes itself is no object then.

use crate::joined::ESCAPE;
use crate::llvm::borrow::changed_by;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::each;
use crate::walk::each_in;

/// The most parts that are added at once.
const PARTS: usize = 48;

pub(crate) fn print(program: &mut Program) {
    let Some(markup) = Markup::of(program) else { return };
    for function in &mut program.functions {
        let pages = markup.pages(function);
        if !pages.is_empty() {
            markup.rows(&mut function.body, &pages);
        }
    }
}

/// The library's classes that a page is written with, and their methods.
struct Markup {
    class: ClassId,
    html: ClassId,
    text: FunctionId,
    attribute: FunctionId,
    url: Option<FunctionId>,
    /// Those that do anything else with a page.
    others: Vec<FunctionId>,
    raw: Option<FunctionId>,
    /// `Url.value`, the address as a text.
    address: Option<FunctionId>,
}

impl Markup {
    fn of(program: &Program) -> Option<Self> {
        let class = |name: &[u8]| {
            let is_named = |class: &crate::mir::Class| class.name == name && class.fields == [Type::Text];

            program.classes.iter().position(is_named).map(ClassId)
        };
        let function = |name: &[u8]| program.functions.iter().position(|held| held.name == name).map(FunctionId);
        let others: [&[u8]; 3] = [b"Markup::flag", b"Markup::component", b"Markup::build"];

        Some(Self {
            class: class(b"Sharp.Text.Markup")?,
            html: class(b"Sharp.Text.Html")?,
            text: function(b"Markup::text")?,
            attribute: function(b"Markup::attribute")?,
            url: function(b"Markup::url"),
            others: others.into_iter().filter_map(function).collect(),
            raw: function(b"Html::raw"),
            address: function(b"Url::value"),
        })
    }

    /// The locals that hold a page which the function alone reaches, and only to write it. Nothing that a piece runs sees
    /// how far the page is then, so all of them can be worked out before the first is added.
    fn pages(&self, function: &Function) -> Vec<Local> {
        let mut pages: Vec<Local> = Vec::new();
        let mut is_told = function.asynchronous || function.yields.is_some();
        each_in(&function.body, &mut |node| {
            // A page that is not whole goes on after a `catch`.
            is_told |= matches!(node, Node::Statement(Statement::Try { .. }));
            if let Node::Expression(call) = node
                && let Some((_, page)) = self.called(call)
                && !pages.contains(&page)
            {
                pages.push(page);
            }
        });
        if is_told {
            return Vec::new();
        }
        pages.retain(|page| {
            let (mut read, mut written, mut set) = (0, 0, 0);
            each_in(&function.body, &mut |node| {
                changed_by(node, &mut |local| set += usize::from(local == *page));
                let Node::Expression(expression) = node else { return };
                read += usize::from(*expression == Expression::Local(*page));
                written += usize::from(self.called(expression).is_some_and(|(_, held)| held == *page));
                set += if *expression == Expression::Address(*page) { 2 } else { 0 };
            });

            page.0 >= function.parameters && read == written && set == 1
        });

        pages
    }

    /// The method of a page that the expression calls, and the local that holds the page.
    fn called(&self, call: &Expression) -> Option<(FunctionId, Local)> {
        let Expression::Call(function, arguments) = call else { return None };
        let is_known = [self.text, self.attribute].contains(function)
            || self.url == Some(*function)
            || self.others.contains(function);
        match arguments.first().map(bare) {
            Some(Expression::Local(page)) if is_known => Some((*function, *page)),
            _ => None,
        }
    }

    /// Has each row of statements that print to one of the pages do so at once.
    fn rows(&self, body: &mut Vec<Statement>, pages: &[Local]) {
        let mut rows = Vec::with_capacity(body.len());
        let mut row: Option<(Local, Vec<Expression>)> = None;
        for mut statement in std::mem::take(body) {
            if let Some((page, parts)) = self.printed(&statement).filter(|(page, _)| pages.contains(page)) {
                if row.as_ref().is_some_and(|(held, before)| *held != page || before.len() + parts.len() > PARTS) {
                    rows.extend(row.take().map(|row| self.added(row)));
                }
                let (_, held) = row.get_or_insert_with(|| (page, Vec::new()));
                for part in parts {
                    match (held.last_mut(), part) {
                        (Some(Expression::Text(before)), Expression::Text(text)) => before.extend(text),
                        (_, part) => held.push(part),
                    }
                }
                continue;
            }
            rows.extend(row.take().map(|row| self.added(row)));
            blocks(&mut statement, &mut |body| self.rows(body, pages));
            rows.push(statement);
        }
        rows.extend(row.take().map(|row| self.added(row)));
        *body = rows;
    }

    /// The statement that adds the parts to the page.
    fn added(&self, (page, parts): (Local, Vec<Expression>)) -> Statement {
        let before = Expression::Field(Box::new(Expression::Local(page)), self.class, 0);
        let whole = Expression::Join([before].into_iter().chain(parts).collect());

        Statement::Evaluate(Expression::SetField(Box::new(Expression::Local(page)), self.class, 0, Box::new(whole)))
    }

    /// The page that the statement prints to, and the parts that it prints there, where the compiler knows what each is.
    fn printed(&self, statement: &Statement) -> Option<(Local, Vec<Expression>)> {
        let Statement::Evaluate(value) = statement else { return None };
        let call = bare(value);
        let (function, page) = self.called(call)?;
        let Expression::Call(_, arguments) = call else { return None };
        // What a piece throws says where the page writes it.
        let at = |mut part: Expression| {
            let mut around = value;
            let mut sites = Vec::new();
            while let Expression::At(site, inner) = around {
                sites.push(site);
                around = inner;
            }
            for site in sites.into_iter().rev() {
                part = Expression::At(site.clone(), Box::new(part));
            }

            part
        };
        let parts = match arguments.as_slice() {
            [_, value] if function == self.text => vec![self.part(value, &at)?],
            [_, name, value] if function == self.attribute => self.named(name, self.part(value, &at)?, &at),
            [_, name, value] if Some(function) == self.url => {
                let address = Expression::Call(self.address?, vec![at(value.clone())]);

                self.named(name, escaped(address), &at)
            }
            _ => return None,
        };
        // A piece that reads the page has to find what stands before it there.
        let reads = |part: &Expression| {
            let mut found = false;
            each(part, &mut |node| found |= matches!(node, Node::Expression(Expression::Local(held)) if *held == page));

            found
        };

        (!parts.iter().any(reads)).then_some((page, parts))
    }

    /// The parts of an attribute of the name.
    fn named(&self, name: &Expression, value: Expression, at: &dyn Fn(Expression) -> Expression) -> Vec<Expression> {
        let text = |text: &[u8]| Expression::Text(text.to_vec());

        vec![text(b" "), self.markup(name, at), text(b"=\""), value, text(b"\"")]
    }

    /// What `markup.text` writes of a value, whose type the call says.
    fn part(&self, value: &Expression, at: &dyn Fn(Expression) -> Expression) -> Option<Expression> {
        let Expression::Boxed(kind, value) = bare(value) else { return None };

        Some(match kind {
            Type::Object => self.markup(value, at),
            Type::Text => escaped(at((**value).clone())),
            Type::Int => Expression::IntToText(Box::new(at((**value).clone()))),
            Type::Float => Expression::Runtime("sharp_float_to_text", Type::Text, vec![at((**value).clone())]),
            _ => return None,
        })
    }

    /// The text of an `Html`, which is written as it is.
    fn markup(&self, html: &Expression, at: &dyn Fn(Expression) -> Expression) -> Expression {
        if let Expression::Call(function, arguments) = bare(html)
            && Some(*function) == self.raw
            && let [text] = arguments.as_slice()
            && let Expression::Text(text) = bare(text)
        {
            return Expression::Text(text.clone());
        }

        Expression::Field(Box::new(at(html.clone())), self.html, 0)
    }
}

/// The text with entities for the characters that HTML reads as its own.
fn escaped(text: Expression) -> Expression {
    Expression::Runtime(ESCAPE, Type::Text, vec![text])
}

use mago_allocator::Arena;
use mago_span::Position;

use crate::T;
use crate::cst::cst::BinaryOperator;
use crate::cst::cst::ClassLikeMember;
use crate::cst::cst::Hint;
use crate::cst::cst::Law;
use crate::cst::cst::LawProof;
use crate::cst::cst::Operator;
use crate::cst::cst::WhenCondition;
use crate::error::ParseError;
use crate::parser::Parser;
use crate::token::Precedence;

/// Whether `operator` takes two values of the class-like called `name`, as `Money` or `self`, which is the one `==` and
/// `<=>` its laws compare: an operator that takes a `Money` and an `int` owes none.
fn takes_two_of(operator: &Operator<'_>, name: &[u8]) -> bool {
    let of_name = |parameter: &crate::cst::cst::FunctionLikeParameter<'_>| match &parameter.hint {
        Some(Hint::Self_(_)) => true,
        Some(Hint::Identifier(identifier)) => identifier.value().rsplit(|&byte| byte == b'\\').next() == Some(name),
        Some(Hint::Generic(generic)) => generic.name.value == name,
        _ => false,
    };
    let parameters = &operator.parameter_list.parameters;

    parameters.len() == 2 && parameters.iter().all(of_name)
}

impl<'arena> Parser<'_, 'arena> {
    /// Whether a PHP# class member starts a law: `law`, a name and `(`. Everywhere else `law` is a name, such as a
    /// return type after a modifier or a call `law(x)`.
    pub(crate) fn is_at_law(&mut self) -> Result<bool, ParseError<'arena>> {
        let starts_with_law =
            self.stream.lookahead(0)?.is_some_and(|token| token.kind == T![Identifier] && token.value == b"law");
        let named = self.stream.lookahead(1)?.is_some_and(|token| token.kind.is_identifier_maybe_reserved());

        Ok(starts_with_law && named && self.stream.peek_kind(2)? == Some(T!["("]))
    }

    /// Parses a PHP# `when` and its condition when one is here, after the parameters of a law, a method or a
    /// constructor. It reads as a `match` arm's does, so an `=>` after it ends it.
    pub(crate) fn parse_optional_when(&mut self) -> Result<Option<WhenCondition<'arena>>, ParseError<'arena>> {
        if !self.stream.lookahead(0)?.is_some_and(|token| token.kind == T![Identifier] && token.value == b"when") {
            return Ok(None);
        }

        let when = self.expect_any_keyword()?;
        let condition = self.parse_expression_with_precedence(Precedence::NullCoalesce)?;

        Ok(Some(WhenCondition { when, expression: self.parse_conditional_in_guard(condition)? }))
    }

    /// Parses a PHP# law, spec section 28: `law`, its name, its parameters, an optional `when` condition, `=>` and its
    /// claim, then `;` or the body that proves it. The `when` condition reads as a `match` arm's does, so the `=>`
    /// after it ends it.
    pub(crate) fn parse_law(&mut self) -> Result<Law<'arena>, ParseError<'arena>> {
        let law = self.expect_any_keyword()?;
        let name = self.parse_local_identifier()?;
        let parameter_list = self.parse_function_like_parameter_list()?;
        let condition = self.parse_optional_when()?;
        let arrow = self.stream.eat_span(T!["=>"])?;
        let claim = self.parse_expression()?;
        let proof = if self.stream.is_at(T!["{"])? {
            LawProof::Body(self.parse_block()?)
        } else {
            LawProof::Checker(self.stream.eat_span(T![";"])?)
        };

        Ok(Law { law, name, parameter_list, condition, arrow, claim, proof })
    }
}

/// The laws a class-like that declares `operator ==` owes, spec section 19, as PHP# text with `{T}` the type: `==` is
/// reflexive, symmetric and transitive, and equal values hash equally.
const EQUALITY_LAWS: [&str; 4] = [
    "law equalityIsReflexive({T} a) => a == a;",
    "law equalityIsSymmetric({T} a, {T} b) => (a == b) == (b == a);",
    "law equalityIsTransitive({T} a, {T} b, {T} c) when a == b && b == c => a == c;",
    "law hashFollowsEquality({T} a, {T} b) when a == b => a.hash() == b.hash();",
];

/// The law a class-like that declares `operator ==` and `operator <=>` owes besides: equal values are in no order.
const ORDERING_LAW: &str = "law orderingFollowsEquality({T} a, {T} b) when a == b => !(a < b) && !(b < a);";

impl<'arena> Parser<'_, 'arena> {
    /// The laws the class-like whose `members` the parser has read owes, spec section 19, read from PHP# text at
    /// positions past the file's source, so each node of a law has a position of its own.
    pub(crate) fn owed_laws(&mut self, members: &[ClassLikeMember<'arena>]) -> Vec<ClassLikeMember<'arena>> {
        let mut owed = Vec::new();
        if !self.dialect.is_sharp() || !matches!(self.state.members_of, "A class" | "A struct") {
            return owed;
        }
        let Some(name) = self.state.members_name else {
            return owed;
        };
        let declares = |wanted: fn(&BinaryOperator<'arena>) -> bool| {
            members.iter().any(|member| {
                matches!(member, ClassLikeMember::Operator(operator)
                    if wanted(&operator.symbol) && takes_two_of(operator, name))
            })
        };
        if !declares(|symbol| matches!(symbol, BinaryOperator::Equal(_))) {
            return owed;
        }

        let arguments = self.state.type_parameters_of.map_or_else(String::new, |names| format!("<{names}>"));
        let r#type = format!("{}{arguments}", String::from_utf8_lossy(name));
        let ordering = declares(|symbol| matches!(symbol, BinaryOperator::Spaceship(_)));
        let hashes = self.state.extends_a_class
            || members.iter().any(|member| {
                matches!(member, ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(b"hash"))
            });
        for law in EQUALITY_LAWS
            .into_iter()
            .filter(|law| hashes || !law.starts_with("law hashFollowsEquality"))
            .chain(ordering.then_some(ORDERING_LAW))
        {
            let text = self.arena.alloc_slice_copy(law.replace("{T}", &r#type).as_bytes());
            let anchor = self.state.owed_end.max(self.source.len() as u32);
            self.state.owed_end = anchor + text.len() as u32 + 1;
            self.state.owed_texts.push((anchor, text));
            let mut parser = self.anchored(text, Position::new(anchor));
            match parser.parse_classlike_member() {
                Ok(member) => owed.push(member),
                Err(error) => self.errors.push(error),
            }
            self.errors.extend(parser.errors.drain(..));
        }

        owed
    }
}

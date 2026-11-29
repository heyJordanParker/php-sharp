use mago_allocator::prelude::*;

use crate::T;
use crate::cst::cst::Extension;
use crate::cst::cst::ExtensionReceiver;
use crate::cst::cst::ExtensionReceiverType;
use crate::cst::cst::FunctionLikeParameterList;
use crate::cst::sequence::Sequence;
use crate::cst::sequence::TokenSeparatedSequence;
use crate::error::ParseError;
use crate::parser::Parser;
use crate::parser::internal::function_like::parameter::ExtensionReceiverPart;

impl<'arena, A> Parser<'_, 'arena, A>
where
    A: Arena,
{
    /// Whether a PHP# class member starts an extension block: `extension` and `(`, a cast the lexer reads from a type
    /// alone in parentheses, as `(string)`, or `<` for its type parameters.
    /// Everywhere else `extension` is a name, such as a return type after a modifier, a member's type before its name,
    /// or a call `extension(x)`. A lowercase name is a value, spec section 24, so `extension<` is never a generic type.
    pub(crate) fn is_at_extension(&mut self) -> Result<bool, ParseError<'arena>> {
        let starts_with_extension =
            self.stream.lookahead(0)?.is_some_and(|token| token.kind == T![Identifier] && token.value == b"extension");

        Ok(starts_with_extension
            && self.stream.peek_kind(1)?.is_some_and(|kind| matches!(kind, T!["(" | "<"]) || kind.is_cast()))
    }

    /// Parses a PHP# extension block, spec section 26: `extension`, its type parameters, its receiver as a parameter
    /// list or a type alone, and the members it adds in braces.
    pub(crate) fn parse_extension(&mut self) -> Result<Extension<'arena>, ParseError<'arena>> {
        let extension = self.expect_any_keyword()?;
        let type_parameters = self.parse_optional_type_parameter_list()?.map(|list| &*self.arena.alloc(list));
        let receiver = self.parse_extension_receiver()?;
        let left_brace = self.stream.eat_span(T!["{"])?;
        let mut members = self.new_vec();
        while let Some(token) = self.stream.lookahead(0)?
            && token.kind != T!["}"]
        {
            let position_before = self.stream.current_position();
            self.state.members_of = "An extension";
            self.state.members_name = None;
            match self.parse_classlike_member() {
                Ok(member) => members.push(member),
                Err(error) => self.errors.push(error),
            }
            if self.stream.current_position() == position_before {
                self.errors.push(self.stream.unexpected(Some(token), &[]));
                self.stream.consume()?;
            }
        }

        Ok(Extension {
            extension,
            type_parameters,
            receiver,
            left_brace,
            members: Sequence::new(members),
            right_brace: self.stream.eat_span(T!["}"])?,
        })
    }

    /// Parses an extension block's receiver: `(Type)` alone, or a parameter list, where a type alone is refused.
    fn parse_extension_receiver(&mut self) -> Result<ExtensionReceiver<'arena>, ParseError<'arena>> {
        if self.stream.lookahead(0)?.is_some_and(|token| token.kind.is_cast()) {
            let (left_parenthesis, hint, right_parenthesis) = self.parse_cast_as_parenthesized_hint()?;

            return Ok(ExtensionReceiver::Type(ExtensionReceiverType { left_parenthesis, hint, right_parenthesis }));
        }
        let result = self.parse_comma_separated_sequence(T!["("], T![")"], Self::parse_extension_receiver_part)?;
        if let [ExtensionReceiverPart::Type(hint)] = result.sequence.nodes {
            return Ok(ExtensionReceiver::Type(ExtensionReceiverType {
                left_parenthesis: result.open,
                hint: hint.clone(),
                right_parenthesis: result.close,
            }));
        }

        let mut parameters = self.new_vec();
        for part in result.sequence.nodes {
            match part {
                ExtensionReceiverPart::Parameter(parameter) => parameters.push((**parameter).clone()),
                ExtensionReceiverPart::Type(_) => {
                    self.errors.push(ParseError::UnexpectedToken(&[], b")", result.close));
                }
            }
        }

        Ok(ExtensionReceiver::Parameters(FunctionLikeParameterList {
            left_parenthesis: result.open,
            parameters: TokenSeparatedSequence::from_slices(
                self.arena.alloc_slice_fill_iter(parameters),
                result.sequence.tokens,
            ),
            right_parenthesis: result.close,
        }))
    }
}

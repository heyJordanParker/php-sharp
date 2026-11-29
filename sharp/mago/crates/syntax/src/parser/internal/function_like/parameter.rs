use crate::T;
use crate::cst::cst::AttributeList;
use crate::cst::cst::DirectVariable;
use crate::cst::cst::FunctionLikeParameter;
use crate::cst::cst::FunctionLikeParameterDefaultValue;
use crate::cst::cst::FunctionLikeParameterList;
use crate::cst::cst::Hint;
use crate::cst::cst::Identifier;
use crate::cst::cst::Modifier;
use crate::cst::sequence::Sequence;
use crate::error::ParseError;
use crate::parser::Parser;
use mago_allocator::prelude::*;
use mago_span::HasSpan;
use mago_span::Span;

/// A parameter's attributes, modifiers and type, as [`Parser::parse_parameter_head`] reads them.
type ParameterHead<'arena> =
    (Sequence<'arena, AttributeList<'arena>>, Sequence<'arena, Modifier<'arena>>, Option<Hint<'arena>>);

/// One part of an extension block's receiver as parsed: a parameter, or a type alone.
pub(crate) enum ExtensionReceiverPart<'arena> {
    Parameter(std::boxed::Box<FunctionLikeParameter<'arena>>),
    Type(Hint<'arena>),
}

impl HasSpan for ExtensionReceiverPart<'_> {
    fn span(&self) -> Span {
        match self {
            Self::Parameter(parameter) => parameter.span(),
            Self::Type(hint) => hint.span(),
        }
    }
}

impl<'arena, A> Parser<'_, 'arena, A>
where
    A: Arena,
{
    pub(crate) fn parse_optional_function_like_parameter_list(
        &mut self,
    ) -> Result<Option<FunctionLikeParameterList<'arena>>, ParseError<'arena>> {
        Ok(match self.stream.peek_kind(0)? {
            Some(T!["("]) => Some(self.parse_function_like_parameter_list()?),
            _ => None,
        })
    }

    pub(crate) fn parse_function_like_parameter_list(
        &mut self,
    ) -> Result<FunctionLikeParameterList<'arena>, ParseError<'arena>> {
        let result = self.parse_comma_separated_sequence(T!["("], T![")"], Self::parse_function_like_parameter)?;

        Ok(FunctionLikeParameterList {
            left_parenthesis: result.open,
            parameters: result.sequence,
            right_parenthesis: result.close,
        })
    }

    /// Parses a PHP# lambda's parameters, which may leave out their types: `(a, b)` or `(Order order)`.
    pub(crate) fn parse_lambda_parameter_list(
        &mut self,
    ) -> Result<FunctionLikeParameterList<'arena>, ParseError<'arena>> {
        let result = self.parse_comma_separated_sequence(T!["("], T![")"], |parser| parser.parse_parameter(false))?;

        Ok(FunctionLikeParameterList {
            left_parenthesis: result.open,
            parameters: result.sequence,
            right_parenthesis: result.close,
        })
    }

    pub(crate) fn parse_function_like_parameter(
        &mut self,
    ) -> Result<FunctionLikeParameter<'arena>, ParseError<'arena>> {
        self.parse_parameter(true)
    }

    /// Parses an extension block's receiver, spec section 26: a type alone before `)`, as in `(Map<TKey, TValue>)`, or
    /// a parameter, as in `(string value)`.
    pub(crate) fn parse_extension_receiver_part(
        &mut self,
    ) -> Result<ExtensionReceiverPart<'arena>, ParseError<'arena>> {
        let (attribute_lists, modifiers, hint) = self.parse_parameter_head()?;
        // A lowercase name alone is a value, spec section 24, so it is a parameter that left out its type.
        let is_value = |hint: &Hint<'_>| matches!(hint, Hint::Identifier(Identifier::Local(name)) if name.value.first().is_some_and(u8::is_ascii_lowercase));
        if attribute_lists.is_empty()
            && modifiers.is_empty()
            && let Some(type_alone) = &hint
            && !matches!(type_alone, Hint::Intersection(_))
            && !is_value(type_alone)
            && self.stream.is_at(T![")"])?
            && let Some(hint) = hint
        {
            return Ok(ExtensionReceiverPart::Type(hint));
        }

        Ok(ExtensionReceiverPart::Parameter(std::boxed::Box::new(self.parse_parameter_rest(
            attribute_lists,
            modifiers,
            hint,
            true,
        )?)))
    }

    /// Parses a parameter. A PHP# method's parameter must have a type, and a lambda's may leave it out.
    fn parse_parameter(&mut self, typed: bool) -> Result<FunctionLikeParameter<'arena>, ParseError<'arena>> {
        let (attribute_lists, modifiers, hint) = self.parse_parameter_head()?;

        self.parse_parameter_rest(attribute_lists, modifiers, hint, typed)
    }

    /// Parses what starts a parameter: its attributes, its modifiers and its type.
    fn parse_parameter_head(&mut self) -> Result<ParameterHead<'arena>, ParseError<'arena>> {
        Ok((self.parse_attribute_list_sequence()?, self.parse_modifier_sequence()?, self.parse_optional_type_hint()?))
    }

    /// Parses the rest of a parameter after its attributes, modifiers and type.
    fn parse_parameter_rest(
        &mut self,
        attribute_lists: Sequence<'arena, AttributeList<'arena>>,
        modifiers: Sequence<'arena, Modifier<'arena>>,
        mut hint: Option<Hint<'arena>>,
        typed: bool,
    ) -> Result<FunctionLikeParameter<'arena>, ParseError<'arena>> {
        // In PHP#, `int &value` reads as the intersection `int & value` until the parameter ends there: it is the type
        // `int` and the parameter `value` by reference, which the checker refuses in PHP#'s words.
        let mut reference = None;
        if let Some(Hint::Intersection(intersection)) = &hint
            && let Hint::Identifier(Identifier::Local(name)) = intersection.right
            && self.dialect.is_sharp()
            && matches!(self.stream.peek_kind(0)?, Some(T![","] | T![")"] | T!["="]))
        {
            reference = Some((intersection.ampersand, DirectVariable { span: name.span, name: name.value }));
            hint = Some(intersection.left.clone());
        }

        // In PHP#, a bare name before `,`, `)` or `=` is a parameter written without its type: it is the name.
        let untyped = match &hint {
            _ if reference.is_some() => None,
            Some(Hint::Identifier(Identifier::Local(name)))
                if self.dialect.is_sharp()
                    && matches!(self.stream.peek_kind(0)?, Some(T![","] | T![")"] | T!["="])) =>
            {
                if typed {
                    self.errors.push(ParseError::UntypedParameterInSharp(name.span));
                }

                Some(DirectVariable { span: name.span, name: name.value })
            }
            _ => None,
        };

        let hint = if untyped.is_some() { None } else { hint };
        let ampersand = match reference {
            Some((ampersand, _)) => Some(ampersand),
            None if self.stream.is_at(T!["&"])? => Some(self.stream.eat_span(T!["&"])?),
            None => None,
        };
        let ellipsis = if self.stream.is_at(T!["..."])? { Some(self.stream.eat_span(T!["..."])?) } else { None };
        // A keyword PHP# reserves reads as the name too, so the checker refuses it with a message that names it.
        let variable = match untyped.or(reference.map(|(_, variable)| variable)) {
            Some(variable) => variable,
            None if self.dialect.is_sharp()
                && self.stream.peek_kind(0)?.is_some_and(|kind| kind.is_identifier_maybe_reserved()) =>
            {
                let name = self.parse_local_identifier()?;

                DirectVariable { span: name.span, name: name.value }
            }
            None => self.parse_direct_variable()?,
        };
        // PHP writes a promoted property's default before its hooks, and PHP# writes it last, after the accessors
        // and the behaviors, as a property in the class body does, spec section 9.
        let (default_value, hooks, behaviors) = if self.dialect.is_sharp() {
            let mut hooks = self.parse_optional_property_hook_list()?;
            let behaviors = if hooks.is_some() { self.parse_optional_parameter_behavior_list()? } else { None };
            let default_value = self.parse_optional_function_like_parameter_default_value()?;
            // PHP's order, the default before the accessors, is one error, and the accessors parse on.
            if hooks.is_none()
                && let Some(default_value) = &default_value
                && self.stream.is_at(T!["{"])?
            {
                self.errors.push(ParseError::DefaultBeforeAccessorsInSharp(default_value.span()));
                hooks = self.parse_optional_property_hook_list()?;
            }

            (default_value, hooks, behaviors)
        } else {
            let default_value = self.parse_optional_function_like_parameter_default_value()?;

            (default_value, self.parse_optional_property_hook_list()?, None)
        };
        let parameter = FunctionLikeParameter {
            attribute_lists,
            modifiers,
            hint,
            ampersand,
            ellipsis,
            variable,
            default_value,
            hooks,
            behaviors,
        };

        // A computed property's body, as in `public string slug => "x"`, is skipped whole, so the class parses on.
        if self.dialect.is_sharp() && self.stream.is_at(T!["=>"])? {
            let arrow = self.stream.eat_span(T!["=>"])?;
            self.parse_expression()?;
            self.errors.push(ParseError::ComputedParameterInSharp(arrow));
        }

        Ok(parameter)
    }

    fn parse_optional_function_like_parameter_default_value(
        &mut self,
    ) -> Result<Option<FunctionLikeParameterDefaultValue<'arena>>, ParseError<'arena>> {
        Ok(if self.stream.is_at(T!["="])? {
            let equals = self.stream.eat_span(T!["="])?;
            Some(FunctionLikeParameterDefaultValue { equals, value: self.parse_expression()? })
        } else {
            None
        })
    }
}

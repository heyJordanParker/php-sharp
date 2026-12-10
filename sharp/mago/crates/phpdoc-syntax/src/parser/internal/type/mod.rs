use crate::cst::r#type::CallableTypeKind;
use crate::cst::r#type::PropertiesOfFilter;
use crate::cst::r#type::ReferenceKind;
use crate::cst::r#type::Type;
use crate::cst::variable::Variable;
use crate::error::ParseError;
use crate::parser::PHPDocParser;
use crate::parser::internal::r#type::keyword::TypeKeyword;
use crate::parser::internal::r#type::keyword::lookup_keyword;
use crate::token::Token;
use crate::token::TokenKind;

pub(crate) mod alias_reference;
pub(crate) mod array;
pub(crate) mod callable;
pub(crate) mod class_like_string;
pub(crate) mod composite;
pub(crate) mod conditional;
pub(crate) mod generics;
pub(crate) mod index_access;
pub(crate) mod int_mask;
pub(crate) mod int_range;
pub(crate) mod iterable;
pub(crate) mod key_of;
pub(crate) mod keyword;
pub(crate) mod literal;
pub(crate) mod new;
pub(crate) mod object;
pub(crate) mod properties_of;
pub(crate) mod reference;
pub(crate) mod shape;
pub(crate) mod slice;
pub(crate) mod template_type;
pub(crate) mod unary;
pub(crate) mod value_of;
pub(crate) mod wildcard;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TypePrecedence {
    Lowest,
    Conditional,
    Union,
    Intersection,
    Postfix,
    Callable,
}

#[inline]
pub(super) fn is_keyword(token: &Token<'_>, keyword: TypeKeyword) -> bool {
    token.kind == TokenKind::Identifier && lookup_keyword(token.value) == Some(keyword)
}

impl<'arena> PHPDocParser<'arena> {
    #[inline]
    pub(crate) fn parse_type(&mut self) -> Result<Type<'arena>, ParseError> {
        self.parse_type_with_precedence(TypePrecedence::Lowest)
    }

    #[inline]
    pub(crate) fn parse_type_without_conditional(&mut self) -> Result<Type<'arena>, ParseError> {
        self.parse_type_with_precedence(TypePrecedence::Union)
    }

    #[inline]
    pub(crate) fn is_at_member_identifier_at(&mut self, offset: usize) -> bool {
        self.stream.lookahead(offset).is_some_and(|token| token.kind == TokenKind::Identifier)
    }

    #[inline]
    pub(crate) fn is_at_member_identifier(&mut self) -> bool {
        self.is_at_member_identifier_at(0)
    }

    #[inline]
    pub(crate) fn eat_member_identifier(&mut self) -> Result<Token<'arena>, ParseError> {
        self.stream.eat(TokenKind::Identifier)
    }

    pub(crate) fn parse_primary_type(&mut self) -> Result<Type<'arena>, ParseError> {
        let next = self.stream.peek()?;
        let file_id = self.file_id();

        let inner = match next.kind {
            TokenKind::Variable => Type::Variable(Variable::from_token(self.stream.consume()?, file_id)),
            TokenKind::ThisVariable => Type::ThisVariable(Variable::from_token(self.stream.consume()?, file_id)),
            TokenKind::Question => self.parse_nullable_type()?,
            TokenKind::LeftParenthesis => self.parse_parenthesized_type()?,
            TokenKind::Asterisk => self.parse_wildcard_type()?,
            TokenKind::Minus => self.parse_negated_type()?,
            TokenKind::Plus => self.parse_posited_type()?,
            TokenKind::Bang => self.parse_alias_reference_type()?,
            TokenKind::LiteralInteger
            | TokenKind::LiteralFloat
            | TokenKind::SingleQuotedString
            | TokenKind::DoubleQuotedString => self.parse_literal_type()?,
            TokenKind::PartialString => return Err(ParseError::UnclosedLiteralString(next.span_for(file_id))),
            TokenKind::Identifier => match lookup_keyword(next.value) {
                Some(keyword) => self.parse_keyword_type(keyword)?,
                None => self.parse_reference_type()?,
            },
            _ => return Err(ParseError::UnexpectedToken(next.span_for(file_id))),
        };

        Ok(inner)
    }

    fn parse_keyword_type(&mut self, keyword: TypeKeyword) -> Result<Type<'arena>, ParseError> {
        let ty = match keyword {
            TypeKeyword::Int | TypeKeyword::Integer => {
                let keyword = self.parse_keyword()?;
                if self.stream.is_at(TokenKind::LeftAngleBracket) {
                    self.parse_int_range_type(keyword)?
                } else {
                    Type::Int(keyword)
                }
            }
            TypeKeyword::Array
            | TypeKeyword::NonEmptyArray
            | TypeKeyword::AssociativeArray
            | TypeKeyword::List
            | TypeKeyword::NonEmptyList => self.parse_array_like_type()?,
            TypeKeyword::Object => self.parse_object_type()?,
            TypeKeyword::Iterable => self.parse_iterable_type()?,
            TypeKeyword::KeyOf => self.parse_key_of_type()?,
            TypeKeyword::ValueOf => self.parse_value_of_type()?,
            TypeKeyword::IntMaskOf => self.parse_int_mask_of_type()?,
            TypeKeyword::IntMask => self.parse_int_mask_type()?,
            TypeKeyword::New => self.parse_new_type()?,
            TypeKeyword::TemplateType => self.parse_template_type()?,
            TypeKeyword::PropertiesOf => self.parse_properties_of_type(PropertiesOfFilter::All)?,
            TypeKeyword::PublicPropertiesOf => self.parse_properties_of_type(PropertiesOfFilter::Public)?,
            TypeKeyword::PrivatePropertiesOf => self.parse_properties_of_type(PropertiesOfFilter::Private)?,
            TypeKeyword::ProtectedPropertiesOf => self.parse_properties_of_type(PropertiesOfFilter::Protected)?,
            TypeKeyword::ClassString => self.parse_class_string_type()?,
            TypeKeyword::ClassLikeString => self.parse_class_like_string_type()?,
            TypeKeyword::InterfaceString => self.parse_interface_string_type()?,
            TypeKeyword::EnumString => self.parse_enum_string_type()?,
            TypeKeyword::TraitString => self.parse_trait_string_type()?,
            TypeKeyword::Callable => self.parse_callable_type(CallableTypeKind::Callable)?,
            TypeKeyword::PureCallable => self.parse_callable_type(CallableTypeKind::PureCallable)?,
            TypeKeyword::PureClosure => self.parse_callable_type(CallableTypeKind::PureClosure)?,
            TypeKeyword::Mixed => Type::Mixed(self.parse_keyword()?),
            TypeKeyword::NonEmptyMixed => Type::NonEmptyMixed(self.parse_keyword()?),
            TypeKeyword::Null => Type::Null(self.parse_keyword()?),
            TypeKeyword::Void => Type::Void(self.parse_keyword()?),
            TypeKeyword::Never
            | TypeKeyword::NoReturn
            | TypeKeyword::NeverReturn
            | TypeKeyword::NeverReturns
            | TypeKeyword::Nothing => Type::Never(self.parse_keyword()?),
            TypeKeyword::Resource => Type::Resource(self.parse_keyword()?),
            TypeKeyword::OpenResource => Type::OpenResource(self.parse_keyword()?),
            TypeKeyword::ClosedResource => Type::ClosedResource(self.parse_keyword()?),
            TypeKeyword::True => Type::True(self.parse_keyword()?),
            TypeKeyword::False => Type::False(self.parse_keyword()?),
            TypeKeyword::Bool | TypeKeyword::Boolean => Type::Bool(self.parse_keyword()?),
            TypeKeyword::Float | TypeKeyword::Real | TypeKeyword::Double => Type::Float(self.parse_keyword()?),
            TypeKeyword::String => Type::String(self.parse_keyword()?),
            TypeKeyword::Scalar => Type::Scalar(self.parse_keyword()?),
            TypeKeyword::Numeric => Type::Numeric(self.parse_keyword()?),
            TypeKeyword::ArrayKey => Type::ArrayKey(self.parse_keyword()?),
            TypeKeyword::StringableObject => Type::StringableObject(self.parse_keyword()?),
            TypeKeyword::CallableString => Type::CallableString(self.parse_keyword()?),
            TypeKeyword::LowercaseCallableString => Type::LowercaseCallableString(self.parse_keyword()?),
            TypeKeyword::UppercaseCallableString => Type::UppercaseCallableString(self.parse_keyword()?),
            TypeKeyword::NumericString => Type::NumericString(self.parse_keyword()?),
            TypeKeyword::NonEmptyString => Type::NonEmptyString(self.parse_keyword()?),
            TypeKeyword::NonEmptyLowercaseString => Type::NonEmptyLowercaseString(self.parse_keyword()?),
            TypeKeyword::LowercaseString => Type::LowercaseString(self.parse_keyword()?),
            TypeKeyword::NonEmptyUppercaseString => Type::NonEmptyUppercaseString(self.parse_keyword()?),
            TypeKeyword::UppercaseString => Type::UppercaseString(self.parse_keyword()?),
            TypeKeyword::TruthyString => Type::TruthyString(self.parse_keyword()?),
            TypeKeyword::NonFalsyString => Type::NonFalsyString(self.parse_keyword()?),
            TypeKeyword::PositiveInt => Type::PositiveInt(self.parse_keyword()?),
            TypeKeyword::NegativeInt => Type::NegativeInt(self.parse_keyword()?),
            TypeKeyword::NonPositiveInt => Type::NonPositiveInt(self.parse_keyword()?),
            TypeKeyword::NonNegativeInt => Type::NonNegativeInt(self.parse_keyword()?),
            TypeKeyword::NonZeroInt => Type::NonZeroInt(self.parse_keyword()?),
            TypeKeyword::UnspecifiedLiteralInt => Type::UnspecifiedLiteralInt(self.parse_keyword()?),
            TypeKeyword::UnspecifiedLiteralString => Type::UnspecifiedLiteralString(self.parse_keyword()?),
            TypeKeyword::UnspecifiedLiteralFloat => Type::UnspecifiedLiteralFloat(self.parse_keyword()?),
            TypeKeyword::Empty => Type::Empty(self.parse_keyword()?),
            TypeKeyword::EmptyScalar => Type::EmptyScalar(self.parse_keyword()?),
            TypeKeyword::NonEmptyUnspecifiedLiteralString => {
                Type::NonEmptyUnspecifiedLiteralString(self.parse_keyword()?)
            }
            TypeKeyword::Self_ => {
                let keyword = self.parse_keyword()?;

                self.parse_named_reference(ReferenceKind::Self_(keyword))?
            }
            TypeKeyword::Static => {
                let keyword = self.parse_keyword()?;

                self.parse_named_reference(ReferenceKind::Static(keyword))?
            }
            TypeKeyword::Parent => {
                let keyword = self.parse_keyword()?;

                self.parse_named_reference(ReferenceKind::Parent(keyword))?
            }
            TypeKeyword::As | TypeKeyword::Is | TypeKeyword::Not | TypeKeyword::Min | TypeKeyword::Max => {
                self.parse_reference_type()?
            }
        };

        Ok(ty)
    }
}

use mago_span::HasSpan;
use mago_span::Span;

use crate::cst::cst::class_like::member::ClassLikeMember;
use crate::cst::cst::function_like::parameter::FunctionLikeParameter;
use crate::cst::cst::function_like::parameter::FunctionLikeParameterList;
use crate::cst::cst::keyword::Keyword;
use crate::cst::cst::type_hint::Hint;
use crate::cst::cst::type_hint::TypeParameterList;
use crate::cst::sequence::Sequence;

/// Represents a PHP# extension block, spec section 26.
///
/// It holds the members a static class adds to the type of its receiver. A receiver written as one parameter gives the
/// block instance members, which run as static methods of the class with the receiver as their first parameter. A
/// receiver written as a type alone gives it only static members, called on the type. The block's type parameters, as
/// in C# 14, come before each member's own, and a call infers them from its receiver or its receiver type.
///
/// Example:
///
/// ```csharp
/// extension(string value)
/// {
///     public string slug() => Str.slug(value);
///     public bool isBlank => value.trim() == "";
/// }
///
/// extension<T>(List<T> items)
/// {
///     public bool isEmpty => items.count() == 0;
/// }
///
/// extension(string)
/// {
///     public static string blank() => "";
/// }
/// ```
#[derive(Debug, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Extension<'arena> {
    pub extension: Keyword<'arena>,
    /// The block's type parameters, as in `extension<T>(List<T> items)`. They live in the arena, as a method's do.
    pub type_parameters: Option<&'arena TypeParameterList<'arena>>,
    pub receiver: ExtensionReceiver<'arena>,
    pub left_brace: Span,
    pub members: Sequence<'arena, ClassLikeMember<'arena>>,
    pub right_brace: Span,
}

/// The parenthesized receiver of an extension block: a parameter list, as in `(string value)`, or a type alone, as in
/// `(Map<TKey, TValue>)`.
#[derive(Debug, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(tag = "type", content = "value"))]
pub enum ExtensionReceiver<'arena> {
    Parameters(FunctionLikeParameterList<'arena>),
    Type(ExtensionReceiverType<'arena>),
}

#[derive(Debug, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ExtensionReceiverType<'arena> {
    pub left_parenthesis: Span,
    pub hint: Hint<'arena>,
    pub right_parenthesis: Span,
}

impl<'arena> Extension<'arena> {
    /// The receiver parameter of a block written with one, as `value` in `extension(string value)`.
    #[must_use]
    pub fn receiver_parameter(&self) -> Option<&FunctionLikeParameter<'arena>> {
        match &self.receiver {
            ExtensionReceiver::Parameters(list) => match list.parameters.as_slice() {
                [receiver] => Some(receiver),
                _ => None,
            },
            ExtensionReceiver::Type(_) => None,
        }
    }

    /// The type of the block's receiver, written alone or as the receiver parameter's type.
    #[must_use]
    pub fn receiver_hint(&self) -> Option<&Hint<'arena>> {
        match &self.receiver {
            ExtensionReceiver::Parameters(_) => self.receiver_parameter().and_then(|receiver| receiver.hint.as_ref()),
            ExtensionReceiver::Type(receiver) => Some(&receiver.hint),
        }
    }
}

impl HasSpan for Extension<'_> {
    fn span(&self) -> Span {
        Span::between(self.extension.span(), self.right_brace)
    }
}

impl HasSpan for ExtensionReceiver<'_> {
    fn span(&self) -> Span {
        match self {
            ExtensionReceiver::Parameters(list) => list.span(),
            ExtensionReceiver::Type(receiver) => Span::between(receiver.left_parenthesis, receiver.right_parenthesis),
        }
    }
}

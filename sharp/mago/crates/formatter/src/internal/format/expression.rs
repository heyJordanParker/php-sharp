use mago_allocator::Arena;
use mago_allocator::LocalArena;
use mago_allocator::vec_in;
use std::collections::VecDeque;

use mago_allocator::vec::Vec;

use mago_php_version::feature::Feature;
use mago_span::HasPosition;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::AnonymousClass;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Array;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::ArrayAppend;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::Assignment;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BracedExpressionStringPart;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMemberExpressionSelector;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Clone;
use mago_syntax::cst::CompositeString;
use mago_syntax::cst::Conditional;
use mago_syntax::cst::ConstantAccess;
use mago_syntax::cst::Construct;
use mago_syntax::cst::DieConstruct;
use mago_syntax::cst::DirectVariable;
use mago_syntax::cst::DocumentIndentation;
use mago_syntax::cst::DocumentKind;
use mago_syntax::cst::DocumentString;
use mago_syntax::cst::EmptyConstruct;
use mago_syntax::cst::EvalConstruct;
use mago_syntax::cst::ExitConstruct;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionPartialApplication;
use mago_syntax::cst::IncludeConstruct;
use mago_syntax::cst::IncludeOnceConstruct;
use mago_syntax::cst::IndirectVariable;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::InterpolatedString;
use mago_syntax::cst::IssetConstruct;
use mago_syntax::cst::KeyValueArrayElement;
use mago_syntax::cst::LegacyArray;
use mago_syntax::cst::List;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LiteralFloat;
use mago_syntax::cst::LiteralInteger;
use mago_syntax::cst::LiteralString;
use mago_syntax::cst::LiteralStringPart;
use mago_syntax::cst::MagicConstant;
use mago_syntax::cst::Match;
use mago_syntax::cst::MatchArm;
use mago_syntax::cst::MatchDefaultArm;
use mago_syntax::cst::MatchExpressionArm;
use mago_syntax::cst::MethodPartialApplication;
use mago_syntax::cst::MissingArrayElement;
use mago_syntax::cst::NamedArgument;
use mago_syntax::cst::NamedPlaceholderArgument;
use mago_syntax::cst::NestedVariable;
use mago_syntax::cst::Node;
use mago_syntax::cst::NullSafePropertyAccess;
use mago_syntax::cst::PartialApplication;
use mago_syntax::cst::PartialArgument;
use mago_syntax::cst::PartialArgumentList;
use mago_syntax::cst::Pipe;
use mago_syntax::cst::PlaceholderArgument;
use mago_syntax::cst::PositionalArgument;
use mago_syntax::cst::PrintConstruct;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::RequireConstruct;
use mago_syntax::cst::RequireOnceConstruct;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::ShellExecuteString;
use mago_syntax::cst::StaticMethodPartialApplication;
use mago_syntax::cst::StaticPropertyAccess;
use mago_syntax::cst::StringPart;
use mago_syntax::cst::Throw;
use mago_syntax::cst::UnaryPostfix;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::ValueArrayElement;
use mago_syntax::cst::Variable;
use mago_syntax::cst::VariadicArrayElement;
use mago_syntax::cst::VariadicPlaceholderArgument;
use mago_syntax::cst::Yield;
use mago_syntax::cst::YieldFrom;
use mago_syntax::cst::YieldPair;
use mago_syntax::cst::YieldSpread;
use mago_syntax::cst::YieldValue;

use crate::document::Align;
use crate::document::BreakMode;
use mago_syntax::cst::As;
use mago_syntax::cst::BinaryPattern;
use mago_syntax::cst::ComparisonPattern;
use mago_syntax::cst::ConstructorName;
use mago_syntax::cst::FieldsPattern;
use mago_syntax::cst::GenericClass;
use mago_syntax::cst::Is;
use mago_syntax::cst::Leave;
use mago_syntax::cst::ListPattern;
use mago_syntax::cst::ListPatternElement;
use mago_syntax::cst::NameOf;
use mago_syntax::cst::NameOfMember;
use mago_syntax::cst::NamedValue;
use mago_syntax::cst::NotPattern;
use mago_syntax::cst::ObjectInitializer;
use mago_syntax::cst::Parenthesized;
use mago_syntax::cst::ParenthesizedPattern;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::Propagate;
use mago_syntax::cst::PropertiesPattern;
use mago_syntax::cst::PropertyPattern;
use mago_syntax::cst::RestPattern;
use mago_syntax::cst::SuperOf;
use mago_syntax::cst::TypeOf;
use mago_syntax::cst::TypePattern;
use mago_syntax::cst::With;

use crate::document::Document;
use crate::document::Line;
use crate::document::group::GroupIdentifier;
use crate::internal::FormatterState;
use crate::internal::comment::CommentFlags;
use crate::internal::format::Format;
use crate::internal::format::Group;
use crate::internal::format::IfBreak;
use crate::internal::format::IndentIfBreak;
use crate::internal::format::Separator;
use crate::internal::format::alignment::AlignmentRun;
use crate::internal::format::alignment::AlignmentWidths;
use crate::internal::format::alignment::detect_alignment_runs;
use crate::internal::format::alignment::get_alignment;
use crate::internal::format::alignment::has_comment_between;
use crate::internal::format::array::ArrayLike;
use crate::internal::format::array::print_array_like;
use crate::internal::format::assignment::AssignmentLikeNode;
use crate::internal::format::assignment::print_assignment_with_alignment;
use crate::internal::format::binaryish;
use crate::internal::format::binaryish::BinaryishOperator;
use crate::internal::format::call_arguments::print_partial_argument_list;
use crate::internal::format::call_node::CallLikeNode;
use crate::internal::format::call_node::print_call_like_node;
use crate::internal::format::class_like::print_class_like_body;
use crate::internal::format::format_token;
use crate::internal::format::format_token_with_only_leading_comments;
use crate::internal::format::member_access::collect_member_access_chain;
use crate::internal::format::member_access::print_member_access_chain;
use crate::internal::format::misc;
use crate::internal::format::misc::print_attribute_list_sequence;
use crate::internal::format::misc::print_condition;
use crate::internal::format::misc::print_modifiers;
use crate::internal::format::print_lowercase_keyword;
use crate::internal::format::return_value::format_return_value;
use crate::internal::format::string::print_string;
use crate::internal::format::string::print_uppercase_keyword;
use crate::internal::utils;
use crate::internal::utils::could_expand_value;
use crate::internal::utils::get_expression_width;
use crate::internal::utils::unwrap_parenthesized;
use crate::settings::BraceStyle;
use crate::wrap;

impl<'arena> Format<'arena> for Expression<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        if let Expression::Parenthesized(parenthesized) = self {
            if f.sharp {
                return parenthesized.format(f);
            }

            return parenthesized.expression.format(f);
        }

        wrap!(f, self, Expression, {
            match self {
                Expression::Binary(op) => op.format(f),
                Expression::UnaryPrefix(op) => op.format(f),
                Expression::UnaryPostfix(op) => op.format(f),
                Expression::Literal(literal) => literal.format(f),
                Expression::CompositeString(c) => c.format(f),
                Expression::Assignment(op) => op.format(f),
                Expression::Conditional(op) => op.format(f),
                Expression::Array(array) => array.format(f),
                Expression::LegacyArray(legacy_array) => legacy_array.format(f),
                Expression::List(list) => list.format(f),
                Expression::ArrayAccess(a) => a.format(f),
                Expression::ArrayAppend(a) => a.format(f),
                Expression::AnonymousClass(c) => c.format(f),
                Expression::Closure(c) => c.format(f),
                Expression::ArrowFunction(a) => a.format(f),
                Expression::Variable(v) => v.format(f),
                Expression::Identifier(i) => i.format(f),
                Expression::Match(m) => m.format(f),
                Expression::Yield(y) => y.format(f),
                Expression::Construct(construct) => construct.format(f),
                Expression::Throw(t) => t.format(f),
                Expression::Clone(c) => c.format(f),
                Expression::Call(c) => {
                    if let Some(access_chain) = collect_member_access_chain(f.arena, self, f.sharp) {
                        if access_chain.is_eligible_for_chaining(f) {
                            print_member_access_chain(&access_chain, f)
                        } else {
                            c.format(f)
                        }
                    } else {
                        c.format(f)
                    }
                }
                Expression::Access(a) => {
                    if let Some(access_chain) = collect_member_access_chain(f.arena, self, f.sharp) {
                        if access_chain.is_eligible_for_chaining(f) {
                            print_member_access_chain(&access_chain, f)
                        } else {
                            a.format(f)
                        }
                    } else {
                        a.format(f)
                    }
                }
                Expression::ConstantAccess(a) => a.format(f),
                Expression::PartialApplication(p) => p.format(f),
                Expression::Parent(k) => k.format(f),
                Expression::Static(k) => k.format(f),
                Expression::Self_(k) => k.format(f),
                Expression::Instantiation(i) => i.format(f),
                Expression::MagicConstant(c) => c.format(f),
                Expression::Pipe(p) => p.format(f),
                Expression::Error(_) => Document::empty(),
                Expression::Is(e) => e.format(f),
                Expression::As(e) => e.format(f),
                Expression::PatternMatch(e) => e.format(f),
                Expression::Leave(e) => e.format(f),
                Expression::Propagate(e) => e.format(f),
                Expression::TypeOf(e) => e.format(f),
                Expression::NameOf(e) => e.format(f),
                Expression::With(e) => e.format(f),
                Expression::GenericClass(e) => e.format(f),
                Expression::SuperOf(e) => e.format(f),
                #[allow(clippy::unreachable)]
                Expression::Parenthesized(_) => unreachable!("Parenthesized expressions are handled separately"),
                #[allow(clippy::unreachable)]
                _ => unreachable!("An expression variant was not handled in formatter: {self:?}"),
            }
        })
    }
}

impl<'arena> Format<'arena> for Binary<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Binary, {
            binaryish::print_binaryish_expression(f, self.lhs, BinaryishOperator::Binary(&self.operator), self.rhs)
        })
    }
}

impl<'arena> Format<'arena> for Pipe<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Pipe, {
            let has_trailing_comments = f.has_comment(self.span(), CommentFlags::TRAILING);
            let mut should_break = has_trailing_comments
                || (f.settings.preserve_breaking_pipe_expression
                    && misc::has_new_line_in_range(
                        f.source_text,
                        self.input.end_offset(),
                        self.callable.start_offset(),
                    ));

            let mut callables: Vec<'arena, &'arena Expression<'arena>, LocalArena> = vec_in![f.arena];
            let mut input: &'arena Expression<'arena> = self.input;

            callables.push(self.callable);
            while let Expression::Pipe(inner_pipe) = unwrap_parenthesized(input) {
                should_break |= f.settings.preserve_breaking_pipe_expression
                    && misc::has_new_line_in_range(
                        f.source_text,
                        inner_pipe.input.end_offset(),
                        inner_pipe.callable.start_offset(),
                    );

                callables.push(inner_pipe.callable);
                input = inner_pipe.input;
            }

            // Always break if we have more than 3 callables
            should_break |= callables.len() > 3;

            callables.reverse();
            let formatted_input = input.format(f);
            let mut contents = vec_in![f.arena; ];
            let mut callable_queue: VecDeque<&'arena Expression<'arena>> = callables.into_iter().collect();
            while let Some(callable) = callable_queue.pop_front() {
                contents.push(Document::Line(Line::default()));
                contents.push(Document::String(b"|> "));

                let callable_has_trailing_comments = f.has_comment(callable.span(), CommentFlags::TRAILING);
                contents.push(callable.format(f));
                if callable_has_trailing_comments {
                    should_break = true;
                }
            }

            Document::Group(
                Group::new(vec_in![f.arena; formatted_input, Document::Indent(contents)])
                    .with_break_mode(if should_break { BreakMode::Force } else { BreakMode::Auto }),
            )
        })
    }
}

impl<'arena> Format<'arena> for UnaryPrefix<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UnaryPrefix, {
            // Prevent block comments between operator and operand running straight into the operand.
            let separator = if f.has_comment(self.operand.span(), CommentFlags::LEADING | CommentFlags::BLOCK) {
                Document::soft_space()
            } else {
                Document::empty()
            };

            let operator = self.operator.format(f);
            let operand_trailing_comments = if let Expression::Parenthesized(p) = self.operand {
                f.print_trailing_comments_between_nodes(p.left_parenthesis, p.expression.span())
            } else {
                None
            };

            match operand_trailing_comments {
                Some(operand_trailing_comments) => Document::Group(Group::new(
                    vec_in![f.arena; operator, operand_trailing_comments, separator, self.operand.format(f)],
                )),
                None => Document::Group(Group::new(vec_in![f.arena; operator, separator, self.operand.format(f)])),
            }
        })
    }
}

impl<'arena> Format<'arena> for UnaryPrefixOperator<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UnaryPrefixOperator, {
            let space_after = match self {
                UnaryPrefixOperator::Await(_) => true,
                UnaryPrefixOperator::ErrorControl(_) => f.settings.space_after_error_control_unary_prefix_operator,
                UnaryPrefixOperator::Reference(_) => f.settings.space_after_reference_unary_prefix_operator,
                UnaryPrefixOperator::BitwiseNot(_) => f.settings.space_after_bitwise_not_unary_prefix_operator,
                UnaryPrefixOperator::Not(_) => f.settings.space_after_logical_not_unary_prefix_operator,
                UnaryPrefixOperator::PreIncrement(_) => f.settings.space_after_increment_unary_prefix_operator,
                UnaryPrefixOperator::PreDecrement(_) => f.settings.space_after_decrement_unary_prefix_operator,
                UnaryPrefixOperator::Plus(_) | UnaryPrefixOperator::Negation(_) => {
                    f.settings.space_after_additive_unary_prefix_operator
                }
                UnaryPrefixOperator::ArrayCast(_, _)
                | UnaryPrefixOperator::BoolCast(_, _)
                | UnaryPrefixOperator::BooleanCast(_, _)
                | UnaryPrefixOperator::DoubleCast(_, _)
                | UnaryPrefixOperator::RealCast(_, _)
                | UnaryPrefixOperator::FloatCast(_, _)
                | UnaryPrefixOperator::IntCast(_, _)
                | UnaryPrefixOperator::IntegerCast(_, _)
                | UnaryPrefixOperator::ObjectCast(_, _)
                | UnaryPrefixOperator::UnsetCast(_, _)
                | UnaryPrefixOperator::StringCast(_, _)
                | UnaryPrefixOperator::BinaryCast(_, _)
                | UnaryPrefixOperator::VoidCast(_, _) => f.settings.space_after_cast_unary_prefix_operators,
            };

            let operator = Document::String(print_lowercase_keyword(f, self.as_bytes()));

            if space_after { Document::Array(vec_in![f.arena; operator, Document::space()]) } else { operator }
        })
    }
}

impl<'arena> Format<'arena> for UnaryPostfix<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UnaryPostfix, {
            Document::Group(Group::new(vec_in![f.arena; self.operand.format(f), self.operator.format(f)]))
        })
    }
}

impl<'arena> Format<'arena> for UnaryPostfixOperator {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UnaryPostfixOperator, { Document::String(self.as_str().as_bytes()) })
    }
}

impl<'arena> Format<'arena> for Literal<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Literal, {
            match self {
                Literal::String(literal) => literal.format(f),
                Literal::Integer(literal) => literal.format(f),
                Literal::Float(literal) => literal.format(f),
                Literal::True(keyword) | Literal::False(keyword) | Literal::Null(keyword) => {
                    if f.settings.uppercase_literal_keyword {
                        wrap!(f, keyword, Keyword, { Document::String(print_uppercase_keyword(f, keyword.value)) })
                    } else {
                        wrap!(f, keyword, Keyword, { Document::String(print_lowercase_keyword(f, keyword.value)) })
                    }
                }
            }
        })
    }
}

impl<'arena> Format<'arena> for LiteralString<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LiteralString, { Document::String(print_string(f, self.kind, self.raw)) })
    }
}

impl<'arena> Format<'arena> for LiteralInteger<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LiteralInteger, { Document::String(self.raw) })
    }
}

impl<'arena> Format<'arena> for LiteralFloat<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LiteralFloat, { Document::String(self.raw) })
    }
}

impl<'arena> Format<'arena> for Variable<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Variable, {
            match self {
                Variable::Direct(var) => var.format(f),
                Variable::Indirect(var) => var.format(f),
                Variable::Nested(var) => var.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for IndirectVariable<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, IndirectVariable, {
            if indirect_variable_needs_spacing(self.expression) {
                Document::Group(Group::new(
                    vec_in![f.arena; Document::String(b"${ "), self.expression.format(f), Document::String(b" }")],
                ))
            } else {
                Document::Group(Group::new(
                    vec_in![f.arena; Document::String(b"${"), self.expression.format(f), Document::String(b"}")],
                ))
            }
        })
    }
}

fn indirect_variable_needs_spacing(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::ConstantAccess(_) => true,
        Expression::ArrayAccess(access) => indirect_variable_needs_spacing(access.array),
        _ => false,
    }
}

impl<'arena> Format<'arena> for DirectVariable<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, DirectVariable, { Document::String(f.token(self.span, self.name)) })
    }
}

impl<'arena> Format<'arena> for NestedVariable<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NestedVariable, {
            Document::Group(Group::new(vec_in![f.arena; Document::String(b"$"), self.variable.format(f)]))
        })
    }
}

impl<'arena> Format<'arena> for Array<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Array, {
            if f.sharp && self.elements.is_empty() && !f.has_inner_comment(self.span()) {
                Document::String(f.get_source_slice(self.span().start.offset, self.span().end.offset))
            } else {
                print_array_like(f, ArrayLike::Array(self))
            }
        })
    }
}

impl<'arena> Format<'arena> for LegacyArray<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LegacyArray, { print_array_like(f, ArrayLike::LegacyArray(self)) })
    }
}

impl<'arena> Format<'arena> for List<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, List, { print_array_like(f, ArrayLike::List(self)) })
    }
}

impl<'arena> Format<'arena> for ArrayElement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ArrayElement, {
            match self {
                ArrayElement::KeyValue(e) => e.format(f),
                ArrayElement::Value(e) => e.format(f),
                ArrayElement::Variadic(e) => e.format(f),
                ArrayElement::Missing(e) => e.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for KeyValueArrayElement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, KeyValueArrayElement, {
            if f.sharp {
                return Document::Group(Group::new(vec_in![f.arena;
                    self.key.format(f),
                    format_token(f, self.double_arrow, f.token(self.double_arrow, b":")),
                    Document::space(),
                    self.value.format(f),
                ]));
            }

            let lhs = self.key.format(f);
            let operator = Document::String(f.token(self.double_arrow, b"=>"));

            Document::Group(Group::new(vec_in![f.arena; print_assignment_with_alignment(
                f,
                AssignmentLikeNode::KeyValueArrayElement(self),
                lhs,
                operator,
                self.value,
                f.alignment_context(),
            )]))
        })
    }
}

impl<'arena> Format<'arena> for ValueArrayElement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ValueArrayElement, { self.value.format(f) })
    }
}

impl<'arena> Format<'arena> for VariadicArrayElement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, VariadicArrayElement, {
            Document::Array(vec_in![f.arena; Document::String(b"..."), self.value.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for MissingArrayElement {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MissingArrayElement, { Document::empty() })
    }
}

impl<'arena> Format<'arena> for Construct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Construct, {
            match self {
                Construct::Isset(c) => c.format(f),
                Construct::Empty(c) => c.format(f),
                Construct::Eval(c) => c.format(f),
                Construct::Include(c) => c.format(f),
                Construct::IncludeOnce(c) => c.format(f),
                Construct::Require(c) => c.format(f),
                Construct::RequireOnce(c) => c.format(f),
                Construct::Print(c) => c.format(f),
                Construct::Exit(c) => c.format(f),
                Construct::Die(c) => c.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for IssetConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, IssetConstruct, {
            let mut contents = vec_in![f.arena; self.isset.format(f), Document::String(b"(")];

            if !self.values.is_empty() {
                let mut values = Document::join(f.arena, self.values.iter().map(|v| v.format(f)), Separator::CommaLine);

                // `isset()` accepts a trailing comma since the same version as function calls (7.3)
                if f.trailing_comma_for(Feature::TrailingCommaInFunctionCalls) {
                    values.push(Document::IfBreak(IfBreak::then(f.arena, Document::String(b","))));
                }

                values.insert(0, Document::Line(Line::soft()));

                contents.push(Document::Indent(values));
                contents.push(Document::Line(Line::soft()));
            }

            contents.push(Document::String(b")"));

            Document::Group(Group::new(contents))
        })
    }
}

fn print_keyword_parenthesized_value<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    keyword: Document<'arena>,
    value: Document<'arena>,
) -> Document<'arena> {
    Document::Group(Group::new(vec_in![f.arena;
        keyword,
        Document::String(b"("),
        value,
        Document::String(b")"),
    ]))
}

fn print_keyword_indented_value<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    keyword: Document<'arena>,
    value: Document<'arena>,
) -> Document<'arena> {
    Document::Group(Group::new(vec_in![f.arena;
        keyword,
        Document::Indent(vec_in![f.arena; Document::Line(Line::default()), value]),
    ]))
}

impl<'arena> Format<'arena> for EmptyConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EmptyConstruct, {
            let keyword = self.empty.format(f);
            let value = self.value.format(f);

            print_keyword_parenthesized_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for EvalConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EvalConstruct, {
            let keyword = self.r#eval.format(f);
            let value = self.value.format(f);

            print_keyword_parenthesized_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for IncludeConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, IncludeConstruct, {
            let keyword = self.include.format(f);
            let value = self.value.format(f);

            print_keyword_indented_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for IncludeOnceConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, IncludeOnceConstruct, {
            let keyword = self.include_once.format(f);
            let value = self.value.format(f);

            print_keyword_indented_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for RequireConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, RequireConstruct, {
            let keyword = self.require.format(f);
            let value = self.value.format(f);

            print_keyword_indented_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for RequireOnceConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, RequireOnceConstruct, {
            let keyword = self.require_once.format(f);
            let value = self.value.format(f);

            print_keyword_indented_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for PrintConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PrintConstruct, {
            let keyword = self.print.format(f);
            let value = self.value.format(f);

            print_keyword_indented_value(f, keyword, value)
        })
    }
}

impl<'arena> Format<'arena> for ExitConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ExitConstruct, { print_call_like_node(f, CallLikeNode::ExitConstruct(self)) })
    }
}

impl<'arena> Format<'arena> for DieConstruct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, DieConstruct, { print_call_like_node(f, CallLikeNode::DieConstruct(self)) })
    }
}

impl<'arena> Format<'arena> for Argument<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Argument, {
            match self {
                Argument::Positional(a) => a.format(f),
                Argument::Named(a) => a.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PositionalArgument<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PositionalArgument, {
            match self.ellipsis {
                Some(_) => {
                    Document::Group(Group::new(vec_in![f.arena; Document::String(b"..."), self.value.format(f)]))
                }
                None => Document::Group(Group::new(vec_in![f.arena; self.value.format(f)])),
            }
        })
    }
}

impl<'arena> Format<'arena> for NamedArgument<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NamedArgument, {
            let padding = match f.argument_state.named_argument_padding {
                Some(padding) => Document::String(utils::spaces(f.arena, padding)),
                None => Document::empty(),
            };

            Document::Group(Group::new(vec_in![f.arena;
                self.name.format(f),
                padding,
                Document::String(b":"),
                Document::space(),
                self.value.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for PartialArgumentList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PartialArgumentList, { print_partial_argument_list(f, self, false) })
    }
}

impl<'arena> Format<'arena> for PartialArgument<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PartialArgument, {
            match self {
                PartialArgument::Positional(a) => a.format(f),
                PartialArgument::Named(a) => a.format(f),
                PartialArgument::NamedPlaceholder(p) => p.format(f),
                PartialArgument::Placeholder(p) => p.format(f),
                PartialArgument::VariadicPlaceholder(p) => p.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PlaceholderArgument {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PlaceholderArgument, { Document::String(b"?") })
    }
}

impl<'arena> Format<'arena> for VariadicPlaceholderArgument {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, VariadicPlaceholderArgument, { Document::String(b"...") })
    }
}

impl<'arena> Format<'arena> for NamedPlaceholderArgument<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NamedPlaceholderArgument, {
            Document::Group(Group::new(vec_in![f.arena;
                self.name.format(f),
                Document::String(b":"),
                Document::space(),
                Document::String(b"?"),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Assignment<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Assignment, {
            let lhs = self.lhs.format(f);

            let operator = match self.operator {
                AssignmentOperator::Assign(_) => Document::String(b"="),
                AssignmentOperator::Addition(_) => Document::String(b"+="),
                AssignmentOperator::Subtraction(_) => Document::String(b"-="),
                AssignmentOperator::Multiplication(_) => Document::String(b"*="),
                AssignmentOperator::Division(_) => Document::String(b"/="),
                AssignmentOperator::Modulo(_) => Document::String(b"%="),
                AssignmentOperator::Exponentiation(_) => Document::String(b"**="),
                AssignmentOperator::Concat(_) => Document::String(b".="),
                AssignmentOperator::BitwiseAnd(_) => Document::String(b"&="),
                AssignmentOperator::BitwiseOr(_) => Document::String(b"|="),
                AssignmentOperator::BitwiseXor(_) => Document::String(b"^="),
                AssignmentOperator::LeftShift(_) => Document::String(b"<<="),
                AssignmentOperator::RightShift(_) => Document::String(b">>="),
                AssignmentOperator::Coalesce(_) => Document::String(b"??="),
            };

            print_assignment_with_alignment(
                f,
                AssignmentLikeNode::AssignmentOperation(self),
                lhs,
                operator,
                self.rhs,
                f.alignment_context(),
            )
        })
    }
}

impl<'arena> Format<'arena> for ArrowFunction<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ArrowFunction, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::default()));
            }

            if let Some(r#async) = &self.r#async {
                contents.push(r#async.format(f));
                contents.push(Document::space());
            }

            if let Some(s) = &self.r#static {
                contents.push(s.format(f));
                contents.push(Document::space());
            }

            if let Some(r#fn) = &self.r#fn {
                contents.push(r#fn.format(f));
                if f.settings.space_before_arrow_function_parameter_list_parenthesis {
                    contents.push(Document::space());
                }
            }

            if self.ampersand.is_some() {
                contents.push(Document::String(b"&"));
            }

            contents.push(self.parameter_list.format(f));
            if let Some(h) = &self.return_type_hint {
                contents.push(h.format(f));
            }

            contents.push(Document::String(b" => "));
            contents.push(format_return_value(f, self.expression));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for ClassLikeMemberSelector<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassLikeMemberSelector, {
            match self {
                ClassLikeMemberSelector::Identifier(s) => s.format(f),
                ClassLikeMemberSelector::Variable(s) => s.format(f),
                ClassLikeMemberSelector::Expression(s) => s.format(f),
                ClassLikeMemberSelector::Missing(_) => Document::empty(),
            }
        })
    }
}

impl<'arena> Format<'arena> for ClassLikeMemberExpressionSelector<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassLikeMemberExpressionSelector, {
            Document::Group(Group::new(
                vec_in![f.arena; Document::String(b"{"), self.expression.format(f), Document::String(b"}")],
            ))
        })
    }
}

impl<'arena> Format<'arena> for ClassLikeConstantSelector<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassLikeConstantSelector, {
            match self {
                ClassLikeConstantSelector::Identifier(s) => s.format(f),
                ClassLikeConstantSelector::Expression(s) => s.format(f),
                ClassLikeConstantSelector::Missing(_) => Document::empty(),
            }
        })
    }
}

impl<'arena> Format<'arena> for ConstantAccess<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ConstantAccess, { self.name.format(f) })
    }
}

impl<'arena> Format<'arena> for Access<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Access, {
            match self {
                Access::Property(a) => a.format(f),
                Access::NullSafeProperty(a) => a.format(f),
                Access::StaticProperty(a) => a.format(f),
                Access::ClassConstant(a) => a.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PropertyAccess<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyAccess, {
            Document::Group(Group::new(
                vec_in![f.arena; self.object.format(f), Document::String(f.token(self.arrow, b"->")), self.property.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for NullSafePropertyAccess<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NullSafePropertyAccess, {
            Document::Group(Group::new(
                vec_in![f.arena; self.object.format(f), Document::String(f.token(self.question_mark_arrow, b"?->")), self.property.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for StaticPropertyAccess<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, StaticPropertyAccess, {
            Document::Group(Group::new(
                vec_in![f.arena; self.class.format(f), Document::String(f.token(self.double_colon, b"::")), self.property.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for ClassConstantAccess<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassConstantAccess, {
            Document::Group(Group::new(
                vec_in![f.arena; self.class.format(f), Document::String(f.token(self.double_colon, b"::")), self.constant.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for Call<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Call, { print_call_like_node(f, CallLikeNode::Call(self)) })
    }
}

impl<'arena> Format<'arena> for Throw<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Throw, {
            Document::Group(Group::new(
                vec_in![f.arena; self.throw.format(f), Document::space(), self.exception.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for Instantiation<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Instantiation, { print_call_like_node(f, CallLikeNode::Instantiation(self)) })
    }
}

impl<'arena> Format<'arena> for ArrayAccess<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ArrayAccess, {
            Document::Group(Group::new(vec_in![f.arena;
                self.array.format(f),
                Document::String(b"["),
                self.index.format(f),
                Document::String(b"]"),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for ArrayAppend<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ArrayAppend, {
            Document::Group(Group::new(vec_in![f.arena; self.array.format(f), Document::String(b"[]")]))
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct MatchArmAlignment {
    name_padding: usize,
}

fn format_match_arm<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    arm: &'arena MatchArm<'arena>,
    alignment: Option<MatchArmAlignment>,
) -> Document<'arena> {
    wrap!(f, arm, MatchArm, {
        match arm {
            MatchArm::Expression(a) => format_match_expression_arm(f, a, alignment),
            MatchArm::Default(a) => format_match_default_arm(f, a, alignment),
        }
    })
}

fn format_match_default_arm<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    arm: &'arena MatchDefaultArm<'arena>,
    alignment: Option<MatchArmAlignment>,
) -> Document<'arena> {
    wrap!(f, arm, MatchDefaultArm, {
        let expression_has_leading_own_line_comment =
            has_match_arm_rhs_leading_comment_after_arrow(f, arm.arrow.end_offset(), arm.expression);

        let rhs = if expression_has_leading_own_line_comment {
            Document::Indent(vec_in![f.arena; Document::Line(Line::hard()), arm.expression.format(f)])
        } else {
            arm.expression.format(f)
        };

        Document::Group(Group::new(vec_in![f.arena;
            arm.default.format(f),
            match_arm_alignment_padding(f, alignment),
            format_token(f, arm.arrow, b" => "),
            rhs,
        ]))
    })
}

fn format_match_expression_arm<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    arm: &'arena MatchExpressionArm<'arena>,
    alignment: Option<MatchArmAlignment>,
) -> Document<'arena> {
    wrap!(f, arm, MatchExpressionArm, {
        let len = arm.conditions.len();
        let expression_has_leading_own_line_comment =
            has_match_arm_rhs_leading_comment_after_arrow(f, arm.arrow.end_offset(), arm.expression);

        let must_break = arm
            .conditions
            .iter()
            .take(len.saturating_sub(1))
            .any(|condition| f.has_comment(condition.span(), CommentFlags::TRAILING | CommentFlags::LINE));

        let mut contents = vec_in![f.arena];
        for (i, condition) in arm.conditions.iter().enumerate() {
            contents.push(condition.format(f));
            if i != (len - 1) {
                contents.push(Document::String(b","));
                contents.push(if must_break { Document::Line(Line::hard()) } else { Document::Line(Line::default()) });
            } else if f.settings.trailing_comma && i > 0 {
                contents.push(Document::IfBreak(IfBreak::then(f.arena, Document::String(b","))));
            }
        }

        let group_id = f.next_id();
        contents.push(match_arm_alignment_padding_unless_breaks(f, alignment, group_id));
        contents.push(Document::IndentIfBreak(IndentIfBreak::new(
            group_id,
            vec_in![f.arena;
                if must_break { Document::Line(Line::hard()) } else { Document::Line(Line::default()) },
                format_token(f, arm.arrow, b"=> "),
            ],
        )));

        let rhs = if expression_has_leading_own_line_comment {
            Document::Indent(vec_in![f.arena; Document::Line(Line::hard()), arm.expression.format(f)])
        } else {
            arm.expression.format(f)
        };

        Document::Group(
            Group::new(vec_in![f.arena;
                Document::Group(Group::new(contents).with_break_mode(if must_break { BreakMode::Force } else { BreakMode::Auto })),
                rhs,
            ])
            .with_id(group_id)
            .with_break_mode(if must_break { BreakMode::Force } else { BreakMode::Auto }),
        )
    })
}

fn has_match_arm_rhs_leading_comment_after_arrow<'arena>(
    f: &FormatterState<'_, 'arena>,
    arrow_end: u32,
    expression: &'arena Expression<'arena>,
) -> bool {
    f.has_comment_with_filter(expression.span(), CommentFlags::LEADING, |comment| {
        comment.start >= arrow_end
            && (f.has_newline(comment.end, false)
                || misc::has_new_line_in_range(f.source_text, comment.start, comment.end))
    })
}

fn match_arm_alignment_padding<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    alignment: Option<MatchArmAlignment>,
) -> Document<'arena> {
    match alignment {
        Some(MatchArmAlignment { name_padding }) if name_padding > 0 => {
            Document::String(utils::spaces(f.arena, name_padding))
        }
        _ => Document::empty(),
    }
}

fn match_arm_alignment_padding_unless_breaks<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    alignment: Option<MatchArmAlignment>,
    group_id: GroupIdentifier,
) -> Document<'arena> {
    if alignment.is_none_or(|alignment| alignment.name_padding == 0) {
        return Document::empty();
    }

    let padding = match_arm_alignment_padding(f, alignment);
    Document::IfBreak(IfBreak::new(f.arena, Document::empty(), padding).with_id(group_id))
}

fn detect_match_arm_alignment_runs<'arena>(
    f: &FormatterState<'_, 'arena>,
    arms: &'arena [MatchArm<'arena>],
) -> std::vec::Vec<AlignmentRun> {
    if !f.settings.align_assignment_like || arms.is_empty() {
        return std::vec::Vec::new();
    }

    detect_alignment_runs(
        arms.len(),
        |i| match_arm_lhs_width(&arms[i]).map(|_| ()),
        |i| i > 0 && has_comment_between(f, arms[i - 1].span(), arms[i].span()),
        |start, end, ()| Some(calculate_match_arm_widths(&arms[start..end])),
    )
}

fn calculate_match_arm_widths(arms: &[MatchArm<'_>]) -> AlignmentWidths {
    let max_name_width = arms.iter().filter_map(match_arm_lhs_width).max().unwrap_or(0);

    AlignmentWidths::new(max_name_width)
}

fn calculate_match_arm_alignment(arm: &MatchArm<'_>, widths: &AlignmentWidths) -> MatchArmAlignment {
    let current_width = match_arm_lhs_width(arm).unwrap_or(0);
    let name_padding = widths.name_width.saturating_sub(current_width);

    MatchArmAlignment { name_padding }
}

fn match_arm_lhs_width(arm: &MatchArm<'_>) -> Option<usize> {
    match arm {
        MatchArm::Expression(arm) => match_expression_arm_conditions_width(arm),
        MatchArm::Default(_) => Some("default".len()),
    }
}

fn match_expression_arm_conditions_width(arm: &MatchExpressionArm<'_>) -> Option<usize> {
    let mut width = 0usize;

    for (i, condition) in arm.conditions.iter().enumerate() {
        if i > 0 {
            width += 2;
        }

        width += get_expression_width(condition)?;
    }

    Some(width)
}

impl<'arena> Format<'arena> for Match<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Match, {
            let mut contents = vec_in![f.arena;
                self.r#match.format(f),
                print_condition(
                    f,
                    self.left_parenthesis,
                    self.expression,
                    self.right_parenthesis,
                ),
            ];

            match f.settings.control_brace_style {
                BraceStyle::SameLine => {
                    contents.push(Document::space());
                }
                BraceStyle::NextLine => {
                    contents.push(Document::Line(Line::default()));
                }
                BraceStyle::AlwaysNextLine => {
                    contents.push(Document::Line(Line::hard()));
                }
            }

            contents.push(format_token(f, self.left_brace, b"{"));

            let should_break = self.arms.len() > 1
                || self.arms.iter().any(|arm| {
                    misc::has_new_line_in_range(
                        f.source_text,
                        arm.start_position().offset(),
                        arm.end_position().offset(),
                    )
                });

            if !self.arms.is_empty() {
                let alignment_runs = detect_match_arm_alignment_runs(f, self.arms.as_slice());
                let mut arms_document = Document::join(
                    f.arena,
                    self.arms.iter().enumerate().map(|(i, arm)| {
                        let alignment =
                            get_alignment(&alignment_runs, i).map(|widths| calculate_match_arm_alignment(arm, &widths));

                        format_match_arm(f, arm, alignment)
                    }),
                    if should_break { Separator::CommaHardLine } else { Separator::CommaLine },
                );

                if f.settings.trailing_comma {
                    if should_break {
                        arms_document.push(Document::String(b","));
                    } else {
                        arms_document.push(Document::IfBreak(IfBreak::then(f.arena, Document::String(b","))));
                    }
                }

                contents.push(Document::Indent(vec_in![f.arena;
                    if should_break { Document::Line(Line::hard()) } else { Document::Line(Line::default()) },
                    Document::Array(arms_document),
                ]));
            }

            if let Some(comments) = f.print_dangling_comments(self.left_brace.join(self.right_brace), true) {
                contents.push(comments);
            } else {
                contents.push(if should_break {
                    Document::Line(Line::hard())
                } else {
                    Document::Line(Line::default())
                });
            }

            contents.push(format_token(f, self.right_brace, b"}"));

            Document::Group(Group::new(contents).with_break_mode(if should_break {
                BreakMode::Force
            } else {
                BreakMode::Auto
            }))
        })
    }
}

impl<'arena> Format<'arena> for Conditional<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Conditional, {
            let preserve_break = f.settings.preserve_breaking_conditional_expression && {
                misc::has_new_line_in_range(f.source_text, self.condition.span().end.offset, self.colon.start.offset)
                    || self.then.as_ref().is_some_and(|t| {
                        misc::has_new_line_in_range(
                            f.source_text,
                            self.question_mark.start.offset,
                            t.span().start.offset,
                        )
                    })
            };

            match &self.then {
                Some(then) => {
                    let inline_colon = !misc::has_new_line_in_range(
                        f.source_text,
                        then.span().end.offset,
                        self.r#else.span().start.offset,
                    ) && could_expand_value(f, then, false);

                    let conditional_id = f.next_id();
                    let then_id = f.next_id();
                    let condition_id = f.next_id();
                    let condition_doc = self.condition.format(f);
                    let question_doc = format_token_with_only_leading_comments(f, self.question_mark, b"? ");
                    let then_doc = then.format(f);
                    let colon_transition = if inline_colon {
                        if preserve_break {
                            Document::space()
                        } else {
                            Document::IfBreak(
                                IfBreak::new(f.arena, Document::space(), {
                                    Document::IfBreak(
                                        IfBreak::new(f.arena, Document::Line(Line::hard()), Document::space())
                                            .with_id(conditional_id),
                                    )
                                })
                                .with_id(then_id),
                            )
                        }
                    } else {
                        Document::Line(Line::default())
                    };
                    let colon_doc = format_token_with_only_leading_comments(f, self.colon, b": ");
                    let else_doc = self.r#else.format(f);

                    let branches = Document::Indent(vec_in![f.arena;
                        Document::Line(Line::default()),
                        question_doc,
                        Document::Group(Group::new(vec_in![f.arena; then_doc]).with_id(then_id)),
                        colon_transition,
                        colon_doc,
                        else_doc,
                    ]);

                    let has_outer_indent_context = f.grandparent_node().is_some_and(|n| {
                        matches!(
                            n,
                            Node::Assignment(_)
                                | Node::PropertyItem(_)
                                | Node::ConstantItem(_)
                                | Node::Binary(_)
                                | Node::KeyValueArrayElement(_)
                                | Node::ValueArrayElement(_)
                                | Node::VariadicArrayElement(_)
                                | Node::PositionalArgument(_)
                                | Node::NamedArgument(_)
                                | Node::Return(_)
                                | Node::Throw(_)
                                | Node::Yield(_)
                        )
                    });
                    let tail = if has_outer_indent_context {
                        branches
                    } else {
                        Document::IndentIfBreak(IndentIfBreak::new(condition_id, vec_in![f.arena; branches]))
                    };

                    Document::Group(
                        Group::new(vec_in![f.arena;
                            Document::Group(Group::new(vec_in![f.arena; condition_doc]).with_id(condition_id)),
                            tail,
                        ])
                        .with_break_mode(if preserve_break { BreakMode::Preserve } else { BreakMode::Auto })
                        .with_id(conditional_id),
                    )
                }
                None => binaryish::print_binaryish_expression(
                    f,
                    self.condition,
                    BinaryishOperator::Elvis(self.question_mark.join(self.colon)),
                    self.r#else,
                ),
            }
        })
    }
}

impl<'arena> Format<'arena> for CompositeString<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, CompositeString, {
            match self {
                CompositeString::ShellExecute(s) => s.format(f),
                CompositeString::Interpolated(s) => s.format(f),
                CompositeString::Document(s) => s.format(f),
            }
        })
    }
}

/// The leading run of spaces and tabs of `line`, as a sub-slice (no allocation).
fn leading_whitespace(line: &[u8]) -> &[u8] {
    let width = line.iter().take_while(|&&byte| byte == b' ' || byte == b'\t').count();

    &line[..width]
}

impl<'arena> Format<'arena> for DocumentString<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, DocumentString, {
            let mut contents = vec_in![f.arena; Document::LineSuffixBoundary];
            if let Some(prefix) = &self.prefix {
                contents.push(Document::String(prefix.value));
            }

            contents.push(Document::String(b"<<<"));
            match self.kind {
                DocumentKind::Heredoc => {
                    contents.push(Document::String(self.label));
                }
                DocumentKind::Nowdoc => {
                    contents.push(Document::String(b"'"));
                    contents.push(Document::String(self.label));
                    contents.push(Document::String(b"'"));
                }
            }

            let mut inner = vec_in![f.arena; Document::Line(Line::hard())];

            // Track the indentation from the last line of the previous literal part
            let mut last_part_indentation: &[u8] = b"";

            for part in &self.parts {
                let formatted = if let StringPart::Literal(l) = part {
                    let content = l.raw;
                    let mut part_contents = vec_in![f.arena;];
                    let lines = f.split_lines(content);

                    for line in &lines {
                        let mut line_content = vec_in![f.arena; Document::String(line)];
                        if !line.is_empty() {
                            line_content.push(Document::DoNotTrim);
                        }

                        part_contents.push(Document::Array(line_content));
                    }

                    part_contents = Document::join(f.arena, part_contents, Separator::HardLine);

                    // if ends with a newline, add a newline
                    if content.ends_with(b"\n") {
                        part_contents.push(Document::Line(Line::hard()));
                    }

                    if let Some(last_line) = lines.last() {
                        last_part_indentation = leading_whitespace(last_line);
                    }

                    Document::Array(part_contents)
                } else {
                    let alignment: &[u8] = if f.settings.indent_heredoc {
                        let (scope_byte, scope_width) =
                            if f.settings.use_tabs { (b'\t', 1) } else { (b' ', f.settings.tab_width) };

                        if last_part_indentation.is_empty() {
                            f.arena.alloc_slice_fill_copy(scope_width, scope_byte)
                        } else {
                            f.arena.alloc_slice_fill_iter(
                                std::iter::repeat_n(scope_byte, scope_width * 2)
                                    .chain(last_part_indentation.iter().copied()),
                            )
                        }
                    } else {
                        let (tabs, spaces) = match self.indentation {
                            DocumentIndentation::None => (0, 0),
                            DocumentIndentation::Whitespace(n) => (0, n),
                            DocumentIndentation::Tab(n) => (n, 0),
                            DocumentIndentation::Mixed(t, w) => (t, w),
                        };

                        f.arena.alloc_slice_fill_iter(
                            std::iter::repeat_n(b'\t', tabs)
                                .chain(std::iter::repeat_n(b' ', spaces))
                                .chain(last_part_indentation.iter().copied()),
                        )
                    };

                    Document::Align(Align { alignment, contents: vec_in![f.arena; part.format(f)] })
                };

                inner.push(formatted);
            }

            inner.push(Document::Line(Line::hard()));
            inner.push(Document::String(self.label));

            if f.settings.indent_heredoc {
                contents.push(Document::Indent(inner));
            } else {
                contents.extend(inner);
            }

            Document::Group(Group::new(contents))
        })
    }
}

fn print_string_parts<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    parts: &mut Vec<'arena, Document<'arena>, LocalArena>,
    string_parts: &'arena Sequence<'arena, StringPart<'arena>>,
    align_unbraced_expressions: bool,
) {
    let mut last_part_indentation: &[u8] = b"";

    for part in string_parts {
        let formatted = match part {
            StringPart::Literal(literal) => {
                let lines = f.split_lines(literal.raw);
                if let Some(last_line) = lines.last() {
                    last_part_indentation = leading_whitespace(last_line);
                }
                part.format(f)
            }
            StringPart::Expression(_) if !align_unbraced_expressions => part.format(f),
            _ => {
                if last_part_indentation.is_empty() {
                    part.format(f)
                } else {
                    Document::Align(Align {
                        alignment: last_part_indentation,
                        contents: vec_in![f.arena; part.format(f)],
                    })
                }
            }
        };
        parts.push(formatted);
    }
}

impl<'arena> Format<'arena> for InterpolatedString<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, InterpolatedString, {
            let mut parts = vec_in![f.arena;];
            if let Some(prefix) = &self.prefix {
                parts.push(Document::String(prefix.value));
            }
            parts.push(Document::String(f.token(self.left_double_quote, b"\"")));
            print_string_parts(f, &mut parts, &self.parts, true);
            parts.push(Document::String(f.token(self.right_double_quote, b"\"")));

            Document::Group(Group::new(parts))
        })
    }
}

impl<'arena> Format<'arena> for ShellExecuteString<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ShellExecuteString, {
            let mut parts = vec_in![f.arena; Document::String(b"`")];
            print_string_parts(f, &mut parts, &self.parts, false);
            parts.push(Document::String(b"`"));

            Document::Group(Group::new(parts))
        })
    }
}

impl<'arena> Format<'arena> for StringPart<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, StringPart, {
            match self {
                StringPart::Literal(s) => s.format(f),
                StringPart::Expression(s) => s.format(f),
                StringPart::BracedExpression(s) => s.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for LiteralStringPart<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LiteralStringPart, {
            utils::replace_end_of_line(f, Document::String(self.raw), Separator::LiteralLine, false)
        })
    }
}

impl<'arena> Format<'arena> for BracedExpressionStringPart<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, BracedExpressionStringPart, {
            Document::Group(Group::new(vec_in![f.arena;
                Document::String(f.token(self.left_brace, b"{")),
                self.expression.format(f),
                Document::String(f.token(self.right_brace, b"}")),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Yield<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Yield, {
            match self {
                Yield::Value(y) => y.format(f),
                Yield::Pair(y) => y.format(f),
                Yield::From(y) => y.format(f),
                Yield::Spread(y) => y.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for YieldValue<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, YieldValue, {
            match &self.value {
                Some(v) => Document::Group(Group::new(
                    vec_in![f.arena; self.r#yield.format(f), Document::space(), v.format(f)],
                )),
                None => self.r#yield.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for YieldPair<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, YieldPair, {
            let group_id = f.next_id();

            let yield_keyword = self.r#yield.format(f);
            let key_document = self.key.format(f);

            Document::Group(
                Group::new(vec_in![f.arena;
                    yield_keyword,
                    Document::space(),
                    print_assignment_with_alignment(
                        f,
                        AssignmentLikeNode::YieldPair(self),
                        key_document,
                        Document::String(b"=>"),
                        self.value,
                        None,
                    ),
                ])
                .with_id(group_id),
            )
        })
    }
}

impl<'arena> Format<'arena> for YieldFrom<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, YieldFrom, {
            Document::Group(Group::new(vec_in![f.arena;
                self.r#yield.format(f),
                Document::space(),
                self.from.format(f),
                Document::space(),
                self.iterator.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for YieldSpread<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, YieldSpread, {
            Document::Group(Group::new(vec_in![f.arena;
                self.r#yield.format(f),
                Document::space(),
                Document::String(b"..."),
                self.iterator.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Clone<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Clone, {
            Document::Group(Group::new(
                vec_in![f.arena; self.clone.format(f), Document::space(), self.object.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for MagicConstant<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MagicConstant, {
            match &self {
                MagicConstant::Line(i) => i.format(f),
                MagicConstant::File(i) => i.format(f),
                MagicConstant::Directory(i) => i.format(f),
                MagicConstant::Trait(i) => i.format(f),
                MagicConstant::Method(i) => i.format(f),
                MagicConstant::Function(i) => i.format(f),
                MagicConstant::Property(i) => i.format(f),
                MagicConstant::Namespace(i) => i.format(f),
                MagicConstant::Class(i) => i.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PartialApplication<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PartialApplication, {
            match &self {
                PartialApplication::Function(p) => p.format(f),
                PartialApplication::Method(p) => p.format(f),
                PartialApplication::StaticMethod(p) => p.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for FunctionPartialApplication<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FunctionPartialApplication, {
            Document::Group(Group::new(vec_in![f.arena; self.function.format(f), self.argument_list.format(f)]))
        })
    }
}

impl<'arena> Format<'arena> for MethodPartialApplication<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MethodPartialApplication, {
            Document::Group(Group::new(vec_in![f.arena;
                self.object.format(f),
                Document::String(f.token(self.arrow, b"->")),
                self.method.format(f),
                self.argument_list.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for StaticMethodPartialApplication<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, StaticMethodPartialApplication, {
            Document::Group(Group::new(vec_in![f.arena;
                self.class.format(f),
                Document::String(f.token(self.double_colon, b"::")),
                self.method.format(f),
                self.argument_list.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for AnonymousClass<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, AnonymousClass, {
            let new_doc = self.new.format(f);
            let signature_start = self.modifiers.first().map(|m| m.span()).unwrap_or_else(|| self.class.span());
            let inline_doc = f.collect_inline_block_comments_between(self.new.span(), signature_start);

            let mut signature = print_modifiers(f, &self.modifiers);
            if !signature.is_empty() {
                signature.push(Document::space());
            }

            signature.push(self.class.format(f));
            if let Some(argument_list) = &self.argument_list {
                signature.push(print_partial_argument_list(f, argument_list, false));
            }

            if let Some(extends) = &self.extends {
                signature.push(Document::space());
                signature.push(extends.format(f));
            }

            if let Some(implements) = &self.implements {
                signature.push(Document::space());
                signature.push(implements.format(f));
            }

            let signature_id = f.next_id();
            let signature = Document::Group(Group::new(signature).with_id(signature_id));

            let body = print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, Some(signature_id));

            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                Document::Group(Group::new(vec_in![f.arena;
                    new_doc,
                    Document::Indent(vec_in![f.arena;
                        Document::Line(Line::hard()),
                        attributes,
                        Document::Line(Line::hard()),
                        signature,
                        body,
                    ]),
                ]))
            } else {
                let mut parts = vec_in![f.arena; new_doc, Document::space()];
                if let Some(doc) = inline_doc {
                    parts.push(doc);
                }
                parts.push(signature);
                parts.push(body);
                Document::Group(Group::new(parts))
            }
        })
    }
}

impl<'arena> Format<'arena> for Is<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Is, {
            Document::Group(Group::new(vec_in![f.arena;
                self.value.format(f),
                Document::space(),
                self.is.format(f),
                Document::space(),
                self.pattern.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for As<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, As, {
            Document::Group(Group::new(vec_in![f.arena;
                self.value.format(f),
                Document::space(),
                self.r#as.format(f),
                Document::space(),
                self.hint.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Leave<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Leave, {
            match self {
                Leave::Return(leave) => leave.format(f),
                Leave::Continue(leave) => leave.format(f),
                Leave::Break(leave) => leave.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for Propagate<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Propagate, {
            Document::Array(vec_in![f.arena; self.r#try.format(f), Document::space(), self.value.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for TypeOf<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypeOf, {
            Document::Array(vec_in![f.arena;
                self.r#typeof.format(f),
                format_token(f, self.left_parenthesis, b"("),
                self.r#type.format(f),
                format_token(f, self.right_parenthesis, b")"),
            ])
        })
    }
}

impl<'arena> Format<'arena> for NameOf<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NameOf, {
            let mut contents = vec_in![f.arena; self.nameof.format(f), format_token(f, self.left_parenthesis, b"("), self.class.format(f)];
            if let Some(member) = &self.member {
                contents.push(member.format(f));
            }
            contents.push(format_token(f, self.right_parenthesis, b")"));

            Document::Array(contents)
        })
    }
}

impl<'arena> Format<'arena> for NameOfMember<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        Document::Array(vec_in![f.arena; format_token(f, self.dot, b"."), self.name.format(f)])
    }
}

impl<'arena> Format<'arena> for SuperOf<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, SuperOf, {
            Document::Array(vec_in![f.arena;
                self.super_.format(f),
                format_token(f, self.left_angle_bracket, b"<"),
                self.interface.format(f),
                format_token(f, self.right_angle_bracket, b">"),
            ])
        })
    }
}

impl<'arena> Format<'arena> for GenericClass<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, GenericClass, {
            Document::Array(vec_in![f.arena; self.class.format(f), self.type_arguments.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for With<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, With, {
            Document::Group(Group::new(vec_in![f.arena;
                self.object.format(f),
                Document::space(),
                self.with.format(f),
                Document::space(),
                self.initializer.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for ObjectInitializer<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ObjectInitializer, {
            let left = format_token(f, self.left_brace, b"{");
            let values = Document::join(f.arena, self.values.iter().map(|value| value.format(f)), Separator::CommaLine);
            let right = format_token(f, self.right_brace, b"}");
            let mut inner = vec_in![f.arena; Document::Line(Line::default())];
            inner.extend(values);

            Document::Group(Group::new(vec_in![f.arena;
                left,
                Document::Indent(inner),
                Document::Line(Line::default()),
                right,
            ]))
        })
    }
}

impl<'arena> Format<'arena> for NamedValue<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NamedValue, {
            match self.colon {
                Some(colon) => Document::Array(vec_in![f.arena;
                    self.name.format(f),
                    format_token(f, colon, b":"),
                    Document::space(),
                    self.value.format(f),
                ]),
                None => self.value.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for ConstructorName<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ConstructorName, {
            Document::Array(vec_in![f.arena; format_token(f, self.dot, b"."), self.name.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for Pattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Pattern, {
            match self {
                Pattern::Type(pattern) => pattern.format(f),
                Pattern::Value(expression) => expression.format(f),
                Pattern::Comparison(pattern) => pattern.format(f),
                Pattern::Not(pattern) => pattern.format(f),
                Pattern::Binary(pattern) => pattern.format(f),
                Pattern::Parenthesized(pattern) => pattern.format(f),
                Pattern::Properties(pattern) => pattern.format(f),
                Pattern::List(pattern) => pattern.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for TypePattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypePattern, {
            let mut contents = vec_in![f.arena; self.hint.format(f)];
            if let Some(fields) = self.fields {
                contents.push(fields.format(f));
            }
            if let Some(properties) = self.properties {
                contents.push(Document::space());
                contents.push(properties.format(f));
            }
            if let Some(variable) = &self.variable {
                contents.push(Document::space());
                contents.push(variable.format(f));
            }

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for FieldsPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FieldsPattern, {
            let left = format_token(f, self.left_parenthesis, b"(");
            let fields = self.fields.iter().map(|field| field.format(f)).collect::<std::vec::Vec<_>>();
            let right = format_token(f, self.right_parenthesis, b")");

            misc::print_delimited(f, left, fields, right)
        })
    }
}

impl<'arena> Format<'arena> for ComparisonPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ComparisonPattern, {
            let span = self.operator.span();
            Document::Array(vec_in![f.arena;
                Document::String(f.get_source_slice(span.start.offset, span.end.offset)),
                Document::space(),
                self.value.format(f),
            ])
        })
    }
}

impl<'arena> Format<'arena> for NotPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NotPattern, {
            Document::Array(vec_in![f.arena; self.not.format(f), Document::space(), self.pattern.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for BinaryPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, BinaryPattern, {
            Document::Group(Group::new(vec_in![f.arena;
                self.left.format(f),
                Document::space(),
                self.operator.format(f),
                Document::space(),
                self.right.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for ParenthesizedPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ParenthesizedPattern, {
            Document::Array(vec_in![f.arena;
                format_token(f, self.left_parenthesis, b"("),
                self.pattern.format(f),
                format_token(f, self.right_parenthesis, b")"),
            ])
        })
    }
}

impl<'arena> Format<'arena> for PropertiesPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertiesPattern, {
            let left = format_token(f, self.left_brace, b"{");
            let properties = Document::join(
                f.arena,
                self.properties.iter().map(|property| property.format(f)),
                Separator::CommaLine,
            );
            let right = format_token(f, self.right_brace, b"}");
            let mut inner = vec_in![f.arena; Document::Line(Line::default())];
            inner.extend(properties);
            let mut contents = vec_in![f.arena;
                left,
                Document::Indent(inner),
                Document::Line(Line::default()),
                right,
            ];
            if let Some(variable) = &self.variable {
                contents.push(Document::space());
                contents.push(variable.format(f));
            }

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for PropertyPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyPattern, {
            Document::Array(vec_in![f.arena;
                self.name.format(f),
                format_token(f, self.colon, b":"),
                Document::space(),
                self.pattern.format(f),
            ])
        })
    }
}

impl<'arena> Format<'arena> for ListPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ListPattern, {
            let left = format_token(f, self.left_bracket, b"[");
            let elements = self.elements.iter().map(|element| element.format(f)).collect::<std::vec::Vec<_>>();
            let right = format_token(f, self.right_bracket, b"]");

            misc::print_delimited(f, left, elements, right)
        })
    }
}

impl<'arena> Format<'arena> for ListPatternElement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ListPatternElement, {
            match self {
                ListPatternElement::Pattern(pattern) => pattern.format(f),
                ListPatternElement::Rest(rest) => rest.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for RestPattern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, RestPattern, {
            let mut contents = vec_in![f.arena; format_token(f, self.ellipsis, b"...")];
            if let Some(hint) = self.hint {
                contents.push(hint.format(f));
                contents.push(Document::space());
            }
            if let Some(variable) = &self.variable {
                contents.push(variable.format(f));
            }

            Document::Array(contents)
        })
    }
}

impl<'arena> Format<'arena> for Parenthesized<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Parenthesized, {
            Document::Array(vec_in![f.arena;
                format_token(f, self.left_parenthesis, b"("),
                self.expression.format(f),
                format_token(f, self.right_parenthesis, b")"),
            ])
        })
    }
}

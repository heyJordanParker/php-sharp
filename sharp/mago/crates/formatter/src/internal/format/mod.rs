use mago_allocator::LocalArena;
use mago_allocator::vec::Vec;
use mago_allocator::vec_in;

use mago_php_version::feature::Feature;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Attribute;
use mago_syntax::cst::AttributeList;
use mago_syntax::cst::Binding;
use mago_syntax::cst::BindingClasses;
use mago_syntax::cst::BindingTarget;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::Block;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeConstant;
use mago_syntax::cst::ClassLikeConstantItem;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClosingTag;
use mago_syntax::cst::ComputedProperty;
use mago_syntax::cst::Constant;
use mago_syntax::cst::ConstantItem;
use mago_syntax::cst::Declare;
use mago_syntax::cst::DeclareBody;
use mago_syntax::cst::DeclareColonDelimitedBody;
use mago_syntax::cst::DeclareItem;
use mago_syntax::cst::Echo;
use mago_syntax::cst::EchoTag;
use mago_syntax::cst::Emit;
use mago_syntax::cst::Enum;
use mago_syntax::cst::EnumBackingTypeHint;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseBackedItem;
use mago_syntax::cst::EnumCaseBody;
use mago_syntax::cst::EnumCaseDataItem;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::EnumCaseUnitItem;
use mago_syntax::cst::Event;
use mago_syntax::cst::Expression;
use mago_syntax::cst::ExpressionStatement;
use mago_syntax::cst::Extends;
use mago_syntax::cst::Extern;
use mago_syntax::cst::FullOpeningTag;
use mago_syntax::cst::FullyQualifiedIdentifier;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterDefaultValue;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::FunctionLikeReturnTypeHint;
use mago_syntax::cst::Global;
use mago_syntax::cst::Goto;
use mago_syntax::cst::HaltCompiler;
use mago_syntax::cst::Hint;
use mago_syntax::cst::HookedProperty;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::Implements;
use mago_syntax::cst::Imports;
use mago_syntax::cst::Inheritance;
use mago_syntax::cst::Inline;
use mago_syntax::cst::Interface;
use mago_syntax::cst::Keyword;
use mago_syntax::cst::Label;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::LocalUnpack;
use mago_syntax::cst::MaybeTypedUseItem;
use mago_syntax::cst::MixedUseItemList;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Module;
use mago_syntax::cst::ModuleMember;
use mago_syntax::cst::ModuleParent;
use mago_syntax::cst::Namespace;
use mago_syntax::cst::NamespaceBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::On;
use mago_syntax::cst::OpeningTag;
use mago_syntax::cst::PlainProperty;
use mago_syntax::cst::Program;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyAbstractItem;
use mago_syntax::cst::PropertyBehaviorList;
use mago_syntax::cst::PropertyConcreteItem;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookAbstractBody;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookConcreteBody;
use mago_syntax::cst::PropertyHookConcreteExpressionBody;
use mago_syntax::cst::PropertyHookList;
use mago_syntax::cst::PropertyInitialValue;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::QualifiedIdentifier;
use mago_syntax::cst::Return;
use mago_syntax::cst::ShortOpeningTag;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Static;
use mago_syntax::cst::StaticAbstractItem;
use mago_syntax::cst::StaticConcreteItem;
use mago_syntax::cst::StaticItem;
use mago_syntax::cst::Struct;
use mago_syntax::cst::Terminator;
use mago_syntax::cst::TokenSeparatedSequence;
use mago_syntax::cst::Trait;
use mago_syntax::cst::TraitUse;
use mago_syntax::cst::TraitUseAbsoluteMethodReference;
use mago_syntax::cst::TraitUseAbstractSpecification;
use mago_syntax::cst::TraitUseAdaptation;
use mago_syntax::cst::TraitUseAliasAdaptation;
use mago_syntax::cst::TraitUseConcreteSpecification;
use mago_syntax::cst::TraitUseMethodReference;
use mago_syntax::cst::TraitUsePrecedenceAdaptation;
use mago_syntax::cst::TraitUseSpecification;
use mago_syntax::cst::Try;
use mago_syntax::cst::TryCatchClause;
use mago_syntax::cst::TryFinallyClause;
use mago_syntax::cst::TupleElementHint;
use mago_syntax::cst::TypeArgumentList;
use mago_syntax::cst::TypeParameter;
use mago_syntax::cst::TypeParameterBound;
use mago_syntax::cst::TypeParameterList;
use mago_syntax::cst::TypedUseItemList;
use mago_syntax::cst::TypedUseItemSequence;
use mago_syntax::cst::Unset;
use mago_syntax::cst::Use;
use mago_syntax::cst::UseItem;
use mago_syntax::cst::UseItemAlias;
use mago_syntax::cst::UseItemSequence;
use mago_syntax::cst::UseItems;
use mago_syntax::cst::UseType;
use mago_syntax::cst::Uses;

use crate::document::BreakMode;
use crate::document::Document;
use crate::document::Group;
use crate::document::IfBreak;
use crate::document::IndentIfBreak;
use crate::document::Line;
use crate::document::Separator;
use crate::document::Space;
use crate::document::Trim;
use crate::internal::FormatterState;
use crate::internal::format::assignment::AssignmentLikeNode;
use crate::internal::format::assignment::print_assignment_with_alignment;
use crate::internal::format::block::print_block_of_nodes;
use crate::internal::format::call_node::CallLikeNode;
use crate::internal::format::call_node::print_call_like_node;
use crate::internal::format::class_like::print_class_like_body;
use crate::internal::format::misc::print_attribute_list_sequence;
use crate::internal::format::misc::print_colon_delimited_body;
use crate::internal::format::misc::print_modifiers;
use crate::internal::format::parameters::print_function_like_parameters;
use crate::internal::format::return_value::format_return_value;
use crate::internal::format::statement::print_statement_sequence;
use crate::internal::format::string::print_lowercase_keyword;
use crate::internal::utils;
use crate::settings::SortOrder;
use crate::wrap;

pub mod alignment;
pub mod array;
pub mod assignment;
pub mod binaryish;
pub mod block;
pub mod call_arguments;
pub mod call_node;
pub mod class_like;
pub mod control_structure;
pub mod expression;
pub mod function_like;
pub mod member_access;
pub mod misc;
pub mod parameters;
pub mod return_value;
pub mod statement;
pub mod string;

fn print_inheritance_clause<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    keyword: Document<'arena>,
    types: &'arena TokenSeparatedSequence<'arena, Identifier<'arena>>,
) -> Document<'arena> {
    Document::Group(Group::new(vec_in![f.arena;
        keyword,
        Document::Indent(vec_in![f.arena; Document::Line(Line::default())]),
        Document::Indent(Document::join(f.arena, types.iter().map(|v| v.format(f)), Separator::CommaLine)),
    ]))
}

fn push_comma_separated_items<'arena, T>(
    f: &mut FormatterState<'_, 'arena>,
    contents: &mut Vec<'arena, Document<'arena>, LocalArena>,
    items: &'arena [T],
) where
    T: Format<'arena>,
{
    if items.len() == 1 {
        contents.push(Document::space());
        contents.push(items[0].format(f));
    } else if !items.is_empty() {
        contents.push(Document::Indent(vec_in![f.arena; Document::Line(Line::default())]));

        contents.push(Document::Indent(Document::join(
            f.arena,
            items.iter().map(|v| v.format(f)),
            Separator::CommaLine,
        )));
        contents.push(Document::Line(Line::soft()));
    }
}

pub trait Format<'arena> {
    #[must_use]
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena>;
}

impl<'arena, T> Format<'arena> for &'arena T
where
    T: Format<'arena>,
{
    fn format(&self, p: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        (**self).format(p)
    }
}

impl<'arena> Format<'arena> for Program<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        f.enter_node(Node::Program(self));
        let mut parts = vec_in![f.arena];
        if let Some(doc) = block::print_block_body(f, &self.statements) {
            match doc {
                Document::Array(arr) => {
                    parts.extend(arr);
                }
                other => parts.push(other),
            }
        }

        f.leave_node();

        if !f.halted_compilation {
            parts.push(Document::Trim(Trim::Newlines));
            parts.push(Document::Line(Line::hard()));

            if f.scripting_mode
                && let Some(last_span) = self.trivia.last_span().or_else(|| self.statements.last_span())
            {
                let first_span = self.trivia.first_span().or_else(|| self.statements.first_span()).unwrap_or(last_span);

                if let Some(comments) = f.print_dangling_comments(first_span.join(last_span), false) {
                    parts.push(Document::Line(Line::hard()));
                    parts.push(comments);
                    parts.push(Document::Trim(Trim::Newlines));
                    parts.push(Document::Line(Line::hard()));
                }
            }
        }

        Document::Array(parts)
    }
}

impl<'arena> Format<'arena> for Statement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        let was_in_script_terminating_statement = f.in_script_terminating_statement;

        f.in_script_terminating_statement = !self.is_closing_tag() && self.terminates_scripting();

        let result = wrap!(f, self, Statement, {
            match self {
                Statement::OpeningTag(t) => t.format(f),
                Statement::ClosingTag(t) => t.format(f),
                Statement::Inline(i) => i.format(f),
                Statement::Namespace(n) => n.format(f),
                Statement::Use(u) => u.format(f),
                Statement::Class(c) => c.format(f),
                Statement::Interface(i) => i.format(f),
                Statement::Trait(t) => t.format(f),
                Statement::Enum(e) => e.format(f),
                Statement::Block(b) => b.format(f),
                Statement::Constant(c) => c.format(f),
                Statement::Function(u) => u.format(f),
                Statement::Declare(d) => d.format(f),
                Statement::Goto(g) => g.format(f),
                Statement::Label(l) => l.format(f),
                Statement::Try(t) => t.format(f),
                Statement::Foreach(o) => o.format(f),
                Statement::For(o) => o.format(f),
                Statement::While(w) => w.format(f),
                Statement::DoWhile(d) => d.format(f),
                Statement::Continue(c) => c.format(f),
                Statement::Break(b) => b.format(f),
                Statement::Switch(s) => s.format(f),
                Statement::If(i) => i.format(f),
                Statement::Return(r) => r.format(f),
                Statement::Expression(e) => e.format(f),
                Statement::Echo(e) => e.format(f),
                Statement::EchoTag(e) => e.format(f),
                Statement::Global(g) => g.format(f),
                Statement::Static(s) => s.format(f),
                Statement::HaltCompiler(h) => h.format(f),
                Statement::Unset(u) => u.format(f),
                Statement::Noop(_) => Document::String(b";"),
                Statement::PatternMatch(p) => p.format(f),
                Statement::Extern(e) => e.format(f),
                Statement::Module(m) => m.format(f),
                Statement::Event(e) => e.format(f),
                Statement::Struct(s) => s.format(f),
                Statement::Emit(e) => e.format(f),
                Statement::ForOf(l) => l.format(f),
                Statement::LocalDeclaration(d) => d.format(f),
                #[allow(clippy::unreachable)]
                _ => unreachable!("A statement variant was not handled in formatter: {self:?}"),
            }
        });

        f.in_script_terminating_statement = was_in_script_terminating_statement;

        result
    }
}

impl<'arena> Format<'arena> for OpeningTag<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        f.scripting_mode = true;

        wrap!(f, self, OpeningTag, {
            match &self {
                OpeningTag::Full(tag) => tag.format(f),
                OpeningTag::Short(tag) => tag.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for FullOpeningTag<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FullOpeningTag, { Document::String(b"<?php") })
    }
}

impl<'arena> Format<'arena> for ShortOpeningTag {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ShortOpeningTag, { Document::String(b"<?") })
    }
}

impl<'arena> Format<'arena> for ClosingTag {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        f.scripting_mode = false;

        wrap!(f, self, ClosingTag, {
            if f.settings.remove_trailing_close_tag
                && !f.in_script_terminating_statement
                && f.skip_spaces_and_new_lines(Some(self.span.end.offset), /* backwards */ false).is_none()
            {
                f.scripting_mode = true;

                Document::Trim(Trim::Newlines)
            } else {
                Document::Array(vec_in![f.arena;
                    Document::LineSuffixBoundary,
                    if f.is_at_start_of_line(self.span) { Document::empty() } else { Document::soft_space() },
                    Document::String(b"?>"),
                ])
            }
        })
    }
}

impl<'arena> Format<'arena> for Inline<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        f.scripting_mode = false;

        wrap!(f, self, Inline, {
            utils::replace_end_of_line(f, Document::String(self.value), Separator::LiteralLine, f.halted_compilation)
        })
    }
}

impl<'arena> Format<'arena> for Declare<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Declare, {
            let mut contents = vec_in![f.arena; self.declare.format(f)];

            contents.push(Document::String(b"("));
            contents.extend(Document::join(
                f.arena,
                self.items.iter().map(|item| item.format(f)),
                Separator::CommaSpace,
            ));
            contents.push(Document::String(b")"));
            contents.push(self.body.format(f));

            Document::Group(Group::new(contents).with_break_mode(BreakMode::Force))
        })
    }
}

impl<'arena> Format<'arena> for DeclareItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, DeclareItem, {
            Document::Array(vec_in![f.arena;
                self.name.format(f),
                if f.settings.space_around_assignment_in_declare { Document::space() } else { Document::empty() },
                Document::String(b"="),
                if f.settings.space_around_assignment_in_declare { Document::space() } else { Document::empty() },
                self.value.format(f),
            ])
        })
    }
}

impl<'arena> Format<'arena> for DeclareBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, DeclareBody, {
            match self {
                DeclareBody::Statement(s) => {
                    let body = s.format(f);

                    misc::adjust_clause(f, s, body)
                }
                DeclareBody::ColonDelimited(b) => b.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for DeclareColonDelimitedBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, DeclareColonDelimitedBody, {
            print_colon_delimited_body(f, &self.colon, &self.statements, &self.end_declare, &self.terminator)
        })
    }
}

impl<'arena> Format<'arena> for Namespace<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Namespace, {
            let mut parts = vec_in![f.arena; self.namespace.format(f)];

            if let Some(name) = &self.name {
                parts.push(Document::space());
                parts.push(name.format(f));
            }

            match &self.body {
                NamespaceBody::Implicit(namespace_implicit_body) => {
                    parts.push(namespace_implicit_body.terminator.format(f));
                    parts.push(Document::Line(Line::hard()));
                    parts.push(Document::Line(Line::hard()));

                    parts.extend(print_statement_sequence(f, &namespace_implicit_body.statements));
                }
                NamespaceBody::BraceDelimited(block) => {
                    parts.push(Document::space());
                    parts.push(block.format(f));
                }
            }

            Document::Array(parts)
        })
    }
}

impl<'arena> Format<'arena> for Identifier<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Identifier, {
            match self {
                Identifier::Local(i) => i.format(f),
                Identifier::Qualified(i) => i.format(f),
                Identifier::FullyQualified(i) => i.format(f),
                Identifier::Dotted(i) => Document::String(i.value),
            }
        })
    }
}

impl<'arena> Format<'arena> for LocalIdentifier<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LocalIdentifier, { Document::String(f.token(self.span, self.value)) })
    }
}

impl<'arena> Format<'arena> for QualifiedIdentifier<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, QualifiedIdentifier, { Document::String(self.value) })
    }
}

impl<'arena> Format<'arena> for FullyQualifiedIdentifier<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FullyQualifiedIdentifier, { Document::String(self.value) })
    }
}

impl<'arena> Format<'arena> for Use<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Use, {
            Document::Group(Group::new(vec_in![f.arena;
                self.r#use.format(f),
                Document::space(),
                match &self.items {
                    UseItems::Sequence(s) => s.format(f),
                    UseItems::TypedSequence(s) => s.format(f),
                    UseItems::TypedList(t) => t.format(f),
                    UseItems::MixedList(m) => m.format(f),
                },
                self.terminator.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for UseItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UseItem, {
            let mut parts = vec_in![f.arena; self.name.format(f)];

            if let Some(alias) = &self.alias {
                parts.push(Document::space());
                parts.push(alias.format(f));
            }

            Document::Group(Group::new(parts))
        })
    }
}

impl<'arena> Format<'arena> for UseItemSequence<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UseItemSequence, {
            if *f.settings.sort_uses != SortOrder::Preserve {
                Document::Group(Group::new(vec_in![f.arena;
                    Document::Indent(Document::join(
                        f.arena,
                        statement::sort_use_items(self.items.iter()).into_iter().map(|i| i.format(f)),
                        Separator::CommaLine,
                    )),
                ]))
            } else {
                Document::Group(Group::new(vec_in![f.arena;
                    Document::Indent(Document::join(
                        f.arena,
                        self.items.iter().map(|i| i.format(f)),
                        Separator::CommaLine,
                    )),
                ]))
            }
        })
    }
}

impl<'arena> Format<'arena> for TypedUseItemList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypedUseItemList, {
            let contents = vec_in![f.arena;
                self.r#type.format(f),
                Document::space(),
                self.namespace.format(f),
                Document::String(b"\\"),
                Document::String(b"{"),
            ];

            let items: Vec<'arena, _, LocalArena> = if *f.settings.sort_uses != SortOrder::Preserve {
                Document::join(
                    f.arena,
                    statement::sort_use_items(self.items.iter()).into_iter().map(|i| i.format(f)),
                    Separator::CommaLine,
                )
            } else {
                Document::join(f.arena, self.items.iter().map(|i| i.format(f)), Separator::CommaLine)
            };

            print_braced_use_items(f, contents, items, self.left_brace, self.right_brace)
        })
    }
}

impl<'arena> Format<'arena> for MixedUseItemList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MixedUseItemList, {
            let contents = vec_in![f.arena; self.namespace.format(f), Document::String(b"\\"), Document::String(b"{")];

            let items = if *f.settings.sort_uses != SortOrder::Preserve {
                Document::join(
                    f.arena,
                    statement::sort_maybe_typed_use_items(self.items.iter()).into_iter().map(|i| i.format(f)),
                    Separator::CommaLine,
                )
            } else {
                Document::join(f.arena, self.items.iter().map(|i| i.format(f)), Separator::CommaLine)
            };

            print_braced_use_items(f, contents, items, self.left_brace, self.right_brace)
        })
    }
}

fn print_braced_use_items<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    mut contents: Vec<'arena, Document<'arena>, LocalArena>,
    mut items: Vec<'arena, Document<'arena>, LocalArena>,
    left_brace: Span,
    right_brace: Span,
) -> Document<'arena> {
    if !items.is_empty() {
        items.insert(0, Document::Line(Line::soft()));

        contents.push(Document::Indent(items));
    }

    if let Some(comments) = f.print_dangling_comments(left_brace.join(right_brace), true) {
        contents.push(comments);
    } else {
        contents.push(Document::Line(Line::soft()));
    }

    contents.push(Document::String(b"}"));

    Document::Group(Group::new(contents))
}

impl<'arena> Format<'arena> for MaybeTypedUseItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MaybeTypedUseItem, {
            match &self.r#type {
                Some(t) => {
                    Document::Group(Group::new(vec_in![f.arena; t.format(f), Document::space(), self.item.format(f)]))
                }
                None => self.item.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for TypedUseItemSequence<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypedUseItemSequence, {
            Document::Group(Group::new(vec_in![f.arena;
                self.r#type.format(f),
                Document::space(),
                if *f.settings.sort_uses != SortOrder::Preserve {
                    Document::Indent(Document::join(
                        f.arena,
                        statement::sort_use_items(self.items.iter()).into_iter().map(|i| i.format(f)),
                        Separator::CommaLine,
                    ))
                } else {
                    Document::Indent(Document::join(f.arena, self.items.iter().map(|i| i.format(f)), Separator::CommaLine))
                },
                Document::Line(Line::soft())
            ]))
        })
    }
}

impl<'arena> Format<'arena> for UseItemAlias<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UseItemAlias, {
            Document::Group(Group::new(
                vec_in![f.arena; self.r#as.format(f), Document::space(), self.identifier.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for UseType<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, UseType, {
            match self {
                UseType::Function(keyword) => keyword.format(f),
                UseType::Const(keyword) => keyword.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for TraitUse<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUse, {
            if f.settings.separate_trait_use
                && self.trait_names.len() > 1
                && matches!(self.specification, TraitUseSpecification::Abstract(_))
            {
                let mut parts = Vec::with_capacity_in(self.trait_names.len() * 5, f.arena);
                for (index, trait_name) in self.trait_names.iter().enumerate() {
                    if index != 0 {
                        parts.push(Document::Line(Line::hard()));
                    }
                    parts.push(self.r#use.format(f));
                    parts.push(Document::space());
                    parts.push(trait_name.format(f));
                    parts.push(Document::String(b";"));
                }

                return Document::Array(parts);
            }

            let mut contents = vec_in![f.arena; self.r#use.format(f), Document::space()];
            contents.extend(Document::join(
                f.arena,
                self.trait_names.iter().map(|trait_name| trait_name.format(f)),
                Separator::CommaSpace,
            ));
            contents.push(self.specification.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for TraitUseSpecification<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseSpecification, {
            match self {
                TraitUseSpecification::Abstract(s) => s.format(f),
                TraitUseSpecification::Concrete(s) => Document::Array(vec_in![f.arena; Document::space(), s.format(f)]),
            }
        })
    }
}

impl<'arena> Format<'arena> for TraitUseAbstractSpecification<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseAbstractSpecification, { self.0.format(f) })
    }
}

impl<'arena> Format<'arena> for TraitUseConcreteSpecification<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseConcreteSpecification, {
            print_block_of_nodes(f, &self.left_brace, &self.adaptations, &self.right_brace, false)
        })
    }
}

impl<'arena> Format<'arena> for TraitUseAdaptation<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseAdaptation, {
            match self {
                TraitUseAdaptation::Precedence(a) => a.format(f),
                TraitUseAdaptation::Alias(a) => a.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for TraitUseMethodReference<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseMethodReference, {
            match self {
                TraitUseMethodReference::Identifier(m) => m.format(f),
                TraitUseMethodReference::Absolute(m) => m.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for TraitUseAbsoluteMethodReference<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseAbsoluteMethodReference, {
            Document::Group(Group::new(vec_in![f.arena;
                self.trait_name.format(f),
                Document::String(b"::"),
                self.method_name.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for TraitUsePrecedenceAdaptation<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUsePrecedenceAdaptation, {
            let mut contents = vec_in![f.arena; self.method_reference.format(f), Document::space(), self.insteadof.format(f), Document::space()];

            contents.extend(Document::join(
                f.arena,
                self.trait_names.iter().map(|trait_name| trait_name.format(f)),
                Separator::CommaSpace,
            ));
            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for TraitUseAliasAdaptation<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TraitUseAliasAdaptation, {
            let mut parts = vec_in![f.arena; self.method_reference.format(f), Document::space(), self.r#as.format(f)];

            if let Some(v) = &self.modifier {
                parts.push(Document::space());
                parts.push(v.format(f));
            }

            if let Some(a) = &self.alias {
                parts.push(Document::space());
                parts.push(a.format(f));
            }

            parts.push(self.terminator.format(f));

            Document::Group(Group::new(parts))
        })
    }
}

fn clause_separator<'arena>(f: &FormatterState<'_, 'arena>, prev_block_span: Span) -> Document<'arena> {
    if f.settings.following_clause_on_newline
        || f.is_followed_by_comment_on_next_line(prev_block_span)
        || f.has_same_line_trailing_comment(prev_block_span)
    {
        Document::Line(Line::hard())
    } else {
        Document::space()
    }
}

fn print_eq_assignment<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    node: AssignmentLikeNode<'arena>,
    lhs: Document<'arena>,
    value: &'arena Expression<'arena>,
) -> Document<'arena> {
    let alignment = f.alignment_context();

    print_assignment_with_alignment(f, node, lhs, Document::String(b"="), value, alignment)
}

impl<'arena> Format<'arena> for ClassLikeConstant<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassLikeConstant, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            if !self.modifiers.is_empty() {
                contents.extend(print_modifiers(f, &self.modifiers));
                contents.push(Document::space());
            }

            contents.push(self.r#const.format(f));
            if let Some(h) = &self.hint {
                contents.push(Document::space());
                contents.push(h.format(f));
            }

            push_comma_separated_items(f, &mut contents, self.items.as_slice());

            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for ClassLikeConstantItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassLikeConstantItem, {
            let lhs = self.name.format(f);

            print_eq_assignment(f, AssignmentLikeNode::ClassLikeConstantItem(self), lhs, self.value)
        })
    }
}

impl<'arena> Format<'arena> for EnumCase<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EnumCase, {
            let mut parts = vec_in![f.arena];
            for attribute_list in &self.attribute_lists {
                parts.push(attribute_list.format(f));
                parts.push(Document::Line(Line::hard()));
            }

            if !self.modifiers.is_empty() {
                parts.extend(print_modifiers(f, &self.modifiers));
                parts.push(Document::space());
            }

            parts.push(self.case.format(f));
            parts.push(Document::space());
            parts.push(self.item.format(f));
            parts.push(match &self.body {
                EnumCaseBody::Terminator(terminator) => terminator.format(f),
                EnumCaseBody::Members(members) => {
                    print_class_like_body(f, &members.left_brace, &members.members, &members.right_brace, None)
                }
            });

            Document::Group(Group::new(parts))
        })
    }
}

impl<'arena> Format<'arena> for EnumCaseItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EnumCaseItem, {
            match self {
                EnumCaseItem::Unit(c) => c.format(f),
                EnumCaseItem::Backed(c) => c.format(f),
                EnumCaseItem::Data(c) => c.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for EnumCaseUnitItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EnumCaseUnitItem, { self.name.format(f) })
    }
}

impl<'arena> Format<'arena> for EnumCaseDataItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EnumCaseDataItem, {
            let mut parts = vec_in![f.arena; self.name.format(f), self.parameter_list.format(f)];
            if let Some(backing) = &self.backing {
                parts.push(Document::String(b" = "));
                parts.push(backing.value.format(f));
            }

            Document::Array(parts)
        })
    }
}

impl<'arena> Format<'arena> for EnumCaseBackedItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EnumCaseBackedItem, {
            let lhs = self.name.format(f);

            print_eq_assignment(f, AssignmentLikeNode::EnumCaseBackedItem(self), lhs, self.value)
        })
    }
}

impl<'arena> Format<'arena> for Property<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Property, {
            match self {
                Property::Plain(p) => p.format(f),
                Property::Hooked(p) => p.format(f),
                Property::Computed(p) => p.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PlainProperty<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PlainProperty, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            contents.extend(print_modifiers(f, &self.modifiers));
            let mut should_add_space = !self.modifiers.is_empty();
            if let Some(var) = &self.var {
                if should_add_space {
                    contents.push(Document::space());
                }

                contents.push(var.format(f));
                should_add_space = true;
            }

            if let Some(h) = &self.hint {
                if should_add_space {
                    contents.push(Document::space());
                }

                contents.push(h.format(f));

                // Add type padding for alignment if in an alignment context
                if let Some(alignment) = f.alignment_context()
                    && alignment.type_padding > 0
                {
                    contents.push(Document::String(utils::spaces(f.arena, alignment.type_padding)));
                }

                should_add_space = true;
            }

            if self.items.len() == 1 {
                if should_add_space {
                    contents.push(Document::space());
                }

                contents.push(self.items.as_slice()[0].format(f));
            } else if !self.items.is_empty() {
                let mut items = Document::join(f.arena, self.items.iter().map(|v| v.format(f)), Separator::CommaLine);

                if should_add_space {
                    items.insert(0, Document::Line(Line::default()));
                    contents.push(Document::Indent(items));
                    contents.push(Document::Line(Line::soft()));
                } else {
                    // we don't have any modifiers, so we don't need to indent, or add a line
                    contents.extend(items);
                }
            }

            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for HookedProperty<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, HookedProperty, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            contents.extend(print_modifiers(f, &self.modifiers));
            let mut should_add_space = !self.modifiers.is_empty();
            if let Some(var) = &self.var {
                if should_add_space {
                    contents.push(Document::space());
                }

                contents.push(var.format(f));
                should_add_space = true;
            }

            if let Some(h) = &self.hint {
                if should_add_space {
                    contents.push(Document::space());
                }

                contents.push(h.format(f));
                should_add_space = true;
            }

            if should_add_space {
                contents.push(Document::space());
            }

            contents.push(self.item.format(f));
            contents.push(Document::space());
            contents.push(self.hook_list.format(f));
            if let Some(behaviors) = &self.behaviors {
                contents.push(Document::space());
                contents.push(behaviors.format(f));
            }
            if let Some(initial_value) = &self.initial_value {
                contents.push(Document::space());
                contents.push(initial_value.format(f));
            }

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for PropertyItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyItem, {
            match self {
                PropertyItem::Abstract(p) => p.format(f),
                PropertyItem::Concrete(p) => p.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PropertyAbstractItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyAbstractItem, { self.variable.format(f) })
    }
}

impl<'arena> Format<'arena> for PropertyConcreteItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyConcreteItem, {
            let lhs = self.variable.format(f);

            print_eq_assignment(f, AssignmentLikeNode::PropertyConcreteItem(self), lhs, self.value)
        })
    }
}

impl<'arena> Format<'arena> for Keyword<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Keyword, { Document::String(print_lowercase_keyword(f, self.value)) })
    }
}

impl<'arena> Format<'arena> for Terminator<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Terminator, {
            match self {
                Terminator::Semicolon(_) | Terminator::TagPair(_, _) => Document::String(b";"),
                Terminator::ClosingTag(t) => {
                    Document::Array(vec_in![f.arena; Document::Space(Space::soft()), t.format(f)])
                }
                Terminator::Missing(_) if f.sharp => Document::empty(),
                #[allow(clippy::unreachable)]
                Terminator::Missing(span) => {
                    unreachable!("Syntax error: a terminator was expected but missing at {:#?}", span)
                }
            }
        })
    }
}

/// Returns the document that terminates a statement whose member access chain received
/// the dangling-semicolon treatment (`method_chain_semicolon_on_next_line`).
///
/// A closing-tag terminator must survive the replacement: dropping it would turn any
/// inline HTML following the statement into PHP code.
fn member_chain_dangling_semicolon<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    terminator: &'arena Terminator<'arena>,
) -> Document<'arena> {
    match terminator {
        Terminator::ClosingTag(closing_tag) => Document::Array(vec_in![f.arena;
            Document::Line(Line::hard()),
            Document::String(b";"),
            Document::Line(Line::hard()),
            closing_tag.format(f),
        ]),
        _ => Document::Array(vec_in![f.arena;
            Document::Line(Line::hard()),
            Document::String(b";"),
        ]),
    }
}

impl<'arena> Format<'arena> for ExpressionStatement<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ExpressionStatement, {
            let expression = self.expression.format(f);
            let terminator = self.terminator.format(f);
            if let Some(chain_group_id) = f.take_member_access_chain_group_id()
                && f.settings.method_chain_semicolon_on_next_line
            {
                let semicolon = member_chain_dangling_semicolon(f, &self.terminator);

                Document::Array(vec_in![f.arena;
                    expression,
                    Document::IfBreak(
                        IfBreak::new(
                            f.arena,
                            semicolon,
                            terminator,
                        )
                        .with_id(chain_group_id),
                    ),
                ])
            } else {
                Document::Array(vec_in![f.arena; expression, terminator])
            }
        })
    }
}

impl<'arena> Format<'arena> for Extends<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Extends, {
            let keyword = self.extends.format(f);

            print_inheritance_clause(f, keyword, &self.types)
        })
    }
}

impl<'arena> Format<'arena> for Implements<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Implements, {
            let keyword = self.implements.format(f);

            print_inheritance_clause(f, keyword, &self.types)
        })
    }
}

impl<'arena> Format<'arena> for ClassLikeMember<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClassLikeMember, {
            match self {
                ClassLikeMember::TraitUse(m) => m.format(f),
                ClassLikeMember::Constant(m) => m.format(f),
                ClassLikeMember::Property(m) => m.format(f),
                ClassLikeMember::EnumCase(m) => m.format(f),
                ClassLikeMember::Method(m) => m.format(f),
                ClassLikeMember::Operator(m) => m.format(f),
                ClassLikeMember::Indexer(m) => m.format(f),
                ClassLikeMember::Law(m) => m.format(f),
                ClassLikeMember::NamedConstructor(m) => m.format(f),
                ClassLikeMember::Extension(m) => m.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for Interface<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Interface, {
            let mut attributes = vec_in![f.arena];
            for attribute_list in &self.attribute_lists {
                attributes.push(attribute_list.format(f));
                attributes.push(Document::Line(Line::hard()));
            }

            let mut signature = print_modifiers(f, &self.modifiers);
            if !signature.is_empty() {
                signature.push(Document::space());
            }
            if let Some(sealed) = &self.sealed {
                signature.push(sealed.format(f));
                signature.push(Document::space());
            }
            signature.push(self.interface.format(f));
            signature.push(Document::space());
            signature.push(self.name.format(f));
            if let Some(type_parameters) = &self.type_parameters {
                signature.push(type_parameters.format(f));
            }
            if let Some(e) = &self.extends {
                signature.push(Document::space());
                signature.push(e.format(f));
            }
            if let Some(inheritance) = &self.inheritance {
                signature.push(Document::space());
                signature.push(inheritance.format(f));
            }

            Document::Group(Group::new(vec_in![f.arena;
                Document::Group(Group::new(attributes)),
                Document::Group(Group::new(signature)),
                print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, None),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for EnumBackingTypeHint<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EnumBackingTypeHint, {
            Document::Group(Group::new(vec_in![f.arena;
                format_token(f, self.colon, b":"),
                Document::space(),
                self.hint.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Class<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Class, {
            let attributes = misc::print_attribute_list_sequence(f, &self.attribute_lists);
            let mut signature = print_modifiers(f, &self.modifiers);
            if !signature.is_empty() {
                signature.push(Document::space());
            }

            signature.push(self.class.format(f));
            signature.push(Document::space());
            signature.push(self.name.format(f));

            if let Some(type_parameters) = &self.type_parameters {
                signature.push(type_parameters.format(f));
            }

            if let Some(e) = &self.extends {
                signature.push(Document::space());
                signature.push(e.format(f));
            }

            if let Some(i) = &self.implements {
                signature.push(Document::space());
                signature.push(i.format(f));
            }

            if let Some(inheritance) = &self.inheritance {
                signature.push(Document::space());
                signature.push(inheritance.format(f));
            }

            let class = Document::Group(Group::new(vec_in![f.arena;
                Document::Group(Group::new(signature)),
                print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, None),
            ]));

            if let Some(attributes) = attributes {
                Document::Array(vec_in![f.arena; attributes, Document::Line(Line::hard()), class])
            } else {
                class
            }
        })
    }
}

impl<'arena> Format<'arena> for Trait<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Trait, {
            let mut attributes = vec_in![f.arena];
            for attribute_list in &self.attribute_lists {
                attributes.push(attribute_list.format(f));
                attributes.push(Document::Line(Line::hard()));
            }

            let mut signature = print_modifiers(f, &self.modifiers);
            if !signature.is_empty() {
                signature.push(Document::space());
            }
            signature.push(self.r#trait.format(f));
            signature.push(Document::space());
            signature.push(self.name.format(f));

            Document::Group(Group::new(vec_in![f.arena;
                Document::Group(Group::new(attributes)),
                Document::Group(Group::new(signature)),
                print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, None),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Enum<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Enum, {
            let mut attributes = vec_in![f.arena];
            for attribute_list in &self.attribute_lists {
                attributes.push(attribute_list.format(f));
                attributes.push(Document::Line(Line::hard()));
            }

            let mut signature = print_modifiers(f, &self.modifiers);
            if !signature.is_empty() {
                signature.push(Document::space());
            }
            signature.push(self.r#enum.format(f));
            signature.push(Document::space());
            signature.push(self.name.format(f));
            if let Some(type_parameters) = &self.type_parameters {
                signature.push(type_parameters.format(f));
            }
            if let Some(backing_type_hint) = &self.backing_type_hint {
                if f.sharp {
                    signature.push(Document::space());
                }
                signature.push(backing_type_hint.format(f));
            }
            if let Some(i) = &self.implements {
                signature.push(Document::space());
                signature.push(i.format(f));
            }
            if let Some(inheritance) = &self.inheritance {
                if self.backing_type_hint.is_none() {
                    signature.push(Document::space());
                }
                signature.push(inheritance.format(f));
            }

            Document::Group(Group::new(vec_in![f.arena;
                Document::Group(Group::new(attributes)),
                Document::Group(Group::new(signature)),
                print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, None),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Return<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Return, {
            let mut contents = vec_in![f.arena; self.r#return.format(f)];

            if let Some(value) = &self.value {
                contents.push(Document::space());
                contents.push(format_return_value(f, value));
            }

            let terminator = self.terminator.format(f);

            if let Some(chain_group_id) = f.take_member_access_chain_group_id()
                && f.settings.method_chain_semicolon_on_next_line
            {
                let semicolon = member_chain_dangling_semicolon(f, &self.terminator);
                contents.push(Document::IfBreak(IfBreak::new(f.arena, semicolon, terminator).with_id(chain_group_id)));

                Document::Group(Group::new(contents).with_id(chain_group_id))
            } else {
                contents.push(terminator);

                Document::Group(Group::new(contents))
            }
        })
    }
}

impl<'arena> Format<'arena> for Block<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Block, { block::print_block(f, &self.left_brace, &self.statements, &self.right_brace) })
    }
}

impl<'arena> Format<'arena> for Echo<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Echo, {
            let echo_keyword = self.echo.format(f);

            let values_group_id = f.next_id();
            let values_group = Document::Group(
                Group::new(Document::join(f.arena, self.values.iter().map(|v| v.format(f)), Separator::CommaLine))
                    .with_id(values_group_id),
            );

            let mut contents = vec_in![f.arena;
                echo_keyword,
                Document::IndentIfBreak(IndentIfBreak::new(values_group_id, vec_in![f.arena;
                    Document::Line(Line::default()),
                    values_group
                ])),
            ];

            // A closing tag terminates the statement *and* leaves PHP mode, so it reads as the end
            // of the block and gets its own line; a semicolon belongs to the last value.
            if !matches!(self.terminator, Terminator::Semicolon(_)) {
                contents.push(Document::Line(Line::soft()));
            }

            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for EchoTag<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, EchoTag, {
            if self.values.len() == 1
                && let Some(expression) = self.values.first()
            {
                // Single expression: inline as `<?= expr ?>`
                Document::Group(Group::new(vec_in![f.arena;
                    Document::String(b"<?="),
                    Document::space(),
                    expression.format(f),
                    self.terminator.format(f),
                ]))
            } else {
                let values_group_id = f.next_id();
                let values_group = Document::Group(
                    Group::new(Document::join(f.arena, self.values.iter().map(|v| v.format(f)), Separator::CommaLine))
                        .with_id(values_group_id),
                );

                Document::Group(Group::new(vec_in![f.arena;
                    Document::String(b"<?="),
                    Document::IndentIfBreak(IndentIfBreak::new(values_group_id, vec_in![f.arena;
                        Document::Line(Line::default()),
                        values_group
                    ])),
                    Document::Line(Line::soft()),
                    self.terminator.format(f),
                ]))
            }
        })
    }
}

impl<'arena> Format<'arena> for ConstantItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ConstantItem, {
            let lhs = self.name.format(f);

            print_eq_assignment(f, AssignmentLikeNode::ConstantItem(self), lhs, self.value)
        })
    }
}

impl<'arena> Format<'arena> for Constant<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Constant, {
            let mut contents = vec_in![f.arena];

            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            contents.push(self.r#const.format(f));
            push_comma_separated_items(f, &mut contents, self.items.as_slice());

            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Attribute<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Attribute, { print_call_like_node(f, CallLikeNode::Attribute(self)) })
    }
}

impl<'arena> Format<'arena> for Hint<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Hint, {
            match self {
                Hint::Identifier(identifier) => identifier.format(f),
                Hint::Parenthesized(parenthesized_hint) => Document::Array(vec_in![f.arena;
                    format_token(f, parenthesized_hint.left_parenthesis, b"("),
                    parenthesized_hint.hint.format(f),
                    format_token(f, parenthesized_hint.right_parenthesis, b")"),
                ]),
                Hint::Null(_)
                | Hint::True(_)
                | Hint::False(_)
                | Hint::Array(_)
                | Hint::Callable(_)
                | Hint::Static(_)
                | Hint::Self_(_)
                | Hint::Parent(_)
                | Hint::Void(_)
                | Hint::Never(_)
                | Hint::Float(_)
                | Hint::Bool(_)
                | Hint::Integer(_)
                | Hint::String(_)
                | Hint::Object(_)
                | Hint::Mixed(_)
                | Hint::Iterable(_)
                    if f.sharp =>
                {
                    let span = self.span();

                    Document::String(f.get_source_slice(span.start.offset, span.end.offset))
                }
                Hint::Nullable(nullable_hint) if f.sharp => Document::Array(vec_in![f.arena;
                    nullable_hint.hint.format(f),
                    format_token(f, nullable_hint.question_mark, b"?"),
                ]),
                Hint::Intersection(intersection_hint) if f.sharp => Document::Array(vec_in![f.arena;
                    intersection_hint.left.format(f),
                    Document::space(),
                    format_token(f, intersection_hint.ampersand, b"&"),
                    Document::space(),
                    intersection_hint.right.format(f),
                ]),
                Hint::Union(union_hint) if f.sharp => Document::Array(vec_in![f.arena;
                    union_hint.left.format(f),
                    format_token(f, union_hint.pipe, b"|"),
                    union_hint.right.format(f),
                ]),
                Hint::Nullable(nullable_hint) => {
                    // If the nullable type is nested inside another type hint,
                    // we cannot use `?` syntax.
                    let force_long_syntax = matches!(f.parent_node(), Node::Hint(_))
                        || (matches!(
                            nullable_hint.hint,
                            Hint::Nullable(_) | Hint::Union(_) | Hint::Intersection(_) | Hint::Parenthesized(_)
                        ));

                    if !force_long_syntax && f.settings.null_type_hint.is_question() {
                        Document::Array(vec_in![f.arena; Document::String(b"?"), nullable_hint.hint.format(f)])
                    } else if f.settings.null_type_hint.is_null_pipe_last() {
                        Document::Array(vec_in![f.arena;
                            nullable_hint.hint.format(f),
                            Document::String(b"|"),
                            Document::String(b"null"),
                        ])
                    } else {
                        Document::Array(vec_in![f.arena;
                            Document::String(b"null"),
                            Document::String(b"|"),
                            nullable_hint.hint.format(f),
                        ])
                    }
                }
                Hint::Union(union_hint) => {
                    let force_long_syntax = matches!(f.parent_node(), Node::Hint(_))
                        || matches!(
                            union_hint.left,
                            Hint::Nullable(_) | Hint::Union(_) | Hint::Intersection(_) | Hint::Parenthesized(_)
                        )
                        || matches!(
                            union_hint.right,
                            Hint::Nullable(_) | Hint::Union(_) | Hint::Intersection(_) | Hint::Parenthesized(_)
                        );

                    let use_short_syntax = !force_long_syntax
                        && f.settings.null_type_hint.is_question()
                        && (matches!(union_hint.left, Hint::Null(_)) || matches!(union_hint.right, Hint::Null(_)));

                    if use_short_syntax {
                        let non_null_hint =
                            if matches!(union_hint.left, Hint::Null(_)) { &union_hint.right } else { &union_hint.left };

                        Document::Array(vec_in![f.arena;
                            Document::String(b"?"),
                            non_null_hint.format(f),
                        ])
                    } else if (f.settings.null_type_hint.is_null_pipe_last()
                        || f.settings.null_type_hint.is_question())
                        // Only reorder at top-level unions; nested unions are handled by the top-level's tree traversal.
                        && !matches!(f.parent_node(), Node::Hint(Hint::Union(_)))
                        && union_needs_null_reorder(self)
                    {
                        let mut docs = Vec::new_in(f.arena);
                        format_union_non_null_leaves(f, self, &mut docs);
                        docs.push(Document::String(b"|"));
                        docs.push(Document::String(b"null"));
                        Document::Array(docs)
                    } else {
                        Document::Array(vec_in![f.arena;
                            union_hint.left.format(f),
                            format_token(f, union_hint.pipe, b"|"),
                            union_hint.right.format(f),
                        ])
                    }
                }
                Hint::Intersection(intersection_hint) => Document::Array(vec_in![f.arena;
                    intersection_hint.left.format(f),
                    format_token(f, intersection_hint.ampersand, b"&"),
                    intersection_hint.right.format(f),
                ]),
                Hint::Null(_) => Document::String(b"null"),
                Hint::True(_) => Document::String(b"true"),
                Hint::False(_) => Document::String(b"false"),
                Hint::Array(_) => Document::String(b"array"),
                Hint::Callable(_) => Document::String(b"callable"),
                Hint::Static(_) => Document::String(b"static"),
                Hint::Self_(_) => Document::String(b"self"),
                Hint::Parent(_) => Document::String(b"parent"),
                Hint::Void(_) => Document::String(b"void"),
                Hint::Never(_) => Document::String(b"never"),
                Hint::Float(_) => Document::String(b"float"),
                Hint::Bool(_) => Document::String(b"bool"),
                Hint::Integer(_) => Document::String(b"int"),
                Hint::String(_) => Document::String(b"string"),
                Hint::Object(_) => Document::String(b"object"),
                Hint::Mixed(_) => Document::String(b"mixed"),
                Hint::Iterable(_) => Document::String(b"iterable"),
                Hint::Generic(generic) => {
                    let mut parts = vec_in![f.arena; generic.name.format(f), generic.type_arguments.format(f)];
                    if let Some(case) = &generic.case {
                        parts.push(Document::String(b"."));
                        parts.push(case.format(f));
                    }

                    Document::Array(parts)
                }
                Hint::Function(function) => {
                    let keyword = function.function.format(f);
                    let less_than = format_token(f, function.less_than, b"<");
                    let return_type = function.return_type.format(f);
                    let left_parenthesis = format_token(f, function.left_parenthesis, b"(");
                    let parameters =
                        function.parameters.iter().map(|parameter| parameter.format(f)).collect::<std::vec::Vec<_>>();
                    let right_parenthesis = format_token(f, function.right_parenthesis, b")");
                    let mut parts = vec_in![f.arena;
                        keyword,
                        less_than,
                        return_type,
                        misc::print_delimited(f, left_parenthesis, parameters, right_parenthesis),
                    ];
                    if let Some(uses) = &function.uses {
                        parts.push(Document::space());
                        parts.push(uses.format(f));
                    }
                    parts.push(format_token(f, function.greater_than, b">"));

                    Document::Array(parts)
                }
                Hint::Tuple(tuple) => {
                    let left_bracket = format_token(f, tuple.left_bracket, b"[");
                    let elements = tuple.elements.iter().map(|element| element.format(f)).collect::<std::vec::Vec<_>>();
                    let right_bracket = format_token(f, tuple.right_bracket, b"]");

                    misc::print_delimited(f, left_bracket, elements, right_bracket)
                }
                Hint::Readonly(readonly) => Document::Array(
                    vec_in![f.arena; readonly.readonly.format(f), Document::space(), readonly.hint.format(f)],
                ),
                Hint::KeyOf(key_of) => {
                    Document::Array(vec_in![f.arena; key_of.keyof.format(f), Document::space(), key_of.hint.format(f)])
                }
            }
        })
    }
}

impl<'arena> Format<'arena> for TupleElementHint<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TupleElementHint, {
            match &self.name {
                Some(name) => Document::Array(vec_in![f.arena; self.hint.format(f), Document::space(), name.format(f)]),
                None => self.hint.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for TypeArgumentList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypeArgumentList, {
            let less_than = format_token(f, self.less_than, b"<");
            let arguments = self.arguments.iter().map(|argument| argument.format(f)).collect::<std::vec::Vec<_>>();
            let greater_than = format_token(f, self.greater_than, b">");

            misc::print_delimited(f, less_than, arguments, greater_than)
        })
    }
}

impl<'arena> Format<'arena> for TypeParameterList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypeParameterList, {
            if self.parameters.is_empty() {
                return Document::String(b"<>");
            }

            let less_than = format_token(f, self.less_than, b"<");
            let parameters = self.parameters.iter().map(|parameter| parameter.format(f)).collect::<std::vec::Vec<_>>();
            let greater_than = format_token(f, self.greater_than, b">");

            misc::print_delimited(f, less_than, parameters, greater_than)
        })
    }
}

impl<'arena> Format<'arena> for TypeParameter<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypeParameter, {
            let mut parts = vec_in![f.arena];
            if let Some(variance) = &self.variance {
                parts.push(variance.format(f));
                parts.push(Document::space());
            }
            parts.push(self.name.format(f));
            if let Some(bound) = &self.bound {
                parts.push(Document::space());
                parts.push(bound.format(f));
            }

            Document::Array(parts)
        })
    }
}

impl<'arena> Format<'arena> for TypeParameterBound<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TypeParameterBound, {
            Document::Array(vec_in![f.arena;
                format_token(f, self.colon, b":"),
                Document::space(),
                self.hint.format(f),
            ])
        })
    }
}

impl<'arena> Format<'arena> for Uses<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Uses, {
            let keyword = self.uses.format(f);
            let names = Document::join(f.arena, self.names.iter().map(|name| name.format(f)), Separator::CommaSpace);

            Document::Array(vec_in![f.arena; keyword, Document::space(), Document::Array(names)])
        })
    }
}

impl<'arena> Format<'arena> for On<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, On, {
            let keyword = self.on.format(f);
            let events =
                Document::join(f.arena, self.events.iter().map(|event| event.format(f)), Separator::CommaSpace);

            Document::Array(vec_in![f.arena; keyword, Document::space(), Document::Array(events)])
        })
    }
}

impl<'arena> Format<'arena> for Inheritance<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Inheritance, {
            let colon_text = f.token(self.colon, b":");
            let colon = format_token(f, self.colon, colon_text);
            let types = Document::join(f.arena, self.types.iter().map(|hint| hint.format(f)), Separator::CommaSpace);

            Document::Array(vec_in![f.arena; colon, Document::space(), Document::Array(types)])
        })
    }
}

impl<'arena> Format<'arena> for PropertyBehaviorList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        {
            let via = format_token(f, self.via, b"via");
            let behaviors =
                Document::join(f.arena, self.behaviors.iter().map(|hint| hint.format(f)), Separator::CommaSpace);
            let mut parts = vec_in![f.arena; via, Document::space(), Document::Array(behaviors)];
            if let Some(semicolon) = self.semicolon {
                parts.push(format_token(f, semicolon, b";"));
            }

            Document::Array(parts)
        }
    }
}

impl<'arena> Format<'arena> for PropertyInitialValue<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        {
            Document::Group(Group::new(vec_in![f.arena;
                format_token(f, self.equals, b"="),
                Document::space(),
                self.value.format(f),
                format_token(f, self.semicolon, b";"),
            ]))
        }
    }
}

impl<'arena> Format<'arena> for ComputedProperty<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ComputedProperty, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            let modifiers = print_modifiers(f, &self.modifiers);
            if !modifiers.is_empty() {
                contents.extend(modifiers);
                contents.push(Document::space());
            }
            if let Some(hint) = &self.hint {
                contents.push(hint.format(f));
                contents.push(Document::space());
            }
            contents.push(self.variable.format(f));
            contents.push(Document::space());
            contents.push(self.body.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Struct<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Struct, {
            let attributes = misc::print_attribute_list_sequence(f, &self.attribute_lists);
            let mut signature = print_modifiers(f, &self.modifiers);
            if !signature.is_empty() {
                signature.push(Document::space());
            }
            signature.push(self.r#struct.format(f));
            signature.push(Document::space());
            signature.push(self.name.format(f));
            if let Some(type_parameters) = &self.type_parameters {
                signature.push(type_parameters.format(f));
            }
            if let Some(backing_type_hint) = &self.backing_type_hint {
                signature.push(Document::space());
                signature.push(backing_type_hint.format(f));
            }
            if let Some(inheritance) = &self.inheritance {
                if self.backing_type_hint.is_none() {
                    signature.push(Document::space());
                }
                signature.push(inheritance.format(f));
            }

            let class = Document::Group(Group::new(vec_in![f.arena;
                Document::Group(Group::new(signature)),
                print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, None),
            ]));

            if let Some(attributes) = attributes {
                Document::Array(vec_in![f.arena; attributes, Document::Line(Line::hard()), class])
            } else {
                class
            }
        })
    }
}

impl<'arena> Format<'arena> for Event<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Event, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            let modifiers = print_modifiers(f, &self.modifiers);
            if !modifiers.is_empty() {
                contents.extend(modifiers);
                contents.push(Document::space());
            }
            contents.push(self.event.format(f));
            contents.push(Document::space());
            contents.push(self.name.format(f));
            if let Some(type_parameters) = &self.type_parameters {
                contents.push(type_parameters.format(f));
            }
            contents.push(self.parameter_list.format(f));
            if let Some(inheritance) = &self.inheritance {
                contents.push(Document::space());
                contents.push(inheritance.format(f));
            }
            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Emit<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Emit, {
            Document::Group(Group::new(vec_in![f.arena;
                match &self.r#await {
                    Some(r#await) => Document::Array(vec_in![f.arena; r#await.format(f), Document::space()]),
                    None => Document::empty(),
                },
                self.emit.format(f),
                Document::space(),
                self.value.format(f),
                self.terminator.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Extern<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Extern, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = misc::print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            contents.push(self.r#extern.format(f));
            if let Some(event) = &self.event {
                contents.push(Document::space());
                contents.push(event.format(f));
            }
            if let Some(namespace) = &self.namespace {
                contents.push(Document::space());
                contents.push(namespace.format(f));
            }
            if let Some(hint) = &self.return_type_hint {
                contents.push(Document::space());
                contents.push(hint.format(f));
            }
            contents.push(Document::space());
            contents.push(self.target.format(f));
            if let Some(type_parameters) = &self.type_parameters {
                contents.push(type_parameters.format(f));
            }
            if let Some(member) = &self.member {
                contents.push(Document::String(b"."));
                contents.push(member.format(f));
            }
            if let Some(parameters) = &self.parameter_list {
                contents.push(parameters.format(f));
            }
            if let Some(namespaced) = &self.namespaced {
                contents.push(Document::space());
                contents.push(namespaced.r#for.format(f));
                contents.push(Document::space());
                contents.push(namespaced.name.format(f));
            }
            if let Some(uses) = &self.uses {
                contents.push(Document::space());
                contents.push(uses.format(f));
            }
            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for LocalDeclaration<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LocalDeclaration, {
            let mut contents = vec_in![f.arena];
            if let Some(keyword) = &self.keyword {
                contents.push(keyword.format(f));
                contents.push(Document::space());
            }
            if let Some(hint) = &self.hint {
                contents.push(hint.format(f));
                contents.push(Document::space());
            }
            contents.push(self.target.format(f));
            contents.push(Document::space());
            contents.push(format_token(f, self.equals, b"="));
            contents.push(Document::Group(Group::new(vec_in![f.arena;
                Document::Indent(vec_in![f.arena; Document::Line(Line::default()), self.value.format(f)]),
            ])));
            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for LocalTarget<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LocalTarget, {
            match self {
                LocalTarget::Name(name) => name.format(f),
                LocalTarget::Unpack(unpack) => unpack.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for LocalUnpack<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, LocalUnpack, {
            let left = format_token(f, self.left_bracket, b"[");
            let names = Document::join(f.arena, self.names.iter().map(|name| name.format(f)), Separator::CommaSpace);
            let right = format_token(f, self.right_bracket, b"]");

            Document::Array(vec_in![f.arena; left, Document::Array(names), right])
        })
    }
}

impl<'arena> Format<'arena> for Module<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Module, {
            let mut contents = vec_in![f.arena; self.module.format(f)];
            if let Some(parent) = &self.parent {
                contents.push(Document::space());
                contents.push(parent.format(f));
            }
            contents.push(Document::Line(Line::hard()));
            contents.push(format_token(f, self.left_brace, b"{"));
            if !self.members.is_empty() {
                let mut members = vec_in![f.arena; Document::Line(Line::hard())];
                let count = self.members.len();
                for (index, member) in self.members.iter().enumerate() {
                    members.push(member.format(f));
                    if index + 1 < count {
                        members.push(Document::Line(Line::hard()));
                        if f.is_next_line_empty_after_index(member.span().end.offset) {
                            members.push(Document::Line(Line::hard()));
                        }
                    }
                }
                contents.push(Document::Indent(members));
                contents.push(Document::Line(Line::hard()));
            }
            contents.push(format_token(f, self.right_brace, b"}"));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for ModuleParent<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ModuleParent, {
            Document::Array(vec_in![f.arena; format_token(f, self.colon, b":"), Document::space(), self.name.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for ModuleMember<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ModuleMember, {
            match self {
                ModuleMember::Imports(member) => member.format(f),
                ModuleMember::Law(member) => member.format(f),
                ModuleMember::Binding(member) => member.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for Imports<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Imports, {
            let keyword = self.imports.format(f);
            let namespaces =
                Document::join(f.arena, self.namespaces.iter().map(|name| name.format(f)), Separator::CommaSpace);

            Document::Group(Group::new(vec_in![f.arena;
                keyword,
                Document::space(),
                Document::Array(namespaces),
                self.terminator.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Binding<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Binding, {
            let mut contents = vec_in![f.arena; self.lifetime.format(f), Document::space(), self.service.format(f)];
            if let Some(parameters) = &self.parameter_list {
                contents.push(parameters.format(f));
            }
            if let Some(target) = &self.target {
                contents.push(Document::space());
                contents.push(target.format(f));
            }
            contents.push(Document::space());
            contents.push(format_token(f, self.equals, b"="));
            contents.push(Document::space());
            contents.push(self.value.format(f));
            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for BindingTarget<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, BindingTarget, {
            Document::Array(vec_in![f.arena; self.r#for.format(f), Document::space(), self.class.format(f)])
        })
    }
}

impl<'arena> Format<'arena> for BindingValue<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, BindingValue, {
            match self {
                BindingValue::Class(class) => class.format(f),
                BindingValue::Classes(classes) => classes.format(f),
                BindingValue::Expression(expression) => expression.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for BindingClasses<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, BindingClasses, {
            let left = format_token(f, self.left_bracket, b"[");
            let classes = self.classes.iter().map(|class| class.format(f)).collect::<std::vec::Vec<_>>();
            let right = format_token(f, self.right_bracket, b"]");

            misc::print_delimited(f, left, classes, right)
        })
    }
}

impl<'arena> Format<'arena> for Modifier<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Modifier, {
            match self {
                Modifier::Static(keyword) => keyword.format(f),
                Modifier::Final(keyword) => keyword.format(f),
                Modifier::Abstract(keyword) => keyword.format(f),
                Modifier::Readonly(keyword) => keyword.format(f),
                Modifier::Public(keyword) => keyword.format(f),
                Modifier::Protected(keyword) => keyword.format(f),
                Modifier::Private(keyword) => keyword.format(f),
                Modifier::PrivateSet(keyword) => keyword.format(f),
                Modifier::ProtectedSet(keyword) => keyword.format(f),
                Modifier::PublicSet(keyword) => keyword.format(f),
                Modifier::Virtual(keyword) => keyword.format(f),
                Modifier::Override(keyword) => keyword.format(f),
                Modifier::Required(keyword) => keyword.format(f),
                Modifier::Extern(keyword) => keyword.format(f),
                Modifier::ExternC(keyword, abi) => {
                    Document::Array(vec_in![f.arena; keyword.format(f), Document::space(), abi.format(f)])
                }
                Modifier::Lazy(keyword) => keyword.format(f),
                Modifier::Late(keyword) => keyword.format(f),
                Modifier::Async(keyword) => keyword.format(f),
                Modifier::Internal(keyword) => keyword.format(f),
                Modifier::Effect(keyword) => keyword.format(f),
                Modifier::Synchronized(keyword) => keyword.format(f),
                Modifier::Ref(keyword) => keyword.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for AttributeList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, AttributeList, {
            let attributes_count = self.attributes.len();

            let sorted_attributes =
                if attributes_count > 1 && !matches!(f.settings.attributes_order, SortOrder::Preserve) {
                    let mut sorted: std::vec::Vec<&'arena Attribute<'arena>> = self.attributes.iter().collect();
                    misc::sort_attribute_refs(&mut sorted, f.settings.attributes_order);
                    Some(sorted)
                } else {
                    None
                };

            let preserve_break = f.settings.preserve_breaking_attribute_list
                && attributes_count >= 1
                && misc::has_new_line_in_range(
                    f.source_text,
                    self.hash_left_bracket.end.offset,
                    self.attributes.as_slice()[0].span().start.offset,
                );
            let should_inline = !preserve_break && attributes_count == 1;

            let mut contents = vec_in![f.arena; Document::String(if f.sharp { b"[" } else { b"#[" })];
            if let Some(trailing_comments) = f.print_trailing_comments(self.hash_left_bracket) {
                contents.push(trailing_comments);
            }

            if let Some(target) = &self.target {
                contents.push(target.name.format(f));
                contents.push(format_token(f, target.colon, b":"));
                contents.push(Document::space());
            }

            if should_inline {
                contents.push(self.attributes.as_slice()[0].format(f));
            } else {
                contents.push(Document::Indent({
                    let mut attributes = match &sorted_attributes {
                        Some(sorted) => Document::join(
                            f.arena,
                            sorted.iter().copied().map(|a| Document::Group(Group::new(vec_in![f.arena; a.format(f)]))),
                            Separator::CommaLine,
                        ),
                        None => Document::join(
                            f.arena,
                            self.attributes.iter().map(|a| Document::Group(Group::new(vec_in![f.arena; a.format(f)]))),
                            Separator::CommaLine,
                        ),
                    };

                    attributes.insert(0, Document::Line(Line::soft()));

                    attributes
                }));
            }

            if !should_inline {
                if f.settings.trailing_comma {
                    contents.push(Document::IfBreak(IfBreak::then(f.arena, Document::String(b","))));
                }

                contents.push(Document::Line(Line::soft()));
            }

            if let Some(leading_comments) = f.print_leading_comments(self.right_bracket) {
                contents.push(leading_comments);
            }

            contents.push(Document::String(b"]"));

            Document::Group(Group::new(contents).with_break_mode(if preserve_break {
                BreakMode::Preserve
            } else {
                BreakMode::Auto
            }))
        })
    }
}

impl<'arena> Format<'arena> for PropertyHookAbstractBody {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyHookAbstractBody, { Document::String(b";") })
    }
}

impl<'arena> Format<'arena> for PropertyHookConcreteBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyHookConcreteBody, {
            Document::Group(Group::new(vec_in![f.arena;
                Document::space(),
                match self {
                    PropertyHookConcreteBody::Block(b) => b.format(f),
                    PropertyHookConcreteBody::Expression(b) => b.format(f),
                },
            ]))
        })
    }
}

impl<'arena> Format<'arena> for PropertyHookConcreteExpressionBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyHookConcreteExpressionBody, {
            Document::Group(Group::new(vec_in![f.arena;
                Document::String(b"=>"),
                Document::space(),
                self.expression.format(f),
                Document::String(b";"),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for PropertyHookBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyHookBody, {
            match self {
                PropertyHookBody::Abstract(b) => b.format(f),
                PropertyHookBody::Concrete(b) => b.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for PropertyHook<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyHook, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            contents.extend(print_modifiers(f, &self.modifiers));
            if !self.modifiers.is_empty() {
                contents.push(Document::space());
            }

            if self.ampersand.is_some() {
                contents.push(Document::String(b"&"));
            }

            contents.push(self.name.format(f));
            if let Some(parameters) = &self.parameter_list {
                if f.settings.space_before_hook_parameter_list_parenthesis {
                    contents.push(Document::space());
                }

                contents.push(parameters.format(f));
            }

            contents.push(self.body.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for PropertyHookList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, PropertyHookList, {
            let can_inline = f.settings.inline_abstract_property_hooks
                && !self.hooks.is_empty()
                && self.hooks.iter().all(|hook| {
                    hook.attribute_lists.is_empty()
                        && hook.modifiers.is_empty()
                        && matches!(hook.body, PropertyHookBody::Abstract(_))
                });

            if can_inline {
                Document::Group(Group::new(vec_in![f.arena;
                    Document::String(b"{"),
                    f.print_trailing_comments(self.left_brace).unwrap_or_else(Document::empty),
                    Document::String(b" "),
                    Document::Array(Document::join(
                        f.arena,
                        self.hooks.iter().map(|hook| hook.format(f)),
                        Separator::Space,
                    )),
                    f.print_dangling_comments(self.span(), true).unwrap_or_else(Document::empty),
                    Document::String(b" "),
                    Document::String(b"}"),
                    f.print_trailing_comments(self.right_brace).unwrap_or_else(Document::empty),
                ]))
            } else {
                Document::Group(Group::new(vec_in![f.arena;
                    Document::String(b"{"),
                    f.print_trailing_comments(self.left_brace).unwrap_or_else(Document::empty),
                    if self.hooks.is_empty() {
                        Document::empty()
                    } else {
                        Document::Indent(vec_in![f.arena;
                            Document::Line(Line::hard()),
                            Document::Array(Document::join(
                                f.arena,
                                self.hooks.iter().map(|hook| hook.format(f)),
                                Separator::HardLine,
                            )),
                        ])
                    },
                    f.print_dangling_comments(self.span(), true).unwrap_or_else(|| {
                        if self.hooks.is_empty() { Document::empty() } else { Document::Line(Line::hard()) }
                    }),
                    Document::String(b"}"),
                    f.print_trailing_comments(self.right_brace).unwrap_or_else(Document::empty),
                ]))
            }
        })
    }
}

impl<'arena> Format<'arena> for FunctionLikeParameterDefaultValue<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FunctionLikeParameterDefaultValue, {
            Document::Group(Group::new(vec_in![f.arena; Document::String(b"= "), self.value.format(f)]))
        })
    }
}

impl<'arena> Format<'arena> for FunctionLikeParameter<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FunctionLikeParameter, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(
                    if f.settings.parameter_attribute_on_new_line
                        && let Some(list_id) = f.parameter_state.list_group_id
                    {
                        Document::IfBreak(
                            IfBreak::new(f.arena, Document::Line(Line::hard()), Document::Line(Line::default()))
                                .with_id(list_id),
                        )
                    } else {
                        Document::Line(Line::default())
                    },
                );
            }

            contents.extend(print_modifiers(f, &self.modifiers));
            if !self.modifiers.is_empty() {
                contents.push(Document::space());
            }

            if let Some(hint) = &self.hint {
                contents.push(hint.format(f));
                contents.push(Document::space());
            }

            if self.ampersand.is_some() {
                contents.push(Document::String(b"&"));
            }

            if self.ellipsis.is_some() {
                contents.push(Document::String(b"..."));
            }

            if let (Some(padding), Some(list_id)) =
                (f.parameter_state.variable_padding, f.parameter_state.list_group_id)
                && padding > 0
            {
                let spaces = Document::String(utils::spaces(f.arena, padding));
                contents.push(Document::IfBreak(IfBreak::new(f.arena, spaces, Document::empty()).with_id(list_id)));
            }

            contents.push(self.variable.format(f));
            if f.sharp {
                if let Some(hooks) = &self.hooks {
                    contents.push(Document::space());
                    contents.push(hooks.format(f));
                }
                if let Some(behaviors) = &self.behaviors {
                    contents.push(Document::space());
                    contents.push(behaviors.format(f));
                }
                if let Some(default_value) = &self.default_value {
                    contents.push(Document::space());
                    contents.push(default_value.format(f));
                }
            } else {
                if let Some(default_value) = &self.default_value {
                    contents.push(Document::space());
                    contents.push(default_value.format(f));
                }

                if let Some(hooks) = &self.hooks {
                    contents.push(Document::space());
                    contents.push(hooks.format(f));
                }
            }

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for FunctionLikeParameterList<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        if f.sharp && self.left_parenthesis.start.offset == self.left_parenthesis.end.offset {
            return self.parameters.as_slice()[0].format(f);
        }

        wrap!(f, self, FunctionLikeParameterList, { print_function_like_parameters(f, self) })
    }
}

impl<'arena> Format<'arena> for FunctionLikeReturnTypeHint<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, FunctionLikeReturnTypeHint, {
            match self.colon {
                Some(colon) => Document::Group(Group::new(vec_in![f.arena;
                    format_token(f, colon, b":"),
                    Document::space(),
                    self.hint.format(f),
                ])),
                None => self.hint.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for Try<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Try, {
            let mut parts = vec_in![f.arena; self.r#try.format(f), Document::space(), self.block.format(f)];

            let mut prev_block_span = self.block.span();
            for clause in &self.catch_clauses {
                parts.push(clause_separator(f, prev_block_span));
                parts.push(clause.format(f));
                prev_block_span = clause.block.span();
            }

            if let Some(clause) = &self.finally_clause {
                parts.push(clause_separator(f, prev_block_span));
                parts.push(clause.format(f));
            }

            Document::Group(Group::new(parts))
        })
    }
}

impl<'arena> Format<'arena> for TryCatchClause<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TryCatchClause, {
            let hint_group_id = f.next_id();

            Document::Group(Group::new(vec_in![f.arena;
                self.catch.format(f),
                Document::space(),
                format_token(f, self.left_parenthesis, b"("),
                Document::Group(Group::new(vec_in![f.arena;
                    Document::IndentIfBreak(IndentIfBreak::new(hint_group_id, {
                        let mut context = vec_in![f.arena; Document::Line(Line::soft())];

                        context.push(self.hint.format(f));
                        if let Some(variable) = &self.variable {
                            context.push(Document::space());
                            context.push(variable.format(f));
                        }

                        context
                    })),
                    Document::Line(Line::soft()),
                ]).with_id(hint_group_id)),
                format_token(f, self.right_parenthesis, b")"),
                Document::space(),
                self.block.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for TryFinallyClause<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, TryFinallyClause, {
            Document::Group(Group::new(
                vec_in![f.arena; self.finally.format(f), Document::space(), self.block.format(f)],
            ))
        })
    }
}

impl<'arena> Format<'arena> for Global<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Global, {
            let mut contents = vec_in![f.arena; self.global.format(f)];

            push_comma_separated_items(f, &mut contents, self.variables.as_slice());

            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for StaticAbstractItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, StaticAbstractItem, { self.variable.format(f) })
    }
}

impl<'arena> Format<'arena> for StaticConcreteItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, StaticConcreteItem, {
            Document::Group(Group::new(vec_in![f.arena;
                self.variable.format(f),
                Document::space(),
                Document::String(b"="),
                Document::space(),
                self.value.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for StaticItem<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, StaticItem, {
            match self {
                StaticItem::Abstract(i) => i.format(f),
                StaticItem::Concrete(i) => i.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for Static<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Static, {
            let mut contents = vec_in![f.arena; self.r#static.format(f)];

            push_comma_separated_items(f, &mut contents, self.items.as_slice());

            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Unset<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Unset, {
            let mut contents = vec_in![f.arena; self.unset.format(f), Document::String(b"(")];

            if !self.values.is_empty() {
                let mut values = Document::join(f.arena, self.values.iter().map(|v| v.format(f)), Separator::CommaLine);

                // `unset()` accepts a trailing comma since the same version as function calls (7.3)
                if f.trailing_comma_for(Feature::TrailingCommaInFunctionCalls) {
                    values.push(Document::IfBreak(IfBreak::then(f.arena, Document::String(b","))));
                }

                values.insert(0, Document::Line(Line::soft()));

                contents.push(Document::Indent(values));
                contents.push(Document::Line(Line::soft()));
            }

            contents.push(Document::String(b")"));
            contents.push(self.terminator.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Goto<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Goto, {
            Document::Group(Group::new(vec_in![f.arena;
                self.goto.format(f),
                Document::space(),
                self.label.format(f),
                self.terminator.format(f),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for Label<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Label, {
            Document::Group(Group::new(vec_in![f.arena; self.name.format(f), Document::String(b":")]))
        })
    }
}

impl<'arena> Format<'arena> for HaltCompiler<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        f.scripting_mode = false;
        f.halted_compilation = true;

        wrap!(f, self, HaltCompiler, {
            Document::Group(Group::new(vec_in![f.arena;
                self.halt_compiler.format(f),
                Document::String(b"("),
                Document::String(b")"),
                self.terminator.format(f),
            ]))
        })
    }
}

/// Returns `true` if the union tree contains `null` that is not already the rightmost leaf.
fn union_needs_null_reorder(hint: &Hint<'_>) -> bool {
    fn contains_null(hint: &Hint<'_>) -> bool {
        match hint {
            Hint::Null(_) => true,
            Hint::Union(u) => contains_null(u.left) || contains_null(u.right),
            _ => false,
        }
    }

    match hint {
        Hint::Union(u) => contains_null(u.left) || union_needs_null_reorder(u.right),
        _ => false,
    }
}

/// Formats all non-null leaves of a union tree directly into `docs`, skipping `null`.
fn format_union_non_null_leaves<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    hint: &'arena Hint<'arena>,
    docs: &mut Vec<'arena, Document<'arena>, LocalArena>,
) {
    match hint {
        Hint::Union(u) => {
            format_union_non_null_leaves(f, u.left, docs);
            format_union_non_null_leaves(f, u.right, docs);
        }
        Hint::Null(_) => {}
        leaf => {
            if !docs.is_empty() {
                docs.push(Document::String(b"|"));
            }
            docs.push(leaf.format(f));
        }
    }
}

fn format_token<'arena>(f: &mut FormatterState<'_, 'arena>, span: Span, token_value: &'arena [u8]) -> Document<'arena> {
    let leading = f.print_leading_comments(span);
    let trailing = f.print_trailing_comments(span);

    f.print_comments(leading, Document::String(token_value), trailing)
}

fn format_token_with_only_leading_comments<'arena>(
    f: &mut FormatterState<'_, 'arena>,
    span: Span,
    token_value: &'arena [u8],
) -> Document<'arena> {
    let leading = f.print_leading_comments(span);

    f.print_comments(leading, Document::String(token_value), None)
}

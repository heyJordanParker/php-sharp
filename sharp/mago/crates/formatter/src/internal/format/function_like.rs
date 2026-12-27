use mago_allocator::vec_in;
use mago_php_version::feature::Feature;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::AttributeList;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Block;
use mago_syntax::cst::Closure;
use mago_syntax::cst::ClosureUseClause;
use mago_syntax::cst::ClosureUseClauseVariable;
use mago_syntax::cst::ConstructorInitializer;
use mago_syntax::cst::Extension;
use mago_syntax::cst::ExtensionReceiver;
use mago_syntax::cst::Function;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::FunctionLikeReturnTypeHint;
use mago_syntax::cst::Indexer;
use mago_syntax::cst::IndexerAccessor;
use mago_syntax::cst::Keyword;
use mago_syntax::cst::Law;
use mago_syntax::cst::LawProof;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodAbstractBody;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::MethodExpressionBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::NamedConstructor;
use mago_syntax::cst::Operator;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::Terminator;
use mago_syntax::cst::WhenCondition;

use crate::document::Document;
use crate::document::Group;
use crate::document::IfBreak;
use crate::document::Line;
use crate::document::Separator;
use crate::document::group::GroupIdentifier;
use crate::internal::FormatterState;
use crate::internal::format::Format;
use crate::internal::format::block::block_is_empty;
use crate::internal::format::call_arguments::print_argument_list;
use crate::internal::format::class_like::print_class_like_body;
use crate::internal::format::format_token;
use crate::internal::format::misc::print_attribute_list_sequence;
use crate::internal::format::misc::print_delimited;
use crate::internal::format::misc::print_modifiers;
use crate::internal::format::parameters::force_break_parameters;
use crate::internal::format::parameters::preserve_break_parameters;
use crate::internal::format::parameters::should_hug_the_only_parameter;
use crate::settings::BraceStyle;
use crate::wrap;

#[derive(Debug, Clone, Copy)]
enum FunctionLikeBody<'arena> {
    Abstract(Terminator<'arena>),
    Block(&'arena Block<'arena>),
    Expression(&'arena MethodExpressionBody<'arena>),
}

#[derive(Debug, Clone, Copy)]
struct FunctionLikeSettings {
    pub inline_empty_braces: bool,
    pub brace_style: BraceStyle,
    pub space_before_params: bool,
}

fn method_body<'arena>(body: &'arena MethodBody<'arena>) -> FunctionLikeBody<'arena> {
    match body {
        MethodBody::Abstract(body) => FunctionLikeBody::Abstract(body.terminator),
        MethodBody::Concrete(block) => FunctionLikeBody::Block(block),
        MethodBody::Expression(body) => FunctionLikeBody::Expression(body),
    }
}

#[derive(Debug, Clone, Copy)]
enum SharpName<'arena> {
    None,
    Operator(&'arena Keyword<'arena>, &'arena BinaryOperator<'arena>),
    Constructor(&'arena LocalIdentifier<'arena>, Span, &'arena LocalIdentifier<'arena>),
}

#[derive(Debug, Clone, Copy)]
struct FunctionLikeParts<'arena> {
    pub attribute_lists: &'arena Sequence<'arena, AttributeList<'arena>>,
    pub modifiers: Option<&'arena Sequence<'arena, Modifier<'arena>>>,
    pub async_keyword: Option<&'arena Keyword<'arena>>,
    pub static_keyword: Option<&'arena Keyword<'arena>>,
    pub fn_or_function: Option<&'arena Keyword<'arena>>,
    pub ampersand: Option<Span>,
    pub name: Option<&'arena LocalIdentifier<'arena>>,
    pub parameter_list: &'arena FunctionLikeParameterList<'arena>,
    pub use_clause: Option<&'arena ClosureUseClause<'arena>>,
    pub return_type_hint: Option<&'arena FunctionLikeReturnTypeHint<'arena>>,
    pub body: FunctionLikeBody<'arena>,
    pub sharp_method: Option<&'arena Method<'arena>>,
    pub return_first: bool,
    pub sharp_name: SharpName<'arena>,
    pub initializer: Option<&'arena ConstructorInitializer<'arena>>,
    pub arrow: Option<Span>,
    pub condition: Option<&'arena WhenCondition<'arena>>,
}

impl<'arena> FunctionLikeParts<'arena> {
    pub fn for_closure(closure: &'arena Closure<'arena>) -> Self {
        Self {
            attribute_lists: &closure.attribute_lists,
            modifiers: None,
            async_keyword: closure.r#async.as_ref(),
            static_keyword: closure.r#static.as_ref(),
            fn_or_function: closure.function.as_ref(),
            ampersand: closure.ampersand,
            name: None,
            parameter_list: &closure.parameter_list,
            use_clause: closure.use_clause.as_ref(),
            return_type_hint: closure.return_type_hint.as_ref(),
            body: FunctionLikeBody::Block(&closure.body),
            sharp_method: None,
            return_first: false,
            sharp_name: SharpName::None,
            initializer: None,
            arrow: closure.arrow,
            condition: None,
        }
    }

    pub fn for_function(function: &'arena Function<'arena>) -> Self {
        Self {
            attribute_lists: &function.attribute_lists,
            modifiers: None,
            async_keyword: None,
            static_keyword: None,
            fn_or_function: Some(&function.function),
            ampersand: function.ampersand,
            name: Some(&function.name),
            parameter_list: &function.parameter_list,
            use_clause: None,
            return_type_hint: function.return_type_hint.as_ref(),
            body: FunctionLikeBody::Block(&function.body),
            sharp_method: None,
            return_first: false,
            sharp_name: SharpName::None,
            initializer: None,
            arrow: None,
            condition: None,
        }
    }

    pub fn for_method(method: &'arena Method<'arena>) -> Self {
        Self {
            attribute_lists: &method.attribute_lists,
            modifiers: Some(&method.modifiers),
            async_keyword: None,
            static_keyword: None,
            fn_or_function: method.function.as_ref(),
            ampersand: method.ampersand,
            name: Some(&method.name),
            parameter_list: &method.parameter_list,
            use_clause: None,
            return_type_hint: method.return_type_hint.as_ref(),
            body: method_body(&method.body),
            sharp_method: method.function.is_none().then_some(method),
            return_first: method.function.is_none(),
            sharp_name: SharpName::None,
            initializer: method.initializer.as_ref(),
            arrow: None,
            condition: method.condition,
        }
    }

    pub fn for_operator(operator: &'arena Operator<'arena>) -> Self {
        Self {
            attribute_lists: &operator.attribute_lists,
            modifiers: Some(&operator.modifiers),
            async_keyword: None,
            static_keyword: None,
            fn_or_function: None,
            ampersand: None,
            name: None,
            parameter_list: &operator.parameter_list,
            use_clause: None,
            return_type_hint: Some(&operator.return_type_hint),
            body: method_body(&operator.body),
            sharp_method: None,
            return_first: true,
            sharp_name: SharpName::Operator(&operator.operator, &operator.symbol),
            initializer: None,
            arrow: None,
            condition: None,
        }
    }

    pub fn for_named_constructor(constructor: &'arena NamedConstructor<'arena>) -> Self {
        Self {
            attribute_lists: &constructor.attribute_lists,
            modifiers: Some(&constructor.modifiers),
            async_keyword: None,
            static_keyword: None,
            fn_or_function: None,
            ampersand: None,
            name: None,
            parameter_list: &constructor.parameter_list,
            use_clause: None,
            return_type_hint: None,
            body: method_body(&constructor.body),
            sharp_method: None,
            return_first: false,
            sharp_name: SharpName::Constructor(&constructor.class, constructor.dot, &constructor.name),
            initializer: constructor.initializer.as_ref(),
            arrow: None,
            condition: constructor.condition,
        }
    }

    fn get_leading_comment_span(&self) -> Span {
        let fn_or_function_span = self.fn_or_function.map_or_else(
            || {
                self.return_type_hint.map_or_else(
                    || self.name.map_or_else(|| self.parameter_list.span(), |name| name.span),
                    |hint| hint.span(),
                )
            },
            |keyword| keyword.span,
        );

        if let Some(modifiers) = self.modifiers {
            modifiers.first_span().unwrap_or(fn_or_function_span)
        } else if let Some(keyword) = self.async_keyword.or(self.static_keyword) {
            keyword.span
        } else {
            fn_or_function_span
        }
    }

    fn get_signature_end_span(&self) -> Span {
        if let Some(initializer) = self.initializer {
            return initializer.span();
        }

        if let Some(method) = self.sharp_method {
            if let Some(uses) = method.uses {
                return uses.span();
            }
            if let Some(on) = method.on {
                return on.span();
            }
            if let Some(readonly) = &method.readonly {
                return readonly.span;
            }

            return self.condition.map_or_else(|| self.parameter_list.span(), HasSpan::span);
        }

        if let Some(return_type) = self.return_type_hint {
            return_type.span()
        } else if let Some(use_clause) = self.use_clause {
            use_clause.span()
        } else {
            self.parameter_list.span()
        }
    }

    fn format_attributes(&self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        let mut attributes = vec_in![f.arena];
        for attribute_list in self.attribute_lists {
            attributes.push(attribute_list.format(f));
            attributes.push(Document::Line(Line::hard()));
        }

        Document::Array(attributes)
    }

    fn should_use_inlined_braces(&self, f: &FormatterState<'_, 'arena>, settings: FunctionLikeSettings) -> bool {
        match &self.body {
            FunctionLikeBody::Abstract(_) => false,
            FunctionLikeBody::Block(block) => {
                settings.inline_empty_braces && block_is_empty(f, &block.left_brace, &block.right_brace)
            }
            FunctionLikeBody::Expression(_) => false,
        }
    }

    fn format_signature(
        &self,
        f: &mut FormatterState<'_, 'arena>,
        space_before_params: bool,
    ) -> (Document<'arena>, GroupIdentifier) {
        let mut signature = vec_in![f.arena];

        // Add modifiers (for methods)
        if let Some(modifiers) = self.modifiers {
            let mut modifier_docs = print_modifiers(f, modifiers);
            if !modifier_docs.is_empty() {
                modifier_docs.push(Document::space());
                signature.extend(modifier_docs);
            }
        }

        if let Some(async_keyword) = self.async_keyword {
            signature.push(async_keyword.format(f));
            signature.push(Document::space());
        }

        // Add static keyword (for closures)
        if let Some(static_kw) = self.static_keyword {
            signature.push(static_kw.format(f));
            signature.push(Document::space());
        }

        if self.return_first
            && let Some(return_type) = self.return_type_hint
        {
            signature.push(return_type.format(f));
            signature.push(Document::space());
        }

        // Add function keyword
        if let Some(fn_or_function) = self.fn_or_function {
            signature.push(fn_or_function.format(f));
        }

        // Add space before params if needed (closures)
        if space_before_params && self.fn_or_function.is_some() {
            signature.push(Document::space());
        } else if self.name.is_some() && self.fn_or_function.is_some() {
            // Functions and methods always have space before name
            signature.push(Document::space());
        }

        // Add ampersand if present
        if self.ampersand.is_some() {
            signature.push(Document::String(b"&"));
        }

        // Add name if present (functions and methods)
        if let Some(name) = self.name {
            signature.push(name.format(f));
        }

        match self.sharp_name {
            SharpName::None => {}
            SharpName::Operator(keyword, symbol) => {
                signature.push(keyword.format(f));
                signature.push(Document::space());
                signature
                    .push(Document::String(f.get_source_slice(symbol.span().start.offset, symbol.span().end.offset)));
            }
            SharpName::Constructor(class, dot, name) => {
                signature.push(class.format(f));
                signature.push(Document::String(f.token(dot, b".")));
                signature.push(name.format(f));
            }
        }

        if let Some(type_parameters) = self.sharp_method.and_then(|method| method.type_parameters) {
            signature.push(type_parameters.format(f));
        }

        let signature_id = f.next_id();
        // Add parameter list directly - don't wrap in another group
        signature.push(Document::Group(
            Group::new(vec_in![f.arena;
                self.parameter_list.format(f)
            ])
            .with_id(signature_id),
        ));

        // A condition too long for the line goes on one of its own, under the parameters.
        if let Some(condition) = self.condition {
            signature.push(Document::Group(Group::new(vec_in![f.arena;
                Document::Indent(vec_in![f.arena;
                    Document::Line(Line::default()),
                    condition.when.format(f),
                    Document::space(),
                    condition.expression.format(f),
                ])
            ])));
        }

        if let Some(arrow) = self.arrow {
            signature.push(Document::space());
            signature.push(format_token(f, arrow, b"=>"));
        }

        // Add use clause (for closures)
        if let Some(use_clause) = self.use_clause {
            signature.push(Document::space());
            signature.push(use_clause.format(f));
        }

        if let Some(method) = self.sharp_method {
            if let Some(readonly) = &method.readonly {
                signature.push(Document::space());
                signature.push(readonly.format(f));
            }
            if let Some(on) = method.on {
                signature.push(Document::space());
                signature.push(on.format(f));
            }
            if let Some(uses) = method.uses {
                signature.push(Document::space());
                signature.push(uses.format(f));
            }
        } else if let Some(return_type) = self.return_type_hint
            && !self.return_first
        {
            signature.push(return_type.format(f));
        }

        if let Some(initializer) = self.initializer {
            signature.push(Document::space());
            signature.push(initializer.format(f));
        }

        (Document::Group(Group::new(signature)), signature_id)
    }

    fn format_brace_spacing(
        &self,
        f: &mut FormatterState<'_, 'arena>,
        settings: FunctionLikeSettings,
        signature_id: GroupIdentifier,
        parameter_list_will_break: Option<bool>,
        inlined_braces: bool,
    ) -> Document<'arena> {
        match settings.brace_style {
            BraceStyle::SameLine => Document::space(),
            BraceStyle::AlwaysNextLine => {
                if inlined_braces {
                    Document::space()
                } else {
                    Document::Line(Line::hard())
                }
            }
            BraceStyle::NextLine => {
                if inlined_braces {
                    return Document::space();
                }

                if parameter_list_will_break == Some(false) {
                    return Document::Line(Line::hard());
                }

                Document::IfBreak(
                    IfBreak::new(f.arena, Document::space(), Document::Line(Line::hard())).with_id(signature_id),
                )
            }
        }
    }

    fn format_body(
        &self,
        f: &mut FormatterState<'_, 'arena>,
        settings: FunctionLikeSettings,
        signature_id: GroupIdentifier,
        parameter_list_will_break: Option<bool>,
        dangling_comments: Option<Document<'arena>>,
    ) -> Document<'arena> {
        match self.body {
            FunctionLikeBody::Abstract(terminator) => format_token(f, terminator.span(), b";"),
            FunctionLikeBody::Expression(body) => body.format(f),
            FunctionLikeBody::Block(block) => {
                let inlined_braces = self.should_use_inlined_braces(f, settings);
                let spacing =
                    self.format_brace_spacing(f, settings, signature_id, parameter_list_will_break, inlined_braces);

                if let Some(comments) = dangling_comments {
                    let block_doc = block.format(f);

                    Document::Group(Group::new(vec_in![f.arena;
                        spacing,
                        comments,
                        block_doc,
                    ]))
                } else {
                    Document::Group(Group::new(vec_in![f.arena;
                        spacing,
                        block.format(f),
                    ]))
                }
            }
        }
    }

    pub fn format(&self, f: &mut FormatterState<'_, 'arena>, settings: FunctionLikeSettings) -> Document<'arena> {
        let attributes = self.format_attributes(f);
        let leading_comment_span = self.get_leading_comment_span();
        let leading_comments = f.print_leading_comments(leading_comment_span);

        let parameter_list_will_break = if self.parameter_list.parameters.is_empty() {
            if f.has_inner_comment(self.parameter_list.span()) { None } else { Some(false) }
        } else if force_break_parameters(f, self.parameter_list) || preserve_break_parameters(f, self.parameter_list) {
            Some(true)
        } else if should_hug_the_only_parameter(f, self.parameter_list) {
            Some(false)
        } else {
            None
        };

        let (signature, signature_id) = self.format_signature(f, settings.space_before_params);
        let dangling_comments = match (&self.body, parameter_list_will_break) {
            (_, Some(false)) => None,
            (FunctionLikeBody::Block(block), _) => {
                let signature_end = self.get_signature_end_span();
                f.print_trailing_comments_between_nodes(signature_end, block.left_brace)
            }
            (FunctionLikeBody::Abstract(_) | FunctionLikeBody::Expression(_), _) => None,
        };

        let body = self.format_body(f, settings, signature_id, parameter_list_will_break, dangling_comments);

        // The attributes and comments end in line breaks of their own, so they stay outside the group whose width
        // decides where the signature and the body break. No group may stand for them when there are none, because
        // the printer measures only the first group after a line break.
        Document::Array(vec_in![f.arena;
            attributes,
            leading_comments.unwrap_or_else(Document::empty),
            Document::Group(Group::new(vec_in![f.arena; signature, body])),
        ])
    }
}

impl<'arena> Format<'arena> for Function<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Function, {
            let parts = FunctionLikeParts::for_function(self);
            let settings = FunctionLikeSettings {
                inline_empty_braces: f.settings.inline_empty_function_braces,
                brace_style: f.settings.function_brace_style,
                space_before_params: false,
            };

            parts.format(f, settings)
        })
    }
}

impl<'arena> Format<'arena> for Closure<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Closure, {
            let parts = FunctionLikeParts::for_closure(self);

            parts.format(
                f,
                FunctionLikeSettings {
                    inline_empty_braces: f.settings.inline_empty_closure_braces,
                    brace_style: f.settings.closure_brace_style,
                    space_before_params: f.settings.space_before_closure_parameter_list_parenthesis,
                },
            )
        })
    }
}

impl<'arena> Format<'arena> for ClosureUseClauseVariable<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClosureUseClauseVariable, {
            if self.ampersand.is_some() {
                Document::Group(Group::new(vec_in![f.arena; Document::String(b"&"), self.variable.format(f)]))
            } else {
                self.variable.format(f)
            }
        })
    }
}

impl<'arena> Format<'arena> for ClosureUseClause<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ClosureUseClause, {
            let mut contents = vec_in![f.arena; self.r#use.format(f)];
            if f.settings.space_before_closure_use_clause_parenthesis {
                contents.push(Document::space());
            }

            contents.push(Document::String(b"("));

            let mut variables = vec_in![f.arena];
            for variable in &self.variables {
                variables.push(variable.format(f));
            }

            let mut inner_content = Document::join(f.arena, variables, Separator::CommaLine);
            inner_content.insert(0, Document::Line(Line::soft()));
            if f.trailing_comma_for(Feature::TrailingCommaInClosureUseList) {
                inner_content.push(Document::IfBreak(IfBreak::then(f.arena, Document::String(b","))));
            }

            contents.push(Document::Indent(inner_content));
            if let Some(comments) = f.print_dangling_comments(self.left_parenthesis.join(self.right_parenthesis), true)
            {
                contents.push(comments);
            } else {
                contents.push(Document::Line(Line::soft()));
            }

            contents.push(Document::String(b")"));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Method<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Method, {
            let parts = FunctionLikeParts::for_method(self);

            parts.format(
                f,
                FunctionLikeSettings {
                    inline_empty_braces: if self.name.value.eq_ignore_ascii_case(b"__construct") {
                        f.settings.inline_empty_constructor_braces
                    } else {
                        f.settings.inline_empty_method_braces
                    },
                    brace_style: f.settings.method_brace_style,
                    space_before_params: false,
                },
            )
        })
    }
}

impl<'arena> Format<'arena> for MethodBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MethodBody, {
            match self {
                MethodBody::Abstract(b) => b.format(f),
                MethodBody::Concrete(b) => b.format(f),
                MethodBody::Expression(b) => b.format(f),
            }
        })
    }
}

impl<'arena> Format<'arena> for Operator<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Operator, {
            FunctionLikeParts::for_operator(self).format(
                f,
                FunctionLikeSettings {
                    inline_empty_braces: f.settings.inline_empty_method_braces,
                    brace_style: f.settings.method_brace_style,
                    space_before_params: false,
                },
            )
        })
    }
}

impl<'arena> Format<'arena> for NamedConstructor<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, NamedConstructor, {
            FunctionLikeParts::for_named_constructor(self).format(
                f,
                FunctionLikeSettings {
                    inline_empty_braces: f.settings.inline_empty_constructor_braces,
                    brace_style: f.settings.method_brace_style,
                    space_before_params: false,
                },
            )
        })
    }
}

impl<'arena> Format<'arena> for Indexer<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Indexer, {
            let mut contents = vec_in![f.arena];
            if let Some(attributes) = print_attribute_list_sequence(f, &self.attribute_lists) {
                contents.push(attributes);
                contents.push(Document::Line(Line::hard()));
            }

            let modifiers = print_modifiers(f, &self.modifiers);
            if !modifiers.is_empty() {
                contents.extend(modifiers);
                contents.push(Document::space());
            }
            contents.push(self.hint.format(f));
            contents.push(Document::space());
            contents.push(self.this.format(f));
            let left = format_token(f, self.parameter_list.left_parenthesis, b"[");
            let parameters = self
                .parameter_list
                .parameters
                .iter()
                .map(|parameter| parameter.format(f))
                .collect::<std::vec::Vec<_>>();
            let right = format_token(f, self.parameter_list.right_parenthesis, b"]");
            contents.push(print_delimited(f, left, parameters, right));
            contents.push(Document::Line(Line::hard()));
            contents.push(format_token(f, self.left_brace, b"{"));
            let mut accessors = vec_in![f.arena];
            for accessor in &self.accessors {
                accessors.push(Document::Line(Line::hard()));
                accessors.push(accessor.format(f));
            }
            contents.push(Document::Indent(accessors));
            contents.push(Document::Line(Line::hard()));
            contents.push(format_token(f, self.right_brace, b"}"));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for IndexerAccessor<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, IndexerAccessor, {
            let mut contents = vec_in![f.arena];
            let modifiers = print_modifiers(f, &self.modifiers);
            if !modifiers.is_empty() {
                contents.extend(modifiers);
                contents.push(Document::space());
            }
            contents.push(self.name.format(f));
            if matches!(self.body, MethodBody::Concrete(_)) {
                contents.push(Document::space());
            }
            contents.push(self.body.format(f));

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Law<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Law, {
            let mut contents = vec_in![f.arena;
                self.law.format(f),
                Document::space(),
                self.name.format(f),
                self.parameter_list.format(f),
            ];
            if let Some(condition) = &self.condition {
                contents.push(Document::space());
                contents.push(condition.when.format(f));
                contents.push(Document::space());
                contents.push(condition.expression.format(f));
            }
            contents.push(Document::space());
            contents.push(format_token(f, self.arrow, b"=>"));
            contents.push(Document::space());
            contents.push(self.claim.format(f));
            match &self.proof {
                LawProof::Checker(semicolon) => contents.push(format_token(f, *semicolon, b";")),
                LawProof::Body(block) => {
                    contents.push(Document::Line(Line::hard()));
                    contents.push(block.format(f));
                }
            }

            Document::Group(Group::new(contents))
        })
    }
}

impl<'arena> Format<'arena> for Extension<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, Extension, {
            let mut signature = vec_in![f.arena; self.extension.format(f)];
            if let Some(type_parameters) = self.type_parameters {
                signature.push(type_parameters.format(f));
            }
            match &self.receiver {
                ExtensionReceiver::Parameters(parameters) => signature.push(parameters.format(f)),
                ExtensionReceiver::Type(receiver) => {
                    signature.push(format_token(f, receiver.left_parenthesis, b"("));
                    signature.push(receiver.hint.format(f));
                    signature.push(format_token(f, receiver.right_parenthesis, b")"));
                }
            }

            Document::Group(Group::new(vec_in![f.arena;
                Document::Group(Group::new(signature)),
                print_class_like_body(f, &self.left_brace, &self.members, &self.right_brace, None),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for MethodExpressionBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MethodExpressionBody, {
            Document::Group(Group::new(vec_in![f.arena;
                Document::space(),
                format_token(f, self.arrow, b"=>"),
                Document::Indent(vec_in![f.arena; Document::Line(Line::default()), self.expression.format(f)]),
                format_token(f, self.semicolon, b";"),
            ]))
        })
    }
}

impl<'arena> Format<'arena> for ConstructorInitializer<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, ConstructorInitializer, {
            Document::Array(vec_in![f.arena;
                format_token(f, self.colon, b":"),
                Document::space(),
                self.keyword.format(f),
                print_argument_list(f, &self.argument_list, false),
            ])
        })
    }
}

impl<'arena> Format<'arena> for MethodAbstractBody<'arena> {
    fn format(&'arena self, f: &mut FormatterState<'_, 'arena>) -> Document<'arena> {
        wrap!(f, self, MethodAbstractBody, { Document::String(b";") })
    }
}

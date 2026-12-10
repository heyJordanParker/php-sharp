//! File-level tracker that feeds [`LintContext::import_name`] and friends.

use mago_hash::HashMap;
use mago_hash::HashSet;

use mago_span::HasSpan;
use mago_span::Span;
use mago_word::Word;
use mago_word::ascii_lowercase_constant_name_word;
use mago_word::ascii_lowercase_word;
use mago_word::concat_word;
use mago_word::word;

use mago_bytes::trim_start_byte;
use mago_syntax::cst::Constant;
use mago_syntax::cst::Declare;
use mago_syntax::cst::EchoTag;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Namespace;
use mago_syntax::cst::NamespaceBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Use;
use mago_syntax::cst::UseItem;
use mago_syntax::cst::UseItems;
use mago_syntax::cst::UseType;
use mago_text_edit::TextEdit;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ImportKind {
    Name,
    Function,
    Constant,
}

/// The answer returned to a rule asking the context to import a fully-qualified name.
///
/// - `local_name` is the identifier the rule should replace the FQN span with.
///   When an aliased import already covers the FQN, this is the alias, not the
///   last segment of the FQN; the rule should surface that in its message.
/// - `use_statement_edit` is either `None` when the name is already available
///   (already imported, or the FQN resolves to the current namespace) or an
///   insert edit placing a `use` at the canonical insertion point.
#[derive(Debug, Clone)]
pub struct ImportResolution {
    pub local_name: Word,
    pub use_statement_edit: Option<TextEdit>,
}

impl ImportResolution {
    /// True when no `use` statement needs to be added; either the FQN is
    /// already imported (possibly under an alias) or it resolves through the
    /// current namespace.
    #[inline]
    #[must_use]
    pub const fn is_already_available(&self) -> bool {
        self.use_statement_edit.is_none()
    }
}

/// Where in the file does a newly-synthesised `use` statement get inserted?
///
/// The anchor tells the tracker both the byte offset to insert at and what
/// leading/trailing whitespace reads naturally; back-to-back `use` lines want
/// one newline, but a `use` following a namespace or declare wants a blank line.
#[derive(Debug, Clone, Copy)]
enum InsertionAnchor {
    /// Right after the last `use` statement we've seen in this scope.
    AfterUse { offset: u32 },
    /// After `<?php`, `declare(...);`, `namespace X;`, or `{` of a braced
    /// namespace; all cases where a blank line looks nicer.
    AfterPreamble { offset: u32 },
    /// Right before a `<?=` echo tag at the file's first PHP-relevant
    /// position. `<?=` expects an expression, not a statement, so we can't
    /// insert `use` inside the block; instead we emit a self-contained
    /// `<?php use X; ?>` block just before the echo tag. Stagger walks
    /// backwards through the whitespace that precedes the tag.
    BeforeEchoTag { offset: u32 },
}

impl InsertionAnchor {
    #[inline]
    fn offset(self) -> u32 {
        match self {
            InsertionAnchor::AfterUse { offset }
            | InsertionAnchor::AfterPreamble { offset }
            | InsertionAnchor::BeforeEchoTag { offset } => offset,
        }
    }

    /// Leading whitespace prepended to each `use` emitted at this anchor.
    #[inline]
    fn leading(self) -> &'static str {
        match self {
            InsertionAnchor::AfterUse { .. } => "\n",
            InsertionAnchor::AfterPreamble { .. } => "\n\n",
            InsertionAnchor::BeforeEchoTag { .. } => "",
        }
    }

    #[inline]
    fn wraps_in_php_block(self) -> bool {
        matches!(self, InsertionAnchor::BeforeEchoTag { .. })
    }
}

#[derive(Debug, Default)]
struct ScopeState {
    namespace: Option<Word>,
    anchor: Option<InsertionAnchor>,
    class_imports: HashMap<Word, Word>,
    function_imports: HashMap<Word, Word>,
    constant_imports: HashMap<Word, Word>,
    class_fqn_to_local: HashMap<Word, Word>,
    function_fqn_to_local: HashMap<Word, Word>,
    constant_fqn_to_local: HashMap<Word, Word>,
    local_classes: HashSet<Word>,
    local_functions: HashSet<Word>,
    local_constants: HashSet<Word>,
    class_references: Option<HashSet<Word>>,
    sole_function_import_use_span: HashMap<Word, Span>,
}

impl ScopeState {
    fn record_anchor_after_preamble(&mut self, offset: u32) {
        self.anchor = Some(InsertionAnchor::AfterPreamble { offset });
    }

    fn record_anchor_after_use(&mut self, offset: u32) {
        self.anchor = Some(InsertionAnchor::AfterUse { offset });
    }

    fn record_anchor_before_echo_tag(&mut self, offset: u32) {
        self.anchor = Some(InsertionAnchor::BeforeEchoTag { offset });
    }
}

/// Runs alongside the linter walk and answers import questions on behalf of rules.
#[derive(Debug, Default)]
pub struct ImportTracker {
    in_php: bool,
    scope: ScopeState,
}

impl ImportTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enter_node(&mut self, node: Node<'_, '_>) {
        match node {
            Node::FullOpeningTag(_) | Node::ShortOpeningTag(_) | Node::OpeningTag(_) if !self.in_php => {
                self.in_php = true;
                self.scope = ScopeState::default();
                self.scope.record_anchor_after_preamble(node.end_offset());
            }
            Node::EchoTag(echo_tag) => self.enter_echo_tag(echo_tag),
            Node::Namespace(namespace) => self.enter_namespace(namespace),
            Node::Use(r#use) => self.enter_use(r#use),
            Node::Declare(declare) => self.after_top_level_declare(declare),
            Node::Class(class) => {
                self.scope.local_classes.insert(ascii_lowercase_word(class.name.value));
            }
            Node::Interface(interface) => {
                self.scope.local_classes.insert(ascii_lowercase_word(interface.name.value));
            }
            Node::Trait(r#trait) => {
                self.scope.local_classes.insert(ascii_lowercase_word(r#trait.name.value));
            }
            Node::Enum(r#enum) => {
                self.scope.local_classes.insert(ascii_lowercase_word(r#enum.name.value));
            }
            Node::Function(function) => {
                self.scope.local_functions.insert(ascii_lowercase_word(function.name.value));
            }
            Node::Constant(constant) => self.after_top_level_const(constant),
            _ => {}
        }
    }

    pub fn exit_node(&mut self, node: Node<'_, '_>) {
        if let Node::Namespace(namespace) = node {
            self.exit_namespace(namespace);
        }
    }

    fn enter_echo_tag(&mut self, echo_tag: &EchoTag<'_>) {
        if self.in_php {
            return;
        }

        self.in_php = true;
        self.scope = ScopeState::default();
        self.scope.record_anchor_before_echo_tag(echo_tag.tag.start.offset);
    }

    fn enter_namespace(&mut self, namespace: &Namespace<'_>) {
        let namespace_name =
            namespace.name.as_ref().map(|id| trim_start_byte(id.value(), b'\\')).filter(|n| !n.is_empty()).map(word);

        self.scope = ScopeState { namespace: namespace_name, ..ScopeState::default() };

        match &namespace.body {
            NamespaceBody::Implicit(body) => {
                self.scope.record_anchor_after_preamble(body.terminator.end_offset());
            }
            NamespaceBody::BraceDelimited(block) => {
                self.scope.record_anchor_after_preamble(block.left_brace.end.offset);
            }
        }
    }

    fn exit_namespace(&mut self, namespace: &Namespace<'_>) {
        if matches!(namespace.body, NamespaceBody::BraceDelimited(_)) {
            self.scope = ScopeState::default();
        }
    }

    fn after_top_level_declare(&mut self, declare: &Declare<'_>) {
        if self.scope.namespace.is_none() && matches!(self.scope.anchor, Some(InsertionAnchor::AfterPreamble { .. })) {
            self.scope.record_anchor_after_preamble(declare.end_offset());
        }
    }

    fn after_top_level_const(&mut self, constant: &Constant<'_>) {
        for item in constant.items.iter() {
            self.scope.local_constants.insert(word(item.name.value));
        }
    }

    fn enter_use(&mut self, r#use: &Use<'_>) {
        let use_span = r#use.span();
        match &r#use.items {
            UseItems::Sequence(seq) => {
                for item in seq.items.iter() {
                    self.register_use_item(item, ImportKind::Name, None, None);
                }
            }
            UseItems::TypedSequence(typed) => {
                let kind = match &typed.r#type {
                    UseType::Function(_) => ImportKind::Function,
                    UseType::Const(_) => ImportKind::Constant,
                };
                let sole_use_span = (typed.items.len() == 1).then_some(use_span);

                for item in typed.items.iter() {
                    self.register_use_item(item, kind, None, sole_use_span);
                }
            }
            UseItems::TypedList(list) => {
                let kind = match &list.r#type {
                    UseType::Function(_) => ImportKind::Function,
                    UseType::Const(_) => ImportKind::Constant,
                };
                let sole_use_span = (list.items.len() == 1).then_some(use_span);

                let prefix = trim_start_byte(list.namespace.value(), b'\\');
                for item in list.items.iter() {
                    self.register_use_item(item, kind, Some(prefix), sole_use_span);
                }
            }
            UseItems::MixedList(list) => {
                let prefix = trim_start_byte(list.namespace.value(), b'\\');
                for item in list.items.iter() {
                    let kind = match &item.r#type {
                        Some(UseType::Function(_)) => ImportKind::Function,
                        Some(UseType::Const(_)) => ImportKind::Constant,
                        None => ImportKind::Name,
                    };

                    self.register_use_item(&item.item, kind, Some(prefix), None);
                }
            }
        }

        self.scope.record_anchor_after_use(r#use.end_offset());
    }

    fn register_use_item(
        &mut self,
        item: &UseItem<'_>,
        kind: ImportKind,
        prefix: Option<&[u8]>,
        sole_use_span: Option<Span>,
    ) {
        let raw = trim_start_byte(item.name.value(), b'\\');
        let fqn = match prefix {
            Some(prefix) => concat_word!(prefix, b"\\", raw),
            None => word(raw),
        };

        let local = match &item.alias {
            Some(alias) => word(alias.identifier.value),
            None => {
                let last = raw.rsplit(|&b| b == b'\\').next().unwrap_or(raw);
                word(last)
            }
        };

        match kind {
            ImportKind::Name => {
                let lookup = ascii_lowercase_word(local.as_bytes());
                let fqn_key = ascii_lowercase_word(fqn.as_bytes());
                self.scope.class_imports.insert(lookup, fqn);
                self.scope.class_fqn_to_local.insert(fqn_key, local);
            }
            ImportKind::Function => {
                let lookup = ascii_lowercase_word(local.as_bytes());
                let fqn_key = ascii_lowercase_word(fqn.as_bytes());
                self.scope.function_imports.insert(lookup, fqn);
                self.scope.function_fqn_to_local.insert(fqn_key, local);

                if let Some(span) = sole_use_span {
                    self.scope.sole_function_import_use_span.insert(lookup, span);
                }
            }
            ImportKind::Constant => {
                self.scope.constant_imports.insert(local, fqn);
                self.scope.constant_fqn_to_local.insert(ascii_lowercase_constant_name_word(fqn.as_bytes()), local);
            }
        }
    }

    /// Like [`sole_function_import_use_span`] but removes the entry after
    /// returning it; subsequent calls for the same `local` return `None`,
    /// preventing duplicate delete edits.
    pub fn take_sole_function_import_use_span(&mut self, local: &[u8]) -> Option<Span> {
        let lookup = ascii_lowercase_word(local);
        self.scope.sole_function_import_use_span.remove(&lookup)
    }

    pub fn collect_class_references(&mut self, root: Node<'_, '_>) {
        if self.scope.class_references.is_some() {
            return;
        }

        let mut references = HashSet::default();
        let mut stack = Vec::new();
        match root {
            Node::Namespace(namespace) => stack.push(Node::NamespaceBody(&namespace.body)),
            _ => stack.push(root),
        }

        while let Some(node) = stack.pop() {
            let name = match node {
                Node::Namespace(_) | Node::Use(_) => continue,
                Node::FunctionCall(call) if matches!(call.function, Expression::Identifier(identifier) if identifier.is_local()) =>
                {
                    stack.push(Node::ArgumentList(&call.argument_list));
                    continue;
                }
                Node::FunctionPartialApplication(application) if matches!(application.function, Expression::Identifier(identifier) if identifier.is_local()) =>
                {
                    stack.push(Node::PartialArgumentList(&application.argument_list));
                    continue;
                }
                Node::ConstantAccess(access) if access.name.is_local() => continue,
                Node::Identifier(identifier) if !identifier.is_fully_qualified() => Some(identifier.value()),
                Node::Class(class) => Some(class.name.value),
                Node::Interface(interface) => Some(interface.name.value),
                Node::Trait(r#trait) => Some(r#trait.name.value),
                Node::Enum(r#enum) => Some(r#enum.name.value),
                _ => None,
            };

            if let Some(name) = name.and_then(|name| name.split(|&b| b == b'\\').next())
                && !name.eq_ignore_ascii_case(b"namespace")
            {
                references.insert(ascii_lowercase_word(name));
            }

            node.visit_children(&mut |child| stack.push(child));
        }

        self.scope.class_references = Some(references);
    }

    pub fn import(&mut self, fqn: &[u8], kind: ImportKind) -> Option<ImportResolution> {
        let (namespace_part, short_part) = split_fqn(fqn)?;
        if is_reserved_type_name(short_part, kind) {
            return None;
        }

        let short_word = word(short_part);
        let short_lookup = ascii_lowercase_word(short_part);
        let full = match namespace_part {
            Some(ns) => concat_word!(ns, b"\\", short_part),
            None => word(short_part),
        };

        let existing_reverse = match kind {
            ImportKind::Name => self.scope.class_fqn_to_local.get(&ascii_lowercase_word(full.as_bytes())).copied(),
            ImportKind::Function => {
                self.scope.function_fqn_to_local.get(&ascii_lowercase_word(full.as_bytes())).copied()
            }
            ImportKind::Constant => {
                self.scope.constant_fqn_to_local.get(&ascii_lowercase_constant_name_word(full.as_bytes())).copied()
            }
        };

        if let Some(local) = existing_reverse {
            return Some(ImportResolution { local_name: local, use_statement_edit: None });
        }

        let has_conflict = match kind {
            ImportKind::Name => {
                self.scope.class_imports.contains_key(&short_lookup) || self.scope.local_classes.contains(&short_lookup)
            }
            ImportKind::Function => {
                self.scope.function_imports.contains_key(&short_lookup)
                    || self.scope.local_functions.contains(&short_lookup)
            }
            ImportKind::Constant => {
                self.scope.constant_imports.contains_key(&short_word)
                    || self.scope.local_constants.contains(&short_word)
            }
        };

        if has_conflict {
            return None;
        }

        if let Some(ns) = namespace_part
            && let Some(current) = self.scope.namespace.as_ref()
            && ns.eq_ignore_ascii_case(current.as_bytes())
        {
            return Some(ImportResolution { local_name: short_word, use_statement_edit: None });
        }

        if namespace_part.is_none() && self.scope.namespace.is_none() {
            return Some(ImportResolution { local_name: short_word, use_statement_edit: None });
        }

        if kind == ImportKind::Name
            && self.scope.class_references.as_ref().is_some_and(|references| references.contains(&short_lookup))
        {
            return None;
        }

        let anchor = self.scope.anchor?;
        let offset = anchor.offset();
        let leading = anchor.leading();
        let mut text: Vec<u8> = Vec::new();
        text.extend_from_slice(leading.as_bytes());
        if anchor.wraps_in_php_block() {
            text.extend_from_slice(b"<?php ");
            render_use_statement(kind, full.as_bytes(), &mut text);
            text.extend_from_slice(b"; ?>");
        } else {
            render_use_statement(kind, full.as_bytes(), &mut text);
            text.extend_from_slice(b";");
        }

        match kind {
            ImportKind::Name => {
                self.scope.class_imports.insert(short_lookup, full);
                self.scope.class_fqn_to_local.insert(ascii_lowercase_word(full.as_bytes()), short_word);
            }
            ImportKind::Function => {
                self.scope.function_imports.insert(short_lookup, full);
                self.scope.function_fqn_to_local.insert(ascii_lowercase_word(full.as_bytes()), short_word);
            }
            ImportKind::Constant => {
                self.scope.constant_imports.insert(short_word, full);
                self.scope
                    .constant_fqn_to_local
                    .insert(ascii_lowercase_constant_name_word(full.as_bytes()), short_word);
            }
        }

        Some(ImportResolution { local_name: short_word, use_statement_edit: Some(TextEdit::insert(offset, text)) })
    }
}

fn render_use_statement(kind: ImportKind, fqn: &[u8], out: &mut Vec<u8>) {
    out.extend_from_slice(match kind {
        ImportKind::Name => b"use ".as_slice(),
        ImportKind::Function => b"use function ".as_slice(),
        ImportKind::Constant => b"use const ".as_slice(),
    });

    out.extend_from_slice(fqn);
}

/// Normalise an FQN input (`\Foo\Bar\Baz` or `Foo\Bar\Baz`) into (namespace, short).
fn split_fqn(fqn: &[u8]) -> Option<(Option<&[u8]>, &[u8])> {
    let trimmed = trim_start_byte(fqn, b'\\');
    if trimmed.is_empty() || trimmed.last().copied() == Some(b'\\') {
        return None;
    }

    match trimmed.iter().rposition(|&b| b == b'\\') {
        Some(idx) => {
            let (ns, rest) = trimmed.split_at(idx);
            let short = &rest[1..];
            if ns.is_empty() || short.is_empty() { Some((None, trimmed)) } else { Some((Some(ns), short)) }
        }
        None => Some((None, trimmed)),
    }
}

fn is_reserved_type_name(short: &[u8], kind: ImportKind) -> bool {
    const RESERVED_CLASS_NAMES: &[&[u8]] = &[
        b"int",
        b"integer",
        b"float",
        b"double",
        b"bool",
        b"boolean",
        b"string",
        b"array",
        b"object",
        b"callable",
        b"iterable",
        b"mixed",
        b"void",
        b"never",
        b"self",
        b"static",
        b"parent",
        b"true",
        b"false",
        b"null",
    ];

    match kind {
        ImportKind::Name => RESERVED_CLASS_NAMES.iter().any(|r| short.eq_ignore_ascii_case(r)),
        ImportKind::Function => false,
        ImportKind::Constant => matches!(short.to_ascii_lowercase().as_slice(), b"true" | b"false" | b"null"),
    }
}

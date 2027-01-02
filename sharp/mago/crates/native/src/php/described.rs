//! What reflection tells of each class and function as its file writes it: modifiers, types, parameters, constants,
//! attributes, lines and doc comments. sharp/runtime's `described` reads the text this writes, and nothing else does.
//!
//! A text is lines, each a letter and its fields: `c` the declaration itself, `k` a constant or a case, `v` a property,
//! `m` a method, `p` a parameter of the method above it, and `a` an attribute of whatever stands above it. A value is a
//! list of words, an operator before its operands.

use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::AttributeList;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::FunctionLikeReturnTypeHint;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Literal;
use mago_syntax::cst::MagicConstant;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::PartialArgument;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::UnaryPrefixOperator;

use super::BUILT_IN;
use super::Front;
use super::generator::yields;
use super::guarded::MARK;
use super::guarded::shown;
use crate::mir::MixedOperator;

const LINE: u8 = 1;
const FIELD: u8 = 2;
const WORD: u8 = 3;
/// What stands before a byte of a text that is one of these marks, which is then 64 above its own.
const ESCAPE: u8 = 4;

const PUBLIC: u32 = 1;
/// The bits that say who reaches a member.
const ACCESS: u32 = 7;
const STATIC: u32 = 16;
const FINAL: u32 = 32;
const ABSTRACT: u32 = 64;
const READONLY: u32 = 128;
const VIRTUAL: u32 = 512;
const READONLY_CLASS: u32 = 1 << 16;

/// The text of one declaration.
#[derive(Default)]
struct Writer {
    text: Vec<u8>,
}

impl Writer {
    fn line(&mut self, kind: u8, fields: &[&[u8]]) {
        if !self.text.is_empty() {
            self.text.push(LINE);
        }
        self.text.push(kind);
        for field in fields {
            self.text.push(FIELD);
            self.text.extend_from_slice(field);
        }
    }
}

/// The text with each byte that marks an end written so that it marks none.
fn escaped(text: &[u8]) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len());
    for &byte in text {
        if byte <= ESCAPE {
            written.extend_from_slice(&[ESCAPE, byte + 64]);
        } else {
            written.push(byte);
        }
    }

    written
}

fn word(words: &mut Vec<u8>, kind: u8, text: &[u8]) {
    words.push(kind);
    words.extend_from_slice(&escaped(text));
    words.push(WORD);
}

/// PHP's bits for the modifiers, where a member that says nothing of who reads it is public.
fn bits(modifiers: &[Modifier<'_>]) -> u32 {
    let bits = modifiers.iter().fold(0, |bits, modifier| {
        bits | match modifier {
            Modifier::Public(_) => PUBLIC,
            Modifier::Protected(_) => 2,
            Modifier::Private(_) => 4,
            Modifier::Static(_) => STATIC,
            Modifier::Final(_) => FINAL,
            Modifier::Abstract(_) => ABSTRACT,
            Modifier::Readonly(_) => READONLY,
            Modifier::ProtectedSet(_) => 2048,
            Modifier::PrivateSet(_) => 4096,
            _ => 0,
        }
    });

    if bits & ACCESS == 0 { bits | PUBLIC } else { bits }
}

/// The place of a type's name among those of its union, as PHP lists them. A class comes first, and `null` last.
fn rank(name: &[u8]) -> usize {
    let order: [&[u8]; 14] = [
        b"static",
        b"callable",
        b"object",
        b"array",
        b"string",
        b"int",
        b"float",
        b"iterable",
        b"bool",
        b"false",
        b"true",
        b"void",
        b"never",
        b"null",
    ];

    order.iter().position(|held| *held == name).map_or(0, |place| place + 1)
}

/// The names of the type as one text, as PHP writes it.
pub(super) fn joined(mut names: Vec<Vec<u8>>) -> Vec<u8> {
    names.sort_by_key(|name| rank(name));
    names.dedup();
    let nullable = names.len() == 2 && names[1] == b"null" && !names[0].contains(&b'&');
    if nullable {
        return [b"?".as_slice(), &names[0]].concat();
    }
    if names.len() > 1 {
        for name in &mut names {
            if name.contains(&b'&') {
                *name = [b"(".as_slice(), name, b")"].concat();
            }
        }
    }

    names.join(&b'|')
}

fn without_dollar(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"$").unwrap_or(name)
}

impl Front<'_> {
    /// Each class and function of the program's own files, by its name, and its text. A function's name ends in `()`.
    pub(super) fn described(&mut self) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut told = std::mem::take(&mut self.described);
        for class in 0..self.classes.len() {
            let held = &self.classes[class];
            // A copy of a trait that one class adapts is no trait of its own.
            let copied = held.is_trait && held.full.contains(&MARK);
            let Some((span, name)) = held.written.filter(|_| held.file != BUILT_IN && !copied) else {
                continue;
            };
            let before = self.enter((class, class));
            told.push((shown(self.classes[class].full).to_vec(), self.class_told(class, span, name)));
            self.enter(before);
        }
        let top = self.classes.iter().position(|held| held.unit == 0 && held.name.is_empty());
        let written = self.functions.iter().chain(&self.later_functions).filter_map(|function| {
            Some((self.names.first()?.resolve(&function.name).unwrap_or(function.name.value), top?, *function))
        });
        let declared = self.free.iter().map(|free| (free.full, free.class, free.function));
        let declared: Vec<_> = declared.chain(written).collect();
        for (full, class, function) in declared {
            let before = self.enter((class, class));
            let mut text = Writer::default();
            text.line(b'c', &[b"f"]);
            let called = Called {
                name: function.name.value,
                line: function.function.span,
                span: function.span(),
                attributes: function.attribute_lists.as_slice(),
                parameters: &function.parameter_list,
                returns: function.return_type_hint.as_ref(),
                by_reference: function.ampersand.is_some(),
                generates: function.body.statements.iter().any(|statement| yields(Node::Statement(statement))),
            };
            self.called_told(&mut text, &called, PUBLIC);
            told.push(([full, b"()"].concat(), text.text));
            self.enter(before);
        }

        told
    }

    /// Keeps what reflection tells of the closure, by the class of its object.
    pub(super) fn describe_closure(&mut self, name: &[u8], expression: &Expression<'_>) {
        if !self.mirrors {
            return;
        }
        let mut text = Writer::default();
        let scope = self.classes[self.class].full.to_vec();
        let outer = &self.enclosing;
        let within = if outer.written.is_empty() { self.file.as_bytes() } else { &outer.written };
        let shown = [b"{closure:".as_slice(), within, format!(":{}}}", self.line_of(expression)).as_bytes()].concat();
        text.line(b'c', &[b"f", b"0", &escaped(self.file.as_bytes()), b"", b"", b"", b"", &escaped(&scope)]);
        let (called, fixed) = match expression {
            Expression::Closure(closure) => (
                Called {
                    name: &shown,
                    line: closure.function.as_ref().map_or(closure.span(), |function| function.span),
                    span: closure.span(),
                    attributes: closure.attribute_lists.as_slice(),
                    parameters: &closure.parameter_list,
                    returns: closure.return_type_hint.as_ref(),
                    by_reference: closure.ampersand.is_some(),
                    generates: closure.body.statements.iter().any(|statement| yields(Node::Statement(statement))),
                },
                closure.r#static.is_some(),
            ),
            Expression::ArrowFunction(arrow) => (
                Called {
                    name: &shown,
                    line: arrow.r#fn.as_ref().map_or(arrow.span(), |function| function.span),
                    span: arrow.span(),
                    attributes: arrow.attribute_lists.as_slice(),
                    parameters: &arrow.parameter_list,
                    returns: arrow.return_type_hint.as_ref(),
                    by_reference: arrow.ampersand.is_some(),
                    generates: yields(Node::Expression(arrow.expression)),
                },
                arrow.r#static.is_some(),
            ),
            _ => return,
        };
        self.called_told(&mut text, &called, PUBLIC | if fixed { STATIC } else { 0 });
        self.described.push((name.to_vec(), text.text));
    }

    fn class_told(&mut self, class: usize, span: Span, name: Span) -> Vec<u8> {
        let held = &self.classes[class];
        let mut text = Writer::default();
        let (kind, modifiers, attributes) = if let Some(node) = held.class {
            (b"c", node.modifiers.as_slice(), node.attribute_lists.as_slice())
        } else if let Some(node) = held.anonymous {
            (b"n", node.modifiers.as_slice(), node.attribute_lists.as_slice())
        } else if let Some(node) = held.enumeration {
            (b"e", [].as_slice(), node.attribute_lists.as_slice())
        } else {
            (if held.is_trait { b"t" } else { b"i" }, [].as_slice(), held.attributes)
        };
        let flags = modifiers.iter().fold(0, |flags, modifier| {
            flags
                | match modifier {
                    Modifier::Final(_) => FINAL,
                    Modifier::Abstract(_) => ABSTRACT,
                    Modifier::Readonly(_) => READONLY_CLASS,
                    _ => 0,
                }
        });
        let flags = if kind == b"e" { flags | FINAL } else { flags };
        let backing = held.enumeration.and_then(|node| node.backing_type_hint.as_ref());
        let parent = held.parent.map_or(&b""[..], |parent| parent.strip_prefix(b"\\").unwrap_or(parent));
        let bare = |names: &[&[u8]]| {
            let names = names.iter().filter(|name| !super::extended::gives_cases(name));
            let names: Vec<&[u8]> = names.map(|name| shown(name.strip_prefix(b"\\").unwrap_or(name))).collect();

            names.join(&b'|')
        };
        text.line(
            b'c',
            &[
                kind,
                flags.to_string().as_bytes(),
                &escaped(held.file.as_bytes()),
                self.line_of(&name).to_string().as_bytes(),
                self.line_at(span.end.offset).to_string().as_bytes(),
                &self.doc_of(span, name),
                &backing.map_or_else(Vec::new, |backing| self.type_told(&backing.hint)),
                parent,
                &bare(&held.implements),
                &bare(&held.traits),
            ],
        );
        self.attributes_told(&mut text, attributes);
        let kept = flags & READONLY_CLASS > 0;
        let interface = kind == b"i";
        // The class's own members come before those of the traits it uses.
        let mut members = self.members_of(class);
        members.sort_by_key(|(from, _)| *from != class);
        for (from, member) in members {
            // A trait's member reads names as the trait's file does.
            let before = self.enter((class, from));
            self.member_told(&mut text, member, interface, kept);
            self.enter(before);
        }

        text.text
    }

    fn member_told(&self, text: &mut Writer, member: &ClassLikeMember<'_>, interface: bool, readonly: bool) {
        match member {
            ClassLikeMember::Constant(constant) => {
                let hint = constant.hint.as_ref().map_or_else(Vec::new, |hint| self.type_told(hint));
                let modifiers = bits(constant.modifiers.as_slice()).to_string();
                for item in &constant.items {
                    let doc = self.doc_of(constant.span(), item.name.span);
                    let mut value = Vec::new();
                    self.words_of(item.value, &mut value);
                    text.line(b'k', &[item.name.value, modifiers.as_bytes(), &hint, &doc, b"", &value]);
                    self.attributes_told(text, constant.attribute_lists.as_slice());
                }
            }
            ClassLikeMember::EnumCase(case) => {
                let mut value = Vec::new();
                if let EnumCaseItem::Backed(item) = &case.item {
                    self.words_of(item.value, &mut value);
                }
                let name = case.item.name();
                text.line(b'k', &[name.value, b"1", b"", &self.doc_of(case.span(), name.span), b"c", &value]);
                self.attributes_told(text, case.attribute_lists.as_slice());
            }
            ClassLikeMember::Property(property) => self.property_told(text, property, readonly),
            ClassLikeMember::Method(method) => {
                self.method_told(text, method, interface);
                for parameter in method.parameter_list.parameters.iter().filter(|held| held.is_promoted_property()) {
                    self.promoted_told(text, parameter, readonly);
                }
            }
            _ => {}
        }
    }

    fn property_told(&self, text: &mut Writer, property: &Property<'_>, readonly: bool) {
        let modifiers = bits(property.modifiers().as_slice()) | if readonly { READONLY } else { 0 };
        let hint = property.hint().map_or_else(Vec::new, |hint| self.type_told(hint));
        let (attributes, items, hooks) = match property {
            Property::Plain(plain) => (&plain.attribute_lists, plain.items.iter().collect(), None),
            Property::Hooked(hooked) => (&hooked.attribute_lists, vec![&hooked.item], Some(hooked)),
            Property::Computed(_) => return,
        };
        for item in items {
            let variable = item.variable();
            let mut value = Vec::new();
            let mut marks = Vec::new();
            match item {
                PropertyItem::Concrete(item) => {
                    marks.push(b'd');
                    self.words_of(item.value, &mut value);
                }
                // One with no type holds `null`, and a typed one nothing.
                PropertyItem::Abstract(_) if hint.is_empty() => {
                    marks.push(b'd');
                    word(&mut value, b'N', b"");
                }
                PropertyItem::Abstract(_) => {}
            }
            let mut modifiers = modifiers;
            for hook in hooks.iter().flat_map(|hooked| hooked.hook_list.hooks.iter()) {
                marks.push(if hook.name.value.eq_ignore_ascii_case(b"get") { b'g' } else { b's' });
            }
            if hooks.is_some_and(|hooked| !super::hooks::backed(hooked)) {
                modifiers |= VIRTUAL;
                marks.retain(|mark| *mark != b'd');
            }
            let doc = self.doc_of(property.span(), variable.span);
            let name = without_dollar(variable.name);
            text.line(b'v', &[name, modifiers.to_string().as_bytes(), &hint, &doc, &marks, &value]);
            self.attributes_told(text, attributes.as_slice());
        }
    }

    /// The property a constructor's parameter with a modifier declares.
    fn promoted_told(&self, text: &mut Writer, parameter: &FunctionLikeParameter<'_>, readonly: bool) {
        let modifiers = bits(parameter.modifiers.as_slice()) | if readonly { READONLY } else { 0 };
        let doc = self.doc_of(parameter.span(), parameter.variable.span);
        let name = without_dollar(parameter.variable.name);
        let hint = self.parameter_type_told(parameter);
        text.line(b'v', &[name, modifiers.to_string().as_bytes(), &hint, &doc, b"P", b""]);
        self.attributes_told(text, parameter.attribute_lists.as_slice());
    }

    fn method_told(&self, text: &mut Writer, method: &Method<'_>, interface: bool) {
        let bodyless = matches!(method.body, MethodBody::Abstract(_));
        let modifiers = bits(method.modifiers.as_slice()) | if interface && bodyless { ABSTRACT } else { 0 };
        let called = Called {
            name: method.name.value,
            line: method.function.as_ref().map_or(method.name.span, |function| function.span),
            span: method.span(),
            attributes: method.attribute_lists.as_slice(),
            parameters: &method.parameter_list,
            returns: method.return_type_hint.as_ref(),
            by_reference: method.ampersand.is_some(),
            generates: match &method.body {
                MethodBody::Concrete(block) => block.statements.iter().any(|one| yields(Node::Statement(one))),
                _ => false,
            },
        };
        self.called_told(text, &called, modifiers);
    }

    fn called_told(&self, text: &mut Writer, called: &Called<'_, '_>, modifiers: u32) {
        let mut marks = Vec::new();
        if called.by_reference {
            marks.push(b'r');
        }
        if called.generates {
            marks.push(b'g');
        }
        text.line(
            b'm',
            &[
                called.name,
                modifiers.to_string().as_bytes(),
                &called.returns.map_or_else(Vec::new, |returns| self.type_told(&returns.hint)),
                &self.doc_of(called.span, called.line),
                &marks,
                self.line_of(&called.line).to_string().as_bytes(),
                self.line_at(called.span.end.offset).to_string().as_bytes(),
            ],
        );
        self.attributes_told(text, called.attributes);
        let list = called.parameters.parameters.as_slice();
        for (at, parameter) in list.iter().enumerate() {
            let mut marks = Vec::new();
            let optional = |held: &FunctionLikeParameter<'_>| held.default_value.is_some() || held.ellipsis.is_some();
            let held = [
                (b'o', list[at..].iter().all(optional)),
                (b'r', parameter.ampersand.is_some()),
                (b'v', parameter.ellipsis.is_some()),
                (b'd', parameter.default_value.is_some()),
                (b'P', parameter.is_promoted_property()),
            ];
            marks.extend(held.iter().filter(|(_, holds)| *holds).map(|(mark, _)| *mark));
            let mut value = Vec::new();
            if let Some(default) = &parameter.default_value {
                self.words_of(default.value, &mut value);
            }
            let name = without_dollar(parameter.variable.name);
            text.line(b'p', &[name, &self.parameter_type_told(parameter), &marks, &value]);
            self.attributes_told(text, parameter.attribute_lists.as_slice());
        }
    }

    /// The parameter's type, which a default of `null` makes nullable.
    fn parameter_type_told(&self, parameter: &FunctionLikeParameter<'_>) -> Vec<u8> {
        let Some(hint) = &parameter.hint else {
            return Vec::new();
        };
        let mut names = Vec::new();
        self.type_names(hint, &mut names);
        let null = |value: &Expression<'_>| matches!(value, Expression::Literal(Literal::Null(_)));
        if parameter.default_value.as_ref().is_some_and(|default| null(default.value))
            && !names.iter().any(|name| name == b"null" || name == b"mixed")
        {
            names.push(b"null".to_vec());
        }

        joined(names)
    }

    fn type_told(&self, hint: &Hint<'_>) -> Vec<u8> {
        let mut names = Vec::new();
        self.type_names(hint, &mut names);

        joined(names)
    }

    fn type_names(&self, hint: &Hint<'_>, names: &mut Vec<Vec<u8>>) {
        match hint {
            Hint::Parenthesized(inner) => self.type_names(inner.hint, names),
            Hint::Nullable(inner) => {
                self.type_names(inner.hint, names);
                names.push(b"null".to_vec());
            }
            Hint::Union(union) => {
                self.type_names(union.left, names);
                self.type_names(union.right, names);
            }
            Hint::Intersection(both) => {
                let mut met = Vec::new();
                self.type_names(both.left, &mut met);
                self.type_names(both.right, &mut met);
                names.push(met.join(&b'&'));
            }
            Hint::Identifier(name) => names.push(self.class_written(name)),
            // A trait's `self` is whichever class uses it.
            Hint::Self_(_) if !self.classes[self.text].is_trait => {
                names.push(shown(self.classes[self.class].full).to_vec())
            }
            Hint::Parent(_) if !self.classes[self.text].is_trait && self.classes[self.class].parent.is_some() => {
                let parent = self.classes[self.class].parent.unwrap_or_default();
                names.push(parent.strip_prefix(b"\\").unwrap_or(parent).to_vec());
            }
            Hint::Void(_) => names.push(b"void".to_vec()),
            Hint::Never(_) => names.push(b"never".to_vec()),
            _ => names.push(super::type_written(hint)),
        }
    }

    /// The full name of the class an identifier of the file names.
    fn class_written(&self, name: &mago_syntax::cst::Identifier<'_>) -> Vec<u8> {
        let unit = self.classes.get(self.text).and_then(|class| self.names.get(class.unit));
        let full = unit.map_or_else(|| name.value(), |unit| unit.resolve(name).unwrap_or_else(|| name.value()));

        full.strip_prefix(b"\\").unwrap_or(full).to_vec()
    }

    fn attributes_told(&self, text: &mut Writer, lists: &[AttributeList<'_>]) {
        for attribute in lists.iter().flat_map(|list| list.attributes.iter()) {
            let mut items = Vec::new();
            let mut count = 0;
            for argument in attribute.argument_list.iter().flat_map(|list| list.arguments.iter()) {
                count += 1;
                match argument {
                    PartialArgument::Positional(argument) => {
                        word(&mut items, b'P', b"");
                        self.words_of(argument.value, &mut items);
                    }
                    PartialArgument::Named(argument) => {
                        word(&mut items, b'K', b"");
                        word(&mut items, b'S', argument.name.value);
                        self.words_of(argument.value, &mut items);
                    }
                    _ => {
                        word(&mut items, b'P', b"");
                        word(&mut items, b'?', b"");
                    }
                }
            }
            let mut arguments = Vec::new();
            word(&mut arguments, b'A', count.to_string().as_bytes());
            arguments.extend(items);
            text.line(b'a', &[&self.class_written(&attribute.name), &arguments]);
        }
    }

    /// The doc comment before the declaration, or between its attributes and its name.
    fn doc_of(&self, span: Span, name: Span) -> Vec<u8> {
        let unit = self.classes.get(self.text).map(|class| class.unit);
        let Some(text) = unit.and_then(|unit| self.texts.get(unit)).filter(|_| self.tells_docs) else {
            return Vec::new();
        };
        let [start, name] = [span.start.offset, name.start.offset].map(|offset| (offset as usize).min(text.len()));
        let opens = |text: &[u8]| text.windows(4).rposition(|held| held.starts_with(b"/**") && held[3] <= b' ');
        let within = &text[start..name.max(start)];
        if let Some(at) = opens(within)
            && let Some(length) = within[at..].windows(2).position(|pair| pair == b"*/")
        {
            return escaped(&within[at..at + length + 2]);
        }
        let before = text[..start].trim_ascii_end();
        if !before.ends_with(b"*/") {
            return Vec::new();
        }
        let at = before.windows(2).rposition(|pair| pair == b"/*");
        let comment = at.map_or(&b""[..], |at| &before[at..]);

        if comment.starts_with(b"/**") { escaped(comment) } else { Vec::new() }
    }

    /// The value the expression gives, as words the runtime works it out from. `?` is one it can't.
    fn words_of(&self, expression: &Expression<'_>, words: &mut Vec<u8>) {
        match expression {
            Expression::Parenthesized(inner) => self.words_of(inner.expression, words),
            Expression::Literal(literal) => match literal {
                Literal::Integer(held) => match held.value.and_then(|value| i64::try_from(value).ok()) {
                    Some(value) => word(words, b'I', value.to_string().as_bytes()),
                    None => word(words, b'?', b""),
                },
                Literal::Float(held) => word(words, b'F', format!("{:?}", held.value.into_inner()).as_bytes()),
                Literal::String(held) => match held.value {
                    Some(value) => word(words, b'S', value),
                    None => word(words, b'?', b""),
                },
                Literal::True(_) => word(words, b'T', b""),
                Literal::False(_) => word(words, b'L', b""),
                Literal::Null(_) => word(words, b'N', b""),
            },
            Expression::Array(array) => self.array_told(array.elements.as_slice(), words),
            Expression::LegacyArray(array) => self.array_told(array.elements.as_slice(), words),
            Expression::ConstantAccess(access) => {
                let written = access.name.value();
                let global = written.strip_prefix(b"\\").unwrap_or(written);
                let full = self.class_written(&access.name);
                // A name with no namespace is the namespace's own constant, or else PHP's.
                let named = if full == global { full } else { [full.as_slice(), b"|", global].concat() };
                word(words, b'C', &named);
            }
            Expression::MagicConstant(magic) => self.magic_told(magic, words),
            Expression::Access(Access::ClassConstant(access)) => {
                let holder = self.holder_told(access.class);
                match (&access.constant, holder) {
                    (ClassLikeConstantSelector::Identifier(name), Some(holder)) => {
                        if name.value.eq_ignore_ascii_case(b"class") {
                            word(words, b'S', &holder);
                        } else {
                            let written: &[u8] = match access.class {
                                Expression::Self_(_) => b"self",
                                Expression::Static(_) => b"static",
                                Expression::Parent(_) => b"parent",
                                _ => &holder,
                            };
                            word(
                                words,
                                b'D',
                                &[holder.as_slice(), b"::", name.value, b"|", written, b"::", name.value].concat(),
                            );
                        }
                    }
                    _ => word(words, b'?', b""),
                }
            }
            Expression::Access(Access::Property(access)) => match &access.property {
                ClassLikeMemberSelector::Identifier(name) => {
                    word(words, b'G', name.value);
                    self.words_of(access.object, words);
                }
                _ => word(words, b'?', b""),
            },
            Expression::ArrayAccess(access) => {
                word(words, b'E', b"");
                self.words_of(access.array, words);
                self.words_of(access.index, words);
            }
            Expression::UnaryPrefix(one) => {
                let operator = match one.operator {
                    UnaryPrefixOperator::Negation(_) => b"-",
                    UnaryPrefixOperator::Plus(_) => b"+",
                    UnaryPrefixOperator::Not(_) => b"!",
                    UnaryPrefixOperator::BitwiseNot(_) => b"~",
                    _ => return word(words, b'?', b""),
                };
                word(words, b'U', operator);
                self.words_of(one.operand, words);
            }
            Expression::Binary(both) => {
                let Some(operator) = operator_told(&both.operator) else {
                    return word(words, b'?', b"");
                };
                word(words, b'B', operator.as_bytes());
                self.words_of(both.lhs, words);
                self.words_of(both.rhs, words);
            }
            Expression::Conditional(one) => {
                word(words, b'Q', if one.then.is_some() { b"3" } else { b"2" });
                self.words_of(one.condition, words);
                if let Some(then) = one.then {
                    self.words_of(then, words);
                }
                self.words_of(one.r#else, words);
            }
            Expression::Instantiation(new) => {
                let arguments = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());
                let Some(class) = self.holder_told(new.class) else {
                    return word(words, b'?', b"");
                };
                word(words, b'W', &class);
                word(words, b'A', arguments.len().to_string().as_bytes());
                for argument in arguments {
                    match argument {
                        Argument::Positional(one) => {
                            word(words, if one.ellipsis.is_some() { b'X' } else { b'P' }, b"");
                            self.words_of(one.value, words);
                        }
                        Argument::Named(one) => {
                            word(words, b'K', b"");
                            word(words, b'S', one.name.value);
                            self.words_of(one.value, words);
                        }
                    }
                }
            }
            _ => word(words, b'?', b""),
        }
    }

    /// The name of the class a constant expression names before `::` or after `new`.
    fn holder_told(&self, class: &Expression<'_>) -> Option<Vec<u8>> {
        Some(match class {
            Expression::Identifier(name) => self.class_written(name),
            Expression::Self_(_) | Expression::Static(_) => shown(self.classes[self.class].full).to_vec(),
            Expression::Parent(_) => {
                let parent = self.classes[self.class].parent?;

                parent.strip_prefix(b"\\").unwrap_or(parent).to_vec()
            }
            _ => return None,
        })
    }

    fn array_told(&self, elements: &[ArrayElement<'_>], words: &mut Vec<u8>) {
        let held: Vec<_> = elements.iter().filter(|one| !matches!(one, ArrayElement::Missing(_))).collect();
        word(words, b'A', held.len().to_string().as_bytes());
        for element in held {
            match element {
                ArrayElement::KeyValue(pair) => {
                    word(words, b'K', b"");
                    self.words_of(pair.key, words);
                    self.words_of(pair.value, words);
                }
                ArrayElement::Value(one) => {
                    word(words, b'P', b"");
                    self.words_of(one.value, words);
                }
                ArrayElement::Variadic(one) => {
                    word(words, b'X', b"");
                    self.words_of(one.value, words);
                }
                ArrayElement::Missing(_) => {}
            }
        }
    }

    fn magic_told(&self, magic: &MagicConstant<'_>, words: &mut Vec<u8>) {
        let held = &self.classes[self.class];
        let file = self.file.as_bytes();
        let end = |text: &[u8], mark: u8| text.iter().rposition(|byte| *byte == mark).unwrap_or(0);
        match magic {
            MagicConstant::Line(at) => word(words, b'I', self.line_of(at).to_string().as_bytes()),
            MagicConstant::File(_) => word(words, b'S', file),
            MagicConstant::Directory(_) => word(words, b'S', &file[..end(file, b'/')]),
            MagicConstant::Class(_) => word(words, b'S', shown(held.full)),
            MagicConstant::Namespace(_) => word(words, b'S', &held.full[..end(held.full, b'\\')]),
            _ => word(words, b'?', b""),
        }
    }
}

/// A method, a function or a closure as its file writes it.
struct Called<'node, 'program> {
    name: &'node [u8],
    /// The place of its `function`, whose line PHP says it starts at.
    line: Span,
    span: Span,
    attributes: &'node [AttributeList<'program>],
    parameters: &'node FunctionLikeParameterList<'program>,
    returns: Option<&'node FunctionLikeReturnTypeHint<'program>>,
    by_reference: bool,
    generates: bool,
}

/// The number of the runtime's operator, or the name of one the runtime has apart.
fn operator_told(operator: &BinaryOperator<'_>) -> Option<String> {
    let numbered = |operator: MixedOperator| Some((operator as u64).to_string());
    match operator {
        BinaryOperator::Addition(_) => numbered(MixedOperator::Add),
        BinaryOperator::Subtraction(_) => numbered(MixedOperator::Subtract),
        BinaryOperator::Multiplication(_) => numbered(MixedOperator::Multiply),
        BinaryOperator::Division(_) => numbered(MixedOperator::Divide),
        BinaryOperator::Modulo(_) => numbered(MixedOperator::Remainder),
        BinaryOperator::Exponentiation(_) => numbered(MixedOperator::Power),
        BinaryOperator::BitwiseAnd(_) => numbered(MixedOperator::BitwiseAnd),
        BinaryOperator::BitwiseOr(_) => numbered(MixedOperator::BitwiseOr),
        BinaryOperator::BitwiseXor(_) => numbered(MixedOperator::BitwiseXor),
        BinaryOperator::LeftShift(_) => numbered(MixedOperator::ShiftLeft),
        BinaryOperator::RightShift(_) => numbered(MixedOperator::ShiftRight),
        BinaryOperator::Equal(_) => numbered(MixedOperator::Equal),
        BinaryOperator::NotEqual(_) | BinaryOperator::AngledNotEqual(_) => numbered(MixedOperator::NotEqual),
        BinaryOperator::Identical(_) => numbered(MixedOperator::Identical),
        BinaryOperator::NotIdentical(_) => numbered(MixedOperator::NotIdentical),
        BinaryOperator::LessThan(_) => numbered(MixedOperator::Less),
        BinaryOperator::LessThanOrEqual(_) => numbered(MixedOperator::LessOrEqual),
        BinaryOperator::GreaterThan(_) => numbered(MixedOperator::Greater),
        BinaryOperator::GreaterThanOrEqual(_) => numbered(MixedOperator::GreaterOrEqual),
        BinaryOperator::Spaceship(_) => numbered(MixedOperator::Compare),
        BinaryOperator::StringConcat(_) => Some(".".to_owned()),
        BinaryOperator::NullCoalesce(_) => Some("?".to_owned()),
        BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => Some("&".to_owned()),
        BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => Some("|".to_owned()),
        _ => None,
    }
}

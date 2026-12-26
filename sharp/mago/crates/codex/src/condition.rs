//! What a PHP# `when` states, and what the checker knows on a path, spec section 7.
//!
//! Both are one form for a test, built from the source once names are resolved, so a method's condition is read in any
//! file that calls it.

use mago_hash::HashMap;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::TypePattern;
use mago_word::Word;
use mago_word::word;

use crate::identifier::method::MethodIdentifier;
use crate::metadata::CodebaseMetadata;
use crate::metadata::class_like::ClassLikeMetadata;

/// One test or value, as written, with each name resolved.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Term {
    /// The parameter at this place of the method the term is written on.
    Parameter(u32),
    This,
    /// A local of the code that holds the term, by its name and where it is declared.
    Local {
        name: Word,
        declaration: u32,
    },
    Int(i64),
    /// Any other literal, as written: `true`, `null`, `1.5` or `"open"`.
    Literal(Word),
    /// A constant, a class's constant, or an enum's case.
    Constant {
        class: Option<Word>,
        name: Word,
    },
    Property {
        object: Box<Term>,
        name: Word,
    },
    /// A method call on `object`, a static call of `class`, or with neither, a function call.
    Call {
        object: Option<Box<Term>>,
        class: Option<Word>,
        name: Word,
        arguments: Vec<Term>,
    },
    Index {
        object: Box<Term>,
        index: Box<Term>,
    },
    /// A `List` written out, as `[1, 2]`.
    List(Vec<Term>),
    Unary {
        operator: Word,
        operand: Box<Term>,
    },
    Binary {
        operator: Word,
        left: Box<Term>,
        right: Box<Term>,
    },
    /// `subject is pattern`, with the pattern as written.
    Is {
        subject: Box<Term>,
        pattern: Word,
    },
    Conditional {
        condition: Box<Term>,
        then: Box<Term>,
        otherwise: Box<Term>,
    },
    /// A form the checker compares with nothing, by where it starts.
    Unknown(u32),
    /// A lambda of one expression. Its parameters read as [`Term::Bound`] of its `level`, so two that differ only in
    /// their parameters' names are one test.
    Lambda {
        level: u32,
        body: Box<Term>,
    },
    /// The parameter at this place of the lambda of this level.
    Bound {
        level: u32,
        place: u32,
    },
}

/// What a term's names mean where it is written.
pub struct TermSource<'file, 'arena> {
    pub names: &'file ResolvedNames<'arena>,
    pub code: &'file [u8],
    /// Where each parameter of the method the term is written on is declared, in order.
    pub parameters: &'file [u32],
}

impl TermSource<'_, '_> {
    #[must_use]
    pub fn term(&self, expression: &Expression<'_>) -> Term {
        let unknown = || Term::Unknown(expression.span().start.offset);
        let boxed = |expression: &Expression<'_>| Box::new(self.term(expression));

        match expression {
            Expression::Parenthesized(parenthesized) => self.term(parenthesized.expression),
            Expression::Binary(binary) => Term::Binary {
                operator: self.text(binary.operator.span()),
                left: boxed(binary.lhs),
                right: boxed(binary.rhs),
            },
            Expression::UnaryPrefix(unary) => {
                let operator = self.text(unary.operator.span());
                match (self.term(unary.operand), operator.as_bytes()) {
                    (Term::Int(value), b"-") => value.checked_neg().map_or_else(unknown, Term::Int),
                    (operand, _) => Term::Unary { operator, operand: Box::new(operand) },
                }
            }
            Expression::Literal(Literal::Integer(integer)) => {
                integer.value.and_then(|value| i64::try_from(value).ok()).map_or_else(unknown, Term::Int)
            }
            Expression::Literal(_) => Term::Literal(self.text(expression.span())),
            Expression::ConstantAccess(access) => match self.names.binding(&access.name) {
                Some(Binding::Local(local)) => {
                    let declaration = local.declaration.start.offset;
                    match self.parameters.iter().position(|parameter| *parameter == declaration) {
                        Some(place) => Term::Parameter(place as u32),
                        None => Term::Local { name: word(access.name.value()), declaration },
                    }
                }
                Some(Binding::This) => Term::This,
                Some(Binding::Member) => {
                    Term::Property { object: Box::new(Term::This), name: word(access.name.value()) }
                }
                Some(Binding::Constant) => Term::Constant { class: None, name: word(self.names.get(&access.name)) },
                _ => unknown(),
            },
            Expression::Access(Access::Property(access)) => {
                let ClassLikeMemberSelector::Identifier(property) = &access.property else {
                    return unknown();
                };
                let name = word(property.value);
                match self.class_named(access.object) {
                    Some(class) => Term::Constant { class: Some(class), name },
                    None => Term::Property { object: boxed(access.object), name },
                }
            }
            Expression::Call(Call::Method(call)) => {
                let ClassLikeMemberSelector::Identifier(method) = &call.method else {
                    return unknown();
                };
                // The standard library's `global.count(…)` calls PHP's function.
                let global = self.text(call.object.span()).as_bytes() == b"global";
                let class = (!global).then(|| self.class_named(call.object)).flatten();

                Term::Call {
                    object: (class.is_none() && !global).then(|| boxed(call.object)),
                    class,
                    name: word(method.value),
                    arguments: self.arguments(call.argument_list.arguments.iter()),
                }
            }
            Expression::Call(Call::Function(call)) => {
                let Expression::Identifier(function) = call.function else {
                    return unknown();
                };
                // A local called as a function runs the value it holds, which its name doesn't tell apart.
                if matches!(self.names.binding(&function), Some(Binding::Local(_))) {
                    return unknown();
                }

                Term::Call {
                    object: None,
                    class: None,
                    name: word(self.names.resolve(function).unwrap_or_else(|| function.value())),
                    arguments: self.arguments(call.argument_list.arguments.iter()),
                }
            }
            Expression::Array(array) if array.colon.is_none() => Term::List(
                array
                    .elements
                    .iter()
                    .map(|element| match element {
                        ArrayElement::Value(element) => self.term(element.value),
                        other => Term::Unknown(other.span().start.offset),
                    })
                    .collect(),
            ),
            Expression::ArrayAccess(access) => Term::Index { object: boxed(access.array), index: boxed(access.index) },
            Expression::Conditional(conditional) => Term::Conditional {
                condition: boxed(conditional.condition),
                then: conditional.then.map_or_else(|| boxed(conditional.condition), &boxed),
                otherwise: boxed(conditional.r#else),
            },
            Expression::Is(is) => Term::Is { subject: boxed(is.value), pattern: self.text(is.pattern.span()) },
            Expression::ArrowFunction(lambda) => {
                let body = self.term(lambda.expression);
                let mut level = 0;
                body.holds(&mut |part| {
                    if let Term::Lambda { level: inner, .. } = part {
                        level = level.max(inner + 1);
                    }

                    false
                });
                let parameters: Vec<u32> = lambda
                    .parameter_list
                    .parameters
                    .iter()
                    .map(|parameter| parameter.variable.span.start.offset)
                    .collect();
                let body = body.replaced(&mut |part| {
                    let Term::Local { declaration, .. } = part else {
                        return None;
                    };
                    let place = parameters.iter().position(|parameter| parameter == declaration)?;

                    Some(Term::Bound { level, place: place as u32 })
                });

                Term::Lambda { level, body: Box::new(body) }
            }
            _ => unknown(),
        }
    }

    /// The test a `when` writes. A name it binds with `is` reads as the value it names, so a caller, and the body,
    /// read the test without the name.
    #[must_use]
    pub fn condition(&self, expression: &Expression<'_>) -> Term {
        let mut bindings = Vec::new();
        self.bindings(Node::Expression(expression), &mut bindings);

        unbound(&self.term(expression), &bindings)
    }

    fn bindings(&self, node: Node<'_, '_>, found: &mut Vec<PatternName>) {
        if let Node::Expression(Expression::Is(is)) = node {
            let mut pattern = is.pattern;
            loop {
                pattern = match pattern {
                    Pattern::Not(not) => not.pattern,
                    Pattern::Parenthesized(parenthesized) => parenthesized.pattern,
                    _ => break,
                };
            }
            if let Pattern::Type(TypePattern { variable: Some(variable), .. }) = pattern {
                let written = is.pattern.span();
                let name = variable.span;
                let before = &self.code[written.start.offset as usize..name.start.offset as usize];
                let after = &self.code[name.end.offset as usize..written.end.offset as usize];

                found.push(PatternName {
                    declaration: name.start.offset,
                    subject: self.term(is.value),
                    with: self.text(written),
                    without: word([before.trim_ascii_end(), after].concat()),
                });
            }
        }

        node.visit_children(&mut |child| self.bindings(child, found));
    }

    fn arguments<'ast, 'arena>(&self, arguments: impl Iterator<Item = &'ast Argument<'arena>>) -> Vec<Term>
    where
        'arena: 'ast,
    {
        arguments
            .map(|argument| match argument {
                Argument::Positional(argument) if argument.ellipsis.is_none() => self.term(argument.value),
                other => Term::Unknown(other.span().start.offset),
            })
            .collect()
    }

    /// The class `expression` names before a `.`, if it names one.
    fn class_named(&self, expression: &Expression<'_>) -> Option<Word> {
        let Expression::ConstantAccess(access) = expression else {
            return None;
        };

        matches!(self.names.binding(&access.name), Some(Binding::Class)).then(|| word(self.names.get(&access.name)))
    }

    fn text(&self, span: Span) -> Word {
        word(&self.code[span.start.offset as usize..span.end.offset as usize])
    }
}

/// A name an `is` pattern of a `when` binds to the value it tests.
struct PatternName {
    /// Where the name is declared.
    declaration: u32,
    subject: Term,
    /// The pattern as written, with and without the name.
    with: Word,
    without: Word,
}

/// `term` with each of `names` read as the value it names.
fn unbound(term: &Term, names: &[PatternName]) -> Term {
    term.replaced(&mut |part| match part {
        Term::Local { declaration, .. } => {
            names.iter().find(|name| name.declaration == *declaration).map(|name| unbound(&name.subject, names))
        }
        Term::Is { subject, pattern } => names
            .iter()
            .find(|name| name.with == *pattern)
            .map(|name| Term::Is { subject: Box::new(unbound(subject, names)), pattern: name.without }),
        _ => None,
    })
}

impl Term {
    /// This term with each parameter replaced by what a call passes for it, and `this` by what it is called on. A
    /// parameter the call passes nothing readable for stays unknown.
    #[must_use]
    pub fn called_with(&self, this: &Term, arguments: &[Term]) -> Term {
        self.replaced(&mut |term| match term {
            Term::This => Some(this.clone()),
            Term::Parameter(place) => {
                Some(arguments.get(*place as usize).cloned().unwrap_or(Term::Unknown(u32::MAX - place)))
            }
            _ => None,
        })
    }

    /// This term with each part `replace` gives a term for replaced by it.
    #[must_use]
    pub fn replaced(&self, replace: &mut impl FnMut(&Term) -> Option<Term>) -> Term {
        if let Some(term) = replace(self) {
            return term;
        }

        let mut boxed = |term: &Term| Box::new(term.replaced(replace));

        match self {
            Term::Property { object, name } => Term::Property { object: boxed(object), name: *name },
            Term::Call { object, class, name, arguments } => {
                let object = object.as_deref().map(&mut boxed);
                let arguments = arguments.iter().map(|argument| *boxed(argument)).collect();

                Term::Call { object, class: *class, name: *name, arguments }
            }
            Term::Index { object, index } => Term::Index { object: boxed(object), index: boxed(index) },
            Term::Unary { operator, operand } => Term::Unary { operator: *operator, operand: boxed(operand) },
            Term::Binary { operator, left, right } => {
                Term::Binary { operator: *operator, left: boxed(left), right: boxed(right) }
            }
            Term::Is { subject, pattern } => Term::Is { subject: boxed(subject), pattern: *pattern },
            Term::List(elements) => Term::List(elements.iter().map(|element| *boxed(element)).collect()),
            Term::Lambda { level, body } => Term::Lambda { level: *level, body: boxed(body) },
            Term::Conditional { condition, then, otherwise } => {
                Term::Conditional { condition: boxed(condition), then: boxed(then), otherwise: boxed(otherwise) }
            }
            term => term.clone(),
        }
    }

    /// Whether this term or a part of it is one `is` accepts.
    pub fn holds(&self, is: &mut impl FnMut(&Term) -> bool) -> bool {
        if is(self) {
            return true;
        }

        match self {
            Term::Property { object, .. } => object.holds(is),
            Term::Call { object, arguments, .. } => {
                object.as_deref().is_some_and(|object| object.holds(is))
                    || arguments.iter().any(|argument| argument.holds(is))
            }
            Term::Index { object, index } => object.holds(is) || index.holds(is),
            Term::Unary { operand, .. } => operand.holds(is),
            Term::Binary { left, right, .. } => left.holds(is) || right.holds(is),
            Term::Is { subject, .. } => subject.holds(is),
            Term::List(elements) => elements.iter().any(|element| element.holds(is)),
            Term::Lambda { body, .. } => body.holds(is),
            Term::Conditional { condition, then, otherwise } => {
                condition.holds(is) || then.holds(is) || otherwise.holds(is)
            }
            _ => false,
        }
    }

    /// The term as PHP# writes it. `parameters` names each parameter, with or without its `$`.
    #[must_use]
    pub fn written(&self, parameters: &[Word]) -> String {
        self.written_at(parameters, 0)
    }

    fn written_at(&self, parameters: &[Word], outer: u8) -> String {
        let text = |word: &Word| String::from_utf8_lossy(word.as_bytes()).into_owned();
        let short = |word: &Word| {
            let name = text(word);
            name.rsplit('\\').next().unwrap_or(&name).to_string()
        };
        let part = |term: &Term, outer: u8| term.written_at(parameters, outer);
        let list = |terms: &[Term]| terms.iter().map(|term| part(term, 0)).collect::<Vec<_>>().join(", ");
        let (written, own) = match self {
            Term::Parameter(place) => (
                parameters.get(*place as usize).map_or_else(String::new, |name| {
                    let name = text(name);
                    name.strip_prefix('$').unwrap_or(&name).to_string()
                }),
                10,
            ),
            Term::This => ("this".to_string(), 10),
            Term::Local { name, .. } => (text(name), 10),
            Term::Int(value) => (value.to_string(), 10),
            Term::Literal(written) => (text(written), 10),
            Term::Constant { class: Some(class), name } => (format!("{}.{}", short(class), text(name)), 10),
            Term::Constant { class: None, name } => (short(name), 10),
            Term::Property { object, name } => (format!("{}.{}", part(object, 9), text(name)), 9),
            Term::Call { object, class, name, arguments } => {
                let target = match (object, class) {
                    (Some(object), _) => format!("{}.{}", part(object, 9), text(name)),
                    (None, Some(class)) => format!("{}.{}", short(class), text(name)),
                    (None, None) => short(name),
                };

                (format!("{target}({})", list(arguments)), 9)
            }
            Term::Index { object, index } => (format!("{}[{}]", part(object, 9), part(index, 0)), 9),
            Term::List(elements) => (format!("[{}]", list(elements)), 10),
            Term::Unary { operator, operand } => (format!("{}{}", text(operator), part(operand, 8)), 8),
            Term::Binary { operator, left, right } => {
                let own = precedence(operator.as_bytes());

                (format!("{} {} {}", part(left, own), text(operator), part(right, own + 1)), own)
            }
            Term::Is { subject, pattern } => (format!("{} is {}", part(subject, 5), text(pattern)), 4),
            Term::Conditional { condition, then, otherwise } => {
                (format!("{} ? {} : {}", part(condition, 1), part(then, 1), part(otherwise, 1)), 0)
            }
            Term::Unknown(_) | Term::Lambda { .. } | Term::Bound { .. } => ("…".to_string(), 10),
        };

        if own < outer { format!("({written})") } else { written }
    }
}

fn precedence(operator: &[u8]) -> u8 {
    match operator {
        b"||" | b"??" => 1,
        b"&&" => 2,
        b"==" | b"!=" | b"===" | b"!==" => 3,
        b"<" | b"<=" | b">" | b">=" | b"<=>" => 4,
        b"|" | b"^" | b"&" | b"<<" | b">>" => 5,
        b"+" | b"-" => 6,
        _ => 7,
    }
}

/// The methods whose `when`s the method `method` of the class `class` takes, spec section 7.
///
/// Its caller shows any one of them. A method takes what the method it declares states, or what each method it replaces
/// or implements takes, and with one of those that takes everything, it takes everything, so the list is empty. A
/// constructor takes what the one that runs states.
#[must_use]
pub fn takes(codebase: &CodebaseMetadata, class: Word, method: Word) -> Vec<MethodIdentifier> {
    let Some(metadata) = codebase.get_class_like(class) else {
        return Vec::new();
    };
    let key = metadata.method_key(method);
    if key.as_bytes().eq_ignore_ascii_case(b"__construct") {
        let declaring = codebase.get_declaring_method_identifier(&MethodIdentifier::new(metadata.name, key));
        let states = codebase
            .get_method(declaring.get_class_name(), declaring.get_method_name())
            .is_some_and(|method| method.condition.is_some());

        return if states { vec![declaring] } else { Vec::new() };
    }

    let mut found = Vec::new();
    if taken(codebase, metadata, key, &mut HashMap::default(), &mut found) { found } else { Vec::new() }
}

/// Adds to `found` what `class` takes for `method`, and returns false when it takes everything.
fn taken(
    codebase: &CodebaseMetadata,
    class: &ClassLikeMetadata,
    method: Word,
    seen: &mut HashMap<Word, bool>,
    found: &mut Vec<MethodIdentifier>,
) -> bool {
    if let Some(known) = seen.get(&class.name) {
        return *known;
    }

    let states = class.methods.contains(&method)
        && codebase.get_method(class.name, method).is_some_and(|metadata| metadata.condition.is_some());
    let result = if states {
        let identifier = MethodIdentifier::new(class.name, method);
        if !found.contains(&identifier) {
            found.push(identifier);
        }

        true
    } else {
        let mut parents = 0;
        let mut all = true;
        for parent in class.direct_parent_class.iter().copied().chain(class.direct_parent_interfaces.iter().copied()) {
            let Some(parent) = codebase.get_class_like(parent) else {
                continue;
            };
            let key = parent.method_key(method);
            if !parent.declaring_method_ids.contains_key(&key) {
                continue;
            }

            parents += 1;
            all &= taken(codebase, parent, key, seen, found);
        }

        parents > 0 && all
    };
    seen.insert(class.name, result);

    result
}

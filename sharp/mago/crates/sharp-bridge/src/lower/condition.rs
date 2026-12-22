//! A method's or a constructor's `when`, spec section 7, as the check its body runs first.

use mago_codex::condition::Term;
use mago_codex::condition::takes;
use mago_codex::identifier::method::MethodIdentifier;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Method;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Node;
use mago_syntax::cst::WhenCondition;
use mago_word::Word;
use mago_word::word;

use super::Binding;
use super::Lowering;
use super::NULL;
use super::ResolvedNames;
use super::SHARP_AST_ARG_LIST;
use super::SHARP_AST_BINARY_OP;
use super::SHARP_AST_CALL;
use super::SHARP_AST_CONDITIONAL;
use super::SHARP_AST_METHOD;
use super::SHARP_AST_METHOD_CALL;
use super::SHARP_AST_NEW;
use super::SHARP_AST_OR;
use super::SHARP_AST_PARAM;
use super::SHARP_AST_PARAM_LIST;
use super::SHARP_AST_RETURN;
use super::SHARP_AST_STATIC_CALL;
use super::SHARP_AST_STMT_LIST;
use super::SHARP_AST_THROW;
use super::SHARP_AST_UNARY_OP;
use super::ZEND_ACC_PROTECTED;
use super::ZEND_ACC_STATIC;
use super::ZEND_BOOL_NOT;
use super::ZEND_CONCAT;
use super::ZEND_NAME_FQ;
use super::ZEND_NAME_NOT_FQ;
use super::ZEND_PARAM_VARIADIC;
use super::sharp_value;

/// The `json_encode` flags that leave a `/` and a letter outside ASCII as they are.
const UNESCAPED: i64 = 320;

impl Lowering<'_, '_> {
    /// The checks the body of the method `name` of the class being lowered runs first: its own `condition`, one check
    /// for each part `&&` joins, or else the condition it takes from the methods it replaces and implements.
    pub(super) fn condition_checks(
        &mut self,
        name: &[u8],
        name_span: Span,
        condition: Option<&WhenCondition>,
        parameters: &FunctionLikeParameterList,
        is_static: bool,
    ) -> Vec<u32> {
        let codebase = self.types.codebase();
        let parameter_names: Vec<Word> =
            parameters.parameters.iter().map(|parameter| word(parameter.variable.name)).collect();

        if let Some(condition) = condition {
            let Some(written) =
                codebase.get_method(word(self.class), word(name)).and_then(|metadata| metadata.condition.as_deref())
            else {
                unreachable!("the codex scans the `when` of each method the bridge lowers");
            };
            let parts = conjoined(condition.expression);
            let written = joined(written);
            let mut checks = Vec::new();
            for (part, term) in parts.into_iter().zip(written) {
                let named = self.named_parameters(part, parameters);
                let holds = self.condition(part);
                checks.push(self.check(name, part.span(), holds, &term.written(&parameter_names), &named, parameters));
            }

            return checks;
        }

        if name == b"__construct" {
            return Vec::new();
        }

        let taken: Vec<MethodIdentifier> = takes(codebase, word(self.class), word(name));
        let locals: Vec<Term> = parameters
            .parameters
            .iter()
            .map(|parameter| Term::Local {
                name: word(local(parameter.variable.name)),
                declaration: parameter.variable.span.start.offset,
            })
            .collect();
        let mut holds = None;
        let mut written = None;
        let mut named = Vec::new();
        for method in &taken {
            let (Some(class), Some(metadata)) = (
                codebase.get_class_like(method.get_class_name()),
                codebase.get_method(method.get_class_name(), method.get_method_name()),
            ) else {
                continue;
            };
            let Some(term) = metadata.condition.as_deref() else {
                continue;
            };
            for place in 0..parameters.parameters.len() {
                if term.holds(&mut |part| matches!(part, Term::Parameter(named) if *named as usize == place))
                    && !named.contains(&place)
                {
                    named.push(place);
                }
            }
            let term = term.called_with(&Term::This, &locals);
            written = Some(match written {
                Some(left) => Term::Binary { operator: word(b"||"), left: Box::new(left), right: Box::new(term) },
                None => term,
            });

            let line = self.line(name_span);
            let helper = helper_name(metadata.original_name.as_bytes(), class.original_name.as_bytes());
            let helper = self.string(0, line, &helper);
            let arguments: Vec<u32> = parameters
                .parameters
                .iter()
                .map(|parameter| self.variable(parameter.variable.span, parameter.variable.name))
                .collect();
            let arguments = self.node(SHARP_AST_ARG_LIST, 0, line, &arguments);
            let call = if is_static {
                let class = self.string(ZEND_NAME_NOT_FQ, line, b"static");
                self.node(SHARP_AST_STATIC_CALL, 0, line, &[class, helper, arguments])
            } else {
                let this = self.variable(name_span, b"this");
                self.node(SHARP_AST_METHOD_CALL, 0, line, &[this, helper, arguments])
            };
            holds = Some(match holds {
                Some(left) => self.node(SHARP_AST_OR, 0, line, &[left, call]),
                None => call,
            });
        }
        let (Some(holds), Some(written)) = (holds, written) else {
            return Vec::new();
        };
        named.sort_unstable();

        vec![self.check(name, name_span, holds, &written.written(&[]), &named, parameters)]
    }

    /// The method that gives whether the `when` of `method` holds, which the methods that replace or implement it call:
    /// none for a method nothing can replace.
    pub(super) fn condition_helper(&mut self, method: &Method, in_interface: bool) -> Option<u32> {
        let condition = method.condition?;
        let replaceable = in_interface
            || method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Abstract(_) | Modifier::Virtual(_)));
        if !replaceable {
            return None;
        }

        self.enter(method.name.value);
        let is_static = method.modifiers.contains_static();
        self.in_static = is_static;
        let line = self.line(&method.parameter_list);
        let parameters: Vec<u32> = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| {
                let name = self.local_name(0, line, parameter.variable.name);
                let variadic = if parameter.is_variadic() { ZEND_PARAM_VARIADIC } else { 0 };

                self.node(SHARP_AST_PARAM, variadic, line, &[NULL, name, NULL, NULL, NULL, NULL])
            })
            .collect();
        let parameters = self.node(SHARP_AST_PARAM_LIST, 0, line, &parameters);
        let line = self.line(condition.expression);
        let holds = self.condition(condition.expression);
        let returned = self.node(SHARP_AST_RETURN, 0, line, &[holds]);
        let body = self.node(SHARP_AST_STMT_LIST, 0, line, &[returned]);
        let flags = if is_static { ZEND_ACC_PROTECTED | ZEND_ACC_STATIC } else { ZEND_ACC_PROTECTED };
        let name = helper_name(method.name.value, self.class);

        Some(self.declaration(
            SHARP_AST_METHOD,
            flags,
            condition.when.span,
            condition.expression,
            &name,
            &[parameters, NULL, body, NULL, NULL],
        ))
    }

    /// The places of the parameters `expression` names.
    fn named_parameters(&self, expression: &Expression, parameters: &FunctionLikeParameterList) -> Vec<usize> {
        fn declarations(names: &ResolvedNames<'_>, node: Node<'_, '_>, found: &mut Vec<u32>) {
            if let Node::Expression(Expression::ConstantAccess(access)) = node
                && let Some(Binding::Local(local)) = names.binding(&access.name)
            {
                found.push(local.declaration.start.offset);
            }
            node.visit_children(&mut |child| declarations(names, child, found));
        }

        let mut found = Vec::new();
        declarations(self.names, Node::Expression(expression), &mut found);

        parameters
            .parameters
            .iter()
            .enumerate()
            .filter(|(_, parameter)| found.contains(&parameter.variable.span.start.offset))
            .map(|(place, _)| place)
            .collect()
    }

    /// `if (!holds) { throw new \Sharp\ArgumentException("Room.book takes …, and got a = …."); }`, naming the value of
    /// each parameter at `named`.
    fn check(
        &mut self,
        name: &[u8],
        span: Span,
        holds: u32,
        written: &str,
        named: &[usize],
        parameters: &FunctionLikeParameterList,
    ) -> u32 {
        let line = self.line(span);
        let class = self.class.rsplit(|&byte| byte == b'\\').next().unwrap_or(self.class);
        let callee =
            if name == b"__construct" { [b"new ".as_slice(), class].concat() } else { [class, b".", name].concat() };
        let mut start = [b"`".as_slice(), &callee, b"` takes ", written.as_bytes()].concat();
        if named.is_empty() {
            start.push(b'.');
        }
        let mut message = self.string(0, line, &start);
        for (position, &place) in named.iter().enumerate() {
            let parameter = &parameters.parameters.as_slice()[place];
            let shown = local(parameter.variable.name);
            let joint: &[u8] = if position == 0 { b", and got " } else { b", " };
            let label = self.string(0, line, &[joint, shown, b" = "].concat());
            message = self.node(SHARP_AST_BINARY_OP, ZEND_CONCAT, line, &[message, label]);
            let value = self.shown_value(parameter.variable.span, parameter.variable.name);
            message = self.node(SHARP_AST_BINARY_OP, ZEND_CONCAT, line, &[message, value]);
        }
        if !named.is_empty() {
            let stop = self.string(0, line, b".");
            message = self.node(SHARP_AST_BINARY_OP, ZEND_CONCAT, line, &[message, stop]);
        }

        let broken = self.node(SHARP_AST_UNARY_OP, ZEND_BOOL_NOT, line, &[holds]);
        let exception = self.string(ZEND_NAME_FQ, line, b"Sharp\\ArgumentException");
        let arguments = self.node(SHARP_AST_ARG_LIST, 0, line, &[message]);
        let created = self.node(SHARP_AST_NEW, 0, line, &[exception, arguments]);
        let thrown = self.node(SHARP_AST_THROW, 0, line, &[created]);

        self.if_chain(span, &[(broken, thrown)])
    }

    /// The text of a parameter's value: `\is_scalar($a) ? \json_encode($a, 320) : \get_debug_type($a)`.
    fn shown_value(&mut self, span: Span, name: &[u8]) -> u32 {
        let line = self.line(span);
        let call = |this: &mut Self, function: &[u8], flags: Option<i64>| {
            let function = this.string(ZEND_NAME_FQ, line, function);
            let mut arguments = vec![this.variable(span, name)];
            if let Some(flags) = flags {
                arguments.push(this.zval(line, sharp_value::SHARP_LONG, |node| node.long_value = flags));
            }
            let arguments = this.node(SHARP_AST_ARG_LIST, 0, line, &arguments);

            this.node(SHARP_AST_CALL, 0, line, &[function, arguments])
        };
        let scalar = call(self, b"is_scalar", None);
        let encoded = call(self, b"json_encode", Some(UNESCAPED));
        let kind = call(self, b"get_debug_type", None);

        self.node(SHARP_AST_CONDITIONAL, 0, line, &[scalar, encoded, kind])
    }
}

/// The method that gives whether the `when` of `method` of the class-like `class` holds.
fn helper_name(method: &[u8], class: &[u8]) -> Vec<u8> {
    [b"#when:".as_slice(), method, b"@", class].concat()
}

/// A parameter's name without its `$`.
fn local(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"$").unwrap_or(name)
}

/// The parts of `expression` that `&&` joins.
fn conjoined<'ast, 'arena>(expression: &'ast Expression<'arena>) -> Vec<&'ast Expression<'arena>> {
    match expression {
        Expression::Parenthesized(parenthesized) => conjoined(parenthesized.expression),
        Expression::Binary(Binary { lhs, operator: BinaryOperator::And(_) | BinaryOperator::LowAnd(_), rhs }) => {
            let mut parts = conjoined(lhs);
            parts.extend(conjoined(rhs));

            parts
        }
        expression => vec![expression],
    }
}

/// The parts of `term` that `&&` joins, in the order [`conjoined`] gives those of the expression it was read from.
fn joined(term: &Term) -> Vec<&Term> {
    match term {
        Term::Binary { operator, left, right } if matches!(operator.as_bytes(), b"&&" | b"and") => {
            let mut parts = joined(left);
            parts.extend(joined(right));

            parts
        }
        term => vec![term],
    }
}

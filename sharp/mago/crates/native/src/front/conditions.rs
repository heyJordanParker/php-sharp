//! A method's or a constructor's `when`, spec section 7, as the check its body runs first. It says what the engine
//! says.

use mago_codex::condition::Term;
use mago_codex::condition::takes;
use mago_span::Span;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Node;
use mago_syntax::cst::WhenCondition;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::Front;
use super::Instance;
use super::Tables;
use super::Unsupported;
use super::json_written;
use super::variable_name;
use crate::mir;
use crate::mir::Type;

/// The `json_encode` flags that leave a `/` and a letter outside ASCII as they are.
const UNESCAPED: i64 = 64 | 256;

impl<'program> Front<'program, '_> {
    /// The checks the body of the method `name` of the class of `instance` runs first: one for each part of its
    /// `condition` that `&&` joins, which throws an `ArgumentException` naming the part and the value of each parameter
    /// it reads.
    pub(super) fn condition_checks<'parameters>(
        &self,
        tables: &Tables,
        body: &mut Body<'_>,
        instance: &Instance,
        name: &[u8],
        name_span: Span,
        condition: Option<&'program WhenCondition<'program>>,
        parameters: impl Iterator<Item = &'parameters FunctionLikeParameter<'parameters>>,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let Some(template) = tables.templates.get(&instance.class) else {
            return Ok(Vec::new());
        };
        let written = template.name.iter().map(|byte| if *byte == b'.' { b'\\' } else { *byte }).collect::<Vec<_>>();
        let class = self.codebase.class_key(word(written.as_slice()));
        let method = self.codebase.method_key(class, word(name));
        let parameters: Vec<_> = parameters.collect();
        let Some(condition) = condition else {
            // A method that replaces or implements one takes its `when`, which is not compiled yet.
            let inherited = name != CONSTRUCTOR
                && takes(self.codebase, class, method).iter().any(|taken| {
                    let found = self.codebase.get_method(taken.get_class_name(), taken.get_method_name());

                    found.is_some_and(|metadata| metadata.condition.is_some())
                });
            if inherited {
                return self.refuse(&name_span, "A method that takes the `when` of one it replaces");
            }

            return Ok(Vec::new());
        };
        let Some(term) = self.codebase.get_method(class, method).and_then(|metadata| metadata.condition.as_deref())
        else {
            return self.refuse(condition.expression, "This `when`");
        };
        let names: Vec<_> =
            parameters.iter().map(|parameter| word(variable_name(parameter.variable.name).as_slice())).collect();
        let short = template.name.rsplit(|byte| matches!(*byte, b'.' | b'\\')).next().unwrap_or(&template.name);
        let callee = if name == CONSTRUCTOR {
            format!("new {}", String::from_utf8_lossy(short))
        } else {
            format!("{}.{}", String::from_utf8_lossy(short), String::from_utf8_lossy(name))
        };

        let mut checks = Vec::new();
        for (part, term) in conjoined(condition.expression).into_iter().zip(joined(term)) {
            let holds = self.expression_as(body, part, Some(Type::Bool))?;
            let read = Node::Expression(part).filter_map(|node| match node {
                Node::Expression(Expression::ConstantAccess(access)) => Some(access.name.value().to_vec()),
                _ => None,
            });
            let mut start = format!("`{callee}` takes {}", term.written(&names));
            let mut message = Vec::new();
            for parameter in &parameters {
                let shown = variable_name(parameter.variable.name);
                if !read.contains(&shown) {
                    continue;
                }
                let joint = if message.is_empty() { ", and got " } else { ", " };
                start.push_str(joint);
                start.push_str(&String::from_utf8_lossy(&shown));
                start.push_str(" = ");
                message.push(mir::Expression::Text(std::mem::take(&mut start).into_bytes()));
                let Some((value, kind)) = body.read(&shown) else {
                    return self.refuse(condition.expression, "This `when`");
                };
                message.push(self.shown_value(tables, body, value, kind));
            }
            start.push('.');
            message.push(mir::Expression::Text(start.into_bytes()));
            let text = Box::new(mir::Expression::Join(message));
            let thrown = mir::Expression::Exception(mir::Exception::Argument, text);
            checks.push(mir::Statement::If {
                condition: mir::Expression::Unary(mir::Unary::Not, Box::new(holds)),
                then: vec![mir::Statement::Throw(thrown)],
                otherwise: Vec::new(),
            });
        }

        Ok(checks)
    }

    /// The text of the parameter's value `value`: its JSON when it is a scalar, and its type's name when it isn't.
    fn shown_value(&self, tables: &Tables, body: &mut Body<'_>, value: mir::Expression, kind: Type) -> mir::Expression {
        let held = match kind {
            Type::Mixed => value,
            kind => mir::Expression::Boxed(kind, Box::new(value)),
        };
        let flags = vec![held.clone(), mir::Expression::Int(UNESCAPED), mir::Expression::Int(0)];
        let encoded = json_written(body, mir::Expression::Runtime("sharp_json_encode", Type::Text, flags), Type::Text);
        let scalar = [Type::Bool, Type::Int, Type::Float, Type::Text].into_iter().fold(
            mir::Expression::Bool(false),
            |any, kind| {
                let is = mir::Expression::IsKind(kind, Box::new(held.clone()));

                mir::Expression::Or(Box::new(any), Box::new(is))
            },
        );

        mir::Expression::Conditional(Box::new(scalar), Box::new(encoded), Box::new(self.value_name(tables, &held)))
    }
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

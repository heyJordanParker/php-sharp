//! The loops a law reaches: a `for … of` loop over a `List`, or over a `Map`'s entries, that only counts or sums, as
//! the Lean list function it is.

use mago_analyzer::smaller::literal;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::union::TUnion;
use mago_names::binding::Binding;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::ForOf;
use mago_syntax::cst::ForOfTarget;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;

use crate::issues;
use crate::smt;
use crate::translate::body::Body;
use crate::translate::body::Kind;
use crate::translate::body::element_type;
use crate::translate::names;

/// What a counting or summing loop adds to an int local: one, or a value, under the conditions on the element, each
/// with whether it holds.
struct Addition<'expression, 'arena> {
    /// The local's name, as the loop writes it.
    local: &'expression Expression<'arena>,
    amount: Option<&'expression Expression<'arena>>,
    conditions: Vec<(&'expression Expression<'arena>, bool)>,
}

impl Body<'_, '_> {
    /// A `for … of` loop over a `List`, or over a `Map`'s entries, whose body only adds to int locals, each addition optionally under an `if` on
    /// the element, as each local's new value: the `List.countP` of the elements it counts, or the `List.sum` of the
    /// values it adds. That sum throws only when it leaves the `int` range, and the loop PHP runs throws there or on an
    /// earlier partial sum, where a law holds, so a law proven of the sum holds of the loop. Any other loop is refused.
    pub(super) fn counting_loop(&mut self, for_of: &ForOf) {
        let refuse = |body: &mut Self| {
            body.unmodeled(for_of.span(), "a loop that does more than count or sum".to_owned(), issues::LOOP);
        };
        let (key, element) = match &for_of.target {
            ForOfTarget::Value(element) if self.is_list(for_of.expression) => {
                (None, names::identifier(element.name.value))
            }
            // Spec sections 12 and 17: a loop over a `Map` takes each entry as its key and its value.
            ForOfTarget::Unpack(entry) if self.is_map(for_of.expression) => {
                (Some(names::identifier(entry.first.name.value)), names::identifier(entry.second.name.value))
            }
            _ => return refuse(self),
        };
        let mut additions = Vec::new();
        if !self.additions_of(for_of.body, &mut Vec::new(), &mut additions) {
            return refuse(self);
        }
        let mut accumulators: Vec<u32> = Vec::new();
        let mut locals: Vec<String> = Vec::new();
        for addition in &additions {
            let Expression::ConstantAccess(name) = addition.local else {
                return refuse(self);
            };
            let Some(Binding::Local(local)) = self.checked.names().binding(&name.name) else {
                return refuse(self);
            };
            let declaration = local.declaration.start.offset;
            let r#type = self.checked.types().expression_type(addition.local);
            if self.kind(r#type) != Kind::Int || r#type.is_nullable() || self.nullable_locals.contains(&declaration) {
                return refuse(self);
            }
            if !accumulators.contains(&declaration) {
                accumulators.push(declaration);
            }
            locals.push(names::identifier(name.name.value()));
        }

        let list = self.value(for_of.expression);
        let r#type = self.checked.types().expression_type(for_of.expression);
        let sort = self.sort_of(&element_type(r#type));
        // A loop over a `Map` walks its values, with the key at each place of the keys beside it.
        let (list, keys) = match key {
            Some(key) => {
                let Some(held) = key_type(r#type) else {
                    return refuse(self);
                };
                let keys = (key, self.sort_of(&held), format!("(Map.keys {list})"));

                (format!("(Map.values {list})"), Some(keys))
            }
            None => (list, None),
        };
        let outer = std::mem::replace(&mut self.accumulators, accumulators);
        let mut sums: Vec<(String, Vec<String>)> = Vec::new();
        for (addition, local) in additions.iter().zip(locals) {
            let Some(added) = self.added((&element, &sort), keys.as_ref(), for_of.span(), &list, addition) else {
                self.accumulators = outer;
                return refuse(self);
            };
            match sums.iter_mut().find(|(name, _)| *name == local) {
                Some((_, terms)) => terms.push(added),
                None => sums.push((local, vec![added])),
            }
        }
        self.accumulators = outer;

        for (local, terms) in sums {
            let sum = self.bind(format!("(int.ofInt (+ {local} {}))", terms.join(" ")));
            self.lines.push(crate::smt::r#let(&local, &sum));
        }
    }

    /// The `Int` that `addition` adds over the elements of `list`, each named `element`, or `None` when a condition or
    /// the value it adds is no pure term.
    fn added(
        &mut self,
        (element, sort): (&str, &str),
        keys: Option<&(String, String, String)>,
        span: Span,
        list: &str,
        addition: &Addition,
    ) -> Option<String> {
        let start = self.reads_so_far();
        let mut conditions = Vec::new();
        for (condition, holds) in &addition.conditions {
            let (lines, condition) = self.nested(|body| body.value(condition));
            if !lines.is_empty() {
                return None;
            }
            conditions.push(if *holds { condition } else { format!("(not {condition})") });
        }
        let amount = match addition.amount {
            None if conditions.is_empty() => return Some(format!("(seq.len {list})")),
            None => "1".to_owned(),
            Some(amount) => {
                if self.kind(self.checked.types().expression_type(amount)) != Kind::Int {
                    return None;
                }
                let (lines, amount) = self.nested(|body| body.value(amount));
                if !lines.is_empty() {
                    return None;
                }
                amount
            }
        };
        // A read of a field is no value of its own: the local it reads is read too, and is passed where it is outside.
        let mut captured = self.captured(start, span, element);
        captured.retain(|(local, _)| !local.starts_with('('));
        let term = if conditions.is_empty() { amount } else { format!("(ite {} {amount} 0)", smt::all(&conditions)) };
        let binders: Vec<String> = captured.iter().map(|(local, sort)| format!("({local} {sort})")).collect();
        let passed: String = captured.iter().map(|(local, _)| format!(" {local}")).collect();
        let (keyed, key, walked, given) = match keys {
            Some((key, sort, keys)) => (
                format!("(«$keys» (Seq {sort})) "),
                format!("({key} (seq.nth «$keys» «$at»)) "),
                " «$keys»",
                format!(" {keys}"),
            ),
            None => (String::new(), String::new(), "", String::new()),
        };
        let define = |function: &str| {
            format!(
                "(define-fun-rec {function} ((«$list» (Seq {sort})) («$at» Int) {keyed}{}) Int \
                 (ite (>= «$at» (seq.len «$list»)) 0 (let ({key}({element} (seq.nth «$list» «$at»))) \
                 (+ {term} ({function} «$list» (+ «$at» 1){walked}{passed})))))",
                binders.join(" ")
            )
        };

        Some(smt::recursive(define, |function| format!("({function} {list} 0{given}{passed})")))
    }

    /// The additions to locals of a counting or summing loop's body `statement`, under `conditions`, or `false` when
    /// the body does anything else: `x += e`, `x++` and `++x`, in blocks and under an `if` with or without an `else`.
    fn additions_of<'expression, 'arena>(
        &mut self,
        statement: &'expression Statement<'arena>,
        conditions: &mut Vec<(&'expression Expression<'arena>, bool)>,
        additions: &mut Vec<Addition<'expression, 'arena>>,
    ) -> bool {
        match statement {
            Statement::Block(block) => {
                block.statements.iter().all(|statement| self.additions_of(statement, conditions, additions))
            }
            Statement::If(r#if) => {
                let Some(branches) = self.branches(r#if) else {
                    return false;
                };
                conditions.push((branches.condition, true));
                let then = self.additions_of(branches.then, conditions, additions);
                conditions.pop();
                let Some(otherwise) = branches.otherwise else {
                    return then;
                };
                conditions.push((branches.condition, false));
                let otherwise = self.additions_of(otherwise, conditions, additions);
                conditions.pop();

                then && otherwise
            }
            Statement::Expression(statement) => {
                let (local, amount) = match statement.expression {
                    Expression::Assignment(assignment)
                        if matches!(assignment.operator, AssignmentOperator::Addition(_)) =>
                    {
                        (assignment.lhs, (literal(assignment.rhs) != Some(1)).then_some(assignment.rhs))
                    }
                    Expression::UnaryPostfix(postfix)
                        if matches!(postfix.operator, UnaryPostfixOperator::PostIncrement(_)) =>
                    {
                        (postfix.operand, None)
                    }
                    Expression::UnaryPrefix(UnaryPrefix {
                        operator: UnaryPrefixOperator::PreIncrement(_),
                        operand,
                    }) => (*operand, None),
                    _ => return false,
                };
                additions.push(Addition { local, amount, conditions: conditions.clone() });

                true
            }
            _ => false,
        }
    }
}

/// The type of the keys a `Map` of `collection` holds.
fn key_type(collection: &TUnion) -> Option<TUnion> {
    collection.types.iter().find_map(|atomic| match atomic {
        TAtomic::Array(TArray::Keyed(map)) => map.parameters.as_ref().map(|(key, _)| key.as_ref().clone()),
        _ => None,
    })
}

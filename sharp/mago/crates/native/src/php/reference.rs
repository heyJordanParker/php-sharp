//! Variables held by reference. Each names a value it holds together with others, in a local of its own.

use crate::mir::Type;
use mago_hash::HashSet;
use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::ForeachTarget;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Unsupported;
use super::boxed;
use super::included::lists_variables;
use super::scope;
use super::visit_code;
use crate::mir;

/// Gives each variable that `$one = &$other`, `$one = &$array[$key]`, `$array[$key] = &$other` or a closure's
/// `use (&$one)` names a shared value. No plain local holds such a variable, so every other use of it that reads none
/// is refused.
pub(super) fn declare_shared(body: &mut Body, statements: &[Statement<'_>], written: &mut Vec<mir::Statement>) {
    for name in shared_names(statements) {
        declare_one(body, name, written);
    }
    for name in body.lent.clone() {
        declare_one(body, &name, written);
    }
}

/// As [`declare_shared`], for each variable the function passes where the call keeps the reference.
pub(super) fn declare_kept(body: &mut Body, kept: &HashSet<Vec<u8>>, written: &mut Vec<mir::Statement>) {
    let mut names: Vec<_> = kept.iter().collect();
    names.sort_unstable();
    for name in names {
        declare_one(body, name, written);
    }
}

fn declare_one(body: &mut Body, name: &[u8], written: &mut Vec<mir::Statement>) {
    if body.shared.contains_key(name) {
        return;
    }
    let held = match body.names.remove(name) {
        Some(parameter) => boxed(body.locals[parameter.0], mir::Expression::Local(parameter)),
        None => mir::Expression::Null(mir::Type::Mixed),
    };
    let holder = body.temporary((mir::Type::Object, None));
    body.shared.insert(name.to_vec(), holder);
    let made = mir::Expression::Runtime("sharp_shared_new", mir::Type::Object, vec![held]);
    written.push(mir::Statement::Set(holder, made));
}

/// The variables every function reads and writes with no `global`, which a request holds. `$GLOBALS` is not one: it is
/// the array of a text's own variables.
const SUPERGLOBALS: [&[u8]; 8] =
    [b"$_SERVER", b"$_ENV", b"$_GET", b"$_POST", b"$_COOKIE", b"$_FILES", b"$_REQUEST", b"$_SESSION"];

/// Gives each superglobal the statements name the value the request holds, which is shared by every function.
pub(super) fn declare_superglobals<'arena>(
    body: &mut Body,
    statements: impl Iterator<Item = Node<'arena, 'arena>>,
    written: &mut Vec<mir::Statement>,
) {
    let mut names = Vec::new();
    for node in statements {
        superglobals(node, &mut names);
    }
    for name in names {
        body.names.remove(name);
        let holder = body.temporary((mir::Type::Object, None));
        body.shared.insert(name.to_vec(), holder);
        body.set.insert(name.to_vec());
        let asked = vec![mir::Expression::Text(name.to_vec())];
        let held = mir::Expression::Runtime("sharp_superglobal", mir::Type::Object, asked);
        written.push(mir::Statement::Set(holder, held));
    }
}

fn superglobals<'arena>(node: Node<'_, 'arena>, names: &mut Vec<&'arena [u8]>) {
    if let Node::DirectVariable(variable) = node
        && SUPERGLOBALS.contains(&variable.name)
        && !names.contains(&variable.name)
    {
        names.push(variable.name);
    }
    node.visit_children(&mut |child| superglobals(child, names));
}

/// A shared variable of a text's top-level statements, which the code that runs them holds by name.
pub(super) struct TopLevel {
    pub name: Vec<u8>,
    /// The local the variable starts in, as the code that runs the statements holds it.
    pub initial: mir::Local,
    pub holder: mir::Local,
}

/// As [`declare_shared`], for a text's top-level statements.
pub(super) fn declare_shared_at_top(
    body: &mut Body,
    statements: &[Statement<'_>],
    written: &mut Vec<mir::Statement>,
) -> Vec<TopLevel> {
    let mut started = Vec::new();
    let mut names: Vec<_> = shared_names(statements).into_iter().map(<[u8]>::to_vec).collect();
    for name in &body.lent {
        if !names.contains(name) {
            names.push(name.clone());
        }
    }
    for name in names {
        let initial = match body.names.get(&name) {
            Some(local) => *local,
            None => body.temporary((mir::Type::Mixed, None)),
        };
        body.names.insert(name.clone(), initial);
        started.push((name, initial));
    }
    declare_shared(body, statements, written);

    started
        .into_iter()
        .filter_map(|(name, initial)| {
            let holder = *body.shared.get(&name)?;
            let name = name.strip_prefix(b"$").unwrap_or(&name).to_vec();

            Some(TopLevel { name, initial, holder })
        })
        .collect()
}

/// Gives each `static` variable the statements declare a shared place, in a method that runs text, whose other
/// variables are plain locals.
pub(super) fn declare_statics(body: &mut Body, statements: &[Statement<'_>], written: &mut Vec<mir::Statement>) {
    let mut names = Vec::new();
    for statement in statements {
        statics_named(Node::Statement(statement), &mut names);
    }
    let mut unique: Vec<&[u8]> = Vec::with_capacity(names.len());
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    for name in unique {
        declare_one(body, name, written);
    }
}

fn statics_named<'arena>(node: Node<'_, 'arena>, names: &mut Vec<&'arena [u8]>) {
    if matches!(node, Node::Closure(_)) {
        return;
    }
    if let Node::Static(declared) = node {
        names.extend(declared.items.iter().map(|item| item.variable().name));
    }
    node.visit_children(&mut |child| statics_named(child, names));
}

/// The names the statements hold by reference, or none where they run text or list their variables, which reads each
/// from a plain local.
fn shared_names<'arena>(statements: &[Statement<'arena>]) -> Vec<&'arena [u8]> {
    let mut names = Vec::new();
    for statement in statements {
        let node = Node::Statement(statement);
        if scope::runs_text(node) || lists_variables(node) {
            return Vec::new();
        }
        referenced(node, &mut names);
    }
    let mut unique = Vec::with_capacity(names.len());
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }

    unique
}

fn referenced<'arena>(node: Node<'_, 'arena>, names: &mut Vec<&'arena [u8]>) {
    if let Node::Closure(closure) = node {
        // The closure's own statements name its own variables.
        let used = closure.use_clause.iter().flat_map(|clause| clause.variables.iter());
        names.extend(used.filter(|one| one.ampersand.is_some()).map(|one| one.variable.name));
        return;
    }
    if let Node::Assignment(assignment) = node
        && matches!(assignment.operator, AssignmentOperator::Assign(_))
        && let Expression::UnaryPrefix(prefix) = assignment.rhs
        && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
    {
        match (assignment.lhs, prefix.operand) {
            (Expression::Variable(Variable::Direct(one)), Expression::Variable(Variable::Direct(other))) => {
                names.extend([one.name, other.name]);
            }
            (Expression::Access(Access::Property(_)), Expression::Variable(Variable::Direct(other))) => {
                names.push(other.name);
            }
            (
                Expression::Variable(Variable::Direct(one)),
                Expression::Access(Access::StaticProperty(_) | Access::Property(_))
                | Expression::Call(Call::Method(_) | Call::StaticMethod(_) | Call::Function(_)),
            ) => {
                names.push(one.name);
            }
            (Expression::Variable(Variable::Direct(one)), Expression::ArrayAccess(_) | Expression::ArrayAppend(_)) => {
                names.push(one.name);
            }
            (
                Expression::ArrayAccess(_) | Expression::ArrayAppend(_),
                Expression::Variable(Variable::Direct(other)),
            ) => {
                names.push(other.name);
            }
            _ => {}
        }
    }
    if let Node::Foreach(each) = node {
        let value = match &each.target {
            ForeachTarget::Value(target) => target.value,
            ForeachTarget::KeyValue(target) => target.value,
        };
        names.extend(referenced_value(value));
    }
    if let Node::Static(declared) = node {
        names.extend(declared.items.iter().map(|item| item.variable().name));
    }
    visit_code(node, &mut |child| referenced(child, names));
}

/// Adds the name of each property that `$object->name = &$value` binds, which holds a shared value.
pub(super) fn bound_properties(node: Node<'_, '_>, found: &mut HashSet<Vec<u8>>) {
    if let Node::Assignment(assignment) = node
        && matches!(assignment.operator, AssignmentOperator::Assign(_))
        && let Expression::UnaryPrefix(prefix) = assignment.rhs
        && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
        && let Expression::Access(Access::Property(access)) = assignment.lhs
        && let ClassLikeMemberSelector::Identifier(name) = &access.property
    {
        found.insert(name.value.to_vec());
    }
    // A property a variable is bound to, or that is bound to another, holds a shared value.
    if let Node::Assignment(assignment) = node
        && matches!(assignment.operator, AssignmentOperator::Assign(_))
        && let Expression::UnaryPrefix(prefix) = assignment.rhs
        && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
    {
        if let Expression::Access(Access::StaticProperty(source)) = prefix.operand
            && let Variable::Direct(source) = &source.property
        {
            found.insert(source.name.strip_prefix(b"$").unwrap_or(source.name).to_vec());
        }
        // A variable binds only a property of `$this`, whose class is known.
        let into_property = matches!(assignment.lhs, Expression::Access(_));
        if let Expression::Access(Access::Property(source)) = prefix.operand
            && let ClassLikeMemberSelector::Identifier(source_name) = &source.property
            && (into_property
                || matches!(source.object, Expression::Variable(Variable::Direct(one)) if one.name == b"$this"))
        {
            found.insert(source_name.value.to_vec());
        }
    }
    // A property that a method declared with `&` returns holds a shared value.
    if let Node::Method(method) = node
        && method.ampersand.is_some()
    {
        returned_properties(node, found);
    }
    node.visit_children(&mut |child| bound_properties(child, found));
}

/// Adds the name of each property of `$this` that a `return` in the node gives.
fn returned_properties(node: Node<'_, '_>, found: &mut HashSet<Vec<u8>>) {
    if let Node::Return(statement) = node
        && let Some(Expression::Access(Access::Property(access))) = statement.value
        && matches!(access.object, Expression::Variable(Variable::Direct(one)) if one.name == b"$this")
        && let ClassLikeMemberSelector::Identifier(name) = &access.property
    {
        found.insert(name.value.to_vec());
    }
    node.visit_children(&mut |child| returned_properties(child, found));
}

/// The variable a loop's `&$value` names.
pub(super) fn referenced_value<'arena>(target: &Expression<'arena>) -> Option<&'arena [u8]> {
    match target {
        Expression::UnaryPrefix(prefix) if matches!(prefix.operator, UnaryPrefixOperator::Reference(_)) => {
            match prefix.operand {
                Expression::Variable(Variable::Direct(one)) => Some(one.name),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether the expression is `$target = &$source`, which binds the target to the source's reference.
pub(super) fn binds_reference(expression: &Expression<'_>) -> bool {
    let Expression::Assignment(assignment) = expression else {
        return false;
    };

    assignment.operator.is_assign()
        && matches!(assignment.rhs, Expression::UnaryPrefix(prefix) if matches!(prefix.operator, UnaryPrefixOperator::Reference(_)))
}

/// The shared variable the expression writes a part of, as `$one[] = 2` does.
pub(super) fn written_in_part<'arena>(body: &Body, expression: &Expression<'arena>) -> Option<&'arena [u8]> {
    match expression {
        Expression::Assignment(assignment) => part_of_shared(body, assignment.lhs),
        Expression::UnaryPostfix(unary) => part_of_shared(body, unary.operand),
        Expression::UnaryPrefix(unary) if unary.operator.is_increment_or_decrement() => {
            part_of_shared(body, unary.operand)
        }
        _ => None,
    }
}

/// The variable held by reference whose array holds the entry, at any depth.
pub(super) fn part_of_shared<'arena>(body: &Body, mut held: &Expression<'arena>) -> Option<&'arena [u8]> {
    if matches!(held, Expression::Variable(_)) {
        return None;
    }
    loop {
        held = match held {
            Expression::ArrayAccess(access) => access.array,
            Expression::ArrayAppend(append) => append.array,
            Expression::Variable(Variable::Direct(one)) => {
                return body.shared.contains_key(one.name).then_some(one.name);
            }
            _ => return None,
        };
    }
}

pub(super) fn calls(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::Call(_) | Node::Instantiation(_));
    node.visit_children(&mut |child| found = found || calls(child));

    found
}

/// The shared value the array's entry at the key comes to hold.
pub(super) fn entry_shared(body: &Body, place: mir::Place, key: mir::Local) -> mir::Expression {
    let any = matches!(place, mir::Place::Local(local) if body.locals[local.0] == Type::Mixed);
    let symbol = if any { "sharp_mixed_share" } else { "sharp_array_share" };
    let at = mir::Expression::Local(key);
    let at = if body.locals[key.0] == Type::Mixed { at } else { boxed(body.locals[key.0], at) };

    mir::Expression::Mutate(symbol, Box::new(place), vec![at], Some(Type::Object))
}

impl Front<'_> {
    /// The statements that bind the loop's variable to the entry of the array the loop walks, which the loop's own
    /// variable named: that array is the loop's alone, so its entries are shared in the local that holds it.
    pub(super) fn bound_own_entry(
        &self,
        body: &mut Body,
        each: &Foreach<'_>,
        name: &[u8],
        (array, key): (mir::Local, mir::Local),
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let Some(&holder) = body.shared.get(name) else {
            return self.refuse(each.expression, "A reference of this form");
        };
        body.set.insert(name.to_vec());

        Ok(vec![mir::Statement::Set(holder, entry_shared(body, mir::Place::Local(array), key))])
    }

    /// What a turn of `foreach ($array as &$value)` does first: `$value` comes to hold the entry's shared value.
    /// An array a variable variable names is read, has the entry shared, and is written back.
    pub(super) fn bound_entry(
        &mut self,
        body: &mut Body,
        each: &Foreach<'_>,
        name: &[u8],
        key: mir::Local,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let Some(&holder) = body.shared.get(name) else {
            return self.refuse(each.expression, "A reference of this form");
        };
        let mut turn = Vec::new();
        // An array held by reference is taken into a local of its own, which has the entry shared, and set back.
        if let Expression::Variable(Variable::Direct(array)) = each.expression
            && array.name != name
            && body.shared.contains_key(array.name)
        {
            self.with_shared(body, array.name, true, &mut turn, |front, body, turn| {
                let place = front.array_place(body, each.expression)?;
                body.set.insert(name.to_vec());
                turn.push(mir::Statement::Set(holder, entry_shared(body, place, key)));

                Ok(())
            })?;

            return Ok(turn);
        }
        // The array, where no place holds it: read each turn, and written back with the entry's reference in it.
        let mut copied = None;
        let (place, named) = match each.expression {
            // A property of an object whose class is found while the program runs is read, and written back.
            Expression::Access(Access::Property(access)) if self.found_by_name(body, access) => {
                (self.read_into_local(body, each.expression, &mut turn, &mut copied)?, None)
            }
            Expression::Variable(Variable::Direct(_)) | Expression::Access(_) => {
                (self.array_place(body, each.expression)?, None)
            }
            Expression::ArrayAccess(_) => (self.read_into_local(body, each.expression, &mut turn, &mut copied)?, None),
            Expression::Variable(variable) if body.named_variables.is_some() => {
                let array = body.temporary((Type::Mixed, None));
                let (read, _) = self.named_read(body, each.expression, variable)?;
                turn.push(mir::Statement::Set(array, read));

                (mir::Place::Local(array), Some((variable, array)))
            }
            _ => return self.refuse(each.expression, "A loop by reference over what is not a variable"),
        };
        let shared = entry_shared(body, place, key);
        body.set.insert(name.to_vec());
        turn.push(mir::Statement::Set(holder, shared));
        if let Some((variable, array)) = named {
            turn.push(self.named_set(body, variable, mir::Expression::Local(array))?);
        }
        if let Some(array) = copied {
            self.written_to(body, each.expression, mir::Expression::Local(array), &mut turn)?;
        }

        Ok(turn)
    }

    /// The place of a local that takes the array the expression reads, which a loop by reference then shares the
    /// entries of.
    fn read_into_local(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        turn: &mut Vec<mir::Statement>,
        copied: &mut Option<mir::Local>,
    ) -> Result<mir::Place, Unsupported> {
        let array = body.temporary((mir::Type::Mixed, None));
        let read = self.value_of(body, expression, mir::Type::Mixed)?;
        turn.push(mir::Statement::Set(array, read));
        *copied = Some(array);

        Ok(mir::Place::Local(array))
    }

    /// A write of a part of a shared variable, which a local of its own takes, holds the write and gives back.
    pub(super) fn write_shared_part(
        &mut self,
        body: &mut Body,
        name: &[u8],
        expression: &Expression<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        // With the local its only holder the write copies nothing. Code a call runs must still see the value.
        let alone = !calls(Node::Expression(expression));
        self.with_shared(body, name, alone, written, |front, body, written| {
            written.push(front.written_effect(body, expression)?);

            Ok(())
        })
    }

    /// Runs `write` while a local of its own holds the shared variable's value, which is set back after. `alone`
    /// empties the shared value meanwhile.
    pub(super) fn with_shared(
        &mut self,
        body: &mut Body,
        name: &[u8],
        alone: bool,
        written: &mut Vec<mir::Statement>,
        write: impl FnOnce(&mut Self, &mut Body, &mut Vec<mir::Statement>) -> Result<(), Unsupported>,
    ) -> Result<(), Unsupported> {
        let Some(holder) = body.shared.remove(name) else {
            return Err(self.unsupported("A write of a part of a variable not held by reference"));
        };
        let held = || mir::Expression::Local(holder);
        let shared = |symbol, kind, given| mir::Expression::Runtime(symbol, kind, given);
        let local = body.temporary((mir::Type::Mixed, None));
        written.push(mir::Statement::Set(local, shared("sharp_shared_get", mir::Type::Mixed, vec![held()])));
        if alone {
            let given = vec![held(), mir::Expression::Null(mir::Type::Mixed)];
            written.push(mir::Statement::Evaluate(shared("sharp_shared_set", mir::Type::Bool, given)));
        }
        body.names.insert(name.to_vec(), local);
        body.set.insert(name.to_vec());
        let ran = write(self, body, written);
        body.names.remove(name);
        body.shared.insert(name.to_vec(), holder);
        ran?;
        let given = vec![held(), mir::Expression::Local(local)];
        written.push(mir::Statement::Evaluate(shared("sharp_shared_set", mir::Type::Bool, given)));

        Ok(())
    }
}

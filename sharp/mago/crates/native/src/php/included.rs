//! `eval`, `include` and `require` in a text, whose code reads and writes the variables of the text that runs it.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Static;
use mago_syntax::cst::StaticItem;

use super::Body;
use super::Front;
use super::scope;
use super::visit_code;
use crate::front::Unsupported;
use crate::mir;

/// The name of the local that holds, as an array, the variables a text's code never names, which the code it runs set.
pub const REST: &[u8] = b"{rest}";

/// Gives each variable of statements that run code its local before they are written, since that code may set a
/// variable before the statements first name it, and one local for the variables they never name.
pub(super) fn declare_assigned(body: &mut Body, statements: &[Statement<'_>]) {
    if !statements
        .iter()
        .any(|statement| scope::runs_text(Node::Statement(statement)) || lists_variables(Node::Statement(statement)))
    {
        return;
    }
    declare_each(body, statements);
}

/// Gives each variable of the statements, and those they never name, a local of any type.
pub(super) fn declare_each(body: &mut Body, statements: &[Statement<'_>]) {
    let mut variables = Vec::new();
    for statement in statements {
        scope::variables(Node::Statement(statement), &mut variables);
    }
    variables.push(REST.to_vec());
    for name in variables {
        if !body.names.contains_key(&name) {
            let local = body.temporary((mir::Type::Mixed, None));
            body.names.insert(name, local);
        }
    }
}

pub(super) fn lists_variables(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::FunctionCall(call) if matches!(
        call.function,
        Expression::Identifier(name) if name.last_segment().eq_ignore_ascii_case(b"get_defined_vars")
    ));
    visit_code(node, &mut |child| found = found || lists_variables(child));

    found
}

impl Front<'_> {
    /// `static $name = value`: the variable holds the one value of this declaration, which the first call here makes.
    pub(super) fn declare_static(
        &mut self,
        body: &mut Body,
        declared: &Static<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        for item in declared.items.iter() {
            let variable = item.variable();
            let Some(&holder) = body.shared.get(variable.name).filter(|_| !self.script || !body.named.is_empty())
            else {
                return self.refuse(declared, "A `static` variable here");
            };
            // A text finds the value by name while it runs, and a compiled program keeps it in a field it knows.
            let (found, keep) = if self.script {
                let class = self.classes.get(self.text).map_or(b"".as_slice(), |class| class.name);
                let offset = variable.span.start.offset.to_string();
                let key = [self.file.as_bytes(), class, &body.named, offset.as_bytes()].join(&0);
                let key = super::boxed(mir::Type::Text, mir::Expression::Text(key));
                let held = vec![key.clone(), mir::Expression::Local(holder)];

                (
                    mir::Expression::Runtime("sharp_static_found", mir::Type::Object, vec![key]),
                    mir::Expression::Runtime("sharp_static_keep", mir::Type::Bool, held),
                )
            } else {
                let (object, class, at) = self.static_local(body, variable.span.start.offset)?;
                let value = Box::new(mir::Expression::Local(holder));
                let set = mir::Expression::SetField(Box::new(object.clone()), class, at, value);

                (mir::Expression::Field(Box::new(object), class, at), set)
            };
            written.push(mir::Statement::Set(holder, found));
            let value = match item {
                StaticItem::Concrete(item) => self.value_of(body, item.value, mir::Type::Mixed)?,
                StaticItem::Abstract(_) => mir::Expression::Null(mir::Type::Mixed),
            };
            let made = mir::Expression::Runtime("sharp_shared_new", mir::Type::Object, vec![value]);
            written.push(mir::Statement::If {
                condition: mir::Expression::IsNull(Box::new(mir::Expression::Local(holder))),
                then: vec![mir::Statement::Set(holder, made), mir::Statement::Evaluate(keep)],
                otherwise: Vec::new(),
            });
            body.set.insert(variable.name.to_vec());
        }

        Ok(())
    }

    /// The object, its class and the field that keep the `static` variable that stands at the offset: a closure's own
    /// object, or else the statics of the class the method is compiled for.
    fn static_local(
        &mut self,
        body: &Body,
        offset: u32,
    ) -> Result<(mir::Expression, mir::ClassId, usize), Unsupported> {
        if let Some(&(class, at)) = body.kept.get(&offset) {
            return Ok((mir::Expression::Local(mir::Local(0)), class, at));
        }
        if let Some(&(class, at)) = self.static_locals.get(&(self.class, self.text, offset)) {
            return Ok((mir::Expression::Statics(class), class, at));
        }
        let class = self.use_statics(self.class)?;
        let at = self.used[class.0].properties.len();
        self.used[class.0].properties.push(scope::kept(self.classes[self.class].full));
        self.static_locals.insert((self.class, self.text, offset), (class, at));

        Ok((mir::Expression::Statics(class), class, at))
    }

    /// What the interpreter runs the code with: what it runs, then each variable by its name and its local.
    pub(super) fn run_from_text(
        &self,
        body: &Body,
        symbol: &'static str,
        arguments: Vec<mir::Expression>,
    ) -> mir::Expression {
        self.with_variables(body, symbol, arguments)
    }

    /// PHP's `get_defined_vars` in a text.
    pub(super) fn defined_variables(&self, body: &Body) -> mir::Expression {
        self.with_variables(body, "sharp_variables", Vec::new())
    }

    fn with_variables(
        &self,
        body: &Body,
        symbol: &'static str,
        mut arguments: Vec<mir::Expression>,
    ) -> mir::Expression {
        let mut held: Vec<_> = body.names.iter().filter(|(name, _)| name.as_slice() != b"$this").collect();
        held.sort_unstable_by_key(|(_, local)| local.0);
        for (name, local) in held {
            let name = name.strip_prefix(b"$").unwrap_or(name);
            arguments.push(mir::Expression::Text(name.to_vec()));
            arguments.push(mir::Expression::Local(*local));
        }

        mir::Expression::Given(symbol, mir::Type::Mixed, arguments)
    }
}

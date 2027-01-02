//! A class a text names by an expression, which the program finds while it runs.

use std::collections::BTreeSet;

use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::StaticMethodCall;

use super::Body;
use super::Front;
use super::Value;
use super::parameters::ordered_by_name;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether the class before a `::` is what a value holds, as in `$class::make()`.
pub(super) fn held_by_value(class: &Expression<'_>) -> bool {
    !matches!(class, Expression::Identifier(_) | Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_))
}

/// Whether the access is `::class` of a value, as `$error::class`.
pub(super) fn asks_class_of_value(access: &ClassConstantAccess<'_>) -> bool {
    held_by_value(access.class)
        && matches!(&access.constant, ClassLikeConstantSelector::Identifier(name)
        if name.value.eq_ignore_ascii_case(b"class"))
}

/// The classes the program reads a constant of whose name it works out as it runs.
#[derive(Clone, Default)]
pub(super) struct Asked {
    /// Whether it may be of any class the program uses.
    any: bool,
    /// Each class the name is written of, which any below it may be.
    below: BTreeSet<usize>,
}

/// Gives the class of each `Name::class` in the code.
fn classes_written(node: Node<'_, '_>, found: &mut impl FnMut(&Expression<'_>)) {
    if let Node::ClassConstantAccess(access) = node
        && matches!(&access.constant, ClassLikeConstantSelector::Identifier(name) if name.value == b"class")
    {
        found(access.class);
    }
    node.visit_children(&mut |child| classes_written(child, found));
}

impl Front<'_> {
    /// `$class::method()`, whose class is a name or an object the value holds.
    pub(super) fn computed_static_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        call: &StaticMethodCall<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.value_of(body, call.class, mir::Type::Mixed)?;
        let method = match &call.method {
            ClassLikeMemberSelector::Identifier(name) => {
                super::boxed(mir::Type::Text, mir::Expression::Text(name.value.to_vec()))
            }
            ClassLikeMemberSelector::Variable(variable) => {
                let name = Expression::Variable(variable.clone());
                self.value_of(body, &name, mir::Type::Mixed)?
            }
            _ => return self.refuse(expression, "A call of a computed method"),
        };
        if ordered_by_name(call.argument_list.arguments.as_slice()) {
            let pair = [class, method].map(mir::Item::Next);
            let pair = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
            return self.spread_call(body, pair, call.argument_list.arguments.as_slice());
        }
        // A compiled program calls the pair the way it calls any value that names a method.
        if !self.script {
            let pair = [class, method].map(mir::Item::Next);
            let callee = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
            let mut passed = vec![callee];
            for argument in self.arguments(call.argument_list.arguments.as_slice())? {
                passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
            }
            // A class a value names may be any class of the program, so each has its tables.
            (self.runs_text, self.raises, self.reflects) = (true, true, true);

            return Ok(self.located(expression, mir::Expression::Runtime("sharp_call_value", mir::Type::Mixed, passed)));
        }
        let mut passed = vec![class, method];
        for argument in self.arguments(call.argument_list.arguments.as_slice())? {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        Ok(self.located(expression, mir::Expression::Runtime("sharp_call_computed", mir::Type::Mixed, passed)))
    }

    /// `self::$method()` and `static::{'name'.$part}()` in a static method, which call the class's static method the
    /// name gives.
    pub(super) fn computed_self_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        class: usize,
        selector: &ClassLikeMemberSelector<'_>,
        list: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let variable;
        let named = match selector {
            ClassLikeMemberSelector::Variable(held) => {
                variable = Expression::Variable(held.clone());
                &variable
            }
            ClassLikeMemberSelector::Expression(braced) => braced.expression,
            _ => return self.refuse(expression, "A call of a computed method"),
        };
        let arguments = list.arguments.as_slice();
        // A method of the class the code is in, or of one above it, runs on the object the code has. The runtime finds the
        // one of the object's own class, which is another where a class below declares it again.
        let on_this = body.names.contains_key(b"$this".as_slice()) && self.closure(self.class).contains(&class);
        let by_static = matches!(expression, Expression::Call(Call::StaticMethod(call)) if matches!(call.class, Expression::Static(_)));
        if self.script || on_this && !by_static && self.extended(class) {
            return self.refuse(expression, "A call of a computed method");
        }
        let holder = if on_this {
            super::boxed(mir::Type::Object, mir::Expression::Local(body.this()))
        } else {
            super::boxed(mir::Type::Text, mir::Expression::Text(self.classes[class].full.to_vec()))
        };
        let method = self.value_of(body, named, mir::Type::Mixed)?;
        let pair = [holder, method].map(mir::Item::Next);
        let callee = super::boxed(mir::Type::Array, mir::Expression::ArrayOf(pair.into()));
        if ordered_by_name(arguments) {
            (self.reflects, self.computed) = (true, true);

            return self.spread_call(body, callee, arguments);
        }
        let mut passed = vec![callee];
        for argument in self.arguments(arguments)? {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }
        (self.runs_text, self.raises, self.reflects) = (true, true, true);

        Ok(self.located(expression, mir::Expression::Runtime("sharp_call_value", mir::Type::Mixed, passed)))
    }

    /// `$class::NAME`, whose class the runtime looks the constant up in by name.
    pub(super) fn constant_of_value(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        access: &ClassConstantAccess<'_>,
    ) -> Result<Value, Unsupported> {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return self.refuse(expression, "A computed constant");
        };
        (self.computed, self.raises) = (true, true);
        self.asked_constants.insert(name.value.to_vec());
        let class = self.value_of(body, access.class, mir::Type::Mixed)?;
        let name = super::boxed(mir::Type::Text, mir::Expression::Text(name.value.to_vec()));

        // The class whose code reads, which may reach what is `protected` or `private`.
        let from = self.classes[self.class].full.to_vec();
        let from = super::boxed(mir::Type::Text, mir::Expression::Text(from));

        Ok((mir::Expression::Runtime("sharp_constant_of", mir::Type::Mixed, vec![class, name, from]), Type::Mixed))
    }

    /// Has each class that has a constant a value may name, so a text that names the class finds it.
    pub(super) fn use_constant_holders(&mut self) -> Result<(), Unsupported> {
        // `unserialize` and reflection find an enum's case by its name, as `constant` does.
        if self.unserializes || self.reflects && self.mirrors {
            let cases = (0..self.classes.len()).flat_map(|declared| self.cases_of(declared));
            let cases: Vec<_> = cases.map(|case| case.item.name().value.to_vec()).collect();
            self.asked_constants.extend(cases);
        }
        for named in self.asked_whole.below.clone() {
            for declared in self.below(named) {
                if self.classes[declared].has_objects() && !self.orphaned(declared) {
                    self.use_class(declared)?;
                }
            }
        }
        if self.asked_constants.is_empty() {
            return Ok(());
        }
        for declared in 0..self.classes.len() {
            let holds = self.asked_constants.iter().any(|name| self.holder_of(declared, name).is_some());
            if holds && self.classes[declared].has_objects() && !self.orphaned(declared) {
                self.use_class(declared)?;
            }
        }

        Ok(())
    }

    /// The names of the constants and the cases the class declares itself, or takes from a trait.
    fn constant_names(&self, class: usize) -> Vec<Vec<u8>> {
        let cases = self.cases_of(class).into_iter().map(|case| case.item.name().value.to_vec());
        let mut names: Vec<_> = cases.collect();
        for (_, member) in self.members_of(class) {
            if let ClassLikeMember::Constant(constant) = member {
                names.extend(constant.items.iter().map(|item| item.name.value.to_vec()));
            }
        }

        names
    }

    /// Has the program hold each constant a call of `constant` or `defined` with this argument may name.
    pub(super) fn ask_constants(&mut self, name: &Expression<'_>) {
        if let Expression::Literal(Literal::String(text)) = name {
            let text = text.value.unwrap_or_default();
            if let Some(at) = text.windows(2).position(|pair| pair == b"::") {
                self.computed = true;
                self.asked_constants.insert(text[at + 2..].to_vec());
            }
            return;
        }
        self.computed = true;
        // A name that says no class comes from elsewhere, and may be of any class the program uses.
        let mut named = Vec::new();
        classes_written(Node::Expression(name), &mut |class| named.push(self.class_of_name(class).ok()));
        self.asked_whole.any |= named.is_empty() || named.contains(&None);
        self.asked_whole.below.extend(named.into_iter().flatten());
    }

    /// Which of the class and those above it declares the constant or case, and its shape.
    fn holder_of(&self, declared: usize, name: &[u8]) -> Option<(usize, u8)> {
        self.closure(declared).into_iter().find_map(|held| {
            if self.cases_of(held).iter().any(|case| case.item.name().value == name) {
                return Some((held, mir::CASE));
            }
            self.members_of(held).into_iter().find_map(|(_, member)| {
                let ClassLikeMember::Constant(constant) = member else {
                    return None;
                };
                constant.items.iter().find(|item| item.name.value == name)?;

                Some((held, super::visibility_of(constant.modifiers.as_slice()).unwrap_or(0)))
            })
        })
    }

    /// Has each constant a value may name written, of the class at `place` of the used ones.
    pub(super) fn reach_constants(&mut self, place: usize) {
        let declared = self.used[place].declared;
        let mut asked: Vec<_> = self.asked_constants.iter().cloned().collect();
        let above = self.closure(declared);
        if self.asked_whole.any || self.asked_whole.below.iter().any(|named| above.contains(named)) {
            for held in above {
                asked.extend(self.constant_names(held));
            }
            asked.sort();
            asked.dedup();
        }
        for name in asked {
            let Some((held, shape)) = self.holder_of(declared, &name) else {
                continue;
            };
            let entry = [[mir::CONSTANT, shape].as_slice(), &name].concat();
            let function = self.function_bound(held, &entry, declared);
            let inherited = &mut self.used[place].inherited;
            if held != declared && !inherited.iter().any(|(_, held)| *held == function) {
                inherited.push((entry, function));
            }
        }
    }

    /// The function that gives the value of the constant or the case `class` declares.
    pub(super) fn constant_function(&mut self, class: usize, entry: &[u8]) -> Result<mir::Function, Unsupported> {
        let wanted = &entry[2..];
        let mut body = Body::default();
        let case = self.cases_of(class).iter().position(|case| case.item.name().value == wanted);
        let value = if let Some(case) = case {
            super::boxed(mir::Type::Object, mir::Expression::Case(self.use_class(class)?, case))
        } else {
            let found = self.members_of(class).into_iter().find_map(|(text, member)| {
                let ClassLikeMember::Constant(constant) = member else {
                    return None;
                };

                Some((text, constant.items.iter().find(|item| item.name.value == wanted)?.value))
            });
            let Some((text, value)) = found else {
                return Err(self.unsupported("A constant the class does not declare"));
            };
            let outer = self.enter((class, text));
            let value = self.value_of(&mut body, value, mir::Type::Mixed);
            self.enter(outer);
            value?
        };
        let returns = Some((Type::Mixed, None));

        Ok(self.written(class, entry, 0, body, returns, vec![mir::Statement::Return(Some(value))]))
    }

    pub(super) fn class_of_value(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        value: &Expression<'_>,
    ) -> Result<Value, Unsupported> {
        // A package's compiled code calls the function by its row, and a script by its name.
        if !self.script {
            return self.library_call(body, expression, b"get_class", &[value]);
        }
        let line = self.line_of(expression).to_string();
        let site = [b"get_class".as_slice(), self.file.as_bytes(), line.as_bytes()];

        self.named_call(body, "sharp_call_function", &site, &[value])
    }
}

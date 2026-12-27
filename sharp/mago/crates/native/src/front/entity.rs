//! What `Sharp.Data` reads of the entity classes, spec section 25, which the build writes as two functions: one gives
//! what a class maps to, and one makes an object of it from a row. Each takes the class by the name PHP writes.

use mago_sharp_bridge::Datum;
use mago_sharp_bridge::Entity;
use mago_sharp_bridge::Row;
use mago_sharp_bridge::Write;
use mago_sharp_bridge::entity;
use mago_syntax::cst::Expression;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Specialization;
use super::Tables;
use super::Unsupported;
use super::Use;
use super::members::classes;
use super::members::listed;
use super::members::thrown;
use super::reflect::by_text;
use super::setter;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const MAPPING: &str = "entityMapping";
const ROW: &str = "entityRow";

impl<'program> Front<'program, '_> {
    /// What `Internal.entityMapping` gives for the class PHP names `class`.
    pub(super) fn entity_mapping(
        &self,
        body: &mut Body<'_>,
        class: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let values = vec![self.expression(body, class)?];
        let function = match body.tables.reflection(MAPPING) {
            Some(function) => function,
            None => self.mapping_function(body.tables),
        };

        Ok(mir::Expression::Call(function, values))
    }

    /// What `Internal.entityRow` gives for the class PHP names `class` and the values of a row.
    pub(super) fn entity_row(
        &self,
        body: &mut Body<'_>,
        class: &Expression<'program>,
        values: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.expression(body, class)?;
        let values = self.expression_as(body, values, Some(Type::List(Element::Mixed)))?;
        let function = match body.tables.reflection(ROW) {
            Some(function) => function,
            None => self.row_function(body.tables),
        };

        Ok(mir::Expression::Call(function, vec![class, values]))
    }

    /// Each entity class the program holds, with its name and what the build knows of it.
    fn entities(&self, tables: &Tables) -> Vec<(Instance, Vec<u8>, Entity)> {
        let entities = classes(tables).into_iter().filter_map(|(instance, text)| {
            let declared = tables.templates.get(&instance.class)?;
            let found = entity(self.checked.types(), &text, declared.empty_constructor)?;

            Some((instance, text, found))
        });

        entities.collect()
    }

    fn mapping_function(&self, tables: &Tables) -> mir::FunctionId {
        let held = mir::Local(0);
        let mut arms = Vec::new();
        for (_, text, found) in self.entities(tables) {
            arms.push((text, self.datum(&found.mapping)));
        }
        let found = by_text(arms, held, &mir::Expression::Null(Type::Mixed));

        tables.reflecting(MAPPING, 1, vec![Type::Text], Type::Mixed, found)
    }

    /// One value of a mapping, as a value of any type.
    fn datum(&self, datum: &Datum) -> mir::Expression {
        let boxed = |kind, value| mir::Expression::Boxed(kind, Box::new(value));
        let text = |text: Vec<u8>| boxed(Type::Text, mir::Expression::Text(text));

        match datum {
            Datum::Null => mir::Expression::Null(Type::Mixed),
            Datum::Bool(value) => boxed(Type::Bool, mir::Expression::Bool(*value)),
            Datum::Text(held) => text(held.clone()),
            Datum::Class(name) => {
                // The program holds the record of each class whose class value a mapping gives.
                let named = Instance { class: name.to_ascii_lowercase(), arguments: Vec::new() };
                self.used.borrow_mut().insert(Specialization(Use::Named(Concrete::Object(named))));

                text(name.clone())
            }
            // A class value writes a namespace with `\`, as PHP does.
            Datum::Type(written) => text(written.bytes().map(|byte| if byte == b'.' { b'\\' } else { byte }).collect()),
            Datum::List(values) => {
                let values = values.iter().map(|value| self.datum(value)).collect();

                let list = mir::Expression::List(Element::Mixed, values);

                mir::Expression::Collected(b"La".to_vec(), Box::new(list))
            }
        }
    }

    fn row_function(&self, tables: &Tables) -> mir::FunctionId {
        let [class, values] = [0, 1].map(mir::Local);
        let unread = || thrown("A row of this class is not compiled yet.", Type::Mixed);
        let mut arms = Vec::new();
        for (instance, text, found) in self.entities(tables) {
            let made = match found.row {
                Row::NoObject => Some(mir::Expression::Null(Type::Mixed)),
                Row::Refused(message) => {
                    let message = Box::new(mir::Expression::Text(message.into_bytes()));
                    let error = mir::Expression::Exception(mir::Exception::Argument, message);

                    Some(mir::Expression::Throw(Box::new(error), Type::Mixed))
                }
                Row::Object { arguments, writes } => self.row_object(tables, &instance, &arguments, &writes, values),
            };
            arms.push((text, made.unwrap_or_else(unread)));
        }
        let found = by_text(arms, class, &unread());
        let locals = vec![Type::Text, Type::List(Element::Mixed), Type::Object];

        tables.reflecting(ROW, 2, locals, Type::Mixed, found)
    }

    /// The object of `instance` made from the row in `values`, or none where it is not compiled.
    fn row_object(
        &self,
        tables: &Tables,
        instance: &Instance,
        arguments: &[(Option<Vec<u8>>, usize)],
        writes: &[Write],
        values: mir::Local,
    ) -> Option<mir::Expression> {
        let object = mir::Local(2);
        let declared = tables.templates.get(&instance.class)?;
        let value = |place: usize| {
            let place = mir::Expression::Int(i64::try_from(place).unwrap_or(i64::MAX));

            mir::Expression::Index(Box::new(mir::Expression::Local(values)), Box::new(place), Type::Mixed)
        };
        let checked = |holds: mir::Expression, read: mir::Expression, gives: Type, name: &[u8]| {
            let message = [b"A row's value is not of the type of `".as_slice(), name, b"`."].concat();
            let message = Box::new(mir::Expression::Text(message));
            let error = mir::Expression::Exception(mir::Exception::Type, message);
            let wrong = mir::Expression::Throw(Box::new(error), gives);

            mir::Expression::Conditional(Box::new(holds), Box::new(read), Box::new(wrong))
        };

        let parameters = declared.reflected.as_ref().map_or(&[][..], |reflected| reflected.parameters.as_slice());
        let mut passed = Vec::new();
        for (position, parameter) in parameters.iter().enumerate() {
            let place = arguments.iter().enumerate().find_map(|(at, (name, place))| {
                let given = name.as_ref().map_or(at == position, |name| *name == parameter.name);

                given.then_some(*place)
            });
            let kind = parameter.written.with(&[])?;
            passed.push(match place {
                Some(place) => {
                    let (holds, read) = self.assigned(tables, &kind, &value(place))?;

                    checked(holds, read, kind.kind(), &parameter.name)
                }
                None => self.defaulted(tables, parameter.default.as_ref()?, &kind)?,
            });
        }
        let class = self.info(tables, instance)?;
        let constructor = self.method_of(tables, instance, CONSTRUCTOR, Vec::new())?;
        if constructor.parameters.len() != passed.len() {
            return None;
        }

        let (members, bound) = listed(tables, instance)?;
        let mut written = Vec::new();
        for write in writes {
            let (declaring, member) = members.iter().find(|(_, member)| member.name == write.name)?;
            let kind = member.written.as_ref()?.with(&bound)?;
            let (holds, read) = self.assigned(tables, &kind, &value(write.place))?;
            let read = checked(holds, read, kind.kind(), &write.name);
            let receiver = mir::Expression::Local(object);
            // The entity's own `set` runs, and another class's property is filled past its own.
            let set = if write.own { self.accessor(tables, instance, &setter(&write.name)) } else { None };
            written.push(match set {
                Some((set, ..)) => set.call(vec![receiver, read]),
                None => {
                    let owner = Instance { class: declaring.to_vec(), arguments: Vec::new() };
                    let owner = self.info(tables, &owner)?;
                    let (index, _) = owner.fields.get(&member.name)?;

                    mir::Expression::SetField(Box::new(receiver), owner.id, *index, Box::new(read))
                }
            });
        }

        let made = mir::Expression::New(class.id, constructor.id, passed);
        let made = mir::Expression::Assign(object, Box::new(made));
        let filled = written
            .into_iter()
            .rev()
            .fold(mir::Expression::Local(object), |next, write| mir::Expression::Then(Box::new(write), Box::new(next)));
        let done = mir::Expression::Then(Box::new(made), Box::new(filled));

        Some(mir::Expression::Boxed(Type::Object, Box::new(done)))
    }
}

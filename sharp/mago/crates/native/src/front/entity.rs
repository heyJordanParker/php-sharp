//! What `Sharp.Data` reads of the entity classes, spec section 25, which the build writes as functions: what a class maps
//! to, an object of it from a row, the values an object holds, and whether they are those of a row. Each takes the class
//! by the name PHP writes.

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
use super::values::boxed;
use super::values::is_boxed;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const MAPPING: &str = "entityMapping";
const ROW: &str = "entityRow";
const ROW_AT: &str = "entityRowAt";
const VALUES: &str = "entityValues";
const IS_ROW: &str = "entityIsRow";

/// Where a row function reads the value of a column: a list of the row's values, or a row of the driver's answer.
#[derive(Clone, Copy)]
enum From {
    Values(mir::Local),
    Answer(mir::Local, mir::Local),
}

impl From {
    /// The column as the `int` or `string` that `kind` names: an answer whose column is of that type gives it straight,
    /// and every other column is read and checked as `general` does.
    fn straight(self, place: usize, kind: &Concrete, general: mir::Expression) -> mir::Expression {
        let Self::Answer(answer, row) = self else {
            return general;
        };
        let (is, read, gives) = match kind {
            Concrete::Value(Type::Int) => ("sharp_database_is_int", "sharp_database_int", Type::Int),
            Concrete::Value(Type::Text) => ("sharp_database_is_text", "sharp_database_text", Type::Text),
            _ => return general,
        };
        let place = mir::Expression::Int(i64::try_from(place).unwrap_or(i64::MAX));
        let values = vec![mir::Expression::Local(answer), mir::Expression::Local(row), place];
        let holds = mir::Expression::Runtime(is, Type::Bool, values.clone());
        let read = mir::Expression::Runtime(read, gives, values);

        mir::Expression::Conditional(Box::new(holds), Box::new(read), Box::new(general))
    }

    fn column(self, place: usize) -> mir::Expression {
        let place = mir::Expression::Int(i64::try_from(place).unwrap_or(i64::MAX));
        match self {
            Self::Values(values) => {
                mir::Expression::Index(Box::new(mir::Expression::Local(values)), Box::new(place), Type::Mixed)
            }
            Self::Answer(answer, row) => {
                let values = vec![mir::Expression::Local(answer), mir::Expression::Local(row), place];

                mir::Expression::Runtime("sharp_database_column", Type::Mixed, values)
            }
        }
    }
}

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
            None => {
                let [class, values, object, cell] = [0, 1, 2, 3].map(mir::Local);
                let locals = vec![Type::Text, Type::List(Element::Mixed), Type::Object, Type::Mixed];

                self.row_function(body.tables, ROW, locals, class, From::Values(values), [object, cell])
            }
        };

        Ok(mir::Expression::Call(function, vec![class, values]))
    }

    /// What `Internal.entityRowAt` gives for the class PHP names `class` and a row of the driver's answer.
    pub(super) fn entity_row_at(
        &self,
        body: &mut Body<'_>,
        [class, answer, row]: [&Expression<'program>; 3],
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.expression(body, class)?;
        let answer = self.expression_as(body, answer, Some(Type::Text))?;
        let row = self.expression_as(body, row, Some(Type::Int))?;
        let function = match body.tables.reflection(ROW_AT) {
            Some(function) => function,
            None => {
                let [class, answer, row, object, cell] = [0, 1, 2, 3, 4].map(mir::Local);
                let locals = vec![Type::Text, Type::Text, Type::Int, Type::Object, Type::Mixed];

                self.row_function(body.tables, ROW_AT, locals, class, From::Answer(answer, row), [object, cell])
            }
        };

        Ok(mir::Expression::Call(function, vec![class, answer, row]))
    }

    /// What `Internal.entityValues` gives for the class PHP names `class` and an object of it.
    pub(super) fn entity_values(
        &self,
        body: &mut Body<'_>,
        class: &Expression<'program>,
        entity: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let arguments = vec![self.expression(body, class)?, self.expression_as(body, entity, Some(Type::Object))?];
        let function = match body.tables.reflection(VALUES) {
            Some(function) => function,
            None => self.values_function(body.tables),
        };

        Ok(mir::Expression::Call(function, arguments))
    }

    fn values_function(&self, tables: &Tables) -> mir::FunctionId {
        let [class, object] = [0, 1].map(mir::Local);
        let arms = self.entities(tables).into_iter().filter_map(|(instance, text, found)| {
            let Datum::List(mapping) = &found.mapping else { return None };
            let Some(Datum::List(columns)) = mapping.get(1) else { return None };
            let values: Option<Vec<_>> =
                columns.iter().map(|column| self.stored_value(tables, &instance, column, object)).collect();

            Some((text, mir::Expression::List(Element::Mixed, values?)))
        });
        let gives = Type::List(Element::Mixed);
        let found = by_text(arms.collect(), class, &mir::Expression::Null(gives));

        tables.reflecting(VALUES, 2, vec![Type::Text, Type::Object], gives, found)
    }

    /// What `Internal.entityIsRow` gives for the class PHP names `class`, a row of the driver's answer and an object.
    pub(super) fn entity_is_row(
        &self,
        body: &mut Body<'_>,
        [class, answer, row, entity]: [&Expression<'program>; 4],
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.expression(body, class)?;
        let answer = self.expression_as(body, answer, Some(Type::Text))?;
        let row = self.expression_as(body, row, Some(Type::Int))?;
        let entity = self.expression_as(body, entity, Some(Type::Object))?;
        let function = match body.tables.reflection(IS_ROW) {
            Some(function) => function,
            None => self.is_row_function(body.tables),
        };

        Ok(mir::Expression::Call(function, vec![class, answer, row, entity]))
    }

    fn is_row_function(&self, tables: &Tables) -> mir::FunctionId {
        let [class, answer, row, object] = [0, 1, 2, 3].map(mir::Local);
        let arms = self.entities(tables).into_iter().filter_map(|(instance, text, found)| {
            let Datum::List(mapping) = &found.mapping else { return None };
            let Some(Datum::List(columns)) = mapping.get(1) else { return None };
            let same: Option<Vec<_>> = columns
                .iter()
                .enumerate()
                .map(|(place, column)| self.same_column(tables, &instance, column, object, [answer, row], place))
                .collect();
            let same = same?.into_iter().rev();

            Some((text, same.reduce(|next, one| mir::Expression::And(Box::new(one), Box::new(next)))?))
        });
        let found = by_text(arms.collect(), class, &mir::Expression::Bool(false));
        let locals = vec![Type::Text, Type::Text, Type::Int, Type::Object];

        tables.reflecting(IS_ROW, 4, locals, Type::Bool, found)
    }

    /// Whether `object`, one of `instance`, holds the value at `place` of a row of the answer, for a column that is an
    /// `int` or a `string` of its own, and none for another.
    fn same_column(
        &self,
        tables: &Tables,
        instance: &Instance,
        column: &Datum,
        object: mir::Local,
        [answer, row]: [mir::Local; 2],
        place: usize,
    ) -> Option<mir::Expression> {
        let Datum::List(column) = column else { return None };
        let [Datum::Class(_), Datum::Text(name), ..] = column.as_slice() else { return None };
        let (members, bound) = listed(tables, instance)?;
        let (declaring, member) = members.into_iter().find(|(_, member)| member.name == *name)?;
        let declaring = Instance { class: declaring.to_vec(), arguments: Vec::new() };
        if member.accessors?[0] {
            return None;
        }
        let same = match member.written.as_ref()?.with(&bound)? {
            Concrete::Value(Type::Int) => "sharp_database_same_int",
            Concrete::Value(Type::Text) => "sharp_database_same_text",
            _ => return None,
        };
        let class = self.info(tables, &declaring)?;
        let (index, _) = class.fields.get(name)?;
        let receiver = || Box::new(mir::Expression::Local(object));
        let held = mir::Expression::Field(receiver(), class.id, *index);
        let place = mir::Expression::Int(i64::try_from(place).ok()?);
        let values = vec![mir::Expression::Local(answer), mir::Expression::Local(row), place, held];

        let same = mir::Expression::Runtime(same, Type::Bool, values);
        if !self.may_be_unwritten(tables, &declaring, member) {
            return Some(same);
        }
        let is_written = mir::Expression::IsWritten(receiver(), class.id, *index);

        Some(mir::Expression::And(Box::new(is_written), Box::new(same)))
    }

    /// The value that `object`, one of `instance`, holds for a column of its mapping, null where it was not written yet,
    /// or none where its read is not compiled.
    fn stored_value(
        &self,
        tables: &Tables,
        instance: &Instance,
        column: &Datum,
        object: mir::Local,
    ) -> Option<mir::Expression> {
        let Datum::List(column) = column else { return None };
        let [Datum::Class(_), Datum::Text(name), ..] = column.as_slice() else { return None };
        let (members, bound) = listed(tables, instance)?;
        let (declaring, member) = members.into_iter().find(|(_, member)| member.name == *name)?;
        let kind = member.written.as_ref()?.with(&bound)?;
        if !is_boxed(tables, &kind) {
            return None;
        }
        let declaring = Instance { class: declaring.to_vec(), arguments: Vec::new() };
        let receiver = || Box::new(mir::Expression::Local(object));
        let stored = || {
            let class = self.info(tables, &declaring)?;
            let (index, _) = class.fields.get(name)?;

            Some((class.id, *index))
        };
        let held = kind.kind();
        let value = if member.accessors?[0] {
            // A `T?` that is not counted is read twice, which would run the accessor twice.
            if held.is_maybe() {
                return None;
            }
            let (get, ..) = self.accessor(tables, &declaring, name)?;

            mir::Expression::Boxed(held, Box::new(get.call(vec![*receiver()])))
        } else {
            let (class, index) = stored()?;

            boxed(held, mir::Expression::Field(receiver(), class, index))
        };
        if !self.may_be_unwritten(tables, &declaring, member) {
            return Some(value);
        }
        let (class, index) = stored()?;
        let is_written = Box::new(mir::Expression::IsWritten(receiver(), class, index));

        Some(mir::Expression::Conditional(is_written, Box::new(value), Box::new(mir::Expression::Null(Type::Mixed))))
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

    /// The function `name`, whose `locals` are its parameters, the object it makes and the column it holds, which gives
    /// an object of the class that `class` names from the columns `from` reads.
    fn row_function(
        &self,
        tables: &Tables,
        name: &'static str,
        locals: Vec<Type>,
        class: mir::Local,
        from: From,
        [object, cell]: [mir::Local; 2],
    ) -> mir::FunctionId {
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
                Row::Object { arguments, writes } => {
                    self.row_object(tables, &instance, &arguments, &writes, from, [object, cell])
                }
            };
            arms.push((text, made.unwrap_or_else(unread)));
        }
        let found = by_text(arms, class, &unread());

        tables.reflecting(name, locals.len() - 2, locals, Type::Mixed, found)
    }

    /// The object of `instance` made from the row in `values`, or none where it is not compiled.
    fn row_object(
        &self,
        tables: &Tables,
        instance: &Instance,
        arguments: &[(Option<Vec<u8>>, usize)],
        writes: &[Write],
        from: From,
        [object, cell]: [mir::Local; 2],
    ) -> Option<mir::Expression> {
        let declared = tables.templates.get(&instance.class)?;
        // Each column is read once, into `cell`, since the answer makes its value anew at each read.
        let value = mir::Expression::Local(cell);
        let held = |place: usize, then: mir::Expression| {
            let read = mir::Expression::Assign(cell, Box::new(from.column(place)));

            mir::Expression::Then(Box::new(read), Box::new(then))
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
                    let (holds, read) = self.assigned(tables, &kind, &value)?;
                    let general = held(place, checked(holds, read, kind.kind(), &parameter.name));

                    from.straight(place, &kind, general)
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
            let (holds, read) = self.assigned(tables, &kind, &value)?;
            let general = held(write.place, checked(holds, read, kind.kind(), &write.name));
            let read = from.straight(write.place, &kind, general);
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

//! What `Json.parse` of a type builds from a text at once, where the text holds what the type says. A type with a part
//! that is read some other way has no plan, and is read through a value of any type.

use super::CONSTRUCTOR;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Kind;
use super::Tables;
use super::parse::union_of;
use super::parse::variants;
use crate::mir;
use crate::mir::Type;

/// How many classes, and how many enums, one plan can name: each is one byte of a shape.
const MOST: usize = 200;

/// How many fields a class of a plan can have: the reader keeps which it saw in one word.
const FIELDS: usize = 64;

struct Planner<'front, 'program, 'checked> {
    front: &'front Front<'program, 'checked>,
    tables: &'front Tables,
    plan: mir::Plan,
    /// The class at each place of the plan, which is named before its fields are, as it may hold its own kind.
    classes: Vec<Instance>,
}

impl Front<'_, '_> {
    /// The plan of the type, or none for a type of which some part is read another way.
    pub(super) fn plan(&self, tables: &Tables, read: &Concrete) -> Option<mir::Plan> {
        let plan = mir::Plan { shape: Vec::new(), classes: Vec::new(), enums: Vec::new() };
        let mut planner = Planner { front: self, tables, plan, classes: Vec::new() };
        let shape = planner.shape(read)?;
        planner.plan.shape = shape;

        // The runtime gives the value as one pointer.
        matches!(read, Concrete::Object(_) | Concrete::List(_) | Concrete::Map(..)).then_some(planner.plan)
    }
}

impl Planner<'_, '_, '_> {
    fn shape(&mut self, kind: &Concrete) -> Option<Vec<u8>> {
        Some(match kind {
            Concrete::Value(Type::Int) => vec![b'i'],
            Concrete::Value(Type::Float) => vec![b'f'],
            Concrete::Value(Type::Bool) => vec![b'b'],
            Concrete::Value(Type::Text) => vec![b's'],
            Concrete::Nullable(held) if !matches!(**held, Concrete::Nullable(_)) => [vec![b'?'], self.shape(held)?].concat(),
            // An element that can be null is held as a value of any type.
            Concrete::List(element) if !matches!(**element, Concrete::Nullable(_)) => {
                [vec![b'L'], self.shape(element)?].concat()
            }
            Concrete::Map(key, value)
                if matches!(**key, Concrete::Value(Type::Text)) && !matches!(**value, Concrete::Nullable(_)) =>
            {
                [vec![b'M', b's'], self.shape(value)?].concat()
            }
            Concrete::Object(instance) => self.object(instance)?,
            _ => return None,
        })
    }

    fn object(&mut self, instance: &Instance) -> Option<Vec<u8>> {
        let template = self.tables.templates.get(&instance.class)?;
        let reads_itself = template.methods.iter().any(|method| method.name == b"parse" && method.is_static);
        if instance.class.starts_with(b"sharp\\") || !variants(self.tables, &instance.class).is_empty() {
            return None;
        }
        if template.kind == Kind::Enum {
            return self.cases(instance);
        }
        if reads_itself || template.backed || template.is_abstract || template.variant.is_some() {
            return None;
        }
        if let Some(place) = self.classes.iter().position(|class| class == instance) {
            return Some(vec![b'O', u8::try_from(place).ok()?]);
        }
        let place = self.classes.len();
        if place >= MOST {
            return None;
        }
        let info = self.front.info(self.tables, instance)?;
        let signature = self.front.method_of(self.tables, instance, CONSTRUCTOR, Vec::new())?;
        let Some(mir::Json::Object { tag: None, fields }) = &template.json else {
            return None;
        };
        self.classes.push(instance.clone());
        let planned = mir::PlannedClass {
            class: info.id,
            constructor: signature.id,
            arguments: Vec::new(),
            fields: Vec::new(),
        };
        self.plan.classes.push(planned);

        // As the reader of the class takes them, in `read_fields`.
        let taken: Vec<Vec<u8>> = match &template.reflected {
            Some(reflected) => reflected.parameters.iter().map(|parameter| parameter.name.clone()).collect(),
            None => {
                template.fields.iter().map(|(name, _)| name.clone()).filter(|name| !name.starts_with(b"#")).collect()
            }
        };
        let constructor = template.methods.iter().find(|method| method.name == CONSTRUCTOR);
        let types = constructor.map(|method| method.parameters.as_slice()).unwrap_or_default();
        let mut arguments = vec![None; types.len()];
        let mut writes = Vec::new();
        for mir::Member { key, held: name, omits_null, sealed } in fields {
            if !sealed.is_empty() || union_of(self.tables, template, name).is_some() {
                return None;
            }
            let position = taken.iter().take(types.len()).position(|taken| taken == name);
            let kind = match position {
                Some(position) => types.get(position),
                None => template.fields.iter().find(|(field, _)| field == name).map(|(_, kind)| kind),
            };
            let kind = kind?.with(&info.arguments)?;
            let default =
                position.and_then(|position| template.reflected.as_ref()?.parameters.get(position)?.default.as_ref());
            let missing = if let Some(default) = default {
                match self.front.filled_default(self.tables, default, kind.kind()) {
                    Some(value) => mir::Missing::Value(value),
                    None => mir::Missing::Refused,
                }
            } else if position.is_none() && template.initialized.contains(name) {
                mir::Missing::Kept
            } else if *omits_null || matches!(kind, Concrete::Nullable(_)) {
                mir::Missing::Value(mir::Expression::Null(kind.kind()))
            } else {
                mir::Missing::Refused
            };
            let field = mir::PlannedField { key: key.clone(), shape: self.shape(&kind)?, missing };
            match position {
                Some(position) => *arguments.get_mut(position)? = Some(field),
                None => writes.push((info.fields.get(name.as_slice())?.0, field)),
            }
        }
        if fields.len() > FIELDS {
            return None;
        }
        let planned = self.plan.classes.get_mut(place)?;
        planned.arguments = arguments.into_iter().collect::<Option<_>>()?;
        planned.fields = writes;

        Some(vec![b'O', u8::try_from(place).ok()?])
    }

    fn cases(&mut self, instance: &Instance) -> Option<Vec<u8>> {
        let template = self.tables.templates.get(&instance.class)?;
        let info = self.front.info(self.tables, instance)?;
        let place = self.plan.enums.len();
        if !template.backed || template.cases.is_empty() || place >= MOST {
            return None;
        }
        let cases = template.cases.iter().map(|(name, value)| Some((value.clone()?, *info.cases.get(name)?)));
        self.plan.enums.push((info.id, cases.collect::<Option<_>>()?));

        Some(vec![b'E', u8::try_from(place).ok()?])
    }
}

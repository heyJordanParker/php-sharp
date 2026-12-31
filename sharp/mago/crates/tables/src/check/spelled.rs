//! A type as compiling writes it into the compiled program, the one PHP# spelling the engine parses: a class by its
//! full dotted name, a class's type parameter as `$` and its place, and a method's as `#` and its place.

use super::Classes;
use crate::NodeKind;
use crate::types::INTERSECTION;
use crate::types::MIXED;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

impl Classes<'_> {
    /// The text of the type `of`.
    #[must_use]
    pub fn spelled(&self, of: TypeId) -> String {
        let made = &self.types.all[of as usize];
        let parts =
            |from: usize| made.arguments.iter().skip(from).map(|&one| self.spelled(one)).collect::<Vec<_>>().join(", ");

        match made.shape {
            Shape::Never => "never".to_owned(),
            Shape::Null => "null".to_owned(),
            Shape::Void => "void".to_owned(),
            Shape::Bool | Shape::Literal => "bool".to_owned(),
            Shape::Int => "int".to_owned(),
            Shape::Float => "float".to_owned(),
            Shape::Text => "string".to_owned(),
            Shape::Any if of == MIXED => "Any".to_owned(),
            Shape::Any if made.key == INTERSECTION => {
                let mut members: Vec<String> = made.arguments.iter().map(|&one| self.spelled(one)).collect();
                members.sort_unstable();
                members.dedup();

                members.join(" & ")
            }
            Shape::Object => "Object".to_owned(),
            Shape::Class if self.is_class_value(made.key) => format!("Class<{}>", parts(0)),
            Shape::Class => {
                let name = self.class_name(made.key).unwrap_or_default();

                if made.arguments.is_empty() { name } else { format!("{name}<{}>", parts(0)) }
            }
            // A collection written bare, as `is Map`, is its name alone.
            Shape::List if made.arguments.is_empty() => "List".to_owned(),
            Shape::Set if made.arguments.is_empty() => "Set".to_owned(),
            Shape::Map if made.arguments.is_empty() => "Map".to_owned(),
            Shape::Iterable if made.arguments.is_empty() => "Iterable".to_owned(),
            Shape::List => format!("List<{}>", parts(0)),
            Shape::Case => {
                let held = &self.types.all[made.arguments[0] as usize];
                let name = self.declarations.classes[held.key as usize].name;
                let name = String::from_utf8_lossy(self.tables.names.text(name)).replace('\\', ".");
                let case = String::from_utf8_lossy(self.tables.names.text(made.key));
                let given = held.arguments.iter().map(|&one| self.spelled(one)).collect::<Vec<_>>().join(", ");

                if given.is_empty() { format!("{name}.{case}") } else { format!("{name}.{case}<{given}>") }
            }
            Shape::Set => format!("Set<{}>", parts(0)),
            Shape::Map => format!("Map<{}>", parts(0)),
            Shape::Iterable => format!("Iterable<{}>", parts(0)),
            Shape::Tuple => format!("[{}]", parts(0)),
            Shape::Function => {
                let result = made.arguments.first().map_or_else(|| "void".to_owned(), |&one| self.spelled(one));

                // The first list a `uses` writes has the key after that of a function with none.
                let listed = (made.key & 0x8000_0000 == 0).then(|| made.key.checked_sub(2)).flatten();
                let mut uses: Vec<String> = listed
                    .and_then(|place| self.uses.get(place as usize))
                    .into_iter()
                    .flatten()
                    .filter_map(|&class| self.class_name(class))
                    .collect();
                uses.sort_unstable();
                uses.dedup();
                let uses = if uses.is_empty() { String::new() } else { format!(" uses {}", uses.join(", ")) };

                format!("Function<{result}({}){uses}>", parts(1))
            }
            // An extension's type parameters are those of each of its methods, before the method's own.
            Shape::Parameter if made.key & 0x8000_0000 == 0 => {
                let member = self.declarations.members.get((made.key >> 8) as usize);
                let before = member.map_or(0, |member| self.extended(member.class).unwrap_or(0));

                format!("#{}", before + (made.key & 0xff) as usize)
            }
            Shape::Parameter => {
                let sigil = if self.extended((made.key & 0x7fff_ffff) >> 8).is_some() { '#' } else { '$' };

                format!("{sigil}{}", made.key & 0xff)
            }
            Shape::Union => {
                let nullable = made.arguments.contains(&NULL);
                // An intersection stands in parentheses inside a union or a nullable type.
                let member = |one: TypeId| {
                    let held = &self.types.all[one as usize];
                    let text = self.spelled(one);

                    if held.shape == Shape::Any && held.key == INTERSECTION { format!("({text})") } else { text }
                };
                let mut members: Vec<String> =
                    made.arguments.iter().filter(|&&one| one != NULL).map(|&one| member(one)).collect();
                members.sort_unstable();
                members.dedup();
                match members.as_slice() {
                    [] => "null".to_owned(),
                    [one] if nullable => format!("{one}?"),
                    _ if nullable => format!("({})?", members.join("|")),
                    _ => members.join("|"),
                }
            }
            // Nothing types it, or it follows an argument, which no compiled type does.
            Shape::Any | Shape::Variable | Shape::Conditional => "Any?".to_owned(),
        }
    }

    /// The full dotted name of the class `class`.
    fn class_name(&self, class: u32) -> Option<String> {
        let name = self.declarations.classes.get(class as usize)?.name;

        Some(String::from_utf8_lossy(self.tables.names.text(name)).replace('\\', "."))
    }

    /// The count of type parameters `class` writes, when it is an extension.
    fn extended(&self, class: u32) -> Option<usize> {
        let declared = self.declarations.classes.get(class as usize)?;

        (declared.kind == NodeKind::Extension).then_some(declared.parameters.len())
    }

    fn is_class_value(&self, class: u32) -> bool {
        self.declarations
            .classes
            .get(class as usize)
            .is_some_and(|one| self.tables.names.text(one.name) == b"Sharp\\Class")
    }
}

//! A type as compiling writes it into the compiled program, the one PHP# spelling the engine parses: a class by its
//! full dotted name, a class's type parameter as `$` and its place, and a method's as `#` and its place.

use super::Classes;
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
            Shape::Class => {
                let name = self.declarations.classes[made.key as usize].name;
                let name = String::from_utf8_lossy(self.tables.names.text(name)).replace('\\', ".");

                if made.arguments.is_empty() { name } else { format!("{name}<{}>", parts(0)) }
            }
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

                format!("Function<{result}({})>", parts(1))
            }
            Shape::Parameter if made.key & 0x8000_0000 == 0 => format!("#{}", made.key & 0xff),
            Shape::Parameter => format!("${}", made.key & 0xff),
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
}

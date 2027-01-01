//! What a program can run and which classes it makes objects of. A library declares more than one program uses, so what
//! nothing reaches goes before anything else looks at the program.

use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Json;
use crate::mir::JsonRead;
use crate::php::library::row_finds;
use crate::walk::Node;
use crate::walk::each_in;

/// The runtime's functions that find a class, a method or a field of the program by its name.
pub(crate) const BY_NAME: [&str; 41] = [
    "sharp_eval",
    "sharp_include",
    "sharp_include_global",
    "sharp_require",
    "sharp_call_method",
    "sharp_call_static",
    "sharp_new_built_in",
    "sharp_offset_get",
    "sharp_engine_ask",
    "sharp_offset_isset",
    "sharp_offset_set",
    "sharp_object_offset_set",
    "sharp_iterator",
    "sharp_offset_push",
    "sharp_offset_unset",
    "sharp_offset_count",
    "sharp_offset_count_mode",
    "sharp_call_value",
    "sharp_call_spread",
    "sharp_new_spread",
    "sharp_spread",
    "sharp_method_target",
    "sharp_property",
    "sharp_property_isset",
    "sharp_new_of",
    "sharp_load_class",
    "sharp_constant_of",
    "sharp_clone_object",
    "sharp_generator",
    "sharp_suspend",
    "sharp_suspend_pair",
    "sharp_suspend_from",
    "sharp_callable",
    "sharp_callable_method",
    "sharp_callable_value",
    "sharp_property_set",
    "sharp_property_write",
    "sharp_unpack",
    "sharp_library_row",
    "sharp_variable",
    "sharp_look_step",
];

/// The runtime's functions that find a class by its name alone.
const CLASSES_BY_NAME: [&str; 2] = ["sharp_check_classes", "sharp_instance_of_named"];

/// Leaves out what nothing reaches from the `roots`: the body of each function no code calls, and the methods of each
/// class no code makes an object of. It gives which classes some code does.
///
/// A program that finds a method or a class by its name keeps all of it.
pub(crate) fn keep(
    classes: &mut [Class],
    functions: &mut [Function],
    roots: &[FunctionId],
    held: &[ClassId],
) -> Vec<bool> {
    let Some(live) = Live::of(classes, functions, roots, held) else {
        return vec![true; classes.len()];
    };
    for (function, runs) in functions.iter_mut().zip(&live.functions) {
        if !runs {
            let name = std::mem::take(&mut function.name);
            *function = Function {
                name,
                parameters: 0,
                locals: Vec::new(),
                returns: None,
                asynchronous: false,
                yields: None,
                body: Vec::new(),
            };
        }
    }
    for (class, made) in classes.iter_mut().zip(&live.classes) {
        if !made {
            class.methods.fill(None);
            class.json = None;
            class.writes = None;
            class.keyed = None;
            class.inherited.clear();
            class.restricted.clear();
            class.signatures.clear();
            for property in &mut class.properties {
                (property.word, property.set) = (None, None);
            }
        }
    }

    live.classes
}

struct Live {
    functions: Vec<bool>,
    classes: Vec<bool>,
}

impl Live {
    /// What the roots reach, or none where the program looks something up by its name.
    fn of(classes: &[Class], functions: &[Function], roots: &[FunctionId], held: &[ClassId]) -> Option<Self> {
        let mut live = Self { functions: vec![false; functions.len()], classes: vec![false; classes.len()] };
        let (mut called, mut made): (Vec<FunctionId>, Vec<ClassId>) = (roots.to_vec(), held.to_vec());
        let mut by_name = false;
        loop {
            while let Some(class) = made.pop() {
                if !std::mem::replace(&mut live.classes[class.0], true) {
                    called.extend(methods(&classes[class.0]));
                }
            }
            let Some(function) = called.pop() else {
                break;
            };
            if std::mem::replace(&mut live.functions[function.0], true) {
                continue;
            }
            each_in(&functions[function.0].body, &mut |node| {
                let Node::Expression(expression) = node else {
                    return;
                };
                match expression {
                    Expression::Call(function, _)
                    | Expression::Parallel(function, ..)
                    | Expression::Sorted(function, ..) => called.push(*function),
                    Expression::New(class, constructor, _) => {
                        made.push(*class);
                        called.push(*constructor);
                    }
                    Expression::Value(flat, constructor, _) => {
                        made.push(ClassId(flat.class));
                        called.push(*constructor);
                    }
                    Expression::Fields(flat, ..) => made.push(ClassId(flat.class)),
                    Expression::Allocate(class)
                    | Expression::Case(class, _)
                    | Expression::Copy(class, _)
                    | Expression::Statics(class) => made.push(*class),
                    Expression::Named(..) | Expression::Called(..) => by_name = true,
                    Expression::Runtime("sharp_library_row", _, arguments) => by_name |= row_finds(arguments),
                    Expression::Runtime(symbol, ..)
                    | Expression::Given(symbol, ..)
                    | Expression::Mutate(symbol, ..) => {
                        by_name |= BY_NAME.contains(symbol) || CLASSES_BY_NAME.contains(symbol);
                    }
                    _ => {}
                }
            });
            if by_name {
                return None;
            }
        }

        Some(live)
    }
}

/// Each function that something calls through the table of the class.
fn methods(class: &Class) -> Vec<FunctionId> {
    let mut found: Vec<FunctionId> = class.methods.iter().flatten().copied().collect();
    found.extend(class.writes);
    found.extend(class.keyed.iter().flat_map(|(equals, hash)| [*equals, *hash]));
    found.extend(class.inherited.iter().map(|(_, method)| *method));
    found.extend(class.properties.iter().flat_map(|property| [property.word, property.set]).flatten());
    let read = |held: &JsonRead| match held {
        JsonRead::Call(function) => Some(*function),
        JsonRead::Slot(..) => None,
    };
    match &class.json {
        Some(Json::Object { fields, .. }) => found.extend(fields.iter().filter_map(|member| read(&member.held))),
        Some(Json::Value(held) | Json::Secret(held)) => found.extend(read(held)),
        None => {}
    }

    found
}

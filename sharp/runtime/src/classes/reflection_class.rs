//! ext/reflection's `ReflectionClass`, whose object holds the name of the class it describes, which it reads in the
//! table of names while the program runs.

use std::ffi::c_void;

use super::reflection_attribute;
use super::reflection_method;
use super::reflection_property;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const NAME: &[u8] = b"ReflectionClass";

/// The name of the described class, as it declares it.
struct Mirror {
    class: Vec<u8>,
    /// The object a `ReflectionObject` describes.
    object: Option<Mixed>,
}

static TABLE: Table = Table::built_in::<Mirror>();
static OBJECT_TABLE: Table = Table::built_in::<Mirror>();

/// The methods of `ReflectionClass`, then the ones `$extra` adds.
macro_rules! methods {
    ($($extra:tt)*) => {
        &[
            (b"getName", get_name),
            (b"getShortName", get_short_name),
            (b"getNamespaceName", get_namespace_name),
            (b"getParentClass", get_parent_class),
            (b"hasMethod", has_method),
            (b"getMethod", get_method),
            (b"getMethods", get_methods),
            (b"getTraits", get_traits),
            (b"hasProperty", has_property),
            (b"getProperty", get_property),
            (b"getProperties", get_properties),
            (b"isInstance", is_instance),
            (b"isSubclassOf", is_subclass_of),
            (b"newInstance", new_instance),
            (b"newInstanceArgs", new_instance_args),
            (b"newInstanceWithoutConstructor", new_instance_without_constructor),
            (b"getAttributes", get_attributes),
            $($extra)*
        ]
    };
}

const METHODS: &[(&[u8], names::Call)] = methods![];

/// The methods of `ReflectionObject`, which reads what only an object holds.
const OBJECT_METHODS: &[(&[u8], names::Call)] = methods![(b"getTypeArguments", get_type_arguments),];

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: NAME, table: &TABLE, make: construct, methods: METHODS, statics: &[] };

/// `ReflectionObject`, a `ReflectionClass` made of an object, which has every method of it.
pub(crate) static OBJECT_CLASS: BuiltIn = BuiltIn {
    name: b"ReflectionObject",
    table: &OBJECT_TABLE,
    make: construct_object,
    methods: OBJECT_METHODS,
    statics: &[],
};

pub(super) fn mirror(class: Vec<u8>) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, Mirror { class, object: None }))
}

/// The class the object describes, where it is a `ReflectionClass`.
fn described(value: &Mixed) -> Option<Vec<u8>> {
    let Mixed::Object(object) = value else {
        return None;
    };

    let held = object.held_by::<Mirror>(&TABLE).or_else(|| object.held_by::<Mirror>(&OBJECT_TABLE));

    held.map(|mirror| mirror.class.clone())
}

/// The words a call passes.
///
/// # Safety
///
/// `arguments` points at `count` of them, as `names::Call` says.
pub(crate) unsafe fn passed<'call>(arguments: *const Words, count: usize) -> &'call [Words] {
    if count == 0 {
        return &[];
    }

    // SAFETY: the caller's contract above.
    unsafe { std::slice::from_raw_parts(arguments, count) }
}

/// The values the words hold, each with the holder the call gave up.
pub(crate) fn taken(words: &[Words]) -> Vec<Mixed> {
    // SAFETY: a call gives one holder of each argument.
    words.iter().map(|words| unsafe { words.take() }).collect()
}

/// Throws PHP's `ReflectionException`.
pub(super) fn refuse(message: &str, code: i64) -> Words {
    let Some(exception) = names::made_coded(b"reflectionexception", message, code) else {
        panic!("{message}");
    };
    assert!(names::throw(exception), "{message}");

    Words::default()
}

fn missing(class: &[u8]) -> Words {
    refuse(&format!("Class \"{}\" does not exist", String::from_utf8_lossy(class)), -1)
}

/// Calls `answer` with the class the method's object describes, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&[u8], Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let Some(class) = values.next().as_ref().and_then(described) else {
        panic!("a method of ReflectionClass runs on its object");
    };

    answer(&class, values.collect())
}

/// The class a value names, which is a `ReflectionClass` or a name, loaded where the program loads classes so.
fn named(value: Option<&Mixed>) -> Result<Vec<u8>, Vec<u8>> {
    let Some(value) = value else {
        return Err(Vec::new());
    };
    if let Some(class) = described(value) {
        return Ok(class);
    }
    let name = crate::mixed::text_of(value, &mut |_| {});
    let name = name.strip_prefix(b"\\").unwrap_or(&name).to_vec();
    names::class_named(&name).ok_or(name)
}

pub(super) fn text(bytes: &[u8]) -> Words {
    Words::new(Mixed::String(Text::new(bytes.to_vec())))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let class = match values.first() {
        Some(object @ Mixed::Object(_)) => Ok(names::class_of(object, b"")),
        value => named(value),
    };

    match class {
        Ok(class) => Words::new(mirror(class)),
        Err(class) => missing(&class),
    }
}

unsafe extern "C" fn construct_object(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let value = values.first().unwrap_or(&Mixed::Null);
    if let Mixed::Object(_) = value {
        let class = names::class_of(value, b"");

        return Words::new(Mixed::Object(Reference::built_in(
            &OBJECT_TABLE,
            Mirror { class, object: Some(value.clone()) },
        )));
    }
    let given = names::type_name(value);
    let message =
        format!("ReflectionObject::__construct(): Argument #1 ($object) must be of type object, {given} given");
    assert!(names::raise(b"typeerror", &message), "{message}");

    Words::default()
}

unsafe extern "C" fn get_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| text(class))
}

unsafe extern "C" fn get_short_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        text(class.rsplit(|&byte| byte == b'\\').next().unwrap_or(class))
    })
}

unsafe extern "C" fn get_namespace_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        let end = class.iter().rposition(|&byte| byte == b'\\').unwrap_or(0);

        text(&class[..end])
    })
}

unsafe extern "C" fn get_parent_class(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        let parent = names::parent_of(class);
        let parent = names::class_named(&parent);

        Words::new(parent.map_or(Mixed::Bool(false), mirror))
    })
}

unsafe extern "C" fn has_method(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        let name = values.first().map_or_else(Vec::new, |name| crate::mixed::text_of(name, &mut |_| {}).to_vec());

        Words::new(Mixed::Bool(names::has_method(class, &name)))
    })
}

unsafe extern "C" fn get_method(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        let name = values.first().map_or_else(Vec::new, |name| crate::mixed::text_of(name, &mut |_| {}).to_vec());

        reflection_method::described(class, &name)
    })
}

unsafe extern "C" fn get_methods(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        let listed = names::methods_declared(class).into_iter().map(reflection_method::mirror);

        Words::new(Mixed::Array(Array::list(listed)))
    })
}

unsafe extern "C" fn get_traits(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        let mut traits = Array::new();
        for name in names::uses_of(class) {
            traits.insert(Key::Text(Text::new(name.clone())), mirror(name));
        }

        Words::new(Mixed::Array(traits))
    })
}

/// `ReflectionObject::getTypeArguments()`: the type of each type argument of the object's class, as PHP# writes it.
unsafe extern "C" fn get_type_arguments(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some(Mixed::Object(mirror)) = values.first() else {
        panic!("a method of ReflectionObject runs on its object");
    };
    let held = mirror.held_by::<Mirror>(&OBJECT_TABLE);
    let value = held.as_ref().and_then(|held| match held.object.as_ref()? {
        Mixed::Object(object) => object.class_value(),
        _ => None,
    });
    let mut listed = Array::new();
    for argument in value.iter().flat_map(|value| crate::class_value::arguments(value)) {
        // The class value writes each class as PHP does, and this gives each as PHP# does.
        let dotted = argument.iter().map(|byte| if *byte == b'\\' { b'.' } else { *byte });
        listed.push(Mixed::String(Text::new(dotted.collect())));
    }

    Words::new(Mixed::Array(listed))
}

unsafe extern "C" fn has_property(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        let name = values.first().map_or_else(Vec::new, |name| crate::mixed::text_of(name, &mut |_| {}).to_vec());

        Words::new(Mixed::Bool(names::property_declared(class, None, &name).is_some()))
    })
}

unsafe extern "C" fn get_property(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        let name = values.first().map_or_else(Vec::new, |name| crate::mixed::text_of(name, &mut |_| {}).to_vec());
        let Some(found) = names::property_declared(class, None, &name) else {
            let (class, name) = (String::from_utf8_lossy(class), String::from_utf8_lossy(&name));

            return refuse(&format!("Property {class}::${name} does not exist"), 0);
        };

        Words::new(reflection_property::mirror(found))
    })
}

unsafe extern "C" fn get_properties(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        let listed = names::properties_declared(class).into_iter().map(reflection_property::mirror);

        Words::new(Mixed::Array(Array::list(listed)))
    })
}

unsafe extern "C" fn is_instance(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        Words::new(Mixed::Bool(values.first().is_some_and(|value| names::is_a(value, class))))
    })
}

unsafe extern "C" fn is_subclass_of(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| match named(values.first()) {
        Ok(above) => Words::new(Mixed::Bool(names::is_below(class, &above))),
        Err(above) => missing(&above),
    })
}

/// PHP's `Error` for a class that has no objects.
fn abstract_class(class: &[u8]) -> Words {
    let message = format!("Cannot instantiate abstract class {}", String::from_utf8_lossy(class));
    assert!(names::raise(b"error", &message), "{message}");

    Words::default()
}

/// Makes an object of the class with the arguments, which it takes, where PHP's code may call its constructor.
fn instance(class: &[u8], arguments: &[Words]) -> Words {
    if names::has_no_maker(class) {
        drop(taken(arguments));

        return abstract_class(class);
    }
    if names::constructor_is_hidden(class) {
        drop(taken(arguments));
        let class = String::from_utf8_lossy(class);

        return refuse(&format!("Access to non-public constructor of class {class}"), -1);
    }

    names::new(class, arguments)
}

unsafe extern "C" fn new_instance(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let words = unsafe { passed(arguments, count) };
    let Some((object, rest)) = words.split_first() else {
        panic!("a method of ReflectionClass runs on its object");
    };

    method(std::slice::from_ref(object), |class, _| instance(class, rest))
}

unsafe extern "C" fn new_instance_args(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        let passed: Vec<Words> = match values.into_iter().next() {
            Some(Mixed::Array(held)) => held.iter().map(|(_, value)| Words::new(value)).collect(),
            _ => Vec::new(),
        };

        instance(class, &passed)
    })
}

unsafe extern "C" fn new_instance_without_constructor(
    _: *const c_void,
    arguments: *const Words,
    count: usize,
) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, _| {
        if names::has_no_maker(class) {
            return abstract_class(class);
        }
        if names::has_method(class, names::BARE) {
            if let Some(property) = names::unchecked_property(class) {
                let (class, property) = (String::from_utf8_lossy(class), String::from_utf8_lossy(&property));
                let message = format!(
                    "ReflectionClass::newInstanceWithoutConstructor() is not answered yet for {class}, whose \
                     property ${property} only its constructor writes"
                );
                assert!(names::raise(b"error", &message), "{message}");

                return Words::default();
            }
            return Words::new(names::invoke_static(class, names::BARE, Vec::new(), class));
        }
        if class.eq_ignore_ascii_case(b"stdClass") {
            return names::new(class, &[]);
        }
        let class = String::from_utf8_lossy(class);
        let message = format!("ReflectionClass::newInstanceWithoutConstructor() of {class} is not answered yet");
        assert!(names::raise(b"error", &message), "{message}");

        Words::default()
    })
}

unsafe extern "C" fn get_attributes(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |class, values| {
        reflection_attribute::listed(class, b"class", b"", &values)
    })
}

//! ext/reflection's `ReflectionClass`, `ReflectionObject` and `ReflectionEnum`, whose object holds the name of the class
//! it describes. What a file of the program says of the class answers first, and the table of names for one of PHP's own.

use std::ffi::c_void;

use super::described;
use super::described::ABSTRACT;
use super::described::FINAL;
use super::described::PRIVATE;
use super::described::READONLY_CLASS;
use super::described::STATIC;
use super::described::keyed;
use super::reflection::answers;
use super::reflection::flag;
use super::reflection::missing_class;
use super::reflection::number;
use super::reflection::parts;
pub(crate) use super::reflection::passed;
use super::reflection::refuse;
pub(crate) use super::reflection::taken;
pub(super) use super::reflection::text;
use super::reflection::text_at;
use super::reflection::text_or_false;
use super::reflection_attribute;
use super::reflection_constant;
use super::reflection_function::listed;
use super::reflection_method;
use super::reflection_property;
use super::reflection_type;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

/// The name of the described class, as it declares it.
struct Mirror {
    class: Vec<u8>,
    /// The object a `ReflectionObject` describes.
    object: Option<Mixed>,
}

static TABLE: Table = Table::built_in::<Mirror>();
static OBJECT_TABLE: Table = Table::built_in::<Mirror>();
static ENUM_TABLE: Table = Table::built_in::<Mirror>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionClass", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

/// `ReflectionObject`, a `ReflectionClass` made of an object, which reads what only an object holds.
pub(crate) static OBJECT_CLASS: BuiltIn = BuiltIn {
    name: b"ReflectionObject",
    table: &OBJECT_TABLE,
    make: construct_object,
    methods: &[(b"getTypeArguments", get_type_arguments)],
    statics: &[],
};

/// `ReflectionEnum`, a `ReflectionClass` of an enum.
pub(crate) static ENUM_CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionEnum", table: &ENUM_TABLE, make: construct_enum, methods: ENUM_METHODS, statics: &[] };

/// The object that describes the class.
pub(super) fn mirror(class: Vec<u8>) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, Mirror { class, object: None }))
}

/// The object that describes the enum.
pub(super) fn enumeration(class: Vec<u8>) -> Mixed {
    Mixed::Object(Reference::built_in(&ENUM_TABLE, Mirror { class, object: None }))
}

/// The `name` of the object, where it is a class.
pub(super) fn named(object: &Reference) -> Option<Vec<u8>> {
    let held = [&TABLE, &OBJECT_TABLE, &ENUM_TABLE].iter().find_map(|table| object.held_by::<Mirror>(table));

    held.map(|mirror| mirror.class.clone())
}

/// The class the object describes, where it is a `ReflectionClass`.
fn described(value: &Mixed) -> Option<Vec<u8>> {
    let Mixed::Object(object) = value else {
        return None;
    };

    named(object)
}

/// The name of the class as it declares it, loaded where the program loads classes so, or none where none has it.
pub(super) fn declared(class: &[u8]) -> Option<Vec<u8>> {
    let class = class.strip_prefix(b"\\").unwrap_or(class);

    names::class_named(class).or_else(|| Some(described::of(class)?.name.clone()))
}

/// Calls `answer` with the class the method's object describes, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&[u8], Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let Some(class) = values.next().as_ref().and_then(described) else {
        panic!("a method of ReflectionClass runs on its object");
    };

    answer(&class, values.collect())
}

/// The class a value names, which is a `ReflectionClass` or a name.
fn class_at(value: Option<&Mixed>) -> Result<Vec<u8>, Vec<u8>> {
    let Some(value) = value else {
        return Err(Vec::new());
    };
    if let Some(class) = described(value) {
        return Ok(class);
    }
    let name = text_of(value, &mut |_| {});

    declared(&name).ok_or_else(|| name.strip_prefix(b"\\").unwrap_or(&name).to_vec())
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let class = match values.first() {
        Some(object @ Mixed::Object(_)) => Ok(names::class_of(object, b"")),
        value => class_at(value),
    };

    match class {
        Ok(class) => Words::new(mirror(class)),
        Err(class) => missing_class(&class, -1),
    }
}

unsafe extern "C" fn construct_enum(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let class = match values.first() {
        Some(object @ Mixed::Object(_)) => Ok(names::class_of(object, b"")),
        value => class_at(value),
    };

    match class {
        Ok(class) if kind(&class) == b'e' => Words::new(enumeration(class)),
        Ok(class) => refuse(&format!("Class \"{}\" is not an enum", String::from_utf8_lossy(&class)), -1),
        Err(class) => missing_class(&class, -1),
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

/// The letter for what the class is, as `described` gives one.
fn kind(class: &[u8]) -> u8 {
    match described::of(class) {
        Some(held) => held.kind,
        None if names::is_interface(class) => b'i',
        None if names::is_trait(class) => b't',
        None if names::is_enum(class) => b'e',
        None => b'c',
    }
}

/// Whether the class has a method with no body, or says that it is abstract.
fn is_abstract_class(class: &[u8]) -> bool {
    let said = described::of(class).map(|held| held.flags & ABSTRACT > 0);

    match (kind(class), said) {
        (b'i' | b't', _) => reflection_method::all(class).iter().any(|held| held.modifiers & ABSTRACT > 0),
        (_, Some(said)) => said,
        (_, None) => names::has_no_maker(class),
    }
}

fn is_made(class: &[u8]) -> bool {
    matches!(kind(class), b'c' | b'n') && !is_abstract_class(class)
}

/// Whether the method of the name is one the class has and not all code may call.
fn hides(class: &[u8], name: &[u8]) -> bool {
    reflection_method::find(class, name).is_some_and(|held| held.modifiers & described::PUBLIC == 0)
}

/// What a method with a filter lists: those with one of the modifiers, or all with no filter.
fn filtered(values: &[Mixed], modifiers: i64) -> bool {
    match values.first() {
        Some(Mixed::Int(filter)) => modifiers & filter > 0,
        _ => true,
    }
}

/// The names of the class's constants: its own first, then those of each class and interface above it.
fn constants(class: &[u8]) -> Vec<Vec<u8>> {
    let (held, last) = described::lineage(class);
    let above = described::interfaces(class);
    let above = above.iter().filter_map(|name| described::of(name));
    let mut found: Vec<Vec<u8>> = Vec::new();
    for (place, declaration) in held.into_iter().chain(above).enumerate() {
        for constant in &declaration.constants {
            if (place == 0 || constant.modifiers & PRIVATE == 0) && !found.contains(&constant.name) {
                found.push(constant.name.clone());
            }
        }
    }
    for name in last.iter().flat_map(|last| names::constants_of(last)) {
        if !found.contains(&name) {
            found.push(name);
        }
    }

    found
}

/// The mirror of each class, under its name.
fn mirrors(classes: Vec<Vec<u8>>) -> Words {
    Words::new(keyed(classes.into_iter().map(|name| (name.clone(), mirror(name)))))
}

fn names_listed(names: Vec<Vec<u8>>) -> Words {
    Words::new(Mixed::Array(Array::list(names.iter().map(|name| Mixed::text(name)))))
}

/// The traits the class uses itself.
fn traits(class: &[u8]) -> Vec<Vec<u8>> {
    let Some(held) = described::of(class) else {
        return names::uses_of(class);
    };

    held.traits.iter().map(|name| declared(name).unwrap_or_else(|| name.clone())).collect()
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

/// Makes an object of the class with no constructor run.
fn bare(class: &[u8]) -> Words {
    if kind(class) != b'c' && kind(class) != b'n' {
        return abstract_class(class);
    }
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
}

/// The static property of the name the class has.
fn static_property(class: &[u8], name: &[u8]) -> Option<reflection_property::Held> {
    reflection_property::find(class, None, name).filter(|held| held.property.modifiers & STATIC > 0)
}

answers! { METHODS:
    b"getName" get_name |class, _| text(class);
    b"getShortName" get_short_name |class, _| text(parts(class).0);
    b"getNamespaceName" get_namespace_name |class, _| text(parts(class).1);
    b"inNamespace" in_namespace |class, _| flag(class.contains(&b'\\'));
    b"isInterface" is_interface |class, _| flag(kind(class) == b'i');
    b"isTrait" is_trait |class, _| flag(kind(class) == b't');
    b"isEnum" is_enum |class, _| flag(kind(class) == b'e');
    b"isAnonymous" is_anonymous |class, _| flag(kind(class) == b'n');
    b"isAbstract" is_abstract |class, _| flag(is_abstract_class(class));
    b"isFinal" is_final |class, _| flag(described::of(class).is_some_and(|held| held.flags & FINAL > 0));
    b"isReadOnly" is_read_only |class, _| {
        flag(described::of(class).is_some_and(|held| held.flags & READONLY_CLASS > 0))
    };
    b"isInstantiable" is_instantiable |class, _| flag(is_made(class) && !hides(class, b"__construct"));
    b"isCloneable" is_cloneable |class, _| {
        flag(is_made(class) && !hides(class, b"__clone") && !names::is_below(class, b"Generator"))
    };
    b"isInternal" is_internal |class, _| flag(described::of(class).is_none());
    b"isUserDefined" is_user_defined |class, _| flag(described::of(class).is_some());
    b"isIterable" is_iterable |class, _| flag(is_made(class) && names::is_below(class, b"Traversable"));
    b"isIterateable" is_iterateable |class, _| flag(is_made(class) && names::is_below(class, b"Traversable"));
    b"getModifiers" get_modifiers |class, _| {
        let flags = described::of(class).map_or(0, |held| held.flags & (FINAL | ABSTRACT | READONLY_CLASS));

        number(flags)
    };
    b"getFileName" get_file_name |class, _| {
        text_or_false(described::of(class).as_ref().map_or(&[], |held| &held.file))
    };
    b"getStartLine" get_start_line |class, _| {
        described::of(class).map_or_else(|| flag(false), |held| number(held.lines.0))
    };
    b"getEndLine" get_end_line |class, _| {
        described::of(class).map_or_else(|| flag(false), |held| number(held.lines.1))
    };
    b"getDocComment" get_doc_comment |class, _| {
        text_or_false(described::of(class).as_ref().map_or(&[], |held| &held.doc))
    };
    b"getExtension" get_extension |_, _| Words::new(Mixed::Null);
    b"getExtensionName" get_extension_name |_, _| flag(false);
    b"getConstructor" get_constructor |class, _| {
        let found = reflection_method::find(class, b"__construct");

        Words::new(found.map_or(Mixed::Null, reflection_method::mirror))
    };
    b"hasMethod" has_method |class, values| {
        let name = text_at(&values, 0);

        flag(reflection_method::find(class, &name).is_some() || names::has_method(class, &name))
    };
    b"getMethod" get_method |class, values| reflection_method::described(class, &text_at(&values, 0));
    b"getMethods" get_methods |class, values| {
        let all = reflection_method::all(class).into_iter().filter(|held| filtered(&values, held.modifiers));

        Words::new(Mixed::Array(Array::list(all.map(reflection_method::mirror))))
    };
    b"hasProperty" has_property |class, values| {
        flag(reflection_property::find(class, None, &text_at(&values, 0)).is_some())
    };
    b"getProperty" get_property |class, values| {
        let name = text_at(&values, 0);

        reflection_property::find(class, None, &name)
            .map_or_else(|| reflection_property::missing(class, &name), |held| Words::new(reflection_property::mirror(held)))
    };
    b"getProperties" get_properties |class, values| {
        let all = reflection_property::all(class).into_iter();
        let all = all.filter(|held| filtered(&values, held.property.modifiers));

        Words::new(Mixed::Array(Array::list(all.map(reflection_property::mirror))))
    };
    b"getDefaultProperties" get_default_properties |class, _| {
        let mut all = reflection_property::all(class);
        all.sort_by_key(|held| held.property.modifiers & STATIC == 0);
        let all = all.into_iter().filter(|held| held.property.marks.contains(&b'd'));

        Words::new(keyed(all.map(|held| {
            let value = described::value(&held.property.value).unwrap_or(Mixed::Null);

            (held.property.name, value)
        })))
    };
    b"getStaticProperties" get_static_properties |class, _| {
        let all = reflection_property::all(class).into_iter();
        let all = all.filter(|held| held.property.modifiers & STATIC > 0);

        Words::new(keyed(all.map(|held| (held.property.name.clone(), reflection_property::static_value(&held)))))
    };
    b"getStaticPropertyValue" get_static_property_value |class, values| {
        let name = text_at(&values, 0);
        match static_property(class, &name) {
            Some(held) => Words::new(reflection_property::static_value(&held)),
            None if values.len() > 1 => Words::new(values[1].clone()),
            None => reflection_property::missing(class, &name),
        }
    };
    b"setStaticPropertyValue" set_static_property_value |class, values| {
        let name = text_at(&values, 0);
        let Some(held) = static_property(class, &name) else {
            let (class, name) = (String::from_utf8_lossy(class), String::from_utf8_lossy(&name));

            return refuse(&format!("Class {class} does not have a property named {name}"), 0);
        };
        reflection_property::write_static(&held, values.get(1).cloned().unwrap_or(Mixed::Null));

        Words::default()
    };
    b"hasConstant" has_constant |class, values| flag(constants(class).contains(&text_at(&values, 0)));
    b"getConstant" get_constant |class, values| {
        let name = text_at(&values, 0);
        if !constants(class).contains(&name) {
            return flag(false);
        }

        described::constant_value(class, &name).map_or_else(Words::default, Words::new)
    };
    b"getConstants" get_constants |class, values| {
        let all = constants(class).into_iter();
        let all = all.filter(|name| filtered(&values, reflection_constant::modifiers(class, name)));

        Words::new(keyed(all.map(|name| {
            let value = described::constant_value(class, &name).unwrap_or(Mixed::Null);

            (name, value)
        })))
    };
    b"getReflectionConstant" get_reflection_constant |class, values| {
        Words::new(reflection_constant::mirror(class, &text_at(&values, 0)).unwrap_or(Mixed::Bool(false)))
    };
    b"getReflectionConstants" get_reflection_constants |class, values| {
        let all = constants(class).into_iter();
        let all = all.filter(|name| filtered(&values, reflection_constant::modifiers(class, name)));

        Words::new(Mixed::Array(Array::list(all.filter_map(|name| reflection_constant::mirror(class, &name)))))
    };
    b"getParentClass" get_parent_class |class, _| {
        let parent = match described::of(class) {
            Some(held) => held.parent.clone(),
            None => names::parent_of(class),
        };

        Words::new(declared(&parent).map_or(Mixed::Bool(false), mirror))
    };
    b"getInterfaces" get_interfaces |class, _| mirrors(described::interfaces(class));
    b"getInterfaceNames" get_interface_names |class, _| names_listed(described::interfaces(class));
    b"getTraits" get_traits |class, _| mirrors(traits(class));
    b"getTraitNames" get_trait_names |class, _| names_listed(traits(class));
    b"implementsInterface" implements_interface |class, values| match class_at(values.first()) {
        Ok(above) if kind(&above) != b'i' => {
            refuse(&format!("{} is not an interface", String::from_utf8_lossy(&above)), 0)
        }
        Ok(above) => {
            let has = described::interfaces(class).iter().any(|name| name.eq_ignore_ascii_case(&above));

            flag(has || class.eq_ignore_ascii_case(&above))
        }
        Err(above) => refuse(&format!("Interface \"{}\" does not exist", String::from_utf8_lossy(&above)), 0),
    };
    b"isSubclassOf" is_subclass_of |class, values| match class_at(values.first()) {
        Ok(above) => {
            let has = described::interfaces(class).iter().any(|name| name.eq_ignore_ascii_case(&above));

            flag(!class.eq_ignore_ascii_case(&above) && (has || names::is_below(class, &above)))
        }
        Err(above) => missing_class(&above, -1),
    };
    b"isInstance" is_instance |class, values| {
        flag(values.first().is_some_and(|value| names::is_a(value, class)))
    };
    b"newInstance" new_instance |class, values| {
        let passed: Vec<Words> = values.into_iter().map(Words::new).collect();

        instance(class, &passed)
    };
    b"newInstanceArgs" new_instance_args |class, values| {
        let arguments = listed(values.into_iter().next());
        if arguments.iter().any(|(key, _)| matches!(key, crate::value::Key::Text(_))) && !hides(class, b"__construct") {
            return Words::new(names::invoke_new_spread(class, &arguments));
        }
        let passed: Vec<Words> = arguments.iter().map(|(_, value)| Words::new(value)).collect();

        instance(class, &passed)
    };
    b"newInstanceWithoutConstructor" new_instance_without_constructor |class, _| bare(class);
    b"isUninitializedLazyObject" is_uninitialized_lazy_object |_, _| flag(false);
    b"getAttributes" get_attributes |class, values| {
        let held = described::of(class);
        let told = held.as_ref().map_or(&[][..], |held| &held.attributes);

        reflection_attribute::listed((class, b"class", b"", 0), told, &values)
    };
}

/// The names of the enum's cases, in their order.
fn cases(class: &[u8]) -> Vec<Vec<u8>> {
    let held = described::of(class);
    let all = held.iter().flat_map(|held| &held.constants).filter(|constant| constant.case);

    all.map(|constant| constant.name.clone()).collect()
}

answers! { ENUM_METHODS:
    b"isBacked" is_backed |class, _| flag(described::of(class).is_some_and(|held| !held.backing.is_empty()));
    b"getBackingType" get_backing_type |class, _| {
        Words::new(reflection_type::mirror(described::of(class).as_ref().map_or(&[], |held| &held.backing)))
    };
    b"getCases" get_cases |class, _| {
        let all = cases(class);

        Words::new(Mixed::Array(Array::list(all.iter().filter_map(|name| reflection_constant::case(class, name)))))
    };
    b"hasCase" has_case |class, values| flag(cases(class).contains(&text_at(&values, 0)));
    b"getCase" get_case |class, values| {
        let name = text_at(&values, 0);
        let (shown, written) = (String::from_utf8_lossy(class), String::from_utf8_lossy(&name));
        match reflection_constant::case(class, &name) {
            Some(case) => Words::new(case),
            None if constants(class).contains(&name) => {
                refuse(&format!("{shown}::{written} is not a case"), 0)
            }
            None => refuse(&format!("Case {shown}::{written} does not exist"), 0),
        }
    };
}

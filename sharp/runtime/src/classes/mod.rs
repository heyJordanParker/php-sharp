//! PHP's built-in classes, one file for each.

pub(crate) mod append_iterator;
pub(crate) mod array_object;
pub(crate) mod caching_iterator;
pub(crate) mod date_time;
pub(crate) mod directory;
pub(crate) mod dual_iterator;
pub(crate) mod fiber;
pub(crate) mod fixed_array;
pub(crate) mod hash_context;
pub(crate) mod heap;
mod iterator;
pub(crate) mod linked_list;
pub(crate) mod locale;
pub(crate) mod object_storage;
pub(crate) mod overloaded;
pub(crate) mod pdo;
pub(crate) mod recursive_iterator;
pub(crate) mod reflection_attribute;
pub(crate) mod reflection_class;
pub(crate) mod reflection_function;
pub(crate) mod reflection_method;
pub(crate) mod reflection_property;
pub(crate) mod sensitive_parameter_value;
pub mod std_class;
pub(crate) mod weak_map;
pub(crate) mod weak_reference;

/// What a shown property names as its class where its name is an index, which is written as a number.
pub(crate) const INDEX: &[u8] = b"[]";

/// A property `var_dump` and `print_r` show of an object of a built-in class, which keeps what it holds to itself.
fn kept(name: &[u8], class: &[u8], value: crate::mixed::Mixed) -> crate::names::Property {
    let (name, declared_by) = (name.to_vec(), class.to_vec());
    let visibility = crate::names::Visibility::Private;

    crate::names::Property { name, visibility, declared_by, value, unwritten: None }
}

/// What `var_dump` and `print_r` show an object of a built-in class that holds entries to have. None for any other
/// object.
pub(crate) fn shown(object: &crate::value::Reference) -> Option<Vec<crate::names::Property>> {
    let held = array_object::shown(object);

    held.or_else(|| linked_list::shown(object))
        .or_else(|| object_storage::shown(object))
        .or_else(|| fixed_array::shown(object))
        .or_else(|| heap::shown(object))
        .or_else(|| pdo::shown(object))
}

/// What a `foreach` of an object of a built-in class that holds entries reaches from the position: the next position,
/// the key and the value. None for any other object.
pub(crate) fn walked(
    object: &crate::value::Reference,
    from: usize,
) -> Option<Option<(usize, Option<crate::value::Key>, crate::mixed::Mixed)>> {
    let held = array_object::walked(object, from);

    held.or_else(|| linked_list::walked(object, from))
        .or_else(|| object_storage::walked(object, from))
        .or_else(|| fixed_array::walked(object, from))
        .or_else(|| heap::walked(object, from))
}

//! PHP's built-in classes, one file for each.

pub(crate) mod append_iterator;
pub(crate) mod array_object;
pub(crate) mod caching_iterator;
pub(crate) mod date_time;
pub(crate) mod described;
pub(crate) mod directory;
pub(crate) mod dom;
pub(crate) mod dual_iterator;
pub mod fiber;
pub(crate) mod fixed_array;
pub(crate) mod hash_context;
pub(crate) mod heap;
mod intl;
pub(crate) mod intl_calendar;
pub(crate) mod intl_date_formatter;
pub(crate) mod intl_time_zone;
pub mod iterator;
pub(crate) mod linked_list;
pub(crate) mod locale;
pub(crate) mod object_storage;
pub(crate) mod overloaded;
pub(crate) mod recursive_iterator;
pub(crate) mod reflection;
pub(crate) mod reflection_attribute;
pub(crate) mod reflection_class;
pub(crate) mod reflection_constant;
pub(crate) mod reflection_function;
pub(crate) mod reflection_method;
pub(crate) mod reflection_parameter;
pub(crate) mod reflection_property;
pub(crate) mod reflection_type;
pub(crate) mod sensitive_parameter_value;
pub mod std_class;
pub(crate) mod weak_map;
pub(crate) mod weak_reference;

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

/// A copy of an object of PHP's collections, or none for any other object.
pub(crate) fn collected(object: &crate::value::Reference) -> Option<crate::mixed::Mixed> {
    array_object::cloned(object)
        .or_else(|| object_storage::cloned(object))
        .or_else(|| linked_list::cloned(object))
        .or_else(|| heap::cloned(object))
        .or_else(|| fixed_array::cloned(object))
}

/// The methods reflection lists for the class, or none where the program says nothing of them.
pub(crate) fn methods_described(class: &[u8]) -> Option<Vec<crate::names::Member>> {
    let member = |held: reflection_function::Routine| crate::names::Member {
        visibility: match held.modifiers & described::ACCESS {
            described::PRIVATE => crate::names::Visibility::Private,
            described::PROTECTED => crate::names::Visibility::Protected,
            _ => crate::names::Visibility::Public,
        },
        name: held.name,
        declared_by: held.class,
    };

    let methods: Vec<_> = reflection_method::all(class).into_iter().map(member).collect();

    (described::of(class).is_some() || !methods.is_empty()).then_some(methods)
}

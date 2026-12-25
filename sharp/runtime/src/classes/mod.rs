//! PHP's built-in classes, one file for each.

pub(crate) mod array_object;
pub(crate) mod fiber;
pub(crate) mod linked_list;
pub(crate) mod reflection_class;
pub(crate) mod reflection_function;
pub(crate) mod reflection_method;
pub(crate) mod reflection_property;
pub mod std_class;
pub(crate) mod weak_map;
pub(crate) mod weak_reference;

/// What a `foreach` of an object of a built-in class that holds entries reaches from the position: the next position,
/// the key and the value. None for any other object.
pub(crate) fn walked(
    object: &crate::value::Reference,
    from: usize,
) -> Option<Option<(usize, Option<crate::value::Key>, crate::mixed::Mixed)>> {
    let held = array_object::array_of(object).map(|array| {
        array.entry_from(from).map(|(next, key, value)| (next, Some(key), value))
    });

    held.or_else(|| linked_list::walked(object, from))
}

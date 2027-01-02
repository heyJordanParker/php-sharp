//! A class value is the text that names its type, as `App\Orders\Counted`.
//!
//! A generic class's keeps its type arguments, so two of one class with other arguments are not equal.

use std::mem::ManuallyDrop;

use crate::mixed::Mixed;
use crate::value::List;
use crate::value::Slot;
use crate::value::Text;
use crate::value::bytes_rank;

/// The flag of a record whose class declares a type parameter.
const GENERIC: u64 = 16;

/// What one class's declaration states, as compiled code writes it.
#[repr(C)]
pub struct Facts {
    value: ManuallyDrop<Text>,
    flags: u64,
    base: Option<ManuallyDrop<Text>>,
    backing: Option<ManuallyDrop<Text>>,
    family: Option<ManuallyDrop<Text>>,
    tag: Option<ManuallyDrop<Text>>,
    interfaces: *const ManuallyDrop<Text>,
    count: usize,
    /// Each variant of a family, in the order of their names.
    variants: *const Variant,
    variant_count: usize,
    /// The class value of each variant, or none for a class that is no family.
    list: Option<ManuallyDrop<List<Text>>>,
}

/// One variant of a family: the name it goes by in it, and its class value.
#[repr(C)]
struct Variant {
    tag: ManuallyDrop<Text>,
    value: ManuallyDrop<Text>,
}

/// The program's records in the order of their class values, and the hash table that finds each, behind the two words
/// of an object no release ends.
#[repr(C)]
pub struct Records {
    holders: i64,
    table: usize,
    count: usize,
    all: *const Facts,
    /// `mask` and one more slots, each empty as 0 or the place of a record and one more, as the compiler writes them.
    slots: *const u32,
    mask: usize,
}

/// The record of the class value, or for a generic type it has none of, the record of its definition.
///
/// # Safety
///
/// `records` is the table compiled code writes.
unsafe fn find<'records>(records: *const Records, value: &[u8]) -> Option<&'records Facts> {
    // SAFETY: the table holds `count` records, which live as long as the program.
    let table = unsafe { &*records };
    // SAFETY: as above.
    let all = unsafe { std::slice::from_raw_parts(table.all, table.count) };
    // SAFETY: the table holds `mask` and one more slots, which live as long as the program.
    let slots = unsafe { std::slice::from_raw_parts(table.slots, table.mask + 1) };
    let of = |value: &[u8]| {
        let mut slot = hash(value) as usize & table.mask;
        loop {
            let facts = all.get((*slots.get(slot)? as usize).checked_sub(1)?)?;
            if facts.value[..] == *value {
                return Some(facts);
            }
            slot = (slot + 1) & table.mask;
        }
    };

    of(value).or_else(|| of(&value[..arguments_of_a_class(value)?]))
}

/// The hash of a class value, which takes eight bytes at a time, as the compiler takes it to fill the table.
fn hash(value: &[u8]) -> u64 {
    let mixed = |hash: u64, word: u64| {
        let mixed = (hash ^ word).wrapping_mul(0x9e37_79b9_7f4a_7c15);

        mixed ^ (mixed >> 32)
    };

    value.chunks(8).fold(value.len() as u64, |hash, bytes| {
        // The first byte is the lowest of the word.
        let word = bytes.first_chunk().map_or_else(
            || bytes.iter().rev().fold(0, |word, &byte| (word << 8) | u64::from(byte)),
            |bytes| bytes_rank(*bytes).swap_bytes(),
        );

        mixed(hash, word)
    })
}

/// The hash of the text, by which compiled code branches to what it does for a name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_hash(value: ManuallyDrop<Text>) -> i64 {
    hash(&value).cast_signed()
}

/// The variants of the family the class value names, or none for a class that is no family.
///
/// # Safety
///
/// `records` is the table compiled code writes.
unsafe fn variants<'records>(records: *const Records, value: &[u8]) -> &'records [Variant] {
    // SAFETY: the caller's.
    let found = unsafe { find(records, value) }.filter(|facts| facts.value[..] == *value);

    found.map_or(&[], |facts| {
        // SAFETY: a record holds `variant_count` variants.
        unsafe { std::slice::from_raw_parts(facts.variants, facts.variant_count) }
    })
}

/// Whether the class has the flag.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_has(records: *const Records, value: ManuallyDrop<Text>, flag: i64) -> bool {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };

    found.is_some_and(|facts| facts.flags & flag.cast_unsigned() != 0)
}

/// The class value of the class the class extends.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_base(records: *const Records, value: ManuallyDrop<Text>) -> Option<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };

    found.and_then(|facts| facts.base.as_deref().cloned())
}

/// The class value of the type the class is backed by, when it has the flag.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_backing(
    records: *const Records,
    value: ManuallyDrop<Text>,
    flag: i64,
) -> Option<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) }.filter(|facts| facts.flags & flag.cast_unsigned() != 0);

    found.and_then(|facts| facts.backing.as_deref().cloned())
}

/// The name the class goes by in its family.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_tag(records: *const Records, value: ManuallyDrop<Text>) -> Option<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };

    found.and_then(|facts| facts.tag.as_deref().cloned())
}

/// The class value of the variant of the family that goes by the name.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_with_tag(
    records: *const Records,
    value: ManuallyDrop<Text>,
    tag: ManuallyDrop<Text>,
) -> Option<Text> {
    // SAFETY: the caller's.
    let variants = unsafe { variants(records, &value) };
    let found = variants.binary_search_by(|variant| variant.tag[..].cmp(&tag[..])).ok()?;

    variants.get(found).map(|variant| Text::clone(&variant.value))
}

/// The class value of each variant of the family, in the order of the names they go by.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_variants(records: *const Records, value: ManuallyDrop<Text>) -> List<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) }.filter(|facts| facts.value[..] == value[..]);
    let list = found.and_then(|facts| facts.list.as_deref());

    list.map_or_else(|| List::new(Vec::new()), List::clone)
}

/// The class values of the interfaces the class implements.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_interfaces(records: *const Records, value: ManuallyDrop<Text>) -> List<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };
    let interfaces = found.map_or(&[][..], |facts| {
        // SAFETY: a record holds `count` interfaces.
        unsafe { std::slice::from_raw_parts(facts.interfaces, facts.count) }
    });

    List::new(interfaces.iter().map(|interface| Text::clone(interface)).collect())
}

/// What `name()` gives: the text with PHP#'s dots, and a generic class without its type arguments, as PHP's engine
/// names it.
fn name(value: &[u8]) -> Vec<u8> {
    let value = parameter(value).unwrap_or(value);
    let named = match arguments_of_a_class(value) {
        Some(start) => &value[..start],
        None => value,
    };

    dotted(named)
}

fn dotted(name: &[u8]) -> Vec<u8> {
    name.iter().map(|byte| if *byte == b'\\' { b'.' } else { *byte }).collect()
}

/// Where the type arguments start, for the text of a class with them. `List`, `Map` and the other built-in types have
/// no namespace, and they keep theirs.
fn arguments_of_a_class(value: &[u8]) -> Option<usize> {
    let start = arguments_start(value)?;

    (value[..start].contains(&b'\\') && !value.starts_with(b"Sharp\\Async<")).then_some(start)
}

/// Where the type arguments of a class or a built-in type begin. A function type has none, its parts are its own.
fn arguments_start(value: &[u8]) -> Option<usize> {
    let start = value.iter().position(|byte| *byte == b'<')?;
    if &value[..start] == b"Function" {
        return None;
    }
    let mut open = 0usize;
    for (index, byte) in value.iter().enumerate().skip(start) {
        match byte {
            b'<' => open += 1,
            b'>' => {
                open = open.saturating_sub(1);
                // A `?` or a `|` after the arguments makes the class one part of a longer type.
                if open == 0 {
                    return (index == value.len() - 1).then_some(start);
                }
            }
            _ => {}
        }
    }

    None
}

/// The name of the type parameter a class value names, which its text writes before a colon and its bound.
fn parameter(value: &[u8]) -> Option<&[u8]> {
    let end = value.windows(3).position(|bytes| bytes == b" : ")?;
    let name = &value[..end];

    (!name.iter().any(|byte| matches!(byte, b'<' | b'(' | b'['))).then_some(name)
}

/// The type without the `?` that lets it take null.
fn without_null(value: &[u8]) -> &[u8] {
    let Some(bare) = value.strip_suffix(b"?") else {
        return value;
    };

    // A union is in parentheses, so the `?` is the whole union's.
    bare.strip_prefix(b"(").and_then(|inner| inner.strip_suffix(b")")).unwrap_or(bare)
}

/// The type arguments of the class value, each whole.
pub(crate) fn arguments(value: &[u8]) -> Vec<&[u8]> {
    if parameter(value).is_some() {
        return Vec::new();
    }
    let value = without_null(value);
    let Some(start) = arguments_start(value) else {
        return Vec::new();
    };
    let inner = &value[start + 1..value.len() - 1];
    let mut found = Vec::new();
    let (mut open, mut from) = (0usize, 0);
    for (index, byte) in inner.iter().enumerate() {
        match byte {
            b'<' | b'(' | b'[' => open += 1,
            b'>' | b')' | b']' => open = open.saturating_sub(1),
            b',' if open == 0 => {
                found.push(&inner[from..index]);
                // A space follows each comma.
                from = index + 2;
            }
            _ => {}
        }
    }
    found.push(&inner[from..]);

    found
}

/// The parts of `value` between each `separator` that stands in no bracket, with the space beside it left out.
fn split(value: &[u8], separator: u8) -> Vec<&[u8]> {
    let mut found = Vec::new();
    let (mut open, mut from) = (0usize, 0);
    for (index, byte) in value.iter().enumerate() {
        match byte {
            b'<' | b'(' | b'[' => open += 1,
            b'>' | b')' | b']' => open = open.saturating_sub(1),
            byte if *byte == separator && open == 0 => {
                found.push(value[from..index].trim_ascii());
                from = index + 1;
            }
            _ => {}
        }
    }
    found.push(value[from..].trim_ascii());

    found
}

/// The kind of the type, as `TypeKind` names it.
fn kind(value: &[u8]) -> &'static str {
    if parameter(value).is_some() {
        return "TypeParameter";
    }
    let value = without_null(value);
    if parameter(value).is_some() {
        return "TypeParameter";
    }
    if split(value, b'|').len() > 1 {
        "Union"
    } else if split(value, b'&').len() > 1 {
        "Intersection"
    } else if value.starts_with(b"[") {
        "Tuple"
    } else if value.starts_with(b"Function<") || value == b"callable" {
        "Function"
    } else {
        "Named"
    }
}

/// Each element of a tuple type: its type, and its name where it has one.
fn tuple(value: &[u8]) -> Vec<(&[u8], Option<&[u8]>)> {
    let inner = value.strip_prefix(b"[").and_then(|inner| inner.strip_suffix(b"]"));
    let elements = inner.map(|inner| split(inner, b',')).unwrap_or_default();

    elements
        .into_iter()
        .map(|element| {
            let words = split(element, b' ');
            match words.as_slice() {
                // A type parameter's colon stands before its bound, which is no name.
                [.., before, name] if *before != b":" => {
                    (element[..element.len() - name.len()].trim_ascii(), Some(*name))
                }
                _ => (element, None),
            }
        })
        .collect()
}

/// The class values a union, an intersection, a tuple or a function type is made of, a function's result before its
/// parameters.
fn parts(value: &[u8]) -> Vec<&[u8]> {
    if kind(value) == "TypeParameter" {
        // Only a parameter in parentheses has a `?` of its own, the other one is its bound's.
        let value = if value.starts_with(b"(") { without_null(value) } else { value };
        // Its bound follows the colon.
        let end = value.windows(3).position(|bytes| bytes == b" : ");

        return end.and_then(|end| value.get(end + 3..)).into_iter().collect();
    }
    let bare = without_null(value);
    match kind(value) {
        "Union" => split(bare, b'|'),
        "Intersection" => split(bare, b'&'),
        "Tuple" => tuple(bare).into_iter().map(|(element, _)| element).collect(),
        "Function" => {
            let inner = bare.strip_prefix(b"Function<").and_then(|inner| inner.strip_suffix(b")>"));
            // The parameters open at the last `(` that closes at the end.
            let opened = inner.and_then(|inner| {
                let mut open = 0usize;
                let at = inner.iter().rposition(|byte| match byte {
                    b')' => {
                        open += 1;
                        false
                    }
                    b'(' if open == 0 => true,
                    b'(' => {
                        open -= 1;
                        false
                    }
                    _ => false,
                })?;

                Some((&inner[..at], &inner[at + 1..]))
            });
            let Some((returns, parameters)) = opened else {
                return vec![b"Any?"];
            };
            let parameters = split(parameters, b',').into_iter().filter(|parameter| !parameter.is_empty());

            std::iter::once(returns).chain(parameters).collect()
        }
        _ => Vec::new(),
    }
}

/// The kind of the type, as `TypeKind` names it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_kind(value: ManuallyDrop<Text>) -> Text {
    Text::new(kind(&value).as_bytes().to_vec())
}

/// The class values the type is made of.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_parts(value: ManuallyDrop<Text>) -> List<Text> {
    List::new(parts(&value).into_iter().map(Text::copied).collect())
}

/// The parts of the type from the one at `from`, where it is of the kind, and none otherwise.
fn parts_of(value: &[u8], wanted: &str, from: usize) -> List<Text> {
    let found = if kind(value) == wanted { parts(value) } else { Vec::new() };

    List::new(found.into_iter().skip(from).map(Text::copied).collect())
}

/// The class values of a function type's parameters.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_parameter_types(value: ManuallyDrop<Text>) -> List<Text> {
    parts_of(&value, "Function", 1)
}

/// The class values of a union's members.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_union_members(value: ManuallyDrop<Text>) -> List<Text> {
    parts_of(&value, "Union", 0)
}

/// The class values of an intersection's members.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_intersection_members(value: ManuallyDrop<Text>) -> List<Text> {
    parts_of(&value, "Intersection", 0)
}

/// The class value of the type's declaration: without null and without type arguments.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_declaration(value: ManuallyDrop<Text>) -> Text {
    let bare = if parameter(&value).is_some() { &value[..] } else { without_null(&value) };
    let end = arguments_start(bare).unwrap_or(bare.len());

    Text::new(bare[..end].to_vec())
}

/// The type as PHP# writes it, with `.` between the parts of each class's name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_written(value: ManuallyDrop<Text>) -> Text {
    Text::new(value.iter().map(|byte| if *byte == b'\\' { b'.' } else { *byte }).collect())
}

/// The name of the tuple's element at `index`, or none for one written without a name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_tuple_name(value: ManuallyDrop<Text>, index: usize) -> Option<Text> {
    let elements = tuple(without_null(&value));
    let name = elements.get(index).and_then(|(_, name)| *name);

    name.map(Text::copied)
}

/// Whether the type takes null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_is_nullable(value: ManuallyDrop<Text>) -> bool {
    parameter(&value).is_none() && (value.ends_with(b"?") || &value[..] == b"null")
}

/// The class value of the type without null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_non_nullable(value: ManuallyDrop<Text>) -> Text {
    let bare = match &value[..] {
        b"null" => b"never",
        value if parameter(value).is_some() => value,
        value => without_null(value),
    };

    Text::copied(bare)
}

/// The class values of the type's arguments.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_arguments(value: ManuallyDrop<Text>) -> List<Text> {
    List::new(arguments(&value).into_iter().map(Text::copied).collect())
}

/// The class value of the generic type without its type arguments, or none for a type that declares no type parameter.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_definition(records: *const Records, value: ManuallyDrop<Text>) -> Option<Text> {
    if parameter(&value).is_some() {
        return None;
    }
    let bare = without_null(&value);
    if let Some(start) = arguments_start(bare) {
        return Some(Text::new(bare[..start].to_vec()));
    }
    let built_in: [&[u8]; 6] = [b"List", b"Map", b"Set", b"Iterable", b"Class", b"Sharp\\Async"];
    // SAFETY: the caller's.
    let found = unsafe { find(records, bare) };
    let generic = built_in.contains(&bare) || found.is_some_and(|facts| facts.flags & GENERIC != 0);

    generic.then(|| Text::copied(bare))
}

/// The name of the class value, which compiled code still owns.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_name(value: ManuallyDrop<Text>) -> Text {
    // A class with no type arguments is most of them: its name and the dots.
    if value.iter().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'\\' | b'_')) {
        return Text::new(dotted(&value));
    }

    Text::new(name(&value))
}

/// Whether the class value names a `List`, a `Map` or a `Set`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_collection_class(value: ManuallyDrop<Text>) -> bool {
    [b"List<".as_slice(), b"Map<", b"Set<"].iter().any(|start| value.starts_with(start))
}

/// The parts of a function type's text: its result, each parameter, and the effects it lists.
struct FunctionType<'text> {
    returns: &'text [u8],
    parameters: Vec<&'text [u8]>,
    effects: Vec<&'text [u8]>,
}

/// The text split at each `, ` that stands outside every bracket.
fn split_top(text: &[u8]) -> Vec<&[u8]> {
    if text.is_empty() {
        return Vec::new();
    }
    let (mut parts, mut depth, mut start) = (Vec::new(), 0usize, 0usize);
    for (at, byte) in text.iter().enumerate() {
        match byte {
            b'<' | b'[' | b'(' => depth += 1,
            b'>' | b']' | b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 && text.get(at + 1) == Some(&b' ') => {
                parts.push(text.get(start..at).unwrap_or_default());
                start = at + 2;
            }
            _ => {}
        }
    }
    parts.push(text.get(start..).unwrap_or_default());

    parts
}

/// The parts of the text `Function<R(P, Q) uses E>`, or none for another text.
fn function_type(text: &[u8]) -> Option<FunctionType<'_>> {
    let inner = text.strip_prefix(b"Function<")?.strip_suffix(b">")?;
    let mut depth = 0usize;
    let mut open = None;
    for (at, byte) in inner.iter().enumerate() {
        match byte {
            b'<' | b'[' => depth += 1,
            b'>' | b']' => depth = depth.checked_sub(1)?,
            b'(' if depth == 0 => {
                open = Some(at);
                break;
            }
            _ => {}
        }
    }
    let open = open?;
    let mut depth = 0usize;
    let mut close = None;
    for (at, byte) in inner.iter().enumerate().skip(open) {
        match byte {
            b'(' | b'<' | b'[' => depth += 1,
            b')' | b'>' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    close = Some(at);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let rest = inner.get(close + 1..)?;
    let effects = rest.strip_prefix(b" uses ").map_or_else(Vec::new, split_top);

    Some(FunctionType { returns: inner.get(..open)?, parameters: split_top(inner.get(open + 1..close)?), effects })
}

/// Whether a value of the type `held` is also one of the type `wanted`, by their texts.
fn type_within(held: &[u8], wanted: &[u8]) -> bool {
    if held == wanted || wanted == b"Any?" {
        return true;
    }
    if wanted == b"Any" {
        return !held.ends_with(b"?");
    }
    if let Some(taken) = wanted.strip_suffix(b"?")
        && type_within(held, taken)
    {
        return true;
    }

    match (function_type(held), function_type(wanted)) {
        (Some(held), Some(wanted)) => function_within(&held, &wanted),
        _ => false,
    }
}

/// Whether a function of the type `held` is also one of the type `wanted`: each parameter the wanted type takes is
/// one the function takes, its result is within the wanted result, and it has no effect the wanted type lacks.
fn function_within(held: &FunctionType<'_>, wanted: &FunctionType<'_>) -> bool {
    held.parameters.len() == wanted.parameters.len()
        && wanted.parameters.iter().zip(&held.parameters).all(|(wanted, held)| type_within(wanted, held))
        && type_within(held.returns, wanted.returns)
        && held.effects.iter().all(|effect| wanted.effects.contains(effect))
}

/// Whether the value of any type is a function whose type, the text its class value holds, is within the one `wanted`
/// names.
///
/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_function_is(value: *const Slot, wanted: ManuallyDrop<Text>) -> bool {
    // SAFETY: the caller's contract above.
    let Mixed::Object(object) = Mixed::of_slot(&unsafe { value.read() }) else {
        return false;
    };
    let Some(held) = object.class_value() else {
        return false;
    };

    match (function_type(&held), function_type(&wanted)) {
        (Some(held), Some(wanted)) => function_within(&held, &wanted),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::arguments;
    use super::name;
    use super::parameter;
    use super::without_null;

    #[test]
    fn a_names_hash_is_the_one_the_compiler_takes() {
        assert_eq!(super::hash(b"App\\Orders\\Order"), 0x0fcf_066d_7fb2_344c);
        assert_eq!(super::hash(b"App\\Orders\\Line"), 0x3637_2b68_b9aa_e1fa);
    }

    #[test]
    fn a_generic_class_is_named_without_its_type_arguments() {
        assert_eq!(name(br"App\Square<App\Square<int>>"), b"App.Square");
        assert_eq!(name(br"List<App\Square<int>>"), b"List<App.Square<int>>");
        assert_eq!(name(br"App\Square<int>?"), b"App.Square<int>?");
        assert_eq!(name(br"Sharp\Async<int>"), b"Sharp.Async<int>");
        assert_eq!(name(b"int|string"), b"int|string");
        assert_eq!(name(br"TItem : App\Shape"), b"TItem");
        assert_eq!(name(br"App\Held<TItem : Any?>"), b"App.Held");
    }

    #[test]
    fn a_type_gives_each_of_its_arguments_whole() {
        let map: [&[u8]; 2] = [b"string", br"App\Box<int, [int, string]>?"];
        assert_eq!(arguments(br"Map<string, App\Box<int, [int, string]>?>?"), map);
        assert_eq!(arguments(b"Function<void(int, string)>"), [] as [&[u8]; 0]);
        assert_eq!(arguments(b"[int, List<int>]"), [] as [&[u8]; 0]);
        assert_eq!(without_null(b"(int|string)?"), b"int|string");
        assert_eq!(parameter(b"TItem : Any?"), Some(&b"TItem"[..]));
        assert_eq!(parameter(b"List<TItem : Any?>"), None);
    }
}

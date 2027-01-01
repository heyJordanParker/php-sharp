//! What every thread of an app shares, spec section 34: a static, a `singleton` and a static's behavior hold only what
//! no thread can change, or what one chain of calls at a time changes, a `synchronized` object.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::ttype::TType;
use mago_codex::ttype::TypeRef;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_codex::visibility::Visibility;
use mago_word::Word;

/// What [`changeable_type`] gives for a value that may be of any class.
pub(crate) const ANYTHING: &str = "Any";

/// The class whose objects a value of `ty` could change, held where every thread reads it.
pub(crate) fn changeable_type(codebase: &CodebaseMetadata, ty: &TUnion) -> Option<Word> {
    let mut seen = Vec::new();

    ty.types.iter().find_map(|atomic| changeable_atomic(codebase, atomic, Held::Itself, &mut seen))
}

/// The class itself, or the class one of its fields holds, when a call or a write could change an object of `class`.
pub(crate) fn changeable_class(codebase: &CodebaseMetadata, class: Word) -> Option<Word> {
    changeable(codebase, class, Held::Itself, &mut Vec::new())
}

/// How a value is reached.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// As the static or the singleton, or as part of a value of it, which a caller may call anything on.
    Itself,
    /// In a field of an object, where an interface is a service the container gives, whose binding is checked itself.
    Field,
    /// Through a `readonly` type, which no call that changes it goes through.
    ReadOnly,
}

fn changeable_atomic(codebase: &CodebaseMetadata, atomic: &TAtomic, held: Held, seen: &mut Vec<Word>) -> Option<Word> {
    if let TAtomic::Object(TObject::Named(named)) = atomic {
        let held = if named.is_readonly { Held::ReadOnly } else { held };

        return changeable(codebase, named.name, held, seen);
    }

    // What a type parameter stands for is known only where the class is used.
    if matches!(atomic, TAtomic::GenericParameter(_)) {
        return None;
    }
    // What `Any?` or `object` holds can be anything, so no one can tell that nothing changes it.
    if matches!(atomic, TAtomic::Mixed(_) | TAtomic::Object(TObject::Any)) {
        return (held == Held::Itself).then(|| mago_word::word(ANYTHING));
    }

    atomic.get_child_nodes().into_iter().find_map(|child| changeable_node(codebase, child, held, seen))
}

fn changeable_node(codebase: &CodebaseMetadata, node: TypeRef<'_>, held: Held, seen: &mut Vec<Word>) -> Option<Word> {
    match node {
        TypeRef::Union(union) => union.types.iter().find_map(|atomic| changeable_atomic(codebase, atomic, held, seen)),
        TypeRef::Atomic(atomic) => changeable_atomic(codebase, atomic, held, seen),
    }
}

fn changeable(codebase: &CodebaseMetadata, name: Word, held: Held, seen: &mut Vec<Word>) -> Option<Word> {
    let class = codebase.get_class_like(name)?;
    // A plain PHP object keeps PHP's rules, and a `synchronized` one changes for one chain of calls at a time.
    if !class.flags.is_sharp() || class.is_synchronized || seen.contains(&class.name) {
        return None;
    }
    seen.push(class.name);
    if class.kind.is_interface() {
        return (held == Held::Itself).then_some(class.name);
    }
    let never_changes = codebase.never_changes(class);
    if !never_changes && held != Held::ReadOnly && changes(codebase, class) {
        return Some(class.name);
    }
    let held = match held {
        Held::ReadOnly => Held::ReadOnly,
        _ if never_changes => held,
        _ => Held::Field,
    };

    class.appearing_property_ids.iter().find_map(|(property, owner)| {
        let property = codebase.get_class_like(*owner)?.properties.get(property)?;
        if property.flags.is_static() {
            return None;
        }
        let kept = &property.type_metadata.as_ref()?.type_union;
        let found = kept.types.iter().find_map(|atomic| changeable_atomic(codebase, atomic, held, seen))?;

        // A `readonly` view or a field is named by the class it stands in, which the developer changes.
        Some(if held == Held::ReadOnly { class.name } else { found })
    })
}

/// Whether a caller can change an object of `class`: by writing one of its properties, or by calling a method that
/// writes a field.
fn changes(codebase: &CodebaseMetadata, class: &ClassLikeMetadata) -> bool {
    let written = class.appearing_property_ids.iter().any(|(property, owner)| {
        let property = codebase.get_class_like(*owner).and_then(|owner| owner.properties.get(property));

        property.is_some_and(|property| {
            !property.flags.is_static()
                && !property.flags.is_readonly()
                // A computed property stores nothing, so only its `set` writes.
                && (!property.flags.is_virtual_property() || property.hooks.contains_key(&mago_word::word("set")))
                && property.write_visibility == Visibility::Public
        })
    });

    written
        || class.appearing_method_ids.iter().any(|(_, method)| {
            let method = codebase.get_method_by_id(method);

            method.is_some_and(|method| {
                !method.flags.is_static()
                    && !method.flags.is_named_constructor()
                    && method.name != mago_word::word("__construct")
                    && (method.writes_this
                        || method.grows.iter().any(|field| is_collection_field(codebase, class, *field)))
            })
        })
}

fn is_collection_field(codebase: &CodebaseMetadata, class: &ClassLikeMetadata, field: Word) -> bool {
    // A property is kept under its PHP name.
    let field = mago_word::word(format!("${}", field.as_str().unwrap_or_default()).as_str());
    let property = class
        .appearing_property_ids
        .get(&field)
        .and_then(|owner| codebase.get_class_like(*owner))
        .and_then(|owner| owner.properties.get(&field));

    property
        .and_then(|property| property.type_metadata.as_ref())
        .is_some_and(|kept| kept.type_union.types.iter().any(|atomic| matches!(atomic, TAtomic::Array(_))))
}

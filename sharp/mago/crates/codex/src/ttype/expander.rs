use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::Arc;

use mago_hash::FixedState;
use mago_hash::HashSet;
use mago_word::Word;
use mago_word::ascii_lowercase_word;

use crate::identifier::function_like::FunctionLikeIdentifier;
use crate::metadata::CodebaseMetadata;
use crate::metadata::class_like::ClassLikeMetadata;
use crate::metadata::function_like::FunctionLikeMetadata;
use crate::ttype::TType;
use crate::ttype::TypeRef;
use crate::ttype::atomic::TAtomic;
use crate::ttype::atomic::alias::TAlias;
use crate::ttype::atomic::array::TArray;
use crate::ttype::atomic::array::key::ArrayKey;
use crate::ttype::atomic::callable::TCallable;
use crate::ttype::atomic::callable::TCallableSignature;
use crate::ttype::atomic::callable::parameter::TCallableParameter;
use crate::ttype::atomic::derived::TDerived;
use crate::ttype::atomic::derived::index_access::TIndexAccess;
use crate::ttype::atomic::derived::int_mask::TIntMask;
use crate::ttype::atomic::derived::int_mask_of::TIntMaskOf;
use crate::ttype::atomic::derived::intersection::TDerivedIntersection;
use crate::ttype::atomic::derived::key_of::TKeyOf;
use crate::ttype::atomic::derived::new::TNew;
use crate::ttype::atomic::derived::properties_of::TPropertiesOf;
use crate::ttype::atomic::derived::template_type::TTemplateType;
use crate::ttype::atomic::derived::value_of::TValueOf;
use crate::ttype::atomic::generic::TGenericParameter;
use crate::ttype::atomic::mixed::TMixed;
use crate::ttype::atomic::object::TObject;
use crate::ttype::atomic::object::named::TNamedObject;
use crate::ttype::atomic::reference::TGlobalReferenceSelector;
use crate::ttype::atomic::reference::TReference;
use crate::ttype::atomic::reference::TReferenceMemberSelector;
use crate::ttype::atomic::scalar::TScalar;
use crate::ttype::atomic::scalar::class_like_string::TClassLikeString;
use crate::ttype::atomic::scalar::int::TInteger;
use crate::ttype::atomic::scalar::string::TString;
use crate::ttype::atomic::scalar::string::TStringLiteral;
use crate::ttype::combiner;
use crate::ttype::template::GenericTemplate;
use crate::ttype::union::TUnion;

thread_local! {
    /// Thread-local set for tracking currently expanding aliases (cycle detection).
    /// Uses a HashSet for accurate tracking without false positives from hash collisions.
    pub(crate) static EXPANDING_ALIASES: RefCell<HashSet<(Word, Word)>> = const { RefCell::new(HashSet::with_hasher(FixedState::with_seed(0))) };

    /// Thread-local set for tracking objects whose type parameters are being expanded (cycle detection).
    static EXPANDING_OBJECT_PARAMS: RefCell<HashSet<Word>> = const { RefCell::new(HashSet::with_hasher(FixedState::with_seed(0))) };

    /// Thread-local set for tracking class constants whose inferred initializer is currently
    /// being expanded. Used to break cycles like `const int b = self::b;` where the inferred
    /// type of a constant is a reference to itself.
    static EXPANDING_CONSTANTS: RefCell<HashSet<(Word, Word)>> = const { RefCell::new(HashSet::with_hasher(FixedState::with_seed(0))) };
}

/// RAII guard to ensure alias expansion state is properly cleaned up.
/// This guarantees the alias is removed from the set even if the expansion panics.
pub(crate) struct AliasExpansionGuard {
    class_name: Word,
    alias_name: Word,
}

impl AliasExpansionGuard {
    #[must_use]
    pub(crate) fn new(class_name: Word, alias_name: Word) -> Self {
        EXPANDING_ALIASES.with(|set| set.borrow_mut().insert((class_name, alias_name)));
        Self { class_name, alias_name }
    }
}

impl Drop for AliasExpansionGuard {
    fn drop(&mut self) {
        EXPANDING_ALIASES.with(|set| set.borrow_mut().remove(&(self.class_name, self.alias_name)));
    }
}

/// RAII guard for object type parameter expansion cycle detection.
struct ObjectParamsExpansionGuard {
    object_name: Word,
}

impl ObjectParamsExpansionGuard {
    #[must_use]
    fn try_new(object_name: Word) -> Option<Self> {
        EXPANDING_OBJECT_PARAMS.with(|set| {
            let mut set = set.borrow_mut();
            if set.contains(&object_name) {
                None
            } else {
                set.insert(object_name);
                Some(Self { object_name })
            }
        })
    }
}

impl Drop for ObjectParamsExpansionGuard {
    fn drop(&mut self) {
        EXPANDING_OBJECT_PARAMS.with(|set| set.borrow_mut().remove(&self.object_name));
    }
}

/// RAII guard for class constant inferred-initializer expansion cycle detection.
///
/// A constant whose initializer references itself (directly via `self::FOO` or
/// transitively via another constant) would otherwise drive `expand_member_reference`
/// into infinite recursion. The guard tracks `(class_name, constant_name)` pairs that
/// are currently being expanded and refuses re-entry.
struct ConstantExpansionGuard {
    class_name: Word,
    constant_name: Word,
}

impl ConstantExpansionGuard {
    #[must_use]
    fn try_new(class_name: Word, constant_name: Word) -> Option<Self> {
        EXPANDING_CONSTANTS.with(|set| {
            let mut set = set.borrow_mut();
            if set.contains(&(class_name, constant_name)) {
                None
            } else {
                set.insert((class_name, constant_name));
                Some(Self { class_name, constant_name })
            }
        })
    }
}

impl Drop for ConstantExpansionGuard {
    fn drop(&mut self) {
        EXPANDING_CONSTANTS.with(|set| set.borrow_mut().remove(&(self.class_name, self.constant_name)));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum StaticClassType {
    #[default]
    None,
    /// The late-static type is bound to this exact class at the call site.
    Exact(Word),
    /// The class is known, but late-static identity must be preserved.
    Name(Word),
    /// The late-static type is bound to a potentially specialized object.
    Object(TObject),
    Generic(TGenericParameter),
}

#[derive(Debug, Default)]
pub struct TypeExpansionOptions {
    pub self_class: Option<Word>,
    pub static_class_type: StaticClassType,
    pub function_is_final: bool,
    /// True when expanding the return type of a method resolved through `@mixin`:
    /// a pre-bound `static` that reaches the receiver through mixin tags rebinds
    /// to the receiver. Elsewhere the mixin relationship between two class names
    /// says nothing about how a value was obtained, so no rebinding happens.
    pub allow_mixin_static_rebind: bool,
    /// True when expanding a type before its type parameters are replaced: a
    /// derived type (`key-of<T>`, `value-of<T>`, ...) that still holds a type
    /// parameter keeps its form, with only its target expanded, so a later
    /// expansion evaluates it against the replaced type instead of `T`'s bound.
    pub keep_generic_derived_types: bool,
}

/// Expands a type union, resolving special types like `self`, `static`, `parent`,
/// type aliases, class constants, and generic type parameters.
pub fn expand_union(codebase: &CodebaseMetadata, return_type: &mut TUnion, options: &TypeExpansionOptions) {
    if !return_type.is_expandable() {
        return;
    }

    let mut types = std::mem::take(&mut return_type.types).into_owned();
    let mut new_return_type_parts: Vec<TAtomic> = Vec::new();
    let mut skip_mask: u64 = 0;

    for (i, return_type_part) in types.iter_mut().enumerate() {
        let mut skip_key = false;
        expand_atomic(return_type_part, codebase, options, &mut skip_key, &mut new_return_type_parts);

        if skip_key && i < 64 {
            skip_mask |= 1u64 << i;
        }
    }

    if skip_mask != 0 {
        let mut idx = 0usize;
        types.retain(|_| {
            let retain = idx >= 64 || (skip_mask & (1u64 << idx)) == 0;
            idx += 1;
            retain
        });

        new_return_type_parts.append(&mut types);

        if new_return_type_parts.is_empty() {
            new_return_type_parts.push(TAtomic::Mixed(TMixed::new()));
        }

        types = if new_return_type_parts.len() > 1 {
            combiner::combine(new_return_type_parts, codebase, combiner::CombinerOptions::default())
        } else {
            new_return_type_parts
        };
    } else if types.len() > 1 {
        types = combiner::combine(types, codebase, combiner::CombinerOptions::default());
    }

    return_type.types = Cow::Owned(types);
}

pub(crate) fn expand_atomic(
    return_type_part: &mut TAtomic,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
    skip_key: &mut bool,
    new_return_type_parts: &mut Vec<TAtomic>,
) {
    match return_type_part {
        TAtomic::Array(array_type) => match array_type {
            TArray::Keyed(keyed_data) => {
                if let Some((key_parameter, value_parameter)) = &mut keyed_data.parameters {
                    expand_union(codebase, Arc::make_mut(key_parameter), options);
                    expand_union(codebase, Arc::make_mut(value_parameter), options);
                }

                if let Some(known_items) = &mut keyed_data.known_items {
                    // Check if any keys need resolution
                    let needs_key_resolution = known_items.keys().any(|k| k.is_class_like_constant());

                    if needs_key_resolution {
                        let old_items = std::mem::take(known_items);
                        for (key, (is_optional, mut value_type)) in old_items {
                            expand_union(codebase, &mut value_type, options);
                            let resolved_key = resolve_array_key(key, codebase, options);
                            known_items.insert(resolved_key, (is_optional, value_type));
                        }
                    } else {
                        for (_, item_type) in known_items.values_mut() {
                            expand_union(codebase, item_type, options);
                        }
                    }
                }
            }
            TArray::List(list_data) => {
                expand_union(codebase, Arc::make_mut(&mut list_data.element_type), options);

                if let Some(known_elements) = &mut list_data.known_elements {
                    for (_, element_type) in known_elements.values_mut() {
                        expand_union(codebase, element_type, options);
                    }
                }
            }
            TArray::Set(element_type) => expand_union(codebase, Arc::make_mut(element_type), options),
        },
        TAtomic::Object(object) => {
            if let Some(parameter) = resolve_generic_static_type(object, codebase, options) {
                *skip_key = true;
                new_return_type_parts.push(TAtomic::GenericParameter(parameter));
            } else {
                expand_object(object, codebase, options);
            }
        }
        TAtomic::Callable(TCallable::Signature(signature)) => {
            if let Some(return_type) = signature.get_return_type_mut() {
                expand_union(codebase, return_type, options);
            }

            for param in signature.get_parameters_mut() {
                if let Some(param_type) = param.get_type_signature_mut() {
                    expand_union(codebase, param_type, options);
                }
            }

            for constraint in &mut signature.constraints {
                expand_union(codebase, Arc::make_mut(&mut constraint.input_type), options);
                if !contains_parameter_variable(&constraint.parameter_type) {
                    expand_union(codebase, Arc::make_mut(&mut constraint.parameter_type), options);
                }
            }
        }
        TAtomic::GenericParameter(parameter) => {
            expand_union(codebase, Arc::make_mut(&mut parameter.constraint), options);
        }
        TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::OfType { constraint, .. })) => {
            expand_union(codebase, Arc::make_mut(constraint), options);
        }
        // The prelude is populated before any project is read, so a prelude type that names a project's class, as
        // `\Sharp\Result<T, \Sharp\ParseError>` on `Sharp\Internal\parseAs`, stays a reference. Once the codebase knows
        // the class, it is the object the reference names, with the type arguments it is written with.
        TAtomic::Reference(TReference::Symbol {
            name,
            parameters,
            variances,
            intersection_types: None,
            is_readonly,
        }) if codebase.get_class_like(*name).is_some() => {
            *skip_key = true;
            let mut named =
                TNamedObject::new(*name).with_type_parameters(parameters.clone()).with_variances(variances.clone());
            named.is_readonly = *is_readonly;
            let mut object = TObject::Named(named);
            expand_object(&mut object, codebase, options);
            new_return_type_parts.push(TAtomic::Object(object));
        }
        TAtomic::Reference(TReference::Member { class_like_name, member_selector }) => {
            *skip_key = true;
            expand_member_reference(*class_like_name, member_selector, codebase, options, new_return_type_parts);
        }
        TAtomic::Reference(TReference::Global { selector }) => {
            *skip_key = true;
            expand_global_reference(selector, codebase, options, new_return_type_parts);
        }
        TAtomic::Callable(TCallable::Alias(id)) => {
            if let Some(value) = get_atomic_of_function_like_identifier(id, codebase) {
                *skip_key = true;
                new_return_type_parts.push(value);
            }
        }
        TAtomic::Conditional(conditional) => {
            *skip_key = true;

            let mut then = (*conditional.then).clone();
            let mut otherwise = (*conditional.otherwise).clone();

            expand_union(codebase, &mut then, options);
            expand_union(codebase, &mut otherwise, options);

            new_return_type_parts.extend(then.types.into_owned());
            new_return_type_parts.extend(otherwise.types.into_owned());
        }
        TAtomic::Alias(alias) => {
            *skip_key = true;
            new_return_type_parts.extend(expand_alias(alias, codebase, options));
        }
        TAtomic::Derived(derived)
            if options.keep_generic_derived_types
                && derived
                    .get_all_child_nodes()
                    .into_iter()
                    .any(|node| matches!(node, TypeRef::Atomic(TAtomic::GenericParameter(_)))) =>
        {
            if let Some(target_type) = derived.get_target_type_mut() {
                expand_union(codebase, target_type, options);
            }
        }
        TAtomic::Derived(derived) => {
            *skip_key = true;
            new_return_type_parts.extend(match derived {
                TDerived::KeyOf(key_of) => expand_key_of(key_of, codebase, options),
                TDerived::ValueOf(value_of) => expand_value_of(value_of, codebase, options),
                TDerived::IndexAccess(index_access) => expand_index_access(index_access, codebase, options),
                TDerived::IntMask(int_mask) => expand_int_mask(int_mask, codebase, options),
                TDerived::IntMaskOf(int_mask_of) => expand_int_mask_of(int_mask_of, codebase, options),
                TDerived::PropertiesOf(properties_of) => expand_properties_of(properties_of, codebase, options),
                TDerived::New(new_type) => expand_new(new_type, codebase, options),
                TDerived::TemplateType(template_type) => expand_template_type(template_type, codebase, options),
                TDerived::Intersection(intersection) => expand_derived_intersection(intersection, codebase, options),
            });
        }
        TAtomic::Iterable(iterable) => {
            expand_union(codebase, Arc::make_mut(&mut iterable.key_type), options);
            expand_union(codebase, Arc::make_mut(&mut iterable.value_type), options);
        }
        _ => {}
    }
}

fn expand_derived_intersection(
    intersection: &TDerivedIntersection,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut base_type = intersection.get_base_type().clone();
    expand_union(codebase, &mut base_type, options);
    let mut results = base_type.types.into_owned();

    for intersection_type in intersection.get_intersection_types().unwrap_or_default() {
        let mut expanded_intersection = TUnion::from_atomic(intersection_type.clone());
        expand_union(codebase, &mut expanded_intersection, options);

        let mut next_results = Vec::with_capacity(results.len() * expanded_intersection.types.len());
        for base in results {
            for additional in expanded_intersection.types.as_ref() {
                if let Some(string) = base.intersect_strings(additional) {
                    next_results.push(string);
                    continue;
                }

                let mut result = base.clone();
                if !result.add_intersection_type(additional.clone()) {
                    return vec![TAtomic::Derived(TDerived::Intersection(intersection.clone()))];
                }
                next_results.push(result);
            }
        }
        results = next_results;
    }

    results
}

/// Resolves a `ClassLikeConstant` array key to its concrete `Integer` or `String` value.
///
/// Looks up the class constant or enum case in the codebase metadata and returns:
/// - `ArrayKey::Integer(value)` if the constant resolves to a literal integer
/// - `ArrayKey::String(value)` if the constant resolves to a literal string
/// - The original key unchanged if it cannot be resolved
fn resolve_array_key(key: ArrayKey, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) -> ArrayKey {
    let ArrayKey::ClassLikeConstant { class_like_name, constant_name } = key else {
        return key;
    };

    // Resolve self/static/this/parent to the actual class name
    let resolved_class_name = {
        let name_lc = ascii_lowercase_word(class_like_name.as_bytes());
        match name_lc.as_bytes() {
            b"self" => options.self_class.unwrap_or(class_like_name),
            b"static" | b"$this" => {
                if let StaticClassType::Exact(name) | StaticClassType::Name(name) = &options.static_class_type {
                    *name
                } else {
                    options.self_class.unwrap_or(class_like_name)
                }
            }
            b"parent" => {
                if let Some(self_class) = options.self_class
                    && let Some(class_metadata) = codebase.get_class_like(self_class)
                    && let Some(parent) = class_metadata.direct_parent_class
                {
                    parent
                } else {
                    class_like_name
                }
            }
            _ => class_like_name,
        }
    };

    let Some(class_like) = codebase.get_class_like(resolved_class_name) else {
        return ArrayKey::ClassLikeConstant { class_like_name, constant_name };
    };

    // Try class constants first
    if let Some(constant) = class_like.constants.get(&constant_name)
        && let Some(inferred) = &constant.inferred_type
    {
        match inferred {
            TAtomic::Scalar(TScalar::Integer(TInteger::Literal(i))) => {
                return ArrayKey::Integer(*i);
            }
            TAtomic::Scalar(TScalar::String(TString { literal: Some(TStringLiteral::Value(s)), .. })) => {
                return ArrayKey::from_string(*s);
            }
            _ => {}
        }
    }

    // Try enum cases
    if let Some(enum_case) = class_like.enum_cases.get(&constant_name)
        && let Some(value_type) = &enum_case.value_type
    {
        match value_type {
            TAtomic::Scalar(TScalar::Integer(TInteger::Literal(i))) => {
                return ArrayKey::Integer(*i);
            }
            TAtomic::Scalar(TScalar::String(TString { literal: Some(TStringLiteral::Value(s)), .. })) => {
                return ArrayKey::from_string(*s);
            }
            _ => {}
        }
    }

    // Cannot resolve - keep as-is
    ArrayKey::ClassLikeConstant { class_like_name, constant_name }
}

#[cold]
fn expand_member_reference(
    class_like_name: Word,
    member_selector: &TReferenceMemberSelector,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
    new_return_type_parts: &mut Vec<TAtomic>,
) {
    if let TReferenceMemberSelector::Identifier(member_name) = member_selector
        && member_name.as_bytes().eq_ignore_ascii_case(b"class")
    {
        new_return_type_parts.push(TAtomic::Scalar(TScalar::literal_class_string(class_like_name)));
        return;
    }

    let Some(class_like) = codebase.get_class_like(class_like_name) else {
        new_return_type_parts.push(TAtomic::Mixed(TMixed::new()));
        return;
    };

    for (constant_name, constant) in &class_like.constants {
        if !member_selector.matches(*constant_name) {
            continue;
        }

        if let Some(inferred_type) = constant.inferred_type.as_ref() {
            let Some(_guard) = ConstantExpansionGuard::try_new(class_like_name, *constant_name) else {
                new_return_type_parts.push(TAtomic::Never);
                continue;
            };

            let mut inferred_type = inferred_type.clone();
            let mut skip_inferred_type = false;
            expand_atomic(&mut inferred_type, codebase, options, &mut skip_inferred_type, new_return_type_parts);

            if !skip_inferred_type {
                new_return_type_parts.push(inferred_type);
            }
        } else if let Some(type_metadata) = constant.type_metadata.as_ref() {
            let mut constant_type = type_metadata.type_union.clone();
            expand_union(codebase, &mut constant_type, options);
            new_return_type_parts.extend(constant_type.types.into_owned());
        } else {
            new_return_type_parts.push(TAtomic::Mixed(TMixed::new()));
        }
    }

    if matches!(member_selector, TReferenceMemberSelector::Wildcard) && !class_like.enum_cases.is_empty() {
        new_return_type_parts.push(TAtomic::Object(TObject::new_enum(class_like.original_name)));
    } else {
        for enum_case_name in class_like.enum_cases.keys() {
            if !member_selector.matches(*enum_case_name) {
                continue;
            }
            new_return_type_parts
                .push(TAtomic::Object(TObject::new_enum_case(class_like.original_name, *enum_case_name)));
        }
    }

    if let TReferenceMemberSelector::Identifier(member_name) = member_selector
        && let Some(type_alias) = class_like.type_aliases.get(member_name)
    {
        let mut alias_type = type_alias.type_union.clone();
        expand_union(codebase, &mut alias_type, options);
        new_return_type_parts.extend(alias_type.types.into_owned());
    }

    if new_return_type_parts.is_empty() {
        new_return_type_parts.push(TAtomic::Mixed(TMixed::new()));
    }
}

fn expand_global_reference(
    selector: &TGlobalReferenceSelector,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
    new_return_type_parts: &mut Vec<TAtomic>,
) {
    for (constant_name, constant) in &codebase.constants {
        if !selector.matches(*constant_name) {
            continue;
        }

        if let Some(inferred_type) = constant.inferred_type.as_ref() {
            let mut inferred_type = inferred_type.clone();
            expand_union(codebase, &mut inferred_type, options);
            new_return_type_parts.extend(inferred_type.types.into_owned());
        } else if let Some(type_metadata) = constant.type_metadata.as_ref() {
            let mut constant_type = type_metadata.type_union.clone();
            expand_union(codebase, &mut constant_type, options);
            new_return_type_parts.extend(constant_type.types.into_owned());
        } else {
            new_return_type_parts.push(TAtomic::Mixed(TMixed::new()));
        }
    }

    if new_return_type_parts.is_empty() {
        new_return_type_parts.push(TAtomic::Mixed(TMixed::new()));
    }
}

fn expand_object(object: &mut TObject, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) {
    resolve_special_class_names(object, codebase, options);

    // A PHP# generic enum written with its type arguments, as `Result<T, ParseError>`, keeps them. A plain PHP enum takes
    // none.
    if let TObject::Named(named) = object
        && named.intersection_types.is_none()
        && named.type_parameters.as_ref().is_none_or(|parameters| parameters.is_empty())
        && let Some(class_metadata) = codebase.get_class_like(named.name)
        && class_metadata.kind.is_enum()
    {
        *object = TObject::new_enum(class_metadata.original_name);
        return;
    }

    let TObject::Named(named) = object else {
        return;
    };

    let has_params = named.type_parameters.as_ref().is_some_and(|p| !p.is_empty());
    let class_metadata = codebase.get_class_like(named.name);
    let has_required_intersections =
        class_metadata.map(|m| !m.require_extends.is_empty() || !m.require_implements.is_empty()).unwrap_or(false);
    let needs_default_params = !has_params && class_metadata.map(|m| !m.template_types.is_empty()).unwrap_or(false);

    if !has_params && !has_required_intersections && !needs_default_params {
        return;
    }

    let Some(_guard) = ObjectParamsExpansionGuard::try_new(named.name) else {
        return;
    };

    if has_required_intersections && let Some(class_metadata) = class_metadata {
        for &required in class_metadata.require_extends.iter().chain(&class_metadata.require_implements) {
            named.add_intersection_type(TAtomic::Object(TObject::Named(TNamedObject::new(required))));
        }
    }

    expand_or_fill_type_parameters(named, codebase, options);
}

fn resolve_generic_static_type(
    object: &TObject,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Option<TGenericParameter> {
    let StaticClassType::Generic(parameter) = &options.static_class_type else {
        return None;
    };
    let TObject::Named(named) = object else {
        return None;
    };

    let special = classify_special_class_name(named.name.as_bytes());
    if matches!(special, SpecialClassName::None) && !named.is_static && !named.is_this {
        return None;
    }

    if matches!(special, SpecialClassName::None)
        && !generic_parameter_can_resolve_static(parameter, named.name, codebase)
    {
        return None;
    }

    let mut parameter = parameter.clone();
    for intersection in named.intersection_types.iter().flatten() {
        parameter.add_intersection_type(intersection.clone());
    }

    Some(parameter)
}

fn generic_parameter_can_resolve_static(
    parameter: &TGenericParameter,
    expected_class: Word,
    codebase: &CodebaseMetadata,
) -> bool {
    parameter.constraint.types.iter().any(|atomic| match atomic {
        TAtomic::Object(TObject::Named(object)) => std::iter::once(object.name)
            .chain(object.intersection_types.iter().flatten().filter_map(TAtomic::get_object_or_enum_name))
            .any(|name| codebase.is_instance_of(name, expected_class)),
        TAtomic::Object(TObject::Enum(object)) => codebase.is_instance_of(object.name, expected_class),
        TAtomic::GenericParameter(parameter) => {
            generic_parameter_can_resolve_static(parameter, expected_class, codebase)
        }
        _ => false,
    })
}

/// Classifies a class-like name as one of the PHP "special" tokens that require
/// resolution against the expansion options. The check is case-insensitive but
/// avoids the (relatively expensive) `ascii_lowercase_word` interning step on
/// the common path where the input is not a special name at all.
#[derive(Copy, Clone, Eq, PartialEq)]
enum SpecialClassName {
    None,
    SelfType,
    Static,
    Parent,
    This,
}

#[inline]
fn classify_special_class_name(name: &[u8]) -> SpecialClassName {
    match name.len() {
        4 => {
            if name.eq_ignore_ascii_case(b"self") {
                SpecialClassName::SelfType
            } else {
                SpecialClassName::None
            }
        }
        5 => {
            if name == b"$this" || name.eq_ignore_ascii_case(b"$this") {
                SpecialClassName::This
            } else {
                SpecialClassName::None
            }
        }
        6 => {
            if name.eq_ignore_ascii_case(b"static") {
                SpecialClassName::Static
            } else if name.eq_ignore_ascii_case(b"parent") {
                SpecialClassName::Parent
            } else {
                SpecialClassName::None
            }
        }
        _ => SpecialClassName::None,
    }
}

/// Resolves `static`, `$this`, `self`, and `parent` to their concrete class names.
fn resolve_special_class_names(object: &mut TObject, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) {
    let TObject::Named(named) = object else {
        return;
    };

    let special = classify_special_class_name(named.name.as_bytes());
    if matches!(special, SpecialClassName::None) && !named.is_static && !named.is_this {
        return;
    }

    let needs_static_resolution = matches!(special, SpecialClassName::Static | SpecialClassName::This);

    if needs_static_resolution && let StaticClassType::Object(TObject::Enum(static_enum)) = &options.static_class_type {
        *object = TObject::Enum(static_enum.clone());
        return;
    }

    // A pre-bound `static` or `$this` type, one a receiver already bound to its class, also rebinds to an enum
    // receiver, but only when the receiver is compatible: an instance of the named class, or reaching it through
    // `@mixin` tags. So a `$this` a call bound to its receiver stays that receiver where an enum's body expands it.
    if matches!(special, SpecialClassName::None)
        && named.is_static
        && let StaticClassType::Object(TObject::Enum(static_enum)) = &options.static_class_type
        && (codebase.is_instance_of(static_enum.name, named.name)
            || (options.allow_mixin_static_rebind && reaches_through_mixins(static_enum.name, named.name, codebase)))
    {
        *object = TObject::Enum(static_enum.clone());
        return;
    }

    let TObject::Named(named) = object else {
        return;
    };

    let was_this = named.is_this;
    match special {
        SpecialClassName::Static | SpecialClassName::This => {
            resolve_static_type(named, was_this, false, codebase, options)
        }
        SpecialClassName::SelfType => {
            if let Some(self_class) = options.self_class {
                named.name = self_class;
            }
        }
        SpecialClassName::Parent => {
            if let Some(self_class) = options.self_class
                && let Some(class_metadata) = codebase.get_class_like(self_class)
                && let Some(parent) = class_metadata.direct_parent_class
            {
                named.name = parent;
            }
        }
        SpecialClassName::None if named.is_static => resolve_static_type(named, was_this, true, codebase, options),
        SpecialClassName::None => {}
    }
}

/// Resolves a `static` or `$this` type to a named object using the static class type from options.
///
/// `is_this_type`: true when the original type was `$this` (same instance), false for `static`.
/// `check_compatibility`: when true, verifies the static type is compatible before resolving.
fn resolve_static_type(
    named: &mut TNamedObject,
    is_this_type: bool,
    check_compatibility: bool,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) {
    match &options.static_class_type {
        StaticClassType::Exact(static_class)
            if !check_compatibility || codebase.is_instance_of(*static_class, named.name) =>
        {
            named.name = *static_class;
            named.is_static = false;
            named.is_this = false;
        }
        StaticClassType::Object(TObject::Named(static_obj)) => {
            // When `check_compatibility` is false, `named.name` is the literal
            // `static`/`$this` keyword rather than a class name, so no
            // compatibility or mixin-reachability question arises.
            let mut crosses_mixin = false;
            if check_compatibility
                && !codebase.is_instance_of(static_obj.name, named.name)
                && !intersection_object_names(static_obj).any(|name| codebase.is_instance_of(name, named.name))
            {
                crosses_mixin = options.allow_mixin_static_rebind
                    && (reaches_through_mixins(static_obj.name, named.name, codebase)
                        || intersection_object_names(static_obj)
                            .any(|name| reaches_through_mixins(name, named.name, codebase)));

                if !crosses_mixin {
                    return;
                }
            }

            if let Some(intersections) = &static_obj.intersection_types {
                named.intersection_types.get_or_insert_with(Vec::new).extend(intersections.iter().cloned());
            }

            // When the receiver reaches the declaring class through `@mixin`, the
            // declaring class's type parameters do not apply to it; the receiver's
            // own parameters (if any) are the correct ones.
            if crosses_mixin
                || (static_obj.type_parameters.is_some() && should_use_static_type_params(named, static_obj, codebase))
            {
                named.type_parameters.clone_from(&static_obj.type_parameters);
            } else if codebase.get_class_like(static_obj.name).is_some_and(|class| class.template_types.is_empty()) {
                // The type arguments `named` holds are the declaring class's, and a receiver class that declares no
                // templates takes none.
                named.type_parameters = None;
            }

            named.name = static_obj.name;
            let effectively_final = is_effectively_final(&static_obj.name, codebase, options);
            named.is_static = !effectively_final;
            named.is_this = !effectively_final && is_this_type;
        }
        StaticClassType::Name(static_class)
            if (!check_compatibility || codebase.is_instance_of(*static_class, named.name)) =>
        {
            named.name = *static_class;
            let effectively_final = is_effectively_final(static_class, codebase, options);
            named.is_static = !effectively_final;
            named.is_this = !effectively_final && is_this_type;
        }
        _ => {}
    }
}

/// Checks whether a class is effectively final for the purpose of `$this`/`static` resolution.
///
/// A class is effectively final when it cannot be extended, meaning `static` === `self`:
///
/// - The class is declared `final`
/// - The class is anonymous
/// - The method is declared `final`
fn is_effectively_final(class_name: &Word, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) -> bool {
    if options.function_is_final {
        return true;
    }

    codebase.get_class_like(*class_name).is_some_and(|meta| meta.name_span.is_none() || meta.flags.is_final())
}

/// Iterates the class names of an object's intersection types.
fn intersection_object_names(obj: &TNamedObject) -> impl Iterator<Item = Word> {
    obj.intersection_types
        .iter()
        .flatten()
        .filter_map(|t| if let TAtomic::Object(obj) = t { obj.get_name() } else { None })
}

/// Checks whether `class_name` reaches `target_name` through a chain of `@mixin`
/// tags. Methods pulled in via `@mixin` have their `static` return types pre-bound
/// to the mixin class, so rebinding them to the class carrying the tag must treat
/// that class as compatible.
fn reaches_through_mixins(class_name: Word, target_name: Word, codebase: &CodebaseMetadata) -> bool {
    let Some(metadata) = codebase.get_class_like(class_name) else {
        return false;
    };

    // Direct mixins cover the overwhelmingly common case; the walk only
    // descends into (and only allocates for) mixins that are chained.
    let mut visited = HashSet::with_hasher(FixedState::with_seed(0));
    let mut stack = Vec::new();
    let mut current = metadata;
    loop {
        for (mixin_name, mixin_metadata) in direct_mixins(current, codebase) {
            if codebase.is_instance_of(mixin_name, target_name) {
                return true;
            }

            if let Some(mixin_metadata) = mixin_metadata
                && !mixin_metadata.mixins.is_empty()
                && visited.insert(mixin_name)
            {
                stack.push(mixin_metadata);
            }
        }

        let Some(next) = stack.pop() else {
            return false;
        };
        current = next;
    }
}

/// Iterates the classes directly named by a class's `@mixin` tags, along with
/// their metadata if known. A generic-parameter mixin (`@mixin T`) names its
/// classes through the template constraint.
fn direct_mixins<'ctx>(
    metadata: &'ctx ClassLikeMetadata,
    codebase: &'ctx CodebaseMetadata,
) -> impl Iterator<Item = (Word, Option<&'ctx ClassLikeMetadata>)> {
    metadata.mixins.iter().flat_map(|mixin| mixin.type_union.types.as_ref().iter()).flat_map(move |mixin_type| {
        let atomics = match mixin_type {
            TAtomic::GenericParameter(TGenericParameter { constraint, .. }) => constraint.types.as_ref(),
            other => std::slice::from_ref(other),
        };

        atomics.iter().filter_map(move |atomic| {
            let mixin_name = atomic.get_object_or_enum_name()?;
            Some((mixin_name, codebase.get_class_like(mixin_name)))
        })
    })
}

/// Returns true if we should use the static object's type parameters instead of the current ones.
/// This is true when current params are None or came from omitted/defaulted template arguments.
fn should_use_static_type_params(named: &TNamedObject, static_obj: &TNamedObject, codebase: &CodebaseMetadata) -> bool {
    let Some(current_params) = &named.type_parameters else {
        return true;
    };

    let Some(class_metadata) = codebase.get_class_like(static_obj.name) else {
        return false;
    };

    let templates = &class_metadata.template_types;

    current_params.len() == templates.len()
        && current_params.iter().zip(templates.values()).all(|(current, template)| {
            current.from_template_fallback()
                || current == &template.constraint
                || template.default.as_ref().is_some_and(|default| current == default)
        })
}

/// Expands existing type parameters and fills omitted arguments.
fn expand_or_fill_type_parameters(
    named: &mut TNamedObject,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) {
    if let Some(class_metadata) = codebase.get_class_like(named.name) {
        let template_count = class_metadata.template_types.len();
        let supplied_count = named.type_parameters.as_ref().map_or(0, Vec::len);

        if supplied_count < template_count {
            let mut params = named.type_parameters.take().unwrap_or_default();
            params.extend(
                class_metadata.template_types.values().skip(supplied_count).map(GenericTemplate::omitted_type_argument),
            );
            named.type_parameters = Some(params);
        }
    }

    if let Some(params) = &mut named.type_parameters {
        for param in params.iter_mut() {
            expand_union(codebase, param, options);
        }
    }
}

#[must_use]
pub fn get_signature_of_function_like_identifier(
    function_like_identifier: &FunctionLikeIdentifier,
    codebase: &CodebaseMetadata,
) -> Option<TCallableSignature> {
    get_signature_of_function_like_identifier_with_options(function_like_identifier, codebase, false)
}

/// Builds a callable signature without eagerly expanding types that depend on one of its
/// parameters.
///
/// This is used for first-class and partial callables, where the concrete argument is only
/// available when the resulting callable is invoked.
#[must_use]
pub fn get_parameter_dependent_signature_of_function_like_identifier(
    function_like_identifier: &FunctionLikeIdentifier,
    codebase: &CodebaseMetadata,
) -> Option<TCallableSignature> {
    get_signature_of_function_like_identifier_with_options(function_like_identifier, codebase, true)
}

fn get_signature_of_function_like_identifier_with_options(
    function_like_identifier: &FunctionLikeIdentifier,
    codebase: &CodebaseMetadata,
    preserve_parameter_dependencies: bool,
) -> Option<TCallableSignature> {
    let (function_like_metadata, options) = match function_like_identifier {
        FunctionLikeIdentifier::Function(name) => (codebase.get_function(*name)?, TypeExpansionOptions::default()),
        FunctionLikeIdentifier::Closure(name) => (codebase.get_closure(name)?, TypeExpansionOptions::default()),
        FunctionLikeIdentifier::Method(classlike_name, method_name) => (
            codebase.get_declaring_method(*classlike_name, *method_name)?,
            TypeExpansionOptions {
                self_class: Some(*classlike_name),
                static_class_type: StaticClassType::Name(*classlike_name),
                ..Default::default()
            },
        ),
    };

    Some(get_signature_of_function_like_metadata_with_options(
        function_like_identifier,
        function_like_metadata,
        codebase,
        &options,
        preserve_parameter_dependencies,
    ))
}

#[must_use]
pub fn get_atomic_of_function_like_identifier(
    function_like_identifier: &FunctionLikeIdentifier,
    codebase: &CodebaseMetadata,
) -> Option<TAtomic> {
    let signature = get_signature_of_function_like_identifier(function_like_identifier, codebase)?;

    Some(TAtomic::Callable(TCallable::Signature(signature)))
}

#[must_use]
pub fn get_signature_of_function_like_metadata(
    function_like_identifier: &FunctionLikeIdentifier,
    function_like_metadata: &FunctionLikeMetadata,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> TCallableSignature {
    get_signature_of_function_like_metadata_with_options(
        function_like_identifier,
        function_like_metadata,
        codebase,
        options,
        false,
    )
}

fn get_signature_of_function_like_metadata_with_options(
    function_like_identifier: &FunctionLikeIdentifier,
    function_like_metadata: &FunctionLikeMetadata,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
    preserve_parameter_dependencies: bool,
) -> TCallableSignature {
    let parameters: Vec<_> = function_like_metadata
        .parameters
        .iter()
        .map(|parameter_metadata| {
            let type_signature = if let Some(t) = parameter_metadata.get_type_metadata() {
                let mut t = t.type_union.clone();
                if !preserve_parameter_dependencies || !contains_parameter_variable(&t) {
                    expand_union(codebase, &mut t, options);
                }
                Some(Arc::new(t))
            } else {
                None
            };

            TCallableParameter::new(
                type_signature,
                parameter_metadata.flags.is_by_reference(),
                parameter_metadata.flags.is_variadic(),
                parameter_metadata.flags.has_default(),
            )
            .with_name(Some(*parameter_metadata.get_name()))
        })
        .collect();

    let return_type = if let Some(type_metadata) = function_like_metadata.return_type_metadata.as_ref() {
        let mut return_type = type_metadata.type_union.clone();
        if !preserve_parameter_dependencies || !contains_parameter_variable(&return_type) {
            expand_union(codebase, &mut return_type, options);
        }
        Some(Arc::new(return_type))
    } else {
        None
    };

    let is_closure = matches!(function_like_identifier, FunctionLikeIdentifier::Closure(_));
    TCallableSignature {
        effects: function_like_metadata.flags.is_sharp().then(Vec::new),
        ..TCallableSignature::new(function_like_metadata.flags.is_pure(), is_closure)
            .with_parameters(parameters)
            .with_return_type(return_type)
            .with_source(Some(*function_like_identifier))
    }
}

#[must_use]
pub fn contains_parameter_variable(union: &TUnion) -> bool {
    union.any_child_node(&mut |node| {
        matches!(
            node,
            TypeRef::Atomic(TAtomic::Variable(variable))
                if !variable.as_bytes().eq_ignore_ascii_case(b"$this")
        )
    })
}

#[cold]
fn expand_key_of(
    return_type_key_of: &TKeyOf,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut target_type = return_type_key_of.get_target_type().clone();
    expand_union(codebase, &mut target_type, options);

    let Some(new_return_types) = TKeyOf::get_key_of_targets(&target_type.types, codebase, false) else {
        return vec![TAtomic::Derived(TDerived::KeyOf(TKeyOf::new(Arc::new(target_type))))];
    };

    new_return_types.types.into_owned()
}

#[cold]
fn expand_value_of(
    return_type_value_of: &TValueOf,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut target_type = return_type_value_of.get_target_type().clone();
    expand_union(codebase, &mut target_type, options);

    let Some(new_return_types) = TValueOf::get_value_of_targets(&target_type.types, codebase, false) else {
        return vec![TAtomic::Derived(TDerived::ValueOf(return_type_value_of.clone()))];
    };

    new_return_types.types.into_owned()
}

#[cold]
fn expand_index_access(
    return_type_index_access: &TIndexAccess,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut target_type = return_type_index_access.get_target_type().clone();
    expand_union(codebase, &mut target_type, options);

    let mut index_type = return_type_index_access.get_index_type().clone();
    expand_union(codebase, &mut index_type, options);

    let Some(new_return_types) =
        TIndexAccess::get_indexed_access_result(&target_type.types, &index_type.types, codebase, false)
    else {
        return vec![TAtomic::Derived(TDerived::IndexAccess(return_type_index_access.clone()))];
    };

    new_return_types.types.into_owned()
}

#[cold]
fn expand_new(new_type: &TNew, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) -> Vec<TAtomic> {
    let mut target_type = new_type.get_target_type().clone();
    expand_union(codebase, &mut target_type, options);

    let Some(new_return_types) = TNew::get_new_targets(&target_type.types, codebase) else {
        return vec![TAtomic::Derived(TDerived::New(new_type.clone()))];
    };

    new_return_types.types.into_owned()
}

#[cold]
fn expand_template_type(
    template_type: &TTemplateType,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut expanded = template_type.clone();
    expand_union(codebase, expanded.get_object_mut(), options);
    expand_union(codebase, expanded.get_class_name_mut(), options);
    expand_union(codebase, expanded.get_template_name_mut(), options);

    let Some(resolved) = expanded.resolve(codebase) else {
        return vec![TAtomic::Mixed(TMixed::new())];
    };

    resolved.types.into_owned()
}

#[cold]
fn expand_int_mask(int_mask: &TIntMask, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) -> Vec<TAtomic> {
    let mut literal_values = Vec::new();

    for value in int_mask.get_values() {
        let mut expanded = value.clone();
        expand_union(codebase, &mut expanded, options);

        if let Some(int_val) = expanded.get_single_literal_int_value() {
            literal_values.push(int_val);
        }
    }

    if literal_values.is_empty() {
        return vec![TAtomic::Scalar(TScalar::int())];
    }

    let combinations = TIntMask::calculate_mask_combinations(&literal_values);
    combinations.into_iter().map(|v| TAtomic::Scalar(TScalar::literal_int(v))).collect()
}

#[cold]
fn expand_int_mask_of(
    int_mask_of: &TIntMaskOf,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut target = int_mask_of.get_target_type().clone();
    expand_union(codebase, &mut target, options);

    let mut literal_values = Vec::new();
    for atomic in target.types.iter() {
        if let Some(int_val) = atomic.get_literal_int_value() {
            literal_values.push(int_val);
        }
    }

    if literal_values.is_empty() {
        return vec![TAtomic::Scalar(TScalar::int())];
    }

    let combinations = TIntMask::calculate_mask_combinations(&literal_values);
    combinations.into_iter().map(|v| TAtomic::Scalar(TScalar::literal_int(v))).collect()
}

#[cold]
fn expand_properties_of(
    properties_of: &TPropertiesOf,
    codebase: &CodebaseMetadata,
    options: &TypeExpansionOptions,
) -> Vec<TAtomic> {
    let mut target_type = properties_of.get_target_type().clone();
    expand_union(codebase, &mut target_type, options);

    let Some(mut keyed_array) =
        TPropertiesOf::get_properties_of_targets(&target_type.types, codebase, properties_of.visibility(), false)
    else {
        return vec![TAtomic::Derived(TDerived::PropertiesOf(properties_of.clone()))];
    };

    let mut skip_keyed_array = false;
    let mut expanded_parts = vec![];
    expand_atomic(&mut keyed_array, codebase, options, &mut skip_keyed_array, &mut expanded_parts);
    if skip_keyed_array {
        expanded_parts
    } else {
        expanded_parts.push(keyed_array);
        expanded_parts
    }
}

#[cold]
fn expand_alias(alias: &TAlias, codebase: &CodebaseMetadata, options: &TypeExpansionOptions) -> Vec<TAtomic> {
    let class_name = alias.get_class_name();
    let alias_name = alias.get_alias_name();

    // Check for cycle using the HashSet
    let is_cycle = EXPANDING_ALIASES.with(|set| set.borrow().contains(&(class_name, alias_name)));

    if is_cycle {
        return vec![TAtomic::Alias(alias.clone())];
    }

    let Some(mut expanded_union) = alias.resolve(codebase).cloned() else {
        return vec![TAtomic::Alias(alias.clone())];
    };

    let _guard = AliasExpansionGuard::new(class_name, alias_name);

    expand_union(codebase, &mut expanded_union, options);

    expanded_union.types.into_owned()
}

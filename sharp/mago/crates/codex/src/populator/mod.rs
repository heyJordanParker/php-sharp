use std::sync::Arc;
use std::sync::Mutex;

use indexmap::IndexMap;
use mago_hash::HashMap;
use mago_hash::HashSet;

use mago_word::Word;
use mago_word::WordSet;
use mago_word::empty_word;
use rayon::iter::ParallelIterator;
use rayon::slice::ParallelSliceMut;

use crate::metadata::CodebaseMetadata;
use crate::metadata::class_like::ClassLikeMetadata;
use crate::metadata::class_like::TemplateTypes;
use crate::metadata::constant::ConstantMetadata;
use crate::metadata::flags::MetadataFlags;
use crate::metadata::function_like::FunctionLikeMetadata;
use crate::metadata::module::populate_service_ids;
use crate::metadata::shared::Shared;
use crate::misc::GenericParent;
use crate::reference::ReferenceOrigin;
use crate::reference::ReferenceSource;
use crate::reference::SymbolReferences;
use crate::symbol::SymbolIdentifier;
use crate::symbol::Symbols;
use crate::ttype::TType;
use crate::ttype::atomic::TAtomic;
use crate::ttype::atomic::array::TArray;
use crate::ttype::atomic::callable::TCallable;
use crate::ttype::atomic::object::TObject;
use crate::ttype::atomic::reference::TReference;
use crate::ttype::atomic::scalar::TScalar;
use crate::ttype::atomic::scalar::class_like_string::TClassLikeString;
use crate::ttype::template::GenericTemplate;
use crate::ttype::template::refuse_bounds;
use crate::ttype::union::TUnion;
use crate::ttype::union::populate_union_type;

mod docblock;
mod hierarchy;
mod merge;
mod methods;
mod properties;
mod signatures;
mod sorter;
mod templates;

/// Populates the codebase metadata, resolving types and inheritance.
///
/// This function processes class-likes, function-likes, and constants to:
///
/// - Resolve type signatures (populating `TUnion` and `TAtomic` types).
/// - Calculate inheritance hierarchies (parent classes, interfaces, traits).
/// - Determine method and property origins (declaring vs. appearing).
/// - Build descendant maps for efficient lookup.
///
/// It fills and derives only the entries that need it: those not populated yet, and the user-defined ones that are not
/// safe. On a codebase built on a populated base, such as the prelude, that is the entries its own files added.
///
/// An entry population writes and leaves equal to what it was keeps the copy it had, as in
/// [`populate_codebase_targeted`].
#[allow(clippy::implicit_hasher)]
pub fn populate_codebase(
    codebase: &mut CodebaseMetadata,
    symbol_references: &mut SymbolReferences,
    safe_symbols: WordSet,
    safe_symbol_members: HashSet<SymbolIdentifier>,
) {
    let unpopulated = unpopulated_symbols(codebase, &safe_symbols, &safe_symbol_members);
    populate_keeping_unchanged(codebase, symbol_references, safe_symbols, safe_symbol_members, unpopulated);
}

/// The symbols a population must fill, by the criteria its steps apply: a class-like or a constant that is not populated,
/// or is user-defined and not safe, as `(name, empty)`, and a function-like that is not populated, or is user-defined
/// and not safe, as `(name, empty)` for a free function and `(class, member)` for a method.
fn unpopulated_symbols(
    codebase: &CodebaseMetadata,
    safe_symbols: &WordSet,
    safe_symbol_members: &HashSet<SymbolIdentifier>,
) -> HashSet<SymbolIdentifier> {
    let mut unpopulated: HashSet<SymbolIdentifier> = HashSet::default();
    for (name, class_like) in &codebase.class_likes {
        if !class_like.flags.is_populated() || (class_like.flags.is_user_defined() && !safe_symbols.contains(name)) {
            unpopulated.insert((*name, empty_word()));
        }
    }
    for (name, function_like) in &codebase.function_likes {
        let is_safe = is_safe_function_like(name, function_like, safe_symbols, safe_symbol_members);
        if !function_like.flags.is_populated() || (function_like.flags.is_user_defined() && !is_safe) {
            unpopulated.insert(if name.0.is_empty() { (name.1, empty_word()) } else { *name });
        }
    }
    for (name, constant) in &codebase.constants {
        if !constant.flags.is_populated() || (constant.flags.is_user_defined() && !safe_symbols.contains(name)) {
            unpopulated.insert((*name, empty_word()));
        }
    }

    unpopulated
}

/// Whether the function-like `name` is as a population filled it before: a closure or arrow function always is, a free
/// function when its name is safe, and a method when it or its class is.
fn is_safe_function_like(
    name: &(Word, Word),
    function_like: &FunctionLikeMetadata,
    safe_symbols: &WordSet,
    safe_symbol_members: &HashSet<SymbolIdentifier>,
) -> bool {
    if function_like.get_kind().is_closure() || function_like.get_kind().is_arrow_function() {
        true
    } else if name.0.is_empty() {
        safe_symbols.contains(&name.1)
    } else {
        safe_symbol_members.contains(name) || safe_symbols.contains(&name.0)
    }
}

/// Populates the codebase with an optional set of dirty (invalidated) symbols for targeted iteration.
///
/// When `dirty_symbols` is provided, function-like, class-type, and constant repopulation
/// uses targeted `get_mut()` lookups instead of scanning the entire HashMap — O(dirty) instead of O(all).
/// This is critical for incremental mode where only a few symbols change per cycle.
///
/// An entry population writes and leaves equal to what it was keeps the copy it had, as a recomputed value that
/// compares equal keeps its old revision, so a store that holds that copy still holds the entry.
#[allow(clippy::implicit_hasher)]
pub fn populate_codebase_targeted(
    codebase: &mut CodebaseMetadata,
    symbol_references: &mut SymbolReferences,
    safe_symbols: WordSet,
    safe_symbol_members: HashSet<SymbolIdentifier>,
    dirty_symbols: HashSet<SymbolIdentifier>,
) {
    populate_keeping_unchanged(codebase, symbol_references, safe_symbols, safe_symbol_members, dirty_symbols);
}

fn populate_keeping_unchanged(
    codebase: &mut CodebaseMetadata,
    symbol_references: &mut SymbolReferences,
    safe_symbols: WordSet,
    safe_symbol_members: HashSet<SymbolIdentifier>,
    dirty_symbols: HashSet<SymbolIdentifier>,
) {
    let class_likes = copies(&codebase.class_likes);
    let scanned_class_likes = copies(&codebase.scanned_class_likes);
    let function_likes = copies(&codebase.function_likes);
    populate_codebase_inner(codebase, symbol_references, safe_symbols, safe_symbol_members, dirty_symbols);
    keep_unchanged(&mut codebase.class_likes, class_likes);
    keep_unchanged(&mut codebase.scanned_class_likes, scanned_class_likes);
    keep_unchanged(&mut codebase.function_likes, function_likes);
}

/// The copy of each of `entries`, by its key.
fn copies<K, T>(entries: &HashMap<K, Shared<T>>) -> Vec<(K, Shared<T>)>
where
    K: Copy,
{
    entries.iter().map(|(key, entry)| (*key, Shared::clone(entry))).collect()
}

/// Gives each of `entries` back the copy `before` holds for its key when it is another copy now with an equal value.
fn keep_unchanged<K, T>(entries: &mut HashMap<K, Shared<T>>, before: Vec<(K, Shared<T>)>)
where
    K: Eq + std::hash::Hash,
    T: PartialEq,
{
    for (key, copy) in before {
        if let Some(entry) = entries.get_mut(&key)
            && !Shared::ptr_eq(entry, &copy)
            && **entry == *copy
        {
            *entry = copy;
        }
    }
}

fn populate_codebase_inner(
    codebase: &mut CodebaseMetadata,
    symbol_references: &mut SymbolReferences,
    safe_symbols: WordSet,
    safe_symbol_members: HashSet<SymbolIdentifier>,
    dirty_symbols: HashSet<SymbolIdentifier>,
) {
    codebase.drop_modules_named_like_plain_classes();
    codebase.populate_class_like_aliases();

    // The dirty symbols hold the changed ones and the ones the cascade invalidated, so each class-like that is not safe
    // is among them: a child class whose parent's method was removed is invalidated though its file didn't change.
    let mut class_likes_to_repopulate = WordSet::default();
    let dirty_class_names: WordSet = dirty_symbols.iter().map(|(name, _)| *name).collect();
    for class_name in &dirty_class_names {
        if let Some(metadata) = codebase.class_likes.get(class_name)
            && (!metadata.flags.is_populated()
                || (metadata.flags.is_user_defined() && !safe_symbols.contains(class_name)))
        {
            class_likes_to_repopulate.insert(*class_name);
        }
    }

    // A class-like population filled before starts again from its scan, with the aliases the codebase gives it now,
    // and a user-defined one fresh from its scan keeps the scan to start from the next time. Only a user-defined
    // class-like is ever filled again.
    for class_like_name in &class_likes_to_repopulate {
        let Some(classlike_info) = codebase.class_likes.get_mut(class_like_name) else {
            continue;
        };
        if classlike_info.flags.is_populated() {
            let Some(scanned) = codebase.scanned_class_likes.get(class_like_name) else {
                unreachable!(
                    "population keeps the scan of each user-defined class-like it fills, `{class_like_name}` too"
                );
            };
            let aliases = std::mem::take(&mut classlike_info.aliases);
            *classlike_info = scanned.clone();
            classlike_info.aliases = aliases;
        } else if classlike_info.flags.is_user_defined() {
            codebase.scanned_class_likes.insert(*class_like_name, classlike_info.clone());
        }
        classlike_info.key_header_names(&codebase.symbols);
    }
    for class_like_name in &class_likes_to_repopulate {
        codebase.mark_class_like_written(*class_like_name);
    }
    // An `extern` line's attributes join each class-like after it starts again from its scan.
    codebase.apply_extern_attributes();

    // The rows of what was written, and the direct descendants it names, before the sealed interfaces read them.
    codebase.populate_class_like_rows();
    codebase.index_direct_parents();
    populate_sealed_interfaces(codebase);

    let sorted_classes = sorter::sort_class_likes(codebase, &class_likes_to_repopulate);
    for class_name in sorted_classes {
        hierarchy::populate_class_like_metadata_iterative(class_name, codebase, symbol_references);
    }

    let incremental = !safe_symbols.is_empty() || !safe_symbol_members.is_empty();

    // Each function-like's signature reads only the symbols, so they are populated at once, each thread into references
    // of its own, which join the codebase's after. A population visits only the dirty function-likes and those of the
    // class-likes it fills again, which hold every one that is not safe.
    let mut visited: HashSet<(Word, Word)> = HashSet::default();
    for (name, member) in &dirty_symbols {
        visited.insert((*name, *member));
        if member.is_empty() {
            visited.insert((empty_word(), *name));
        }
    }
    for class_name in &class_likes_to_repopulate {
        if let Some(class_like) = codebase.class_likes.get(class_name) {
            visited.extend(
                class_like.methods.iter().chain(&class_like.pseudo_methods).map(|method| (*class_name, *method)),
            );
        }
    }
    visited.retain(|key| codebase.function_likes.contains_key(key));
    let populated = Mutex::new(Vec::new());
    let populate_function_like = |name: &(Word, Word),
                                  function_like_metadata: &mut Shared<FunctionLikeMetadata>,
                                  references: &mut SymbolReferences| {
        // A free function is keyed `(empty, name)`, and kept as a top-level symbol by its name.
        let is_safe = !dirty_symbols.contains(name)
            && is_safe_function_like(name, function_like_metadata, &safe_symbols, &safe_symbol_members);

        let force_repopulation = function_like_metadata.flags.is_user_defined() && !is_safe;
        if function_like_metadata.flags.is_populated() && !force_repopulation {
            return;
        }

        let reference_source = if function_like_metadata.get_kind().is_closure() {
            ReferenceSource::Symbol(true, name.1)
        } else if name.1.is_empty() {
            ReferenceSource::Symbol(true, name.0)
        } else {
            ReferenceSource::ClassLikeMember(true, name.0, name.1)
        };

        signatures::populate_function_like_metadata(
            function_like_metadata,
            &codebase.symbols,
            &reference_source,
            references,
            force_repopulation,
        );
        if let Ok(mut populated) = populated.lock() {
            populated.push(*name);
        }
    };
    let references = populate_in_chunks(
        codebase.function_likes.iter_mut().filter(|(key, _)| visited.contains(*key)),
        populate_function_like,
    );
    symbol_references.extend(references);
    for key in populated.into_inner().unwrap_or_default() {
        codebase.mark_function_like_written(key);
    }

    // Each class-like's types read only the symbols too, so they are populated at once the same way. A population visits
    // only the class-likes it fills again.
    let references = populate_in_chunks(
        codebase.class_likes.iter_mut().filter(|(name, _)| class_likes_to_repopulate.contains(*name)),
        |name: &Word, metadata: &mut Shared<ClassLikeMetadata>, references: &mut SymbolReferences| {
            hierarchy::populate_class_like_types(*name, metadata, &codebase.symbols, references, true);
        },
    );
    symbol_references.extend(references);

    let mut dirty_const_names: WordSet = WordSet::default();
    for (name, member) in &dirty_symbols {
        if member.is_empty() {
            dirty_const_names.insert(*name);
        }
    }

    for const_name in dirty_const_names {
        if let Some(constant) = codebase.constants.get_mut(&const_name) {
            let force_repopulation = constant.flags.is_user_defined();
            if constant.flags.is_populated() && !force_repopulation {
                continue;
            }

            populate_constant(const_name, constant, &codebase.symbols, symbol_references, force_repopulation);
        }
    }

    refuse_missing_bounds(codebase);

    // A module's services are no symbol of their own, so every binding's service is populated each time.
    for module in &mut codebase.modules {
        for binding in &mut module.bindings {
            populate_union_type(&mut binding.service.type_union, &codebase.symbols, None, symbol_references, true);
        }
    }

    // Each class-like written moves between the class-likes above it, as population gave them.
    codebase.index_direct_parents();
    codebase.index_ancestors();

    if !incremental || !class_likes_to_repopulate.is_empty() {
        docblock::inherit_method_docblocks(codebase, &safe_symbols, Some(&class_likes_to_repopulate));
        docblock::inherit_property_docblocks(codebase, &safe_symbols, Some(&class_likes_to_repopulate));
    }
    populate_extern_signatures(codebase, symbol_references);
    codebase.populate_derived_maps();
    populate_service_ids(codebase);

    codebase.safe_symbols = safe_symbols;
    codebase.safe_symbol_members = safe_symbol_members;
}

/// Makes the method or function a PHP# caller sees for each one whose first `extern` line states its signature, spec
/// section 23: the declaration with the line's parameters and return type. A caller passes its arguments by the line's
/// names only when each is the declaration's at its place, since PHP reads a named argument by its own name.
fn populate_extern_signatures(codebase: &mut CodebaseMetadata, symbol_references: &mut SymbolReferences) {
    let mut signatures = HashMap::default();
    for declaration in codebase.externs.values().filter_map(|declarations| declarations.first()) {
        let (Some(parameters), Some(key)) = (&declaration.parameters, codebase.extern_declaration(declaration)) else {
            continue;
        };
        let Some(declared) = codebase.function_likes.get(&key) else {
            continue;
        };
        let mut stated = FunctionLikeMetadata::clone(declared);
        let renamed = parameters.iter().enumerate().any(|(index, parameter)| {
            stated.parameters.get(index).is_none_or(|declared| declared.name != parameter.name)
        });
        stated.flags.set(MetadataFlags::NO_NAMED_ARGUMENTS, renamed || stated.flags.forbids_named_arguments());
        stated.parameters.clone_from(parameters);
        stated.return_type_declaration_metadata.clone_from(&declaration.return_type);
        stated.return_type_metadata.clone_from(&declaration.return_type);
        let reference_source = if key.1.is_empty() {
            ReferenceSource::Symbol(true, key.0)
        } else {
            ReferenceSource::ClassLikeMember(true, key.0, key.1)
        };
        signatures::populate_function_like_metadata(
            &mut stated,
            &codebase.symbols,
            &reference_source,
            symbol_references,
            true,
        );
        signatures.insert(key, Shared::new(stated));
    }

    codebase.extern_signatures = signatures.into();
}

/// The number of entries one thread populates in a loop before it hands the rest to the others. A pool thread that
/// waits on its share runs another population's share on its own stack, so each level a population splits into costs
/// every such thread stack: splitting down to one entry overflowed rayon's default 2 MiB threads when twelve
/// populations ran at once.
const POPULATED_TOGETHER: usize = 256;

/// The references of populating each of `entries` with `populate` on rayon's threads, each thread a chunk of them in a
/// loop, into references of its own, which join after.
fn populate_in_chunks<'map, K, V>(
    entries: impl Iterator<Item = (&'map K, &'map mut V)>,
    populate: impl Fn(&K, &mut V, &mut SymbolReferences) + Sync,
) -> SymbolReferences
where
    K: Sync + 'map,
    V: Send + 'map,
{
    let mut entries: Vec<(&K, &mut V)> = entries.collect();

    entries
        .par_chunks_mut(POPULATED_TOGETHER)
        .map(|chunk| {
            let mut references = SymbolReferences::new();
            for (key, value) in chunk {
                populate(key, value, &mut references);
            }

            references
        })
        .reduce(SymbolReferences::new, |mut references, other| {
            references.extend(other);
            references
        })
}

/// Sets the permitted inheritors of each PHP# sealed interface, spec section 20.1: the classes and enums of its
/// namespace that implement it, directly or through an interface that extends it. A class elsewhere is then not
/// permitted to implement it, and a `match` over it covers the set. A new implementer changes the set without changing
/// the interface, so this runs on every population, before the hierarchy gives each class its interfaces.
fn populate_sealed_interfaces(codebase: &mut CodebaseMetadata) {
    fn namespace(name: &Word) -> &[u8] {
        let name = name.as_bytes();

        &name[..name.iter().rposition(|&byte| byte == b'\\').unwrap_or(0)]
    }

    // The sealed interfaces are read from the rows, and each one's implementers from the direct descendants: the classes
    // and enums of its namespace that declare it among their interfaces, or declare an interface that extends it.
    let sealed: Vec<Word> =
        codebase.class_like_rows().iter().filter(|(_, row)| row.flags.is_sealed()).map(|(name, _)| *name).collect();

    for interface in sealed {
        let mut implementers = WordSet::default();
        let mut pending = vec![interface];
        let mut seen = WordSet::default();
        while let Some(parent) = pending.pop() {
            let Some(children) = codebase.direct_classlike_descendants.get(&parent) else {
                continue;
            };
            for child in children {
                let Some(row) = codebase.class_like_rows().get(child) else {
                    continue;
                };
                if row.kind.is_interface() {
                    if seen.insert(*child) {
                        pending.push(*child);
                    }
                } else if (row.kind.is_class() || row.kind.is_enum()) && namespace(child) == namespace(&interface) {
                    implementers.insert(*child);
                }
            }
        }
        let changed = codebase
            .class_likes
            .get(&interface)
            .is_some_and(|metadata| metadata.permitted_inheritors.as_ref() != Some(&implementers));

        // Each member holds the set too, as a member of an enum's does, so a `match` knows it for one of the set. An
        // interface that extends the sealed one holds none: its own implementers are only a part of the set.
        for implementer in &implementers {
            if !changed && !codebase.written_class_likes.contains(implementer) {
                continue;
            }
            if let Some(metadata) = codebase.class_likes.get_mut(implementer) {
                metadata.permitted_inheritors.get_or_insert_default().extend(implementers.iter().copied());
            }
        }
        if changed && let Some(metadata) = codebase.class_likes.get_mut(&interface) {
            metadata.permitted_inheritors = Some(implementers);
        }
    }
}

/// Spec section 11: a PHP# bound that names a type no file declares, as `T : Missing`, bounds nothing, as a bound the
/// checker refuses does, so its one error is the missing type's. The step refuses each such template's bound, and the
/// bound of each type parameter a PHP# type names whose template it refused. Declaring a type a refused bound names
/// runs a full analysis, which scans every bound again.
fn refuse_missing_bounds(codebase: &mut CodebaseMetadata) {
    let CodebaseMetadata { symbols, class_likes, function_likes, written_class_likes, written_function_likes, .. } =
        codebase;
    let declares = |name: Word| symbols.get_kind(symbols.class_key(name)).is_some();
    // A population reads only the entries it wrote: a bound's type is a reference of its entry, so the cascade writes
    // each entry whose bound names a type that changed. Each written key is looked up, so the cost follows what was
    // written and not what the codebase holds.
    //
    // Only a written bound is refused, so an entry with none stays as it is, and no copy of the codebase copies an entry
    // it shares.
    let refuse_templates = |template_types: &mut TemplateTypes, refused: &mut HashSet<(GenericParent, Word)>| {
        refuse_bounds(template_types.iter_mut(), declares);
        refused.extend(
            template_types
                .iter()
                .filter(|(_, template)| {
                    template.written_bound.is_some() && !template.bound_refused && is_refused(&template.constraint)
                })
                .map(|(name, template)| (template.defining_entity, *name)),
        );
    };
    let has_written_bound =
        |template_types: &TemplateTypes| template_types.values().any(|template| template.written_bound.is_some());
    // The type parameters whose bound names a missing type: the checker's refusals are refused where they are scanned.
    let mut refused: HashSet<(GenericParent, Word)> = HashSet::default();
    for key in written_class_likes.iter() {
        if let Some(class) = class_likes.get_mut(key)
            && class.flags.is_sharp()
            && has_written_bound(&class.template_types)
        {
            refuse_templates(&mut class.template_types, &mut refused);
        }
    }
    for key in written_function_likes.iter() {
        if let Some(function) = function_likes.get_mut(key)
            && function.flags.is_sharp()
            && has_written_bound(&function.template_types)
        {
            refuse_templates(&mut function.template_types, &mut refused);
        }
    }
    if refused.is_empty() {
        return;
    }

    let read = |union: &mut TUnion| refuse_type_parameters(union, &refused);
    for key in written_class_likes.iter() {
        let Some(class) = class_likes.get_mut(key) else { continue };
        if !class.flags.is_sharp() {
            continue;
        }
        let class = &mut **class;
        for template in class.template_types.values_mut() {
            read_template(template, &read);
        }
        for property in class.properties.values_mut() {
            for type_metadata in property.type_declaration_metadata.iter_mut().chain(property.type_metadata.iter_mut())
            {
                read(&mut type_metadata.type_union);
            }
        }
        // The type arguments the header writes, as `Shelved<TItem>`, name the class's type parameters too.
        let extended_parameters = class.template_extended_parameters.values_mut().flat_map(IndexMap::values_mut);
        let extended_paths =
            class.template_extended_parameter_paths.values_mut().flatten().flat_map(IndexMap::values_mut);
        let extended_offsets = class.template_extended_offsets.values_mut().flatten();
        for parameter in extended_parameters.chain(extended_paths).chain(extended_offsets) {
            read(parameter);
        }
    }
    for key in written_function_likes.iter() {
        let Some(function) = function_likes.get_mut(key) else { continue };
        if !function.flags.is_sharp() {
            continue;
        }
        let function = &mut **function;
        for template in function.template_types.values_mut() {
            read_template(template, &read);
        }
        let context_templates = function
            .type_resolution_context
            .iter_mut()
            .flat_map(|context| context.get_template_definitions_mut().iter_mut())
            .flat_map(|(name, templates)| templates.iter_mut().map(move |template| (*name, template)));
        for (name, template) in context_templates {
            if refused.contains(&(template.defining_entity, name)) {
                template.constraint = TUnion::from_atomic(TAtomic::Error);
            }
            read_template(template, &read);
        }
        let return_types = function
            .return_type_declaration_metadata
            .iter_mut()
            .chain(function.return_type_metadata.iter_mut())
            .chain(function.extension_receiver.as_deref_mut());
        let parameter_types = function.parameters.iter_mut().flat_map(|parameter| {
            parameter
                .type_declaration_metadata
                .iter_mut()
                .chain(parameter.type_metadata.iter_mut())
                .chain(parameter.out_type.as_deref_mut())
                .chain(parameter.default_type.iter_mut())
        });
        for type_metadata in return_types.chain(parameter_types).chain(function.thrown_types.iter_mut()) {
            read(&mut type_metadata.type_union);
        }
    }
}

/// Refuses the bound of each refused type parameter `template`'s bound and written bound name.
fn read_template(template: &mut GenericTemplate, read: &impl Fn(&mut TUnion)) {
    read(&mut template.constraint);
    if let Some(bound) = template.written_bound.as_mut() {
        read(&mut bound.type_union);
    }
}

/// Refuses the bound of each type parameter `union` names, at any depth, that `refused` holds, keyed by the type
/// parameter's declaration and name.
fn refuse_type_parameters(union: &mut TUnion, refused: &HashSet<(GenericParent, Word)>) {
    if !union.has_template_types() {
        return;
    }

    let read = |union: &mut TUnion| refuse_type_parameters(union, refused);
    for atomic in union.types.to_mut() {
        refuse_atomic_type_parameters(atomic, &read, refused);
    }
}

/// Whether `bound` is the refused type, which a refused bound is.
fn is_refused(bound: &TUnion) -> bool {
    bound.types.iter().all(|atomic| matches!(atomic, TAtomic::Error))
}

/// [`refuse_type_parameters`] for one atomic type.
fn refuse_atomic_type_parameters(
    atomic: &mut TAtomic,
    read: &impl Fn(&mut TUnion),
    refused: &HashSet<(GenericParent, Word)>,
) {
    let read_atomic = |atomic: &mut TAtomic| refuse_atomic_type_parameters(atomic, read, refused);
    match atomic {
        TAtomic::GenericParameter(parameter) => {
            if refused.contains(&(parameter.defining_entity, parameter.parameter_name)) {
                if !is_refused(&parameter.constraint) {
                    parameter.constraint = Arc::new(TUnion::from_atomic(TAtomic::Error));
                }
            } else {
                read(Arc::make_mut(&mut parameter.constraint));
            }
            for intersection_type in parameter.intersection_types.iter_mut().flatten() {
                read_atomic(intersection_type);
            }
        }
        TAtomic::Array(TArray::List(list)) => {
            read(Arc::make_mut(&mut list.element_type));
            for (_, element) in list.known_elements.iter_mut().flat_map(|elements| elements.values_mut()) {
                read(element);
            }
        }
        TAtomic::Array(TArray::Keyed(keyed)) => {
            for (_, item) in keyed.known_items.iter_mut().flat_map(|items| items.values_mut()) {
                read(item);
            }
            if let Some((key, value)) = keyed.parameters.as_mut() {
                read(Arc::make_mut(key));
                read(Arc::make_mut(value));
            }
        }
        TAtomic::Array(TArray::Set(element)) => read(Arc::make_mut(element)),
        TAtomic::Callable(TCallable::Signature(signature)) => {
            if let Some(return_type) = signature.get_return_type_mut() {
                read(return_type);
            }
            for parameter in signature.get_parameters_mut() {
                if let Some(parameter_type) = parameter.get_type_signature_mut() {
                    read(parameter_type);
                }
            }
        }
        TAtomic::Object(TObject::Named(named)) => {
            for parameter in named.get_type_parameters_mut().into_iter().flatten() {
                read(parameter);
            }
            for intersection_type in named.get_intersection_types_mut().into_iter().flatten() {
                read_atomic(intersection_type);
            }
        }
        TAtomic::Iterable(iterable) => {
            read(iterable.get_key_type_mut());
            read(iterable.get_value_type_mut());
        }
        TAtomic::Reference(TReference::Symbol { parameters, intersection_types, .. }) => {
            for parameter in parameters.iter_mut().flatten() {
                read(parameter);
            }
            for intersection_type in intersection_types.iter_mut().flatten() {
                read_atomic(intersection_type);
            }
        }
        TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::OfType { constraint, .. })) => {
            read(Arc::make_mut(constraint));
        }
        TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::Generic { constraint, .. })) => {
            read_atomic(Arc::make_mut(constraint));
        }
        _ => {}
    }
}

/// Populates a single constant's type metadata.
fn populate_constant(
    name: Word,
    constant: &mut ConstantMetadata,
    symbols: &Symbols,
    symbol_references: &mut SymbolReferences,
    force_repopulation: bool,
) {
    for attribute_metadata in &constant.attributes {
        symbol_references.add_attribute_reference(
            ReferenceOrigin::Symbol((name, empty_word())),
            (symbols.class_key(attribute_metadata.name), empty_word()),
            true,
        );
    }

    if let Some(type_metadata) = &mut constant.type_metadata {
        populate_union_type(
            &mut type_metadata.type_union,
            symbols,
            Some(&ReferenceSource::Symbol(true, name)),
            symbol_references,
            force_repopulation,
        );
    }

    if let Some(inferred_type) = &mut constant.inferred_type {
        populate_union_type(
            inferred_type,
            symbols,
            Some(&ReferenceSource::Symbol(true, name)),
            symbol_references,
            force_repopulation,
        );
    }

    constant.flags |= MetadataFlags::POPULATED;
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::borrow::Cow;

    use mago_allocator::LocalArena;
    use mago_database::Database;
    use mago_database::DatabaseReader;
    use mago_database::file::File;
    use mago_database::file::FileType;
    use mago_names::resolver::NameResolver;
    use mago_syntax::parser::parse_file;
    use mago_word::word;

    use super::*;
    use crate::scanner::scan_program;

    /// Scans the file `path` of `file_type` holding `code` into `codebase`.
    fn scan_into(codebase: &mut CodebaseMetadata, path: &'static str, file_type: FileType, code: &'static str) {
        let file = File::new(Cow::Borrowed(path.as_bytes()), file_type, None, Cow::Borrowed(code.as_bytes()));
        let configuration =
            mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
                .into_static();
        let database = Database::single(file, configuration);
        let arena = LocalArena::new();
        for file in database.files() {
            let program = parse_file(&arena, &file);
            let resolved_names = NameResolver::new(&arena).resolve(program);
            codebase.extend(scan_program(
                &arena,
                &file,
                program,
                &resolved_names,
                mago_php_version::PHPVersion::LATEST,
            ));
        }
    }

    /// The codebase of the one file `code` and the references its population records.
    fn populated(code: &'static str) -> (CodebaseMetadata, SymbolReferences) {
        let mut codebase = CodebaseMetadata::new();
        scan_into(&mut codebase, "code.php", FileType::Host, code);
        let mut references = SymbolReferences::new();
        populate_codebase(&mut codebase, &mut references, WordSet::default(), HashSet::default());

        (codebase, references)
    }

    /// A population of files scanned on top of a populated base, as the prelude is, fills the entries it adds and leaves
    /// each entry of the base as it was: the same copy, so a codebase that shares it copies nothing, and the rows made
    /// from it.
    #[test]
    fn a_population_on_a_populated_base_fills_only_the_entries_it_adds() {
        let mut codebase = CodebaseMetadata::new();
        scan_into(
            &mut codebase,
            "base.php",
            FileType::Builtin,
            "<?php\nclass Apple {}\nclass Pear extends Apple {}\nfunction peel(Apple $apple): Pear { return new Pear(); }\n",
        );
        populate_codebase(&mut codebase, &mut SymbolReferences::new(), WordSet::default(), HashSet::default());

        let class_likes: Vec<(Word, Shared<ClassLikeMetadata>)> =
            codebase.class_likes.iter().map(|(name, class_like)| (*name, Shared::clone(class_like))).collect();
        let function_likes: Vec<((Word, Word), Shared<FunctionLikeMetadata>)> =
            codebase.function_likes.iter().map(|(key, function_like)| (*key, Shared::clone(function_like))).collect();
        assert!(!class_likes.is_empty() && !function_likes.is_empty(), "the base holds entries");

        scan_into(
            &mut codebase,
            "added.php",
            FileType::Host,
            "<?php\nclass Grape {}\nfunction pick(Grape $grape): void {}\n",
        );
        populate_codebase(&mut codebase, &mut SymbolReferences::new(), WordSet::default(), HashSet::default());

        for (name, before) in &class_likes {
            let now = codebase.class_likes.get(name).expect("a population keeps the base's class-likes");
            assert!(Shared::ptr_eq(now, before), "{name} was copied by a population that adds other entries");
            assert!(codebase.class_like_rows().contains_key(name), "{name} lost its row");
        }
        for (key, before) in &function_likes {
            let now = codebase.function_likes.get(key).expect("a population keeps the base's function-likes");
            assert!(Shared::ptr_eq(now, before), "{key:?} was copied by a population that adds other entries");
        }
        let grape = codebase.get_class_like(word("Grape")).expect("Grape is scanned");
        assert!(grape.flags.is_populated(), "the class Grape that the population adds is populated");
        assert!(codebase.class_like_rows().contains_key(&word("grape")), "Grape has a row");
        let pick = codebase.function_likes.get(&(empty_word(), word("pick"))).expect("pick is scanned");
        assert!(pick.flags.is_populated(), "the function pick that the population adds is populated");
    }

    /// Each closure is the source of the references its signature makes, as a function is, so two closures of one file
    /// never share one source, whose body references would then depend on which closure was populated first.
    #[test]
    fn two_closures_in_one_file_record_their_references_apart() {
        let (codebase, references) = populated(
            "<?php\nclass Apple {}\nclass Pear {}\n$first = function (Apple $apple): void {};\n$second = function (Pear $pear): void {};\n",
        );

        let source_of = |class: &str| {
            let class = codebase.symbols.class_key(word(class));
            let sources: Vec<ReferenceOrigin> = references.referrers_of(&(class, empty_word())).collect();
            let [ReferenceOrigin::Symbol((closure, member))] = sources[..] else {
                panic!("one closure references {class}, but its sources are {sources:?}");
            };
            assert!(member.is_empty());
            assert!(codebase.get_closure(&closure).is_some(), "{closure} is no closure");

            closure
        };

        assert_ne!(source_of("Apple"), source_of("Pear"));
    }

    /// A trait's private method that a class's `use` makes public is inherited by that class's children and theirs, as
    /// PHP inherits it, whether the class takes it from the trait itself or through a trait that uses it.
    #[test]
    fn a_trait_method_made_public_by_an_alias_is_inherited_by_every_descendant() {
        for code in [
            "<?php\ntrait T { private function m(): void {} }\nclass A { use T { m as public; } }\nclass B extends A {}\nclass C extends B {}\n",
            "<?php\ntrait T2 { private function m(): void {} }\ntrait T1 { use T2; }\nclass A { use T1 { m as public; } }\nclass B extends A {}\nclass C extends B {}\n",
        ] {
            let (codebase, _) = populated(code);
            let c = codebase.get_class_like(word("C")).expect("C is scanned");

            assert!(c.declaring_method_ids.contains_key(&word("m")), "C inherits no `m` in:\n{code}");
        }
    }
}

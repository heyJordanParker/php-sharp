use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::property::PropertyMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::union::TUnion;
use mago_names::ENTITY_COLUMN;
use mago_names::ENTITY_FOREIGN_KEY;
use mago_names::ENTITY_KEY;
use mago_names::ENTITY_PRIMARY_KEY;
use mago_names::ENTITY_TABLE;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;
use crate::expression::call::query_lambda::class_argument;
use crate::expression::call::query_lambda::find_property;
use crate::utils::names::display_sharp_type;

const TO_JSON: &str = "Sharp\\Data\\ToJson";
const INVERSE_PROPERTY: &str = "Sharp\\Data\\InverseProperty";
const USING_ENTITY: &str = "Sharp\\Data\\UsingEntity";
const NOT_MAPPED: &str = "Sharp\\Data\\NotMapped";
/// A struct one column holds as its hash, which is read back with no constructor call.
const HASHED: &str = "Sharp\\Security\\Hashed";

/// The attributes of `Sharp.Data` that describe the column or relation a property is.
const PROPERTY_ATTRIBUTES: [&str; 10] = [
    ENTITY_KEY,
    ENTITY_FOREIGN_KEY,
    TO_JSON,
    "Sharp\\Data\\Column",
    "Sharp\\Data\\ComputedColumnSql",
    INVERSE_PROPERTY,
    USING_ENTITY,
    "Sharp\\Data\\MaxLength",
    NOT_MAPPED,
    "Sharp\\Data\\OnDelete",
];

/// Reports each attribute of [`PROPERTY_ATTRIBUTES`] on a field `class` declares, which `Sharp.Data` maps to nothing,
/// spec section 25.
pub(crate) fn check_field_attributes(context: &mut Context<'_, '_>, class: &ClassLikeMetadata) {
    let codebase = context.codebase;
    let entity = short_name(&class.original_name.to_string());
    let mut problems = Vec::new();
    for (name, property) in class.properties.iter() {
        if !property.flags.is_field() || class.declaring_property_ids.get(name) != Some(&class.name) {
            continue;
        }
        let (Some(span), name) = (property.name_span, property_name(name)) else {
            continue;
        };
        for attribute in PROPERTY_ATTRIBUTES {
            if property.has_attribute(codebase, word(attribute)) {
                let attribute = short_name(attribute);
                problems.push((
                    span,
                    format!(
                        "`[{attribute}]` goes on a property, and `{entity}.{name}` is a field, which `Sharp.Data` doesn't map. Declare it with `{{ get; set; }}`."
                    ),
                ));
            }
        }
    }

    problems.sort_by_key(|(span, _)| span.start.offset);
    for (span, problem) in problems {
        context.collector.report_with_code(
            IssueCode::InvalidAttributeTarget,
            Issue::error(problem).with_annotation(Annotation::primary(span).with_message("Declared here.")),
        );
    }
}

/// Reports what is wrong with the entity class the type argument `value` of a call of a method that `[EntityType]` marks
/// names, as `Database.from<T>()`: a class with no `[Table]`, no key, a key that is not `late`, a `Function` or a
/// collection with no `[ToJson]`, which no column holds, a struct its columns can't build again, and a `[ForeignKey]`
/// that is not on a relation to an entity or has not its key's type. Of this class and each entity it reaches, it
/// reports a `List` of entities that names no relation. A type parameter is the caller's to bound.
pub(crate) fn check_entity_type_argument(context: &mut Context<'_, '_>, value: &TUnion, span: Span) {
    if value.has_template_types() || value.is_mixed() {
        return;
    }
    let codebase = context.codebase;
    let Some(class) = value.get_single_named_object().and_then(|named| codebase.get_class_like(named.name)) else {
        return;
    };

    let mut problems = entity_problems(context, class);
    problems.extend(relation_problems(context, class));
    for problem in problems {
        context.collector.report_with_code(
            IssueCode::InvalidTemplateParameter,
            Issue::error(problem).with_annotation(Annotation::primary(span).with_message("Used here.")),
        );
    }
}

fn entity_problems(context: &Context<'_, '_>, class: &ClassLikeMetadata) -> Vec<String> {
    let codebase = context.codebase;
    let entity = short_name(&class.original_name.to_string());
    let mut problems = Vec::new();

    let table_class = codebase.table_class(class);
    if table_class.is_none() {
        let table = format!("{}s", entity.to_lowercase());
        problems.push(format!("`{entity}` has no `[Table]`. Name its table: `[Table(\"{table}\")]`."));
    }

    let primary: Vec<&[u8]> = table_class
        .unwrap_or(class)
        .attributes
        .iter()
        .find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(ENTITY_PRIMARY_KEY)))
        .map(|attribute| {
            let mut names: Vec<&[u8]> = codebase.attribute_text(attribute, 0, b"property").into_iter().collect();
            names.extend(
                (1..attribute.arguments.len()).filter_map(|position| codebase.attribute_text(attribute, position, b"")),
            );
            names
        })
        .unwrap_or_default();
    let mut keys: Vec<(String, &PropertyMetadata)> = Vec::new();
    // A class of a table that a family shares inherits its key from the class that names the table.
    let inherited = table_class
        .filter(|table| table.name != class.name)
        .into_iter()
        .flat_map(|table| table.properties.iter().filter(|(name, _)| !class.properties.contains_key(name)));
    for (name, property) in class.properties.iter().chain(inherited) {
        let name = property_name(name);
        if property.flags.is_static() {
            continue;
        }
        let marked = property.has_attribute(codebase, word(ENTITY_KEY)) || primary.contains(&name.as_bytes());
        if marked {
            keys.push((name.clone(), property));
        }
        if let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union)
            && union.has_callable()
        {
            problems.push(format!("`{entity}.{name}` is a `Function`, which no column holds."));
        }
        let computed = property.flags.is_virtual_property() && !property.hooks.contains_key(&word("set"));
        if let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union)
            && !computed
            && !property.has_attribute(codebase, word(TO_JSON))
            && !property.has_attribute(codebase, word(NOT_MAPPED))
            && is_unstored_collection(context, union)
        {
            let held = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
            let held = display_sharp_type(context, &held);
            problems.push(format!(
                "`{entity}.{name}` is {} `{held}`, which no column holds. Store it as JSON: [ToJson].",
                article(&held)
            ));
        }
        if let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union)
            && !computed
            && !property.has_attribute(codebase, word(TO_JSON))
            && !property.has_attribute(codebase, word(NOT_MAPPED))
            && let Some((held, parameter)) = unbuilt_struct(context, union)
        {
            problems.push(format!(
                "`{entity}.{name}` is {} `{held}`, whose columns can't build it again: its constructor takes `{parameter}`, and no property of that name stores it. Declare the property, or store it as JSON: [ToJson].",
                article(&held)
            ));
        }
    }

    match keys.as_slice() {
        [] => problems
            .push(format!("`{entity}` has no key. Mark it: `[Key]` on `public late int id {{ get; private set; }}`.")),
        [(name, property)] if !property.flags.is_late() => {
            let written = property
                .type_metadata
                .as_ref()
                .map_or_else(|| "int".to_owned(), |metadata| display_sharp_type(context, &metadata.type_union));
            problems.push(format!(
                "`{entity}.{name}` is the key and isn't `late`. Declare it `public late {written} {name} {{ get; private set; }}`, which the database fills."
            ));
        }
        _ => {}
    }

    for (name, property) in class.properties.iter() {
        let name = property_name(name);
        let Some(foreign) = property
            .attributes
            .iter()
            .find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(ENTITY_FOREIGN_KEY)))
        else {
            continue;
        };
        let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union) else {
            continue;
        };
        let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
        let target = bare
            .get_single_named_object()
            .and_then(|named| codebase.get_class_like(named.name))
            .filter(|target| codebase.table_class(target).is_some());
        let Some(target) = target else {
            problems.push(format!(
                "`[ForeignKey]` goes on a `late` relation to an entity. `{entity}.{name}` is {} `{}`.",
                article(&display_sharp_type(context, union)),
                display_sharp_type(context, union)
            ));

            continue;
        };
        let Some(column) = codebase.attribute_text(foreign, 0, b"name") else {
            continue;
        };
        let column_type =
            class.properties.iter().find(|(candidate, _)| property_name(candidate).as_bytes() == column).and_then(
                |(_, candidate)| candidate.type_metadata.as_ref().map(|metadata| (&metadata.type_union, candidate)),
            );
        let key_type = codebase
            .table_class(target)
            .unwrap_or(target)
            .properties
            .iter()
            .find(|(_, candidate)| !candidate.flags.is_static() && candidate.has_attribute(codebase, word(ENTITY_KEY)))
            .and_then(|(_, candidate)| candidate.type_metadata.as_ref().map(|metadata| &metadata.type_union));
        if let (Some((column_union, _)), Some(key_union)) = (column_type, key_type) {
            let held = display_sharp_type(context, column_union);
            let bare_column =
                if column_union.is_nullable() { column_union.to_non_nullable() } else { column_union.clone() };
            let wanted = display_sharp_type(context, key_union);
            if display_sharp_type(context, &bare_column) != wanted {
                problems.push(format!(
                    "`{entity}.{}` is {} `{held}`, and `{}`'s key is {} `{wanted}`. A foreign key has its key's type.",
                    String::from_utf8_lossy(column),
                    article(&held),
                    short_name(&target.original_name.to_string()),
                    article(&wanted),
                ));
            } else if column_union.is_nullable() != union.is_nullable() {
                let reference = display_sharp_type(context, union);
                problems.push(format!(
                    "`{entity}.{}` is {} `{held}`, and `{entity}.{name}` is {} `{reference}`. Write both with `?`, or neither.",
                    String::from_utf8_lossy(column),
                    article(&held),
                    article(&reference),
                ));
            }
        }
    }

    if let Some(table) = table_class.filter(|table| table.is_tagged()) {
        problems.extend(family_problems(context, table));
    }

    problems
}

/// What is wrong with the lists of `class` and of every entity its relations and lists reach, since `include` and
/// query lambdas follow them.
fn relation_problems(context: &Context<'_, '_>, class: &ClassLikeMetadata) -> Vec<String> {
    let codebase = context.codebase;
    let mut reached: Vec<&ClassLikeMetadata> = vec![class];
    let mut problems = Vec::new();
    let mut next = 0;
    while let Some(&owner) = reached.get(next) {
        next += 1;
        let mut declared: Vec<(&mago_word::Word, &PropertyMetadata)> = Vec::new();
        let mut parent = Some(owner);
        while let Some(current) = parent {
            let own: Vec<_> = current
                .properties
                .iter()
                .filter(|(name, _)| !declared.iter().any(|(known, _)| known == name))
                .collect();
            declared.extend(own);
            parent = current.direct_parent_class.and_then(|name| codebase.get_class_like(name));
        }
        for (name, property) in declared {
            let computed = property.flags.is_virtual_property() && !property.hooks.contains_key(&word("set"));
            if property.flags.is_static()
                || property.flags.is_field()
                || computed
                || property.has_attribute(codebase, word(NOT_MAPPED))
            {
                continue;
            }
            let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union) else {
                continue;
            };
            let entity = short_name(&owner.original_name.to_string());
            let written = format!("`{entity}.{}`", property_name(name));
            let inverse = property.has_attribute(codebase, word(INVERSE_PROPERTY));
            let through = property.has_attribute(codebase, word(USING_ENTITY));
            let json = property.has_attribute(codebase, word(TO_JSON));
            let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
            let (target, is_list) = match bare.get_single() {
                TAtomic::Array(TArray::List(list)) => (entity_of(context, &list.element_type), true),
                _ => (entity_of(context, &bare), false),
            };
            let Some(target) = target.filter(|_| !json || inverse || through) else {
                if inverse || through {
                    let attribute = if inverse { "InverseProperty" } else { "UsingEntity" };
                    let held = display_sharp_type(context, union);
                    problems.push(format!(
                        "`[{attribute}]` goes on a `List` of entities, and {written} is {} `{held}`.",
                        article(&held)
                    ));
                }
                continue;
            };
            if !reached.iter().any(|known| known.name == target.name) {
                reached.push(target);
            }
            let element = short_name(&target.original_name.to_string());
            if !is_list {
                if inverse || through {
                    let attribute = if inverse { "InverseProperty" } else { "UsingEntity" };
                    problems.push(format!(
                        "`[{attribute}]` goes on a `List` of entities, and {written} is {} `{element}`.",
                        article(&element)
                    ));
                }
                continue;
            }
            let named: Vec<&str> = [(inverse, "[InverseProperty]"), (through, "[UsingEntity]"), (json, "[ToJson]")]
                .into_iter()
                .filter_map(|(has, attribute)| has.then_some(attribute))
                .collect();
            match named.as_slice() {
                [] => problems.push(format!(
                    "{written} is a `List<{element}>` that names no relation. Declare `[InverseProperty]` where each `{element}` points at one `{entity}`, `[UsingEntity(typeof(…))]` for many to many, or `[ToJson]` to store it in a column."
                )),
                [first, second, ..] => problems.push(format!("{written} names `{first}` and `{second}`. Keep one.")),
                _ if (inverse || through) && !is_loaded_list(property) => problems.push(format!(
                    "{written} is a loaded relation list. Declare it `late List<{element}> {{ get; }}` (read-only); write rows through `Database.insert` and `Database.delete`."
                )),
                _ if inverse => problems.extend(inverse_problem(context, owner, target, property, &written)),
                _ if through => {
                    let Some(join) = class_argument(codebase, property, USING_ENTITY) else {
                        continue;
                    };
                    if !reached.iter().any(|known| known.name == join.name) {
                        reached.push(join);
                    }
                    problems.extend(join_problems(context, owner, target, join, &written));
                }
                _ => {}
            }
        }
    }

    problems
}

/// Whether `property` is a list only a query fills: `late`, get-only and with no initial value.
fn is_loaded_list(property: &PropertyMetadata) -> bool {
    property.flags.is_late() && property.flags.is_readonly() && !property.flags.has_default()
}

/// Reports an `[InverseProperty]` of `owner` that names no relation of `target` back to it.
fn inverse_problem(
    context: &Context<'_, '_>,
    owner: &ClassLikeMetadata,
    target: &ClassLikeMetadata,
    property: &PropertyMetadata,
    written: &str,
) -> Option<String> {
    let codebase = context.codebase;
    let inverse = property
        .attributes
        .iter()
        .find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(INVERSE_PROPERTY)))
        .and_then(|attribute| codebase.attribute_text(attribute, 0, b"property"))?;
    let inverse = String::from_utf8_lossy(inverse).into_owned();
    let back = find_property(codebase, target, &inverse).is_some_and(|back| refers_to(context, back, owner));
    let element = short_name(&target.original_name.to_string());
    let entity = short_name(&owner.original_name.to_string());

    (!back).then(|| {
        format!(
            "`[InverseProperty]` of {written} names `{element}.{inverse}`, which is no reference to `{entity}` with a `[ForeignKey]`."
        )
    })
}

/// What is wrong with `join`, the entity whose rows link the rows of `owner` to those of `target`.
fn join_problems(
    context: &Context<'_, '_>,
    owner: &ClassLikeMetadata,
    target: &ClassLikeMetadata,
    join: &ClassLikeMetadata,
    written: &str,
) -> Vec<String> {
    let codebase = context.codebase;
    let entity = short_name(&owner.original_name.to_string());
    let element = short_name(&target.original_name.to_string());
    let through = short_name(&join.original_name.to_string());
    if codebase.table_class(join).is_none() {
        return vec![format!("`[UsingEntity]` of {written} names `{through}`, which has no `[Table]`.")];
    }
    if codebase.table_class(owner).map(|table| table.name) == codebase.table_class(target).map(|table| table.name) {
        return vec![format!(
            "{written} is many to many between rows of one table, whose two references of `{through}` can't be told apart. Declare `[InverseProperty]` lists of `{through}`."
        )];
    }

    [(owner, &entity), (target, &element)]
        .into_iter()
        .filter_map(|(side, name)| {
            let count = join.properties.values().filter(|property| refers_to(context, property, side)).count();
            let found = if count == 0 { "none".to_owned() } else { count.to_string() };

            (count != 1).then(|| {
                format!(
                    "`{through}` needs one reference to `{name}` with a `[ForeignKey]` for {written}, and has {found}."
                )
            })
        })
        .collect()
}

/// Whether `property` is a reference, with a `[ForeignKey]`, to an entity of the table of `class`.
fn refers_to(context: &Context<'_, '_>, property: &PropertyMetadata, class: &ClassLikeMetadata) -> bool {
    let codebase = context.codebase;
    let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union) else {
        return false;
    };
    let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
    let table = |class| codebase.table_class(class).map(|table| table.name);

    property.has_attribute(codebase, word(ENTITY_FOREIGN_KEY))
        && entity_of(context, &bare).is_some_and(|target| table(target) == table(class))
}

/// The entity `union` is: a class that a table holds the rows of.
fn entity_of<'ctx>(context: &Context<'ctx, '_>, union: &TUnion) -> Option<&'ctx ClassLikeMetadata> {
    let codebase = context.codebase;
    let class = codebase.get_class_like(union.get_single_named_object()?.name)?;

    codebase.table_class(class).map(|_| class)
}

/// What no table can hold among the classes of the family `table`, one table: a class that names a table of its own,
/// and two classes whose properties of one column differ in type.
fn family_problems(context: &Context<'_, '_>, table: &ClassLikeMetadata) -> Vec<String> {
    let codebase = context.codebase;
    let family = short_name(&table.original_name.to_string());
    let table_name = table
        .attributes
        .iter()
        .find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(ENTITY_TABLE)))
        .and_then(|attribute| codebase.attribute_text(attribute, 0, b"name"))
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .unwrap_or_default();
    let mut problems = Vec::new();
    let mut columns: Vec<(String, String, String)> = Vec::new();
    for (_, variant) in codebase.row_classes(table) {
        let class = short_name(&variant.original_name.to_string());
        if variant.name != table.name && variant.has_attribute(codebase, word(ENTITY_TABLE)) {
            problems.push(format!(
                "`{class}` names a table of its own, and `{family}` already names `{table_name}`. Remove one."
            ));
        }
        for (name, property) in variant.properties.iter() {
            let name = property_name(name);
            let computed = property.flags.is_virtual_property() && !property.hooks.contains_key(&word("set"));
            let Some(union) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union) else {
                continue;
            };
            let unmapped = property.has_attribute(codebase, word(NOT_MAPPED));
            if property.flags.is_static() || property.flags.is_field() || computed || unmapped {
                continue;
            }
            let column = property
                .attributes
                .iter()
                .find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(ENTITY_COLUMN)))
                .and_then(|attribute| codebase.attribute_text(attribute, 0, b"name"))
                .map_or_else(|| name.clone(), |column| String::from_utf8_lossy(column).into_owned());
            let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
            let held = display_sharp_type(context, &bare);
            let written = format!("`{class}.{name}`");
            match columns.iter().find(|(known, ..)| *known == column) {
                Some((_, first, known)) if *known != held => {
                    let problem = format!(
                        "{first} is {} `{known}` and {written} {} `{held}`, in one column. Name another: [Column(\"…\")].",
                        article(known),
                        article(&held),
                    );
                    if !problems.contains(&problem) {
                        problems.push(problem);
                    }
                }
                Some(_) => {}
                None => columns.push((column, written, held)),
            }
        }
    }

    problems
}

/// Whether `union` is a `List`, a `Map` or a `Set` that no table holds: every one but a `List` of entities, which
/// is a relation.
fn is_unstored_collection(context: &Context<'_, '_>, union: &TUnion) -> bool {
    let codebase = context.codebase;
    let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
    match bare.get_single() {
        TAtomic::Array(TArray::List(list)) => list
            .element_type
            .get_single_named_object()
            .and_then(|named| codebase.get_class_like(named.name))
            .is_none_or(|element| codebase.table_class(element).is_none()),
        TAtomic::Array(_) => true,
        _ => false,
    }
}

/// The struct `union` is that its columns can't build again, with the constructor parameter at fault. A struct is one
/// column for each property it stores, and is read back through its constructor, which takes each property by its name.
/// A backed struct is one column its `parse` reads.
fn unbuilt_struct(context: &Context<'_, '_>, union: &TUnion) -> Option<(String, String)> {
    let codebase = context.codebase;
    let bare = if union.is_nullable() { union.to_non_nullable() } else { union.clone() };
    let class = codebase.get_class_like(bare.get_single_named_object()?.name)?;
    if !class.flags.is_struct()
        || class.struct_backing_type.is_some()
        || codebase.class_key(class.name) == codebase.class_key(word(HASHED))
    {
        return None;
    }
    let stored = |parameter: &str| {
        class.properties.iter().any(|(name, property)| {
            property_name(name) == parameter
                && !property.flags.is_static()
                && !property.flags.is_field()
                && (!property.flags.is_virtual_property() || property.hooks.contains_key(&word("set")))
        })
    };
    let constructor = codebase.get_method(class.name, word("__construct"))?;
    let missing = constructor
        .parameters
        .iter()
        .filter(|parameter| !parameter.flags.has_default())
        .map(|parameter| property_name(&parameter.name.0))
        .find(|parameter| !stored(parameter))?;

    Some((display_sharp_type(context, &bare), missing))
}

/// The class name without its namespace.
fn short_name(name: &str) -> String {
    name.rsplit(['\\', '.']).next().unwrap_or(name).to_owned()
}

/// "a" or "an", as the name of a type reads.
fn article(name: &str) -> &'static str {
    if name.chars().next().is_some_and(|first| "aeiouAEIOU".contains(first)) { "an" } else { "a" }
}

/// A property's name without the `$` its identifier carries.
fn property_name(name: &mago_word::Word) -> String {
    name.as_str().unwrap_or_default().trim_start_matches('$').to_owned()
}

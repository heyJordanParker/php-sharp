//! What a build knows of an entity class, a class with `[Table]`, spec section 25: its mapping, which gives
//! `Sharp.Data` the class's table, columns and relations so it reads no class while the app runs, and how an object of
//! it is made from a row. Each build writes these as code of its own.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::attribute::AttributeMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::property::PropertyMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_names::ENTITY_COLUMN;
use mago_names::ENTITY_FOREIGN_KEY;
use mago_names::ENTITY_KEY;
use mago_names::ENTITY_PRIMARY_KEY;
use mago_names::ENTITY_TABLE;
use mago_word::word;

use super::types::Types;
use super::types::type_text;

const TO_JSON: &str = "Sharp\\Data\\ToJson";
const NOT_MAPPED: &str = "Sharp\\Data\\NotMapped";
const INVERSE_PROPERTY: &str = "Sharp\\Data\\InverseProperty";
const USING_ENTITY: &str = "Sharp\\Data\\UsingEntity";
const TAG: &str = "Sharp\\Tag";
/// The structs a column holds as one value.
const ONE_COLUMN: [&str; 4] =
    ["Sharp\\Time\\Instant", "Sharp\\Time\\Date", "Sharp\\Decimal", "Sharp\\Security\\Hashed"];

/// One value of a mapping: plain data, a class by its name as PHP writes it, a type by its PHP# text, or a list.
pub enum Datum {
    Null,
    Bool(bool),
    Text(Vec<u8>),
    Class(Vec<u8>),
    Type(String),
    List(Vec<Datum>),
}

/// How an object of an entity class is made from the value of each column, by its place.
pub enum Row {
    /// The class is abstract, so no row is read as it.
    NoObject,
    /// No object can be made from a row, and why.
    Refused(String),
    Object {
        /// The places of the constructor's arguments, each with its parameter's name once one before it was left out.
        arguments: Vec<(Option<Vec<u8>>, usize)>,
        /// The properties the constructor takes no argument for, written after it.
        writes: Vec<Write>,
    },
}

/// The write of the value at `place` to the property `name`, which the class `declaring` declares.
pub struct Write {
    pub place: usize,
    pub declaring: Vec<u8>,
    pub name: Vec<u8>,
    /// Whether that class is the entity's own.
    pub own: bool,
}

/// An entity class, as a build writes it.
pub struct Entity {
    /// Its table, then a list for each column, each relation and each list of related entities, then the property no
    /// column holds, whether a row alone gives a later save what the row's object held, the family that shares
    /// the table, and the names of its columns as a `SELECT` takes them, or null for a class of a family, whose columns
    /// `EntityModel.mappingOf` adds up.
    pub mapping: Datum,
    pub row: Row,
}

/// A column of a struct's field: the column, the class that declares the property, the property and its type.
type Field<'codebase> = (Vec<u8>, &'codebase [u8], Vec<u8>, &'codebase TUnion);

/// A stored property: the class that declares it, its name and what the build knows of it.
type Stored<'codebase> = (&'codebase [u8], Vec<u8>, &'codebase PropertyMetadata);

/// The entity `name`, whose constructor is `empty` when it has no statement, or none for a class with no `[Table]`.
#[must_use]
pub fn entity(types: &Types, name: &[u8], empty: bool) -> Option<Entity> {
    let codebase = types.codebase();
    let entities = Entities { codebase };
    let class = codebase.get_class_like(word(name))?;
    let table_class = codebase.table_class(class)?;
    let table = entities.table(class)?;
    let mut stored = Vec::new();
    let mut hooked = false;
    let mut selected: Vec<Vec<u8>> = Vec::new();

    let mut columns = Vec::new();
    let mut references = Vec::new();
    let mut lists = Vec::new();
    let mut unstored = None;
    let primary = entities.primary_key(table_class);
    for (declaring, name, property) in entities.stored_properties(class) {
        let Some(declared) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union) else {
            continue;
        };
        if entities.attribute_of(&property.attributes, NOT_MAPPED).is_some() {
            continue;
        }
        let nullable = declared.is_nullable();
        let bare = if nullable { declared.to_non_nullable() } else { declared.clone() };
        let json = entities.attribute_of(&property.attributes, TO_JSON).is_some();
        if !json {
            if let Some(target) = entities.entity_of(&bare) {
                let foreign = entities.attribute_argument(&property.attributes, ENTITY_FOREIGN_KEY, b"name");
                references.push(Datum::List(vec![
                    Datum::Class(declaring.to_vec()),
                    Datum::Text(name),
                    Datum::Class(target.to_vec()),
                    foreign.map_or(Datum::Null, Datum::Text),
                    Datum::Bool(nullable),
                ]));

                continue;
            }
            match bare.get_single() {
                TAtomic::Array(TArray::List(list)) => {
                    let Some(target) = entities.entity_of(&list.element_type) else {
                        unstored = unstored.or_else(|| Some((name.clone(), bare.clone())));

                        continue;
                    };
                    let inverse = entities.attribute_argument(&property.attributes, INVERSE_PROPERTY, b"property");
                    let through = entities
                        .attribute_of(&property.attributes, USING_ENTITY)
                        .and_then(|attribute| codebase.attribute_class(attribute, 0, b"entity"));
                    if inverse.is_some() || through.is_some() {
                        lists.push(Datum::List(vec![
                            Datum::Class(declaring.to_vec()),
                            Datum::Text(name),
                            Datum::Class(target.to_vec()),
                            inverse.map_or(Datum::Null, Datum::Text),
                            through
                                .map_or(Datum::Null, |through| Datum::Class(through.original_name.as_bytes().to_vec())),
                        ]));
                    }

                    continue;
                }
                TAtomic::Array(_) => {
                    unstored = unstored.or_else(|| Some((name.clone(), bare.clone())));

                    continue;
                }
                _ => {}
            }
        }

        let is_key = entities.attribute_of(&property.attributes, ENTITY_KEY).is_some() || primary.contains(&name);
        let column =
            entities.attribute_argument(&property.attributes, ENTITY_COLUMN, b"name").unwrap_or_else(|| name.clone());
        // A struct with a backing type is one column, named as the property, which holds its `value`.
        let backing = entities
            .named_class(&bare)
            .filter(|class| !json && !ONE_COLUMN.iter().any(|one| one.as_bytes() == class.original_name.as_bytes()))
            .and_then(|class| Some((class.original_name.as_bytes(), class.struct_backing_type.clone()?)));
        let is_backed = backing.is_some();
        let cases = if json || is_backed { Vec::new() } else { entities.cases_of(&bare, &column) };
        let held = backing.as_ref().map(|(_, backing)| TUnion::from_atomic(backing.clone()));
        let fields = if let (Some((class, _)), Some(held)) = (backing, &held) {
            vec![(column.clone(), class, b"value".to_vec(), held)]
        } else if json {
            Vec::new()
        } else if cases.is_empty() {
            entities.fields_of(&bare, &column)
        } else {
            entities.shared(&bare, &column)
        };
        if !cases.is_empty() || fields.is_empty() {
            selected.push(column.clone());
        }
        selected.extend(fields.iter().map(|field| field.0.clone()));
        let fields = fields.iter().map(|field| entities.column_field(field)).collect();
        hooked |= property.hooks.contains_key(&word("set"));
        stored.push((declaring, name.clone()));
        columns.push(Datum::List(vec![
            Datum::Class(declaring.to_vec()),
            Datum::Text(name),
            Datum::Text(column),
            entities.type_value(declared),
            Datum::Bool(is_key),
            Datum::Bool(json),
            Datum::List(fields),
            Datum::List(cases),
            Datum::Bool(is_backed),
        ]));
    }

    let unstored = unstored.map_or(Datum::Null, |(name, declared)| {
        Datum::List(vec![Datum::Text(name), Datum::Text(type_text(&declared, codebase).into_bytes())])
    });
    let (row, takes_promoted) = entities.row(class, empty, &stored);
    let family = entities.family(class, table_class);
    let selected = if matches!(family, Datum::Null) { Datum::Text(selected.join(&b", "[..])) } else { Datum::Null };
    let mapping = Datum::List(vec![
        Datum::Text(table),
        Datum::List(columns),
        Datum::List(references),
        Datum::List(lists),
        unstored,
        Datum::Bool(takes_promoted && !hooked),
        family,
        selected,
    ]);

    Some(Entity { mapping, row })
}

#[derive(Clone, Copy)]
struct Entities<'codebase> {
    codebase: &'codebase CodebaseMetadata,
}

impl<'codebase> Entities<'codebase> {
    /// How the entity `class`, whose columns hold the properties `stored`, is made from a row, and whether it holds
    /// each column's value as it is: by a promoted constructor parameter or by a property it writes, with no other
    /// code of the class running.
    fn row(self, class: &'codebase ClassLikeMetadata, empty: bool, stored: &[(&[u8], Vec<u8>)]) -> (Row, bool) {
        let constructor = self.codebase.get_declaring_method(class.name, word("__construct"));
        let mut as_stored = constructor.is_none() || empty;
        let mut arguments = Vec::new();
        let mut constructed = Vec::new();
        let mut skipped = false;
        let mut missing = None;
        for parameter in constructor.iter().flat_map(|constructor| constructor.parameters.iter()) {
            let name = parameter.name.0.as_bytes();
            let name = name.strip_prefix(b"$").unwrap_or(name);
            let Some(place) = stored.iter().position(|(_, property)| property == name) else {
                if !parameter.flags.has_default() && !parameter.flags.is_variadic() {
                    missing = missing.or_else(|| Some(name.to_vec()));
                }
                skipped = true;

                continue;
            };
            let promoted = class.properties.get(&parameter.name.0);
            as_stored &= promoted.is_some_and(|property| property.flags.is_promoted_property());
            constructed.push(place);
            arguments.push((skipped.then(|| name.to_vec()), place));
        }

        let row = if class.flags.is_abstract() {
            Row::NoObject
        } else if let Some(missing) = missing {
            Row::Refused(format!(
                "{}: the constructor parameter {} is no stored property, so a row has no value for it.",
                class.original_name.to_string().replace('\\', "."),
                String::from_utf8_lossy(&missing),
            ))
        } else {
            let writes = stored
                .iter()
                .enumerate()
                .filter(|(place, _)| !constructed.contains(place))
                .map(|(place, (declaring, name))| Write {
                    place,
                    declaring: declaring.to_vec(),
                    name: name.clone(),
                    own: *declaring == class.original_name.as_bytes(),
                })
                .collect();

            Row::Object { arguments, writes }
        };

        (row, as_stored)
    }

    /// `[$tag, $name, $table, [[$name, $class], …]]` of a class whose table a family of classes shares: the tag's
    /// column, the name the class's own rows have there, or null for one no row is read as, the class that names the
    /// table, and each class a row of the class may be read as. Null for a class with a table of its own.
    fn family(self, class: &ClassLikeMetadata, table: &ClassLikeMetadata) -> Datum {
        let Some(tag) = table.tag_key(self.codebase) else {
            return Datum::Null;
        };
        let rows = self.codebase.row_classes(class);
        let own = rows.iter().find(|(_, row)| row.name == class.name);
        let own = own.map_or(Datum::Null, |(name, _)| Datum::Text(name.to_vec()));
        let rows = rows
            .into_iter()
            .map(|(name, row)| {
                Datum::List(vec![Datum::Text(name.to_vec()), Datum::Class(row.original_name.as_bytes().to_vec())])
            })
            .collect();

        Datum::List(vec![
            Datum::Text(tag.to_vec()),
            own,
            Datum::Class(table.original_name.as_bytes().to_vec()),
            Datum::List(rows),
        ])
    }

    /// The stored properties of `class` and of its parents, each with the class that declares it: the class's own in
    /// the order it declares them, then each parent's that is not private, as reflection lists a class's properties.
    fn stored_properties(self, class: &'codebase ClassLikeMetadata) -> Vec<Stored<'codebase>> {
        let mut chain = vec![class];
        while let Some(parent) = chain
            .last()
            .and_then(|class| class.direct_parent_class)
            .and_then(|parent| self.codebase.get_class_like(parent))
        {
            chain.push(parent);
        }

        let mut stored: Vec<Stored> = Vec::new();
        for (depth, declaring) in chain.iter().enumerate() {
            let mut own: Vec<(Vec<u8>, &PropertyMetadata)> = declaring
                .properties
                .iter()
                .filter(|(name, property)| {
                    declaring.declaring_property_ids.get(*name) == Some(&declaring.name)
                        && !property.flags.is_static()
                        && !property.flags.is_field()
                        && (!property.flags.is_virtual_property() || property.hooks.contains_key(&word("set")))
                        && (depth == 0 || !property.read_visibility.is_private())
                })
                .map(|(name, property)| {
                    let name = name.as_bytes();

                    (name.strip_prefix(b"$").unwrap_or(name).to_vec(), property)
                })
                .collect();
            own.sort_by_key(|(_, property)| property.name_span.map_or(0, |span| span.start.offset));
            for (name, property) in own {
                if !stored.iter().any(|(_, known, _)| *known == name) {
                    stored.push((declaring.original_name.as_bytes(), name, property));
                }
            }
        }

        stored
    }

    fn attribute_of<'attributes>(
        self,
        attributes: &'attributes [AttributeMetadata],
        class: &str,
    ) -> Option<&'attributes AttributeMetadata> {
        let codebase = self.codebase;

        attributes.iter().find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(class)))
    }

    /// The text the first argument of the attribute `class` gives, or the one `name` names.
    fn attribute_argument(self, attributes: &[AttributeMetadata], class: &str, name: &[u8]) -> Option<Vec<u8>> {
        let attribute = self.attribute_of(attributes, class)?;

        self.codebase.attribute_text(attribute, 0, name).map(<[u8]>::to_vec)
    }

    /// The table that holds the rows of `class`.
    fn table(self, class: &ClassLikeMetadata) -> Option<Vec<u8>> {
        let table = self.codebase.table_class(class)?;

        self.attribute_argument(&table.attributes, ENTITY_TABLE, b"name")
    }

    /// The properties `[PrimaryKey]` names.
    fn primary_key(self, class: &ClassLikeMetadata) -> Vec<Vec<u8>> {
        let Some(attribute) = self.attribute_of(&class.attributes, ENTITY_PRIMARY_KEY) else {
            return Vec::new();
        };
        let mut names: Vec<Vec<u8>> =
            self.codebase.attribute_text(attribute, 0, b"property").map(<[u8]>::to_vec).into_iter().collect();
        names.extend(
            (1..attribute.arguments.len())
                .filter_map(|position| self.codebase.attribute_text(attribute, position, b"").map(<[u8]>::to_vec)),
        );

        names
    }

    /// The name of the entity class `r#type` is one of.
    fn entity_of(self, r#type: &TUnion) -> Option<&'codebase [u8]> {
        let class = self.named_class(r#type)?;
        self.table(class)?;

        Some(class.original_name.as_bytes())
    }

    fn named_class(self, r#type: &TUnion) -> Option<&'codebase ClassLikeMetadata> {
        match r#type.types.as_ref() {
            [TAtomic::Object(TObject::Named(named))] => self.codebase.get_class_like(named.name),
            [TAtomic::Object(TObject::Enum(r#enum))] => self.codebase.get_class_like(r#enum.name),
            _ => None,
        }
    }

    /// The stored fields of a struct of several columns, each with its column, `<prefix>_<name>` unless `[Column]`
    /// names it. None for a type one column holds.
    fn fields_of(self, r#type: &TUnion, prefix: &[u8]) -> Vec<Field<'codebase>> {
        let Some(class) = self.named_class(r#type) else {
            return Vec::new();
        };
        let held = class.original_name.as_bytes();
        if !class.flags.is_struct() || ONE_COLUMN.iter().any(|one| one.as_bytes() == held) {
            return Vec::new();
        }

        self.columns_of(class, prefix)
    }

    fn columns_of(self, class: &'codebase ClassLikeMetadata, prefix: &[u8]) -> Vec<Field<'codebase>> {
        self.stored_properties(class)
            .into_iter()
            .filter_map(|(declaring, name, property)| {
                let r#type = &property.type_metadata.as_ref()?.type_union;
                let column = self
                    .attribute_argument(&property.attributes, ENTITY_COLUMN, b"name")
                    .unwrap_or_else(|| [prefix, b"_", &name].concat());

                Some((column, declaring, name, r#type))
            })
            .collect()
    }

    fn column_field(self, field: &Field<'_>) -> Datum {
        let (column, declaring, name, r#type) = field;

        Datum::List(vec![
            Datum::Text(column.clone()),
            Datum::Class(declaring.to_vec()),
            Datum::Text(name.clone()),
            self.type_value(r#type),
        ])
    }

    /// The variants of a family with `[Tag]` that a column holds, or none for a type that is no such family.
    fn variant_classes(self, r#type: &TUnion) -> Vec<(Vec<u8>, &'codebase ClassLikeMetadata)> {
        let Some(family) = self.named_class(r#type).filter(|class| self.attribute_of(&class.attributes, TAG).is_some())
        else {
            return Vec::new();
        };

        self.codebase
            .variants(family)
            .into_iter()
            .map(|(name, variant)| (name.map(<[u8]>::to_vec).unwrap_or_default(), variant))
            .collect()
    }

    /// `[$key, $type, $fields]` of each variant of the family `r#type`.
    fn cases_of(self, r#type: &TUnion, prefix: &[u8]) -> Vec<Datum> {
        self.variant_classes(r#type)
            .into_iter()
            .map(|(key, variant)| {
                let fields = self.columns_of(variant, prefix).iter().map(|field| self.column_field(field)).collect();

                Datum::List(vec![
                    Datum::Text(key),
                    Datum::Class(variant.original_name.as_bytes().to_vec()),
                    Datum::List(fields),
                ])
            })
            .collect()
    }

    /// The columns the variants of the family `r#type` take, each once.
    fn shared(self, r#type: &TUnion, prefix: &[u8]) -> Vec<Field<'codebase>> {
        let mut shared: Vec<Field<'codebase>> = Vec::new();
        for (_, variant) in self.variant_classes(r#type) {
            for field in self.columns_of(variant, prefix) {
                if !shared.iter().any(|known| known.0 == field.0) {
                    shared.push(field);
                }
            }
        }

        shared
    }

    /// The `Class` value of `r#type`, as `typeof` gives it.
    fn type_value(self, r#type: &TUnion) -> Datum {
        if let [TAtomic::Object(TObject::Named(named))] = r#type.types.as_ref()
            && named.get_type_parameters().is_none_or(<[TUnion]>::is_empty)
            && let Some(class) = self.codebase.get_class_like(named.name)
        {
            return Datum::Class(class.original_name.as_bytes().to_vec());
        }

        Datum::Type(type_text(r#type, self.codebase))
    }
}

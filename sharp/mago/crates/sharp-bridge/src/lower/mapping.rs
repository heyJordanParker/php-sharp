//! The mapping of an entity class, a class with `[Table]`, as code, spec section 25: the hidden static method
//! `__sharpMapping`, which gives `Sharp.Data` the class's table, columns and relations, so it reads no class while the
//! app runs.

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
use mago_span::Span;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Sequence;
use mago_word::word;

use super::IS_ARRAY;
use super::Lowering;
use super::NULL;
use super::SHARP_AST_ARG_LIST;
use super::SHARP_AST_ARRAY;
use super::SHARP_AST_ARRAY_ELEM;
use super::SHARP_AST_ASSIGN;
use super::SHARP_AST_CLASS_NAME;
use super::SHARP_AST_DIM;
use super::SHARP_AST_METHOD;
use super::SHARP_AST_NAMED_ARG;
use super::SHARP_AST_NEW;
use super::SHARP_AST_PARAM;
use super::SHARP_AST_PARAM_LIST;
use super::SHARP_AST_PROP;
use super::SHARP_AST_RETURN;
use super::SHARP_AST_SHARP_TYPE_OF;
use super::SHARP_AST_STMT_LIST;
use super::SHARP_AST_THROW;
use super::SHARP_AST_TYPE;
use super::ZEND_ACC_PUBLIC;
use super::ZEND_ACC_STATIC;
use super::ZEND_ARRAY_SYNTAX_SHORT;
use super::ZEND_NAME_FQ;
use super::php_method_name;
use super::sharp_value;

const TO_JSON: &str = "Sharp\\Data\\ToJson";
const NOT_MAPPED: &str = "Sharp\\Data\\NotMapped";
const INVERSE_PROPERTY: &str = "Sharp\\Data\\InverseProperty";
const USING_ENTITY: &str = "Sharp\\Data\\UsingEntity";
const TAG: &str = "Sharp\\Tag";
/// The structs a column holds as one value.
const ONE_COLUMN: [&str; 4] =
    ["Sharp\\Time\\Instant", "Sharp\\Time\\Date", "Sharp\\Decimal", "Sharp\\Security\\Hashed"];

/// A column of a struct's field: the column, the class that declares the property, the property and its type.
type Field<'lowering> = (Vec<u8>, &'lowering [u8], Vec<u8>, &'lowering TUnion);

/// A stored property: the class that declares it, its name and what the build knows of it.
type Stored<'lowering> = (&'lowering [u8], Vec<u8>, &'lowering PropertyMetadata);

impl<'lowering> Lowering<'lowering, '_> {
    /// `[$tag, $name, $table, [[$name, $class], …]]` of a class whose table a family of classes shares: the tag's
    /// column, the name the class's own rows have there, or null for one no row is read as, the class that names the
    /// table, and each class a row of the class may be read as. Null for a class with a table of its own.
    fn family(&mut self, line: u32, class: &'lowering ClassLikeMetadata, table: &'lowering ClassLikeMetadata) -> u32 {
        let codebase = self.types.codebase();
        let Some(tag) = table.tag_key(codebase) else {
            return self.zval(line, sharp_value::SHARP_NULL, |_| {});
        };
        let rows = codebase.row_classes(class);
        let tag = self.string(0, line, tag);
        let own = match rows.iter().find(|(_, row)| row.name == class.name) {
            Some((name, _)) => self.string(0, line, name),
            None => self.zval(line, sharp_value::SHARP_NULL, |_| {}),
        };
        let table = self.class_name(line, table.original_name.as_bytes());
        let rows: Vec<u32> = rows
            .into_iter()
            .map(|(name, row)| {
                let name = self.string(0, line, name);
                let row = self.class_name(line, row.original_name.as_bytes());

                self.list_value(line, &[name, row])
            })
            .collect();
        let rows = self.list_value(line, &rows);

        self.list_value(line, &[tag, own, table, rows])
    }

    /// The hidden static methods of an entity, the class being lowered with `members`, none for a class with no
    /// `[Table]`. `public static function __sharpMapping(): array` gives `EntityModel.mappingOf` its table, columns,
    /// relations and lists, the property no column holds, and whether a row alone gives a later save
    /// what the row's object held. `public static function __sharpRow(array $row)` makes an object from the
    /// value of each column, by its place.
    pub(super) fn entity_mapping(&mut self, span: Span, members: &Sequence<ClassLikeMember>) -> Vec<u32> {
        let codebase = self.types.codebase();
        let Some(class) = codebase.get_class_like(word(self.class)) else {
            return Vec::new();
        };
        let Some(table_class) = codebase.table_class(class) else {
            return Vec::new();
        };
        let Some(table) = self.entity_table(class) else {
            return Vec::new();
        };
        let line = self.line(span);
        let mut stored = Vec::new();
        let mut hooked = false;

        let mut columns = Vec::new();
        let mut references = Vec::new();
        let mut lists = Vec::new();
        let mut unstored = None;
        let primary = self.primary_key(table_class);
        for (declaring, name, property) in self.stored_properties(class) {
            let Some(declared) = property.type_metadata.as_ref().map(|metadata| &metadata.type_union) else {
                continue;
            };
            if self.attribute_of(&property.attributes, NOT_MAPPED).is_some() {
                continue;
            }
            let nullable = declared.is_nullable();
            let bare = if nullable { declared.to_non_nullable() } else { declared.clone() };
            let json = self.attribute_of(&property.attributes, TO_JSON).is_some();
            if !json {
                if let Some(target) = self.entity_of(&bare) {
                    let foreign = self.attribute_argument(&property.attributes, ENTITY_FOREIGN_KEY, b"name");
                    let property = self.string(0, line, &name);
                    let target = self.class_name(line, target);
                    let foreign = match foreign {
                        Some(foreign) => self.string(0, line, &foreign),
                        None => self.zval(line, sharp_value::SHARP_NULL, |_| {}),
                    };
                    let nullable = self.boolean(line, nullable);
                    let declaring = self.class_name(line, declaring);
                    references.push(self.list_value(line, &[declaring, property, target, foreign, nullable]));

                    continue;
                }
                match bare.get_single() {
                    TAtomic::Array(TArray::List(list)) => {
                        let Some(target) = self.entity_of(&list.element_type) else {
                            unstored = unstored.or_else(|| Some((name.clone(), bare.clone())));

                            continue;
                        };
                        let inverse = self.attribute_argument(&property.attributes, INVERSE_PROPERTY, b"property");
                        let through = self
                            .attribute_of(&property.attributes, USING_ENTITY)
                            .and_then(|attribute| codebase.attribute_class(attribute, 0, b"entity"));
                        if inverse.is_some() || through.is_some() {
                            let declaring = self.class_name(line, declaring);
                            let property = self.string(0, line, &name);
                            let target = self.class_name(line, target);
                            let inverse = match inverse {
                                Some(inverse) => self.string(0, line, &inverse),
                                None => self.zval(line, sharp_value::SHARP_NULL, |_| {}),
                            };
                            let through = match through {
                                Some(through) => self.class_name(line, through.original_name.as_bytes()),
                                None => self.zval(line, sharp_value::SHARP_NULL, |_| {}),
                            };
                            lists.push(self.list_value(line, &[declaring, property, target, inverse, through]));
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

            let is_key = self.attribute_of(&property.attributes, ENTITY_KEY).is_some() || primary.contains(&name);
            let column =
                self.attribute_argument(&property.attributes, ENTITY_COLUMN, b"name").unwrap_or_else(|| name.clone());
            // A struct with a backing type is one column, named as the property, which holds its `value`.
            let backing = self
                .named_class(&bare)
                .filter(|class| !json && !ONE_COLUMN.iter().any(|one| one.as_bytes() == class.original_name.as_bytes()))
                .and_then(|class| Some((class.original_name.as_bytes(), class.struct_backing_type.clone()?)));
            let is_backed = backing.is_some();
            let cases = if json || is_backed { Vec::new() } else { self.cases_of(line, &bare, &column) };
            let fields = if let Some((class, backing)) = backing {
                let held = TUnion::from_atomic(backing);
                let value = (column.clone(), class, b"value".to_vec(), &held);

                vec![self.column_field(line, &value)]
            } else if json {
                Vec::new()
            } else if cases.is_empty() {
                let fields = self.fields_of(&bare, &column);
                fields.iter().map(|field| self.column_field(line, field)).collect()
            } else {
                self.shared_fields(line, &bare, &column)
            };
            hooked |= property.hooks.contains_key(&word("set"));
            stored.push((declaring, name.clone()));
            let declaring = self.class_name(line, declaring);
            let property = self.string(0, line, &name);
            let column = self.string(0, line, &column);
            let r#type = self.type_value(line, declared);
            let is_key = self.boolean(line, is_key);
            let json = self.boolean(line, json);
            let fields = self.list_value(line, &fields);
            let cases = self.list_value(line, &cases);
            let is_backed = self.boolean(line, is_backed);
            let written = [declaring, property, column, r#type, is_key, json, fields, cases, is_backed];
            columns.push(self.list_value(line, &written));
        }

        let unstored = match unstored {
            Some((name, declared)) => {
                let name = self.string(0, line, &name);
                let declared = self.types.argument_texts(std::slice::from_ref(&declared));
                let declared = self.string(0, line, declared.as_bytes());

                self.list_value(line, &[name, declared])
            }
            None => self.zval(line, sharp_value::SHARP_NULL, |_| {}),
        };
        let table = self.string(0, line, &table);
        let columns = self.list_value(line, &columns);
        let references = self.list_value(line, &references);
        let lists = self.list_value(line, &lists);
        let (row, takes_promoted) = self.row_function(span, class, members, &stored);
        let lazy = self.boolean(line, takes_promoted && !hooked);
        let family = self.family(line, class, table_class);
        let mapping = self.list_value(line, &[table, columns, references, lists, unstored, lazy, family]);
        let statements = [self.node(SHARP_AST_RETURN, 0, line, &[mapping])];
        let parameters = self.node(SHARP_AST_PARAM_LIST, 0, line, &[]);
        let body = self.node(SHARP_AST_STMT_LIST, 0, line, &statements);
        let return_type = self.node(SHARP_AST_TYPE, IS_ARRAY, line, &[]);

        let mapping = self.declaration(
            SHARP_AST_METHOD,
            ZEND_ACC_PUBLIC | ZEND_ACC_STATIC,
            span,
            span,
            b"__sharpMapping",
            &[parameters, NULL, body, return_type, NULL],
        );

        vec![row, mapping]
    }

    /// `__sharpRow` of the entity `class` with `members`, whose columns hold the properties `stored`, each with the
    /// class that declares it, and whether it holds each column's value as it is: by a promoted constructor parameter
    /// or by a property it writes, with no other code of the class running.
    fn row_function(
        &mut self,
        span: Span,
        class: &'lowering ClassLikeMetadata,
        members: &Sequence<ClassLikeMember>,
        stored: &[(&[u8], Vec<u8>)],
    ) -> (u32, bool) {
        let codebase = self.types.codebase();
        let line = self.line(span);
        let constructor = codebase.get_declaring_method(class.name, word("__construct"));
        let mut as_stored = constructor.is_none()
            || members.iter().any(|member| {
                matches!(member, ClassLikeMember::Method(method) if php_method_name(method) == b"__construct"
                    && matches!(&method.body, MethodBody::Concrete(block) if block.statements.is_empty()))
            });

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
            let value = self.row_value(span, place);
            arguments.push(if skipped {
                let name = self.string(0, line, name);

                self.node(SHARP_AST_NAMED_ARG, 0, line, &[name, value])
            } else {
                value
            });
        }

        let mut statements = Vec::new();
        if class.flags.is_abstract() {
            // No row is read as an abstract class, so its row function makes no object.
            let null = self.zval(line, sharp_value::SHARP_NULL, |_| {});
            statements.push(self.node(SHARP_AST_RETURN, 0, line, &[null]));
        } else if let Some(missing) = missing {
            let message = format!(
                "{}: the constructor parameter {} is no stored property, so a row has no value for it.",
                class.original_name.to_string().replace('\\', "."),
                String::from_utf8_lossy(&missing),
            );
            let message = self.string(0, line, message.as_bytes());
            let failure = self.string(ZEND_NAME_FQ, line, b"Sharp\\ArgumentException");
            let message = self.node(SHARP_AST_ARG_LIST, 0, line, &[message]);
            let failure = self.node(SHARP_AST_NEW, 0, line, &[failure, message]);
            statements.push(self.node(SHARP_AST_THROW, 0, line, &[failure]));
        } else {
            let entity = self.string(ZEND_NAME_FQ, line, class.original_name.as_bytes());
            let arguments = self.node(SHARP_AST_ARG_LIST, 0, line, &arguments);
            let created = self.node(SHARP_AST_NEW, 0, line, &[entity, arguments]);
            statements.push(self.assign(span, b"entity", created));
            for (place, (declaring, name)) in stored.iter().enumerate() {
                if constructed.contains(&place) {
                    continue;
                }
                let value = self.row_value(span, place);
                let entity = self.variable(span, b"entity");
                // Another class's property may be closed to this one, so the library writes it from the scope of the
                // class that declares it.
                statements.push(if *declaring == class.original_name.as_bytes() {
                    let name = self.string(0, line, name);
                    let property = self.node(SHARP_AST_PROP, 0, line, &[entity, name]);

                    self.node(SHARP_AST_ASSIGN, 0, line, &[property, value])
                } else {
                    let declaring = self.class_name(line, declaring);
                    let name = self.string(0, line, name);

                    self.global_call(line, b"Sharp\\Internal\\fill", &[entity, declaring, name, value])
                });
            }
            let entity = self.variable(span, b"entity");
            statements.push(self.node(SHARP_AST_RETURN, 0, line, &[entity]));
        }

        let hint = self.node(SHARP_AST_TYPE, IS_ARRAY, line, &[]);
        let name = self.string(0, line, b"row");
        let parameter = self.node(SHARP_AST_PARAM, 0, line, &[hint, name, NULL, NULL, NULL, NULL]);
        let parameters = self.node(SHARP_AST_PARAM_LIST, 0, line, &[parameter]);
        let body = self.node(SHARP_AST_STMT_LIST, 0, line, &statements);
        let method = self.declaration(
            SHARP_AST_METHOD,
            ZEND_ACC_PUBLIC | ZEND_ACC_STATIC,
            span,
            span,
            b"__sharpRow",
            &[parameters, NULL, body, NULL, NULL],
        );

        (method, as_stored)
    }

    /// `$row[$place]`.
    fn row_value(&mut self, span: Span, place: usize) -> u32 {
        let line = self.line(span);
        let row = self.variable(span, b"row");
        let place = self.zval(line, sharp_value::SHARP_LONG, |node| node.long_value = place as i64);

        self.node(SHARP_AST_DIM, 0, line, &[row, place])
    }

    /// The stored properties of `class` and of its parents, each with the class that declares it: the class's own in
    /// the order it declares them, then each parent's that is not private, as reflection lists a class's properties.
    fn stored_properties(&self, class: &'lowering ClassLikeMetadata) -> Vec<Stored<'lowering>> {
        let codebase = self.types.codebase();
        let mut chain = vec![class];
        while let Some(parent) =
            chain.last().and_then(|class| class.direct_parent_class).and_then(|parent| codebase.get_class_like(parent))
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
        &self,
        attributes: &'attributes [AttributeMetadata],
        class: &str,
    ) -> Option<&'attributes AttributeMetadata> {
        let codebase = self.types.codebase();

        attributes.iter().find(|attribute| codebase.class_key(attribute.name) == codebase.class_key(word(class)))
    }

    /// The text the first argument of the attribute `class` gives, or the one `name` names.
    fn attribute_argument(&self, attributes: &[AttributeMetadata], class: &str, name: &[u8]) -> Option<Vec<u8>> {
        let attribute = self.attribute_of(attributes, class)?;

        self.types.codebase().attribute_text(attribute, 0, name).map(<[u8]>::to_vec)
    }

    /// The table that holds the rows of `class`.
    fn entity_table(&self, class: &'lowering ClassLikeMetadata) -> Option<Vec<u8>> {
        let table = self.types.codebase().table_class(class)?;

        self.attribute_argument(&table.attributes, ENTITY_TABLE, b"name")
    }

    /// The properties `[PrimaryKey]` names.
    fn primary_key(&self, class: &ClassLikeMetadata) -> Vec<Vec<u8>> {
        let codebase = self.types.codebase();
        let Some(attribute) = self.attribute_of(&class.attributes, ENTITY_PRIMARY_KEY) else {
            return Vec::new();
        };
        let mut names: Vec<Vec<u8>> =
            codebase.attribute_text(attribute, 0, b"property").map(<[u8]>::to_vec).into_iter().collect();
        names.extend(
            (1..attribute.arguments.len())
                .filter_map(|position| codebase.attribute_text(attribute, position, b"").map(<[u8]>::to_vec)),
        );

        names
    }

    /// The name of the entity class `r#type` is one of.
    fn entity_of(&self, r#type: &TUnion) -> Option<&'lowering [u8]> {
        let class = self.named_class(r#type)?;
        self.entity_table(class)?;

        Some(class.original_name.as_bytes())
    }

    fn named_class(&self, r#type: &TUnion) -> Option<&'lowering ClassLikeMetadata> {
        match r#type.types.as_ref() {
            [TAtomic::Object(TObject::Named(named))] => self.types.codebase().get_class_like(named.name),
            [TAtomic::Object(TObject::Enum(r#enum))] => self.types.codebase().get_class_like(r#enum.name),
            _ => None,
        }
    }

    /// The stored fields of a struct of several columns, each with its column, `<prefix>_<name>` unless `[Column]` names
    /// it. None for a type one column holds.
    fn fields_of(&self, r#type: &TUnion, prefix: &[u8]) -> Vec<Field<'lowering>> {
        let Some(class) = self.named_class(r#type) else {
            return Vec::new();
        };
        let held = class.original_name.as_bytes();
        if !class.flags.is_struct() || ONE_COLUMN.iter().any(|one| one.as_bytes() == held) {
            return Vec::new();
        }

        self.columns_of(class, prefix)
    }

    fn columns_of(&self, class: &'lowering ClassLikeMetadata, prefix: &[u8]) -> Vec<Field<'lowering>> {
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

    fn column_field(&mut self, line: u32, field: &Field<'_>) -> u32 {
        let (column, declaring, name, r#type) = field;
        let column = self.string(0, line, column);
        let declaring = self.class_name(line, declaring);
        let name = self.string(0, line, name);
        let r#type = self.type_value(line, r#type);

        self.list_value(line, &[column, declaring, name, r#type])
    }

    /// The variants of a family with `[Tag]` that a column holds, or none for a type that is no such family.
    fn variant_classes(&self, r#type: &TUnion) -> Vec<(Vec<u8>, &'lowering ClassLikeMetadata)> {
        let Some(family) = self.named_class(r#type).filter(|class| self.attribute_of(&class.attributes, TAG).is_some())
        else {
            return Vec::new();
        };

        self.types
            .codebase()
            .variants(family)
            .into_iter()
            .map(|(name, variant)| (name.map(<[u8]>::to_vec).unwrap_or_default(), variant))
            .collect()
    }

    /// `[$key, $type, $fields]` of each variant of the family `r#type`.
    fn cases_of(&mut self, line: u32, r#type: &TUnion, prefix: &[u8]) -> Vec<u32> {
        self.variant_classes(r#type)
            .into_iter()
            .map(|(key, variant)| {
                let fields: Vec<u32> =
                    self.columns_of(variant, prefix).iter().map(|field| self.column_field(line, field)).collect();
                let key = self.string(0, line, &key);
                let r#type = self.class_name(line, variant.original_name.as_bytes());
                let fields = self.list_value(line, &fields);

                self.list_value(line, &[key, r#type, fields])
            })
            .collect()
    }

    /// The columns the variants of the family `r#type` take, each once.
    fn shared_fields(&mut self, line: u32, r#type: &TUnion, prefix: &[u8]) -> Vec<u32> {
        let mut shared: Vec<Field<'_>> = Vec::new();
        for (_, variant) in self.variant_classes(r#type) {
            for field in self.columns_of(variant, prefix) {
                if !shared.iter().any(|known| known.0 == field.0) {
                    shared.push(field);
                }
            }
        }

        shared.iter().map(|field| self.column_field(line, field)).collect()
    }

    /// The `Class` value of `r#type`, as `typeof` gives it.
    fn type_value(&mut self, line: u32, r#type: &TUnion) -> u32 {
        if let [TAtomic::Object(TObject::Named(named))] = r#type.types.as_ref()
            && named.get_type_parameters().is_none_or(<[TUnion]>::is_empty)
            && let Some(class) = self.types.codebase().get_class_like(named.name)
        {
            return self.class_name(line, class.original_name.as_bytes());
        }
        let text = self.types.argument_texts(std::slice::from_ref(r#type));
        let text = self.type_text(line, &text);

        self.node(SHARP_AST_SHARP_TYPE_OF, 0, line, &[text])
    }

    /// `X::class` of the class `name`.
    fn class_name(&mut self, line: u32, name: &[u8]) -> u32 {
        let name = self.string(ZEND_NAME_FQ, line, name);

        self.node(SHARP_AST_CLASS_NAME, 0, line, &[name])
    }

    fn boolean(&mut self, line: u32, value: bool) -> u32 {
        let value = if value { sharp_value::SHARP_TRUE } else { sharp_value::SHARP_FALSE };

        self.zval(line, value, |_| {})
    }

    fn list_value(&mut self, line: u32, values: &[u32]) -> u32 {
        let elements: Vec<u32> =
            values.iter().map(|&value| self.node(SHARP_AST_ARRAY_ELEM, 0, line, &[value, NULL])).collect();

        self.node(SHARP_AST_ARRAY, ZEND_ARRAY_SYNTAX_SHORT, line, &elements)
    }
}

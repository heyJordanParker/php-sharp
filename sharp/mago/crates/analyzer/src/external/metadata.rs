use std::collections::BTreeMap;
use std::hash::DefaultHasher;
use std::hash::Hasher;
use std::sync::Arc;

use mago_codex::assertion::Assertion;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::attribute::AttributeMetadata;
use mago_codex::metadata::attribute::ConstantExpression;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::class_like::TemplateTypes;
use mago_codex::metadata::class_like_constant::ClassLikeConstantMetadata;
use mago_codex::metadata::constant::ConstantMetadata;
use mago_codex::metadata::enum_case::EnumCaseMetadata;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::metadata::function_like::FunctionLikeKind;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::function_like::MethodMetadata;
use mago_codex::metadata::parameter::FunctionLikeParameterMetadata;
use mago_codex::metadata::property::PropertyMetadata;
use mago_codex::metadata::property_hook::PropertyHookMetadata;
use mago_codex::metadata::ttype::TypeMetadata;
use mago_codex::metadata::version_constraint::VersionConstraint;
use mago_codex::symbol::SymbolKind;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::key::ArrayKey;
use mago_codex::ttype::template::variance::Variance;
use mago_codex::ttype::union::TUnion;
use mago_codex::visibility::Visibility;
use mago_database::file::File;
use mago_extension::PayloadReader;
use mago_extension::Value;
use mago_extension::ValueReader;
use mago_extension::ValueWriter;
use mago_hash::HashMap;
use mago_span::Span;
use mago_syntax::dialect::Dialect;
use mago_word::Word;
use mago_word::word;

use crate::external::ExternalAnalysisSession;
use crate::external::error::ExternalAnalyzerError;
use crate::external::error::protocol;
use crate::external::protocol::case;
use crate::external::protocol::complete_type_object;
use crate::external::protocol::complete_type_snapshot;
use crate::external::protocol::decode_function_like_identifier;
use crate::external::protocol::function_like_object;
use crate::external::protocol::generic_parent_object;
use crate::external::protocol::object;
use crate::external::protocol::sdk_class;
use crate::external::protocol::snapshot_type_object;
use crate::external::protocol::span_object;
use crate::external::reads::hash_values;
use crate::utils::names::declared_method_name;

pub(super) const CODEBASE_QUERY_REQUEST: u16 = 4;
pub(super) const CODEBASE_QUERY_RESPONSE: u16 = 0x8004;

pub(super) const GET_CLASS_LIKES: u8 = 1;
pub(super) const GET_FUNCTIONS: u8 = 2;
const GET_METHODS: u8 = 3;
pub(super) const GET_CONSTANTS: u8 = 4;
const GET_PROPERTIES: u8 = 5;
const GET_CLASS_CONSTANTS: u8 = 6;
const GET_ENUM_CASES: u8 = 7;
pub(super) const LIST_CLASS_LIKES: u8 = 8;
pub(super) const LIST_FUNCTIONS: u8 = 9;
pub(super) const LIST_CONSTANTS: u8 = 10;
const GET_DECLARING_METHODS: u8 = 11;
const GET_DECLARING_PROPERTIES: u8 = 12;
pub(super) const CHECK_EXISTENCE: u8 = 13;
const CHECK_MEMBER_EXISTENCE: u8 = 14;
pub(super) const GET_CLASS_LIKE_RELATIONS: u8 = 15;
const GET_MAGIC_PROPERTIES: u8 = 16;
const GET_DECLARING_MAGIC_PROPERTIES: u8 = 17;
const GET_FUNCTION_LIKES: u8 = 18;
pub(super) const FIND_METHODS: u8 = 19;

const ANY_CLASS_LIKE: u8 = 0;
const CLASS: u8 = 1;
const INTERFACE: u8 = 2;
const TRAIT: u8 = 3;
pub(super) const ENUM: u8 = 4;

const MAXIMUM_QUERIES: usize = 0x0001_0000;
const MAXIMUM_METHOD_PROJECTIONS: usize = 0x000F_4240;

const METHOD_SEARCH_ANY_CLASS: u8 = 0;
const METHOD_SEARCH_EXACT_CLASS: u8 = 1;
const METHOD_SEARCH_DESCENDANTS: u8 = 2;

const METHOD_FIELDS_NAMES: u32 = 1;
const METHOD_FIELDS_LOCATIONS: u32 = 1 << 1;
const METHOD_FIELDS_PARAMETERS: u32 = 1 << 2;
const METHOD_FIELDS_RETURN_TYPES: u32 = 1 << 3;
const METHOD_FIELDS_TEMPLATES: u32 = 1 << 4;
const METHOD_FIELDS_ATTRIBUTES: u32 = 1 << 5;
const METHOD_FIELDS_THROWN_TYPES: u32 = 1 << 6;
const METHOD_FIELDS_ASSERTIONS: u32 = 1 << 7;
const METHOD_FIELDS_GLOBALS: u32 = 1 << 8;
const METHOD_FIELDS_DOCBLOCK: u32 = 1 << 9;
const METHOD_FIELDS_FLAGS: u32 = 1 << 10;
const METHOD_FIELDS_AVAILABLE_VERSIONS: u32 = 1 << 11;
const METHOD_FIELDS_METHOD_DETAILS: u32 = 1 << 12;
const METHOD_FIELDS_WHERE_CONSTRAINTS: u32 = 1 << 13;
const METHOD_FIELDS_ALL: u32 = (1 << 14) - 1;

const EXISTS_CLASS: u8 = 1;
const EXISTS_INTERFACE: u8 = 2;
const EXISTS_TRAIT: u8 = 3;
const EXISTS_ENUM: u8 = 4;
const EXISTS_CLASS_LIKE: u8 = 5;
pub(super) const EXISTS_NAMESPACE: u8 = 6;
const EXISTS_FUNCTION: u8 = 7;
const EXISTS_CONSTANT: u8 = 8;
const EXISTS_CLASS_OR_TRAIT: u8 = 9;
const EXISTS_CLASS_OR_INTERFACE: u8 = 10;

const EXISTS_METHOD: u8 = 1;
const EXISTS_PROPERTY: u8 = 2;
const EXISTS_CLASS_CONSTANT: u8 = 3;
const EXISTS_ENUM_CASE: u8 = 4;
const EXISTS_MAGIC_PROPERTY: u8 = 5;

pub(super) const DIRECT_DESCENDANTS: u8 = 1;
pub(super) const ALL_DESCENDANTS: u8 = 2;
const ALL_ANCESTORS: u8 = 3;

pub(super) fn handle_query(
    reader: &mut ValueReader<'_>,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
    writer: &mut ValueWriter,
) -> Result<(), ExternalAnalyzerError> {
    let generation = reader.read_u64("codebase generation")?;
    if generation != session.generation() {
        return Err(protocol(format!(
            "metadata query targets generation {generation}, but the active generation is {}",
            session.generation()
        )));
    }

    writer.write_u64(generation);
    let operation = reader.read_u8("codebase query operation")?;
    writer.write_u8(operation);
    match operation {
        GET_CLASS_LIKES => query_class_likes(reader, writer, codebase, session),
        GET_FUNCTIONS | GET_CONSTANTS => {
            answer_names(reader, writer, |name| symbol(operation, name, codebase, session))
        }
        LIST_CLASS_LIKES => list_class_likes(reader, writer, codebase),
        LIST_FUNCTIONS => list_functions(reader, writer, codebase),
        LIST_CONSTANTS => list_constants(reader, writer, codebase),
        CHECK_EXISTENCE => check_existence(reader, writer, codebase),
        CHECK_MEMBER_EXISTENCE => check_member_existence(reader, writer, codebase),
        GET_CLASS_LIKE_RELATIONS => get_class_like_relations(reader, writer, codebase),
        operation if MEMBER_QUERIES.contains(&operation) => {
            let mut types = TypeObjects::default();
            answer_members(reader, writer, |class, name| member(operation, class, name, codebase, session, &mut types))
        }
        GET_FUNCTION_LIKES => query_function_likes(reader, writer, codebase, session),
        FIND_METHODS => find_methods(reader, writer, codebase, session),
        unknown => Err(protocol(format!("unknown codebase query operation {unknown}"))),
    }
}

/// The queries that ask for members, each by its class and its name.
pub(super) const MEMBER_QUERIES: [u8; 8] = [
    GET_METHODS,
    GET_PROPERTIES,
    GET_CLASS_CONSTANTS,
    GET_ENUM_CASES,
    GET_DECLARING_METHODS,
    GET_DECLARING_PROPERTIES,
    GET_MAGIC_PROPERTIES,
    GET_DECLARING_MAGIC_PROPERTIES,
];

/// What a worker receives for one member a query of [`MEMBER_QUERIES`] asks for, by its class and its name, or None
/// where the codebase has nothing, each type it holds written once in `types`.
pub(super) fn member(
    operation: u8,
    class: &[u8],
    name: &[u8],
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
    types: &mut TypeObjects,
) -> Result<Option<Value>, ExternalAnalyzerError> {
    let (class_word, name_word) = (word(class), word(name));
    let method = |metadata: &FunctionLikeMetadata| {
        function_like(method_identifier(codebase, class, name, metadata), metadata, codebase, session)
    };
    match operation {
        GET_METHODS => codebase.get_method(class_word, name_word).map(method).transpose(),
        GET_DECLARING_METHODS => codebase.get_declaring_method(class_word, name_word).map(method).transpose(),
        GET_PROPERTIES => codebase
            .get_property(class_word, name_word)
            .map(|metadata| property(metadata, codebase, session, Some(types)))
            .transpose(),
        GET_DECLARING_PROPERTIES => codebase
            .get_declaring_property(class_word, name_word)
            .map(|metadata| property(metadata, codebase, session, Some(types)))
            .transpose(),
        GET_MAGIC_PROPERTIES => codebase
            .get_magic_property(class_word, name_word)
            .map(|metadata| property(metadata, codebase, session, Some(types)))
            .transpose(),
        GET_DECLARING_MAGIC_PROPERTIES => codebase
            .get_declaring_magic_property(class_word, name_word)
            .map(|metadata| property(metadata, codebase, session, Some(types)))
            .transpose(),
        GET_CLASS_CONSTANTS => codebase
            .get_class_constant(class_word, name_word)
            .map(|metadata| class_constant(metadata, codebase, session))
            .transpose(),
        GET_ENUM_CASES => codebase
            .get_enum_case(class_word, name_word)
            .map(|metadata| enum_case(metadata, codebase, session))
            .transpose(),
        _ => unreachable!(),
    }
}

fn find_methods(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<(), ExternalAnalyzerError> {
    write_found_methods(reader.read_bytes("method search")?, writer, codebase, session)
}

/// A method search as a worker writes it, one string of its fields: the classes it searches, the name it matches, whether it skips inherited and
/// trait-provided methods, the attributes a method carries one of, and the metadata fields it projects.
struct MethodSearch {
    class_filter: ClassFilter,
    pattern: Word,
    prefix: bool,
    declared_only: bool,
    attributes: Vec<Word>,
    fields: u32,
}

/// The classes a method search searches, by their names as the worker wrote them, which the codebase keys, spec section
/// 24.
#[derive(Clone, Copy)]
enum ClassFilter {
    /// Every class.
    Any,
    /// The class of this name.
    Exact(Word),
    /// The classes below the class of this name, without it.
    Descendants(Word),
}

/// The method search a worker wrote as `search`, interned, as a codebase read names it.
///
/// # Errors
///
/// Returns a protocol error when `search` is not one whole method search.
pub(super) fn method_search(search: &[u8]) -> Result<Word, ExternalAnalyzerError> {
    read_whole_method_search(search)?;

    Ok(word(search))
}

/// Writes what the method search a worker wrote as `search` finds in `codebase`, as the worker reads it: the fields it
/// projects, then each method it finds with them.
///
/// # Errors
///
/// Returns a protocol error when `search` is not one whole method search, or when the search finds more methods than
/// one answer holds.
pub(super) fn write_found_methods(
    search: &[u8],
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<(), ExternalAnalyzerError> {
    write_methods(&read_whole_method_search(search)?, writer, codebase, session)
}

fn read_whole_method_search(search: &[u8]) -> Result<MethodSearch, ExternalAnalyzerError> {
    let mut reader = PayloadReader::new(search);
    let search = read_method_search(&mut reader)?;
    reader.finish()?;

    Ok(search)
}

fn read_method_search(reader: &mut PayloadReader<'_>) -> Result<MethodSearch, ExternalAnalyzerError> {
    let class_filter = match reader.read_u8("method search class filter")? {
        METHOD_SEARCH_ANY_CLASS => ClassFilter::Any,
        filter @ (METHOD_SEARCH_EXACT_CLASS | METHOD_SEARCH_DESCENDANTS) => {
            let class = reader.read_bytes("method search class")?;
            if class.is_empty() {
                return Err(protocol("method search class cannot be empty"));
            }

            let class = word(class);
            if filter == METHOD_SEARCH_EXACT_CLASS {
                ClassFilter::Exact(class)
            } else {
                ClassFilter::Descendants(class)
            }
        }
        unknown => return Err(protocol(format!("unknown method search class filter {unknown}"))),
    };

    let pattern = reader.read_bytes("method search name pattern")?;
    if pattern.is_empty() {
        return Err(protocol("method search name pattern cannot be empty"));
    }
    let prefix = pattern.ends_with(b"*");
    let pattern = if prefix { &pattern[..pattern.len() - 1] } else { pattern };
    if pattern.contains(&b'*') {
        return Err(protocol("method search wildcards are only allowed at the end"));
    }
    // As written: each class keys the pattern as it keys its methods, and the codebase keys each attribute.
    let pattern = word(pattern);
    let declared_only = reader.read_bool("method search declared-only filter")?;

    let attribute_count = reader.read_count("method search attribute filters", MAXIMUM_QUERIES)?;
    let mut attributes = Vec::with_capacity(attribute_count);
    for _ in 0..attribute_count {
        let attribute = reader.read_bytes("method search attribute")?;
        if attribute.is_empty() {
            return Err(protocol("method search attribute cannot be empty"));
        }
        attributes.push(word(attribute));
    }

    let fields = reader.read_u32("method projection fields")?;
    if fields & !METHOD_FIELDS_ALL != 0 {
        return Err(protocol(format!("method projection contains unknown fields {fields:#x}")));
    }

    Ok(MethodSearch { class_filter, pattern, prefix, declared_only, attributes, fields })
}

/// Writes the fields `search` projects, then the list of each method it finds in `codebase` with them, as the SDK's
/// `MethodMetadataProjection`, ordered by the class it appears in and its name.
fn write_methods<'codebase>(
    search: &MethodSearch,
    writer: &mut ValueWriter,
    codebase: &'codebase CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<(), ExternalAnalyzerError> {
    let started = tracing::enabled!(tracing::Level::TRACE).then(std::time::Instant::now);
    let MethodSearch { class_filter, pattern, prefix, declared_only, fields, .. } = *search;
    // The methods that carry one of the search's attributes, by the key each class lists its methods under, or None when
    // the search names no attribute.
    let carrying: Option<Vec<_>> = (!search.attributes.is_empty()).then(|| {
        search.attributes.iter().filter_map(|attribute| codebase.methods_with_attribute(*attribute)).collect()
    });
    writer.write_u32(fields);

    let mut scanned_classes = 0usize;
    let mut scanned_methods = 0usize;
    let mut matches = Vec::new();
    let mut collect = |class_like: &'codebase ClassLikeMetadata| {
        scanned_classes += 1;
        let pattern = class_like.method_key(pattern);
        for (method_name, declaring) in &class_like.declaring_method_ids {
            scanned_methods += 1;
            let matches_name =
                if prefix { method_name.as_bytes().starts_with(pattern.as_bytes()) } else { *method_name == pattern };
            if !matches_name
                || (declared_only && declaring.get_class_name() != class_like.name)
                || carrying.as_ref().is_some_and(|carrying| !carrying.iter().any(|methods| methods.contains(declaring)))
            {
                continue;
            }

            let Some(metadata) = codebase.get_method_by_id(declaring) else {
                continue;
            };

            matches.push((class_like.name, *method_name, (class_like, metadata)));
        }
    };

    match class_filter {
        ClassFilter::Exact(class) => {
            if let Some(class_like) = codebase.get_class_like(class) {
                collect(class_like);
            }
        }
        ClassFilter::Descendants(class) => {
            let class = codebase.class_key(class);
            let descendants = codebase.all_class_like_descendants.get(&class).into_iter().flatten();
            for class_like in descendants.filter_map(|descendant| codebase.class_likes.get(descendant)) {
                if class_like.name != class && codebase.is_instance_of(class_like.name, class) {
                    collect(class_like);
                }
            }
        }
        // A method that carries an attribute is a method of the class that declares it and of each of its descendants.
        ClassFilter::Any => match &carrying {
            Some(carrying) => {
                let mut classes: Vec<Word> = carrying
                    .iter()
                    .flat_map(|methods| methods.iter())
                    .flat_map(|method| {
                        let class = method.get_class_name();
                        std::iter::once(class)
                            .chain(codebase.all_class_like_descendants.get(&class).into_iter().flatten().copied())
                    })
                    .collect();
                classes.sort_unstable_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
                classes.dedup();
                for class_like in classes.iter().filter_map(|class| codebase.class_likes.get(class)) {
                    collect(class_like);
                }
            }
            None => {
                for class_like in codebase.class_likes.values() {
                    collect(class_like);
                }
            }
        },
    }

    if matches.len() > MAXIMUM_METHOD_PROJECTIONS {
        return Err(protocol(format!(
            "method search returned {} results, exceeding the limit of {MAXIMUM_METHOD_PROJECTIONS}",
            matches.len()
        )));
    }
    matches.sort_unstable_by(|(left_class, left_method, _), (right_class, right_method, _)| {
        left_class
            .as_bytes()
            .cmp(right_class.as_bytes())
            .then_with(|| left_method.as_bytes().cmp(right_method.as_bytes()))
    });

    let methods = matches
        .iter()
        .map(|(_, method_name, (class_like, metadata))| {
            method_projection(class_like, *method_name, metadata, fields, codebase, session)
        })
        .collect::<Result<Vec<_>, _>>()?;
    writer.write_value(Value::List(methods));

    if let Some(started) = started {
        tracing::trace!(
            fields,
            declared_only,
            attribute_filters = search.attributes.len(),
            scanned_classes,
            scanned_methods,
            matched_methods = matches.len(),
            elapsed_us = started.elapsed().as_micros(),
            "completed projected method metadata query"
        );
    }

    Ok(())
}

/// The SDK's `MethodMetadataProjection` of `metadata`, the method `class_like` shows as `method_name`, with the fields
/// `fields` selects and every other field null.
fn method_projection(
    class_like: &ClassLikeMetadata,
    method_name: Word,
    metadata: &FunctionLikeMetadata,
    fields: u32,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let selected = |field: u32| fields & field != 0;
    let dialect = session.dialect(metadata.span);
    let method = metadata.method_metadata.as_ref();
    let details = if selected(METHOD_FIELDS_METHOD_DETAILS) {
        Some(method.ok_or_else(|| protocol("method projection targets non-method metadata"))?)
    } else {
        None
    };
    let detail = |read: fn(&MethodMetadata) -> bool| details.map_or(Value::Null, |method| Value::Bool(read(method)));
    let (name, original_name) = if selected(METHOD_FIELDS_NAMES) {
        (string(metadata.name.as_bytes()), string(metadata.original_name.as_bytes()))
    } else {
        (Value::Null, Value::Null)
    };
    let (location, name_location) = if selected(METHOD_FIELDS_LOCATIONS) {
        (location(metadata.span, session), optional_location(metadata.name_span, session))
    } else {
        (Value::Null, Value::Null)
    };
    let (declared_return_type, return_type) = if selected(METHOD_FIELDS_RETURN_TYPES) {
        (
            optional_type_metadata(metadata.return_type_declaration_metadata.as_ref(), codebase, session)?,
            optional_type_metadata(metadata.return_type_metadata.as_ref(), codebase, session)?,
        )
    } else {
        (Value::Null, Value::Null)
    };
    let (assertions, if_true_assertions, if_false_assertions, assertions_inferred) =
        if selected(METHOD_FIELDS_ASSERTIONS) {
            (
                self::assertions(&metadata.assertions, codebase, dialect)?,
                self::assertions(&metadata.if_true_assertions, codebase, dialect)?,
                self::assertions(&metadata.if_false_assertions, codebase, dialect)?,
                Value::Bool(metadata.assertions_inferred),
            )
        } else {
            (Value::Null, Value::Null, Value::Null, Value::Null)
        };

    Ok(object(
        sdk_class!("Analyzer\\Metadata\\MethodMetadataProjection"),
        vec![
            (
                "method",
                object(
                    sdk_class!("Analyzer\\Metadata\\MemberIdentifier"),
                    vec![
                        ("class", string(class_like.original_name.as_bytes())),
                        // The name the class answers to, so a trait's method under an alias is the alias.
                        (
                            "member",
                            string(declared_method_name(codebase, class_like, method_name, metadata).as_bytes()),
                        ),
                    ],
                ),
            ),
            (
                "identifier",
                function_like_object(
                    method_identifier(codebase, class_like.name.as_bytes(), method_name.as_bytes(), metadata),
                    codebase,
                )?,
            ),
            ("fields", Value::Int(i64::from(fields))),
            ("name", name),
            ("originalName", original_name),
            ("location", location),
            ("nameLocation", name_location),
            (
                "parameters",
                if selected(METHOD_FIELDS_PARAMETERS) {
                    parameters(&metadata.parameters, codebase, session)?
                } else {
                    Value::Null
                },
            ),
            ("declaredReturnType", declared_return_type),
            ("returnType", return_type),
            (
                "templates",
                if selected(METHOD_FIELDS_TEMPLATES) {
                    templates(&metadata.template_types, None, None, codebase, dialect)?
                } else {
                    Value::Null
                },
            ),
            (
                "attributes",
                if selected(METHOD_FIELDS_ATTRIBUTES) {
                    attributes(&metadata.attributes, codebase, session)?
                } else {
                    Value::Null
                },
            ),
            (
                "thrownTypes",
                if selected(METHOD_FIELDS_THROWN_TYPES) {
                    type_metadata_list(&metadata.thrown_types, codebase, session)?
                } else {
                    Value::Null
                },
            ),
            ("assertions", assertions),
            ("ifTrueAssertions", if_true_assertions),
            ("ifFalseAssertions", if_false_assertions),
            ("assertionsInferred", assertions_inferred),
            (
                "globalsAccessed",
                if selected(METHOD_FIELDS_GLOBALS) {
                    words(metadata.globals_accessed.iter().copied())
                } else {
                    Value::Null
                },
            ),
            (
                "hasDocblock",
                if selected(METHOD_FIELDS_DOCBLOCK) { Value::Bool(metadata.has_docblock) } else { Value::Null },
            ),
            ("flags", if selected(METHOD_FIELDS_FLAGS) { flags(metadata.flags) } else { Value::Null }),
            (
                "availableVersions",
                if selected(METHOD_FIELDS_AVAILABLE_VERSIONS) {
                    version_ranges(&metadata.version_constraint)
                } else {
                    Value::Null
                },
            ),
            ("visibility", details.map_or(Value::Null, |method| visibility(method.visibility))),
            ("final", detail(|method| method.is_final)),
            ("abstract", detail(|method| method.is_abstract)),
            ("static", detail(|method| method.is_static)),
            ("constructor", detail(|method| method.is_constructor)),
            (
                "whereConstraints",
                if selected(METHOD_FIELDS_WHERE_CONSTRAINTS) {
                    where_constraints(method, codebase, session)?
                } else {
                    Value::Null
                },
            ),
        ],
    ))
}

fn query_function_likes(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<(), ExternalAnalyzerError> {
    let count = reader.read_count("function-like metadata queries", MAXIMUM_QUERIES)?;
    let mut answers = Vec::with_capacity(count);
    for _ in 0..count {
        let identifier = decode_function_like_identifier(reader)?;
        answers.push(match codebase.get_function_like(&identifier) {
            Some(metadata) => function_like(
                canonical_function_like_identifier(codebase, identifier, metadata),
                metadata,
                codebase,
                session,
            )?,
            None => Value::Null,
        });
    }

    writer.write_value(Value::List(answers));
    Ok(())
}

fn get_class_like_relations(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
) -> Result<(), ExternalAnalyzerError> {
    let relation = reader.read_u8("class-like relation")?;
    if !(DIRECT_DESCENDANTS..=ALL_ANCESTORS).contains(&relation) {
        return Err(protocol(format!("unknown class-like relation {relation}")));
    }

    writer.write_u8(relation);
    query_names(reader, writer, |name, writer| {
        match relation {
            DIRECT_DESCENDANTS => write_words(writer, direct_descendants(codebase, word(name)))?,
            ALL_DESCENDANTS => write_words(writer, codebase.get_class_descendants(word(name)))?,
            ALL_ANCESTORS => write_words(writer, codebase.get_class_ancestors(word(name)))?,
            _ => unreachable!(),
        }

        Ok(())
    })
}

fn check_member_existence(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
) -> Result<(), ExternalAnalyzerError> {
    let predicate = reader.read_u8("member existence predicate")?;
    if !(EXISTS_METHOD..=EXISTS_MAGIC_PROPERTY).contains(&predicate) {
        return Err(protocol(format!("unknown member existence predicate {predicate}")));
    }

    writer.write_u8(predicate);
    query_members(reader, writer, |class, member, writer| {
        writer.write_bool(match predicate {
            EXISTS_METHOD => codebase.method_exists(word(class), word(member)),
            EXISTS_PROPERTY => codebase.property_exists(word(class), word(member)),
            EXISTS_CLASS_CONSTANT => codebase.class_constant_exists(word(class), word(member)),
            EXISTS_ENUM_CASE => codebase.get_enum_case(word(class), word(member)).is_some(),
            EXISTS_MAGIC_PROPERTY => codebase.magic_property_exists(word(class), word(member)),
            _ => unreachable!(),
        });

        Ok(())
    })
}

fn check_existence(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
) -> Result<(), ExternalAnalyzerError> {
    let predicate = reader.read_u8("existence predicate")?;
    if !(EXISTS_CLASS..=EXISTS_CLASS_OR_INTERFACE).contains(&predicate) {
        return Err(protocol(format!("unknown existence predicate {predicate}")));
    }

    writer.write_u8(predicate);
    query_names(reader, writer, |name, writer| {
        writer.write_bool(match predicate {
            EXISTS_CLASS => codebase.class_exists(word(name)),
            EXISTS_INTERFACE => codebase.interface_exists(word(name)),
            EXISTS_TRAIT => codebase.trait_exists(word(name)),
            EXISTS_ENUM => codebase.enum_exists(word(name)),
            EXISTS_CLASS_LIKE => codebase.class_like_exists(word(name)),
            EXISTS_NAMESPACE => codebase.namespace_exists(word(name)),
            EXISTS_FUNCTION => codebase.function_exists(word(name)),
            EXISTS_CONSTANT => codebase.constant_exists(word(name)),
            EXISTS_CLASS_OR_TRAIT => codebase.class_or_trait_exists(word(name)),
            EXISTS_CLASS_OR_INTERFACE => codebase.class_or_interface_exists(word(name)),
            _ => unreachable!(),
        });

        Ok(())
    })
}

fn list_class_likes(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
) -> Result<(), ExternalAnalyzerError> {
    let filter = reader.read_u8("class-like kind filter")?;
    if filter > ENUM {
        return Err(protocol(format!("unknown class-like kind filter {filter}")));
    }

    writer.write_u8(filter);
    write_words(writer, class_like_names(codebase, filter))
}

fn list_functions(
    _reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
) -> Result<(), ExternalAnalyzerError> {
    write_words(writer, function_names(codebase))
}

fn list_constants(
    _reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
) -> Result<(), ExternalAnalyzerError> {
    write_words(writer, constant_names(codebase))
}

/// The names of every class-like `filter` selects, as a class-like listing answers.
pub(super) fn class_like_names(codebase: &CodebaseMetadata, filter: u8) -> impl Iterator<Item = Word> + '_ {
    codebase
        .class_like_rows()
        .values()
        .filter(move |row| class_like_matches(row.kind, filter))
        .map(|row| row.original_name)
}

/// The names of every function, as a function listing answers.
pub(super) fn function_names(codebase: &CodebaseMetadata) -> impl Iterator<Item = Word> + '_ {
    codebase
        .function_likes
        .iter()
        .filter(|((scope, _), metadata)| scope.is_empty() && metadata.kind == FunctionLikeKind::Function)
        .map(|(_, metadata)| metadata.original_name)
}

/// The names of every constant, as a constant listing answers.
pub(super) fn constant_names(codebase: &CodebaseMetadata) -> impl Iterator<Item = Word> + '_ {
    codebase.constants.values().map(|metadata| metadata.name)
}

/// The class-likes that extend, implement, or use `name` directly.
pub(super) fn direct_descendants(codebase: &CodebaseMetadata, name: Word) -> impl Iterator<Item = Word> + '_ {
    codebase
        .get_class_like(name)
        .and_then(|metadata| codebase.direct_classlike_descendants.get(&metadata.name))
        .into_iter()
        .flatten()
        .copied()
}

fn query_class_likes(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<(), ExternalAnalyzerError> {
    let filter = reader.read_u8("class-like kind filter")?;
    if filter > ENUM {
        return Err(protocol(format!("unknown class-like kind filter {filter}")));
    }

    writer.write_u8(filter);
    answer_names(reader, writer, |name| class_like_named(filter, name, codebase, session))
}

fn class_like_named(
    filter: u8,
    name: &[u8],
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Option<Value>, ExternalAnalyzerError> {
    let metadata = match filter {
        ANY_CLASS_LIKE => codebase.get_class_like(word(name)),
        CLASS => codebase.get_class(word(name)),
        INTERFACE => codebase.get_interface(word(name)),
        TRAIT => codebase.get_trait(word(name)),
        ENUM => codebase.get_enum(word(name)),
        _ => unreachable!(),
    };

    metadata.map(|metadata| class_like(metadata, codebase, session)).transpose()
}

/// What a worker receives for one name a `GET_CLASS_LIKES` of any kind, `GET_FUNCTIONS` or `GET_CONSTANTS` query asks
/// for, or None where the codebase has nothing of that name.
pub(super) fn symbol(
    operation: u8,
    name: &[u8],
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Option<Value>, ExternalAnalyzerError> {
    match operation {
        GET_CLASS_LIKES => class_like_named(ANY_CLASS_LIKE, name, codebase, session),
        GET_FUNCTIONS => codebase
            .get_function(word(name))
            .map(|metadata| {
                function_like(FunctionLikeIdentifier::Function(metadata.original_name), metadata, codebase, session)
            })
            .transpose(),
        GET_CONSTANTS => {
            codebase.get_constant(word(name)).map(|metadata| constant(metadata, codebase, session)).transpose()
        }
        _ => unreachable!(),
    }
}

fn query_names<F>(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    mut query: F,
) -> Result<(), ExternalAnalyzerError>
where
    F: FnMut(&[u8], &mut ValueWriter) -> Result<(), ExternalAnalyzerError>,
{
    let count = reader.read_count("metadata query names", MAXIMUM_QUERIES)?;
    writer.write_u32(count as u32);
    for _ in 0..count {
        query(reader.read_bytes("metadata query name")?, writer)?;
    }

    Ok(())
}

fn query_members<F>(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    mut query: F,
) -> Result<(), ExternalAnalyzerError>
where
    F: FnMut(&[u8], &[u8], &mut ValueWriter) -> Result<(), ExternalAnalyzerError>,
{
    let count = reader.read_count("metadata query members", MAXIMUM_QUERIES)?;
    writer.write_u32(count as u32);
    for _ in 0..count {
        let class = reader.read_bytes("metadata query class")?;
        let member = reader.read_bytes("metadata query member")?;
        query(class, member, writer)?;
    }

    Ok(())
}

/// Writes the list of what `find` finds for each name the query asks for, as the SDK's object, or null where the
/// codebase has nothing.
fn answer_names<F>(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    mut find: F,
) -> Result<(), ExternalAnalyzerError>
where
    F: FnMut(&[u8]) -> Result<Option<Value>, ExternalAnalyzerError>,
{
    let count = reader.read_count("metadata query names", MAXIMUM_QUERIES)?;
    let mut answers = Vec::with_capacity(count);
    for _ in 0..count {
        answers.push(find(reader.read_bytes("metadata query name")?)?.unwrap_or(Value::Null));
    }

    writer.write_value(Value::List(answers));
    Ok(())
}

/// Writes the list of what `find` finds for each member, a class and its member, the query asks for, as the SDK's
/// object, or null where the codebase has nothing.
fn answer_members<F>(
    reader: &mut ValueReader<'_>,
    writer: &mut ValueWriter,
    mut find: F,
) -> Result<(), ExternalAnalyzerError>
where
    F: FnMut(&[u8], &[u8]) -> Result<Option<Value>, ExternalAnalyzerError>,
{
    let count = reader.read_count("metadata query members", MAXIMUM_QUERIES)?;
    let mut answers = Vec::with_capacity(count);
    for _ in 0..count {
        let class = reader.read_bytes("metadata query class")?;
        let member = reader.read_bytes("metadata query member")?;
        answers.push(find(class, member)?.unwrap_or(Value::Null));
    }

    writer.write_value(Value::List(answers));
    Ok(())
}

/// The SDK's `ClassLikeMetadata` of `metadata`.
pub(super) fn class_like(
    metadata: &ClassLikeMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let dialect = session.dialect(metadata.span);
    let kind = match metadata.kind {
        SymbolKind::Class => "Class_",
        SymbolKind::Enum => "Enum",
        SymbolKind::Trait => "Trait",
        SymbolKind::Interface => "Interface",
    };

    Ok(object(
        sdk_class!("Analyzer\\Metadata\\ClassLikeMetadata"),
        vec![
            ("name", string(metadata.name.as_bytes())),
            ("originalName", string(metadata.original_name.as_bytes())),
            ("kind", case(sdk_class!("Analyzer\\Metadata\\ClassLikeKind"), kind)),
            ("location", location(metadata.span, session)),
            ("nameLocation", optional_location(metadata.name_span, session)),
            ("flags", flags(metadata.flags)),
            ("directParentClass", metadata.direct_parent_class.map_or(Value::Null, |name| string(name.as_bytes()))),
            ("directParentInterfaces", words(metadata.direct_parent_interfaces.iter().copied())),
            ("parentInterfaces", words(metadata.all_parent_interfaces.iter().copied())),
            ("parentClasses", words(metadata.all_parent_classes.iter().copied())),
            ("requiredExtends", words(metadata.require_extends.iter().copied())),
            ("requiredImplements", words(metadata.require_implements.iter().copied())),
            ("usedTraits", words(metadata.used_traits.iter().copied())),
            ("unresolvedHierarchyDependencies", words(metadata.incomplete_hierarchy_dependencies())),
            ("methods", words(metadata.methods.iter().copied())),
            ("pseudoMethods", words(metadata.pseudo_methods.iter().copied())),
            ("staticPseudoMethods", words(metadata.static_pseudo_methods.iter().copied())),
            ("properties", words(metadata.properties.keys().copied())),
            ("magicProperties", words(metadata.magic_properties.keys().copied())),
            ("constants", words(metadata.constants.keys().copied())),
            ("enumCases", words(metadata.enum_cases.keys().copied())),
            ("children", metadata.child_class_likes.as_ref().map_or(Value::Null, |names| words(names.iter().copied()))),
            (
                "permittedInheritors",
                metadata.permitted_inheritors.as_ref().map_or(Value::Null, |names| words(names.iter().copied())),
            ),
            (
                "templates",
                templates(
                    &metadata.template_types,
                    Some(&metadata.template_variance),
                    Some(&metadata.template_readonly),
                    codebase,
                    dialect,
                )?,
            ),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("typeAliases", type_aliases(&metadata.type_aliases, codebase, session)?),
            ("mixins", mixins(&metadata.mixins, codebase, dialect)?),
            ("enumType", optional_atomic(metadata.enum_type.as_ref(), codebase, dialect)?),
            ("sealedMethods", metadata.has_sealed_methods.map_or(Value::Null, Value::Bool)),
            ("sealedProperties", metadata.has_sealed_properties.map_or(Value::Null, Value::Bool)),
            ("availableVersions", version_ranges(&metadata.version_constraint)),
        ],
    ))
}

/// Writes the declarations of `file`'s scan, `metadata`, with each PHP# member read its attributes hold resolved against
/// `scan`, the merged scan of every file: the list of its class-likes in the order they appear, then for each of them
/// the list of the properties it declares, then the list of its function-likes in the order they appear. Without
/// `scan`, returns whether it met a member read, which it wrote as unsupported, so the declarations must be written
/// again once the merged scan exists.
pub(super) fn write_declarations(
    writer: &mut ValueWriter,
    metadata: &CodebaseMetadata,
    scan: Option<&Arc<CodebaseMetadata>>,
    file: &Arc<File>,
) -> Result<bool, ExternalAnalyzerError> {
    let session = ExternalAnalysisSession::for_scan(file, scan);
    let mut declared = metadata.class_likes.values().collect::<Vec<_>>();
    declared.sort_unstable_by_key(|declaration| declaration.span.start.offset);
    let mut class_likes = Vec::with_capacity(declared.len());
    let mut properties = Vec::with_capacity(declared.len());
    for declaration in declared {
        class_likes.push(class_like(declaration, metadata, &session)?);
        let mut declared_properties = declaration.properties.values().collect::<Vec<_>>();
        declared_properties.sort_unstable_by(|left, right| left.name.0.as_bytes().cmp(right.name.0.as_bytes()));
        properties.push(Value::List(
            declared_properties
                .into_iter()
                .map(|declared_property| property(declared_property, metadata, &session, None))
                .collect::<Result<_, _>>()?,
        ));
    }

    let mut function_likes = metadata.function_likes.iter().collect::<Vec<_>>();
    function_likes.sort_unstable_by_key(|(_, function_like)| function_like.span.start.offset);
    let function_likes = function_likes
        .into_iter()
        .map(|((scope, _), declaration)| {
            let identifier = match declaration.kind {
                FunctionLikeKind::Function => FunctionLikeIdentifier::Function(declaration.original_name),
                FunctionLikeKind::Method => FunctionLikeIdentifier::Method(
                    metadata.class_likes.get(scope).map_or(*scope, |class_like| class_like.original_name),
                    declaration.original_name,
                ),
                FunctionLikeKind::Closure | FunctionLikeKind::ArrowFunction => {
                    FunctionLikeIdentifier::Closure(declaration.name)
                }
            };
            function_like(identifier, declaration, metadata, &session)
        })
        .collect::<Result<_, _>>()?;

    writer.write_value(Value::List(class_likes));
    for declared_properties in properties {
        writer.write_value(declared_properties);
    }
    writer.write_value(Value::List(function_likes));
    Ok(session.left_member_reads())
}

/// The SDK's `FunctionLikeMetadata` of `metadata`, which `identifier` names.
fn function_like(
    identifier: FunctionLikeIdentifier,
    metadata: &FunctionLikeMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let dialect = session.dialect(metadata.span);
    let method = metadata.method_metadata.as_ref();
    let kind = match metadata.kind {
        FunctionLikeKind::Function => "Function_",
        FunctionLikeKind::Method => "Method",
        FunctionLikeKind::Closure => "Closure",
        FunctionLikeKind::ArrowFunction => "ArrowFunction",
    };

    Ok(object(
        sdk_class!("Analyzer\\Metadata\\FunctionLikeMetadata"),
        vec![
            ("identifier", function_like_object(identifier, codebase)?),
            ("kind", case(sdk_class!("Analyzer\\Metadata\\FunctionLikeKind"), kind)),
            ("name", string(metadata.name.as_bytes())),
            ("originalName", string(metadata.original_name.as_bytes())),
            ("location", location(metadata.span, session)),
            ("nameLocation", optional_location(metadata.name_span, session)),
            ("parameters", parameters(&metadata.parameters, codebase, session)?),
            (
                "declaredReturnType",
                optional_type_metadata(metadata.return_type_declaration_metadata.as_ref(), codebase, session)?,
            ),
            ("returnType", optional_type_metadata(metadata.return_type_metadata.as_ref(), codebase, session)?),
            ("templates", templates(&metadata.template_types, None, None, codebase, dialect)?),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("thrownTypes", type_metadata_list(&metadata.thrown_types, codebase, session)?),
            ("assertions", assertions(&metadata.assertions, codebase, dialect)?),
            ("ifTrueAssertions", assertions(&metadata.if_true_assertions, codebase, dialect)?),
            ("ifFalseAssertions", assertions(&metadata.if_false_assertions, codebase, dialect)?),
            ("assertionsInferred", Value::Bool(metadata.assertions_inferred)),
            ("globalsAccessed", words(metadata.globals_accessed.iter().copied())),
            ("hasDocblock", Value::Bool(metadata.has_docblock)),
            ("flags", flags(metadata.flags)),
            ("availableVersions", version_ranges(&metadata.version_constraint)),
            ("visibility", method.map_or(Value::Null, |method| visibility(method.visibility))),
            ("final", Value::Bool(method.is_some_and(|method| method.is_final))),
            ("abstract", Value::Bool(method.is_some_and(|method| method.is_abstract))),
            ("static", Value::Bool(method.is_some_and(|method| method.is_static))),
            ("constructor", Value::Bool(method.is_some_and(|method| method.is_constructor))),
            ("whereConstraints", where_constraints(method, codebase, session)?),
            ("isGenerated", Value::Bool(metadata.flags.contains(MetadataFlags::GENERATED))),
        ],
    ))
}

/// The `where` constraints of `method`, by their template's name in byte order, none for a function.
fn where_constraints(
    method: Option<&MethodMetadata>,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let mut constraints = method.map(|method| method.where_constraints.iter().collect::<Vec<_>>()).unwrap_or_default();
    constraints.sort_unstable_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
    constraints
        .into_iter()
        .map(|(name, constraint)| Ok((name.as_bytes().to_vec(), type_metadata(constraint, codebase, session)?)))
        .collect::<Result<_, _>>()
        .map(Value::Map)
}

fn canonical_function_like_identifier(
    codebase: &CodebaseMetadata,
    identifier: FunctionLikeIdentifier,
    metadata: &FunctionLikeMetadata,
) -> FunctionLikeIdentifier {
    match identifier {
        FunctionLikeIdentifier::Function(_) => FunctionLikeIdentifier::Function(metadata.original_name),
        FunctionLikeIdentifier::Method(class, method) => {
            method_identifier(codebase, class.as_bytes(), method.as_bytes(), metadata)
        }
        FunctionLikeIdentifier::Closure(_) => FunctionLikeIdentifier::Closure(metadata.name),
    }
}

fn method_identifier(
    codebase: &CodebaseMetadata,
    class: &[u8],
    method: &[u8],
    metadata: &FunctionLikeMetadata,
) -> FunctionLikeIdentifier {
    let declaring = codebase.get_declaring_method_identifier(&MethodIdentifier::new(word(class), word(method)));
    let class = codebase
        .get_class_like(declaring.get_class_name())
        .map_or(declaring.get_class_name(), |metadata| metadata.original_name);

    FunctionLikeIdentifier::Method(class, metadata.original_name)
}

/// Each variable's assertions, as the SDK's assertions, in the order `assertions` holds the variables.
fn assertions(
    assertions: &BTreeMap<Word, Vec<Assertion>>,
    codebase: &CodebaseMetadata,
    dialect: Dialect,
) -> Result<Value, ExternalAnalyzerError> {
    assertions
        .iter()
        .map(|(variable, values)| {
            let values = values
                .iter()
                .map(|value| assertion(value, codebase, dialect))
                .collect::<Result<_, ExternalAnalyzerError>>()?;
            Ok((variable.as_bytes().to_vec(), Value::List(values)))
        })
        .collect::<Result<_, _>>()
        .map(Value::Map)
}

/// The SDK's assertion of `assertion`, its type as the code of `dialect` sees it.
fn assertion(
    assertion: &Assertion,
    codebase: &CodebaseMetadata,
    dialect: Dialect,
) -> Result<Value, ExternalAnalyzerError> {
    let simple = |kind| {
        object(
            sdk_class!("Analyzer\\Assertion\\SimpleAssertion"),
            vec![("kind", case(sdk_class!("Analyzer\\Assertion\\SimpleAssertionKind"), kind))],
        )
    };
    let typed = |kind, union: &TUnion| -> Result<Value, ExternalAnalyzerError> {
        Ok(object(
            sdk_class!("Analyzer\\Assertion\\TypeAssertion"),
            vec![
                ("kind", case(sdk_class!("Analyzer\\Assertion\\TypeAssertionKind"), kind)),
                ("type", complete_type_object(union, codebase, dialect)?),
            ],
        ))
    };
    let atomic = |kind, atomic: &TAtomic| typed(kind, &TUnion::from_atomic(atomic.clone()));
    let keyed = |kind, key: &ArrayKey| {
        object(
            sdk_class!("Analyzer\\Assertion\\ArrayKeyAssertion"),
            vec![
                ("kind", case(sdk_class!("Analyzer\\Assertion\\ArrayKeyAssertionKind"), kind)),
                ("key", array_key(key)),
            ],
        )
    };
    let countable = |kind, negatable: bool| {
        object(
            sdk_class!("Analyzer\\Assertion\\CountabilityAssertion"),
            vec![
                ("kind", case(sdk_class!("Analyzer\\Assertion\\CountabilityAssertionKind"), kind)),
                ("negatable", Value::Bool(negatable)),
            ],
        )
    };
    let integer = |kind, value: i64| {
        object(
            sdk_class!("Analyzer\\Assertion\\IntegerAssertion"),
            vec![
                ("kind", case(sdk_class!("Analyzer\\Assertion\\IntegerAssertionKind"), kind)),
                ("value", Value::Int(value)),
            ],
        )
    };
    let count = |kind, count: usize| integer(kind, (count as u64).cast_signed());
    let variable = |kind, variable: &Word| {
        object(
            sdk_class!("Analyzer\\Assertion\\VariableAssertion"),
            vec![
                ("kind", case(sdk_class!("Analyzer\\Assertion\\VariableAssertionKind"), kind)),
                ("variable", string(variable.as_bytes())),
            ],
        )
    };

    Ok(match assertion {
        Assertion::Any => simple("Any"),
        Assertion::IsType(asserted) => atomic("IsType", asserted)?,
        Assertion::IsNotType(asserted) => atomic("IsNotType", asserted)?,
        Assertion::Falsy => simple("Falsy"),
        Assertion::Truthy => simple("Truthy"),
        Assertion::IsIdentical(asserted) => atomic("IsIdentical", asserted)?,
        Assertion::IsNotIdentical(asserted) => atomic("IsNotIdentical", asserted)?,
        Assertion::IsEqual(asserted) => atomic("IsEqual", asserted)?,
        Assertion::IsNotEqual(asserted) => atomic("IsNotEqual", asserted)?,
        Assertion::IsEqualIsset => simple("IsEqualIsset"),
        Assertion::IsIsset => simple("IsIsset"),
        Assertion::IsNotIsset => simple("IsNotIsset"),
        Assertion::HasStringArrayAccess => simple("HasStringArrayAccess"),
        Assertion::HasIntOrStringArrayAccess => simple("HasIntOrStringArrayAccess"),
        Assertion::ArrayKeyExists => simple("ArrayKeyExists"),
        Assertion::ArrayKeyDoesNotExist => simple("ArrayKeyDoesNotExist"),
        Assertion::InArray(union) => typed("InArray", union)?,
        Assertion::NotInArray(union) => typed("NotInArray", union)?,
        Assertion::HasArrayKey(key) => keyed("HasKey", key),
        Assertion::DoesNotHaveArrayKey(key) => keyed("DoesNotHaveKey", key),
        Assertion::HasNonnullEntryForKey(key) => keyed("HasNonnullEntryForKey", key),
        Assertion::DoesNotHaveNonnullEntryForKey(key) => keyed("DoesNotHaveNonnullEntryForKey", key),
        Assertion::Empty => simple("Empty"),
        Assertion::NonEmpty => simple("NonEmpty"),
        Assertion::NonEmptyCountable(negatable) => countable("NonEmpty", *negatable),
        Assertion::EmptyCountable => simple("EmptyCountable"),
        Assertion::HasExactCount(value) => count("HasExactCount", *value),
        Assertion::HasAtLeastCount(value) => count("HasAtLeastCount", *value),
        Assertion::DoesNotHaveExactCount(value) => count("DoesNotHaveExactCount", *value),
        Assertion::DoesNotHasAtLeastCount(value) => count("DoesNotHaveAtLeastCount", *value),
        Assertion::IsLessThan(value) => integer("IsLessThan", *value),
        Assertion::IsLessThanOrEqual(value) => integer("IsLessThanOrEqual", *value),
        Assertion::IsGreaterThan(value) => integer("IsGreaterThan", *value),
        Assertion::IsGreaterThanOrEqual(value) => integer("IsGreaterThanOrEqual", *value),
        Assertion::IsLessThanFromBound(value) => integer("IsLessThanFromBound", *value),
        Assertion::IsLessThanOrEqualFromBound(value) => integer("IsLessThanOrEqualFromBound", *value),
        Assertion::IsGreaterThanFromBound(value) => integer("IsGreaterThanFromBound", *value),
        Assertion::IsGreaterThanOrEqualFromBound(value) => integer("IsGreaterThanOrEqualFromBound", *value),
        Assertion::IsLessThanVariable(name) => variable("IsLessThan", name),
        Assertion::IsLessThanOrEqualVariable(name) => variable("IsLessThanOrEqual", name),
        Assertion::IsGreaterThanVariable(name) => variable("IsGreaterThan", name),
        Assertion::IsGreaterThanOrEqualVariable(name) => variable("IsGreaterThanOrEqual", name),
        Assertion::Countable => simple("Countable"),
        Assertion::NotCountable(negatable) => countable("NotCountable", *negatable),
        Assertion::StringLengthLessThan(value) => integer("StringLengthLessThan", *value),
        Assertion::StringLengthGreaterThanOrEqual(value) => integer("StringLengthGreaterThanOrEqual", *value),
    })
}

fn array_key(key: &ArrayKey) -> Value {
    let (kind, value, constant) = match key {
        ArrayKey::Integer(value) => ("Integer", Value::Int(*value), Value::Null),
        ArrayKey::String(value) => ("String", string(value.as_bytes()), Value::Null),
        ArrayKey::ClassLikeConstant { class_like_name, constant_name } => {
            ("ClassLikeConstant", string(class_like_name.as_bytes()), string(constant_name.as_bytes()))
        }
    };

    object(
        sdk_class!("Analyzer\\Type\\ArrayKey"),
        vec![
            ("kind", case(sdk_class!("Analyzer\\Type\\ArrayKeyKind"), kind)),
            ("value", value),
            ("constant", constant),
        ],
    )
}

fn parameters(
    parameters: &[FunctionLikeParameterMetadata],
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    parameters.iter().map(|metadata| parameter(metadata, codebase, session)).collect::<Result<_, _>>().map(Value::List)
}

fn parameter(
    metadata: &FunctionLikeParameterMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    Ok(object(
        sdk_class!("Analyzer\\Metadata\\ParameterMetadata"),
        vec![
            ("name", string(metadata.name.0.as_bytes())),
            ("location", location(metadata.span, session)),
            ("nameLocation", location(metadata.name_span, session)),
            ("declaredType", optional_type_metadata(metadata.type_declaration_metadata.as_ref(), codebase, session)?),
            ("type", optional_type_metadata(metadata.type_metadata.as_ref(), codebase, session)?),
            ("outType", optional_type_metadata(metadata.out_type.as_deref(), codebase, session)?),
            ("closureThisType", optional_type_metadata(metadata.closure_this_type.as_deref(), codebase, session)?),
            ("defaultType", optional_type_metadata(metadata.default_type.as_ref(), codebase, session)?),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("flags", flags(metadata.flags)),
        ],
    ))
}

/// The SDK's `PropertyMetadata` of `metadata`, each of its types the shared one `types` holds, when it is given, so an
/// answer holds each distinct type once.
pub(super) fn property(
    metadata: &PropertyMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
    mut types: Option<&mut TypeObjects>,
) -> Result<Value, ExternalAnalyzerError> {
    let mut property_type = |metadata: Option<&TypeMetadata>| -> Result<Value, ExternalAnalyzerError> {
        metadata
            .map(|metadata| {
                let dialect = session.dialect(metadata.span);
                let type_object = match types.as_deref_mut() {
                    Some(types) => types.object(&metadata.type_union, codebase, dialect)?,
                    None => complete_type_object(&metadata.type_union, codebase, dialect)?,
                };

                Ok(type_metadata_of(metadata, type_object, session))
            })
            .transpose()
            .map(|built| built.unwrap_or(Value::Null))
    };

    Ok(object(
        sdk_class!("Analyzer\\Metadata\\PropertyMetadata"),
        vec![
            ("name", string(metadata.name.0.as_bytes())),
            ("location", optional_location(metadata.span, session)),
            ("nameLocation", optional_location(metadata.name_span, session)),
            ("readVisibility", visibility(metadata.read_visibility)),
            ("writeVisibility", visibility(metadata.write_visibility)),
            ("declaredType", property_type(metadata.type_declaration_metadata.as_ref())?),
            ("type", property_type(metadata.type_metadata.as_ref())?),
            ("writeType", property_type(metadata.write_type_metadata.as_ref())?),
            ("defaultType", property_type(metadata.default_type_metadata.as_ref())?),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("flags", flags(metadata.flags)),
            ("hooks", property_hooks(&metadata.hooks, codebase, session)?),
            ("availableVersions", version_ranges(&metadata.version_constraint)),
            ("isGenerated", Value::Bool(metadata.flags.contains(MetadataFlags::GENERATED))),
        ],
    ))
}

/// Each hook of a property, as the SDK's `PropertyHookMetadata`, by its name in byte order.
fn property_hooks(
    hooks: &mago_word::WordMap<PropertyHookMetadata>,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let mut hooks: Vec<_> = hooks.values().collect();
    hooks.sort_unstable_by(|left, right| left.name.as_bytes().cmp(right.name.as_bytes()));
    hooks
        .into_iter()
        .map(|hook| {
            let built = object(
                sdk_class!("Analyzer\\Metadata\\PropertyHookMetadata"),
                vec![
                    ("name", string(hook.name.as_bytes())),
                    ("location", location(hook.span, session)),
                    ("flags", flags(hook.flags)),
                    (
                        "parameter",
                        hook.parameter
                            .as_ref()
                            .map(|metadata| parameter(metadata, codebase, session))
                            .transpose()?
                            .unwrap_or(Value::Null),
                    ),
                    ("returnsByReference", Value::Bool(hook.returns_by_ref)),
                    ("abstract", Value::Bool(hook.is_abstract)),
                    ("attributes", attributes(&hook.attributes, codebase, session)?),
                    ("returnType", optional_type_metadata(hook.return_type_metadata.as_ref(), codebase, session)?),
                    ("hasDocblock", Value::Bool(hook.has_docblock)),
                ],
            );
            Ok((hook.name.as_bytes().to_vec(), built))
        })
        .collect::<Result<_, _>>()
        .map(Value::Map)
}

fn class_constant(
    metadata: &ClassLikeConstantMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    Ok(object(
        sdk_class!("Analyzer\\Metadata\\ClassConstantMetadata"),
        vec![
            ("name", string(metadata.name.as_bytes())),
            ("location", location(metadata.span, session)),
            ("visibility", visibility(metadata.visibility)),
            ("declaredType", optional_type_metadata(metadata.type_declaration.as_ref(), codebase, session)?),
            ("type", optional_type_metadata(metadata.type_metadata.as_ref(), codebase, session)?),
            (
                "inferredType",
                optional_atomic(metadata.inferred_type.as_ref(), codebase, session.dialect(metadata.span))?,
            ),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("flags", flags(metadata.flags)),
            ("availableVersions", version_ranges(&metadata.version_constraint)),
        ],
    ))
}

fn enum_case(
    metadata: &EnumCaseMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    Ok(object(
        sdk_class!("Analyzer\\Metadata\\EnumCaseMetadata"),
        vec![
            ("name", string(metadata.name.as_bytes())),
            ("location", location(metadata.span, session)),
            ("nameLocation", location(metadata.name_span, session)),
            ("valueType", optional_atomic(metadata.value_type.as_ref(), codebase, session.dialect(metadata.span))?),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("flags", flags(metadata.flags)),
            ("availableVersions", version_ranges(&metadata.version_constraint)),
        ],
    ))
}

fn constant(
    metadata: &ConstantMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    Ok(object(
        sdk_class!("Analyzer\\Metadata\\ConstantMetadata"),
        vec![
            ("name", string(metadata.name.as_bytes())),
            ("location", location(metadata.span, session)),
            ("type", optional_type_metadata(metadata.type_metadata.as_ref(), codebase, session)?),
            (
                "inferredType",
                metadata
                    .inferred_type
                    .as_ref()
                    .map(|union| complete_type_object(union, codebase, session.dialect(metadata.span)))
                    .transpose()?
                    .unwrap_or(Value::Null),
            ),
            ("attributes", attributes(&metadata.attributes, codebase, session)?),
            ("flags", flags(metadata.flags)),
            ("availableVersions", version_ranges(&metadata.version_constraint)),
        ],
    ))
}

/// The SDK's `SourceLocation` of `span`, its file named as `session` names it.
fn location(span: Span, session: &ExternalAnalysisSession) -> Value {
    object(
        sdk_class!("SourceLocation"),
        vec![("file", session.source_name(span.file_id).map_or(Value::Null, string)), ("span", span_object(span))],
    )
}

fn optional_location(span: Option<Span>, session: &ExternalAnalysisSession) -> Value {
    span.map_or(Value::Null, |span| location(span, session))
}

/// The SDK's `TypeMetadata` of `metadata`, its type as the code of the file it is written in sees it.
fn type_metadata(
    metadata: &TypeMetadata,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let type_object = complete_type_object(&metadata.type_union, codebase, session.dialect(metadata.span))?;

    Ok(type_metadata_of(metadata, type_object, session))
}

/// The SDK's `TypeMetadata` of `metadata`, whose type is `type_object`.
fn type_metadata_of(metadata: &TypeMetadata, type_object: Value, session: &ExternalAnalysisSession) -> Value {
    object(
        sdk_class!("Analyzer\\Metadata\\TypeMetadata"),
        vec![
            ("location", location(metadata.span, session)),
            ("type", type_object),
            ("fromDocblock", Value::Bool(metadata.from_docblock)),
            ("inferred", Value::Bool(metadata.inferred)),
        ],
    )
}

/// The SDK's `Type` of each distinct type one answer holds, compared by the snapshot it encodes to, each a shared node,
/// so the answer builds it once and the engine writes it once.
#[derive(Default)]
pub(super) struct TypeObjects {
    by_hash: HashMap<u64, Vec<(Vec<Value>, Value)>>,
}

impl TypeObjects {
    /// The SDK's `Type` of `union` as the code of `dialect` sees it: the shared node of the first type of this answer
    /// that encodes to the same snapshot.
    fn object(
        &mut self,
        union: &TUnion,
        codebase: &CodebaseMetadata,
        dialect: Dialect,
    ) -> Result<Value, ExternalAnalyzerError> {
        let snapshot = complete_type_snapshot(union, codebase, dialect)?;
        let mut hasher = DefaultHasher::new();
        hash_values(&mut hasher, &snapshot);
        let seen = self.by_hash.entry(hasher.finish()).or_default();
        if let Some((_, object)) = seen.iter().find(|(encoded, _)| *encoded == snapshot) {
            return Ok(object.clone());
        }

        let object = Value::Shared(Arc::new(snapshot_type_object(snapshot.clone())?));
        seen.push((snapshot, object.clone()));

        Ok(object)
    }
}

fn optional_type_metadata(
    metadata: Option<&TypeMetadata>,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    metadata
        .map(|metadata| type_metadata(metadata, codebase, session))
        .transpose()
        .map(|built| built.unwrap_or(Value::Null))
}

fn type_metadata_list(
    metadata: &[TypeMetadata],
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    metadata
        .iter()
        .map(|metadata| type_metadata(metadata, codebase, session))
        .collect::<Result<_, _>>()
        .map(Value::List)
}

trait MixinType {
    fn type_union(&self) -> &TUnion;
}

impl MixinType for TUnion {
    #[inline]
    fn type_union(&self) -> &TUnion {
        self
    }
}

impl MixinType for TypeMetadata {
    #[inline]
    fn type_union(&self) -> &TUnion {
        &self.type_union
    }
}

fn mixins<T>(mixins: &[T], codebase: &CodebaseMetadata, dialect: Dialect) -> Result<Value, ExternalAnalyzerError>
where
    T: MixinType,
{
    mixins
        .iter()
        .map(|mixin| complete_type_object(mixin.type_union(), codebase, dialect))
        .collect::<Result<_, _>>()
        .map(Value::List)
}

fn optional_atomic(
    atomic: Option<&TAtomic>,
    codebase: &CodebaseMetadata,
    dialect: Dialect,
) -> Result<Value, ExternalAnalyzerError> {
    atomic
        .map(|atomic| complete_type_object(&TUnion::from_atomic(atomic.clone()), codebase, dialect))
        .transpose()
        .map(|built| built.unwrap_or(Value::Null))
}

fn attributes(
    attributes: &[AttributeMetadata],
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    attributes
        .iter()
        .map(|attribute| {
            let arguments = attribute
                .arguments
                .iter()
                .map(|argument| {
                    // A member read that is no class member's, as a namespace's constant or a case object, has no type in
                    // a scan, as its PHP twin, a constant or a call, has none.
                    let value_type = match &argument.value {
                        Some(ConstantExpression::MemberRead(class, member, span))
                            if session.member_reads(codebase).is_some_and(|members| {
                                !matches!(
                                    members.member_read(*class, *member, *span, false),
                                    ConstantExpression::ClassConstant(..)
                                )
                            }) =>
                        {
                            None
                        }
                        _ => argument.value_type.as_ref(),
                    };

                    Ok(object(
                        sdk_class!("Analyzer\\Metadata\\AttributeArgumentMetadata"),
                        vec![
                            ("name", argument.name.map_or(Value::Null, |name| string(name.as_bytes()))),
                            ("location", location(argument.span, session)),
                            ("nameLocation", optional_location(argument.name_span, session)),
                            ("valueLocation", optional_location(argument.value_span, session)),
                            (
                                "valueType",
                                value_type
                                    .map(|union| complete_type_object(union, codebase, session.dialect(argument.span)))
                                    .transpose()?
                                    .unwrap_or(Value::Null),
                            ),
                            (
                                "value",
                                argument
                                    .value
                                    .as_ref()
                                    .map(|value| constant_expression(value, false, codebase, session))
                                    .transpose()?
                                    .unwrap_or(Value::Null),
                            ),
                        ],
                    ))
                })
                .collect::<Result<_, ExternalAnalyzerError>>()?;

            Ok(object(
                sdk_class!("Analyzer\\Metadata\\AttributeMetadata"),
                vec![
                    ("name", string(attribute.name.as_bytes())),
                    ("location", location(attribute.span, session)),
                    ("arguments", Value::List(arguments)),
                ],
            ))
        })
        .collect::<Result<_, _>>()
        .map(Value::List)
}

/// The SDK's `ConstantExpression` of `expression`, a key of an array when `as_key`.
fn constant_expression(
    expression: &ConstantExpression,
    as_key: bool,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let built = |kind, value, constant, items, arguments, location| {
        object(
            sdk_class!("Analyzer\\Metadata\\ConstantExpression"),
            vec![
                ("kind", case(sdk_class!("Analyzer\\Metadata\\ConstantExpressionKind"), kind)),
                ("value", value),
                ("constant", constant),
                ("items", items),
                ("arguments", arguments),
                ("location", location),
            ],
        )
    };
    let named =
        |kind, value| built(kind, value, Value::Null, Value::List(Vec::new()), Value::List(Vec::new()), Value::Null);

    Ok(match expression {
        ConstantExpression::Null => named("Literal", Value::Null),
        ConstantExpression::Bool(value) => named("Literal", Value::Bool(*value)),
        ConstantExpression::Int(value) => named("Literal", Value::Int(*value)),
        ConstantExpression::Float(value) => named("Literal", Value::Float(value.into_inner())),
        ConstantExpression::String(value) => named("Literal", string(value.as_bytes())),
        ConstantExpression::Array(entries) => {
            let items = entries
                .iter()
                .map(|(key, value)| {
                    let key = key
                        .as_ref()
                        .map(|key| constant_expression(key, true, codebase, session))
                        .transpose()?
                        .unwrap_or(Value::Null);
                    Ok(Value::List(vec![key, constant_expression(value, false, codebase, session)?]))
                })
                .collect::<Result<_, ExternalAnalyzerError>>()?;
            built("Array_", Value::Null, Value::Null, Value::List(items), Value::List(Vec::new()), Value::Null)
        }
        ConstantExpression::ClassName(class) => named("ClassName", string(class.as_bytes())),
        ConstantExpression::ClassConstant(class, constant) => built(
            "ClassConstant",
            string(class.as_bytes()),
            string(constant.as_bytes()),
            Value::List(Vec::new()),
            Value::List(Vec::new()),
            Value::Null,
        ),
        ConstantExpression::Constant(constant) => named("Constant", string(constant.as_bytes())),
        ConstantExpression::New(class, arguments) => {
            let arguments = arguments
                .iter()
                .map(|(name, argument)| {
                    Ok(Value::List(vec![
                        name.map_or(Value::Null, |name| string(name.as_bytes())),
                        constant_expression(argument, false, codebase, session)?,
                    ]))
                })
                .collect::<Result<_, ExternalAnalyzerError>>()?;
            built(
                "New_",
                string(class.as_bytes()),
                Value::Null,
                Value::List(Vec::new()),
                Value::List(arguments),
                Value::Null,
            )
        }
        ConstantExpression::MemberRead(class, member, span) => {
            let read = session.member_reads(codebase).map_or(ConstantExpression::Unsupported(*span), |members| {
                members.member_read(*class, *member, *span, as_key)
            });
            constant_expression(&read, as_key, codebase, session)?
        }
        ConstantExpression::Unsupported(span) => built(
            "Unsupported",
            Value::Null,
            Value::Null,
            Value::List(Vec::new()),
            Value::List(Vec::new()),
            location(*span, session),
        ),
    })
}

/// Each template of `templates`, as the SDK's `TemplateMetadata`, with its variance from `variances` and whether it is
/// in `readonly`, by its place.
fn templates(
    templates: &TemplateTypes,
    variances: Option<&[Variance]>,
    readonly: Option<&mago_word::WordSet>,
    codebase: &CodebaseMetadata,
    dialect: Dialect,
) -> Result<Value, ExternalAnalyzerError> {
    templates
        .iter()
        .enumerate()
        .map(|(index, (name, template))| {
            let variance = match variances.and_then(|values| values.get(index)).copied().unwrap_or(Variance::Invariant)
            {
                Variance::Invariant => "Invariant",
                Variance::Covariant => "Covariant",
                Variance::Contravariant => "Contravariant",
                Variance::Bivariant => "Bivariant",
            };

            Ok(object(
                sdk_class!("Analyzer\\Metadata\\TemplateMetadata"),
                vec![
                    ("name", string(name.as_bytes())),
                    ("definingEntity", generic_parent_object(template.defining_entity)?),
                    ("constraint", complete_type_object(&template.constraint, codebase, dialect)?),
                    (
                        "default",
                        template
                            .default
                            .as_ref()
                            .map(|union| complete_type_object(union, codebase, dialect))
                            .transpose()?
                            .unwrap_or(Value::Null),
                    ),
                    ("variance", case(sdk_class!("Analyzer\\Type\\Variance"), variance)),
                    ("readonly", Value::Bool(readonly.is_some_and(|names| names.contains(name)))),
                ],
            ))
        })
        .collect::<Result<_, _>>()
        .map(Value::List)
}

/// Each type alias, as the SDK's `TypeMetadata`, by its name in byte order.
fn type_aliases(
    aliases: &mago_word::WordMap<TypeMetadata>,
    codebase: &CodebaseMetadata,
    session: &ExternalAnalysisSession,
) -> Result<Value, ExternalAnalyzerError> {
    let mut aliases: Vec<_> = aliases.iter().collect();
    aliases.sort_unstable_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
    aliases
        .into_iter()
        .map(|(name, metadata)| Ok((name.as_bytes().to_vec(), type_metadata(metadata, codebase, session)?)))
        .collect::<Result<_, _>>()
        .map(Value::Map)
}

/// `words`, in byte order.
fn words(words: impl IntoIterator<Item = Word>) -> Value {
    let mut words: Vec<_> = words.into_iter().collect();
    words.sort_unstable_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    Value::List(words.into_iter().map(|word| string(word.as_bytes())).collect())
}

fn write_words(writer: &mut ValueWriter, words: impl IntoIterator<Item = Word>) -> Result<(), ExternalAnalyzerError> {
    let mut words: Vec<_> = words.into_iter().collect();
    words.sort_unstable_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    writer.write_u32(words.len() as u32);
    for word in words {
        writer.write_bytes(word.as_bytes())?;
    }

    Ok(())
}

/// The SDK's `VersionRange`s of `constraint`.
fn version_ranges(constraint: &VersionConstraint) -> Value {
    let version = |id: Option<u32>| {
        id.map_or(Value::Null, |id| object(sdk_class!("PHPVersion"), vec![("id", Value::Int(i64::from(id)))]))
    };

    Value::List(
        constraint
            .ranges
            .iter()
            .map(|range| {
                object(
                    sdk_class!("Analyzer\\Metadata\\VersionRange"),
                    vec![
                        ("minimum", version(range.min.map(|minimum| minimum.to_version_id()))),
                        ("maximum", version(range.max.map(|maximum| maximum.to_version_id()))),
                    ],
                )
            })
            .collect(),
    )
}

fn flags(flags: MetadataFlags) -> Value {
    object(sdk_class!("Analyzer\\Metadata\\MetadataFlags"), vec![("bits", Value::Int(flags.bits().cast_signed()))])
}

fn visibility(visibility: Visibility) -> Value {
    case(
        sdk_class!("Analyzer\\Type\\Visibility"),
        match visibility {
            Visibility::Public => "Public",
            Visibility::Protected => "Protected",
            Visibility::Private => "Private",
        },
    )
}

fn string(bytes: &[u8]) -> Value {
    Value::String(bytes.to_vec())
}

fn class_like_matches(kind: SymbolKind, filter: u8) -> bool {
    match filter {
        ANY_CLASS_LIKE => true,
        CLASS => kind == SymbolKind::Class,
        INTERFACE => kind == SymbolKind::Interface,
        TRAIT => kind == SymbolKind::Trait,
        ENUM => kind == SymbolKind::Enum,
        _ => false,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use mago_codex::ttype::atomic::array::TArray;
    use mago_codex::ttype::atomic::array::keyed::TKeyedArray;
    use mago_codex::ttype::get_int;
    use mago_codex::ttype::get_string;

    use super::*;
    use mago_extension::PayloadWriter;
    use mago_extension::Value;

    use crate::external::protocol;
    use crate::external::protocol::NestedRequestKind;
    use crate::external::protocol::testing::SHELF;
    use crate::external::protocol::testing::SINK;
    use crate::external::protocol::testing::analyzed;
    use crate::external::protocol::testing::names;

    /// A codebase query sends each declaration's types as the code of the file it is declared in sees them: a `Map`
    /// and a `Set` a PHP# file declares go as the `Sharp\Map` and `Sharp\Set` objects they run as, and plain PHP's
    /// keyed arrays as arrays. Each row is a query, a name its answer holds, and whether the answer names
    /// `Sharp\Map` and `Sharp\Set`.
    #[test]
    fn a_declaration_goes_as_the_code_of_its_file_sees_it() {
        analyzed(&[SHELF, SINK], |analysis| {
            let session = ExternalAnalysisSession::from_files(analysis.files.iter().cloned());
            let request = |operation: u8| {
                let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
                writer.write_u64(session.generation());
                writer.write_u8(operation);
                writer
            };
            let member = |operation: u8, class: &[u8], member: &[u8]| {
                let mut writer = request(operation);
                writer.write_u32(1);
                writer.write_bytes(class).expect("the class should fit in a frame");
                writer.write_bytes(member).expect("the member should fit in a frame");
                writer.finish()
            };
            let named = |operation: u8, name: &[u8]| {
                let mut writer = request(operation);
                if operation == GET_CLASS_LIKES {
                    writer.write_u8(ANY_CLASS_LIKE);
                }
                writer.write_u32(1);
                writer.write_bytes(name).expect("the name should fit in a frame");
                writer.finish()
            };
            let found = |class: &[u8], pattern: &[u8]| {
                let mut search = PayloadWriter::new();
                search.write_u8(METHOD_SEARCH_EXACT_CLASS);
                search.write_bytes(class).expect("the class should fit in a frame");
                search.write_bytes(pattern).expect("the pattern should fit in a frame");
                search.write_bool(false);
                search.write_u32(0);
                search.write_u32(METHOD_FIELDS_ALL);
                let mut writer = request(FIND_METHODS);
                writer.write_bytes(&search.finish()).expect("the search should fit in a frame");
                writer.finish()
            };
            let rows: [(Vec<Value>, &[u8], bool, bool); 10] = [
                (member(GET_METHODS, b"App\\Shelf", b"counts"), b"counts", true, true),
                (member(GET_METHODS, b"Lib\\Sink", b"take"), b"take", false, false),
                (found(b"App\\Shelf", b"counts"), b"counts", true, true),
                (found(b"Lib\\Sink", b"take"), b"take", false, false),
                (member(GET_PROPERTIES, b"App\\Shelf", b"$stock"), b"$stock", true, false),
                (named(GET_CLASS_LIKES, b"Lib\\Sink"), b"Lib\\Sink", false, false),
                (named(GET_CLASS_LIKES, b"App\\Level"), b"App\\Level", false, false),
                (member(GET_ENUM_CASES, b"App\\Level", b"Low"), b"Low", false, false),
                (member(GET_CLASS_CONSTANTS, b"Lib\\Sink", b"LIMITS"), b"LIMITS", false, false),
                (named(GET_CONSTANTS, b"Lib\\LIMIT"), b"\\LIMIT", false, false),
            ];

            for (query, name, sends_map, sends_set) in rows {
                let (_, answer) = protocol::handle_nested_request(&query, analysis.codebase, &session, |_| None)
                    .expect("the codebase query should succeed");
                let label = String::from_utf8_lossy(name);

                assert!(names(&answer, name), "the answer holds `{label}`");
                assert_eq!(names(&answer, b"Sharp\\Map"), sends_map, "`{label}` names `Sharp\\Map`");
                assert_eq!(names(&answer, b"Sharp\\Set"), sends_set, "`{label}` names `Sharp\\Set`");
            }
        });
    }

    /// An assertion's type goes as the code of the file the assertion is written in sees it, as every other
    /// declared type does.
    #[test]
    fn an_assertion_sends_its_type_as_its_file_sees_it() {
        let codebase = CodebaseMetadata::new();
        let map = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(TKeyedArray::new_with_parameters(
            Arc::new(get_string()),
            Arc::new(get_int()),
        ))));
        let rows = [
            (Assertion::InArray(map.clone()), Dialect::Sharp, true),
            (Assertion::InArray(map.clone()), Dialect::Php, false),
            (Assertion::IsType(map.get_single().clone()), Dialect::Sharp, true),
            (Assertion::IsType(map.get_single().clone()), Dialect::Php, false),
        ];

        for (assertion, dialect, sends_map) in rows {
            let built = super::assertion(&assertion, &codebase, dialect).expect("the assertion should build");

            assert_eq!(names(&[built], b"Sharp\\Map"), sends_map, "{assertion:?} in {dialect:?}");
        }
    }

    /// A hook that reads a PHP# class while Mago analyzes gets each member read in its attributes resolved against the
    /// whole codebase, as the codebase scan sends it: `Pdf.DEFAULT_DPI` after `import Vendor.Pdf;` is the library's
    /// constant `\Vendor\Pdf\DEFAULT_DPI`, spec section 23.
    #[test]
    fn a_class_read_while_analyzing_sends_a_member_read_as_what_it_reads() {
        const CRATE: (&str, &str) = (
            "src/App/Crate.sharp",
            "namespace App;\n\nimport Vendor.Pdf;\n\n[Badge(Pdf.DEFAULT_DPI)]\npublic class Crate {}\n",
        );
        const BADGE: (&str, &str) = (
            "src/App/Badge.php",
            "<?php\n\nnamespace App;\n\n#[\\Attribute]\nfinal class Badge\n{\n    public function __construct(public int $dpi) {}\n}\n",
        );
        const PDF: (&str, &str) =
            ("src/Vendor/pdf.php", "<?php\n\nnamespace Vendor\\Pdf;\n\nconst DEFAULT_DPI = 300;\n");

        analyzed(&[CRATE, BADGE, PDF], |analysis| {
            let session = ExternalAnalysisSession::from_files(analysis.files.iter().cloned());
            let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
            writer.write_u64(session.generation());
            writer.write_u8(GET_CLASS_LIKES);
            writer.write_u8(ANY_CLASS_LIKE);
            writer.write_u32(1);
            writer.write_bytes(b"App\\Crate").expect("the name should fit in a frame");
            let (_, answer) = protocol::handle_nested_request(&writer.finish(), analysis.codebase, &session, |_| None)
                .expect("the codebase query should succeed");

            assert!(names(&answer, b"Vendor\\Pdf\\DEFAULT_DPI"), "the attribute sends the library's constant");
        });
    }

    fn session(generation: u64) -> ExternalAnalysisSession {
        ExternalAnalysisSession {
            generation,
            sources: mago_hash::HashMap::default(),
            reads: std::sync::Mutex::default(),
            member_reads: crate::external::MemberReads::Codebase,
            rule_times: mago_extension::RuleTimes::new(),
            names: crate::external::NameTables::default(),
        }
    }

    #[test]
    fn batched_existence_query_round_trips_in_request_order() {
        let session = session(17);
        let codebase = CodebaseMetadata::new();
        let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
        writer.write_u64(17);
        writer.write_u8(CHECK_EXISTENCE);
        writer.write_u8(EXISTS_CLASS_LIKE);
        writer.write_u32(2);
        writer.write_bytes(b"MissingA").expect("name should fit in a frame");
        writer.write_bytes(b"MissingB").expect("name should fit in a frame");

        let (kind, response) = protocol::handle_nested_request(&writer.finish(), &codebase, &session, |_| None)
            .expect("metadata query should succeed");
        assert_eq!(kind, NestedRequestKind::CodebaseQuery);

        let mut reader = protocol::message_reader(&response, CODEBASE_QUERY_RESPONSE)
            .expect("metadata response should have a valid header");
        assert_eq!(reader.read_u64("generation").expect("generation should decode"), 17);
        assert_eq!(reader.read_u8("operation").expect("operation should decode"), CHECK_EXISTENCE);
        assert_eq!(reader.read_u8("predicate").expect("predicate should decode"), EXISTS_CLASS_LIKE);
        assert_eq!(reader.read_u32("count").expect("count should decode"), 2);
        assert!(!reader.read_bool("first result").expect("first result should decode"));
        assert!(!reader.read_bool("second result").expect("second result should decode"));
        reader.finish().expect("metadata response should contain no trailing bytes");
    }

    #[test]
    fn stale_generation_is_rejected_before_query_dispatch() {
        let session = session(19);
        let codebase = CodebaseMetadata::new();
        let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
        writer.write_u64(18);

        let error = protocol::handle_nested_request(&writer.finish(), &codebase, &session, |_| None)
            .expect_err("stale metadata queries must fail");
        assert!(error.to_string().contains("active generation is 19"));
    }

    #[test]
    fn projected_method_query_returns_an_empty_ordered_result() {
        let session = session(23);
        let codebase = CodebaseMetadata::new();
        let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
        writer.write_u64(23);
        writer.write_u8(FIND_METHODS);
        let mut search = PayloadWriter::new();
        search.write_u8(METHOD_SEARCH_ANY_CLASS);
        search.write_bytes(b"set*").expect("pattern should fit in a frame");
        search.write_bool(false);
        search.write_u32(0);
        search.write_u32(METHOD_FIELDS_NAMES | METHOD_FIELDS_ATTRIBUTES);
        writer.write_bytes(&search.finish()).expect("the search should fit in a frame");

        let (kind, response) = protocol::handle_nested_request(&writer.finish(), &codebase, &session, |_| None)
            .expect("projected method query should succeed");
        assert_eq!(kind, NestedRequestKind::CodebaseQuery);

        let mut reader = protocol::message_reader(&response, CODEBASE_QUERY_RESPONSE)
            .expect("metadata response should have a valid header");
        assert_eq!(reader.read_u64("generation").expect("generation should decode"), 23);
        assert_eq!(reader.read_u8("operation").expect("operation should decode"), FIND_METHODS);
        assert_eq!(
            reader.read_u32("projection fields").expect("projection fields should decode"),
            METHOD_FIELDS_NAMES | METHOD_FIELDS_ATTRIBUTES
        );
        assert_eq!(
            reader.read_value("results").expect("the results should decode"),
            &Value::List(Vec::new()),
            "the search finds no method"
        );
        reader.finish().expect("metadata response should contain no trailing bytes");
    }

    #[test]
    fn projected_method_query_rejects_unknown_fields() {
        let session = session(29);
        let codebase = CodebaseMetadata::new();
        let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
        writer.write_u64(29);
        writer.write_u8(FIND_METHODS);
        let mut search = PayloadWriter::new();
        search.write_u8(METHOD_SEARCH_ANY_CLASS);
        search.write_bytes(b"*").expect("pattern should fit in a frame");
        search.write_bool(false);
        search.write_u32(0);
        search.write_u32(1 << 31);
        writer.write_bytes(&search.finish()).expect("the search should fit in a frame");

        let error = protocol::handle_nested_request(&writer.finish(), &codebase, &session, |_| None)
            .expect_err("unknown method projection fields must fail");
        assert!(error.to_string().contains("unknown fields"));
    }

    /// `Order` has an `#[Owner]` method, and `Invoice` has one without it.
    const OWNED: (&str, &str) = (
        "src/Models.php",
        "<?php\n\n#[Attribute]\nfinal class Owner {}\n\nfinal class Order\n{\n    #[Owner]\n    public function account(): int { return 1; }\n}\n\nfinal class Invoice\n{\n    public function account(): int { return 1; }\n}\n",
    );

    /// [`OWNED`] with a method `Invoice::total` that carries no attribute.
    const OWNED_AND_TOTALLED: (&str, &str) = (
        "src/Models.php",
        "<?php\n\n#[Attribute]\nfinal class Owner {}\n\nfinal class Order\n{\n    #[Owner]\n    public function account(): int { return 1; }\n}\n\nfinal class Invoice\n{\n    public function total(): int { return 2; }\n\n    public function account(): int { return 1; }\n}\n",
    );

    /// [`OWNED`] with `Invoice::account` an `#[Owner]` method too.
    const BOTH_OWNED: (&str, &str) = (
        "src/Models.php",
        "<?php\n\n#[Attribute]\nfinal class Owner {}\n\nfinal class Order\n{\n    #[Owner]\n    public function account(): int { return 1; }\n}\n\nfinal class Invoice\n{\n    #[Owner]\n    public function account(): int { return 1; }\n}\n",
    );

    /// The search for every method with an `#[Owner]` attribute, projecting their names, as a worker writes it.
    fn owner_search() -> Vec<u8> {
        let mut writer = PayloadWriter::new();
        writer.write_u8(METHOD_SEARCH_ANY_CLASS);
        writer.write_bytes(b"*").expect("the pattern should fit in a frame");
        writer.write_bool(false);
        writer.write_u32(1);
        writer.write_bytes(b"owner").expect("the attribute should fit in a frame");
        writer.write_u32(METHOD_FIELDS_NAMES);
        writer.finish()
    }

    /// The answer a worker's read of [`owner_search`] records, read against `files`.
    fn owner_listing_answer(files: (&'static str, &'static str)) -> u64 {
        let search = owner_search();
        let mut read = ValueWriter::new();
        read.write_u32(1);
        read.write_u8(FIND_METHODS);
        read.write_u8(0);
        read.write_bytes(&search).expect("the search should fit in a frame");
        let mut reads = crate::external::FileReads::decode(&mut ValueReader::new(&read.finish()))
            .expect("a whole method search is a read");
        assert_eq!(reads.listings.len(), 1, "the read is one listing: {reads:?}");

        analyzed(&[files], |analysis| {
            reads.answer(analysis.codebase, &ExternalAnalysisSession::from_files(analysis.files.iter().cloned()));
        });
        *reads.listings.values().next().expect("the read is one listing")
    }

    /// A method search is answered by what it finds, so an edit that leaves the methods it finds as they were leaves
    /// its answer as it was, and a method that joins them changes it.
    #[test]
    fn a_method_search_answers_alike_until_the_methods_it_finds_change() {
        let owned = owner_listing_answer(OWNED);

        assert_eq!(owner_listing_answer(OWNED_AND_TOTALLED), owned, "a method with no `#[Owner]` leaves it");
        assert_ne!(owner_listing_answer(BOTH_OWNED), owned, "a method that gains `#[Owner]` joins it");
    }

    /// The answer a worker's read of `name` by `operation` records, read against `files`.
    fn read_answer(operation: u8, name: &[u8], files: (&'static str, &'static str)) -> u64 {
        let mut read = ValueWriter::new();
        read.write_u32(1);
        read.write_u8(operation);
        read.write_u8(0);
        read.write_bytes(name).expect("the name should fit in a frame");
        let mut reads =
            crate::external::FileReads::decode(&mut ValueReader::new(&read.finish())).expect("a symbol is a read");

        analyzed(&[files], |analysis| {
            reads.answer(analysis.codebase, &ExternalAnalysisSession::from_files(analysis.files.iter().cloned()));
        });
        *reads.symbols.values().next().expect("the read is one symbol")
    }

    /// `Holder` takes an `Edited` in a method's signature, and `Child` extends `Base`, each above the class it names.
    const LINKED: (&str, &str) = (
        "src/Linked.php",
        "<?php\n\nfinal class Holder\n{\n    public function take(Edited $edited): void {}\n}\n\nfinal class Child extends Base {}\n\nclass Base\n{\n    public function run(): void {}\n}\n\nfinal class Edited {}\n",
    );

    /// [`LINKED`] after `Base::run` returns an `int`, and `Base` and `Edited` each gain a method.
    const LINKED_EDITED: (&str, &str) = (
        "src/Linked.php",
        "<?php\n\nfinal class Holder\n{\n    public function take(Edited $edited): void {}\n}\n\nfinal class Child extends Base {}\n\nclass Base\n{\n    public function run(): int\n    {\n        return 1;\n    }\n\n    public function stop(): void {}\n}\n\nfinal class Edited\n{\n    public function added(): void {}\n}\n",
    );

    /// A read is answered by what its query gives the worker: a method read by the method, so a changed signature
    /// answers it apart, and a class read by the class as written, so a class two signature links from a change, and a
    /// class whose parent gained a method, are answered alike.
    #[test]
    fn a_read_is_answered_apart_only_when_what_its_query_gives_changed() {
        let answers = |operation, name: &[u8]| {
            (read_answer(operation, name, LINKED), read_answer(operation, name, LINKED_EDITED))
        };

        let (method, method_edited) = answers(GET_METHODS, b"Base\0run");
        assert_ne!(method, method_edited, "a method whose signature changed");
        let (holder, holder_edited) = answers(GET_CLASS_LIKES, b"Holder");
        assert_eq!(holder, holder_edited, "a class two signature links from the change");
        let (child, child_edited) = answers(GET_CLASS_LIKES, b"Child");
        assert_eq!(child, child_edited, "a class whose parent gained a method");
    }

    /// `Child` extends `Base`, and `Other` stands apart, each with methods.
    const FAMILY: (&str, &str) = (
        "src/Family.php",
        "<?php\n\nclass Base\n{\n    public function run(): void {}\n}\n\nfinal class Child extends Base\n{\n    public function stop(): void {}\n}\n\nfinal class Other\n{\n    public function run(): void {}\n}\n",
    );

    /// A search of a class's descendants finds the methods each descendant shows, its inherited ones too, and none of
    /// the class's own or of a class outside it.
    #[test]
    fn a_search_of_the_descendants_of_a_class_finds_the_methods_below_it() {
        analyzed(&[FAMILY], |analysis| {
            let session = ExternalAnalysisSession::from_files(analysis.files.iter().cloned());
            let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
            writer.write_u64(session.generation());
            writer.write_u8(FIND_METHODS);
            let mut search = PayloadWriter::new();
            search.write_u8(METHOD_SEARCH_DESCENDANTS);
            search.write_bytes(b"Base").expect("the class should fit in a frame");
            search.write_bytes(b"*").expect("the pattern should fit in a frame");
            search.write_bool(false);
            search.write_u32(0);
            search.write_u32(METHOD_FIELDS_NAMES);
            writer.write_bytes(&search.finish()).expect("the search should fit in a frame");

            let (_, answer) = protocol::handle_nested_request(&writer.finish(), analysis.codebase, &session, |_| None)
                .expect("the search should succeed");
            let mut reader = protocol::message_reader(&answer, CODEBASE_QUERY_RESPONSE).expect("a response");
            reader.read_u64("generation").expect("the generation");
            reader.read_u8("operation").expect("the operation");
            reader.read_u32("projection fields").expect("the projected fields");

            let found = match reader.read_value("results").expect("the results") {
                Value::List(found) => found.len(),
                _ => 0,
            };
            assert_eq!(found, 2, "`Child::run` and `Child::stop`");
            assert!(names(&answer, b"Child"), "the methods appear in `Child`");
            assert!(!names(&answer, b"Other"), "`Other` is no descendant of `Base`");
        });
    }

    /// `Base::account` carries `#[Owner]`, `Child` inherits it, and `Override` declares its own `account` without it.
    const INHERITED_OWNER: (&str, &str) = (
        "src/Accounts.php",
        "<?php\n\n#[Attribute]\nfinal class Owner {}\n\nclass Base\n{\n    #[Owner]\n    public function account(): int { return 1; }\n}\n\nfinal class Child extends Base {}\n\nfinal class Override extends Base\n{\n    public function account(): int { return 2; }\n}\n",
    );

    /// A search by attribute finds the method that declares it and each class's inherited copy of it, and no override
    /// that declares the method again without the attribute.
    #[test]
    fn a_search_by_attribute_finds_the_methods_that_carry_it_inherited_ones_too_and_no_override_without_it() {
        analyzed(&[INHERITED_OWNER], |analysis| {
            let session = ExternalAnalysisSession::from_files(analysis.files.iter().cloned());
            let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
            writer.write_u64(session.generation());
            writer.write_u8(FIND_METHODS);
            writer.write_bytes(&owner_search()).expect("the search should fit in a frame");

            let (_, answer) = protocol::handle_nested_request(&writer.finish(), analysis.codebase, &session, |_| None)
                .expect("the search should succeed");
            let mut reader = protocol::message_reader(&answer, CODEBASE_QUERY_RESPONSE).expect("a response");
            reader.read_u64("generation").expect("the generation");
            reader.read_u8("operation").expect("the operation");
            reader.read_u32("projection fields").expect("the projected fields");
            let Value::List(found) = reader.read_value("results").expect("the results") else {
                panic!("the results are a list");
            };
            let found: Vec<(String, String)> = found
                .iter()
                .map(|projection| {
                    let member = |value: &Value, name: &str| match value {
                        Value::Object { properties, .. } => {
                            properties.iter().find(|(property, _)| property == name).map(|(_, value)| value.clone())
                        }
                        _ => None,
                    };
                    let method = member(projection, "method").expect("each projection names its method");
                    let text = |name| match member(&method, name) {
                        Some(Value::String(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
                        other => panic!("the method's {name} is a string: {other:?}"),
                    };
                    (text("class"), text("member"))
                })
                .collect();

            assert_eq!(
                found,
                [("Base".to_owned(), "account".to_owned()), ("Child".to_owned(), "account".to_owned())],
                "the declared and the inherited `#[Owner]` method, and not `Override::account`"
            );
        });
    }

    const COUNTERS: (&str, &str) = (
        "src/Counters.php",
        "<?php\n\nfinal class Counters\n{\n    public int $first = 0;\n    public int $second = 1;\n}\n",
    );

    /// A property answer holds each distinct type once, so two properties of one type give PHP the same type object.
    #[test]
    fn a_property_answer_holds_a_type_two_properties_share_once() {
        analyzed(&[COUNTERS], |analysis| {
            let session = ExternalAnalysisSession::from_files(analysis.files.iter().cloned());
            let mut writer = protocol::message_writer(CODEBASE_QUERY_REQUEST);
            writer.write_u64(session.generation());
            writer.write_u8(GET_PROPERTIES);
            writer.write_u32(2);
            for member in [b"$first".as_slice(), b"$second"] {
                writer.write_bytes(b"Counters").expect("the class should fit in a frame");
                writer.write_bytes(member).expect("the member should fit in a frame");
            }

            let (_, answer) = protocol::handle_nested_request(&writer.finish(), analysis.codebase, &session, |_| None)
                .expect("the property query should succeed");
            let mut reader = protocol::message_reader(&answer, CODEBASE_QUERY_RESPONSE).expect("a response");
            reader.read_u64("generation").expect("the generation");
            reader.read_u8("operation").expect("the operation");
            let Value::List(properties) = reader.read_value("properties").expect("the properties") else {
                panic!("the properties are a list");
            };
            let member = |value: &Value, name: &str| match value {
                Value::Object { properties, .. } => {
                    properties.iter().find(|(property, _)| property == name).map(|(_, value)| value.clone())
                }
                other => panic!("`{name}` is read from an object: {other:?}"),
            };
            let declared_types: Vec<Arc<Value>> = properties
                .iter()
                .map(|property| {
                    let declared = member(property, "declaredType").expect("each property declares its type");
                    match member(&declared, "type") {
                        Some(Value::Shared(type_object)) => type_object,
                        other => panic!("the declared type is a shared node: {other:?}"),
                    }
                })
                .collect();

            assert_eq!(declared_types.len(), 2);
            assert!(Arc::ptr_eq(&declared_types[0], &declared_types[1]), "both properties hold the one `int` it built");
        });
    }

    /// A read names the whole search it records, so one the protocol can't run is refused where it arrives.
    #[test]
    fn a_read_of_a_method_search_that_is_not_one_whole_search_is_refused() {
        for search in [Vec::new(), [owner_search(), vec![0]].concat()] {
            let mut read = ValueWriter::new();
            read.write_u32(1);
            read.write_u8(FIND_METHODS);
            read.write_u8(0);
            read.write_bytes(&search).expect("the search should fit in a frame");

            crate::external::FileReads::decode(&mut ValueReader::new(&read.finish()))
                .expect_err("a read must name one whole method search");
        }
    }
}

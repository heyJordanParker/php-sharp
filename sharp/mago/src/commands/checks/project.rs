//! The app a check reads: its classes and methods as numbers, and the functions that answer for each.
//!
//! The analysis holds the app's metadata once. A check names a class or a method by its handle, one number, so
//! nothing of the app is copied to it until it asks for a name or an offset.

use std::cell::RefCell;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::attribute::AttributeMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_database::DatabaseReader;

use super::library::BOOLEAN;
use super::library::INTEGER;
use super::library::NOTHING;
use super::library::STRING;
use super::library::Value;
use super::types::ANY_VALUE;
use super::types::Types;

/// What a handle names.
enum Item<'a> {
    Class { metadata: &'a ClassLikeMetadata, file: String },
    Method { metadata: &'a FunctionLikeMetadata, file: String },
}

impl Item<'_> {
    fn file(&self) -> &str {
        match self {
            Self::Class { file, .. } | Self::Method { file, .. } => file,
        }
    }

    fn start(&self) -> u32 {
        match self {
            Self::Class { metadata, .. } => metadata.span.start.offset,
            Self::Method { metadata, .. } => metadata.span.start.offset,
        }
    }

    fn end(&self) -> u32 {
        match self {
            Self::Class { metadata, .. } => metadata.span.end.offset,
            Self::Method { metadata, .. } => metadata.span.end.offset,
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Class { metadata, .. } => dotted(&metadata.original_name.as_str_lossy()),
            Self::Method { metadata, .. } => metadata.original_name.as_str_lossy().into_owned(),
        }
    }

    fn attributes(&self) -> &[AttributeMetadata] {
        match self {
            Self::Class { metadata, .. } => &metadata.attributes,
            Self::Method { metadata, .. } => &metadata.attributes,
        }
    }
}

/// A name with `.` between its namespaces, as PHP# writes it.
fn dotted(name: &str) -> String {
    name.replace('\\', ".")
}

/// The app's classes and their methods, named by numbers: the classes first, then each class's methods.
pub(super) struct Project<'a> {
    items: Vec<Item<'a>>,
    classes: usize,
    methods: Vec<Vec<i64>>,
    types: Types,
    report: RefCell<Vec<u8>>,
}

impl<'a> Project<'a> {
    /// The classes of `codebase` whose files are under one of `folders`.
    pub(super) fn of(codebase: &'a CodebaseMetadata, database: &impl DatabaseReader, folders: &[String]) -> Self {
        let file_of = |id| {
            let file = database.get(&id).ok()?;
            let name = String::from_utf8_lossy(&file.name).into_owned();

            folders.iter().any(|folder| name.starts_with(folder.as_str())).then_some(name)
        };
        let mut found: Vec<(&ClassLikeMetadata, String)> =
            codebase.class_likes.values().filter_map(|class| Some((&**class, file_of(class.span.file_id)?))).collect();
        found.sort_by(|(left, _), (right, _)| left.original_name.as_bytes().cmp(right.original_name.as_bytes()));
        let classes = found.len();
        let mut items: Vec<Item<'a>> = Vec::with_capacity(classes);
        let mut declared = Vec::with_capacity(classes);
        for (metadata, file) in found {
            declared.push((metadata, file.clone()));
            items.push(Item::Class { metadata, file });
        }
        let mut methods = Vec::with_capacity(classes);
        for (class, file) in declared {
            let mut own = Vec::new();
            let mut names: Vec<_> = class.methods.iter().collect();
            names.sort_by_key(|name| name.as_bytes());
            for name in names {
                if let Some(metadata) = codebase.get_method(class.name, *name) {
                    own.push(items.len() as i64);
                    items.push(Item::Method { metadata, file: file.clone() });
                }
            }
            methods.push(own);
        }

        Self { items, classes, methods, types: Types::default(), report: RefCell::new(Vec::new()) }
    }

    /// What the program reported, as it wrote it.
    pub(super) fn report(&self) -> Vec<u8> {
        self.report.borrow().clone()
    }

    fn item(&self, handle: i64) -> Option<&Item<'a>> {
        self.items.get(usize::try_from(handle).ok()?)
    }

    /// The full name of each class and method the project holds, which a check that names one depends on.
    pub(super) fn declarations(&self) -> Vec<u8> {
        let mut names = Vec::new();
        for item in &self.items {
            names.extend(item.name().bytes());
            names.push(0);
        }

        names
    }

    /// The metadata of the method `handle` names.
    fn method(&self, handle: i64) -> Option<&'a FunctionLikeMetadata> {
        match self.item(handle)? {
            Item::Method { metadata, .. } => Some(metadata),
            Item::Class { .. } => None,
        }
    }
}

/// What a function of the app's answers.
pub(super) enum Output {
    Nothing,
    Bool(bool),
    Int(i64),
    Text(String),
}

/// The functions a check's program calls, by the names `Sharp\Internal\Analysis` imports them under.
pub(super) const FUNCTIONS: &[(&str, fn(&Project<'_>, &Arguments<'_>) -> Output)] = &[
    ("sharp_analysis_classes", |project, _| Output::Int(project.classes as i64)),
    ("sharp_analysis_methods", |project, arguments| {
        Output::Int(
            usize::try_from(arguments.int(0))
                .ok()
                .and_then(|class| project.methods.get(class))
                .map_or(0, |own| own.len() as i64),
        )
    }),
    ("sharp_analysis_method", |project, arguments| {
        let own = usize::try_from(arguments.int(0)).ok().and_then(|class| project.methods.get(class));
        let at = usize::try_from(arguments.int(1)).ok();

        Output::Int(own.zip(at).and_then(|(own, at)| own.get(at)).copied().unwrap_or(-1))
    }),
    ("sharp_analysis_name", |project, arguments| {
        project.item(arguments.int(0)).map_or(Output::Nothing, |item| Output::Text(item.name()))
    }),
    ("sharp_analysis_file", |project, arguments| {
        project.item(arguments.int(0)).map_or(Output::Nothing, |item| Output::Text(item.file().to_owned()))
    }),
    ("sharp_analysis_start", |project, arguments| {
        Output::Int(project.item(arguments.int(0)).map_or(-1, |item| i64::from(item.start())))
    }),
    ("sharp_analysis_end", |project, arguments| {
        Output::Int(project.item(arguments.int(0)).map_or(-1, |item| i64::from(item.end())))
    }),
    ("sharp_analysis_has_attribute", |project, arguments| {
        let wanted = dotted(&arguments.text(1));

        Output::Bool(project.item(arguments.int(0)).is_some_and(|item| {
            item.attributes()
                .iter()
                .any(|attribute| dotted(&attribute.name.as_str_lossy()).eq_ignore_ascii_case(&wanted))
        }))
    }),
    ("sharp_analysis_return_type", |project, arguments| {
        Output::Int(
            project
                .method(arguments.int(0))
                .and_then(|metadata| metadata.return_type_metadata.as_ref())
                .map_or(-1, |returned| project.types.of(&returned.type_union)),
        )
    }),
    ("sharp_analysis_parameters", |project, arguments| {
        Output::Int(project.method(arguments.int(0)).map_or(0, |metadata| metadata.parameters.len() as i64))
    }),
    ("sharp_analysis_parameter_type", |project, arguments| {
        let declared = usize::try_from(arguments.int(1)).ok().and_then(|at| {
            project
                .method(arguments.int(0))?
                .parameters
                .get(at)?
                .type_metadata
                .as_ref()
                .map(|declared| &declared.type_union)
        });

        Output::Int(declared.map_or(-1, |union| project.types.of(union)))
    }),
    ("sharp_analysis_type_kind", |project, arguments| {
        Output::Int(project.types.node(arguments.int(0), |node| node.kind).unwrap_or(ANY_VALUE))
    }),
    ("sharp_analysis_type_text", |project, arguments| {
        project.types.node(arguments.int(0), |node| node.text.clone()).map_or(Output::Nothing, Output::Text)
    }),
    ("sharp_analysis_type_count", |project, arguments| {
        Output::Int(project.types.node(arguments.int(0), |node| node.children.len() as i64).unwrap_or(0))
    }),
    ("sharp_analysis_type_at", |project, arguments| {
        let at = usize::try_from(arguments.int(1)).ok();

        Output::Int(
            project
                .types
                .node(arguments.int(0), |node| at.and_then(|at| node.children.get(at)).copied())
                .flatten()
                .unwrap_or(-1),
        )
    }),
    ("sharp_analysis_type_returns", |project, arguments| {
        Output::Int(project.types.node(arguments.int(0), |node| node.returns).unwrap_or(-1))
    }),
    ("sharp_analysis_report", |project, arguments| {
        project.report.borrow_mut().extend_from_slice(arguments.text(0).as_bytes());

        Output::Nothing
    }),
];

/// The arguments of one call.
pub(super) struct Arguments<'call>(pub(super) &'call [Value]);

impl Arguments<'_> {
    /// The int at `at`, or 0 when the call gave none.
    fn int(&self, at: usize) -> i64 {
        self.0.get(at).filter(|value| value.kind == INTEGER).map_or(0, |value| value.word)
    }

    /// The string at `at`, or an empty one when the call gave none.
    fn text(&self, at: usize) -> String {
        self.0.get(at).filter(|value| value.kind == STRING).map_or_else(String::new, |value| {
            // SAFETY: the runtime gives `length` bytes at `bytes` for a string, which live until the call returns.
            String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(value.bytes, value.length) }).into_owned()
        })
    }
}

impl Output {
    /// The value a function gives the program.
    pub(super) fn value(&self, held: &mut Vec<u8>) -> Value {
        let nothing = Value { kind: NOTHING, word: 0, bytes: std::ptr::null(), length: 0 };

        match self {
            Self::Nothing => nothing,
            Self::Bool(answer) => Value { kind: BOOLEAN, word: i64::from(*answer), ..nothing },
            Self::Int(answer) => Value { kind: INTEGER, word: *answer, ..nothing },
            Self::Text(answer) => {
                held.clear();
                held.extend_from_slice(answer.as_bytes());

                Value { kind: STRING, bytes: held.as_ptr(), length: held.len(), ..nothing }
            }
        }
    }
}

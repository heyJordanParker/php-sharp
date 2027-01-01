//! Reads a C or C++ library's headers with Clang and lists what they declare: the functions, the records and the
//! enumerations, each with the types PHP# shows them as. A declaration counts when its file lies under the folder of the
//! package, so what a header includes from the system stays out, and what it includes from the same package stays in.

use std::collections::BTreeSet;
use std::ffi::c_int;
use std::path::Path;

mod clang;

use clang::Clang;
use clang::Cursor;
use clang::Type;

/// The type of a parameter, a result or a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Void,
    Bool,
    Integer {
        bytes: u8,
        signed: bool,
    },
    Float {
        bytes: u8,
    },
    /// A pointer to `to`, where `constant` says C may only read what it points at.
    Pointer {
        to: Box<Kind>,
        constant: bool,
    },
    /// A struct or union by the name a program writes it.
    Record(String),
    Enum(String),
    Array {
        of: Box<Kind>,
        length: u64,
    },
    /// A type PHP# doesn't show, with its C spelling.
    Other(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub result: Kind,
    /// It ends with `...`, as `curl_easy_setopt` does.
    pub variadic: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub name: String,
    pub union: bool,
    /// The fields the header gives, none when it only names the type.
    pub fields: Vec<Parameter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enumeration {
    pub name: String,
    pub constants: Vec<(String, i128)>,
}

/// What the headers of a package declare, in the order they declare it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Library {
    pub functions: Vec<Function>,
    pub records: Vec<Record>,
    pub enumerations: Vec<Enumeration>,
}

/// Reads `header`, and the headers of the package it includes, which lie under `package`.
///
/// `libclang` is the library a restore downloaded, and `arguments` are the flags Clang takes, such as `-I<folder>`.
///
/// # Errors
///
/// When `libclang` can't be loaded, or Clang reports an error in the header.
pub fn read(libclang: &Path, header: &Path, package: &Path, arguments: &[String]) -> Result<Library, String> {
    let clang = Clang::load(libclang)?;
    let package = package.canonicalize().map_err(|error| format!("{}: {error}", package.display()))?;
    let mut flags = vec!["-x".to_owned(), "c".to_owned()];
    flags.extend_from_slice(arguments);

    clang.parse(header, &flags, |unit| {
        let mut library = Library::default();
        let mut seen = BTreeSet::new();
        unit.declarations(|clang, cursor| {
            if !Path::new(&clang.file(cursor)).canonicalize().is_ok_and(|file| file.starts_with(&package)) {
                return clang::CONTINUE;
            }
            match clang.kind(cursor) {
                clang::FUNCTION if seen.insert(clang.name(cursor)) => library.functions.push(function(clang, cursor)),
                clang::STRUCT | clang::UNION if clang.is_definition(cursor) => {
                    let name = clang.name(cursor);
                    if !name.is_empty() && seen.insert(format!("type {name}")) {
                        library.records.push(record(clang, cursor, &name));
                    }
                }
                clang::ENUM if clang.is_definition(cursor) => {
                    let name = clang.name(cursor);
                    if !name.is_empty() && seen.insert(format!("type {name}")) {
                        library.enumerations.push(enumeration(clang, cursor, name));
                    }
                }
                clang::TYPEDEF => typedef(clang, cursor, &mut library, &mut seen),
                _ => {}
            }

            clang::CONTINUE
        });

        library
    })
}

fn function(clang: &Clang, cursor: Cursor) -> Function {
    let kind = clang.type_of(cursor);
    let parameters = clang
        .parameters(cursor)
        .into_iter()
        .enumerate()
        .map(|(number, parameter)| {
            let name = clang.name(parameter);

            Parameter {
                name: if name.is_empty() { format!("argument{}", number + 1) } else { name },
                kind: kind_of(clang, clang.type_of(parameter)),
            }
        })
        .collect();

    Function {
        name: clang.name(cursor),
        parameters,
        result: kind_of(clang, clang.result(kind)),
        variadic: clang.variadic(kind),
    }
}

fn record(clang: &Clang, cursor: Cursor, name: &str) -> Record {
    let mut fields = Vec::new();
    let mut visit = |clang: &Clang, field: Cursor| -> c_int {
        if clang.kind(field) == clang::FIELD {
            fields.push(Parameter { name: clang.name(field), kind: kind_of(clang, clang.type_of(field)) });
        }

        clang::CONTINUE
    };
    clang.fields(cursor, &mut visit);

    Record { name: name.to_owned(), union: clang.kind(cursor) == clang::UNION, fields }
}

fn enumeration(clang: &Clang, cursor: Cursor, name: String) -> Enumeration {
    let kind = clang.canonical(clang.enum_type(cursor));
    let unsigned = matches!(kind.kind, clang::UINT | clang::ULONG | clang::ULONGLONG | clang::USHORT | clang::UCHAR);
    let mut constants = Vec::new();
    let mut visit = |clang: &Clang, constant: Cursor| -> c_int {
        if clang.kind(constant) == clang::ENUM_CONSTANT {
            constants.push((clang.name(constant), clang.enum_value(constant, unsigned)));
        }

        clang::CONTINUE
    };
    clang.fields(cursor, &mut visit);

    Enumeration { name, constants }
}

/// `typedef struct { … } Name;` and `typedef enum { … } Name;` declare a record or an enumeration under the typedef's name.
fn typedef(clang: &Clang, cursor: Cursor, library: &mut Library, seen: &mut BTreeSet<String>) {
    let name = clang.name(cursor);
    let target = clang.canonical(clang.type_of(cursor));
    let declaration = clang.declaration_of(target);
    if !clang.is_definition(declaration) || !clang.name(declaration).is_empty() || !seen.insert(format!("type {name}"))
    {
        return;
    }
    match target.kind {
        clang::RECORD => library.records.push(record(clang, declaration, &name)),
        clang::ENUMERATION => library.enumerations.push(enumeration(clang, declaration, name)),
        _ => {}
    }
}

/// The type `kind` as PHP# shows it.
fn kind_of(clang: &Clang, kind: Type) -> Kind {
    let shown = clang.canonical(kind);
    match shown.kind {
        clang::VOID => Kind::Void,
        clang::BOOL => Kind::Bool,
        clang::CHAR_UNSIGNED | clang::UCHAR | clang::USHORT | clang::UINT | clang::ULONG | clang::ULONGLONG => {
            Kind::Integer { bytes: width(clang, shown), signed: false }
        }
        clang::CHAR_SIGNED | clang::SCHAR | clang::SHORT | clang::INT | clang::LONG | clang::LONGLONG => {
            Kind::Integer { bytes: width(clang, shown), signed: true }
        }
        clang::FLOAT | clang::DOUBLE => Kind::Float { bytes: width(clang, shown) },
        clang::POINTER => {
            let to = clang.pointee(if kind.kind == clang::POINTER { kind } else { shown });
            Kind::Pointer { constant: clang.constant(to), to: Box::new(kind_of(clang, to)) }
        }
        clang::RECORD | clang::ENUMERATION => {
            let name = named_type(clang, kind, shown);
            if shown.kind == clang::RECORD { Kind::Record(name) } else { Kind::Enum(name) }
        }
        clang::CONSTANT_ARRAY => Kind::Array {
            of: Box::new(kind_of(clang, clang.element(shown))),
            length: u64::try_from(clang.length(shown)).unwrap_or(0),
        },
        _ => Kind::Other(clang.spelling(kind)),
    }
}

/// The name a program writes for a record or an enumeration: the typedef that names it, or its tag.
fn named_type(clang: &Clang, written: Type, canonical: Type) -> String {
    let spelled = clang.spelling(written);
    let name = spelled
        .trim_start_matches("const ")
        .trim_start_matches("struct ")
        .trim_start_matches("union ")
        .trim_start_matches("enum ");
    if name.is_empty() { clang.name(clang.declaration_of(canonical)) } else { name.to_owned() }
}

fn width(clang: &Clang, kind: Type) -> u8 {
    u8::try_from(clang.size(kind)).unwrap_or(0)
}

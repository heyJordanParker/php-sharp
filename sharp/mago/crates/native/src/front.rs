//! Writes a checked program in the middle form. It refuses each construct it does not compile yet, so no program runs
//! with part of its source left out.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use mago_analyzer::effects::Effects;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::module::BindingMetadata;
use mago_codex::metadata::module::BindingValueMetadata;
use mago_codex::metadata::module::Lifetime;
use mago_codex::metadata::module::ModuleKind;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::array::key::ArrayKey;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::union::TUnion;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::CBacking;
use mago_names::PROGRAM_ENTRY;
use mago_names::binding::Binding;
use mago_names::binding::php_operator_name;
use mago_names::c_backing;
use mago_names::c_integer;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::Types;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Array;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::ArrowFunction;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::AttributeList;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Binding as ModuleBinding;
use mago_syntax::cst::BindingValue;
use mago_syntax::cst::Block;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::CompositeString;
use mago_syntax::cst::ComputedProperty;
use mago_syntax::cst::ConstantAccess;
use mago_syntax::cst::Emit;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseBody;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Extension;
use mago_syntax::cst::For;
use mago_syntax::cst::ForOf;
use mago_syntax::cst::ForOfTarget;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Hint;
use mago_syntax::cst::HookedProperty;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Indexer;
use mago_syntax::cst::IndexerAccessor;
use mago_syntax::cst::Inheritance;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Interface;
use mago_syntax::cst::Label;
use mago_syntax::cst::Leave;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LocalDeclaration;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::MatchGuard;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::NamedConstructor;
use mago_syntax::cst::NamedValue;
use mago_syntax::cst::Node;
use mago_syntax::cst::Operator;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::PatternMatch;
use mago_syntax::cst::PatternMatchArm;
use mago_syntax::cst::PatternMatchArmBody;
use mago_syntax::cst::PositionalArgument;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::PropertyHook;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookConcreteBody;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::Statement;
use mago_syntax::cst::StringPart;
use mago_syntax::cst::Try;
use mago_syntax::cst::TypeParameterList;
use mago_syntax::cst::TypePattern;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::WhenCondition;
use mago_syntax::cst::Yield;
use mago_syntax::cst::YieldValue;
use mago_word::word;

use crate::builtins;
use crate::front::any::any_shape;
use crate::mir;
use crate::mir::Type;
use crate::php::library::row_number;
use crate::web;

/// The `Sharp.Data.DriverConnection` a native program compiles in place of the library's, whose calls reach
/// sharp/runtime's driver.
pub const DRIVER_CONNECTION: &[u8] = include_bytes!("library/DriverConnection.sharp");

/// The `Sharp.Data.EntityCode` a native program compiles in place of the library's, which calls the functions the
/// build writes for its entity classes.
pub const ENTITY_CODE: &[u8] = include_bytes!("library/EntityCode.sharp");

/// The `Sharp.Net.SystemHttpResponseFeature` a native web program compiles in place of the library's, which reaches
/// sharp/runtime/web's request and response.
pub const RESPONSE_FEATURE: &[u8] = include_bytes!("library/SystemHttpResponseFeature.sharp");

/// The classes only a native program's library has, each with its file under the library's folder.
pub const ADDED: [(&str, &[u8]); 3] = [
    ("CommandLine/SystemTerminalProcess.sharp", include_bytes!("library/SystemTerminalProcess.sharp")),
    ("CommandLine/SystemScreen.sharp", include_bytes!("library/SystemScreen.sharp")),
    ("CommandLine/SystemProgress.sharp", include_bytes!("library/SystemProgress.sharp")),
];

/// The library's process and console classes, as a native program compiles them, whose calls reach sharp/runtime.
pub const SYSTEM_PROCESS: &[u8] = include_bytes!("library/SystemProcess.sharp");
pub const SYSTEM_CHILD_PROCESS: &[u8] = include_bytes!("library/SystemChildProcess.sharp");
pub const SYSTEM_CONSOLE_CLASS: &[u8] = include_bytes!("library/SystemConsole.sharp");

mod any;
mod assignable;
mod attributes;
mod awaits;
mod commands;
mod conditions;
mod console;
mod constants;
mod create;
mod cycles;
mod database;
mod entity;
mod facts;
mod fresh;
mod generics;
mod inheritance;
mod invokers;
mod keys;
mod lists;
mod members;
mod methods;
mod number;
mod ordering;
mod parse;
mod parts;
mod plain;
pub use plain::plain_outside;
pub use plain::plain_raw;
pub use plain::stub_name;
pub use plain::{PlainChild, PlainInterface, PlainMade, PlainMember};
mod processes;
mod reflect;
mod request;
mod tasks;
mod type_of;
mod typed;
mod values;

/// The class that matches a request's route.
const ROUTES: &[u8] = b"sharp\\net\\routes";
/// The status a program ends with, which a `main` may give.
const EXIT_CODE: &[u8] = b"sharp\\commandline\\exitcode";
/// PHP's `WeakMap`, which compiled code holds as the object sharp/runtime makes.
const WEAK_MAP: &[u8] = b"weakmap";
/// The class of PHP#'s that holds one, whose keys compiled code numbers.
const SHARP_WEAK_MAP: &[u8] = b"sharp\\weakmap";
const ASYNC: &[u8] = b"Sharp\\Async";
const CONSOLE: &str = "Sharp\\CommandLine\\Console";
/// The cases of `Sharp.Result`, which a `main` may give.
const RESULT_CASES: [&[u8]; 2] = [b"sharp\\result\\ok", b"sharp\\result\\err"];
const POINTER: &str = "Sharp\\Interop\\Pointer";
const SYSTEM_CONSOLE: &str = "Sharp\\CommandLine\\SystemConsole";
const DISPOSABLE: &[u8] = b"sharp\\disposable";
/// The interface the engine declares for a type that states what `==` means.
const EQUATABLE: &[u8] = b"sharp\\equatable";

/// What the front end does not compile yet, and the file and offset that write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    pub file: String,
    pub offset: u32,
    pub construct: &'static str,
}

impl std::error::Error for Unsupported {}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at offset {}: {} is not compiled yet.", self.file, self.offset, self.construct)
    }
}

/// The file whose class's `main` method the program runs.
pub const PROGRAM: &str = "app/Commands.sharp";

/// The class a query's lambda becomes, `Sharp.Data.Expression`, in lowercase.
const EXPRESSION: &[u8] = b"sharp\\data\\expression";

/// The attribute that marks a method `sharp test` runs.
const TEST: &[u8] = b"Sharp\\Testing\\Test";

/// The class of the checks of a test.
const EXPECT: &[u8] = b"Sharp\\Testing\\Expect";

/// The class that fails a check of a comparison with each value.
const EXPECTATIONS: &[u8] = b"sharp\\internal\\expectations";

/// The name of the method `operator ==` runs as.
const EQUALITY: &[u8] = b"op_Equality";
const HASH: &[u8] = b"hash";

/// The name of the method `operator <=>` runs as.
const COMPARISON: &[u8] = b"op_Comparison";

/// The field of an object of an enum with data that holds which case it is, its place in the enum.
const TAG: usize = 0;

/// The names an indexer's `get` and `set` run under, which no method's name can be.
const GET: &[u8] = b"[get]";
const SET: &[u8] = b"[set]";
/// The field of a class with a `willSet` or a `didSet`, which is true once an object is built, so its observers run.
const BUILT: &[u8] = b"#built";
/// What follows a property's name in the name of the method its `set` or its `willSet` runs as.
const SETS: &[u8] = b"#set";
/// What follows the name of an `extern` property in the name of the method that reads it by name.
const READS: &[u8] = b"#read";
const WILL_SETS: &[u8] = b"#will";
const LAZY: &[u8] = b"#lazy";

/// The method a class that names `Iterable` gives its elements with.
const ELEMENTS: &[u8] = b"elements";

/// The name the constructor of a class goes by among its methods, which no method can have.
const CONSTRUCTOR: &[u8] = b"__construct";

/// The key of the library's `Iterable`.
const ITERABLE: &[u8] = b"sharp\\iterable";

/// The interfaces a declaration names, each with the type arguments it writes.
type Heritage = Vec<(Vec<u8>, Vec<Written>)>;

/// What a function value takes and gives.
type FunctionType = (Vec<Type>, Option<Type>);

/// Each function type the compiler has met, whose place here is the number [`Type::Function`] holds.
static FUNCTION_TYPES: Mutex<Vec<FunctionType>> = Mutex::new(Vec::new());

fn function_type(taken: FunctionType) -> Type {
    let mut types = FUNCTION_TYPES.lock().unwrap_or_else(PoisonError::into_inner);
    let found = types.iter().position(|held| *held == taken).unwrap_or_else(|| {
        types.push(taken);
        types.len() - 1
    });

    Type::Function(u32::try_from(found).unwrap_or(u32::MAX))
}

/// Each tuple type the compiler has met, whose place here is the number [`Type::Tuple`] holds.
static TUPLE_TYPES: Mutex<Vec<Vec<Type>>> = Mutex::new(Vec::new());

fn tuple_type(elements: Vec<Type>) -> Type {
    let mut types = TUPLE_TYPES.lock().unwrap_or_else(PoisonError::into_inner);
    let found = types.iter().position(|held| *held == elements).unwrap_or_else(|| {
        types.push(elements);
        types.len() - 1
    });

    Type::Tuple(u32::try_from(found).unwrap_or(u32::MAX))
}

/// The type of each element of the tuple type `kind`, or none when it is no tuple's.
fn tuple_of(kind: Type) -> Option<Vec<Type>> {
    let Type::Tuple(number) = kind else {
        return None;
    };

    TUPLE_TYPES.lock().unwrap_or_else(PoisonError::into_inner).get(number as usize).cloned()
}

/// `value` of the type `kind` as a value of any type, or none where a value of that type is no such value yet.
fn boxed_as_any(kind: Type, value: mir::Expression) -> Option<mir::Expression> {
    match kind {
        Type::Mixed => Some(value),
        Type::Int | Type::Float | Type::Bool | Type::Text | Type::Object => {
            Some(mir::Expression::Boxed(kind, Box::new(value)))
        }
        _ => None,
    }
}

/// The value the `table` holds under a `key` it has.
fn stored(table: mir::Expression, key: mir::Expression, kind: Type, value: Type) -> mir::Expression {
    let found = mir::Expression::Lookup(Box::new(table), Box::new(key), kind, value);

    if !value.is_maybe() && value.maybe().is_maybe() { mir::Expression::Unwrap(Box::new(found)) } else { found }
}

fn empty_set(element: Type) -> mir::Expression {
    mir::Expression::Table { key: element, values: mir::Element::Word, entries: Vec::new() }
}

/// Whether the value is one that a local holds, or a field of what it holds, so reading it again gives the same.
fn is_kept(value: &mir::Expression) -> bool {
    match value {
        mir::Expression::Local(_) | mir::Expression::Statics(_) => true,
        mir::Expression::Field(value, ..) | mir::Expression::At(_, value) => is_kept(value),
        _ => false,
    }
}

fn is_empty(list: mir::Expression) -> mir::Expression {
    let count = Box::new(mir::Expression::Count(Box::new(list)));

    mir::Expression::Binary(mir::Binary::Equal, Type::Int, count, Box::new(mir::Expression::Int(0)))
}

/// What a lambda's function runs.
enum Lambda<'code, 'program> {
    Value(&'code Expression<'program>),
    Block(&'code Block<'program>),
    /// Gives the values as a `List`, which a query's lambda captures, with null where the list's item has none.
    Listed(&'code [Option<&'code Expression<'program>>]),
}

/// What throws where a `List` with no value is asked for one of the `kind`.
fn empty_list(kind: Type) -> mir::Expression {
    let message = Box::new(mir::Expression::Text(b"The list is empty.".to_vec()));
    let exception = mir::Expression::Exception(mir::Exception::InvalidOperation, message);

    mir::Expression::Throw(Box::new(exception), kind)
}

/// The throw of a library's code that is not compiled yet, `construct` in the function named `name`.
fn throw_uncompiled(construct: &str, name: &[u8]) -> mir::Statement {
    let message = [construct.as_bytes(), b" is not compiled yet, in ", name, b"."].concat();
    let message = Box::new(mir::Expression::Text(message));

    mir::Statement::Throw(mir::Expression::Exception(mir::Exception::InvalidOperation, message))
}

/// Keeps `index` in `held`, and says whether it is below 0, or `past` the count of `list`.
fn outside(held: mir::Local, index: mir::Expression, list: mir::Expression, past: mir::Binary) -> mir::Expression {
    let kept = Box::new(mir::Expression::Assign(held, Box::new(index)));
    let below = mir::Expression::Binary(mir::Binary::Less, Type::Int, kept, Box::new(mir::Expression::Int(0)));
    let count = Box::new(mir::Expression::Count(Box::new(list)));
    let over = mir::Expression::Binary(past, Type::Int, Box::new(mir::Expression::Local(held)), count);

    mir::Expression::Or(Box::new(below), Box::new(over))
}

/// What throws for the index in `held`, which a `List` doesn't have.
fn missing_index(held: mir::Local, kind: Type) -> mir::Expression {
    let index = Box::new(mir::Expression::IntToText(Box::new(mir::Expression::Local(held))));
    let message = mir::Expression::Join(vec![mir::Expression::Text(b"Undefined array key ".to_vec()), *index]);
    let exception = mir::Expression::Exception(mir::Exception::ArgumentOutOfRange, Box::new(message));

    mir::Expression::Throw(Box::new(exception), kind)
}

fn clearing(element: Type) -> &'static str {
    match element.element() {
        mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => "sharp_list_clear_words",
        mir::Element::Byte => "sharp_list_clear_bytes",
        mir::Element::Counted | mir::Element::Flat(_) => "sharp_list_clear_references",
        mir::Element::Mixed => "sharp_list_clear_mixed",
    }
}

fn removing(element: Type) -> &'static str {
    match element.element() {
        mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => "sharp_list_remove_at_words",
        mir::Element::Byte => "sharp_list_remove_at_bytes",
        mir::Element::Counted | mir::Element::Flat(_) => "sharp_list_remove_at_references",
        mir::Element::Mixed => "sharp_list_remove_at_mixed",
    }
}

/// What `called`, a decode, read. Text it read none of throws what `error` says, where `failed` says so.
fn decoded(body: &mut Body<'_>, called: mir::Expression, failed: &'static str, error: &'static str) -> mir::Expression {
    let held = body.temporary(Type::Mixed);
    let why = mir::Expression::Runtime(error, Type::Text, Vec::new());
    let thrown = mir::Expression::Exception(mir::Exception::Format, Box::new(why));
    let read = mir::Expression::Conditional(
        Box::new(mir::Expression::Runtime(failed, Type::Bool, Vec::new())),
        Box::new(mir::Expression::Throw(Box::new(thrown), Type::Mixed)),
        Box::new(mir::Expression::Local(held)),
    );

    mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(called))), Box::new(read))
}

/// What `called`, a call of `sharp_resolve`, gave. A host that gave no address throws an `IOException` that says why.
fn resolved(body: &mut Body<'_>, called: mir::Expression, kind: Type) -> mir::Expression {
    let held = body.temporary(kind);
    let why = mir::Expression::Runtime("sharp_resolve_error", Type::Text, Vec::new());
    let thrown = mir::Expression::Exception(mir::Exception::Io, Box::new(why));
    let read = mir::Expression::Conditional(
        Box::new(mir::Expression::Runtime("sharp_resolve_failed", Type::Bool, Vec::new())),
        Box::new(mir::Expression::Throw(Box::new(thrown), kind)),
        Box::new(mir::Expression::Local(held)),
    );

    mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(called))), Box::new(read))
}

/// What `called` gave: why it failed, which throws the exception, or nothing.
fn refused(body: &mut Body<'_>, called: mir::Expression, exception: mir::Exception) -> mir::Expression {
    let held = body.temporary(Type::Text);
    let done = mir::Expression::Binary(
        mir::Binary::Equal,
        Type::Text,
        Box::new(mir::Expression::Assign(held, Box::new(called))),
        Box::new(mir::Expression::Text(Vec::new())),
    );
    let thrown = mir::Expression::Exception(exception, Box::new(mir::Expression::Local(held)));

    mir::Expression::Conditional(
        Box::new(done),
        Box::new(mir::Expression::Local(held)),
        Box::new(mir::Expression::Throw(Box::new(thrown), Type::Text)),
    )
}

/// What `called`, a call of `sharp_json_encode` or `sharp_stored_value`, gave as a `kind`. A value JSON can't hold
/// throws, as on the engine.
fn json_written(body: &mut Body<'_>, called: mir::Expression, kind: Type) -> mir::Expression {
    let held = body.temporary(kind);
    let why = || Box::new(mir::Expression::Runtime("sharp_json_error", Type::Text, Vec::new()));
    let thrown = mir::Expression::Conditional(
        Box::new(mir::Expression::Runtime("sharp_json_refused", Type::Bool, Vec::new())),
        Box::new(mir::Expression::Exception(mir::Exception::InvalidOperation, why())),
        Box::new(mir::Expression::Exception(mir::Exception::Format, why())),
    );
    let written = mir::Expression::Assign(held, Box::new(called));
    // What a method that writes an object threw is thrown on as it is.
    let own = body.temporary(Type::Object);
    let taken = mir::Expression::Runtime("sharp_json_thrown", Type::Object, Vec::new());
    let none = mir::Expression::IsNull(Box::new(mir::Expression::Assign(own, Box::new(taken))));
    let failed = mir::Expression::Conditional(
        Box::new(none),
        Box::new(mir::Expression::Throw(Box::new(thrown), kind)),
        Box::new(mir::Expression::Throw(Box::new(mir::Expression::Local(own)), kind)),
    );

    mir::Expression::Conditional(
        Box::new(mir::Expression::IsNull(Box::new(written))),
        Box::new(failed),
        Box::new(mir::Expression::Local(held)),
    )
}

/// The function of `global` that `expression` calls, when it is one.
fn builtin_of(expression: &Expression<'_>) -> Option<builtins::Builtin> {
    let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(name) = &call.method else {
        return None;
    };

    // `abs` gives what it takes, so only the checker knows its type.
    names_global(call.object)
        .then(|| builtins::function(name.value, call.argument_list.arguments.len()))
        .flatten()
        .filter(|_| name.value != b"abs")
}

/// The row of sharp/runtime's table a `global.name(…)` calls, where no function of its own takes it.
fn table_row(expression: &Expression<'_>) -> Option<i64> {
    let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(name) = &call.method else {
        return None;
    };
    let count = call.argument_list.arguments.len();

    (names_global(call.object) && name.value != b"get_class" && builtins::function(name.value, count).is_none())
        .then(|| row_number(name.value, count))
        .flatten()
        .map(|(row, _)| row)
}

/// How what a row of the table gives, a value of any type, is read.
enum TableAnswer {
    Any,
    Scalar {
        nullable: bool,
    },
    /// The collection of the shape, as sharp/runtime's `sharp_parse` reads it.
    Collection(Vec<u8>),
}

/// What `called`, a call of the table's row of `name`, gave as a `kind`, checked, since the row gives a value of any
/// type.
fn table_answer(
    body: &mut Body<'_>,
    name: &[u8],
    called: mir::Expression,
    kind: Type,
    answer: TableAnswer,
) -> mir::Expression {
    if matches!(answer, TableAnswer::Any) {
        return called;
    }
    let held = body.temporary(Type::Mixed);
    let value = || Box::new(mir::Expression::Local(held));
    let why = format!("{}() gave a value of another type than it is read as", String::from_utf8_lossy(name));
    let thrown = mir::Expression::Exception(mir::Exception::Type, Box::new(mir::Expression::Text(why.into_bytes())));
    let mut otherwise = mir::Expression::Throw(Box::new(thrown), kind);
    let (test, read) = match answer {
        TableAnswer::Collection(shape) => {
            let out = body.temporary(kind);
            let problems = body.temporary(Type::Table { text: true, values: mir::Element::Counted });

            (mir::Expression::Parsed(shape, value(), out, problems), mir::Expression::Local(out))
        }
        TableAnswer::Scalar { nullable } => {
            let scalar = match kind {
                Type::MaybeInt => Type::Int,
                Type::MaybeFloat => Type::Float,
                Type::MaybeBool => Type::Bool,
                other => other,
            };
            let mut read = mir::Expression::Unboxed(scalar, value());
            if kind != scalar {
                read = mir::Expression::Some(Box::new(read));
            }
            if nullable {
                otherwise = mir::Expression::Conditional(
                    Box::new(mir::Expression::IsNull(value())),
                    Box::new(mir::Expression::Null(kind)),
                    Box::new(otherwise),
                );
            }

            (mir::Expression::IsKind(scalar, value()), read)
        }
        TableAnswer::Any => return called,
    };
    let chosen = mir::Expression::Conditional(Box::new(test), Box::new(read), Box::new(otherwise));

    mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(called))), Box::new(chosen))
}

/// sharp/runtime's function that sorts a `List` of `element`s by the list of their `key`s.
fn sorting(element: Type, key: Type) -> Option<&'static str> {
    let [words, bytes, references, mixed] = match key {
        Type::Int => [
            "sharp_list_sorted_words_by_ints",
            "sharp_list_sorted_bytes_by_ints",
            "sharp_list_sorted_references_by_ints",
            "sharp_list_sorted_mixed_by_ints",
        ],
        Type::Float => [
            "sharp_list_sorted_words_by_floats",
            "sharp_list_sorted_bytes_by_floats",
            "sharp_list_sorted_references_by_floats",
            "sharp_list_sorted_mixed_by_floats",
        ],
        Type::Text => [
            "sharp_list_sorted_words_by_texts",
            "sharp_list_sorted_bytes_by_texts",
            "sharp_list_sorted_references_by_texts",
            "sharp_list_sorted_mixed_by_texts",
        ],
        // A key that may be null is held as a value of any type.
        Type::Mixed => [
            "sharp_list_sorted_words_by_nullables",
            "sharp_list_sorted_bytes_by_nullables",
            "sharp_list_sorted_references_by_nullables",
            "sharp_list_sorted_mixed_by_nullables",
        ],
        _ => return None,
    };

    Some(match element.element() {
        mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => words,
        mir::Element::Byte => bytes,
        mir::Element::Counted | mir::Element::Flat(_) => references,
        mir::Element::Mixed => mixed,
    })
}

fn function_of(kind: Type) -> Option<FunctionType> {
    let Type::Function(number) = kind else {
        return None;
    };

    FUNCTION_TYPES.lock().unwrap_or_else(PoisonError::into_inner).get(number as usize).cloned()
}

/// The type a declaration writes: a value, a class by its full name in lowercase with its type arguments, or a type
/// parameter by its name.
#[derive(Debug, Clone, PartialEq)]
enum Written {
    Value(Type),
    Class(Vec<u8>, Vec<Written>),
    List(Box<Written>),
    Map(Box<Written>, Box<Written>),
    Set(Box<Written>),
    /// A `Function<…>`, with what it gives, or none for `void`, and what it takes.
    Function(Option<Box<Written>>, Vec<Written>, Vec<Vec<u8>>),
    Nullable(Box<Written>),
    Tuple(Vec<Written>),
    Parameter(Vec<u8>),
    /// An `Async` of the type, or of nothing.
    Async(Option<Box<Written>>),
    /// An `Iterable` of the type.
    Iterable(Box<Written>),
    /// An intersection: the classes and interfaces an object is each of.
    Both(Vec<Written>),
    /// A union that has an intersection in it: the types an object is one of.
    Either(Vec<Written>),
}

impl Written {
    /// The type once `arguments` gives each type parameter in it its type. None for a parameter it does not give.
    fn with(&self, arguments: &[(Vec<u8>, Concrete)]) -> Option<Concrete> {
        match self {
            Written::Value(kind) => Some(Concrete::Value(*kind)),
            Written::Class(class, written) => {
                let arguments = written.iter().map(|argument| argument.with(arguments)).collect::<Option<Vec<_>>>()?;

                Some(Concrete::Object(Instance { class: class.clone(), arguments }))
            }
            Written::List(element) => list_of(element.with(arguments)?),
            Written::Map(key, value) => {
                let (key, value) = (key.with(arguments)?, value.with(arguments)?);

                Some(Concrete::Map(Box::new(key), Box::new(value)))
            }
            Written::Set(element) => Some(Concrete::Set(Box::new(element.with(arguments)?))),
            Written::Function(returns, parameters, effects) => {
                let returns = match returns {
                    Some(returns) => Some(Box::new(returns.with(arguments)?)),
                    None => None,
                };
                let parameters = parameters.iter().map(|parameter| parameter.with(arguments)).collect::<Option<_>>()?;

                Some(Concrete::Function(returns, parameters, effects.clone()))
            }
            Written::Nullable(held) => Some(nullable(held.with(arguments)?)),
            Written::Tuple(elements) => {
                elements.iter().map(|element| element.with(arguments)).collect::<Option<_>>().map(Concrete::Tuple)
            }
            Written::Async(Some(gives)) => Some(Concrete::Async(Some(Box::new(gives.with(arguments)?)))),
            Written::Async(None) => Some(Concrete::Async(None)),
            Written::Iterable(element) => Some(Concrete::Iterable(Box::new(element.with(arguments)?))),
            Written::Either(parts) => {
                parts.iter().map(|part| part.with(arguments)).collect::<Option<_>>().map(Concrete::Either)
            }
            Written::Both(parts) => {
                let parts = parts.iter().map(|part| part.with(arguments)).collect::<Option<Vec<_>>>()?;

                parts
                    .into_iter()
                    .map(|part| match part {
                        Concrete::Object(instance) => Some(instance),
                        _ => None,
                    })
                    .collect::<Option<_>>()
                    .map(Concrete::Both)
            }
            Written::Parameter(name) => {
                arguments.iter().rev().find(|(parameter, _)| parameter == name).map(|(_, argument)| argument.clone())
            }
        }
    }
}

/// A type with no type parameter left in it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Concrete {
    Value(Type),
    Object(Instance),
    List(Box<Concrete>),
    Map(Box<Concrete>, Box<Concrete>),
    Set(Box<Concrete>),
    /// What it gives, what it takes, and the classes of the effects its `uses` lists.
    Function(Option<Box<Concrete>>, Vec<Concrete>, Vec<Vec<u8>>),
    Nullable(Box<Concrete>),
    Tuple(Vec<Concrete>),
    Async(Option<Box<Concrete>>),
    /// An `Iterable`, which is held as the paused body that gives its elements.
    Iterable(Box<Concrete>),
    /// An object of each of the classes and interfaces.
    Both(Vec<Instance>),
    /// An object of one of the types, each an `Object` or a `Both`.
    Either(Vec<Concrete>),
}

impl Concrete {
    /// The type a `List` holds an element of this type as: a value of any type for a `T?`, so a list of numbers has no
    /// room for null.
    fn slot(&self) -> Type {
        match self {
            Concrete::Nullable(_) => Type::Mixed,
            element => element.kind(),
        }
    }

    fn kind(&self) -> Type {
        match self {
            Concrete::Value(kind) => *kind,
            Concrete::Object(_) | Concrete::Both(_) | Concrete::Either(_) => Type::Object,
            Concrete::List(element) => Type::List(element.slot().element()),
            Concrete::Map(key, value) => {
                let text = key.kind() == Type::Text || keys::written(key);

                Type::Table { text, values: value.kind().element() }
            }
            Concrete::Set(element) => {
                let text = element.kind() == Type::Text || keys::written(element);

                Type::Table { text, values: mir::Element::Word }
            }
            Concrete::Function(returns, parameters, _) => {
                let parameters = parameters.iter().map(Concrete::kind).collect();

                function_type((parameters, returns.as_ref().map(|returns| returns.kind())))
            }
            Concrete::Nullable(held) => held.kind().maybe(),
            Concrete::Tuple(elements) => tuple_type(elements.iter().map(Concrete::kind).collect()),
            Concrete::Async(_) | Concrete::Iterable(_) => Type::Async,
        }
    }
}

/// Whether every value of the type is a class value, spec section 25.
fn class_value(found: &TUnion) -> bool {
    let class = |atomic: &TAtomic| matches!(atomic, TAtomic::Scalar(TScalar::ClassLikeString(_)));

    !found.types.is_empty() && found.types.iter().all(class)
}

/// The names of the static methods among `members` that read `Self`.
fn late_methods(members: &Sequence<'_, ClassLikeMember<'_>>) -> Vec<Vec<u8>> {
    let reads = |node: &Node<'_, '_>| {
        matches!(node, Node::Hint(Hint::Self_(_)) | Node::Expression(Expression::Self_(_))).then_some(())
    };
    let methods = members.iter().filter_map(|member| match member {
        ClassLikeMember::Method(method) if is_static(method) => Some(method),
        _ => None,
    });

    methods
        .filter(|method| !Node::Method(method).filter_map(reads).is_empty())
        .map(|method| method.name.value.to_vec())
        .collect()
}

/// The names of the methods among `members` that read `Self` only to make an object, to give one, or to name one of its
/// members. Each runs once for each class below, which `Self` then is.
fn late_clones(members: &Sequence<'_, ClassLikeMember<'_>>) -> Vec<Vec<u8>> {
    let methods = members.iter().filter_map(|member| match member {
        ClassLikeMember::Method(method) if is_static(method) || reads_named_self(method) => Some(method),
        _ => None,
    });

    methods.filter(|method| makes_with_self(method)).map(|method| method.name.value.to_vec()).collect()
}

/// Whether the method names a member of `Self`, as `Self.NAME` does.
fn reads_named_self(method: &Method<'_>) -> bool {
    Node::Method(method)
        .filter_map(|node| match node {
            Node::PropertyAccess(access) if matches!(access.object, Expression::Self_(_)) => Some(()),
            _ => None,
        })
        .into_iter()
        .next()
        .is_some()
}

fn makes_with_self(method: &Method<'_>) -> bool {
    let made: Vec<Span> = Node::Method(method)
        .filter_map(|node| match node {
            Node::Instantiation(made) if matches!(made.class, Expression::Self_(_)) => Some(made.class.span()),
            _ => None,
        })
        .into_iter()
        .collect();
    // `Self.NAME` reads a constant or a static of the class the call names, which the copy for that class reads.
    let named: Vec<Span> = Node::Method(method)
        .filter_map(|node| match node {
            Node::PropertyAccess(access) => match access.object {
                Expression::Self_(keyword) => Some(keyword.span),
                _ => None,
            },
            _ => None,
        })
        .into_iter()
        .collect();
    let returned = method.return_type_hint.as_ref().map(|hint| hint.hint.span());
    let reads: Vec<Span> = Node::Method(method)
        .filter_map(|node| match node {
            Node::Hint(hint @ Hint::Self_(_)) => Some(hint.span()),
            Node::Expression(expression @ Expression::Self_(_)) => Some(expression.span()),
            _ => None,
        })
        .into_iter()
        .collect();

    (!made.is_empty() || !named.is_empty())
        && reads.iter().all(|span| made.contains(span) || named.contains(span) || Some(*span) == returned)
}

/// The name a reflected type binds to the class it is read on, which no type parameter can have.
const SELF: &[u8] = b"Self";

fn names_self(hint: &Hint<'_>) -> bool {
    let reads = |node: &Node<'_, '_>| matches!(node, Node::Hint(Hint::Self_(_))).then_some(());

    !Node::Hint(hint).filter_map(reads).is_empty()
}

fn yield_in(node: &Node<'_, '_>) -> Option<()> {
    matches!(node, Node::Yield(_)).then_some(())
}

/// Reads each value of the paused body `source` gives, held in `each`, running `turn` for it. The body is let go once
/// the loop is left, however it is left.
fn read_all(each: mir::Local, source: mir::Expression, turn: Vec<mir::Statement>) -> Vec<mir::Statement> {
    let read = mir::Statement::Loop {
        condition: mir::Expression::Valid(each),
        body: turn,
        step: vec![mir::Statement::Resume(each)],
        test_first: true,
    };

    vec![
        mir::Statement::Set(each, source),
        mir::Statement::Try {
            body: vec![mir::Statement::Start(each), read],
            catches: Vec::new(),
            finally: vec![mir::Statement::Set(each, mir::Expression::Null(Type::Async))],
        },
    ]
}

/// The `T?` of `held`.
fn nullable(held: Concrete) -> Concrete {
    match held {
        // A value of any type holds null already.
        Concrete::Nullable(_) | Concrete::Value(Type::Mixed) => held,
        held => Concrete::Nullable(Box::new(held)),
    }
}

/// The `List` of `element`. A `T?` is compiled for a number, a `bool`, a `string` and an object.
fn list_of(element: Concrete) -> Option<Concrete> {
    let held = match &element {
        Concrete::Nullable(held) => {
            let value = Concrete::Value;
            matches!(**held, Concrete::Object(_))
                || [Type::Int, Type::Float, Type::Bool, Type::Text, Type::Object].map(value).contains(held)
        }
        _ => true,
    };

    held.then(|| Concrete::List(Box::new(element)))
}

/// A class with a type for each of its type parameters, which compiles to a class of its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Instance {
    class: Vec<u8>,
    arguments: Vec<Concrete>,
}

/// A generic class, or a generic method, that the program uses with type arguments, and compiles for those.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Specialization(Use);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Use {
    /// A type a `typeof` names, which the program may give a generic method as its type argument.
    Named(Concrete),
    /// The program calls `makeGenericMethod`.
    MakesGeneric,
    /// The program calls a `defaultValue` of a property or a field.
    ReadsInitials,
    /// The program includes a PHP file as it runs.
    IncludesFiles,
    Class(Instance),
    Method(Instance, Vec<u8>, Vec<Concrete>),
}

/// Whether the code that uses these includes a PHP file, which may throw any of PHP's exceptions and make any of the
/// classes a text does.
#[must_use]
pub fn includes_files(used: &BTreeSet<Specialization>) -> bool {
    used.iter().any(|specialization| matches!(specialization.0, Use::IncludesFiles))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Class,
    /// A struct's `==` compares its fields.
    Struct,
    /// An enum's cases are one object each, so its `==` compares the objects.
    Enum,
    /// An enum whose cases carry data, and each of its cases. Each object holds which case it is in [`TAG`].
    Union,
}

/// A class, a struct or an enum, which all compile to counted objects.
#[derive(Clone, Copy)]
struct Item<'program> {
    name: &'program LocalIdentifier<'program>,
    attributes: &'program Sequence<'program, AttributeList<'program>>,
    members: &'program Sequence<'program, ClassLikeMember<'program>>,
    inheritance: Option<&'program Inheritance<'program>>,
    kind: Kind,
    is_abstract: bool,
    /// Whether a class is an `effect`.
    is_effect: bool,
    is_synchronized: bool,
    /// The type an enum's header gives its cases' values.
    backing: Option<&'program Hint<'program>>,
    type_parameters: Option<&'program TypeParameterList<'program>>,
    /// Whether it is a `machine`, whose cases are classes with methods of their own.
    machine: bool,
    /// An event's parameters, which its constructor takes and its objects hold.
    event: Option<&'program FunctionLikeParameterList<'program>>,
}

const NO_MEMBERS: &Sequence<'static, ClassLikeMember<'static>> = &Sequence::empty();

/// The pattern the library splits a text into its lines with.
const LINES: &[u8] = br"/\r\n|\n|\r/";

/// The key of PHP's interface of a class that writes its own JSON, and of its method.
const JSON_SERIALIZABLE: &[u8] = b"jsonserializable";
const JSON_SERIALIZE: &[u8] = b"jsonSerialize";
/// The `JSON_UNESCAPED_SLASHES`, `JSON_UNESCAPED_UNICODE` and `JSON_PRESERVE_ZERO_FRACTION` that write a value's stored
/// text, which a `Hashed` hashes where its value is no string.
const STORED_JSON_FLAGS: i64 = 64 | 256 | 1024;

/// The field of a case of a backed machine that holds its value, which `Json.encode` writes.
const VALUE: &[u8] = b"#value";

/// A class of the program, as one file declares it and every file reaches it.
#[derive(Debug, Clone)]
pub struct Declared {
    file: Vec<u8>,
    key: Vec<u8>,
    name: Vec<u8>,
    /// Spec section 34: whether one chain of calls at a time runs its methods.
    synchronized: bool,
    type_parameters: Vec<Vec<u8>>,
    /// Each type parameter's bound, `Any?` where none is written, or none for one that is not compiled.
    bounds: Vec<Option<Written>>,
    /// Whether each type parameter of an interface is declared `out`.
    covariant: Vec<bool>,
    fields: Vec<(Vec<u8>, Written)>,
    statics: Vec<(Vec<u8>, Written)>,
    /// The statics whose first value runs as code, in the order they are declared.
    code_statics: Vec<Vec<u8>>,
    static_constructor: bool,
    /// The `late` fields it declares, which hold no value until their first write.
    unset: Vec<Vec<u8>>,
    /// The properties it declares `abstract`, each held as a field a subclass's own takes the place of.
    abstract_fields: Vec<Vec<u8>>,
    /// The properties it declares with `override`, which take the place of a property of the class it extends.
    override_properties: Vec<Vec<u8>>,
    methods: Vec<DeclaredMethod>,
    /// The methods and properties of an interface that have a body.
    defaults: Vec<Vec<u8>>,
    /// The static methods that read `Self`, which is the class they are called on.
    late: Vec<Vec<u8>>,
    /// The static methods among them that read `Self` only to make an object, which run once for each class below.
    late_clones: Vec<Vec<u8>>,
    /// The interfaces the declaration names after `:`, with the type arguments it writes.
    implements: Heritage,
    /// What a class that is an `Iterable<T>` gives, the `T` it is declared with.
    iterates: Option<Written>,
    /// The class of the program it extends.
    base: Option<Vec<u8>>,
    /// Whether it declares a constructor.
    constructs: bool,
    /// Whether it declares a constructor with no statement, which leaves a promoted parameter's value as it arrives.
    empty_constructor: bool,
    /// Whether building an object of the class has an effect, because a plain class it extends constructs it.
    impure_construction: bool,
    /// What `constructor()` gives of the constructor the class declares or inherits.
    reflected: Option<reflect::Reflected>,
    /// The properties and fields it declares, as reflection reads them.
    members: Vec<members::Member>,
    /// The methods it declares, as reflection reads them.
    reflected_methods: Vec<methods::Method>,
    /// The attributes written on it and on its members.
    attributes: Vec<attributes::Attributed>,
    /// The constants it declares, as reflection reads them.
    reflected_constants: Vec<constants::Constant>,
    /// Whether a backed struct computes its value, which its `==` then compares.
    computes_value: bool,
    /// The exception type of `Sharp` the class extends.
    exception: Option<mir::Exception>,
    is_interface: bool,
    /// Whether a class is declared `abstract`, as each interface is.
    is_abstract: bool,
    kind: Kind,
    /// An enum's cases, each with the value of a backed one.
    cases: Vec<(Vec<u8>, Option<mir::CaseValue>)>,
    /// What the case of a backed machine that the class is holds in [`VALUE`].
    value: Option<mir::CaseValue>,
    /// The family the class is a variant of, by its key, and the name it goes by in it.
    variant: Option<(Vec<u8>, Vec<u8>)>,
    /// What `Json.encode` writes for an object, each field by its name.
    json: Option<mir::Json<Vec<u8>>>,
    /// Each constant whose value is one of the platform's floats, which the checker gives no literal for.
    constants: Vec<(Vec<u8>, f64)>,
    /// The constants whose value is a case of an enum: each with the enum's key and the case's name.
    case_constants: Vec<(Vec<u8>, Vec<u8>, Vec<u8>)>,
    /// The name of each constant of a class of the program, which plain PHP reads by a function of its own.
    named_constants: Vec<Vec<u8>>,
    /// The stored properties that have an initial value, which `parse` keeps when the data leaves them out.
    initialized: Vec<Vec<u8>>,
    /// Whether an enum's cases, or a struct, are backed by a value `parse` reads.
    backed: bool,
    /// The type a backed struct's value is.
    wraps: Option<Vec<u8>>,
    /// Each field whose type is a union, for `parse`.
    unions: Vec<Union>,
}

/// A field whose type is a union, as `parse` reads it. A field that holds a union inside another type has no members,
/// since `parse` does not read it yet.
#[derive(Debug, Clone)]
struct Union {
    field: Vec<u8>,
    members: Vec<Written>,
    nullable: bool,
}

#[derive(Debug, Clone)]
struct DeclaredMethod {
    name: Vec<u8>,
    type_parameters: Vec<Vec<u8>>,
    /// Each type parameter's bound, as [`Declared::bounds`] holds a class's.
    bounds: Vec<Option<Written>>,
    parameters: Vec<Written>,
    /// Each parameter's name, as `$name`, which plain PHP may name an argument by. Empty where the program's source
    /// writes none.
    named: Vec<Vec<u8>>,
    returns: Option<Written>,
    is_static: bool,
    /// Whether it is `virtual`, `abstract` or `override`.
    is_virtual: bool,
    is_abstract: bool,
    /// Whether it is a computed property, which a read of its name runs.
    computed: bool,
    is_async: bool,
    /// Whether its body holds a `yield`.
    yields: bool,
    /// Whether its last parameter is `...`, whose `List` takes the arguments after the others.
    variadic: bool,
    /// The value of each of its last parameters that have one, which a call that leaves them out gives.
    optional: Vec<Fallback>,
    /// Whether it is a constructor that takes a `Console`, which only the program's start can give.
    /// Whether it is compiled only for a program that calls it: a member of an `extension` block, or a method of a
    /// library class that declares more than any one program uses.
    when_used: bool,
    /// Whether its first parameter is the receiver of its `extension` block, which a call on a value passes.
    receives: bool,
    /// Whether that receiver is `ref`, so the method changes what the call is made on.
    by_ref: bool,
    /// Whether `sharp test` runs it, as `[Test]` marks it.
    /// Each run of a `[Test]` method, with the argument it takes when the attribute gives arguments. None for a method
    /// that is no test.
    test: Option<Vec<Option<Fallback>>>,
}

/// Every class of the program, with the ids of its class and of its functions.
#[derive(Debug)]
pub struct Tables {
    /// Every declaration that is no interface, by its key.
    templates: HashMap<Vec<u8>, Declared>,
    classes: HashMap<Instance, Arc<ClassInfo>>,
    layouts: Vec<mir::Class>,
    /// What each field of the first of them can hold, which says whether their objects can be in a cycle.
    reaches: Vec<Vec<cycles::Reach>>,
    /// What each function takes and gives, by its class, its method's name and its method's type arguments.
    signatures: Signatures,
    interfaces: HashMap<Vec<u8>, Declared>,
    /// The function that gives each initial value that runs code, by its class and its member's name, where the program
    /// reads initial values.
    initials: HashMap<(Instance, Vec<u8>), mir::FunctionId>,
    /// The interface methods, by interface with its type arguments and name, each with its slot in every class's table.
    slots: HashMap<(Instance, Vec<u8>), Slot>,
    /// Each type the program names in a `typeof` or declares a member of its own as.
    named: BTreeSet<Concrete>,
    /// Whether the program calls `makeGenericMethod`.
    makes_generic: bool,
    /// The function that is each struct's `==`, for a struct whose fields all have one.
    equalities: HashMap<Instance, mir::FunctionId>,
    /// The `hash()` of each instance that has one.
    hashes: HashMap<Instance, mir::FunctionId>,
    equality_functions: Vec<(mir::FunctionId, mir::Function)>,
    start: mir::Function,
    /// The function that runs the web app's front controller on a context, which a test of a web project calls.
    front: Option<mir::FunctionId>,
    /// The class of a web app's singletons, what builds them, and what disposes them.
    worker: Option<(mir::ClassId, mir::Function, mir::Function)>,
    /// The function of each binding's expression that the program builds a service from.
    expressions: HashMap<Vec<u8>, mir::FunctionId>,
    /// The classes and functions that lowering adds, numbered after those above.
    added: Mutex<Added>,
    first_added_function: usize,
    /// The lowercase name of the class whose `value` calls record what an example claims, for `sharp/bin/spec`.
    records: Option<Vec<u8>>,
    /// What each class's declaration states, by its class value.
    facts: Vec<mir::Facts>,
    /// Whether the program runs the project's tests.
    tests: bool,
    /// The classes of plain PHP that classes of the program extend, by their lowercase names.
    plain: HashMap<Vec<u8>, Plain>,
    /// The function that reads each constant of an interface for plain PHP, by the interface's key.
    interface_reads: HashMap<Vec<u8>, Vec<(Vec<u8>, mir::FunctionId)>>,
}

/// A class of plain PHP that a class of the program extends: its name, and the types of the fields its objects start
/// with, which the fields of each class below it follow.
#[derive(Debug, Clone)]
pub struct Plain {
    pub name: Vec<u8>,
    pub fields: Vec<Type>,
}

/// The lowercase names of the classes of plain PHP that `declared` extends: each base that no declaration of the
/// program is.
#[must_use]
pub fn plain_bases(declared: &[Declared]) -> BTreeSet<Vec<u8>> {
    let known: BTreeSet<&[u8]> = declared.iter().map(|class| class.key.as_slice()).collect();

    declared
        .iter()
        .flat_map(|class| class.implements.iter())
        .map(|(base, _)| base)
        .filter(|base| {
            !known.contains(base.as_slice())
                && !base.eq_ignore_ascii_case(DISPOSABLE)
                && !base.eq_ignore_ascii_case(EQUATABLE)
                && !base.eq_ignore_ascii_case(JSON_SERIALIZABLE)
        })
        .cloned()
        .collect()
}

/// What lowering adds to a program: a class for each lambda's values and for each type of local a lambda changes, and a
/// function for each lambda.
#[derive(Debug, Default)]
struct Added {
    classes: Vec<mir::Class>,
    functions: Vec<Option<mir::Function>>,
    /// The function that is the `==` of each enum with data that a comparison has asked for.
    enum_equalities: HashMap<Instance, mir::FunctionId>,
    /// The function of the program that reads each thing a class value's class says, by what it reads.
    reflections: HashMap<String, mir::FunctionId>,
}

#[derive(Debug)]
struct ClassInfo {
    id: mir::ClassId,
    kind: Kind,
    cases: HashMap<Vec<u8>, usize>,
    fields: HashMap<Vec<u8>, (usize, Type)>,
    /// The type of each of the class's type parameters.
    arguments: Vec<(Vec<u8>, Concrete)>,
    statics: Option<Statics>,
    /// The function that reads each constant for plain PHP, by the name of the constant.
    constants: Vec<(Vec<u8>, mir::FunctionId)>,
    /// What plain PHP walks an `Iterable` class by: the array its `elements` gives.
    iterator: Option<mir::FunctionId>,
}

/// The statics of a class, the fields of one object the program holds.
#[derive(Debug)]
struct Statics {
    class: mir::ClassId,
    /// The function that sets the statics up on their first use, and gives their object.
    function: mir::FunctionId,
    /// The function of the static constructor.
    constructor: Option<mir::FunctionId>,
    /// Each static's place, after the ready flag, [`STARTED`] and [`FAILURE`].
    fields: HashMap<Vec<u8>, (usize, Type)>,
    /// The function that reads each static of a simple type for plain PHP, by the name of the static.
    reads: Vec<(Vec<u8>, mir::FunctionId)>,
}

/// The field of a class's statics that says their first use has begun. The field before it says their first values
/// have run, which sharp/runtime's `owners` reads and writes, as the object's first field.
const STARTED: usize = 1;

/// The field of a class's statics that holds why each later use throws, once its static constructor threw.
const FAILURE: usize = 2;

/// An interface method: its place in a class's table, and what it takes and gives.
#[derive(Debug, Clone)]
struct Slot {
    index: usize,
    parameters: Vec<Type>,
    returns: Option<Type>,
}

/// What a method takes and gives. A method that is not static also takes its object, first.
#[derive(Debug)]
struct Signature {
    id: mir::FunctionId,
    parameters: Vec<Type>,
    /// The type of a `ref` receiver, which the first parameter holds in a cell.
    by_ref: Option<Type>,
    returns: Option<Type>,
    /// What an `async` method's body returns, which its `Async` gives. None for a method that is not `async`.
    gives: Option<Option<Type>>,
    /// The type of the values a method with `yield` gives.
    yields: Option<Type>,
    /// Whether it gives an `Iterable` of values of any type.
    any_items: bool,
    /// The type of each argument the last parameter takes, when it is `...`.
    variadic: Option<Type>,
    optional: Vec<Fallback>,
    is_static: bool,
    /// The type of each type parameter of the class, then of the method.
    arguments: Vec<(Vec<u8>, Concrete)>,
}

/// A method whose slot gives an `Iterable` where it gives a `List` or a `Map`: its class, its slot, its function, what
/// the function takes, what it gives, and whether the slot's `Iterable` holds values of any type.
type Widened = (usize, usize, mir::FunctionId, Vec<Type>, Concrete, bool);

/// A struct the program holds: the class, its name, and each field `==` compares, with its place.
type Struct = (Instance, mir::ClassId, Vec<u8>, Vec<(usize, Concrete)>);

/// The type of each of `parameters`, when `types` gives as many.
fn bound(parameters: &[Vec<u8>], types: &[Concrete]) -> Option<Vec<(Vec<u8>, Concrete)>> {
    (parameters.len() == types.len()).then(|| parameters.iter().cloned().zip(types.iter().cloned()).collect())
}

/// What `template` is with `arguments` for its type parameters. None when a field's type is not known with them.
/// The place of each `late` field of the class `template` declares, its own and those it inherits.
fn unset_fields(
    templates: &HashMap<Vec<u8>, Declared>,
    template: &Declared,
    fields: &[mir::Type],
) -> Result<Vec<mir::Unset>, String> {
    let mut late = Vec::new();
    let mut declared = Some(template);
    while let Some(class) = declared {
        let dotted = String::from_utf8_lossy(&class.name).replace('\\', ".");
        for name in &class.unset {
            let Some(index) = template.fields.iter().position(|(field, _)| field == name) else {
                continue;
            };
            let flag = written_flag(name);
            let name = String::from_utf8_lossy(name);
            // A field with no value is a null pointer, or a number whose flag is false.
            let flagged = template.fields.get(index + 1).is_some_and(|(next, _)| *next == flag);
            if !flagged && !fields.get(index).is_some_and(|kind| kind.is_counted()) {
                return Err(format!("`late` of the type of `{dotted}.{name}` is not compiled yet."));
            }
            late.push(mir::Unset {
                field: index,
                flag: flagged.then_some(index + 1),
                exception: mir::Exception::InvalidOperation,
                message: format!("{dotted}.{name} is read before its first write."),
                by_reference: None,
            });
        }
        declared = class.base.as_ref().and_then(|base| templates.get(base));
    }

    Ok(late)
}

fn class_info(template: &Declared, arguments: Vec<(Vec<u8>, Concrete)>, id: mir::ClassId) -> Option<ClassInfo> {
    let mut fields = HashMap::default();
    for (slot, (name, written)) in template.fields.iter().enumerate() {
        fields.insert(name.clone(), (slot, written.with(&arguments)?.kind()));
    }
    let cases = template.cases.iter().enumerate().map(|(index, (name, _))| (name.clone(), index)).collect();

    Some(ClassInfo {
        id,
        kind: template.kind,
        cases,
        fields,
        arguments,
        statics: None,
        constants: Vec::new(),
        iterator: None,
    })
}

/// What `method` takes and gives with `arguments` for the type parameters it reads.
fn signature(method: &DeclaredMethod, arguments: Vec<(Vec<u8>, Concrete)>, id: mir::FunctionId) -> Option<Signature> {
    let mut parameters = method
        .parameters
        .iter()
        .map(|written| written.with(&arguments).map(|parameter| parameter.kind()))
        .collect::<Option<Vec<_>>>()?;
    let by_ref = parameters.first_mut().filter(|_| method.by_ref).map(|held| std::mem::replace(held, Type::Object));
    let variadic = match method.parameters.last() {
        Some(last) if method.variadic => match last.with(&arguments)? {
            Concrete::List(element) => Some(element.slot()),
            _ => return None,
        },
        _ => None,
    };
    let returns = match &method.returns {
        Some(written) => Some(written.with(&arguments)?),
        None => None,
    };
    let gives = match &returns {
        Some(Concrete::Async(gives)) if method.is_async => Some(gives.as_deref().map(Concrete::kind)),
        _ => None,
    };
    let yields = match &returns {
        Some(Concrete::Iterable(element)) if method.yields => Some(element.kind()),
        _ => None,
    };
    let any_items =
        matches!(&returns, Some(Concrete::Iterable(element)) if matches!(**element, Concrete::Value(Type::Mixed)));
    let returns = returns.as_ref().map(Concrete::kind);

    Some(Signature {
        id,
        parameters,
        by_ref,
        returns,
        gives,
        yields,
        any_items,
        variadic,
        optional: method.optional.clone(),
        is_static: method.is_static,
        arguments,
    })
}

/// A binding of a service that a module of the program writes, spec section 32.
#[derive(Debug, Clone)]
pub struct Bound {
    /// The type it binds.
    service: Written,
    /// The one class it serves, in lowercase, when it says `for`.
    target: Option<Vec<u8>>,
    /// The `SHARP_ENV` that picks its module, for an environment module.
    environment: Option<Vec<u8>>,
    /// The test file that declares its module, whose tests it serves.
    test: Option<Vec<u8>>,
    /// What it builds the service from, or why the native compiler builds none from it.
    value: Result<Value, &'static str>,
    lifetime: Lifetime,
    /// Whether the standard library's module writes it, which an app's binding of the service replaces.
    library: bool,
}

/// What a binding builds its service from.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    /// A class, in lowercase.
    Class(Vec<u8>),
    /// The classes of a `List` service, each in lowercase.
    List(Vec<Vec<u8>>),
    /// The expression the codebase names, which takes these services, and the class it makes when it is a `new`.
    Expression(Vec<u8>, Vec<Written>, Option<Vec<u8>>),
}

/// The bindings of the modules the checked file declares, a test module's left out.
///
/// # Errors
///
/// Returns the first type of a binding's parameter that is not compiled yet.
pub fn bindings(
    checked: &CheckedProgram<'_>,
    codebase: &CodebaseMetadata,
    tests: bool,
) -> Result<Vec<Bound>, Unsupported> {
    let front = Front {
        checked,
        codebase,
        used: RefCell::default(),
        tests,
        changing: HashSet::default(),
        received: HashSet::default(),
        effects: None,
        any_items: Cell::default(),
        plain: RefCell::default(),
        late_self: RefCell::default(),
    };
    let mut bindings = Vec::new();
    for (kind, binding, written) in front.module_bindings() {
        let value = match &binding.value {
            BindingValueMetadata::Class(class, _) => Ok(Value::Class(class.as_bytes().to_ascii_lowercase())),
            BindingValueMetadata::Classes(classes) => {
                Ok(Value::List(classes.iter().map(|(class, _)| class.as_bytes().to_ascii_lowercase()).collect()))
            }
            BindingValueMetadata::Expression(name) => {
                let mut parameters = Vec::new();
                for parameter in written.parameter_list.iter().flat_map(|list| list.parameters.iter()) {
                    let Some(hint) = &parameter.hint else {
                        return front.refuse(written, "A binding's parameter with no type");
                    };
                    parameters.push(front.written(hint, &[])?);
                }

                let made = match &written.value {
                    BindingValue::Expression(value) => match value.unparenthesized() {
                        Expression::Instantiation(made) => match made.class.unparenthesized() {
                            Expression::Identifier(name) => Some(checked.names().get(name).to_ascii_lowercase()),
                            _ => None,
                        },
                        _ => None,
                    },
                    _ => None,
                };

                Ok(Value::Expression(name.as_bytes().to_vec(), parameters, made))
            }
        };
        let service = front.written(&written.service, &[])?;
        let target = binding.target.map(|target| target.as_bytes().to_ascii_lowercase());
        let environment = match kind {
            ModuleKind::Environment(name) => Some(name.as_bytes().to_vec()),
            _ => None,
        };
        let library = checked.file().is_standard_library;
        let test = (kind == ModuleKind::Test).then(|| checked.file().name.to_vec());
        bindings.push(Bound { service, target, environment, test, value, lifetime: binding.lifetime, library });
    }

    Ok(bindings)
}

/// The singletons of a web app: each thread that answers requests keeps its own, in the one object of a class.
struct Kept {
    class: mir::ClassId,
    fields: Vec<Type>,
    /// The field of each singleton binding, by its place in the bindings.
    of: HashMap<usize, usize>,
    /// The field of each `Disposable` element of a list, by the list's field and the element's place in it.
    elements: HashMap<(usize, usize), usize>,
    /// Each `Disposable` one, with its `dispose`, in the order they are built.
    disposed: Vec<(usize, mir::FunctionId)>,
}

impl Kept {
    fn field(&mut self, kind: Type) -> usize {
        self.fields.push(kind);
        self.fields.len() - 1
    }

    fn read(&self, field: usize) -> mir::Expression {
        mir::Expression::Field(Box::new(mir::Expression::Statics(self.class)), self.class, field)
    }

    fn write(&self, field: usize, value: mir::Expression) -> mir::Expression {
        let object = Box::new(mir::Expression::Statics(self.class));

        mir::Expression::SetField(object, self.class, field, Box::new(value))
    }
}

/// Runs `body`, then each dispose, newest first, also after a throw, and only of what was built.
fn disposing(mut body: Vec<mir::Statement>, disposed: Vec<(mir::Expression, mir::FunctionId)>) -> Vec<mir::Statement> {
    for (held, dispose) in disposed.into_iter().rev() {
        let missing = mir::Expression::IsNull(Box::new(held.clone()));
        let disposing = mir::Statement::If {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(missing)),
            then: vec![mir::Statement::Evaluate(mir::Expression::Call(dispose, vec![held]))],
            otherwise: Vec::new(),
        };
        body = vec![mir::Statement::Try { body, catches: Vec::new(), finally: vec![disposing] }];
    }

    body
}

/// Builds the services the program's class takes, and theirs, as the container does. In a console program a
/// `singleton` is one object, and so is a `scoped` service, whose scope is the run. In a web app the scope is the
/// request, and a `singleton` lives as long as the thread that answers it.
struct Container<'tables> {
    bindings: &'tables [Bound],
    templates: &'tables HashMap<Vec<u8>, Declared>,
    interfaces: &'tables HashMap<Vec<u8>, Declared>,
    signatures: &'tables Signatures,
    classes: &'tables HashMap<Instance, Arc<ClassInfo>>,
    /// A web app's singletons.
    kept: Option<&'tables mut Kept>,
    /// Whether this builds the singletons alone, as a web app's thread does when it starts.
    starting: bool,
    /// The field of the singleton list being built.
    keeping: Option<usize>,
    /// The locals of the function that builds them.
    locals: Vec<Type>,
    /// The local that holds the service of each binding, by its place in `bindings`, and whether every path through
    /// the code so far has built it.
    built: HashMap<usize, (mir::Local, bool)>,
    /// How many environment choices enclose the code being written.
    choices: usize,
    /// Each `Disposable` service the run keeps, with its `dispose`, in the order they are built.
    disposed: Vec<(mir::Local, mir::FunctionId)>,
    /// The test file whose test is being built for.
    test: Option<Vec<u8>>,
    /// The function of each binding's expression that builds a service, numbered from `next`.
    expressions: &'tables mut HashMap<Vec<u8>, mir::FunctionId>,
    next: &'tables mut usize,
}

impl Container<'_> {
    /// An object of the class, built with the services its constructor takes.
    fn object(&mut self, instance: &Instance) -> Result<mir::Expression, String> {
        let name = String::from_utf8_lossy(&instance.class);
        let constructor = (instance.clone(), CONSTRUCTOR.to_vec(), Vec::new());
        let (Some(info), Some(signature)) = (self.classes.get(instance), self.signatures.get(&constructor)) else {
            return Err(format!("A service of the class `{name}` is not compiled yet."));
        };
        let (class, constructor) = (info.id, signature.id);

        Ok(mir::Expression::New(class, constructor, self.arguments(instance)?))
    }

    /// The services that the constructor of the class takes.
    fn arguments(&mut self, instance: &Instance) -> Result<Vec<mir::Expression>, String> {
        let name = String::from_utf8_lossy(&instance.class);
        let constructor = (instance.clone(), CONSTRUCTOR.to_vec(), Vec::new());
        let (Some(signature), Some(template)) =
            (self.signatures.get(&constructor), self.templates.get(&instance.class))
        else {
            return Err(format!("A service of the class `{name}` is not compiled yet."));
        };
        let parameters = template
            .methods
            .iter()
            .find(|method| method.name == CONSTRUCTOR)
            .map(|method| method.parameters.clone())
            .unwrap_or_default();
        if parameters.len() != signature.parameters.len() {
            return Err(format!("The constructor `{name}` takes from its base is not compiled for a service yet."));
        }
        let mut arguments = Vec::with_capacity(parameters.len());
        for parameter in &parameters {
            arguments.push(self.service(Some(&instance.class), parameter)?);
        }

        Ok(arguments)
    }

    /// Builds the singletons that a service of the value takes, and gives no service.
    fn singletons_of(&mut self, value: &Value) -> Result<mir::Expression, String> {
        let mut taken = Vec::new();
        match value {
            Value::Class(class) => {
                taken = self.arguments(&Instance { class: class.clone(), arguments: Vec::new() })?;
            }
            Value::List(classes) => {
                for class in classes {
                    taken.extend(self.arguments(&Instance { class: class.clone(), arguments: Vec::new() })?);
                }
            }
            Value::Expression(_, parameters, _) => {
                for parameter in parameters {
                    taken.push(self.service(None, parameter)?);
                }
            }
        }
        let nothing = mir::Expression::Null(Type::Object);

        Ok(taken.into_iter().rfold(nothing, |rest, first| mir::Expression::Then(Box::new(first), Box::new(rest))))
    }

    /// The service that the constructor of `requester`, or else a binding's expression, takes as `parameter`: of the
    /// environment module `SHARP_ENV` picks, or else of the base module.
    fn service(&mut self, requester: Option<&[u8]>, parameter: &Written) -> Result<mir::Expression, String> {
        let consumer = requester.map_or("A binding".into(), String::from_utf8_lossy);
        let taken = match parameter {
            Written::Class(class, _) => String::from_utf8_lossy(class).into_owned(),
            Written::List(element) => match &**element {
                Written::Class(class, _) => format!("List<{}>", String::from_utf8_lossy(class)),
                _ => "List".to_owned(),
            },
            _ => return Err(format!("`{consumer}` takes a parameter that is no class, which is not compiled yet.")),
        };
        let bindings = self.bindings;
        let mut candidates: Vec<usize> = (0..bindings.len())
            .filter(|&index| {
                let bound = &bindings[index];
                bound.service == *parameter
                    && bound.target.as_deref().is_none_or(|target| requester == Some(target))
                    && bound.test.as_deref().is_none_or(|file| self.test.as_deref() == Some(file))
            })
            .collect();
        // A test's services are its test module's over the base modules, with no environment module.
        if self.test.is_some() {
            candidates.retain(|&index| bindings[index].environment.is_none());
        }
        if candidates.iter().any(|&index| bindings[index].test.is_some()) {
            candidates.retain(|&index| bindings[index].test.is_some());
        }
        let own = candidates.iter().any(|&index| !bindings[index].library);
        candidates.retain(|&index| bindings[index].library != own);
        // Of one module, a binding for the class wins over one for any class.
        let pick = |environment: Option<&[u8]>| {
            let of = candidates.iter().copied().filter(|&index| bindings[index].environment.as_deref() == environment);
            let targeted = of.clone().any(|index| bindings[index].target.is_some());
            let mut of = of.filter(|&index| bindings[index].target.is_some() == targeted);
            let first = of.next()?;
            let differs = |index: usize| {
                bindings[index].value != bindings[first].value || bindings[index].lifetime != bindings[first].lifetime
            };

            Some(if of.any(differs) { Err(()) } else { Ok(first) })
        };
        let twice = |()| format!("A `{taken}` that two modules bind is not compiled yet.");
        let base = pick(None).ok_or_else(|| format!("`{consumer}` takes a `{taken}` that no module binds."))?;
        let environments: BTreeSet<&[u8]> =
            candidates.iter().filter_map(|&index| bindings[index].environment.as_deref()).collect();
        self.choices += usize::from(!environments.is_empty());
        let mut service = self.of_binding(base.map_err(twice)?, parameter, &taken)?;
        for &environment in &environments {
            let Some(chosen) = pick(Some(environment)) else {
                continue;
            };
            let chosen = self.of_binding(chosen.map_err(twice)?, parameter, &taken)?;
            let name = mir::Expression::Text(environment.to_vec());
            let named = mir::Expression::Runtime("sharp_is_environment", Type::Bool, vec![name]);
            service = mir::Expression::Conditional(Box::new(named), Box::new(chosen), Box::new(service));
        }
        self.choices -= usize::from(!environments.is_empty());

        Ok(service)
    }

    /// The service of the binding at `index`, built when its lifetime says.
    fn of_binding(&mut self, index: usize, parameter: &Written, taken: &str) -> Result<mir::Expression, String> {
        let binding = &self.bindings[index];
        let value = binding.value.as_ref().map_err(|construct| format!("{construct} is not compiled yet."))?;
        let class = match (value, parameter) {
            (Value::Class(class), _) => Some(class),
            (Value::Expression(_, _, Some(made)), _) => Some(made),
            (Value::Expression(..), Written::Class(service, _)) => Some(service),
            (Value::Expression(..), _) => {
                return Err(format!("A binding that gives a `{taken}` by an expression is not compiled yet."));
            }
            (Value::List(_), _) => None,
        };
        let disposes = class.is_some_and(|class| self.disposes(class));
        let may_dispose = |service: &Vec<u8>| {
            self.templates.keys().any(|made| inheritance::is_a(self.templates, made, service) && self.disposes(made))
        };
        if matches!(value, Value::Expression(..)) && !disposes && class.is_some_and(may_dispose) {
            return Err(format!("A binding that may give a `Disposable` `{taken}` is not compiled yet."));
        }
        if self.kept.is_some() && binding.lifetime == Lifetime::Singleton {
            let kind = match value {
                Value::List(_) => Type::List(mir::Element::Counted),
                Value::Class(_) | Value::Expression(..) => Type::Object,
            };
            return self.singleton(index, value, kind, class.filter(|_| disposes).map(Vec::as_slice));
        }
        if self.starting {
            return self.singletons_of(value);
        }
        // The class that takes a `transient` service owns it, and disposes it.
        if binding.lifetime == Lifetime::Transient {
            return self.build(value, false);
        }
        let (local, built) = match self.built.get(&index) {
            Some(&found) => found,
            None => (self.local(), false),
        };
        if built {
            return Ok(mir::Expression::Local(local));
        }
        let certain = self.choices == 0;
        let reached = self.built.insert(index, (local, certain)).is_some();
        let object = mir::Expression::Assign(local, Box::new(self.build(value, true)?));
        // Noted once the services it needs are, so each is disposed before them.
        if let Some(class) = class.filter(|_| disposes && !reached) {
            self.dispose_at_end(local, class)?;
        }
        if certain && !reached {
            return Ok(object);
        }
        // An earlier choice may or may not have built it.
        let missing = mir::Expression::IsNull(Box::new(mir::Expression::Local(local)));

        Ok(mir::Expression::Conditional(Box::new(missing), Box::new(object), Box::new(mir::Expression::Local(local))))
    }

    /// A web app's singleton of the binding at `index`, which the first that takes it builds.
    fn singleton(
        &mut self,
        index: usize,
        value: &Value,
        kind: Type,
        disposed: Option<&[u8]>,
    ) -> Result<mir::Expression, String> {
        let kept = self.kept.as_mut().ok_or("A console program keeps no singleton by the thread.")?;
        let found = kept.of.get(&index).copied();
        let field = found.unwrap_or_else(|| kept.field(kind));
        kept.of.insert(index, field);
        // What it takes is built with it, also where only singletons are.
        let starting = std::mem::replace(&mut self.starting, false);
        let keeping = self.keeping.replace(field);
        let object = self.build(value, true);
        self.keeping = keeping;
        self.starting = starting;
        let object = object?;
        let dispose = match disposed {
            Some(class) if found.is_none() => Some(self.dispose_of(class)?),
            _ => None,
        };
        let kept = self.kept.as_mut().ok_or("A console program keeps no singleton by the thread.")?;
        // Noted once the services it needs are, so each is disposed before them.
        kept.disposed.extend(dispose.map(|dispose| (field, dispose)));
        let missing = mir::Expression::IsNull(Box::new(kept.read(field)));
        let built = Box::new(kept.write(field, object));

        Ok(mir::Expression::Conditional(Box::new(missing), built, Box::new(kept.read(field))))
    }

    /// Keeps a `Disposable` element of a singleton list in a field of its own, which its thread disposes.
    fn kept_element(
        &mut self,
        place: (usize, usize),
        class: &[u8],
        element: mir::Expression,
    ) -> Result<mir::Expression, String> {
        let dispose = self.dispose_of(class)?;
        let kept = self.kept.as_mut().ok_or("A console program keeps no singleton by the thread.")?;
        let field = match kept.elements.get(&place) {
            Some(&field) => field,
            None => {
                let field = kept.field(Type::Object);
                kept.elements.insert(place, field);
                kept.disposed.push((field, dispose));

                field
            }
        };

        Ok(kept.write(field, element))
    }

    fn local(&mut self) -> mir::Local {
        let local = mir::Local(self.locals.len());
        self.locals.push(Type::Object);

        local
    }

    /// Notes that the run disposes the object of the class that `local` holds when it ends.
    fn dispose_at_end(&mut self, local: mir::Local, class: &[u8]) -> Result<(), String> {
        let dispose = self.dispose_of(class)?;
        self.disposed.push((local, dispose));

        Ok(())
    }

    fn dispose_of(&self, class: &[u8]) -> Result<mir::FunctionId, String> {
        let instance = Instance { class: class.to_vec(), arguments: Vec::new() };
        let dispose = inheritance::implementation(self.templates, self.signatures, &instance, b"dispose")
            .ok_or_else(|| format!("The `dispose` of `{}` is not compiled yet.", String::from_utf8_lossy(class)))?;

        Ok(dispose.id)
    }

    /// Whether the class, or one above it, implements `Disposable`, by itself or by an interface that extends it.
    fn disposes(&self, class: &[u8]) -> bool {
        inheritance::lineage(self.templates, class)
            .iter()
            .flat_map(|class| closure(self.interfaces, &class.implements, &[]))
            .any(|interface| interface.class == DISPOSABLE)
    }

    /// A new service from a binding's value.
    fn build(&mut self, value: &Value, kept: bool) -> Result<mir::Expression, String> {
        match value {
            Value::List(classes) => {
                let keeping = self.keeping.take();
                let mut elements = Vec::with_capacity(classes.len());
                for (place, class) in classes.iter().enumerate() {
                    let mut element = self.object(&Instance { class: class.clone(), arguments: Vec::new() })?;
                    if kept && self.disposes(class) {
                        element = match keeping {
                            Some(list) => self.kept_element((list, place), class, element)?,
                            None => {
                                let local = self.local();
                                self.dispose_at_end(local, class)?;
                                mir::Expression::Assign(local, Box::new(element))
                            }
                        };
                    }
                    elements.push(element);
                }

                Ok(mir::Expression::List(mir::Element::Counted, elements))
            }
            Value::Class(class) => self.object(&Instance { class: class.clone(), arguments: Vec::new() }),
            Value::Expression(name, parameters, _) => {
                let mut arguments = Vec::with_capacity(parameters.len());
                for parameter in parameters {
                    arguments.push(self.service(None, parameter)?);
                }
                let function = *self.expressions.entry(name.clone()).or_insert_with(|| {
                    let number = mir::FunctionId(*self.next);
                    *self.next += 1;

                    number
                });

                Ok(mir::Expression::Call(function, arguments))
            }
        }
    }
}

impl Tables {
    /// Numbers the classes of every file and their methods, in the order of their names: each generic class and
    /// method once for each set of type arguments in `used`.
    ///
    /// # Errors
    ///
    /// Returns a message when a declaration names a type that is no class of the program, or when [`PROGRAM`]
    /// declares no `main` method that takes nothing and gives an `ExitCode`, an `int` or nothing.
    pub fn new(
        declared: Vec<Declared>,
        used: &BTreeSet<Specialization>,
        program: Option<&str>,
        records: Option<&str>,
        bindings: &[Bound],
        tests: bool,
        plain: HashMap<Vec<u8>, Plain>,
    ) -> Result<Self, String> {
        let unknown = |name: &[u8]| format!("The type of `{}` is not compiled yet.", String::from_utf8_lossy(name));
        let (interfaces, declared): (Vec<Declared>, Vec<Declared>) =
            declared.into_iter().partition(|class| class.is_interface);
        let interfaces: HashMap<Vec<u8>, Declared> =
            interfaces.into_iter().map(|interface| (interface.key.clone(), interface)).collect();
        let mut templates: HashMap<Vec<u8>, Declared> =
            declared.into_iter().map(|class| (class.key.clone(), class)).collect();
        // The fields of a class of plain PHP come first in each class that extends it, as its own code reads them.
        for template in templates.values_mut() {
            let found = template.implements.iter().find_map(|(base, _)| plain.get(base));
            if let Some(found) = found {
                let named = found
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(at, kind)| (format!("#plain{at}").into_bytes(), Written::Value(*kind)));
                template.fields.splice(0..0, named);
            }
        }
        inheritance::flatten(&mut templates)?;
        let mut instances: BTreeSet<Instance> = templates
            .values()
            .filter(|template| template.type_parameters.is_empty())
            .map(|template| Instance { class: template.key.clone(), arguments: Vec::new() })
            .collect();
        // What ends a program may read the `Result` its `main` gives, which no code need name.
        for method in templates.values().flat_map(|template| &template.methods) {
            if method.name == PROGRAM_ENTRY.as_bytes()
                && let Some(Concrete::Object(result)) =
                    result_of(method.returns.as_ref()).and_then(|returns| returns.with(&[]))
            {
                instances.extend(RESULT_CASES.map(|case| Instance { class: case.to_vec(), ..result.clone() }));
            }
        }
        instances.extend(used.iter().filter_map(|specialization| match &specialization.0 {
            Use::Class(instance) if !interfaces.contains_key(&instance.class) => Some(instance.clone()),
            Use::Named(_)
            | Use::MakesGeneric
            | Use::ReadsInitials
            | Use::IncludesFiles
            | Use::Class(_)
            | Use::Method(..) => None,
        }));
        // Each interface with a type for each of its type parameters that a class implements, or that the code calls,
        // has a slot for each of its methods.
        let mut implemented: BTreeSet<Instance> = interfaces
            .values()
            .filter(|interface| interface.type_parameters.is_empty())
            .flat_map(|interface| {
                with_parents(&interfaces, &Instance { class: interface.key.clone(), arguments: Vec::new() })
            })
            .collect();
        for specialization in used {
            if let Use::Class(instance) = &specialization.0
                && interfaces.contains_key(&instance.class)
            {
                implemented.extend(with_parents(&interfaces, instance));
            }
        }
        for instance in &instances {
            if let Some(template) = templates.get(&instance.class)
                && let Some(arguments) = bound(&template.type_parameters, &instance.arguments)
            {
                implemented.extend(closure(&interfaces, &template.implements, &arguments));
            }
        }
        implemented.retain(|instance| interfaces.contains_key(&instance.class));
        let mut slots = HashMap::default();
        for instance in &implemented {
            let Some(interface) = interfaces.get(&instance.class) else {
                continue;
            };
            let arguments =
                bound(&interface.type_parameters, &instance.arguments).ok_or_else(|| unknown(&interface.name))?;
            for method in &interface.methods {
                let taken = signature(method, arguments.clone(), mir::FunctionId(0));
                let taken = taken.ok_or_else(|| unknown(&method.name))?;
                let slot = Slot { index: slots.len(), parameters: taken.parameters, returns: taken.returns };
                slots.insert((instance.clone(), method.name.clone()), slot);
            }
        }
        inheritance::slots(&templates, &mut slots)?;
        // A class's table holds the methods of those above it, so those are numbered first.
        let mut instances: Vec<Instance> = instances.into_iter().collect();
        instances.sort_by_key(|instance| inheritance::lineage(&templates, &instance.class).len());

        let mut classes = HashMap::default();
        let mut layouts = Vec::new();
        let mut signatures = HashMap::default();
        let mut structs = Vec::new();
        let mut holds = Vec::new();
        let mut equality_functions = Vec::new();
        let mut entry_point = None;
        let mut other_points = Vec::new();
        let mut front_point = None;
        let mut tested = Vec::new();
        let mut next = 0;
        let mut expressions = HashMap::default();
        let count = instances.len();
        let mut statics_layouts = Vec::new();
        // A service's class is made by the container and no call, so its constructor always compiles, as does that of
        // the request's feature, which the start of each request makes.
        let served: BTreeSet<&[u8]> = bindings
            .iter()
            .flat_map(|bound| match &bound.value {
                Ok(Value::Class(class)) => std::slice::from_ref(class),
                Ok(Value::List(classes)) => classes.as_slice(),
                Ok(Value::Expression(..)) | Err(_) => &[],
            })
            .map(Vec::as_slice)
            .chain([web::FEATURE.as_bytes()])
            .collect();
        let entry = program.unwrap_or_else(|| web::entry(templates.values().map(|template| template.file.as_slice())));
        let others = program.is_none() && !tests && entry == PROGRAM;
        // Each body an interface gives is one function, which every class that leaves it in place runs.
        for instance in &implemented {
            let Some(interface) = interfaces.get(&instance.class) else {
                continue;
            };
            let arguments =
                bound(&interface.type_parameters, &instance.arguments).ok_or_else(|| unknown(&interface.name))?;
            for name in &interface.defaults {
                let method = interface.methods.iter().find(|method| method.name == *name);
                let taken = method.and_then(|method| signature(method, arguments.clone(), mir::FunctionId(next)));
                let taken = taken.ok_or_else(|| unknown(name))?;
                signatures.insert((instance.clone(), name.clone(), Vec::new()), Arc::new(taken));
                next += 1;
            }
        }
        let mut ordered: Vec<_> = slots.iter().collect();
        ordered.sort_by_key(|(_, slot)| slot.index);
        // The slots a case of an enum with data fills with its enum's methods, once every method has its signature.
        let mut inherited: Vec<(usize, usize, Instance, Vec<u8>)> = Vec::new();
        let mut widened: Vec<Widened> = Vec::new();
        let facts = facts::records(&templates, &interfaces, instances.iter().chain(&implemented));
        for (index, instance) in instances.into_iter().enumerate() {
            let template = templates.get(&instance.class).ok_or_else(|| unknown(&instance.class))?;
            let id = mir::ClassId(index);
            let arguments =
                bound(&template.type_parameters, &instance.arguments).ok_or_else(|| unknown(&template.name))?;
            let mut info = class_info(template, arguments.clone(), id).ok_or_else(|| unknown(&template.name))?;
            let held: Vec<Concrete> = template
                .fields
                .iter()
                .map(|(name, written)| written.with(&arguments).ok_or_else(|| unknown(name)))
                .collect::<Result<_, _>>()?;
            let shared: Vec<Concrete> = template
                .statics
                .iter()
                .map(|(name, written)| written.with(&arguments).ok_or_else(|| unknown(name)))
                .collect::<Result<_, _>>()?;
            for field in held.iter().chain(&shared) {
                if let Concrete::Object(held) = field
                    && !templates.contains_key(&held.class)
                    && !interfaces.contains_key(&held.class)
                {
                    return Err(unknown(&held.class));
                }
            }
            // The engine declares `Disposable` and `JsonSerializable`, so no file of the program does.
            let built_in = |base: &[u8]| {
                base == DISPOSABLE
                    || base == JSON_SERIALIZABLE
                    || interfaces.contains_key(base)
                    || plain.contains_key(base)
            };
            if let Some(base) = template.implements.iter().find(|(base, _)| !built_in(base)) {
                return Err(format!(
                    "`{}` extends `{}`, and inheriting from a class is not compiled yet.",
                    String::from_utf8_lossy(&template.key),
                    String::from_utf8_lossy(&base.0)
                ));
            }
            let fields: Vec<mir::Type> = held.iter().map(Concrete::kind).collect();
            // A case that carries data is made by its constructor, so it is no static object.
            let made = template.kind == Kind::Union && template.methods.iter().any(|method| method.name == CONSTRUCTOR);
            let cases = if made {
                Vec::new()
            } else {
                let held = |(name, value): &(Vec<u8>, Option<mir::CaseValue>)| {
                    let name = (template.kind == Kind::Enum).then(|| mir::CaseValue::Text(name.clone()));

                    value.iter().chain(&template.value).cloned().chain(name).collect()
                };
                template.cases.iter().map(held).collect()
            };
            let found = Concrete::Object(instance.clone());
            let late = unset_fields(&templates, template, &fields)?;
            let properties = named_fields(template, &fields, &held, &templates, &interfaces);
            let lineage = inheritance::lineage(&templates, &template.key).into_iter().skip(1);
            let mut layout = mir::Class {
                late,
                json: None,
                writes: None,
                keyed: None,
                value: type_of::type_text(&templates, &interfaces, &found),
                name: template.name.clone(),
                fields,
                methods: vec![None; slots.len()],
                cases,
                exception: template.exception,
                cyclic: false,
                shared: false,
                destructs: false,
                numbered: false,
                properties,
                inherited: Vec::new(),
                parent: Vec::new(),
                above: lineage.map(|above| above.name.clone()).collect(),
                interface: false,
                case_of: None,
                restricted: Vec::new(),
                signatures: Vec::new(),
                uses: Vec::new(),
            };
            // Plain PHP asks what a class is by name: each class above it and each interface it implements.
            let mut above: Vec<Vec<u8>> = Vec::new();
            for class in inheritance::lineage(&templates, &instance.class) {
                let held = if class.key == template.key { arguments.as_slice() } else { &[] };
                if class.key != template.key {
                    above.push(type_of::spelled(&templates, &interfaces, &class.key));
                }
                for implemented in closure(&interfaces, &class.implements, held) {
                    if interfaces.contains_key(&implemented.class) {
                        above.push(type_of::spelled(&templates, &interfaces, &implemented.class));
                    }
                }
                // A class that is an `Iterable` is the `Traversable` plain PHP loops over.
                if class.iterates.is_some() {
                    above.push(b"Traversable".to_vec());
                }
            }
            above.sort_unstable();
            above.dedup();
            layout.above = above;
            holds.push(held.clone());
            if template.kind == Kind::Struct {
                // A `lazy` property's value is one `==` leaves out: it follows from the other fields, and only one
                // of two equal values may have read it.
                let lazy: Vec<Vec<u8>> = template
                    .fields
                    .iter()
                    .filter_map(|(name, _)| name.strip_suffix(LAZY))
                    .flat_map(|name| [storage(name, true), lazy_flag(name)])
                    .collect();
                let compared = template.fields.iter().map(|(name, _)| !lazy.contains(name));
                let held = held.into_iter().zip(compared).enumerate();
                let held = held.filter_map(|(index, (field, compared))| compared.then_some((index, field))).collect();
                structs.push((instance.clone(), id, template.name.clone(), held));
            }

            let mut methods: Vec<&DeclaredMethod> = template.methods.iter().collect();
            methods.sort_by(|left, right| left.name.cmp(&right.name));
            let mut constructor = None;
            let mut main = None;
            let mut other_main = None;
            let mut front_main = None;
            // A console project's other files that declare a program run by the file's path, as `sharp run` is given one.
            let other = others && template.file != entry.as_bytes() && is_other_program(&template.file);
            for method in methods {
                if method.is_abstract {
                    continue;
                }
                let service = method.name == CONSTRUCTOR && served.contains(template.key.as_slice());
                // The class the program starts in runs though no code calls it, as one of the standard library may, and a
                // file the program includes may call any method.
                let starts = template.file == entry.as_bytes() || other || includes_files(used);
                let copies: Vec<Vec<Concrete>> =
                    if method.type_parameters.is_empty() && (!method.when_used || service || starts) {
                        vec![Vec::new()]
                    } else {
                        used.iter()
                            .filter_map(|specialization| match &specialization.0 {
                                Use::Method(class, name, types) if *class == instance && *name == method.name => {
                                    Some(types.clone())
                                }
                                _ => None,
                            })
                            .collect()
                    };
                for types in copies {
                    let mut arguments = arguments.clone();
                    arguments.extend(bound(&method.type_parameters, &types).ok_or_else(|| unknown(&method.name))?);
                    let function = mir::FunctionId(next);
                    next += 1;
                    let mut taken = signature(method, arguments, function).ok_or_else(|| unknown(&method.name))?;
                    taken.optional = constants::late(&templates, &instance.class, taken.optional);
                    if method.name == CONSTRUCTOR {
                        constructor = Some(function);
                        if let (true, [(_, Some(mir::CaseValue::Int(tag)))]) = (made, template.cases.as_slice()) {
                            let value = template.value.as_ref();
                            let written = carry(id, &template.name, *tag, value, &taken.parameters);
                            equality_functions.push((function, written));
                        }
                    }
                    let exits = gives_exit_code(method.returns.as_ref());
                    if template.file == entry.as_bytes()
                        && method.name == PROGRAM_ENTRY.as_bytes()
                        && (taken.parameters.is_empty() || entry == web::ENTRY)
                        && (exits || matches!(taken.gives.unwrap_or(taken.returns), None | Some(Type::Int)))
                    {
                        main = Some((function, taken.gives, taken.returns, method.is_static, exits));
                    }
                    if other
                        && method.name == PROGRAM_ENTRY.as_bytes()
                        && taken.parameters.is_empty()
                        && (exits || matches!(taken.gives.unwrap_or(taken.returns), None | Some(Type::Int)))
                    {
                        other_main = Some((function, taken.gives, taken.returns, method.is_static, exits));
                    }
                    // A test of a web project runs the app's front controller, which `TestServer` gives a context.
                    if tests
                        && template.file == web::ENTRY.as_bytes()
                        && method.name == PROGRAM_ENTRY.as_bytes()
                        && !exits
                    {
                        front_main = Some((function, taken.gives, taken.returns, method.is_static));
                    }
                    if tests && let Some(runs) = &method.test {
                        for argument in runs {
                            let mut given = Vec::new();
                            let mut label = String::new();
                            if let Some(argument) = argument {
                                let value = match taken.parameters.as_slice() {
                                    [kind] => argument.value(*kind, &classes),
                                    _ => None,
                                };
                                let Some(value) = value else {
                                    let name = String::from_utf8_lossy(&method.name);
                                    return Err(format!(
                                        "`{name}` takes a test's argument as another type, which is not compiled yet."
                                    ));
                                };
                                given.push(value);
                                label = argument.json();
                            }
                            let name = String::from_utf8_lossy(&method.name);
                            tested.push(TestMethod {
                                instance: instance.clone(),
                                class: template.name.clone(),
                                method: method.name.clone(),
                                file: template.file.clone(),
                                label: format!("{name}({label})").into_bytes(),
                                arguments: given,
                                function,
                                gives: taken.gives,
                            });
                        }
                    }
                    signatures.insert((instance.clone(), method.name.clone(), types), Arc::new(taken));
                }
            }
            // A static method of a class above that reads `Self` only to make an object runs once for this class too.
            if instance.arguments.is_empty() && !template.is_abstract {
                let mut above = template.base.as_ref().and_then(|base| templates.get(base));
                while let Some(class) = above {
                    for method in class.methods.iter().filter(|method| class.late_clones.contains(&method.name)) {
                        let key = (instance.clone(), method.name.clone(), Vec::new());
                        if !class.type_parameters.is_empty()
                            || template.methods.iter().any(|own| own.name == method.name)
                            || signatures.contains_key(&key)
                        {
                            continue;
                        }
                        let function = mir::FunctionId(next);
                        next += 1;
                        let mut taken = signature(method, Vec::new(), function).ok_or_else(|| unknown(&method.name))?;
                        taken.optional = constants::late(&templates, &instance.class, taken.optional);
                        signatures.insert(key, Arc::new(taken));
                    }
                    above = class.base.as_ref().and_then(|base| templates.get(base));
                }
            }
            if let (Some(main), Some(_)) = (main, constructor) {
                entry_point = Some((instance.clone(), main));
            }
            if let (Some(main), Some(_)) = (other_main, constructor) {
                other_points.push((template.file.clone(), instance.clone(), main));
            }
            if let (Some(main), Some(_)) = (front_main, constructor) {
                front_point = Some((instance.clone(), main));
            }
            let implemented = closure(&interfaces, &template.implements, &arguments);
            for ((interface, name), slot) in &ordered {
                if !implemented.contains(interface) && !inheritance::is_a(&templates, &template.key, &interface.class) {
                    continue;
                }
                // An interface's `==` is called as what it is, so no class fills a slot with it.
                if name == EQUALITY {
                    continue;
                }
                let found = inheritance::implementation(&templates, &signatures, &instance, name);
                if let Some(owner) = enum_of(&templates, &instance)
                    && templates
                        .get(&owner.class)
                        .is_some_and(|owner| owner.methods.iter().any(|held| held.name == *name))
                {
                    inherited.push((index, slot.index, owner, name.clone()));
                    continue;
                }
                let function = if let Some(method) = found {
                    // A method that gives a `List` or a `Map` where the slot's gives an `Iterable` runs through a function
                    // of its own, which gives the `Iterable`.
                    if slot.returns == Some(Type::Async)
                        && matches!(method.returns, Some(Type::List(_) | Type::Table { .. }))
                        && let Some((_, declared)) = inheritance::declaration(&templates, &instance.class, name)
                        && let Some(returns) = declared.returns.as_ref().and_then(|returns| returns.with(&[]))
                        && method.by_ref.is_none()
                    {
                        let receiver = (!method.is_static).then_some(Type::Object);
                        let taken = receiver.into_iter().chain(method.parameters.iter().copied()).collect();
                        let items = |declared: &HashMap<Vec<u8>, Declared>| {
                            inheritance::declaration(declared, &interface.class, name).is_some_and(|(_, method)| {
                                matches!(method.returns.as_ref().and_then(|returns| returns.with(&[])),
                                    Some(Concrete::Iterable(element)) if matches!(*element, Concrete::Value(Type::Mixed)))
                            })
                        };
                        let any = items(&interfaces) || items(&templates);
                        widened.push((index, slot.index, method.id, taken, returns, any));
                    }
                    method.id
                } else if let (Some((field, _)), Some(returns)) = (info.fields.get(name), slot.returns) {
                    let function = mir::FunctionId(next);
                    next += 1;
                    equality_functions.push((function, getter(id, &template.name, *field, returns)));
                    function
                } else if inheritance::leaves_abstract(&templates, &template.key, name) {
                    continue;
                } else {
                    let body = given_body(&interfaces, &signatures, &implemented, name);
                    let Some(body) = body else {
                        return Err(format!(
                            "`{}` declares no `{}`, and no one interface gives it a body.",
                            String::from_utf8_lossy(&template.key),
                            String::from_utf8_lossy(name)
                        ));
                    };
                    body.id
                };
                layout.methods[slot.index] = Some(function);
            }
            if template.type_parameters.is_empty() {
                for name in &template.named_constants {
                    let function = mir::FunctionId(next);
                    next += 1;
                    layout.inherited.push(([b"const$".as_slice(), name].concat(), function));
                    info.constants.push((name.clone(), function));
                }
            }
            if template.iterates.is_some() {
                let function = mir::FunctionId(next);
                next += 1;
                layout.inherited.push((b"getIterator".to_vec(), function));
                layout.signatures.push((function, Vec::new()));
                info.iterator = Some(function);
            }
            if !shared.is_empty() {
                // The ready flag, `STARTED` and `FAILURE`.
                let mut kinds = vec![Type::Bool, Type::Bool, Type::Text];
                let mut fields = HashMap::default();
                for ((name, _), held) in template.statics.iter().zip(&shared) {
                    fields.insert(name.clone(), (kinds.len(), held.kind()));
                    kinds.push(held.kind());
                }
                // A throw in a first value leaves its static unset, and each after it whose first value runs as code.
                // With a static constructor, every later use throws instead.
                let mut late = Vec::new();
                if !template.static_constructor {
                    let class = String::from_utf8_lossy(&template.name).replace('.', "\\");
                    // The engine gives a generic class's statics its own error.
                    let exception = if template.type_parameters.is_empty() {
                        mir::Exception::Error
                    } else {
                        mir::Exception::InvalidOperation
                    };
                    for name in &template.code_statics {
                        let (index, _) = fields[name];
                        let name = String::from_utf8_lossy(name);
                        let message = format!(
                            "Typed static property {class}::${name} must not be accessed before initialization"
                        );
                        let by_reference = Some(format!(
                            "Cannot access uninitialized non-nullable property {class}::${name} by reference"
                        ));
                        late.push(mir::Unset {
                            field: index,
                            flag: Some(kinds.len()),
                            exception,
                            message,
                            by_reference,
                        });
                        kinds.push(Type::Bool);
                    }
                }
                let class = mir::ClassId(count + statics_layouts.len());
                let function = mir::FunctionId(next);
                next += 1;
                let constructor = template.static_constructor.then_some(mir::FunctionId(next));
                next += usize::from(template.static_constructor);
                statics_layouts.push(mir::Class {
                    late,
                    json: None,
                    writes: None,
                    keyed: None,
                    value: None,
                    name: [template.name.as_slice(), b"::statics"].concat(),
                    fields: kinds,
                    methods: vec![None; slots.len()],
                    cases: vec![Vec::new()],
                    exception: None,
                    cyclic: false,
                    shared: true,
                    destructs: false,
                    numbered: false,
                    properties: Vec::new(),
                    inherited: Vec::new(),
                    parent: Vec::new(),
                    above: Vec::new(),
                    interface: false,
                    case_of: None,
                    restricted: Vec::new(),
                    signatures: Vec::new(),
                    uses: Vec::new(),
                });
                let mut reads = Vec::new();
                let mut simple: Vec<_> = fields.iter().collect();
                simple.sort_by_key(|(_, (index, _))| *index);
                for (name, (_, kind)) in simple {
                    if matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Text | Type::Mixed | Type::Object) {
                        let read = mir::FunctionId(next);
                        next += 1;
                        layout.inherited.push(([b"static$".as_slice(), name].concat(), read));
                        reads.push((name.clone(), read));
                    }
                }
                info.statics = Some(Statics { class, function, constructor, fields, reads });
            }
            layouts.push(layout);
            classes.insert(instance, Arc::new(info));
        }
        let mut enums: HashMap<Instance, usize> = HashMap::default();
        for (instance, info) in &classes {
            if let Some(of) = enum_of(&templates, instance) {
                let number = enums.len();
                layouts[info.id.0].case_of = Some(*enums.entry(of).or_insert(number));
            }
        }
        // What `Json.encode` writes is read once every method has its signature, since a `get` body may be what it reads.
        for (instance, info) in &classes {
            let Some(template) = templates.get(&instance.class) else {
                continue;
            };
            let mut reads = |name: &Vec<u8>| {
                if let Some((slot, _)) = info.fields.get(name) {
                    let held = template.fields.get(*slot)?.1.with(&info.arguments)?;

                    return Some(mir::JsonRead::Slot(*slot, any::any_shape(&held)?));
                }
                let method = inheritance::implementation(&templates, &signatures, instance, name)?;
                let declared = template.methods.iter().find(|held| held.name == *name)?;
                let gives = declared.returns.as_ref()?.with(&info.arguments)?;
                let function = mir::FunctionId(next);
                next += 1;
                equality_functions.push((function, json_read(&template.name, name, method.id, &gives)?));

                Some(mir::JsonRead::Call(function))
            };
            let json = template.json.as_ref().and_then(|json| json.with(&mut reads));
            let implemented = closure(&interfaces, &template.implements, &info.arguments);
            let serializes =
                !template.is_abstract && implemented.iter().any(|interface| interface.class == JSON_SERIALIZABLE);
            // A class that writes itself never writes its fields instead, so a `jsonSerialize` the build can't call
            // is refused.
            let writes = if serializes {
                let own =
                    inheritance::implementation(&templates, &signatures, instance, JSON_SERIALIZE).and_then(|method| {
                        let declared = template.methods.iter().find(|held| held.name == JSON_SERIALIZE)?;

                        Some((method.id, declared.returns.as_ref()?.with(&info.arguments)?))
                    });
                // Else the body an interface gives.
                let inherited_body = || {
                    let method = given_body(&interfaces, &signatures, &implemented, JSON_SERIALIZE)?;
                    implemented.iter().find_map(|interface| {
                        let held = signatures.get(&(interface.clone(), JSON_SERIALIZE.to_vec(), Vec::new()))?;
                        let declared = interfaces.get(&interface.class).filter(|_| held.id == method.id)?;
                        let arguments = bound(&declared.type_parameters, &interface.arguments)?;
                        let body = declared.methods.iter().find(|held| held.name == JSON_SERIALIZE)?;

                        Some((method.id, body.returns.as_ref()?.with(&arguments)?))
                    })
                };
                let name = String::from_utf8_lossy(&template.key);
                let Some((method, gives)) = own.or_else(inherited_body) else {
                    return Err(format!("`{name}`'s `jsonSerialize` is not compiled yet."));
                };
                let Some(written) = json_read(&template.name, JSON_SERIALIZE, method, &gives) else {
                    let gives = type_of::type_text(&templates, &interfaces, &gives)
                        .map_or_else(|| "this type".to_owned(), |text| String::from_utf8_lossy(&text).into_owned());

                    return Err(format!(
                        "`{name}`'s `jsonSerialize` returns `{gives}`, which `Json.encode` does not write yet."
                    ));
                };
                let function = mir::FunctionId(next);
                next += 1;
                equality_functions.push((function, written));

                Some(function)
            } else {
                None
            };
            let layout = &mut layouts[info.id.0];
            layout.json = json;
            layout.writes = writes;
            // A call by name finds each method under the class's full name, which its function's name leaves out.
            let named = template.methods.iter().filter(|method| !method.computed && method.name != CONSTRUCTOR);
            for method in named.filter(|method| !method.name.contains(&b'#')) {
                if method.type_parameters.is_empty() {
                    if let Some(held) = inheritance::implementation(&templates, &signatures, instance, &method.name) {
                        layout.inherited.push((method.name.clone(), held.id));
                    }
                    continue;
                }
                // A generic method a call by name reaches is the one compiled for its bounds.
                let bounds = plain::raw_bounds(&method.bounds);
                let raw = bounds.and_then(|bounds| signatures.get(&(instance.clone(), method.name.clone(), bounds)));
                if let Some(held) = raw {
                    layout.inherited.push((method.name.clone(), held.id));
                }
            }
            // A read by name, as an included file makes one, runs a computed property as its `get` hook.
            for method in template.methods.iter().filter(|method| method.computed && !method.is_static) {
                if let Some(held) = inheritance::implementation(&templates, &signatures, instance, &method.name) {
                    layout.inherited.push(([b"$".as_slice(), &method.name, b"::get"].concat(), held.id));
                }
            }
            // A method of a class above that reads `Self`, which this class has a copy of, is found by name here too.
            let mut above = template.base.as_ref().and_then(|base| templates.get(base));
            while let Some(class) = above {
                for name in &class.late_clones {
                    let key = (instance.clone(), name.clone(), Vec::new());
                    let own = template.methods.iter().any(|method| method.name == *name);
                    if let Some(held) = signatures.get(&key).filter(|_| !own) {
                        layout.inherited.push((name.clone(), held.id));
                    }
                }
                above = class.base.as_ref().and_then(|base| templates.get(base));
            }
        }
        let mut kept = (entry == web::ENTRY).then(|| Kept {
            class: mir::ClassId(layouts.len() + statics_layouts.len()),
            fields: Vec::new(),
            of: HashMap::default(),
            elements: HashMap::default(),
            disposed: Vec::new(),
        });
        let mut worker = None;
        let start = match entry_point {
            // A test program starts the tests, so the program's own `main` and what it takes are left out.
            Some((instance, (main, gives, returns, is_static, exits))) if !tests => {
                let mut container = Container {
                    bindings,
                    templates: &templates,
                    interfaces: &interfaces,
                    signatures: &signatures,
                    classes: &classes,
                    kept: kept.as_mut(),
                    starting: false,
                    keeping: None,
                    locals: Vec::new(),
                    built: HashMap::default(),
                    choices: 0,
                    test: None,
                    disposed: Vec::new(),
                    expressions: &mut expressions,
                    next: &mut next,
                };
                let mut receiver = if is_static { Vec::new() } else { vec![container.object(&instance)?] };
                // A web program's `main` takes the request it answers, spec section 27.
                let asks = inheritance::implementation(&templates, &signatures, &instance, PROGRAM_ENTRY.as_bytes())
                    .is_some_and(|main| !main.parameters.is_empty());
                if entry == web::ENTRY && asks {
                    let feature = Instance { class: web::FEATURE.as_bytes().to_vec(), arguments: Vec::new() };
                    let context = inheritance::implementation(&templates, &signatures, &feature, b"context")
                        .ok_or_else(|| "The standard library has no native request.".to_owned())?;
                    let made = container.object(&feature)?;
                    receiver.push(mir::Expression::Call(context.id, vec![made]));
                }
                // The route a web program's `main` matched runs once `main` returns, spec section 29.
                let routes = Instance { class: ROUTES.to_vec(), arguments: Vec::new() };
                let dispatched = (entry == web::ENTRY && asks)
                    .then(|| inheritance::implementation(&templates, &signatures, &routes, b"dispatch"))
                    .flatten()
                    .and_then(|dispatch| Some((dispatch.id, dispatch.gives?)));
                let context = dispatched.and_then(|_| receiver.pop());
                if context.is_some() {
                    container.locals.push(Type::Object);
                    receiver.push(mir::Expression::Local(mir::Local(container.locals.len() - 1)));
                }
                let asked = receiver.last().cloned();
                let call = mir::Expression::Call(main, receiver);
                let mut start = match gives {
                    Some(gives) => start_of(mir::Expression::Await(Box::new(call), gives), gives),
                    None => start_of(call, returns),
                };
                // An `ExitCode`, or a `Result` of one, ends the program with its status.
                if exits {
                    let returned = inheritance::declaration(&templates, &instance.class, b"main")
                        .and_then(|(_, main)| main.returns.as_ref());
                    let result = result_main(&templates, &slots, &classes, returned)?;
                    exit_with_code(&mut start, &mut container.locals, &classes, result.as_ref())?;
                }
                let held = |(local, dispose)| (mir::Expression::Local(local), dispose);
                let disposed = std::mem::take(&mut container.disposed).into_iter().map(held).collect();
                start.body = disposing(std::mem::take(&mut start.body), disposed);
                start.locals = std::mem::take(&mut container.locals);
                if let (Some((dispatch, gives)), Some(context), Some(mir::Expression::Local(held))) =
                    (dispatched, context, asked)
                {
                    dispatching(&mut start, held, context, dispatch, gives);
                }
                if container.kept.is_some() {
                    // A thread that answers requests builds every singleton when it starts, spec section 7.
                    container.starting = true;
                    let taken = if is_static { Vec::new() } else { container.arguments(&instance)? };
                    let mut building = start_of(mir::Expression::Null(Type::Object), None);
                    building.body.splice(0..1, taken.into_iter().map(mir::Statement::Evaluate));
                    building.locals = container.locals;
                    worker = Some(building);
                }

                Some(start)
            }
            _ => None,
        };
        let mut front = None;
        if let Some((instance, (main, gives, returns, is_static))) = front_point {
            let mut container = Container {
                bindings,
                templates: &templates,
                interfaces: &interfaces,
                signatures: &signatures,
                classes: &classes,
                kept: None,
                starting: false,
                keeping: None,
                // The context the call gives is the function's one parameter.
                locals: vec![Type::Object],
                built: HashMap::default(),
                choices: 0,
                test: None,
                disposed: Vec::new(),
                expressions: &mut expressions,
                next: &mut next,
            };
            let context = mir::Local(0);
            let mut receiver = if is_static { Vec::new() } else { vec![container.object(&instance)?] };
            let asks = inheritance::implementation(&templates, &signatures, &instance, PROGRAM_ENTRY.as_bytes())
                .is_some_and(|main| !main.parameters.is_empty());
            if asks {
                receiver.push(mir::Expression::Local(context));
            }
            // The route the front controller's `main` matched runs once `main` returns, spec section 29.
            let routes = Instance { class: ROUTES.to_vec(), arguments: Vec::new() };
            let dispatched = asks
                .then(|| inheritance::implementation(&templates, &signatures, &routes, b"dispatch"))
                .flatten()
                .and_then(|dispatch| Some((dispatch.id, dispatch.gives?)));
            let call = mir::Expression::Call(main, receiver);
            let mut function = match gives {
                Some(gives) => start_of(mir::Expression::Await(Box::new(call), gives), gives),
                None => start_of(call, returns),
            };
            let held = |(local, dispose)| (mir::Expression::Local(local), dispose);
            let disposed = std::mem::take(&mut container.disposed).into_iter().map(held).collect();
            function.body = disposing(std::mem::take(&mut function.body), disposed);
            function.locals = std::mem::take(&mut container.locals);
            function.parameters = 1;
            function.name = b"front".to_vec();
            if let Some((dispatch, gives)) = dispatched {
                dispatching(&mut function, context, mir::Expression::Local(context), dispatch, gives);
            }
            let id = mir::FunctionId(next);
            next += 1;
            equality_functions.push((id, function));
            front = Some(id);
        }
        let start = if tests {
            let mut container = Container {
                bindings,
                templates: &templates,
                interfaces: &interfaces,
                signatures: &signatures,
                classes: &classes,
                kept: None,
                starting: false,
                keeping: None,
                locals: Vec::new(),
                built: HashMap::default(),
                choices: 0,
                test: None,
                disposed: Vec::new(),
                expressions: &mut expressions,
                next: &mut next,
            };

            Some(test_run(&mut container, &tested)?)
        } else {
            start
        };
        let worker = worker.zip(kept).map(|(building, kept)| {
            let held = |&(field, dispose): &(usize, mir::FunctionId)| (kept.read(field), dispose);
            let mut ending = start_of(mir::Expression::Null(Type::Object), None);
            ending.body.remove(0);
            ending.body = disposing(Vec::new(), kept.disposed.iter().map(held).collect())
                .into_iter()
                .chain(ending.body)
                .collect();
            let class = mir::Class {
                value: None,
                name: b"singletons".to_vec(),
                fields: kept.fields,
                late: Vec::new(),
                methods: vec![None; slots.len()],
                cases: vec![Vec::new()],
                exception: None,
                cyclic: false,
                shared: false,
                destructs: false,
                json: None,
                writes: None,
                keyed: None,
                numbered: false,
                properties: Vec::new(),
                inherited: Vec::new(),
                parent: Vec::new(),
                above: Vec::new(),
                interface: false,
                case_of: None,
                restricted: Vec::new(),
                signatures: Vec::new(),
                uses: Vec::new(),
            };

            (class, building, ending)
        });
        for (class, slot, owner, name) in inherited {
            let method = inheritance::implementation(&templates, &signatures, &owner, &name);
            let method = method.ok_or_else(|| unknown(&name))?;
            layouts[class].methods[slot] = Some(method.id);
        }
        let made = |held: &Instance| {
            let implements = |instance: &Instance| {
                inheritance::is_a(&templates, &instance.class, &held.class) && held.arguments.is_empty()
                    || templates.get(&instance.class).is_some_and(|template| {
                        bound(&template.type_parameters, &instance.arguments).is_some_and(|arguments| {
                            closure(&interfaces, &template.implements, &arguments).contains(held)
                        })
                    })
            };
            classes
                .keys()
                .filter(|instance| *instance == held || implements(instance))
                .map(|instance| classes[instance].id.0)
                .collect()
        };
        let reaches =
            holds.iter().map(|fields| fields.iter().map(|field| cycles::reach(field, made)).collect()).collect();
        layouts.append(&mut statics_layouts);
        // The singletons' class has its id from before the interfaces' layouts, so it comes first.
        let worker = worker.map(|(class, building, ending)| {
            layouts.push(class);

            (mir::ClassId(layouts.len() - 1), building, ending)
        });
        // Plain PHP reads an interface's constants through the interface, and takes its default bodies from the
        // trait `<Interface>\Defaults`.
        let mut interface_reads: HashMap<Vec<u8>, Vec<(Vec<u8>, mir::FunctionId)>> = HashMap::default();
        let mut keys: Vec<&Vec<u8>> = interfaces.keys().collect();
        keys.sort();
        for key in keys {
            let interface = &interfaces[key];
            if !interface.type_parameters.is_empty() {
                continue;
            }
            let spelled = type_of::spelled(&templates, &interfaces, key);
            let mut above: Vec<Vec<u8>> = closure(&interfaces, &interface.implements, &[])
                .iter()
                .filter(|held| interfaces.contains_key(&held.class))
                .map(|held| type_of::spelled(&templates, &interfaces, &held.class))
                .collect();
            above.sort_unstable();
            above.dedup();
            let blank = |name: Vec<u8>| mir::Class {
                late: Vec::new(),
                json: None,
                writes: None,
                keyed: None,
                value: None,
                name,
                fields: Vec::new(),
                methods: vec![None; slots.len()],
                cases: vec![Vec::new()],
                exception: None,
                case_of: None,
                cyclic: false,
                shared: false,
                destructs: false,
                numbered: false,
                properties: Vec::new(),
                inherited: Vec::new(),
                parent: Vec::new(),
                above: Vec::new(),
                interface: false,
                restricted: Vec::new(),
                signatures: Vec::new(),
                uses: Vec::new(),
            };
            let mut reads = Vec::new();
            let mut held = mir::Class { above, interface: true, ..blank(spelled.clone()) };
            for name in &interface.named_constants {
                let function = mir::FunctionId(next);
                next += 1;
                held.inherited.push(([b"const$".as_slice(), name].concat(), function));
                reads.push((name.clone(), function));
            }
            interface_reads.insert(key.clone(), reads);
            layouts.push(held);
            // A default body with no parameter is the method a plain class takes from the trait: a computed property
            // as `name@Interface`.
            let given = Instance { class: key.clone(), arguments: Vec::new() };
            let mut defaults = mir::Class { name: [spelled.as_slice(), b"\\Defaults"].concat(), ..blank(Vec::new()) };
            for name in &interface.defaults {
                let method = interface.methods.iter().find(|method| method.name == *name);
                let body = signatures.get(&(given.clone(), name.clone(), Vec::new()));
                let (Some(method), Some(body)) = (method, body) else {
                    continue;
                };
                if !method.parameters.is_empty()
                    || !name.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                {
                    continue;
                }
                let call = mir::Expression::Call(body.id, vec![mir::Expression::Local(mir::Local(0))]);
                let written = match body.returns {
                    Some(kind) => boxed_as_any(kind, call).map(|value| vec![mir::Statement::Return(Some(value))]),
                    None => Some(vec![
                        mir::Statement::Evaluate(call),
                        mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed))),
                    ]),
                };
                let Some(written) = written else {
                    continue;
                };
                let named =
                    if method.computed { [name.as_slice(), b"@", spelled.as_slice()].concat() } else { name.clone() };
                let function = mir::FunctionId(next);
                next += 1;
                equality_functions.push((
                    function,
                    mir::Function {
                        name: [defaults.name.as_slice(), b"::", named.as_slice()].concat(),
                        parameters: 1,
                        locals: vec![Type::Object],
                        returns: Some(Type::Mixed),
                        asynchronous: false,
                        yields: None,
                        body: written,
                    },
                ));
                defaults.inherited.push((named, function));
                defaults.signatures.push((function, Vec::new()));
            }
            if !defaults.inherited.is_empty() {
                layouts.push(defaults);
            }
        }
        // A struct has an `==` once every struct it holds has one.
        let mut equalities: HashMap<Instance, mir::FunctionId> = HashMap::default();
        // A declared `==` replaces the one a struct gets, and gives a class or an enum its own.
        for instance in classes.keys() {
            if let Some(signature) = inheritance::implementation(&templates, &signatures, instance, EQUALITY) {
                equalities.insert(instance.clone(), signature.id);
            }
        }
        let mut hashes: HashMap<Instance, mir::FunctionId> = HashMap::default();
        for instance in classes.keys() {
            if let Some(signature) = inheritance::implementation(&templates, &signatures, instance, HASH) {
                hashes.insert(instance.clone(), signature.id);
            }
        }
        for ((instance, name, _), signature) in &signatures {
            if name == EQUALITY && interfaces.contains_key(&instance.class) {
                equalities.insert(instance.clone(), signature.id);
            }
        }
        // A backed struct that computes its value is equal by that value alone.
        for (instance, _, name, _) in &structs {
            let computes = templates.get(&instance.class).is_some_and(|template| template.computes_value);
            let getter = inheritance::implementation(&templates, &signatures, instance, b"value");
            if let Some(getter) = getter.filter(|_| computes && !equalities.contains_key(instance)) {
                let function = mir::FunctionId(next);
                next += 1;
                equalities.insert(instance.clone(), function);
                equality_functions.push((function, value_equality(getter.id, getter.returns, name)));
                if !hashes.contains_key(instance) {
                    let function = mir::FunctionId(next);
                    next += 1;
                    hashes.insert(instance.clone(), function);
                    equality_functions.push((function, value_hash(getter.id, getter.returns, name)));
                }
            }
        }
        let mut initials = HashMap::default();
        if used.iter().any(|specialization| matches!(specialization.0, Use::ReadsInitials)) {
            let mut instances: Vec<(&Instance, &Arc<ClassInfo>)> = classes.iter().collect();
            instances.sort_by_key(|(_, info)| info.id.0);
            for (instance, _) in instances {
                let members = templates.get(&instance.class).into_iter().flat_map(|template| &template.members);
                for member in members.filter(|member| member.runs_initial()) {
                    initials.insert((instance.clone(), member.name.clone()), mir::FunctionId(next));
                    next += 1;
                }
            }
        }
        // A project's other programs each start as the first does, and the one the first argument names runs.
        let mut start = start;
        if !other_points.is_empty()
            && let Some(default) = start.take()
        {
            let mut chosen = Vec::new();
            for (file, instance, (main, gives, returns, is_static, exits)) in other_points {
                let mut container = Container {
                    bindings,
                    templates: &templates,
                    interfaces: &interfaces,
                    signatures: &signatures,
                    classes: &classes,
                    kept: None,
                    starting: false,
                    keeping: None,
                    locals: Vec::new(),
                    built: HashMap::default(),
                    choices: 0,
                    test: None,
                    disposed: Vec::new(),
                    expressions: &mut expressions,
                    next: &mut next,
                };
                let receiver = if is_static { Vec::new() } else { vec![container.object(&instance)?] };
                let call = mir::Expression::Call(main, receiver);
                let mut function = match gives {
                    Some(gives) => start_of(mir::Expression::Await(Box::new(call), gives), gives),
                    None => start_of(call, returns),
                };
                if exits {
                    let returned = inheritance::declaration(&templates, &instance.class, b"main")
                        .and_then(|(_, main)| main.returns.as_ref());
                    let result = result_main(&templates, &slots, &classes, returned)?;
                    exit_with_code(&mut function, &mut container.locals, &classes, result.as_ref())?;
                }
                let held = |(local, dispose)| (mir::Expression::Local(local), dispose);
                let disposed = std::mem::take(&mut container.disposed).into_iter().map(held).collect();
                function.body = disposing(std::mem::take(&mut function.body), disposed);
                function.locals = std::mem::take(&mut container.locals);
                let id = mir::FunctionId(next);
                next += 1;
                chosen.push((file, id, function.returns));
                equality_functions.push((id, function));
            }
            let id = mir::FunctionId(next);
            next += 1;
            let returns = default.returns;
            equality_functions.push((id, default));
            start = Some(choosing_start(&chosen, (id, returns)));
        }
        let Some(start) = start else {
            return Err(format!("{entry} declares no `main` method that gives an `ExitCode`, an `int` or nothing."));
        };
        let start =
            if entry == web::ENTRY && !tests { mir::Function { name: web::START.to_vec(), ..start } } else { start };

        let records = records.map(|class| class.replace('.', "\\").to_ascii_lowercase().into_bytes());

        let makes_generic = used.iter().any(|specialization| matches!(specialization.0, Use::MakesGeneric));
        let mut named: BTreeSet<Concrete> = used
            .iter()
            .filter_map(|specialization| match &specialization.0 {
                Use::Named(found) => Some(found.clone()),
                _ => None,
            })
            .collect();
        for template in templates.values().filter(|template| !template.key.starts_with(b"sharp\\")) {
            let fields = template.fields.iter().chain(&template.statics).map(|(_, written)| written);
            let methods = template.methods.iter().flat_map(|method| method.parameters.iter().chain(&method.returns));
            named.extend(fields.chain(methods).filter_map(|written| written.with(&[])));
        }

        // A key of a `WeakMap` has a number, which its free reports to the maps that hold it.
        for instance in classes.keys().filter(|instance| instance.class == SHARP_WEAK_MAP) {
            let key = match instance.arguments.first() {
                Some(Concrete::Object(key)) if templates.contains_key(&key.class) => Some(&key.class),
                // An interface or `Object` takes an object of any class.
                _ => None,
            };
            for (held, info) in &classes {
                let lineage = inheritance::lineage(&templates, &held.class);
                if key.is_none_or(|key| lineage.iter().any(|class| class.key == *key))
                    && let Some(layout) = layouts.get_mut(info.id.0)
                    && layout.exception.is_none()
                {
                    layout.numbered = true;
                }
            }
        }
        let mut tables = Self {
            named,
            makes_generic,
            templates,
            classes,
            layouts,
            reaches,
            signatures,
            interfaces,
            slots,
            initials,
            equalities,
            hashes,
            equality_functions,
            start,
            front,
            worker,
            expressions,
            added: Mutex::default(),
            first_added_function: next,
            records,
            facts,
            tests,
            plain,
            interface_reads,
        };
        tables.add_struct_equalities(&structs);
        tables.key_classes();
        tables.widen_slots(&widened);

        Ok(tables)
    }

    /// Has each class with an `==` and a `hash()` compared by them where its objects are keys.
    fn key_classes(&mut self) {
        for (instance, info) in &self.classes {
            let (Some(equals), Some(hash)) = (self.equalities.get(instance), self.hashes.get(instance)) else {
                continue;
            };
            if let Some(class) = self.layouts.get_mut(info.id.0) {
                class.keyed = Some((*equals, *hash));
            }
        }
    }

    /// The `hash()` of a struct that declares none: its whole value, so two that are `==` give one. A field whose value
    /// no part is taken of leaves it as it is, which `==` allows.
    fn struct_hash(&self, class: mir::ClassId, fields: &[(usize, Concrete)]) -> mir::Expression {
        let mut hash = mir::Expression::Int(0);
        for (index, field) in fields {
            let read = mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(0))), class, *index);
            let taken = |symbol, held, value| mir::Expression::Runtime(symbol, Type::Int, vec![held, value]);
            let of = |kind: Type| match kind {
                Type::Int => Some("sharp_hash_int"),
                Type::Float => Some("sharp_hash_float"),
                Type::Bool => Some("sharp_hash_bool"),
                Type::Text => Some("sharp_hash_text"),
                Type::Mixed => Some("sharp_hash_any"),
                _ => None,
            };
            hash = match field {
                Concrete::Value(kind) => match of(*kind) {
                    Some(symbol) => taken(symbol, hash, read),
                    None => hash,
                },
                Concrete::Nullable(held) => match held.as_ref() {
                    Concrete::Value(kind @ (Type::Int | Type::Float | Type::Bool)) => match of(*kind) {
                        Some(symbol) => mir::Expression::Conditional(
                            Box::new(mir::Expression::IsNull(Box::new(read.clone()))),
                            Box::new(hash.clone()),
                            Box::new(taken(symbol, hash, mir::Expression::Unwrap(Box::new(read)))),
                        ),
                        None => hash,
                    },
                    _ => hash,
                },
                Concrete::Object(held) => match self.hashes.get(held) {
                    Some(function) => taken("sharp_hash_int", hash, mir::Expression::Call(*function, vec![read])),
                    None if self.templates.get(&held.class).is_some_and(|held| held.kind == Kind::Enum) => {
                        taken("sharp_hash_object", hash, read)
                    }
                    None => hash,
                },
                _ => hash,
            };
        }

        hash
    }

    /// Gives each struct the program holds its `==`, once every value it holds has one.
    fn add_struct_equalities(&mut self, structs: &[Struct]) {
        // Each struct with no declared `==` is taken to compare, so one that holds itself does, and each that holds a
        // value nothing compares is dropped until none is left to drop.
        let mut ready: Vec<_> =
            structs.iter().filter(|(instance, ..)| !self.equalities.contains_key(instance)).collect();
        let mut known: HashSet<Instance> = self.equalities.keys().cloned().collect();
        known.extend(ready.iter().map(|(instance, ..)| instance.clone()));
        let mut dropped = true;
        while dropped {
            dropped = false;
            ready.retain(|(instance, _, _, fields)| {
                let compares = fields.iter().all(|(_, field)| match field {
                    Concrete::Value(_) => true,
                    Concrete::Nullable(held) if matches!(held.as_ref(), Concrete::Value(_)) => true,
                    field => self.cases_compare(field, &known, &mut Vec::new()),
                });
                if !compares {
                    known.remove(instance);
                    dropped = true;
                }

                compares
            });
        }
        // Each has its number before any is written, since one may hold another.
        let mut unhashed = Vec::new();
        for (instance, class, name, fields) in ready.iter().map(|held| &**held) {
            let number = self.number_function();
            self.equalities.insert(instance.clone(), number);
            if !self.hashes.contains_key(instance) {
                let number = self.number_function();
                self.hashes.insert(instance.clone(), number);
                unhashed.push((number, *class, name, fields));
            }
        }
        for (number, class, name, fields) in unhashed {
            self.write_function(number, hash_function(name, self.struct_hash(class, fields)));
        }
        for (instance, class, name, fields) in ready {
            let compared = fields
                .iter()
                .map(|(index, field)| {
                    let read = |local| {
                        mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(local))), *class, *index)
                    };
                    let same =
                        |kind| mir::Expression::Binary(mir::Binary::Equal, kind, Box::new(read(0)), Box::new(read(1)));
                    match field {
                        Concrete::Value(Type::Mixed) => self.equal(field, read(0), read(1)),
                        Concrete::Value(kind) => Some(same(*kind)),
                        Concrete::Nullable(held) => match held.as_ref() {
                            Concrete::Value(kind) => Some(same(kind.maybe())),
                            _ => self.equal(field, read(0), read(1)),
                        },
                        field => self.equal(field, read(0), read(1)),
                    }
                })
                .collect::<Option<Vec<_>>>();
            if let (Some(compared), Some(number)) = (compared, self.equalities.get(instance)) {
                self.write_function(*number, equality(name, compared));
            }
        }
    }

    /// Whether [`Tables::equal`] compares two values of the type, where `seen` holds the enums with data being asked.
    fn cases_compare(&self, field: &Concrete, known: &HashSet<Instance>, seen: &mut Vec<Instance>) -> bool {
        match field {
            Concrete::Value(kind) => {
                matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Text | Type::Mixed)
            }
            Concrete::Nullable(held) | Concrete::List(held) => self.cases_compare(held, known, seen),
            Concrete::Set(element) => matches!(element.kind(), Type::Int | Type::Text),
            Concrete::Map(_, value) => {
                matches!(value.as_ref(), Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text))
            }
            Concrete::Tuple(elements) => elements.iter().all(|element| self.cases_compare(element, known, seen)),
            Concrete::Object(held) => {
                if known.contains(held) {
                    return true;
                }
                let held = enum_of(&self.templates, held).unwrap_or_else(|| held.clone());
                match self.templates.get(&held.class).map(|template| template.kind) {
                    Some(Kind::Enum) => true,
                    Some(Kind::Union) if seen.contains(&held) => true,
                    Some(Kind::Union) => {
                        seen.push(held.clone());
                        case_classes(&self.templates, &held).iter().all(|(_, case)| {
                            let (Some(template), Some(info)) =
                                (self.templates.get(&case.class), self.classes.get(case))
                            else {
                                return true;
                            };
                            template.fields.iter().skip(TAG + 1).all(|(_, written)| {
                                written
                                    .with(&info.arguments)
                                    .is_some_and(|field| self.cases_compare(&field, known, seen))
                            })
                        })
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The class of plain PHP that the class extends, or one of the classes above it does.
    fn plain_base(&self, class: &[u8]) -> Option<&Plain> {
        let root = inheritance::lineage(&self.templates, class).pop()?;

        root.implements.iter().find_map(|(base, _)| self.plain.get(base))
    }

    /// The program of the functions [`lower`] wrote for each file. `whole` says that no package's code joins it, which
    /// calls what no code here does.
    #[must_use]
    pub fn program(&self, mut functions: Vec<(mir::FunctionId, mir::Function)>, whole: bool) -> mir::Program {
        functions.extend(self.equality_functions.iter().cloned());
        let added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        // A body refused part way leaves the lambdas it numbered unwritten, which nothing calls.
        let lambdas = added.functions.iter().enumerate().map(|(index, function)| {
            let unwritten = || mir::Function {
                name: b"unwritten".to_vec(),
                parameters: 0,
                locals: Vec::new(),
                returns: None,
                asynchronous: false,
                yields: None,
                body: vec![throw_uncompiled("A lambda", b"a refused method")],
            };

            (mir::FunctionId(self.first_added_function + index), function.clone().unwrap_or_else(unwritten))
        });
        functions.extend(lambdas);
        functions.sort_by_key(|(id, _)| id.0);
        let mut functions: Vec<mir::Function> = functions.into_iter().map(|(_, function)| function).collect();
        let main = mir::FunctionId(functions.len());
        functions.push(self.start.clone());
        let worker = self.worker.as_ref().map(|(kept, building, ending)| {
            let start = mir::FunctionId(functions.len());
            functions.extend([building.clone(), ending.clone()]);

            mir::Worker { start, stop: mir::FunctionId(start.0 + 1), kept: *kept }
        });

        let mut classes: Vec<mir::Class> = self.layouts.iter().chain(&added.classes).cloned().collect();
        let mut made = vec![true; classes.len()];
        if whole {
            let (mut roots, mut held) = (vec![main], Vec::new());
            if let Some(worker) = &worker {
                roots.extend([worker.start, worker.stop]);
                held.push(worker.kept);
            }
            made = crate::live::keep(&mut classes, &mut functions, &roots, &held);
        }
        let changed = cycles::Changed::of(&classes, &functions);
        for (index, cyclic) in cycles::taking_part(&self.reaches, &classes, &made, &changed).into_iter().enumerate() {
            classes[index].cyclic = cyclic;
        }
        let acyclic = classes.iter().all(|class| !class.cyclic);

        mir::Program { classes, functions, main, worker, facts: self.facts.clone(), acyclic }
    }

    /// Gives the added class a slot for each of `functions`, after the ones it has.
    fn answer_shorter(&self, class: mir::ClassId, functions: Vec<mir::FunctionId>) {
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(class) = added.classes.get_mut(class.0 - self.layouts.len()) {
            class.methods.extend(functions.into_iter().map(Some));
        }
    }

    /// Adds the class of a lambda's values, or of a changing local, which holds `fields`.
    fn add_class(&self, name: &[u8], fields: Vec<Type>, function: Option<mir::FunctionId>) -> mir::ClassId {
        self.add_valued_class(name, fields, function, None)
    }

    /// Adds the class of a function's values, which holds `fields` and the text of the function's type.
    fn add_valued_class(
        &self,
        name: &[u8],
        fields: Vec<Type>,
        function: Option<mir::FunctionId>,
        value: Option<Vec<u8>>,
    ) -> mir::ClassId {
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        let found = added.classes.iter().position(|class| {
            function.is_none() && class.name == name && class.fields == fields && class.methods.is_empty()
        });
        let index = found.unwrap_or_else(|| {
            let methods = function.map(|function| vec![Some(function)]).unwrap_or_default();
            // Each lambda has a class of its own, which a call by name finds `__invoke` in.
            let (name, inherited) = match function {
                Some(function) if name == b"lambda" => {
                    (format!("lambda@{}", function.0).into_bytes(), vec![(b"__invoke".to_vec(), function)])
                }
                _ => (name.to_vec(), Vec::new()),
            };
            let class = mir::Class {
                late: Vec::new(),
                name,
                fields,
                methods,
                cases: Vec::new(),
                exception: None,
                cyclic: false,
                shared: false,
                destructs: false,
                numbered: false,
                properties: Vec::new(),
                inherited,
                parent: Vec::new(),
                above: Vec::new(),
                interface: false,
                case_of: None,
                restricted: Vec::new(),
                signatures: Vec::new(),
                uses: Vec::new(),
                json: None,
                writes: None,
                keyed: None,
                value,
            };
            added.classes.push(class);
            added.classes.len() - 1
        });

        mir::ClassId(self.layouts.len() + index)
    }

    /// A class of one object the program holds, as the statics of a class are.
    fn add_held_class(&self, name: &[u8], fields: Vec<Type>) -> mir::ClassId {
        let id = self.add_class(name, fields, None);
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(class) = added.classes.get_mut(id.0 - self.layouts.len()) {
            class.cases = vec![Vec::new()];
        }

        id
    }

    /// The function of a member of a `List` that reads each `element` in turn, such as `map` or `indexOf`. It takes the
    /// list, then the member's argument of type `kind`, where the member has one. `given` is what a function argument
    /// gives, and the element's own type for a value argument.
    fn walk(
        &self,
        name: &[u8],
        element: Type,
        argument: Option<(Type, Type)>,
        order: Option<mir::FunctionId>,
    ) -> Option<mir::FunctionId> {
        if name == ELEMENTS {
            return self.elements_walk(element, false);
        }
        let [list, taken, result, index, held, key, best] = [0, 1, 2, 3, 4, 5, 6].map(mir::Local);
        // A member with no argument numbers the same locals, so the list's copy takes the argument's place.
        let (kind, given) = argument.unwrap_or((Type::List(element.element()), element));
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let count = || Box::new(mir::Expression::Count(read(list)));
        let answer = || mir::Expression::Invoke(0, Some(given), vec![*read(taken), *read(held)]);
        let returned = |value| mir::Statement::Return(Some(value));
        let found =
            |condition, then: mir::Statement| mir::Statement::If { condition, then: vec![then], otherwise: Vec::new() };
        let thrown = |message: &str| {
            let message = Box::new(mir::Expression::Text(message.as_bytes().to_vec()));

            mir::Statement::Throw(mir::Expression::Exception(mir::Exception::InvalidOperation, message))
        };
        let text = |key: Type| match key {
            Type::Int | Type::Object => Some(false),
            Type::Text => Some(true),
            _ => None,
        };
        let ordered = matches!(given, Type::Int | Type::Float | Type::Text) || order.is_some();
        let nothing = || mir::Expression::List(element.element(), Vec::new());
        let table = |key: Type| mir::Expression::Table { key, values: element.element(), entries: Vec::new() };
        let put = |key: mir::Expression, value: Option<mir::Expression>, kind| {
            mir::Statement::Evaluate(mir::Expression::Put(
                Box::new(mir::Place::Local(result)),
                Box::new(key),
                value.map(Box::new),
                kind,
            ))
        };
        let function = argument.is_some();
        let (returns, before, turn, after) = match (name, function) {
            (b"map", true) => (
                Type::List(given.element()),
                Some(mir::Expression::List(given.element(), Vec::new())),
                Some(vec![mir::Statement::Append(mir::Place::Local(result), answer())]),
                vec![returned(*read(result))],
            ),
            (b"filter", true) if given == Type::Bool => (
                Type::List(element.element()),
                Some(nothing()),
                Some(vec![found(answer(), mir::Statement::Append(mir::Place::Local(result), *read(held)))]),
                vec![returned(*read(result))],
            ),
            (b"filterElements", true) if given == Type::Bool => {
                let text = text(element)?;
                (
                    Type::Table { text, values: mir::Element::Word },
                    Some(mir::Expression::Table { key: element, values: mir::Element::Word, entries: Vec::new() }),
                    Some(vec![found(answer(), put(*read(held), None, element))]),
                    vec![returned(*read(result))],
                )
            }
            // The values `filter` leaves out, which `removeAll` keeps.
            (b"reject", true) if given == Type::Bool => {
                let kept = mir::Expression::Unary(mir::Unary::Not, Box::new(answer()));
                let append = mir::Statement::Append(mir::Place::Local(result), *read(held));

                (
                    Type::List(element.element()),
                    Some(nothing()),
                    Some(vec![found(kept, append)]),
                    vec![returned(*read(result))],
                )
            }
            (b"any", true) if given == Type::Bool => (
                Type::Bool,
                None,
                Some(vec![found(answer(), returned(mir::Expression::Bool(true)))]),
                vec![returned(mir::Expression::Bool(false))],
            ),
            (b"sumOf", true) if matches!(given, Type::Int | Type::Float) => (
                given,
                Some(if given == Type::Int { mir::Expression::Int(0) } else { mir::Expression::Float(0.0) }),
                Some(vec![mir::Statement::Set(
                    result,
                    mir::Expression::Binary(mir::Binary::Add, given, read(result), Box::new(answer())),
                )]),
                vec![returned(*read(result))],
            ),
            (b"first", true) if given == Type::Bool => (
                element,
                None,
                Some(vec![found(answer(), returned(*read(held)))]),
                vec![thrown("`first` finds an element the predicate matches, and none does.")],
            ),
            (b"firstOrNull" | b"indexOf", true) => {
                let indexed = name == b"indexOf";
                let held_type = if indexed { Type::Int } else { element };
                let (condition, value) = if indexed {
                    if !matches!(element, Type::Int | Type::Float | Type::Bool | Type::Text) {
                        return None;
                    }
                    (mir::Expression::Binary(mir::Binary::Equal, element, read(held), read(taken)), *read(index))
                } else if given == Type::Bool {
                    (answer(), *read(held))
                } else {
                    return None;
                };
                let some = if held_type.maybe().is_maybe() { mir::Expression::Some(Box::new(value)) } else { value };
                (
                    held_type.maybe(),
                    None,
                    Some(vec![found(condition, returned(some))]),
                    vec![returned(mir::Expression::Null(held_type.maybe()))],
                )
            }
            (b"minBy" | b"maxBy", true) if ordered => {
                let beats = if name == b"minBy" { mir::Binary::Less } else { mir::Binary::Greater };
                let first = mir::Expression::Binary(mir::Binary::Equal, Type::Int, read(index), int(0));
                let better = match order {
                    Some(order) => {
                        let compared = mir::Expression::Call(order, vec![*read(key), *read(best)]);

                        mir::Expression::Binary(beats, Type::Int, Box::new(compared), int(0))
                    }
                    None => mir::Expression::Binary(beats, given, read(key), read(best)),
                };
                let kept = mir::Statement::If {
                    condition: mir::Expression::Or(Box::new(first), Box::new(better)),
                    then: vec![mir::Statement::Set(best, *read(key)), mir::Statement::Set(result, *read(held))],
                    otherwise: Vec::new(),
                };
                let empty = mir::Expression::Binary(mir::Binary::Equal, Type::Int, count(), int(0));
                (
                    element,
                    None,
                    Some(vec![mir::Statement::Set(key, answer()), kept]),
                    vec![found(empty, thrown("The list is empty.")), returned(*read(result))],
                )
            }
            (b"associateBy", true) => {
                let text = text(given)?;
                (
                    Type::Table { text, values: element.element() },
                    Some(table(given)),
                    Some(vec![put(answer(), Some(*read(held)), given)]),
                    vec![returned(*read(result))],
                )
            }
            (b"sortedBy" | b"sortedByDescending", true) => {
                let symbol = sorting(element, given)?;
                let descending = mir::Expression::Bool(name == b"sortedByDescending");
                let sorted = mir::Expression::Given(
                    symbol,
                    Type::List(element.element()),
                    vec![*read(list), *read(result), descending],
                );
                (
                    Type::List(given.element()),
                    Some(mir::Expression::List(given.element(), Vec::new())),
                    Some(vec![mir::Statement::Append(mir::Place::Local(result), answer())]),
                    vec![returned(sorted)],
                )
            }
            (b"flatMap", true) if matches!(given, Type::List(_)) => {
                let Type::List(gathered) = given else {
                    return None;
                };
                let place = Box::new(mir::Place::Local(result));
                let extend = mir::Expression::Mutate(gathered.extending(), place, vec![answer()], None);
                (
                    given,
                    Some(mir::Expression::List(gathered, Vec::new())),
                    Some(vec![mir::Statement::Evaluate(extend)]),
                    vec![returned(*read(result))],
                )
            }
            (b"union" | b"intersect" | b"subtract", true) => {
                text(element)?;
                let has = mir::Expression::Has(read(taken), read(held), element);
                let added = put(*read(held), None, element);
                let (start, turn) = match name {
                    b"union" => (*read(taken), added),
                    b"intersect" => (empty_set(element), found(has, added)),
                    _ => (empty_set(element), found(mir::Expression::Unary(mir::Unary::Not, Box::new(has)), added)),
                };
                (kind, Some(start), Some(vec![turn]), vec![returned(*read(result))])
            }
            (b"isSubsetOf", true) => {
                text(element)?;
                let has = Box::new(mir::Expression::Has(read(taken), read(held), element));
                let lacks = mir::Expression::Unary(mir::Unary::Not, has);
                (
                    Type::Bool,
                    None,
                    Some(vec![found(lacks, returned(mir::Expression::Bool(false)))]),
                    vec![returned(mir::Expression::Bool(true))],
                )
            }
            (b"toSet", false) => {
                let text = if element == Type::Object { false } else { text(element)? };
                (
                    Type::Table { text, values: mir::Element::Word },
                    Some(mir::Expression::Table { key: element, values: mir::Element::Word, entries: Vec::new() }),
                    Some(vec![put(*read(held), None, element)]),
                    vec![returned(*read(result))],
                )
            }
            (b"entries", false) => (
                Type::Table { text: false, values: element.element() },
                Some(table(Type::Int)),
                Some(vec![put(*read(index), Some(*read(held)), Type::Int)]),
                vec![returned(*read(result))],
            ),
            (b"last", false) => {
                let empty = mir::Expression::Binary(mir::Binary::Equal, Type::Int, count(), int(0));
                let at = mir::Expression::Binary(mir::Binary::Subtract, Type::Int, count(), int(1));
                (
                    element,
                    None,
                    None,
                    vec![
                        found(empty, thrown("The list is empty.")),
                        returned(mir::Expression::Index(read(list), Box::new(at), element)),
                    ],
                )
            }
            _ => return None,
        };
        // `sortedBy` gathers a list of the keys, and returns the values it sorts by them.
        let sorts = matches!(name, b"sortedBy" | b"sortedByDescending");
        let returned_type = if sorts { Type::List(element.element()) } else { returns };
        let held_result = if matches!(name, b"minBy" | b"maxBy") { element } else { returns };
        let mut body: Vec<mir::Statement> =
            before.into_iter().map(|value| mir::Statement::Set(result, value)).collect();
        if let Some(turn) = turn {
            let load = mir::Statement::Set(held, mir::Expression::Index(read(list), read(index), element));
            let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
            body.push(mir::Statement::Set(index, *int(0)));
            body.push(mir::Statement::Loop {
                condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count()),
                body: std::iter::once(load).chain(turn).collect(),
                step: vec![mir::Statement::Set(index, next)],
                test_first: true,
            });
        }
        body.extend(after);
        let number = self.number_function();
        self.write_function(
            number,
            mir::Function {
                name: [name, b"$", number.0.to_string().as_bytes()].concat(),
                parameters: 1 + usize::from(function),
                locals: vec![Type::List(element.element()), kind, held_result, Type::Int, element, given, given],
                returns: Some(returned_type),
                asynchronous: false,
                yields: None,
                body,
            },
        );

        Some(number)
    }

    /// The function that gives each element of a `List` of `element`, as an `Iterable` of them does.
    /// Gives each method of `widened` a function of its own in its slot, which gives the `Iterable` of what the method
    /// gives.
    fn widen_slots(&mut self, widened: &[Widened]) {
        for (class, slot, function, parameters, returns, any) in widened {
            let held = mir::Local(parameters.len());
            let arguments = (0..parameters.len()).map(|index| mir::Expression::Local(mir::Local(index))).collect();
            let called = mir::Expression::Call(*function, arguments);
            let Some(converted) = self.iterable_of(returns, called, held, *any) else {
                continue;
            };
            let number = self.number_function();
            let mut locals = parameters.clone();
            locals.push(returns.kind());
            self.write_function(
                number,
                mir::Function {
                    name: b"iterable".to_vec(),
                    parameters: parameters.len(),
                    locals,
                    returns: Some(Type::Async),
                    asynchronous: false,
                    yields: None,
                    body: vec![mir::Statement::Return(Some(converted))],
                },
            );
            if let Some(place) = self.layouts.get_mut(*class).and_then(|class| class.methods.get_mut(*slot)) {
                *place = Some(number);
            }
        }
    }

    /// The `Iterable` of the `List` or `Map` of the type `found` that `collection` gives, which `held` holds. It keeps
    /// what gives the collection back as a value of any type, so an `is` of the `Iterable` asks whether it was a `List`
    /// or a `Map`.
    fn iterable_of(
        &self,
        found: &Concrete,
        collection: mir::Expression,
        held: mir::Local,
        any: bool,
    ) -> Option<mir::Expression> {
        let walk = match found {
            Concrete::List(element) if !matches!(**element, Concrete::Nullable(_)) => {
                self.elements_walk(element.kind(), any)?
            }
            Concrete::Map(key, value)
                if matches!(key.kind(), Type::Int | Type::Text) && !matches!(**value, Concrete::Nullable(_)) =>
            {
                self.entries_walk(found.kind(), key.kind(), value.kind(), any)?
            }
            _ => return None,
        };
        let walked = mir::Expression::Call(walk, vec![mir::Expression::Local(held)]);
        let Some(shape) = any::any_shape(found) else {
            return Some(mir::Expression::Then(
                Box::new(mir::Expression::Assign(held, Box::new(collection))),
                Box::new(walked),
            ));
        };
        let kind = found.kind();
        let number = self.number_function();
        let class = self.add_class(b"lambda", vec![kind], Some(number));
        let read = mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(0))), class, 0);
        self.write_function(
            number,
            mir::Function {
                name: b"lambda".to_vec(),
                parameters: 1,
                locals: vec![Type::Object],
                returns: Some(Type::Mixed),
                asynchronous: false,
                yields: None,
                body: vec![mir::Statement::Return(Some(mir::Expression::Collected(shape, Box::new(read))))],
            },
        );
        let source = mir::Expression::Initialize(
            Box::new(mir::Expression::Allocate(class)),
            class,
            vec![(0, mir::Expression::Local(held))],
        );
        let kept = mir::Expression::Kept(Box::new(walked), Box::new(source));

        Some(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(collection))), Box::new(kept)))
    }

    /// The function that gives each entry of a `Map` of the type `table` as a tuple of its key and its value, which it
    /// takes first.
    fn entries_walk(&self, table: Type, key: Type, value: Type, any: bool) -> Option<mir::FunctionId> {
        let [map, keys, values, index] = [0, 1, 2, 3].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let pair = vec![key, value];
        let at = |list, kind| mir::Expression::Index(read(list), read(index), kind);
        let (entry, gives) = if any {
            let held = vec![boxed_as_any(key, at(keys, key))?, boxed_as_any(value, at(values, value))?];
            let listed = mir::Expression::List(mir::Element::Mixed, held);

            (mir::Expression::Collected(b"La".to_vec(), Box::new(listed)), Type::Mixed)
        } else {
            let class = self.add_class(b"tuple", pair.clone(), None);
            let entry = mir::Expression::Initialize(
                Box::new(mir::Expression::Allocate(class)),
                class,
                vec![(0, at(keys, key)), (1, at(values, value))],
            );

            (entry, tuple_type(pair))
        };
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), Box::new(mir::Expression::Int(1)));
        let body = vec![
            mir::Statement::Set(keys, mir::Expression::Keys(read(map), key, None)),
            mir::Statement::Set(values, mir::Expression::Values(read(map), value, None)),
            mir::Statement::Set(index, mir::Expression::Int(0)),
            mir::Statement::Loop {
                condition: mir::Expression::Binary(
                    mir::Binary::Less,
                    Type::Int,
                    read(index),
                    Box::new(mir::Expression::Count(read(keys))),
                ),
                body: vec![mir::Statement::Yield(entry)],
                step: vec![mir::Statement::Set(index, next)],
                test_first: true,
            },
        ];
        let number = self.number_function();
        self.write_function(
            number,
            mir::Function {
                name: [ELEMENTS, b"$", number.0.to_string().as_bytes()].concat(),
                parameters: 1,
                locals: vec![table, Type::List(key.element()), Type::List(value.element()), Type::Int],
                returns: None,
                asynchronous: false,
                yields: Some(gives),
                body,
            },
        );

        Some(number)
    }

    /// The function that gives each element of a `List` in turn, as itself or, where `any` is set, as a value of any
    /// type.
    fn elements_walk(&self, element: Type, any: bool) -> Option<mir::FunctionId> {
        let [list, index] = [0, 1].map(mir::Local);
        let item = mir::Expression::Index(
            Box::new(mir::Expression::Local(list)),
            Box::new(mir::Expression::Local(index)),
            element,
        );
        let (item, gives) = if any { (boxed_as_any(element, item)?, Type::Mixed) } else { (item, element) };
        let read = |local| Box::new(mir::Expression::Local(local));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), Box::new(mir::Expression::Int(1)));
        let body = vec![
            mir::Statement::Set(index, mir::Expression::Int(0)),
            mir::Statement::Loop {
                condition: mir::Expression::Binary(
                    mir::Binary::Less,
                    Type::Int,
                    read(index),
                    Box::new(mir::Expression::Count(read(list))),
                ),
                body: vec![mir::Statement::Yield(item)],
                step: vec![mir::Statement::Set(index, next)],
                test_first: true,
            },
        ];
        let number = self.number_function();
        self.write_function(
            number,
            mir::Function {
                name: [ELEMENTS, b"$", number.0.to_string().as_bytes()].concat(),
                parameters: 1,
                locals: vec![Type::List(element.element()), Type::Int],
                returns: None,
                asynchronous: false,
                yields: Some(gives),
                body,
            },
        );

        Some(number)
    }

    /// Writes a function of the compiler's own, and gives its number.
    fn written(
        &self,
        name: &str,
        parameters: usize,
        locals: Vec<Type>,
        returns: Type,
        body: Vec<mir::Statement>,
    ) -> mir::FunctionId {
        let number = self.number_function();
        let name = format!("{name}${}", number.0).into_bytes();
        let returns = Some(returns);
        let function = mir::Function { name, parameters, locals, returns, asynchronous: false, yields: None, body };
        self.write_function(number, function);

        number
    }

    /// The function of a `List`'s `sortedWith`: a merge sort, which keeps equal values in their order.
    fn merge_sort(&self, element: Type, kind: Type) -> mir::FunctionId {
        let comparison = || Box::new(mir::Expression::Local(mir::Local(0)));

        self.merged(element, kind, |left, right| {
            mir::Expression::Invoke(0, Some(Type::Int), vec![*comparison(), left, right])
        })
    }

    /// The function that sorts a list, which keeps in their order two values `compare` gives 0 for. It takes the list,
    /// then a value of the type `kind`, which `compare` can read.
    fn merged(
        &self,
        element: Type,
        kind: Type,
        compare: impl FnOnce(mir::Expression, mir::Expression) -> mir::Expression,
    ) -> mir::FunctionId {
        let read = |local| mir::Expression::Local(mir::Local(local));
        // The order reads what `compare` does as its first local, and the function that sorts as its second.
        let compared = vec![mir::Statement::Return(Some(compare(read(1), read(2))))];
        let order = self.written("order", 3, vec![kind, element, element], Type::Int, compared);
        let whole = Type::List(element.element());
        let sorted = mir::Expression::Sorted(order, element, Box::new(read(0)), Box::new(read(1)));

        self.written("sortedWith", 2, vec![whole, kind], whole, vec![mir::Statement::Return(Some(sorted))])
    }

    /// The function that says whether two values of the type are equal, or none for a type no `==` compares yet.
    fn equality_of(&self, kind: &Concrete) -> Option<mir::FunctionId> {
        let [left, right] = [0, 1].map(|local| mir::Expression::Local(mir::Local(local)));
        let equal = self.equal(kind, left, right)?;
        let locals = vec![kind.kind(), kind.kind()];
        let body = vec![mir::Statement::Return(Some(equal))];

        Some(self.written("==", 2, locals, Type::Bool, body))
    }

    /// Whether `left` and `right`, two values of the type that are read without running code, are equal.
    fn equal(&self, kind: &Concrete, left: mir::Expression, right: mir::Expression) -> Option<mir::Expression> {
        let compare = |kind, left: mir::Expression, right: mir::Expression| {
            mir::Expression::Binary(mir::Binary::Equal, kind, Box::new(left), Box::new(right))
        };

        Some(match kind {
            Concrete::Value(kind @ (Type::Int | Type::Float | Type::Bool | Type::Text)) => compare(*kind, left, right),
            // The checker takes `==` of a union of built-in types, and of no other value of any type.
            Concrete::Value(Type::Mixed) => mir::Expression::Runtime("sharp_any_equals", Type::Bool, vec![left, right]),
            Concrete::Object(held) => match self.equalities.get(held) {
                Some(function) => mir::Expression::Call(*function, vec![left, right]),
                None if self.compared_by_class(held) => {
                    mir::Expression::Runtime("sharp_object_equals", Type::Bool, vec![left, right])
                }
                None => match self.templates.get(&held.class)?.kind {
                    Kind::Enum => compare(Type::Object, left, right),
                    Kind::Union => mir::Expression::Call(self.enum_equality(held)?, vec![left, right]),
                    _ => return None,
                },
            },
            Concrete::Tuple(elements) => {
                let kinds: Vec<Type> = elements.iter().map(Concrete::kind).collect();
                let class = self.add_class(b"tuple", kinds, None);
                let field = |local, index| {
                    mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(local))), class, index)
                };
                let each = elements
                    .iter()
                    .enumerate()
                    .map(|(index, element)| self.equal(element, field(0, index), field(1, index)))
                    .collect::<Option<Vec<_>>>()?;
                let body = each
                    .into_iter()
                    .reduce(|left, right| mir::Expression::And(Box::new(left), Box::new(right)))
                    .unwrap_or(mir::Expression::Bool(true));
                let locals = vec![kind.kind(), kind.kind()];
                let body = vec![mir::Statement::Return(Some(body))];
                let function = self.written("tuple==", 2, locals, Type::Bool, body);

                mir::Expression::Call(function, vec![left, right])
            }
            Concrete::List(element) => {
                match element.as_ref() {
                    // A list of a `T?` holds each element as a value of any type. Objects in one compare by identity,
                    // as a value of any type does, which a `struct` does not.
                    Concrete::Nullable(held) if matches!(**held, Concrete::Object(_)) => return None,
                    Concrete::Nullable(_) => {
                        mir::Expression::Runtime("sharp_any_list_equals", Type::Bool, vec![left, right])
                    }
                    element => mir::Expression::Call(self.list_equality(kind.kind(), element)?, vec![left, right]),
                }
            }
            // Two `Set`s are equal when they hold the same elements, in any order.
            Concrete::Set(element) if matches!(element.kind(), Type::Int | Type::Text) => {
                mir::Expression::Runtime("sharp_set_equals", Type::Bool, vec![left, right])
            }
            // Two `Map`s are equal when they hold the same keys with equal values, in any order.
            Concrete::Map(_, value) => {
                let held = match value.as_ref() {
                    Concrete::Value(Type::Int) => 0,
                    Concrete::Value(Type::Float) => 1,
                    Concrete::Value(Type::Bool) => 2,
                    Concrete::Value(Type::Text) => 3,
                    _ => return None,
                };
                let arguments = vec![left, right, mir::Expression::Int(held)];

                mir::Expression::Runtime("sharp_map_equals", Type::Bool, arguments)
            }
            Concrete::Nullable(held) => match held.as_ref() {
                Concrete::Value(value @ (Type::Int | Type::Float | Type::Bool)) => compare(value.maybe(), left, right),
                held => {
                    let is_null = |side: &mir::Expression| Box::new(mir::Expression::IsNull(Box::new(side.clone())));
                    let (left_null, right_null) = (is_null(&left), is_null(&right));
                    let equal = self.equal(held, left, right)?;
                    let present = mir::Expression::Conditional(
                        right_null.clone(),
                        Box::new(mir::Expression::Bool(false)),
                        Box::new(equal),
                    );

                    mir::Expression::Conditional(left_null, right_null, Box::new(present))
                }
            },
            _ => return None,
        })
    }

    /// Whether `held` is an interface whose values compare by the `==` of their own class, spec section 19. An enum
    /// with data compares its cases by a function of the enum, which no class names.
    fn compared_by_class(&self, held: &Instance) -> bool {
        self.interfaces.contains_key(&held.class)
            && !self.templates.values().any(|template| {
                template.kind == Kind::Union
                    && closure(&self.interfaces, &template.implements, &[]).iter().any(|it| it.class == held.class)
            })
    }

    /// The function that says whether two values of the enum with data hold the same case and equal values in it. An
    /// enum that holds itself calls the function again.
    fn enum_equality(&self, instance: &Instance) -> Option<mir::FunctionId> {
        let instance = enum_of(&self.templates, instance).unwrap_or_else(|| instance.clone());
        let found = self.added.lock().unwrap_or_else(PoisonError::into_inner).enum_equalities.get(&instance).copied();
        if found.is_some() {
            return found;
        }
        let number = self.number_function();
        self.added.lock().unwrap_or_else(PoisonError::into_inner).enum_equalities.insert(instance.clone(), number);
        let [left, right] = [0, 1].map(mir::Local);
        let mut body = Vec::new();
        for (tag, case) in case_classes(&self.templates, &instance) {
            let template = self.templates.get(&case.class)?;
            // A case the program never holds has no class, and no value of it is ever compared.
            let Some(info) = self.classes.get(&case) else {
                continue;
            };
            let mut same = is_case(right, info.id, tag);
            for (slot, (_, written)) in template.fields.iter().enumerate().skip(TAG + 1) {
                let field = |local| mir::Expression::Field(Box::new(mir::Expression::Local(local)), info.id, slot);
                let equal = self.equal(&written.with(&info.arguments)?, field(left), field(right))?;
                same = mir::Expression::And(Box::new(same), Box::new(equal));
            }
            body.push(mir::Statement::If {
                condition: is_case(left, info.id, tag),
                then: vec![mir::Statement::Return(Some(same))],
                otherwise: Vec::new(),
            });
        }
        body.push(mir::Statement::Return(Some(mir::Expression::Bool(false))));
        let name = format!("enum==${}", number.0).into_bytes();
        let function = mir::Function {
            name,
            parameters: 2,
            locals: vec![Type::Object; 2],
            returns: Some(Type::Bool),
            asynchronous: false,
            yields: None,
            body,
        };
        self.write_function(number, function);

        Some(number)
    }

    /// The function that says whether two `List`s hold equal values in the same order.
    fn list_equality(&self, kind: Type, element: &Concrete) -> Option<mir::FunctionId> {
        let [left, right, index] = [0, 1, 2].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let count = |list| Box::new(mir::Expression::Count(read(list)));
        let at = |list| mir::Expression::Index(read(list), read(index), element.kind());
        let equal = self.equal(element, at(left), at(right))?;
        let differ = |condition| mir::Statement::If {
            condition,
            then: vec![mir::Statement::Return(Some(mir::Expression::Bool(false)))],
            otherwise: Vec::new(),
        };
        let lengths = mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, count(left), count(right));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count(left)),
            body: vec![differ(mir::Expression::Unary(mir::Unary::Not, Box::new(equal)))],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let body = vec![
            differ(lengths),
            mir::Statement::Set(index, *int(0)),
            each,
            mir::Statement::Return(Some(mir::Expression::Bool(true))),
        ];

        Some(self.written("List==", 2, vec![kind, kind, Type::Int], Type::Bool, body))
    }

    /// The function that gives where a `List` first holds a value equal to another by `==`, or -1.
    fn list_position(&self, kind: Type, element: &Concrete, value: Type) -> Option<mir::FunctionId> {
        let [list, sought, index] = [0, 1, 2].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let held = mir::Expression::Index(read(list), read(index), element.kind());
        let equal = self.equal(element, held, mir::Expression::Local(sought))?;
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(list)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![mir::Statement::If {
                condition: equal,
                then: vec![mir::Statement::Return(Some(mir::Expression::Local(index)))],
                otherwise: Vec::new(),
            }],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let body = vec![mir::Statement::Set(index, *int(0)), each, mir::Statement::Return(Some(*int(-1)))];

        Some(self.written("List.position", 2, vec![kind, value, Type::Int], Type::Int, body))
    }

    /// Below 0 when `left` sorts before `right`, 0 when neither does, and above 0 otherwise. Null sorts first, and a
    /// tuple element by element.
    fn order(
        &self,
        kind: &Concrete,
        left: mir::Expression,
        right: mir::Expression,
        operator: &dyn Fn(&Instance) -> Option<mir::FunctionId>,
    ) -> Option<mir::Expression> {
        let int = |value| Box::new(mir::Expression::Int(value));
        let pick = |condition, then, otherwise| mir::Expression::Conditional(Box::new(condition), then, otherwise);
        let compare = |operator, kind, left: &mir::Expression, right: &mir::Expression| {
            mir::Expression::Binary(operator, kind, Box::new(left.clone()), Box::new(right.clone()))
        };

        Some(match kind {
            Concrete::Value(kind @ (Type::Int | Type::Float | Type::Text)) => {
                let after = compare(mir::Binary::Greater, *kind, &left, &right);
                let before = compare(mir::Binary::Less, *kind, &left, &right);

                pick(before, int(-1), Box::new(pick(after, int(1), int(0))))
            }
            Concrete::Value(Type::Bool) => {
                let same = compare(mir::Binary::Equal, Type::Bool, &left, &right);

                pick(same, int(0), Box::new(pick(left, int(1), int(-1))))
            }
            Concrete::Tuple(elements) => {
                mir::Expression::Call(self.tuple_order(elements, operator)?, vec![left, right])
            }
            Concrete::Object(instance) => mir::Expression::Call(operator(instance)?, vec![left, right]),
            Concrete::Nullable(held) => {
                let is_null = |side: &mir::Expression| mir::Expression::IsNull(Box::new(side.clone()));
                let (left_null, right_null) = (is_null(&left), is_null(&right));
                let value = |side: mir::Expression| {
                    if held.kind().maybe().is_maybe() { mir::Expression::Unwrap(Box::new(side)) } else { side }
                };
                let present = self.order(held, value(left), value(right), operator)?;
                let first = pick(right_null.clone(), int(0), int(-1));
                let second = pick(right_null, int(1), Box::new(present));

                pick(left_null, Box::new(first), Box::new(second))
            }
            _ => return None,
        })
    }

    /// The function that orders two tuples of the elements.
    fn tuple_order(
        &self,
        elements: &[Concrete],
        operator: &dyn Fn(&Instance) -> Option<mir::FunctionId>,
    ) -> Option<mir::FunctionId> {
        let kinds: Vec<Type> = elements.iter().map(Concrete::kind).collect();
        let class = self.add_class(b"tuple", kinds.clone(), None);
        let order = mir::Local(2);
        let read = || mir::Expression::Local(order);
        let field =
            |local, index| mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(local))), class, index);
        let mut body = Vec::new();
        for (index, element) in elements.iter().enumerate() {
            let compared = self.order(element, field(0, index), field(1, index), operator)?;
            body.push(mir::Statement::Set(order, compared));
            let zero = Box::new(mir::Expression::Int(0));
            body.push(mir::Statement::If {
                condition: mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, Box::new(read()), zero),
                then: vec![mir::Statement::Return(Some(read()))],
                otherwise: Vec::new(),
            });
        }
        body.push(mir::Statement::Return(Some(mir::Expression::Int(0))));
        let tuple = tuple_type(kinds);

        Some(self.written("order", 2, vec![tuple, tuple, Type::Int], Type::Int, body))
    }

    /// The function of a `sortedBy` whose keys `order` orders: it takes the list and the function, pairs the key of each
    /// value with where the value is, sorts the pairs by their keys and gives the values.
    fn sort_by_order(
        &self,
        element: Type,
        kind: Type,
        held: Type,
        order: mir::FunctionId,
        descending: bool,
    ) -> mir::FunctionId {
        let pair = tuple_type(vec![held, Type::Int]);
        let class = self.add_class(b"tuple", vec![held, Type::Int], None);
        let part = |tuple: mir::Expression, index| mir::Expression::Field(Box::new(tuple), class, index);
        let sort = self.merged(pair, Type::Int, |left, right| {
            let (left, right) = if descending { (right, left) } else { (left, right) };

            mir::Expression::Call(order, vec![part(left, 0), part(right, 0)])
        });
        let [list, function, pairs, result, index, value] = [0, 1, 2, 3, 4, 5].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let each = |of: mir::Local, turn: Vec<mir::Statement>| {
            let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
            let count = Box::new(mir::Expression::Count(read(of)));

            [
                mir::Statement::Set(index, *int(0)),
                mir::Statement::Loop {
                    condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
                    body: turn,
                    step: vec![mir::Statement::Set(index, next)],
                    test_first: true,
                },
            ]
        };
        let answer = mir::Expression::Invoke(0, Some(held), vec![*read(function), *read(value)]);
        let paired = mir::Expression::Initialize(
            Box::new(mir::Expression::Allocate(class)),
            class,
            vec![(0, answer), (1, *read(index))],
        );
        let pairing = vec![
            mir::Statement::Set(value, mir::Expression::Index(read(list), read(index), element)),
            mir::Statement::Append(mir::Place::Local(pairs), paired),
        ];
        let sorted = part(mir::Expression::Index(read(pairs), read(index), pair), 1);
        let sorted = mir::Expression::Index(read(list), Box::new(sorted), element);
        let taking = vec![mir::Statement::Append(mir::Place::Local(result), sorted)];
        let whole = Type::List(element.element());
        let held_pairs = Type::List(pair.element());
        let locals = vec![whole, kind, held_pairs, whole, Type::Int, element];
        let mut body = vec![mir::Statement::Set(pairs, mir::Expression::List(pair.element(), Vec::new()))];
        body.extend(each(list, pairing));
        body.push(mir::Statement::Set(pairs, mir::Expression::Call(sort, vec![*read(pairs), *int(0)])));
        body.push(mir::Statement::Set(result, mir::Expression::List(element.element(), Vec::new())));
        body.extend(each(pairs, taking));
        body.push(mir::Statement::Return(Some(*read(result))));

        self.written("sortedBy", 2, locals, whole, body)
    }

    /// The function that gives what `operation` makes of the value so far and each element in turn, from the first
    /// value. It takes the list, the function, then the first value.
    fn fold(&self, element: Type, kind: Type, result: Type) -> mir::FunctionId {
        let [list, operation, held, index, value] = [0, 1, 2, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let each = mir::Expression::Index(read(list), read(index), element);
        let count = Box::new(mir::Expression::Count(read(list)));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let made = mir::Expression::Invoke(0, Some(result), vec![*read(operation), *read(held), *read(value)]);
        let locals = vec![Type::List(element.element()), kind, result, Type::Int, element];
        let body = vec![
            mir::Statement::Set(index, *int(0)),
            mir::Statement::Loop {
                condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
                body: vec![mir::Statement::Set(value, each), mir::Statement::Set(held, made)],
                step: vec![mir::Statement::Set(index, next)],
                test_first: true,
            },
            mir::Statement::Return(Some(*read(held))),
        ];

        self.written("fold", 3, locals, result, body)
    }

    /// The function of `groupBy`: each value of a list, in the `List` of its key. The map lets go of a group while the
    /// value is added, so the group is added to in place.
    fn group(&self, element: Type, kind: Type, given: Type) -> Option<mir::FunctionId> {
        let text = match given {
            Type::Int | Type::Object => false,
            Type::Text => true,
            _ => return None,
        };
        let [list, function, result, index, held, key, members] = [0, 1, 2, 3, 4, 5, 6].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let group = Type::List(element.element());
        let grouped = Type::Table { text, values: mir::Element::Counted };
        let empty = || mir::Expression::List(element.element(), Vec::new());
        let put = |value: mir::Expression| {
            mir::Statement::Evaluate(mir::Expression::Put(
                Box::new(mir::Place::Local(result)),
                read(key),
                Some(Box::new(value)),
                given,
            ))
        };
        // The table gets the group back once it has the element, so nothing copies it.
        let taken = [
            mir::Statement::Set(
                members,
                mir::Expression::Take(Box::new(mir::Place::Local(result)), read(key), Some(given), group),
            ),
            mir::Statement::If {
                condition: mir::Expression::IsNull(read(members)),
                then: vec![mir::Statement::Set(members, empty())],
                otherwise: Vec::new(),
            },
        ];
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(list)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: [
                mir::Statement::Set(held, mir::Expression::Index(read(list), read(index), element)),
                mir::Statement::Set(key, mir::Expression::Invoke(0, Some(given), vec![*read(function), *read(held)])),
            ]
            .into_iter()
            .chain(taken)
            .chain([mir::Statement::Append(mir::Place::Local(members), *read(held)), put(*read(members))])
            .collect(),
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let locals = vec![group, kind, grouped, Type::Int, element, given, group];
        let body = vec![
            mir::Statement::Set(
                result,
                mir::Expression::Table { key: given, values: mir::Element::Counted, entries: Vec::new() },
            ),
            mir::Statement::Set(index, *int(0)),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];

        Some(self.written("groupBy", 2, locals, grouped, body))
    }

    /// The function of a `Map`'s `filter`: the entries whose value the function keeps, under their keys.
    fn filter_entries(&self, key: Type, value: Type, kind: Type) -> mir::FunctionId {
        let [keys, function, map, result, index, held, found] = [0, 1, 2, 3, 4, 5, 6].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let table = Type::Table { text: key == Type::Text, values: value.element() };
        let kept = mir::Statement::If {
            condition: mir::Expression::Invoke(0, Some(Type::Bool), vec![*read(function), *read(found)]),
            then: vec![mir::Statement::Evaluate(mir::Expression::Put(
                Box::new(mir::Place::Local(result)),
                read(held),
                Some(read(found)),
                key,
            ))],
            otherwise: Vec::new(),
        };
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(keys)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![
                mir::Statement::Set(held, mir::Expression::Index(read(keys), read(index), key)),
                mir::Statement::Set(found, stored(*read(map), *read(held), key, value)),
                kept,
            ],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let entries = mir::Expression::Table { key, values: value.element(), entries: Vec::new() };
        let locals = vec![Type::List(key.element()), kind, table, table, Type::Int, key, value];
        let body = vec![
            mir::Statement::Set(result, entries),
            mir::Statement::Set(index, *int(0)),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];

        self.written("filter", 3, locals, table, body)
    }

    /// Numbers a lambda's function, which [`Self::write_function`] then gives.
    fn number_function(&self) -> mir::FunctionId {
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        added.functions.push(None);

        mir::FunctionId(self.first_added_function + added.functions.len() - 1)
    }

    fn write_function(&self, number: mir::FunctionId, mut function: mir::Function) {
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        // A lambda's function is its class's `__invoke`.
        if function.name == b"lambda"
            && let Some(class) = added.classes.iter().find(|class| class.methods.first() == Some(&Some(number)))
        {
            function.name = [class.name.as_slice(), b"::__invoke"].concat();
        }
        if let Some(place) = added.functions.get_mut(number.0 - self.first_added_function) {
            *place = Some(function);
        }
    }

    /// Gives the lambda's class the parameters its function takes, which a call by name checks.
    fn sign_lambda(&self, class: mir::ClassId, function: mir::FunctionId, taken: Vec<mir::Taken>) {
        let mut added = self.added.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(class) = added.classes.get_mut(class.0 - self.layouts.len()) {
            class.signatures.push((function, taken));
        }
    }
}

/// The constructor of a case that carries data: it writes the case's tag, then each field from its parameter.
fn carry(
    class: mir::ClassId,
    name: &[u8],
    tag: i64,
    value: Option<&mir::CaseValue>,
    parameters: &[Type],
) -> mir::Function {
    let object = || Box::new(mir::Expression::Local(mir::Local(0)));
    let write =
        |index, value| mir::Statement::Evaluate(mir::Expression::SetField(object(), class, index, Box::new(value)));
    let mut body = vec![write(TAG, mir::Expression::Int(tag))];
    body.extend(value.map(|value| {
        let value = match value {
            mir::CaseValue::Int(value) => mir::Expression::Int(*value),
            mir::CaseValue::Text(text) => mir::Expression::Text(text.clone()),
        };
        write(TAG + 1, value)
    }));
    let before = usize::from(value.is_some());
    body.extend((1..=parameters.len()).map(|index| write(before + index, mir::Expression::Local(mir::Local(index)))));

    mir::Function {
        name: [name, b"::", CONSTRUCTOR].concat(),
        parameters: parameters.len() + 1,
        locals: [&[Type::Object], parameters].concat(),
        returns: None,
        asynchronous: false,
        yields: None,
        body,
    }
}

/// The interfaces that a declaration with these type parameters' types names in `direct`, and those they extend.
fn closure(
    interfaces: &HashMap<Vec<u8>, Declared>,
    direct: &[(Vec<u8>, Vec<Written>)],
    arguments: &[(Vec<u8>, Concrete)],
) -> Vec<Instance> {
    let instances = |named: &[(Vec<u8>, Vec<Written>)], arguments: &[(Vec<u8>, Concrete)]| {
        named
            .iter()
            .filter_map(|(class, written)| {
                let arguments = written.iter().map(|written| written.with(arguments)).collect::<Option<_>>()?;

                Some(Instance { class: class.clone(), arguments })
            })
            .collect::<Vec<_>>()
    };
    let mut found = instances(direct, arguments);
    let mut index = 0;
    while let Some(instance) = found.get(index).cloned() {
        if let Some(interface) = interfaces.get(&instance.class)
            && let Some(arguments) = bound(&interface.type_parameters, &instance.arguments)
        {
            for parent in instances(&interface.implements, &arguments) {
                if !found.contains(&parent) {
                    found.push(parent);
                }
            }
        }
        // A class of an `out` argument is an `Object` there too, so an `I<Badge>` is an `I<Object>`.
        if let Some(interface) = interfaces.get(&instance.class) {
            let arguments = instance.arguments.iter().enumerate().map(|(at, argument)| match argument {
                Concrete::Object(_) if interface.covariant.get(at) == Some(&true) => Concrete::Value(Type::Object),
                argument => argument.clone(),
            });
            let widened = Instance { class: instance.class.clone(), arguments: arguments.collect() };
            if !found.contains(&widened) {
                found.push(widened);
            }
        }
        index += 1;
    }

    found
}

/// `instance`, an interface, and every interface it extends.
fn with_parents(interfaces: &HashMap<Vec<u8>, Declared>, instance: &Instance) -> Vec<Instance> {
    let mut found = vec![instance.clone()];
    if let Some(interface) = interfaces.get(&instance.class)
        && let Some(arguments) = bound(&interface.type_parameters, &instance.arguments)
    {
        found.extend(closure(interfaces, &interface.implements, &arguments));
    }

    found
}

/// Each method's signature, by its class, its name and its type arguments.
type Signatures = HashMap<(Instance, Vec<u8>, Vec<Concrete>), Arc<Signature>>;

/// The body that the most derived of `implemented` gives `name`.
fn given_body<'signature>(
    interfaces: &HashMap<Vec<u8>, Declared>,
    signatures: &'signature Signatures,
    implemented: &[Instance],
    name: &[u8],
) -> Option<&'signature Arc<Signature>> {
    let given: Vec<&Instance> = implemented
        .iter()
        .filter(|given| {
            interfaces.get(&given.class).is_some_and(|given| given.defaults.iter().any(|body| body == name))
        })
        .collect();
    let most = given.iter().find(|most| {
        let extended = with_parents(interfaces, most);
        given.iter().all(|other| extended.contains(other))
    })?;

    signatures.get(&((*most).clone(), name.to_vec(), Vec::new()))
}

/// The function that gives what `method` gives for its object, as a value of any type. None for a value `Any` can't
/// hold.
fn json_read(owner: &[u8], name: &[u8], method: mir::FunctionId, gives: &Concrete) -> Option<mir::Function> {
    let call = mir::Expression::Call(method, vec![mir::Expression::Local(mir::Local(0))]);
    let value = match gives {
        Concrete::Value(Type::Mixed) => call,
        gives => mir::Expression::Collected(any::any_shape(gives)?, Box::new(call)),
    };

    Some(mir::Function {
        name: [owner, b"::", name, b"::json"].concat(),
        parameters: 1,
        locals: vec![Type::Object],
        returns: Some(Type::Mixed),
        asynchronous: false,
        yields: None,
        body: vec![mir::Statement::Return(Some(value))],
    })
}

/// The read of a field as the property an interface states.
fn getter(class: mir::ClassId, name: &[u8], field: usize, returns: Type) -> mir::Function {
    let read = mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(0))), class, field);

    mir::Function {
        name: [name, b"::get"].concat(),
        parameters: 1,
        locals: vec![Type::Object],
        returns: Some(returns),
        asynchronous: false,
        yields: None,
        body: vec![mir::Statement::Return(Some(read))],
    }
}

/// The function that runs the call of `main`, and gives what `main` gives.
/// A `[Test]` method, which a test program runs on a new object of its class.
struct TestMethod {
    instance: Instance,
    class: Vec<u8>,
    method: Vec<u8>,
    /// The file that declares the class, whose test module serves it.
    file: Vec<u8>,
    /// How `sharp test` shows this run, as `adds(1)`.
    label: Vec<u8>,
    arguments: Vec<mir::Expression>,
    function: mir::FunctionId,
    /// What an `async` method's `Async` gives.
    gives: Option<Option<Type>>,
}

/// The body of a test program: it names the tests `sharp test` lists, then runs its share of them, each with what it
/// threw, in the lines `sharp test` reads.
fn test_run(container: &mut Container<'_>, tested: &[TestMethod]) -> Result<mir::Function, String> {
    let told = |symbol, given| mir::Statement::Evaluate(mir::Expression::Runtime(symbol, Type::Bool, given));
    // `sharp test` names a test as PHP writes its class.
    let named = |test: &TestMethod| {
        let class = test.class.split(|&byte| byte == b'.').collect::<Vec<_>>().join(&b'\\');

        mir::Expression::Text([class.as_slice(), b"::", &test.method].concat())
    };
    let mut body = Vec::new();
    let at = |run: usize| mir::Expression::Int(run as i64);
    for (run, test) in tested.iter().enumerate() {
        let label = mir::Expression::Text(test.label.clone());
        body.push(told("sharp_test_add", vec![at(run), named(test), label]));
    }
    body.push(told("sharp_test_list", Vec::new()));
    let mut runs = Vec::new();
    for test in tested {
        // Each run gets its own services, as its own object.
        container.built.clear();
        container.test = Some(test.file.clone());
        let receiver = container.object(&test.instance)?;
        let passed = std::iter::once(receiver).chain(test.arguments.iter().cloned()).collect();
        let call = mir::Expression::Call(test.function, passed);
        let call = match test.gives {
            Some(gives) => mir::Expression::Await(Box::new(call), gives),
            None => call,
        };
        let held = |(local, dispose)| (mir::Expression::Local(local), dispose);
        runs.push((call, std::mem::take(&mut container.disposed).into_iter().map(held).collect()));
    }
    let mut locals = std::mem::take(&mut container.locals);
    for (run, (call, disposed)) in runs.into_iter().enumerate() {
        let thrown = mir::Local(locals.len());
        locals.push(Type::Object);
        let failed = told("sharp_test_failed", vec![at(run), mir::Expression::Local(thrown)]);
        // A test that passed still fails when a service's `dispose` throws.
        let mut tested = disposing(vec![mir::Statement::Evaluate(call)], disposed);
        tested.push(told("sharp_test_passed", vec![at(run)]));
        let ran = mir::Statement::Try {
            body: tested,
            catches: vec![mir::Catch { types: Vec::new(), plain: Vec::new(), local: Some(thrown), body: vec![failed] }],
            finally: Vec::new(),
        };
        let condition = mir::Expression::Runtime("sharp_test_runs", Type::Bool, vec![at(run)]);
        body.push(mir::Statement::If { condition, then: vec![ran], otherwise: Vec::new() });
    }
    body.push(mir::Statement::Return(None));
    let mut start = start_of(mir::Expression::Null(Type::Object), None);
    start.locals = locals;
    start.body = body;

    Ok(start)
}

/// The `Async` of a type that a function gives at once or in its `Async`, as `T|Async<T>` says.
fn either_async(one: Concrete, other: Concrete) -> Option<Concrete> {
    match (one, other) {
        (Concrete::Async(Some(gives)), value) | (value, Concrete::Async(Some(gives))) if *gives == value => {
            Some(Concrete::Async(Some(gives)))
        }
        _ => None,
    }
}

/// Whether a `main` that returns this gives an `ExitCode`, or a `Result` of one, at once or when awaited.
fn gives_exit_code(returns: Option<&Written>) -> bool {
    let exits = |concrete: &Concrete| matches!(concrete, Concrete::Object(held) if held.class == EXIT_CODE);
    if let Some(Written::Class(_, arguments)) = result_of(returns) {
        return matches!(arguments.first(), Some(Written::Class(class, _)) if class.eq_ignore_ascii_case(EXIT_CODE));
    }

    match returns.and_then(|returns| returns.with(&[])) {
        Some(Concrete::Async(Some(awaited))) => exits(&awaited),
        Some(returned) => exits(&returned),
        None => false,
    }
}

/// The `Result` a method that returns `returns` gives, at once or once it is awaited, where it gives one.
fn result_of(returns: Option<&Written>) -> Option<&Written> {
    match returns {
        Some(written @ Written::Class(class, _)) if class.eq_ignore_ascii_case(b"sharp\\result") => Some(written),
        Some(Written::Async(gives)) => result_of(gives.as_deref()),
        _ => None,
    }
}

/// How the program reads a `main` that gives a `Result`.
struct ResultMain {
    /// The number `Ok` holds as its tag.
    tag: i64,
    ok: mir::ClassId,
    err: mir::ClassId,
    /// The slot of an error's message.
    message: usize,
}

/// How to read what a `main` that returns `returns` gives, where that is a `Result`.
fn result_main(
    templates: &HashMap<Vec<u8>, Declared>,
    slots: &HashMap<(Instance, Vec<u8>), Slot>,
    classes: &HashMap<Instance, Arc<ClassInfo>>,
    returns: Option<&Written>,
) -> Result<Option<ResultMain>, String> {
    let Some(Written::Class(..)) = result_of(returns) else {
        return Ok(None);
    };
    let unheld = || "The standard library's `Result` is not as `main` reads it.".to_owned();
    let Some(Concrete::Object(result)) = result_of(returns).and_then(|written| written.with(&[])) else {
        return Err(unheld());
    };
    // Each case is a class of the enum's, which holds its value after the tag.
    let case = |case: &[u8]| {
        let instance = Instance { class: case.to_vec(), ..result.clone() };
        classes.get(&instance).map(|info| info.id).ok_or_else(unheld)
    };
    let [ok, err] = RESULT_CASES;
    let tag = templates
        .get(ok)
        .and_then(|ok| match ok.cases.first() {
            Some((_, Some(mir::CaseValue::Int(tag)))) => Some(*tag),
            _ => None,
        })
        .ok_or_else(unheld)?;
    let (ok, err) = (case(ok)?, case(err)?);
    let error = Instance { class: b"sharp\\error".to_vec(), arguments: Vec::new() };
    let message = slots.get(&(error, b"message".to_vec())).ok_or_else(unheld)?.index;

    Ok(Some(ResultMain { tag, ok, err, message }))
}

/// Has `start`, which returns what the program's `main` gives, return its status: the `code` of its `ExitCode`.
fn exit_with_code(
    start: &mut mir::Function,
    locals: &mut Vec<Type>,
    classes: &HashMap<Instance, Arc<ClassInfo>>,
    result: Option<&ResultMain>,
) -> Result<(), String> {
    let instance = Instance { class: EXIT_CODE.to_vec(), arguments: Vec::new() };
    let class = classes.get(&instance).and_then(|class| Some((class.id, class.fields.get(b"code".as_slice())?.0)));
    let (class, code) = class.ok_or_else(|| "The program gives an `ExitCode` that it never makes.".to_owned())?;
    let code_of = |value| mir::Expression::Field(Box::new(value), class, code);
    let held = mir::Local(locals.len());
    if result.is_some() {
        locals.push(Type::Object);
    }
    for statement in &mut start.body {
        if let mir::Statement::Return(Some(given)) = statement {
            let made = std::mem::replace(given, mir::Expression::Int(0));
            *given = match result {
                None => code_of(made),
                // A `Result`'s `Ok` ends the program with its code, and its `Err` with 1 after it says why.
                Some(&ResultMain { tag, ok, err, message }) => {
                    let data = |case| mir::Expression::Field(Box::new(mir::Expression::Local(held)), case, 1);
                    let why = mir::Expression::Invoke(message, Some(Type::Text), vec![data(err)]);
                    let line = mir::Expression::Join(vec![
                        mir::Expression::Text(b"Error: ".to_vec()),
                        why,
                        mir::Expression::Text(b"\n".to_vec()),
                    ]);
                    let said = mir::Expression::Runtime("sharp_console_write_error", Type::Bool, vec![line]);
                    let failed = mir::Expression::Then(Box::new(said), Box::new(mir::Expression::Int(1)));
                    let chosen = mir::Expression::Conditional(
                        Box::new(is_case(held, ok, tag)),
                        Box::new(code_of(data(ok))),
                        Box::new(failed),
                    );

                    mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(made))), Box::new(chosen))
                }
            };
        }
    }
    start.returns = Some(Type::Int);

    Ok(())
}

/// Whether a file of a console project may declare a program that runs by its path: one of the project's own folder
/// `app/`, but for the files a web app or the standard library gives the program.
fn is_other_program(file: &[u8]) -> bool {
    file.starts_with(b"app/") && file.ends_with(b".sharp") && file != web::ENTRY.as_bytes()
}

/// The start of a project of several programs: the one whose file the first argument names, else the first, each of
/// them a function of no parameter that gives a status or nothing.
fn choosing_start(
    others: &[(Vec<u8>, mir::FunctionId, Option<Type>)],
    first: (mir::FunctionId, Option<Type>),
) -> mir::Function {
    let runs = |(id, returns): (mir::FunctionId, Option<Type>)| -> Vec<mir::Statement> {
        let call = mir::Expression::Call(id, Vec::new());
        match returns {
            Some(_) => vec![mir::Statement::Return(Some(call))],
            None => vec![mir::Statement::Evaluate(call), mir::Statement::Return(Some(mir::Expression::Int(0)))],
        }
    };
    let mut body: Vec<mir::Statement> = others
        .iter()
        .map(|(file, id, returns)| mir::Statement::If {
            condition: mir::Expression::Runtime(
                "sharp_program_is",
                Type::Bool,
                vec![mir::Expression::Text(file.clone())],
            ),
            then: runs((*id, *returns)),
            otherwise: Vec::new(),
        })
        .collect();
    body.extend(runs(first));

    mir::Function {
        name: b"start".to_vec(),
        parameters: 0,
        locals: Vec::new(),
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body,
    }
}

fn start_of(call: mir::Expression, returns: Option<Type>) -> mir::Function {
    let body = match returns {
        Some(_) => vec![mir::Statement::Return(Some(call))],
        None => vec![mir::Statement::Evaluate(call), mir::Statement::Return(None)],
    };

    let name = b"start".to_vec();

    mir::Function { name, parameters: 0, locals: Vec::new(), returns, asynchronous: false, yields: None, body }
}

/// The values the `return`s of a lambda's block give, those of the lambdas inside it left out.
fn returned<'code, 'program>(block: &'code Block<'program>) -> Vec<&'code Expression<'program>> {
    let inner: Vec<Span> = Node::Block(block)
        .filter_map(|node| match node {
            Node::ArrowFunction(lambda) => Some(lambda.span()),
            Node::Closure(lambda) => Some(lambda.span()),
            _ => None,
        })
        .into_iter()
        .collect();

    Node::Block(block)
        .filter_map(|node| match node {
            Node::Return(written) => written.value,
            _ => None,
        })
        .into_iter()
        .filter(|value| {
            let place = value.span();

            !inner
                .iter()
                .any(|lambda| lambda.start.offset <= place.start.offset && place.end.offset <= lambda.end.offset)
        })
        .collect()
}

/// Has `start` keep the request's `context` in `held` for `main`, then run the route `main` matched.
fn dispatching(
    start: &mut mir::Function,
    held: mir::Local,
    context: mir::Expression,
    dispatch: mir::FunctionId,
    gives: Option<Type>,
) {
    let matched = mir::Expression::Runtime("sharp_route_matched", Type::Bool, Vec::new());
    let call = mir::Expression::Call(dispatch, vec![mir::Expression::Local(held)]);
    let run = mir::Statement::Evaluate(mir::Expression::Await(Box::new(call), gives));
    let route = mir::Statement::If { condition: matched, then: vec![run], otherwise: Vec::new() };
    let end = start.body.len().saturating_sub(1);
    start.body.insert(end, route);
    start.body.insert(0, mir::Statement::Set(held, context));
}

/// The `==` of the struct: each field equals the other's, by its own `==` where it is a struct.
fn equality(name: &[u8], fields: Vec<mir::Expression>) -> mir::Function {
    let equal = fields
        .into_iter()
        .reduce(|left, right| mir::Expression::And(Box::new(left), Box::new(right)))
        .unwrap_or(mir::Expression::Bool(true));

    mir::Function {
        name: [name, b"::=="].concat(),
        parameters: 2,
        locals: vec![Type::Object; 2],
        returns: Some(Type::Bool),
        asynchronous: false,
        yields: None,
        body: vec![mir::Statement::Return(Some(equal))],
    }
}

/// The `==` of a backed struct that computes its value, which `getter` reads.
fn value_equality(getter: mir::FunctionId, returns: Option<Type>, name: &[u8]) -> mir::Function {
    let value = |local| Box::new(mir::Expression::Call(getter, vec![mir::Expression::Local(mir::Local(local))]));
    let kind = returns.unwrap_or(Type::Int);

    mir::Function {
        name: [name, b"::=="].concat(),
        parameters: 2,
        locals: vec![Type::Object; 2],
        returns: Some(Type::Bool),
        asynchronous: false,
        yields: None,
        body: vec![mir::Statement::Return(Some(mir::Expression::Binary(mir::Binary::Equal, kind, value(0), value(1))))],
    }
}

/// The `hash()` of a struct, which gives `hash` for the struct it takes.
fn hash_function(name: &[u8], hash: mir::Expression) -> mir::Function {
    mir::Function {
        name: [name, b"::hash"].concat(),
        parameters: 1,
        locals: vec![Type::Object],
        returns: Some(Type::Int),
        asynchronous: false,
        yields: None,
        body: vec![mir::Statement::Return(Some(hash))],
    }
}

/// The `hash()` of a backed struct that computes its value, which `getter` reads.
fn value_hash(getter: mir::FunctionId, returns: Option<Type>, name: &[u8]) -> mir::Function {
    let value = mir::Expression::Call(getter, vec![mir::Expression::Local(mir::Local(0))]);
    let symbol = if returns == Some(Type::Text) { "sharp_hash_text" } else { "sharp_hash_int" };

    hash_function(name, mir::Expression::Runtime(symbol, Type::Int, vec![mir::Expression::Int(0), value]))
}

/// The classes `checked` declares.
///
/// # Errors
///
/// Returns the first declaration that is not compiled yet.
pub fn declare(
    checked: &CheckedProgram<'_>,
    codebase: &CodebaseMetadata,
    tests: bool,
    effects: &Effects,
) -> Result<Vec<Declared>, Unsupported> {
    let effects = Some(effects);
    let front = Front {
        checked,
        codebase,
        used: RefCell::default(),
        tests,
        changing: HashSet::default(),
        received: HashSet::default(),
        effects,
        any_items: Cell::default(),
        plain: RefCell::default(),
        late_self: RefCell::default(),
    };

    let statements = checked.program().statements.as_slice();
    let mut declared = Vec::new();
    for class in front.classes(statements)? {
        if carries_data(class) {
            declared.extend(front.declared_cases(class)?);
        }
        declared.push(front.declared(class)?);
    }
    for interface in interfaces_of(statements) {
        declared.push(front.declared_interface(interface)?);
    }

    Ok(declared)
}

/// What [`lower`] wrote for one file.
pub struct Lowered {
    pub functions: Vec<(mir::FunctionId, mir::Function)>,
    /// Each generic class and method the file's code uses. A function that uses one `tables` does not hold calls no
    /// real function, so the program is lowered again with it.
    pub used: BTreeSet<Specialization>,
    /// Each class of plain PHP the file makes or calls, with each method it calls.
    pub plain: BTreeSet<(Vec<u8>, Vec<u8>)>,
}

/// The functions of the methods and constructors of the classes `checked` declares.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(
    checked: &CheckedProgram<'_>,
    codebase: &CodebaseMetadata,
    tables: &Tables,
) -> Result<Lowered, Unsupported> {
    let changing = changing_captures(checked);
    let received = received_by_ref(checked, tables);
    let front = Front {
        checked,
        codebase,
        used: RefCell::default(),
        tests: tables.tests,
        changing,
        received,
        effects: None,
        any_items: Cell::default(),
        plain: RefCell::default(),
        late_self: RefCell::default(),
    };
    let mut functions = Vec::new();
    for class in front.classes(checked.program().statements.as_slice())? {
        let key = front.key(class);
        let mut instances: Vec<(&Instance, &Arc<ClassInfo>)> =
            tables.classes.iter().filter(|(instance, _)| instance.class == key).collect();
        instances.sort_by_key(|(_, info)| info.id.0);
        for (instance, info) in instances {
            if let Some(statics) = &info.statics {
                functions.extend(front.statics(tables, class, instance, info, statics)?);
                // Plain PHP reads a static property by a function of its own name, as `static$name`.
                for (name, read) in &statics.reads {
                    let Some((index, kind)) = statics.fields.get(name).copied() else {
                        continue;
                    };
                    let held = mir::Expression::Field(
                        Box::new(mir::Expression::Call(statics.function, Vec::new())),
                        statics.class,
                        index,
                    );
                    let value = if kind == Type::Mixed { held } else { mir::Expression::Boxed(kind, Box::new(held)) };
                    functions.push((
                        *read,
                        mir::Function {
                            name: [class.name.value, b"::static$", name.as_slice()].concat(),
                            parameters: 0,
                            locals: Vec::new(),
                            returns: Some(Type::Mixed),
                            asynchronous: false,
                            yields: None,
                            body: vec![mir::Statement::Return(Some(value))],
                        },
                    ));
                }
            }
            for (name, read) in &info.constants {
                functions.push(front.constant_read(tables, (class.name, class.members), Some(info), name, *read)?);
            }
            if let Some(function) = info.iterator {
                functions.push(front.iterator_read(tables, class, instance, info, function));
            }
            functions.extend(front.initials(tables, class, instance, info)?);
            let mut copies: Vec<(&Vec<u8>, &Arc<Signature>)> = tables
                .signatures
                .iter()
                .filter(|((class, _, _), _)| class == instance)
                .map(|((_, name, _), signature)| (name, signature))
                .collect();
            copies.sort_by_key(|(_, signature)| signature.id.0);
            for (name, signature) in copies {
                if name == CONSTRUCTOR {
                    functions.push(front.constructor(tables, class, instance, signature)?);
                    continue;
                }
                for method in methods_of(class).filter(|method| method.is_named(name)) {
                    let owner = class.name.value;
                    let written = front.method(tables, owner, instance, signature, method);
                    functions.push(written.or_else(|unsupported| {
                        front.refused(tables, [owner, b"::", method.name].concat(), instance, signature, unsupported)
                    })?);
                }
            }
        }
    }

    for class in front.classes(checked.program().statements.as_slice())? {
        let key = front.key(class);
        let Some(late) =
            tables.templates.get(&key).map(|template| &template.late_clones).filter(|late| !late.is_empty())
        else {
            continue;
        };
        let mut below: Vec<(&Instance, &Arc<ClassInfo>)> = tables
            .classes
            .iter()
            .filter(|(instance, _)| {
                instance.class != key && inheritance::is_a(&tables.templates, &instance.class, &key)
            })
            .collect();
        below.sort_by_key(|(_, info)| info.id.0);
        for (instance, _) in below {
            let mut copies: Vec<(&Vec<u8>, &Arc<Signature>)> = tables
                .signatures
                .iter()
                .filter(|((held, name, _), _)| held == instance && late.contains(name))
                .map(|((_, name, _), signature)| (name, signature))
                .collect();
            copies.sort_by_key(|(_, signature)| signature.id.0);
            for (name, signature) in copies {
                front.late_self.replace(Some(instance.clone()));
                for method in methods_of(class).filter(|method| method.is_named(name)) {
                    let owner = class.name.value;
                    let written = front.method(tables, owner, instance, signature, method);
                    functions.push(written.or_else(|unsupported| {
                        front.refused(tables, [owner, b"::", method.name].concat(), instance, signature, unsupported)
                    })?);
                }
                front.late_self.replace(None);
            }
        }
    }

    for class in front.classes(checked.program().statements.as_slice())? {
        if !class.machine {
            continue;
        }
        let cases = class.members.iter().filter_map(|member| match member {
            ClassLikeMember::EnumCase(case) => Some(case),
            _ => None,
        });
        for case in cases {
            let name = case.item.name().value;
            let key = [front.key(class).as_slice(), b"\\", &name.to_ascii_lowercase()].concat();
            let mut copies: Vec<(&Instance, &Vec<u8>, &Arc<Signature>)> = tables
                .signatures
                .iter()
                .filter(|((instance, method, _), _)| instance.class == key && method != CONSTRUCTOR)
                .map(|((instance, method, _), signature)| (instance, method, signature))
                .collect();
            copies.sort_by_key(|(_, _, signature)| signature.id.0);
            for (instance, method, signature) in copies {
                // The method of the case's block, and else the one of the machine's body.
                let found = moves_of(class, case)
                    .find_map(|(_, members)| runs_of(members, class.name.value).find(|runs| runs.is_named(method)));
                if let Some(found) = found {
                    functions.push(front.method(tables, name, instance, signature, found)?);
                }
            }
        }
    }

    for interface in interfaces_of(checked.program().statements.as_slice()) {
        let key = checked.names().get(&interface.name).to_ascii_lowercase();
        let Some(declared) = tables.interfaces.get(&key) else {
            continue;
        };
        for (name, read) in tables.interface_reads.get(&key).into_iter().flatten() {
            let owner = (&interface.name, &interface.members);
            functions.push(front.constant_read(tables, owner, None, name, *read)?);
        }
        let mut copies: Vec<(&Instance, &Vec<u8>, &Arc<Signature>)> = tables
            .signatures
            .iter()
            .filter(|((instance, _, _), _)| instance.class == key)
            .map(|((instance, name, _), signature)| (instance, name, signature))
            .collect();
        copies.sort_by_key(|(_, _, signature)| signature.id.0);
        for (instance, name, signature) in copies {
            let given = runs_of(&interface.members, interface.name.value)
                .filter(|method| declared.defaults.contains(name) && method.is_named(name));
            for method in given {
                functions.push(front.method(tables, interface.name.value, instance, signature, method)?);
            }
        }
    }

    for (_, binding, written) in front.module_bindings() {
        let (BindingValueMetadata::Expression(name), BindingValue::Expression(value)) =
            (&binding.value, &written.value)
        else {
            continue;
        };
        if let Some(&function) = tables.expressions.get(name.as_bytes()) {
            functions.push(front.binding(tables, function, written, value)?);
        }
    }

    Ok(Lowered { functions, used: front.used.into_inner(), plain: front.plain.into_inner() })
}

struct Front<'program, 'check> {
    checked: &'check CheckedProgram<'program>,
    codebase: &'check CodebaseMetadata,
    used: RefCell<BTreeSet<Specialization>>,
    /// Whether the program runs the project's tests. A test passes a `FakeConsole`, so a `Console` there is an object,
    /// and elsewhere it is the process's own streams, which a `writeLine` writes to with no object.
    tests: bool,
    /// The declaration offsets of the locals a lambda captures and code changes, each held in an object of its own, so
    /// the lambda and the code around it share the variable.
    changing: HashSet<u32>,
    /// The names a call of a `ref` extension's method may be made on, whose locals are cells.
    received: HashSet<Vec<u8>>,
    /// The effects the analysis solved, which each declared method records. Lowering a body reads none.
    effects: Option<&'check Effects>,
    /// The class a static method that reads `Self` runs for, while it is lowered for a class below its own.
    late_self: RefCell<Option<Instance>>,
    /// Whether the next value `expression_as` lowers lands where an `Iterable` of values of any type is read.
    any_items: Cell<bool>,
    /// Each class of plain PHP the code makes or calls, with each method it calls, where the method is empty for a
    /// class it only makes.
    plain: RefCell<BTreeSet<(Vec<u8>, Vec<u8>)>>,
}

fn changing_captures(checked: &CheckedProgram<'_>) -> HashSet<u32> {
    let names = checked.names();
    let lambdas = Node::Program(checked.program()).filter_map(|node| match node {
        Node::ArrowFunction(lambda) => Some(lambda.span()),
        Node::Closure(lambda) => Some(lambda.span()),
        _ => None,
    });

    let still = still_counters(checked);

    lambdas
        .iter()
        .flat_map(|lambda| names.captures(lambda).iter().map(|(_, local)| (*lambda, local)))
        .filter(|(lambda, local)| {
            let declared = local.declaration.start.offset;
            let is_still = still.iter().any(|(counter, body)| {
                *counter == declared && body.start.offset <= lambda.start.offset && lambda.end.offset <= body.end.offset
            });

            names.is_written_after(local, lambda.start.offset)
                && (!is_still || names.lambda_that_assigns(local).is_some())
        })
        .map(|(_, local)| local.declaration.start.offset)
        .collect()
}

/// Where each counter of a `for` is declared that the loop's body never writes, with that body. Each turn has a counter
/// of its own, so what a lambda there captures never changes.
fn still_counters(checked: &CheckedProgram<'_>) -> Vec<(u32, Span)> {
    let names = checked.names();
    let loops = Node::Program(checked.program()).filter_map(|node| match node {
        Node::For(found) => match &found.declaration.as_ref()?.target {
            LocalTarget::Name(name) => Some((name.span.start.offset, *found)),
            _ => None,
        },
        _ => None,
    });
    let is_still = |(counter, found): &(u32, &For<'_>)| {
        let names_it = |written: &Expression<'_>| {
            !Node::Expression(written)
                .filter_map(|node| match node {
                    Node::ConstantAccess(name) => match names.binding(&name.name) {
                        Some(Binding::Local(local)) if local.declaration.start.offset == *counter => Some(()),
                        _ => None,
                    },
                    _ => None,
                })
                .is_empty()
        };

        found.body.statements().iter().all(|statement| {
            Node::Statement(statement)
                .filter_map(|node| {
                    let written = match node {
                        Node::Assignment(assignment) => assignment.lhs,
                        Node::UnaryPrefix(unary) if unary.operator.is_increment_or_decrement() => unary.operand,
                        Node::UnaryPostfix(unary) => unary.operand,
                        Node::MethodCall(call) => call.object,
                        _ => return None,
                    };

                    names_it(written).then_some(())
                })
                .is_empty()
        })
    };

    loops.into_iter().filter(is_still).map(|(counter, found)| (counter, found.body.span())).collect()
}

/// The names of what the file calls a method of a `ref` extension on.
fn received_by_ref(checked: &CheckedProgram<'_>, tables: &Tables) -> HashSet<Vec<u8>> {
    let declared = tables.templates.values().flat_map(|template| &template.methods);
    let changes: HashSet<&[u8]> =
        declared.filter(|method| method.by_ref).map(|method| method.name.as_slice()).collect();
    if changes.is_empty() {
        return HashSet::default();
    }

    Node::Program(checked.program())
        .filter_map(|node| match node {
            Node::MethodCall(call) => match (call.object.unparenthesized(), &call.method) {
                (Expression::ConstantAccess(object), ClassLikeMemberSelector::Identifier(method))
                    if changes.contains(method.value) =>
                {
                    Some(object.name.value().to_vec())
                }
                _ => None,
            },
            _ => None,
        })
        .into_iter()
        .collect()
}

/// The object that holds a changing local, with the value `value` gives.
fn cell_of(class: mir::ClassId, value: mir::Expression) -> mir::Expression {
    mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, vec![(0, value)])
}

/// Where an assignment writes.
enum Target {
    Local(mir::Local),
    Field(mir::Expression, mir::ClassId, usize),
    /// The element of the list the place holds, at the index.
    Element(mir::Place, mir::Expression),
    /// An indexer's `set`, the object and the index it takes, and the local that keeps the value it is given.
    Indexed(Accessor, Vec<mir::Expression>, mir::Local),
}

/// How an indexer's accessor is called.
#[derive(Debug, Clone, Copy)]
enum Accessor {
    Method(mir::FunctionId),
    /// Its slot, when a class below may override it.
    Slot(usize, Option<Type>),
}

impl Accessor {
    fn call(self, values: Vec<mir::Expression>) -> mir::Expression {
        match self {
            Accessor::Method(function) => mir::Expression::Call(function, values),
            Accessor::Slot(index, returns) => mir::Expression::Invoke(index, returns, values),
        }
    }
}

/// The locals of the function being written, and which of them each name in scope reads.
struct Body<'tables> {
    tables: &'tables Tables,
    /// The object a method or a constructor runs on, and its class.
    this: Option<(mir::Local, Instance)>,
    /// The type of each type parameter the function reads.
    arguments: &'tables [(Vec<u8>, Concrete)],
    locals: Vec<Type>,
    scopes: Vec<HashMap<Vec<u8>, mir::Local>>,
    /// The name of each loop around the statement that is lowered, from the outermost.
    loops: Vec<Option<Vec<u8>>>,
    /// The locals that hold the object of a changing local, with its class and the type of its value.
    cells: HashMap<mir::Local, (mir::ClassId, Type)>,
    returns: Option<Type>,
    /// Whether a `return` of an `Async` awaits it, in a lambda that also returns what the `Async` gives.
    awaits: bool,
    /// The type of the values a `yield` in the body gives.
    yields: Option<Type>,
    /// Whether the body gives an `Iterable` of values of any type.
    any_items: bool,
    /// The copies of the `extern` collections a statement changes in place: what reads each before the statement, and
    /// what writes it back after.
    copies: Vec<(mir::Statement, mir::Statement)>,
    /// The name of the field `field` reads and writes, in an accessor, and the class of the static one.
    field: Option<(Vec<u8>, Option<Instance>)>,
    /// The operands of the check being lowered, each already held by a local.
    captured: Vec<(Span, mir::Local)>,
}

impl Body<'_> {
    fn declare(&mut self, name: &[u8], kind: Type) -> mir::Local {
        let local = self.temporary(kind);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_vec(), local);
        }

        local
    }

    fn temporary(&mut self, kind: Type) -> mir::Local {
        self.locals.push(kind);

        mir::Local(self.locals.len() - 1)
    }

    /// How many loops lie between the innermost and the one `label` names, none for no name.
    fn loops_out(&self, label: Option<&[u8]>) -> usize {
        label.and_then(|label| self.loops.iter().rev().position(|name| name.as_deref() == Some(label))).unwrap_or(0)
    }

    fn local(&self, name: &[u8]) -> Option<mir::Local> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name).copied())
    }

    /// What reads the value the name holds, and its type.
    fn read(&self, name: &[u8]) -> Option<(mir::Expression, Type)> {
        let local = self.local(name)?;
        let held = mir::Expression::Local(local);

        Some(match self.cells.get(&local) {
            Some((class, kind)) => (mir::Expression::Field(Box::new(held), *class, 0), *kind),
            None => (held, self.locals[local.0]),
        })
    }
}

impl<'program, 'check> Front<'program, 'check> {
    fn unsupported(&self, offset: u32, construct: &'static str) -> Unsupported {
        Unsupported { file: String::from_utf8_lossy(&self.checked.file().name).into_owned(), offset, construct }
    }

    fn refuse<T>(&self, node: &impl HasSpan, construct: &'static str) -> Result<T, Unsupported> {
        Err(self.unsupported(node.span().start.offset, construct))
    }

    /// `await emit`: a dispatch of the event, which runs each method that listens to it, on a new object of its class,
    /// in the order the default dispatcher runs them, by the class's full name and then by the method's place in it.
    /// The dispatch runs at once, or waits in the hold of the open `Database.transaction`.
    fn emit(&self, body: &mut Body<'_>, emit: &Emit<'_>, written: &mut Vec<mir::Statement>) -> Result<(), Unsupported> {
        if emit.r#await.is_none() {
            return self.refuse(emit, "An `emit` with no `await`");
        }
        let event = self.class_of(body, emit.value).filter(|instance| {
            instance.arguments.is_empty()
                && body.tables.templates.get(&instance.class).is_some_and(|template| template.kind == Kind::Class)
        });
        // The codebase keys a PHP# class by its name as written.
        let written_type = self.checked.types().expression_type(emit.value);
        let name = written_type.get_single_named_object().map(|named| named.name);
        let Some((_, event)) = event.zip(name) else {
            return self.refuse(emit, "An `emit` of other than a value of an event's own type");
        };
        let value = self.expression(body, emit.value)?;

        let mut listeners = Vec::new();
        for ((class, _), row) in self.codebase.listener_rows() {
            let mut hears = false;
            for listed in &row.listens {
                let Some(listed) = listed.get_single_named_object() else {
                    return self.refuse(emit, "A listener of this type");
                };
                if listed.type_parameters.is_some() {
                    return self.refuse(emit, "A listener of a generic event");
                }
                hears |= self.codebase.is_instance_of(event, listed.name);
            }
            if let Some(class) = self.codebase.get_class_like(self.codebase.class_key(*class)).filter(|_| hears) {
                listeners.push((class.original_name, row));
            }
        }
        listeners.sort_by(|(left, first), (right, second)| {
            (left.as_bytes(), first.span.start.offset).cmp(&(right.as_bytes(), second.span.start.offset))
        });

        let mut dispatch = Vec::new();
        for (class, row) in listeners {
            let instance = Instance { class: class.as_bytes().to_ascii_lowercase(), arguments: Vec::new() };
            let found = self.info(body.tables, &instance).and_then(|info| {
                let constructor = self.method_of(body.tables, &instance, CONSTRUCTOR, Vec::new())?;
                let method = self.method_of(body.tables, &instance, row.original_name.as_bytes(), Vec::new())?;

                Some((info.id, constructor, method))
            });
            let Some((class, constructor, method)) = found.filter(|(_, _, method)| !method.is_static) else {
                return self.refuse(emit, "This listener");
            };
            if !constructor.parameters.is_empty() {
                return self.refuse(emit, "A listener whose class takes services");
            }
            let mut values = vec![mir::Expression::New(class, constructor.id, Vec::new())];
            if row.takes_event {
                values.push(mir::Expression::Local(mir::Local(0)));
            }
            let mut call = mir::Expression::Call(method.id, values);
            if let Some(gives) = method.gives {
                call = mir::Expression::Await(Box::new(call), gives);
            }
            dispatch.push(mir::Statement::Evaluate(call));
        }
        let number = body.tables.number_function();
        let function = mir::Function {
            name: format!("emit${}", number.0).into_bytes(),
            parameters: 1,
            locals: vec![Type::Object],
            returns: None,
            asynchronous: true,
            yields: None,
            body: dispatch,
        };
        body.tables.write_function(number, function);

        let pending = body.temporary(Type::Async);
        written.push(mir::Statement::Set(pending, mir::Expression::Call(number, vec![value])));
        let read = || mir::Expression::Local(pending);
        let held = mir::Expression::Runtime("sharp_emit_held", Type::Bool, vec![read()]);
        let run = mir::Expression::Await(Box::new(read()), None);
        written.push(mir::Statement::If {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(held)),
            then: vec![mir::Statement::Evaluate(run)],
            otherwise: Vec::new(),
        });

        Ok(())
    }

    /// The function the `[Import]` of the method whose name is at `name` names, in lowercase.
    fn imported(&self, name: Span) -> Option<Vec<u8>> {
        let mut methods = Node::Program(self.checked.program()).filter_map(|node| match node {
            Node::Method(method) if method.name.span == name => Some(*method),
            _ => None,
        });
        let mut attributes = methods.pop()?.attribute_lists.iter().flat_map(|list| list.attributes.iter());
        let import = attributes.find(|attribute| {
            self.checked.names().get(&attribute.name).eq_ignore_ascii_case(b"Sharp\\Interop\\Import")
        })?;
        let Some(Expression::Literal(Literal::String(function))) =
            import.argument_list.as_ref()?.arguments.first()?.value()
        else {
            return None;
        };

        Some(function.value?.to_ascii_lowercase())
    }

    /// The call of the function `name` with the method's `parameters`.
    fn import(
        &self,
        body: &Body<'_>,
        name: &[u8],
        parameters: &FunctionLikeParameterList<'_>,
        at: &MethodBody<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let given: Option<Vec<_>> = parameters
            .parameters
            .iter()
            .map(|parameter| body.read(parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name)))
            .collect();
        let Some(given) = given else {
            return self.refuse(at, "A call of this PHP function or native");
        };
        if let [(list, Type::List(_))] = given.as_slice()
            && name == b"array_unique"
            && let Some(hint) = parameters.parameters.iter().next().and_then(|parameter| parameter.hint.as_ref())
        {
            let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
            if let Some(Concrete::List(element)) = self.written(hint, &scope)?.with(body.arguments)
                && let element @ (Type::Int | Type::Text) = element.kind()
                && let Some(walk) = body.tables.walk(b"toSet", element, None, None)
            {
                let set = Box::new(mir::Expression::Call(walk, vec![list.clone()]));

                return Ok(mir::Expression::Keys(set, element, None));
            }
        }
        let (values, types): (Vec<_>, Vec<_>) = given.into_iter().unzip();
        match builtins::function(name, values.len()) {
            Some(builtin) if builtin.parameters == types => {
                Ok(mir::Expression::Runtime(builtin.symbol, builtin.returns, values))
            }
            None if let Some((row, 0)) = row_number(name, values.len()) => {
                let mut passed = vec![mir::Expression::Int(row)];
                for (value, kind) in values.into_iter().zip(types) {
                    passed.push(match kind {
                        Type::Mixed => value,
                        Type::Int | Type::Float | Type::Bool | Type::Text | Type::Object => {
                            mir::Expression::Boxed(kind, Box::new(value))
                        }
                        _ => return self.refuse(at, "A call of this PHP function or native"),
                    });
                }
                let called = mir::Expression::Runtime("sharp_library_row", Type::Mixed, passed);
                let returns = body.returns.unwrap_or(Type::Mixed);
                if returns != Type::Mixed {
                    return self.refuse(at, "An imported function read as other than an `Any`");
                }

                Ok(called)
            }
            _ => self.refuse(at, "A call of this PHP function or native"),
        }
    }

    /// The body of a method that is `extern "C"`: it checks that each `int` it takes fits the width its C type has, and
    /// calls the C function of its name with them.
    fn foreign(
        &self,
        body: &Body<'_>,
        name: Span,
        at: &MethodBody<'_>,
    ) -> Result<Option<Vec<mir::Statement>>, Unsupported> {
        let mut methods = Node::Program(self.checked.program()).filter_map(|node| match node {
            Node::Method(method) if method.name.span == name => Some(*method),
            _ => None,
        });
        let Some(method) = methods.pop() else { return Ok(None) };
        if !method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::ExternC(..))) {
            return Ok(None);
        }
        let c_type = |hint: &Hint<'_>| self.c_hint(hint);
        let parameters = &method.parameter_list;
        let mut checks = Vec::new();
        let (mut types, mut values) = (Vec::new(), Vec::new());
        for parameter in &parameters.parameters {
            let Some(kind) = parameter.hint.as_ref().and_then(c_type) else {
                return self.refuse(parameter, "A type of an `extern \"C\"` method that the native build can pass");
            };
            let name = parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name);
            let Some((value, _)) = body.read(name) else {
                return self.refuse(parameter, "A parameter of an `extern \"C\"` method");
            };
            if let mir::CType::Integer { bytes, signed } = kind
                && bytes < 8
            {
                let bits = u32::from(bytes) * 8;
                let (low, high) =
                    if signed { (-(1i64 << (bits - 1)), (1i64 << (bits - 1)) - 1) } else { (0, (1i64 << bits) - 1) };
                let beyond = |binary, limit| {
                    mir::Expression::Binary(
                        binary,
                        Type::Int,
                        Box::new(value.clone()),
                        Box::new(mir::Expression::Int(limit)),
                    )
                };
                let outside = mir::Expression::Or(
                    Box::new(beyond(mir::Binary::Less, low)),
                    Box::new(beyond(mir::Binary::Greater, high)),
                );
                let written = match &parameter.hint {
                    Some(Hint::Identifier(name)) => self.checked.names().get(name),
                    _ => b"",
                };
                let short = written.rsplit(|byte| *byte == b'\\').next().unwrap_or(written);
                let message = format!(
                    "`{}` holds a number from {low} to {high}, and the number is outside it.",
                    String::from_utf8_lossy(short),
                );
                let exception = mir::Expression::Exception(
                    mir::Exception::ArgumentOutOfRange,
                    Box::new(mir::Expression::Text(message.into_bytes())),
                );
                checks.push(mir::Statement::If {
                    condition: outside,
                    then: vec![mir::Statement::Throw(exception)],
                    otherwise: Vec::new(),
                });
            }
            types.push(kind);
            values.push(value);
        }
        let returns = match method.return_type_hint.as_ref().map(|hint| &hint.hint) {
            Some(hint) => c_type(hint),
            None => None,
        };
        let Some(returns) = returns else {
            return self.refuse(at, "A result of an `extern \"C\"` method that the native build can read");
        };
        let symbol = String::from_utf8_lossy(method.name.value).into_owned();
        let called = mir::Expression::Foreign(symbol, types, returns, values);
        let last = if returns == mir::CType::Void {
            mir::Statement::Evaluate(called)
        } else {
            mir::Statement::Return(Some(called))
        };
        checks.push(last);

        Ok(Some(checks))
    }

    /// The C type that a value of the checker's type `found` is held as in C memory, when it is a number type of
    /// `Sharp.Interop` or a `Pointer`.
    fn c_element(found: &TUnion) -> Option<mir::CType> {
        let object = found.get_single_named_object()?;
        let name = object.name.as_bytes();
        if let Some((bytes, signed)) = c_integer(name) {
            return Some(mir::CType::Integer { bytes, signed });
        }
        if c_backing(name) == Some(CBacking::Float) {
            return Some(mir::CType::Float { bytes: if name.ends_with(b"32") { 4 } else { 8 } });
        }

        name.eq_ignore_ascii_case(POINTER.as_bytes()).then_some(mir::CType::Integer { bytes: 8, signed: false })
    }

    /// The C type of the elements of the `Pointer` that a class `expression` names with its type argument, and its size.
    fn written_element(&self, expression: &Expression<'_>) -> Option<(mir::CType, i64)> {
        let Expression::GenericClass(generic) = expression else { return None };
        let element = self.c_hint(generic.type_arguments.arguments.iter().next()?)?;
        let size = match element {
            mir::CType::Integer { bytes, .. } | mir::CType::Float { bytes } => i64::from(bytes),
            mir::CType::Void | mir::CType::Pointer => return None,
        };

        Some((element, size))
    }

    /// Whether `class` names `Sharp.Interop.Pointer`, as `Pointer` or `Pointer<Int32>` does before its `.`.
    fn names_pointer(&self, class: &Expression<'_>) -> bool {
        let name = match class {
            Expression::Identifier(name) => name,
            Expression::ConstantAccess(access) => &access.name,
            _ => return false,
        };

        self.checked.names().resolve(name).is_some_and(|resolved| resolved.eq_ignore_ascii_case(POINTER.as_bytes()))
    }

    /// The C type a written `hint` names.
    fn c_hint(&self, hint: &Hint<'_>) -> Option<mir::CType> {
        if let Hint::Generic(generic) = hint {
            return (generic.name.value == b"Pointer").then_some(mir::CType::Pointer);
        }
        let Hint::Identifier(name) = hint else { return matches!(hint, Hint::Void(_)).then_some(mir::CType::Void) };
        let name = self.checked.names().get(name);
        if let Some((bytes, signed)) = c_integer(name) {
            return Some(mir::CType::Integer { bytes, signed });
        }
        match c_backing(name) {
            Some(CBacking::Float) => Some(mir::CType::Float { bytes: if name.ends_with(b"32") { 4 } else { 8 } }),
            _ => None,
        }
    }

    /// The C type of the elements of the `Pointer` that `expression` is, and its size in bytes.
    fn pointer_element(&self, expression: &Expression<'_>) -> Option<(mir::CType, i64)> {
        let found = self.checked.types().found_expression_type(expression)?;
        let pointer = found.get_single_named_object()?;
        if !pointer.name.as_bytes().eq_ignore_ascii_case(POINTER.as_bytes()) {
            return None;
        }
        let element = Self::c_element(pointer.type_parameters.as_deref()?.first()?)?;
        let size = match element {
            mir::CType::Integer { bytes, .. } | mir::CType::Float { bytes } => i64::from(bytes),
            mir::CType::Void | mir::CType::Pointer => return None,
        };

        Some((element, size))
    }

    /// The address of the element `index` of the `Pointer` `array`.
    fn element_address(
        &self,
        body: &mut Body<'_>,
        array: &Expression<'_>,
        index: &Expression<'_>,
        size: i64,
    ) -> Result<mir::Expression, Unsupported> {
        let base = self.expression(body, array)?;
        let index = self.expression_as(body, index, Some(Type::Int))?;
        let step = mir::Expression::Binary(
            mir::Binary::Multiply,
            Type::Int,
            Box::new(index),
            Box::new(mir::Expression::Int(size)),
        );

        Ok(mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(base), Box::new(step)))
    }

    /// What a read, a write or a call of a `Pointer` is, or none for an expression that is no such use.
    fn pointer_expression(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let c_call = |symbol: &str, parameters: Vec<mir::CType>, returns, arguments| {
            mir::Expression::Foreign(symbol.to_owned(), parameters, returns, arguments)
        };
        let word = mir::CType::Integer { bytes: 8, signed: false };
        match expression.unparenthesized() {
            Expression::ArrayAccess(access) if let Some((element, size)) = self.pointer_element(access.array) => {
                let address = self.element_address(body, access.array, access.index, size)?;

                Ok(Some(mir::Expression::Load(element, Box::new(address))))
            }
            Expression::Assignment(assignment)
                if matches!(assignment.operator, AssignmentOperator::Assign(_))
                    && let Expression::ArrayAccess(access) = assignment.lhs.unparenthesized()
                    && let Some((element, size)) = self.pointer_element(access.array) =>
            {
                let address = self.element_address(body, access.array, access.index, size)?;
                let kind = if matches!(element, mir::CType::Float { .. }) { Type::Float } else { Type::Int };
                let value = self.expression_as(body, assignment.rhs, Some(kind))?;

                Ok(Some(mir::Expression::Store(element, Box::new(address), Box::new(value))))
            }
            Expression::Access(Access::Property(access))
                if matches!(&access.property, ClassLikeMemberSelector::Identifier(name) if name.value == b"address")
                    && self.pointer_element(access.object).is_some() =>
            {
                Ok(Some(self.expression(body, access.object)?))
            }
            Expression::Call(Call::Method(call))
                if !self.names_pointer(Self::without_type_arguments(call.object))
                    && let Some((_, size)) = self.pointer_element(call.object) =>
            {
                let ClassLikeMemberSelector::Identifier(name) = &call.method else { return Ok(None) };
                let pointer = self.expression(body, call.object)?;
                let mut arguments = call.argument_list.arguments.iter();
                Ok(match (name.value, arguments.next()) {
                    (b"free", None) => Some(c_call("free", vec![mir::CType::Pointer], mir::CType::Void, vec![pointer])),
                    (b"offset", Some(Argument::Positional(count))) => {
                        let count = self.expression_as(body, count.value, Some(Type::Int))?;
                        let step = mir::Expression::Binary(
                            mir::Binary::Multiply,
                            Type::Int,
                            Box::new(count),
                            Box::new(mir::Expression::Int(size)),
                        );

                        Some(mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(pointer), Box::new(step)))
                    }
                    (b"cast", None) => Some(pointer),
                    _ => None,
                })
            }
            Expression::Call(Call::Method(call))
                if self.names_pointer(Self::without_type_arguments(call.object))
                    && let Some((_, size)) =
                        self.pointer_element(expression).or_else(|| self.written_element(call.object)) =>
            {
                let ClassLikeMemberSelector::Identifier(name) = &call.method else { return Ok(None) };
                let mut arguments = call.argument_list.arguments.iter();
                let first = match arguments.next() {
                    Some(Argument::Positional(first)) => self.expression_as(body, first.value, Some(Type::Int))?,
                    None if name.value != b"fromAddress" => mir::Expression::Int(1),
                    _ => return Ok(None),
                };
                let allocated = match name.value {
                    b"fromAddress" => return Ok(Some(first)),
                    b"allocate" => {
                        let bytes = mir::Expression::Binary(
                            mir::Binary::Multiply,
                            Type::Int,
                            Box::new(first),
                            Box::new(mir::Expression::Int(size)),
                        );
                        c_call("malloc", vec![word], mir::CType::Pointer, vec![bytes])
                    }
                    b"allocateZeroed" => {
                        c_call("calloc", vec![word, word], mir::CType::Pointer, vec![first, mir::Expression::Int(size)])
                    }
                    _ => return Ok(None),
                };
                let held = body.temporary(Type::Int);
                let local = || Box::new(mir::Expression::Local(held));
                let missing =
                    mir::Expression::Binary(mir::Binary::Equal, Type::Int, local(), Box::new(mir::Expression::Int(0)));
                let message = mir::Expression::Text(b"The memory a `Pointer` asks for is not there.".to_vec());
                let thrown = mir::Expression::Throw(
                    Box::new(mir::Expression::Exception(mir::Exception::InvalidOperation, Box::new(message))),
                    Type::Int,
                );
                let checked = mir::Expression::Conditional(
                    Box::new(missing),
                    Box::new(thrown),
                    Box::new(mir::Expression::Local(held)),
                );

                Ok(Some(mir::Expression::Then(
                    Box::new(mir::Expression::Assign(held, Box::new(allocated))),
                    Box::new(checked),
                )))
            }
            _ => Ok(None),
        }
    }

    /// The class whose declaration holds the offset.
    fn enclosing(&self, offset: u32) -> Option<Vec<u8>> {
        let classes = Node::Program(self.checked.program()).filter_map(|node| match node {
            Node::Class(class) => Some((class.span(), &class.name)),
            _ => None,
        });
        let holds = |(span, _): &&(Span, _)| span.start.offset <= offset && offset < span.end.offset;
        let (_, name) = classes.iter().find(holds)?;

        Some(self.checked.names().get(name).to_ascii_lowercase())
    }

    fn classes(&self, statements: &'program [Statement<'program>]) -> Result<Vec<Item<'program>>, Unsupported> {
        let mut classes = Vec::new();
        for statement in statements {
            match statement {
                Statement::Namespace(namespace) => classes.extend(self.classes(namespace.statements().as_slice())?),
                Statement::Class(class) => classes.push(Item {
                    name: &class.name,
                    attributes: &class.attribute_lists,
                    members: &class.members,
                    inheritance: class.inheritance.as_ref(),
                    kind: Kind::Class,
                    machine: false,
                    is_abstract: class.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Abstract(_))),
                    is_effect: class.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Effect(_))),
                    is_synchronized: class
                        .modifiers
                        .iter()
                        .any(|modifier| matches!(modifier, Modifier::Synchronized(_))),
                    backing: None,
                    type_parameters: class.type_parameters.as_ref(),
                    event: None,
                }),
                Statement::Enum(r#enum) => {
                    classes.push(Item {
                        name: &r#enum.name,
                        attributes: &r#enum.attribute_lists,
                        members: &r#enum.members,
                        inheritance: r#enum.inheritance.as_ref(),
                        kind: Kind::Enum,
                        machine: r#enum.is_machine(),
                        is_abstract: false,
                        is_effect: false,
                        is_synchronized: false,
                        backing: r#enum.backing_type_hint.as_ref().map(|backing| &backing.hint),
                        type_parameters: r#enum.type_parameters.as_ref(),
                        event: None,
                    });
                }
                Statement::Struct(r#struct) => {
                    classes.push(Item {
                        name: &r#struct.name,
                        attributes: &r#struct.attribute_lists,
                        members: &r#struct.members,
                        inheritance: r#struct.inheritance.as_ref(),
                        kind: Kind::Struct,
                        machine: false,
                        is_abstract: false,
                        is_effect: false,
                        is_synchronized: false,
                        backing: r#struct.backing_type_hint.as_ref().map(|backing| &backing.hint),
                        type_parameters: r#struct.type_parameters.as_ref(),
                        event: None,
                    });
                }
                Statement::Event(event) => classes.push(Item {
                    name: &event.name,
                    attributes: &event.attribute_lists,
                    members: NO_MEMBERS,
                    inheritance: event.inheritance.as_ref(),
                    kind: Kind::Class,
                    machine: false,
                    backing: None,
                    type_parameters: event.type_parameters.as_ref(),
                    event: Some(&event.parameter_list),
                    is_abstract: false,
                    is_effect: false,
                    is_synchronized: false,
                }),
                Statement::Interface(_) => {}
                // Every `emit` compiles as the default dispatcher runs it, which the standard library's module binds.
                Statement::Module(_) if !self.checked.file().is_standard_library && binds_dispatcher(statement) => {
                    return self.refuse(statement, "A binding of `Dispatcher`");
                }
                // The `#!` line names the program that runs the file, and is no code.
                Statement::Inline(inline) if inline.kind.is_shebang() => {}
                // An `extern` line states effects, which the checker reads.
                Statement::Use(_) | Statement::Module(_) | Statement::Extern(_) => {}
                _ => return self.refuse(statement, "This declaration"),
            }
        }

        Ok(classes)
    }

    fn declared_interface(&self, interface: &Interface<'program>) -> Result<Declared, Unsupported> {
        let mut named_constants = Vec::new();
        let mut methods = Vec::new();
        let mut defaults = Vec::new();
        let type_parameters = names_of(interface.type_parameters.as_ref());
        let bounds = self.bounds_of(interface.type_parameters.as_ref(), &type_parameters);
        for member in &interface.members {
            match member {
                ClassLikeMember::Method(method) => {
                    let declared = self.declared_method(method, &type_parameters)?;
                    if !matches!(method.body, MethodBody::Abstract(_)) {
                        if declared.is_static {
                            return self.refuse(member, "A static method of an interface");
                        }
                        defaults.push(declared.name.clone());
                    }
                    methods.push(declared);
                }
                // A property of an interface is what a read of its name runs: `{ get; }` a class gives, or `=> …`.
                ClassLikeMember::Property(Property::Computed(property)) => {
                    let declared = self.computed_property(property, &type_parameters)?;
                    if declared.is_static {
                        return self.refuse(member, "A static property of an interface");
                    }
                    defaults.push(declared.name.clone());
                    methods.push(declared);
                }
                // `init` writes only while a class's object is made, so an interface's read is all it adds.
                ClassLikeMember::Property(read @ Property::Hooked(property))
                    if property.hook_list.hooks.iter().any(|hook| hook.name.value.eq_ignore_ascii_case(b"get"))
                        && property.hook_list.hooks.iter().all(|hook| {
                            (hook.name.value.eq_ignore_ascii_case(b"get")
                                || hook.name.value.eq_ignore_ascii_case(b"init"))
                                && matches!(hook.body, PropertyHookBody::Abstract(_))
                        }) =>
                {
                    let (name, hint, _) = self.property(read)?;
                    methods.push(DeclaredMethod {
                        name,
                        type_parameters: Vec::new(),
                        bounds: Vec::new(),
                        parameters: Vec::new(),
                        named: Vec::new(),
                        returns: Some(self.written(hint, &type_parameters)?),
                        is_static: false,
                        is_virtual: false,
                        is_abstract: false,
                        computed: true,
                        is_async: false,
                        yields: false,
                        variadic: false,
                        optional: Vec::new(),
                        when_used: false,
                        receives: false,
                        by_ref: false,
                        test: None,
                    });
                }
                ClassLikeMember::Indexer(indexer) => {
                    let accessors = [indexer.get(), indexer.set()].into_iter().flatten();
                    if accessors.into_iter().any(|accessor| !matches!(accessor.body, MethodBody::Abstract(_))) {
                        return self.refuse(member, "An interface's indexer with a body");
                    }
                    methods.extend(self.declared_indexer(indexer, &type_parameters)?);
                }
                ClassLikeMember::Constant(constant) => {
                    named_constants.extend(constant.items.iter().map(|item| item.name.value.to_vec()));
                }
                ClassLikeMember::Law(_) => {}
                // An `==` of an interface is one function, as each body an interface gives.
                ClassLikeMember::Operator(operator) => {
                    let declared = self.declared_operator(operator, &type_parameters)?;
                    defaults.push(declared.name.clone());
                    methods.push(declared);
                }
                _ => return self.refuse(member, "An interface member that is not a method or a property to read"),
            }
        }
        let reflected_constants = self.declared_constants(&interface.members);
        let attributes = self.declared_attributes(&interface.name, &interface.attribute_lists, &interface.members);
        // An interface names the interfaces it extends after `:`.
        let implements = self.heritage(interface.inheritance.as_ref(), &type_parameters)?;

        Ok(Declared {
            file: self.checked.file().name.to_vec(),
            key: self.checked.names().get(&interface.name).to_ascii_lowercase(),
            name: self
                .checked
                .names()
                .get(&interface.name)
                .split(|byte| *byte == b'\\')
                .collect::<Vec<_>>()
                .join(&b'.'),
            synchronized: false,
            type_parameters,
            bounds,
            covariant: interface
                .type_parameters
                .iter()
                .flat_map(|list| list.parameters.iter())
                .map(|parameter| parameter.variance.is_some_and(|word| word.value.eq_ignore_ascii_case(b"out")))
                .collect(),
            fields: Vec::new(),
            statics: Vec::new(),
            code_statics: Vec::new(),
            static_constructor: false,
            unset: Vec::new(),
            abstract_fields: Vec::new(),
            override_properties: Vec::new(),
            methods,
            defaults,
            late: Vec::new(),
            late_clones: Vec::new(),
            implements,
            iterates: None,
            base: None,
            constructs: false,
            empty_constructor: false,
            impure_construction: false,
            reflected: None,
            members: Vec::new(),
            reflected_methods: Vec::new(),
            attributes,
            reflected_constants,
            computes_value: false,
            value: None,
            exception: None,
            is_interface: true,
            is_abstract: true,
            kind: Kind::Class,
            cases: Vec::new(),
            constants: Vec::new(),
            case_constants: Vec::new(),
            named_constants,
            initialized: Vec::new(),
            backed: false,
            wraps: None,
            unions: Vec::new(),
            json: None,
            variant: None,
        })
    }

    /// What the `Iterable<T>` a class names gives, the `T`.
    fn iterates(
        &self,
        inheritance: Option<&Inheritance<'_>>,
        scope: &[Vec<u8>],
    ) -> Result<Option<Written>, Unsupported> {
        for hint in inheritance.into_iter().flat_map(|inheritance| inheritance.types.iter()) {
            if let Hint::Generic(generic) = hint
                && generic.is_iterable()
                && let Some(element) = generic.type_arguments.arguments.first()
            {
                return Ok(Some(self.written(element, scope)?));
            }
        }

        Ok(None)
    }

    fn heritage(&self, inheritance: Option<&Inheritance<'_>>, scope: &[Vec<u8>]) -> Result<Heritage, Unsupported> {
        let mut named = Vec::new();
        for hint in inheritance.into_iter().flat_map(|inheritance| inheritance.types.iter()) {
            let (name, arguments) = match hint {
                Hint::Identifier(name) => (self.checked.names().get(name), Vec::new()),
                Hint::Generic(generic) if !generic.is_iterable() => {
                    let arguments = generic
                        .type_arguments
                        .arguments
                        .iter()
                        .map(|argument| self.written(argument, scope))
                        .collect::<Result<_, _>>()?;

                    (self.checked.names().get(&generic.name), arguments)
                }
                _ => continue,
            };
            named.push((name.to_ascii_lowercase(), arguments));
        }

        Ok(named)
    }

    fn computed_property(
        &self,
        property: &ComputedProperty<'_>,
        scope: &[Vec<u8>],
    ) -> Result<DeclaredMethod, Unsupported> {
        if is_lazy(property) {
            return self.refuse(property, "A `lazy` property");
        }
        let Some(hint) = &property.hint else {
            return self.refuse(property, "A property with no type");
        };

        self.run_property(&property.modifiers, property.variable.name, hint, scope)
    }

    /// The method a read of a property that runs code calls.
    fn run_property(
        &self,
        modifiers: &Sequence<'program, Modifier<'program>>,
        variable: &[u8],
        hint: &Hint<'program>,
        scope: &[Vec<u8>],
    ) -> Result<DeclaredMethod, Unsupported> {
        let (is_virtual, is_abstract) = inheritance::dispatch(modifiers);

        Ok(DeclaredMethod {
            is_virtual,
            is_abstract,
            name: variable_name(variable),
            type_parameters: Vec::new(),
            bounds: Vec::new(),
            parameters: Vec::new(),
            named: Vec::new(),
            returns: Some(self.written(hint, scope)?),
            is_static: modifiers.iter().any(|modifier| matches!(modifier, Modifier::Static(_))),
            computed: true,
            is_async: false,
            yields: false,
            variadic: false,
            optional: Vec::new(),
            when_used: false,
            receives: false,
            by_ref: false,
            test: None,
        })
    }

    fn declared_method(&self, method: &Method<'_>, scope: &[Vec<u8>]) -> Result<DeclaredMethod, Unsupported> {
        let type_parameters = names_of(method.type_parameters);
        let scope = [scope, &type_parameters].concat();
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter(parameter, &scope))
            .collect::<Result<Vec<_>, _>>()?;
        let returns = match &method.return_type_hint {
            Some(hint) if matches!(hint.hint, Hint::Void(_) | Hint::Never(_)) => None,
            Some(hint) => Some(self.written(&hint.hint, &scope)?),
            None => return self.refuse(method, "A method with no return type"),
        };
        let is_async = method.modifiers.contains_async();
        let returns = if is_async { Some(Written::Async(returns.map(Box::new))) } else { returns };

        let (is_virtual, is_abstract) = inheritance::dispatch(&method.modifiers);
        // A method that names a member of `Self` runs for the class of its object, as one a class below overrides does.
        let is_virtual = is_virtual || (!is_static(method) && reads_named_self(method));

        Ok(DeclaredMethod {
            is_virtual,
            is_abstract,
            name: method.name.value.to_vec(),
            type_parameters,
            bounds: self.bounds_of(method.type_parameters, &scope),
            parameters,
            named: method.parameter_list.parameters.iter().map(|parameter| parameter.variable.name.to_vec()).collect(),
            returns,
            is_static: is_static(method),
            computed: false,
            is_async,
            yields: match &method.body {
                MethodBody::Concrete(block) => !Node::Block(block).filter_map(yield_in).is_empty(),
                _ => false,
            },
            variadic: method.parameter_list.parameters.iter().any(|parameter| parameter.ellipsis.is_some()),
            optional: self.optional(method)?,
            when_used: false,
            receives: false,
            by_ref: false,
            test: self.test_runs(method)?,
        })
    }

    /// A named constructor, which a class declares as a static method that gives an object of the class.
    fn declared_named_constructor(
        &self,
        class: Item<'_>,
        constructor: &NamedConstructor<'_>,
        scope: &[Vec<u8>],
    ) -> Result<DeclaredMethod, Unsupported> {
        let parameters = constructor
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter(parameter, scope))
            .collect::<Result<Vec<_>, _>>()?;
        let own = scope.iter().map(|name| Written::Parameter(name.clone())).collect();

        Ok(DeclaredMethod {
            is_virtual: false,
            is_abstract: false,
            name: constructor.name.value.to_vec(),
            type_parameters: Vec::new(),
            bounds: self.bounds_of(None, scope),
            parameters,
            named: constructor.parameter_list.parameters.iter().map(|held| held.variable.name.to_vec()).collect(),
            returns: Some(Written::Class(self.key(class), own)),
            is_static: true,
            computed: false,
            is_async: false,
            yields: false,
            variadic: constructor.parameter_list.parameters.iter().any(|parameter| parameter.ellipsis.is_some()),
            optional: self.optional_of(&constructor.parameter_list)?,
            when_used: false,
            receives: false,
            by_ref: false,
            test: None,
        })
    }

    /// The runs of a method `[Test]` marks: one, or one for each of its `arguments`.
    fn test_runs(&self, method: &Method<'_>) -> Result<Option<Vec<Option<Fallback>>>, Unsupported> {
        let mut attributes = method.attribute_lists.iter().flat_map(|list| list.attributes.iter());
        let Some(attribute) =
            attributes.find(|attribute| self.checked.names().get(&attribute.name).eq_ignore_ascii_case(TEST))
        else {
            return Ok(None);
        };
        let Some(argument) = attribute.argument_list.as_ref().and_then(|list| list.arguments.first()) else {
            return Ok(Some(vec![None]));
        };
        let Some(Expression::Array(array)) = argument.value() else {
            return self.refuse(method, "A `[Test]` with `arguments` that are no written list");
        };
        let mut runs = Vec::new();
        for element in array.elements.iter() {
            let ArrayElement::Value(element) = element else {
                return self.refuse(method, "A `[Test]` with `arguments` that are no written list");
            };
            runs.push(Some(match element.value {
                Expression::Literal(Literal::Null(_)) => Fallback::Null,
                Expression::Literal(Literal::True(_)) => Fallback::Bool(true),
                Expression::Literal(Literal::False(_)) => Fallback::Bool(false),
                Expression::Literal(Literal::Integer(integer)) => match integer.value.map(i64::try_from) {
                    Some(Ok(value)) => Fallback::Int(value),
                    _ => return self.refuse(method, "A test's argument past `int`'s range"),
                },
                Expression::Literal(Literal::String(text)) if text.value.is_some() => {
                    Fallback::Text(text.value.unwrap_or_default().to_vec())
                }
                _ => return self.refuse(method, "A test's argument other than a written `int`, `bool` or `string`"),
            }));
        }

        Ok(Some(runs))
    }

    /// A member of an `extension` block is the static method it runs as, whose first parameter is the receiver, and
    /// whose type parameters are the block's, then its own.
    fn declared_extension(
        &self,
        extension: &Extension<'_>,
        member: &ClassLikeMember<'_>,
        scope: &[Vec<u8>],
    ) -> Result<DeclaredMethod, Unsupported> {
        let ClassLikeMember::Method(method) = member else {
            return self.refuse(member, "A member of an extension that is not a method");
        };
        let block = names_of(extension.type_parameters);
        let scope = [scope, &block].concat();
        let mut declared = self.declared_method(method, &scope)?;
        declared.type_parameters = [block, declared.type_parameters].concat();
        declared.when_used = true;
        if !declared.is_static {
            let Some(receiver) = extension.receiver_parameter() else {
                return self.refuse(method, "A method of an extension with no receiver");
            };
            if receiver.ampersand.is_some() {
                return self.refuse(method, "A method of a `ref` extension");
            }
            // A library's `ref` receiver is one whose members the compiler runs itself.
            declared.by_ref = !self.checked.file().is_standard_library
                && receiver.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Ref(_)));
            declared.parameters.insert(0, self.parameter(receiver, &scope)?);
            declared.is_static = true;
            declared.receives = true;
        }

        Ok(declared)
    }

    /// An indexer is a method for each of its accessors: [`GET`] takes its parameters, and [`SET`] the value after
    /// them.
    fn declared_indexer(&self, indexer: &Indexer<'_>, scope: &[Vec<u8>]) -> Result<Vec<DeclaredMethod>, Unsupported> {
        let parameters = indexer
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter(parameter, scope))
            .collect::<Result<Vec<_>, _>>()?;
        let kind = self.written(&indexer.hint, scope)?;
        let (is_virtual, is_abstract) = inheritance::dispatch(&indexer.modifiers);
        let accessor = |name: &[u8], parameters, returns| DeclaredMethod {
            name: name.to_vec(),
            type_parameters: Vec::new(),
            bounds: Vec::new(),
            parameters,
            named: Vec::new(),
            returns,
            is_static: false,
            is_virtual,
            is_abstract,
            computed: false,
            when_used: false,
            receives: false,
            by_ref: false,
            test: None,
            is_async: false,
            yields: false,
            variadic: false,
            optional: Vec::new(),
        };
        let mut methods = Vec::new();
        if indexer.get().is_some() {
            methods.push(accessor(GET, parameters.clone(), Some(kind.clone())));
        }
        if indexer.set().is_some() {
            methods.push(accessor(SET, [parameters, vec![kind]].concat(), None));
        }

        Ok(methods)
    }

    /// The method `name` of the objects of `instance`, such as an indexer's accessor, as a call, and what it takes and gives.
    fn accessor(
        &self,
        tables: &Tables,
        instance: &Instance,
        name: &[u8],
    ) -> Option<(Accessor, Vec<Type>, Option<Type>)> {
        if let Some(slot) = self.slot(tables, instance, name) {
            return Some((Accessor::Slot(slot.index, slot.returns), slot.parameters.clone(), slot.returns));
        }
        let signature = self.method_of(tables, instance, name, Vec::new())?;
        let called = match inheritance::virtual_slot(tables, &instance.class, name) {
            Some(slot) => Accessor::Slot(slot.index, slot.returns),
            None => Accessor::Method(signature.id),
        };

        Some((called, signature.parameters.clone(), signature.returns))
    }

    /// The read `access` of an indexer of the object of `instance`.
    fn indexed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        access: &ArrayAccess<'_>,
        instance: &Instance,
    ) -> Result<mir::Expression, Unsupported> {
        let Some((get, parameters, returns)) = self.accessor(body.tables, instance, GET) else {
            return self.refuse(expression, "A read of this index");
        };
        let object = self.expression(body, access.array)?;
        let index = self.expression_as(body, access.index, parameters.first().copied())?;
        let called = get.call(vec![object, index]);

        Ok(match returns {
            Some(returns) => self.narrowed(body, expression, returns, called),
            None => called,
        })
    }

    /// An operator is the static method it runs as, such as `op_Equality`.
    fn declared_operator(&self, operator: &Operator<'_>, scope: &[Vec<u8>]) -> Result<DeclaredMethod, Unsupported> {
        let parameters = operator
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter(parameter, scope))
            .collect::<Result<Vec<_>, _>>()?;
        let Some(name) = php_operator_name(&operator.symbol, parameters.len()) else {
            return self.refuse(operator, "This operator");
        };

        Ok(DeclaredMethod {
            is_virtual: false,
            is_abstract: false,
            type_parameters: Vec::new(),
            bounds: Vec::new(),
            name: name.to_vec(),
            parameters,
            named: Vec::new(),
            returns: Some(self.written(&operator.return_type_hint.hint, scope)?),
            is_static: true,
            computed: false,
            is_async: false,
            yields: false,
            variadic: false,
            optional: Vec::new(),
            when_used: false,
            receives: false,
            by_ref: false,
            test: None,
        })
    }

    fn key(&self, class: Item<'_>) -> Vec<u8> {
        self.checked.names().get(class.name).to_ascii_lowercase()
    }

    /// The type `found` is, where `arguments` gives each type parameter its type.
    fn concrete(&self, found: &TUnion, arguments: &[(Vec<u8>, Concrete)]) -> Option<Concrete> {
        // A `void` inside a type, as in `Result<void, E>`, holds null.
        if found.is_void() {
            return Some(Concrete::Value(Type::Mixed));
        }
        // Before the test for null, which an unconstrained type parameter passes.
        if let [TAtomic::GenericParameter(parameter)] = found.types.as_ref() {
            return Written::Parameter(parameter.parameter_name.as_bytes().to_vec()).with(arguments);
        }
        // `Any` holds null already, so `Any?` is no wider.
        if found.is_mixed() {
            return Some(Concrete::Value(Type::Mixed));
        }
        if found.accepts_null() && !found.is_null() && !found.has_nullable_mixed() {
            return Some(nullable(self.concrete(&found.to_non_nullable(), arguments)?));
        }
        if let [TAtomic::Iterable(iterable)] = found.types.as_ref() {
            return Some(Concrete::Iterable(Box::new(self.concrete(iterable.get_value_type(), arguments)?)));
        }
        if let [first, second] = found.types.as_ref() {
            let held = |atomic: &TAtomic| self.concrete(&TUnion::from_atomic(atomic.clone()), arguments);
            if let Some(found) = held(first).zip(held(second)).and_then(|(one, other)| either_async(one, other)) {
                return Some(found);
            }
        }
        if found.is_int() {
            return Some(Concrete::Value(Type::Int));
        }
        if found.is_float() {
            return Some(Concrete::Value(Type::Float));
        }
        if found.is_bool() {
            return Some(Concrete::Value(Type::Bool));
        }
        // `EnumCase` holds its case as the `Object` it is.
        if let [TAtomic::Object(TObject::Any)] = found.types.as_ref() {
            return Some(Concrete::Value(Type::Object));
        }
        // A class value is its class's name, so it is held as a `string`.
        if found.is_string() || class_value(found) {
            return Some(Concrete::Value(Type::Text));
        }
        if let [TAtomic::Callable(TCallable::Signature(signature))] = found.types.as_ref() {
            // A lambda whose block gives nothing is `void`.
            let returns = match signature.get_return_type().filter(|returns| !returns.is_void() && !returns.is_null()) {
                Some(returns) => Some(Box::new(self.concrete(returns, arguments)?)),
                None => None,
            };
            let parameters = signature
                .get_parameters()
                .iter()
                .map(|parameter| self.concrete(parameter.get_type_signature()?, arguments))
                .collect::<Option<_>>()?;

            let effects = signature.effects.iter().flatten().map(|effect| effect.as_bytes().to_vec()).collect();

            return Some(Concrete::Function(returns, parameters, effects));
        }
        if let [TAtomic::Array(TArray::List(list))] = found.types.as_ref() {
            if list.tuple_names.is_some() {
                let elements = list.known_elements.iter().flatten().map(|(_, (_, found))| found);

                return elements
                    .map(|found| self.concrete(found, arguments))
                    .collect::<Option<_>>()
                    .map(Concrete::Tuple);
            }
            // A literal's type gives each element apart, and names no element type of its own.
            let element = match &list.known_elements {
                Some(known) if list.element_type.is_never() => {
                    let given = known.values().filter(|(_, element)| !element.is_null());
                    let types = given.map(|(_, element)| self.concrete(element, arguments));
                    let types = types.collect::<Option<Vec<_>>>()?;
                    let first = types.first()?;
                    if types.iter().all(|other| other == first) {
                        // A literal of values of one type and `null`s holds a `T?`.
                        if types.len() < known.len() { nullable(first.clone()) } else { first.clone() }
                    } else {
                        match self.one_enum(known.values().flat_map(|(_, element)| element.types.iter()), arguments) {
                            Some(shared) => shared,
                            // Objects of different classes are a `List` of any of them.
                            None if types.iter().all(|held| matches!(held, Concrete::Object(_))) => {
                                let held = Concrete::Value(Type::Object);

                                if types.len() < known.len() { nullable(held) } else { held }
                            }
                            // A native states its tuple as a list of a type for each place.
                            None if types.len() == known.len() => return Some(Concrete::Tuple(types)),
                            None => return None,
                        }
                    }
                }
                _ => self.concrete(&list.element_type, arguments)?,
            };

            return list_of(element);
        }
        if let [TAtomic::Array(TArray::Set(element))] = found.types.as_ref() {
            return Some(Concrete::Set(Box::new(self.concrete(element, arguments)?)));
        }
        // A literal's type gives each key and value apart.
        if let [TAtomic::Array(TArray::Keyed(map))] = found.types.as_ref() {
            // A literal of values of one type and `null`s holds a `T?`.
            let one = |types: Vec<&TUnion>| {
                let held = types.len();
                let given: Vec<_> = types.into_iter().filter(|found| !found.is_null()).collect();
                let nulls = given.len() < held;
                let mut types = given.into_iter().map(|found| self.concrete(found, arguments));
                let first = types.next()??;
                let same = types.all(|other| other.as_ref() == Some(&first));

                same.then(|| if nulls { nullable(first.clone()) } else { first.clone() })
            };
            let (key, value) = match (&map.parameters, &map.known_items) {
                (Some((key, value)), None) => (self.concrete(key, arguments)?, self.concrete(value, arguments)?),
                (None, Some(items)) => {
                    let keys: Vec<TUnion> = items.keys().map(ArrayKey::to_union).collect();

                    // Items of one type and `null`s hold a `T?`.
                    let given: Vec<&TUnion> =
                        items.values().map(|(_, value)| value).filter(|value| !value.is_null()).collect();
                    let nulls = given.len() < items.len();
                    let value = one(given).map(|value| if nulls { nullable(value) } else { value });

                    // A shape whose items differ is a `Map` of values of any type.
                    (one(keys.iter().collect())?, value.unwrap_or(Concrete::Value(Type::Mixed)))
                }
                _ => return None,
            };

            return Some(Concrete::Map(Box::new(key), Box::new(value)));
        }
        // The array a test of a value narrows to, beside the `Map` object `new` makes, is the one `Map` they both are.
        if let [left, right] = found.types.as_ref() {
            for (array, object) in [(left, right), (right, left)] {
                if let TAtomic::Object(TObject::Named(held)) = object
                    && held.name.as_bytes().eq_ignore_ascii_case(b"Sharp\\Map")
                    && let Some([key, value]) = held.type_parameters.as_deref()
                    && let Some(Concrete::Map(of_key, of_value)) =
                        self.concrete(&TUnion::from_atomic(array.clone()), arguments)
                    && self.concrete(key, arguments).as_ref() == Some(&*of_key)
                    && self.concrete(value, arguments).as_ref() == Some(&*of_value)
                {
                    return Some(Concrete::Map(of_key, of_value));
                }
            }
        }
        // `T|Async<T>` is held as its `Async`.
        if let [left, right] = found.types.as_ref() {
            for (given, waited) in [(left, right), (right, left)] {
                if let TAtomic::Object(TObject::Named(object)) = waited
                    && object.name.as_bytes().eq_ignore_ascii_case(ASYNC)
                    && let Some([gives]) = object.type_parameters.as_deref()
                    && gives.types.as_ref() == std::slice::from_ref(given)
                {
                    return Some(Concrete::Async(Some(Box::new(self.concrete(gives, arguments)?))));
                }
            }
        }
        if let Some(object) = found.get_single_named_object()
            && object.name.as_bytes().eq_ignore_ascii_case(ASYNC)
        {
            let gives = match object.type_parameters.as_deref().and_then(<[TUnion]>::first) {
                Some(gives) if !gives.is_void() => Some(Box::new(self.concrete(gives, arguments)?)),
                _ => None,
            };

            return Some(Concrete::Async(gives));
        }
        if let Some(object) = found.get_single_named_object() {
            if object.name.as_bytes().eq_ignore_ascii_case(number::NUMBER) {
                return Some(Concrete::Value(Type::Text));
            }
            if object.name.as_bytes().eq_ignore_ascii_case(number::MODE) {
                return Some(Concrete::Value(Type::Int));
            }
            if object.name.as_bytes().eq_ignore_ascii_case(POINTER.as_bytes()) {
                return Some(Concrete::Value(Type::Int));
            }
            match c_backing(object.name.as_bytes()) {
                Some(CBacking::Int) => return Some(Concrete::Value(Type::Int)),
                Some(CBacking::Float) => return Some(Concrete::Value(Type::Float)),
                Some(CBacking::String) => return Some(Concrete::Value(Type::Text)),
                None => {}
            }
            let types = object
                .type_parameters
                .iter()
                .flatten()
                .map(|parameter| self.concrete(parameter, arguments))
                .collect::<Option<Vec<_>>>()?;
            let class = object.name.as_bytes().to_ascii_lowercase();
            if class == WEAK_MAP {
                return Some(Concrete::Value(Type::Object));
            }
            // No member of `Expression<F>` names its `F`, so each one is the one class.
            let types = if class == EXPRESSION { Vec::new() } else { types };

            return Some(Concrete::Object(Instance { class, arguments: types }));
        }
        if found.types.len() > 1
            && let Some(owner) = self.one_enum(found.types.iter(), arguments)
        {
            return Some(owner);
        }
        // A union of exception types is a `Throwable`.
        let thrown = |atomic: &TAtomic| {
            matches!(atomic, TAtomic::Object(TObject::Named(object))
                if self.codebase.is_instance_of(object.name, word("throwable")))
        };
        if found.types.len() > 1 && found.types.iter().all(thrown) {
            return Some(Concrete::Object(Instance { class: b"throwable".to_vec(), arguments: Vec::new() }));
        }
        // A union of lists of one type is that list: a variable a loop assigns a literal is the declared list and the literal.
        let list = |atomic: &TAtomic| matches!(atomic, TAtomic::Array(TArray::List(_)));
        if found.types.len() > 1 && found.types.iter().all(list) {
            let mut lists =
                found.types.iter().map(|atomic| self.concrete(&TUnion::from_atomic(atomic.clone()), arguments));
            if let Some(Some(first)) = lists.next()
                && lists.all(|other| other.as_ref() == Some(&first))
            {
                return Some(first);
            }
        }
        // A union of built-in types holds a value of any type.
        let built_in = |atomic: &TAtomic| matches!(atomic, TAtomic::Scalar(_) | TAtomic::Array(_));
        if found.types.len() > 1 && found.types.iter().all(built_in) {
            return Some(Concrete::Value(Type::Mixed));
        }
        // A union of classes holds an object of one of them.
        let class = |atomic: &TAtomic| matches!(atomic, TAtomic::Object(TObject::Named(_)));
        if found.types.len() > 1 && found.types.iter().all(class) {
            return Some(Concrete::Value(Type::Object));
        }
        // A union of the program's classes and built-in types holds a value of any type. A union with one of PHP's
        // classes, such as the `Stringable|string` a native takes, is none of them.
        let own = |atomic: &TAtomic| {
            matches!(atomic, TAtomic::Object(TObject::Named(held))
                if self.codebase.get_class_like(held.name).is_some_and(|found| !found.flags.is_built_in()))
        };
        if found.types.len() > 1 && found.types.iter().all(|atomic| built_in(atomic) || own(atomic)) {
            return Some(Concrete::Value(Type::Mixed));
        }
        let cases = found.get_enum_cases();
        let (name, _) = *cases.first()?;

        (cases.len() == found.types.len() && cases.iter().all(|(other, _)| *other == name))
            .then(|| Concrete::Object(Instance { class: name.as_bytes().to_ascii_lowercase(), arguments: Vec::new() }))
    }

    /// The enum with data whose value each of `types` is, when they are cases of one and the enum itself.
    fn one_enum<'types>(
        &self,
        types: impl Iterator<Item = &'types TAtomic>,
        arguments: &[(Vec<u8>, Concrete)],
    ) -> Option<Concrete> {
        let mut owners = types.map(|atomic| {
            let TAtomic::Object(TObject::Named(object)) = atomic else {
                return None;
            };
            let class = self.codebase.get_class_like(object.name)?;
            let owner = class.direct_parent_class.filter(|_| class.flags.is_enum_case_class()).unwrap_or(object.name);
            let types = object.type_parameters.iter().flatten().map(|found| self.concrete(found, arguments));

            Some(Instance {
                class: owner.as_bytes().to_ascii_lowercase(),
                arguments: types.collect::<Option<Vec<_>>>()?,
            })
        });
        let first = owners.next()??;

        owners.all(|other| other.as_ref() == Some(&first)).then_some(Concrete::Object(first))
    }

    /// The class the checker found `expression` to be an object of, or the enum it found it a case of.
    fn class_of(&self, body: &Body<'_>, expression: &Expression<'_>) -> Option<Instance> {
        if let Expression::GenericClass(_) = expression {
            return self.named_class(body, expression);
        }
        if let (Expression::ConstantAccess(name), Some((_, instance))) = (expression.unparenthesized(), &body.this)
            && matches!(self.checked.names().binding(&name.name), Some(Binding::This))
        {
            return Some(instance.clone());
        }
        // A class's name is no value, so the checker gives it no type.
        if let Expression::ConstantAccess(name) = expression.unparenthesized()
            && matches!(self.checked.names().binding(&name.name), Some(Binding::Class | Binding::TypeParameter { .. }))
        {
            return None;
        }
        let found = match self.concrete(self.checked.types().expression_type(expression), body.arguments)? {
            Concrete::Nullable(held) => *held,
            found => found,
        };
        match found {
            Concrete::Object(instance) => Some(instance),
            _ => None,
        }
    }

    /// A call of one of the natives `Sharp.Net.Routes` records and runs the matched route by, or none for another.
    fn route_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let runtime = |symbol, returns, values| mir::Expression::Runtime(symbol, returns, values);
        let written: Vec<&Expression<'_>> = arguments
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Positional(argument) => Some(argument.value),
                _ => None,
            })
            .collect();
        let function_value = |body: &mut Body<'_>, value: &Expression<'_>| {
            if matches!(value.unparenthesized(), Expression::Literal(Literal::Null(_))) {
                return Ok(mir::Expression::Null(Type::Object));
            }
            self.expression(body, value)
        };

        // `Commands` records its handler through a native of the same name, which `command_native` compiles.
        if body.this.as_ref().is_some_and(|(_, instance)| instance.class == commands::COMMANDS) {
            return Ok(None);
        }

        Ok(Some(match (name, written.as_slice()) {
            (b"endpoint", [handler, argument]) => {
                // The request runs the route once `main` returns, so the program declares what runs it.
                let routes = Instance { class: ROUTES.to_vec(), arguments: Vec::new() };
                if self.method_of(body.tables, &routes, b"dispatch", Vec::new()).is_none() {
                    return self.refuse(expression, "A route without the library's `Routes`");
                }
                let handler = function_value(body, handler)?;
                let argument = self.expression_as(body, argument, Some(Type::Mixed))?;

                runtime("sharp_route_endpoint", Type::Bool, vec![handler, argument])
            }
            (b"openGroup", [filter]) => runtime("sharp_route_open", Type::Bool, vec![function_value(body, filter)?]),
            (b"closeGroup", []) => runtime("sharp_route_close", Type::Bool, Vec::new()),
            (b"callEndpoint", [context, depth, next]) => {
                let values = vec![
                    self.expression_as(body, context, Some(Type::Object))?,
                    self.expression_as(body, depth, Some(Type::Int))?,
                    function_value(body, next)?,
                ];
                let Some(function) = self.route_layer(body.tables) else {
                    return self.refuse(expression, "A route without the library's `Routes`");
                };

                mir::Expression::Call(function, values)
            }
            _ => return Ok(None),
        }))
    }

    /// The function of `Internal.callEndpoint`: the layer `depth` of the matched route, which takes the request's
    /// context and what runs the layer inside it. It gives the filter of the group `depth`, or past the groups, the
    /// handler with its value, or the response the match answered.
    fn route_layer(&self, tables: &Tables) -> Option<mir::FunctionId> {
        let routes = Instance { class: ROUTES.to_vec(), arguments: Vec::new() };
        let ready = self.method_of(tables, &routes, b"ready", Vec::new())?.id;
        let [context, depth, next, held] = [0, 1, 2, 3].map(mir::Local);
        let read = |local| mir::Expression::Local(local);
        let runtime = |symbol, returns, values| mir::Expression::Runtime(symbol, returns, values);
        let argument = || runtime("sharp_route_argument", Type::Mixed, Vec::new());
        let object = || mir::Expression::Unboxed(Type::Object, Box::new(argument()));
        let run = |values| mir::Statement::Return(Some(mir::Expression::Invoke(0, Some(Type::Async), values)));
        let when = |condition, then| mir::Statement::If { condition, then: vec![then], otherwise: Vec::new() };
        let none = |local| mir::Expression::IsNull(Box::new(read(local)));
        let some = |local| mir::Expression::Unary(mir::Unary::Not, Box::new(none(local)));
        let empty = mir::Expression::IsNull(Box::new(argument()));
        let body = vec![
            mir::Statement::Set(held, runtime("sharp_route_filter", Type::Object, vec![read(depth)])),
            when(some(held), run(vec![read(held), read(context), read(next)])),
            mir::Statement::Set(held, runtime("sharp_route_handler", Type::Object, Vec::new())),
            when(none(held), mir::Statement::Return(Some(mir::Expression::Call(ready, vec![object()])))),
            when(empty, run(vec![read(held), read(context)])),
            run(vec![read(held), read(context), object()]),
        ];
        let locals = vec![Type::Object, Type::Int, Type::Object, Type::Object];

        Some(tables.written("callEndpoint", 3, locals, Type::Async, body))
    }

    /// Whether the checker types the expression as PHP's `WeakMap`.
    fn is_weak_map(&self, expression: &Expression<'_>) -> bool {
        // A class's name is no value, so the checker gives it no type.
        if let Expression::ConstantAccess(name) = expression.unparenthesized()
            && matches!(self.checked.names().binding(&name.name), Some(Binding::Class | Binding::TypeParameter { .. }))
        {
            return false;
        }
        let named = matches!(
            expression,
            Expression::Identifier(_)
                | Expression::GenericClass(_)
                | Expression::SuperOf(_)
                | Expression::Parent(_)
                | Expression::Self_(_)
        );
        if named || names_global(expression) {
            return false;
        }
        let found = self.checked.types().expression_type(expression);

        found.get_single_named_object().is_some_and(|object| object.name.as_bytes().eq_ignore_ascii_case(WEAK_MAP))
    }

    /// A call of a method of PHP's `WeakMap`, which `Sharp.WeakMap` makes.
    fn weak_map(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        map: &Expression<'_>,
        method: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let (symbol, gives, parameters): (_, _, &[Type]) = match method {
            b"offsetExists" => ("sharp_weak_map_has", Type::Bool, &[Type::Object]),
            b"offsetGet" => ("sharp_weak_map_get", Type::Mixed, &[Type::Object]),
            b"offsetSet" => ("sharp_weak_map_set", Type::Bool, &[Type::Object, Type::Mixed]),
            b"offsetUnset" => ("sharp_weak_map_remove", Type::Bool, &[Type::Object]),
            b"count" => ("sharp_weak_map_count", Type::Int, &[]),
            _ => return self.refuse(expression, "This method of `WeakMap`"),
        };
        let held = self.expression_as(body, map, Some(Type::Object))?;
        let mut values = self.arguments(body, expression, arguments, parameters, None, &[])?;
        values.insert(0, held);
        let called = mir::Expression::Runtime(symbol, gives, values);
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);

        Ok(match found {
            Some(found) if gives == Type::Mixed && found.kind() != Type::Mixed => {
                mir::Expression::Unboxed(found.kind(), Box::new(called))
            }
            _ => called,
        })
    }

    /// What the program holds of the class. For one `tables` does not hold yet, it notes the use and gives what the
    /// class will be.
    fn info(&self, tables: &Tables, instance: &Instance) -> Option<Arc<ClassInfo>> {
        if let Some(info) = tables.classes.get(instance) {
            return Some(Arc::clone(info));
        }
        let template = tables.templates.get(&instance.class)?;
        let arguments = bound(&template.type_parameters, &instance.arguments)?;
        let info = class_info(template, arguments, mir::ClassId(0))?;
        self.used.borrow_mut().insert(Specialization(Use::Class(instance.clone())));

        Some(Arc::new(info))
    }

    /// What the program holds of the method with the type arguments `types`, noted as [`Self::info`] notes a class.
    fn method_of(
        &self,
        tables: &Tables,
        instance: &Instance,
        name: &[u8],
        types: Vec<Concrete>,
    ) -> Option<Arc<Signature>> {
        let key = (instance.clone(), name.to_vec(), types);
        if let Some(signature) = tables.signatures.get(&key) {
            return Some(Arc::clone(signature));
        }
        let mut arguments = self.info(tables, instance)?.arguments.clone();
        let template = tables.templates.get(&instance.class)?;
        let Some(method) = template.methods.iter().find(|method| method.name == name) else {
            let base = Instance { class: template.base.clone()?, arguments: Vec::new() };

            return self.method_of(tables, &base, name, key.2);
        };
        if method.is_abstract {
            return None;
        }
        arguments.extend(bound(&method.type_parameters, &key.2)?);
        let signature = signature(method, arguments, mir::FunctionId(0))?;
        if !method.type_parameters.is_empty() || method.when_used {
            self.used.borrow_mut().insert(Specialization(Use::Method(key.0, key.1, key.2)));
        }

        Some(Arc::new(signature))
    }

    /// What a parameter of the type takes when a call leaves out an argument of `fallback`.
    fn filled_default(&self, tables: &Tables, fallback: &Fallback, kind: Type) -> Option<mir::Expression> {
        let Fallback::Made(class, arguments) = fallback else {
            return fallback.value(kind, &tables.classes);
        };
        if kind != Type::Object {
            return None;
        }
        let instance = Instance { class: class.clone(), arguments: Vec::new() };
        let constructor = self.method_of(tables, &instance, CONSTRUCTOR, Vec::new())?;
        // The `new` writes each parameter up to the first it leaves to its own default.
        let required = constructor.parameters.len().checked_sub(constructor.optional.len())?;
        if arguments.len() < required || arguments.len() > constructor.parameters.len() {
            return None;
        }
        let left = constructor.optional.get(arguments.len() - required..)?;
        let arguments = arguments
            .iter()
            .chain(left)
            .zip(&constructor.parameters)
            .map(|(argument, kind)| self.filled_default(tables, argument, *kind))
            .collect::<Option<_>>()?;

        Some(mir::Expression::New(self.info(tables, &instance)?.id, constructor.id, arguments))
    }

    /// The case `access` names, when it names one.
    fn case(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        access: &PropertyAccess<'_>,
    ) -> Option<mir::Expression> {
        // With type arguments written, as `Lookup<int>.Missing`, the case takes those, and otherwise the result's.
        let (object, given_by) = match access.object {
            Expression::GenericClass(generic) => (generic.class, access.object),
            object => (object, expression),
        };
        let (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(case)) = (object, &access.property)
        else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return None;
        }
        self.case_of(body, given_by, &self.checked.names().get(&name.name).to_ascii_lowercase(), case.value)
    }

    /// The case `case` of the enum `class`.
    fn case_of(
        &self,
        body: &Body<'_>,
        given_by: &Expression<'_>,
        class: &[u8],
        case: &[u8],
    ) -> Option<mir::Expression> {
        if let Some((found, template)) = self.data_case(body, given_by, class, case) {
            return (!template.methods.iter().any(|method| method.name == CONSTRUCTOR))
                .then_some(mir::Expression::Case(found.id, 0));
        }
        let class = body.tables.classes.get(&Instance { class: class.to_vec(), arguments: Vec::new() })?;

        class.cases.get(case).map(|index| mir::Expression::Case(class.id, *index))
    }

    /// `cases` of an enum: a `List` of its cases, in the order the enum declares them. None for any other call.
    fn listed_cases(&self, body: &Body<'_>, object: &Expression<'_>) -> Option<mir::Expression> {
        let Expression::ConstantAccess(name) = object else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return None;
        }
        let class = self.checked.names().get(&name.name).to_ascii_lowercase();
        let template = body.tables.templates.get(&class).filter(|template| template.kind == Kind::Enum)?;
        let info = body.tables.classes.get(&Instance { class, arguments: Vec::new() })?;
        let cases = (0..template.cases.len()).map(|index| mir::Expression::Case(info.id, index)).collect();

        Some(mir::Expression::List(mir::Element::Counted, cases))
    }

    /// `from` or `tryFrom` of a backed enum: the case whose value the argument is. For any other, `from` throws and
    /// `tryFrom` gives null. None for any other call.
    fn backed_case(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
        member: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Expression::ConstantAccess(name) = object else {
            return Ok(None);
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return Ok(None);
        }
        let tables = body.tables;
        let class = self.checked.names().get(&name.name).to_ascii_lowercase();
        let Some(template) = tables.templates.get(&class).filter(|template| template.kind == Kind::Enum) else {
            return Ok(None);
        };
        let kind = match template.cases.first() {
            Some((_, Some(mir::CaseValue::Int(_)))) => Type::Int,
            Some((_, Some(mir::CaseValue::Text(_)))) => Type::Text,
            _ => return Ok(None),
        };
        let Some(info) = tables.classes.get(&Instance { class, arguments: Vec::new() }) else {
            return Ok(None);
        };
        let Some(value) = self.arguments(body, expression, arguments, &[kind], None, &[])?.pop() else {
            return Ok(None);
        };
        let held = body.temporary(kind);
        let mut found = if member == b"tryFrom" {
            mir::Expression::Null(Type::Object)
        } else {
            let quote: &[u8] = if kind == Type::Text { b"\"" } else { b"" };
            let written = match kind {
                Type::Int => mir::Expression::IntToText(Box::new(mir::Expression::Local(held))),
                _ => mir::Expression::Local(held),
            };
            // PHP's `ValueError` writes the name with `\`.
            let full: Vec<u8> = template.name.iter().map(|&byte| if byte == b'.' { b'\\' } else { byte }).collect();
            let rest = [quote, b" is not a valid backing value for enum ", &full].concat();
            let message = vec![mir::Expression::Text(quote.to_vec()), written, mir::Expression::Text(rest)];
            let thrown = mir::Expression::Exception(mir::Exception::Error, Box::new(mir::Expression::Join(message)));

            mir::Expression::Throw(Box::new(thrown), Type::Object)
        };
        for (index, (_, case)) in template.cases.iter().enumerate().rev() {
            let case = match case {
                Some(mir::CaseValue::Int(case)) => mir::Expression::Int(*case),
                Some(mir::CaseValue::Text(case)) => mir::Expression::Text(case.clone()),
                None => return Ok(None),
            };
            let held = Box::new(mir::Expression::Local(held));
            let same = mir::Expression::Binary(mir::Binary::Equal, kind, held, Box::new(case));
            let chosen = mir::Expression::Case(info.id, index);
            found = mir::Expression::Conditional(Box::new(same), Box::new(chosen), Box::new(found));
        }

        Ok(Some(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(value))), Box::new(found))))
    }

    /// The cases of the enum that `object` names, in the order it declares them. None for what names no enum, and for
    /// one whose cases hold data.
    fn every_case(&self, body: &Body<'_>, object: &Expression<'_>) -> Option<mir::Expression> {
        let Expression::ConstantAccess(name) = object else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return None;
        }
        let class = self.checked.names().get(&name.name).to_ascii_lowercase();
        let template = body.tables.templates.get(&class).filter(|template| template.kind == Kind::Enum)?;
        let class = body.tables.classes.get(&Instance { class, arguments: Vec::new() })?;
        let cases = (0..template.cases.len()).map(|index| mir::Expression::Case(class.id, index)).collect();

        Some(mir::Expression::List(mir::Element::Counted, cases))
    }

    /// The class and the declaration of the case `case` of the enum with data `class`, a lowercase name.
    /// The case of the enum `class` that `case` names, with the type arguments of the value `of` gives.
    fn data_case<'tables>(
        &self,
        body: &Body<'tables>,
        of: &Expression<'_>,
        class: &[u8],
        case: &[u8],
    ) -> Option<(Arc<ClassInfo>, &'tables Declared)> {
        let class = [class, b"\\", &case.to_ascii_lowercase()].concat();
        let template = body.tables.templates.get(&class).filter(|template| template.kind == Kind::Union)?;
        let arguments =
            if template.type_parameters.is_empty() { Vec::new() } else { self.class_of(body, of)?.arguments };

        Some((self.info(body.tables, &Instance { class, arguments })?, template))
    }

    /// `try operand`: the `Ok` value, or else a return of an `Err` of the function's `Result` with the same error.
    fn propagated(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        operand: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        const REFUSED: &str = "This `try`";
        let ok = self.data_case(body, operand, b"sharp\\result", b"Ok");
        let err = self.data_case(body, operand, b"sharp\\result", b"Err");
        let found = self.checked.types().inferred_type_arguments(expression).unwrap_or_default();
        let types: Option<Vec<Concrete>> = found.iter().map(|found| self.concrete(found, body.arguments)).collect();
        let (Some((ok, _)), Some((err, template)), Some(types)) = (ok, err, types) else {
            return self.refuse(expression, REFUSED);
        };
        let Some((_, Some(mir::CaseValue::Int(tag)))) = template.cases.first() else {
            return self.refuse(expression, REFUSED);
        };
        let tag = *tag;
        let instance = Instance { class: b"sharp\\result\\err".to_vec(), arguments: types };
        let thrown = self.info(body.tables, &instance);
        let made = self.method_of(body.tables, &instance, CONSTRUCTOR, Vec::new());
        let value = ok.fields.get(b"value".as_slice()).copied();
        let error = err.fields.get(b"error".as_slice()).copied();
        let (Some(thrown), Some(made), Some((value, gives)), Some((error, kind))) = (thrown, made, value, error) else {
            return self.refuse(expression, REFUSED);
        };
        let held = body.temporary(Type::Object);
        let read = |class, index| mir::Expression::Field(Box::new(mir::Expression::Local(held)), class, index);
        let error = match made.parameters.first() {
            Some(taken) if *taken == kind => read(err.id, error),
            Some(Type::Mixed) => mir::Expression::Boxed(kind, Box::new(read(err.id, error))),
            Some(taken) if *taken == kind.maybe() => mir::Expression::Some(Box::new(read(err.id, error))),
            _ => return self.refuse(expression, REFUSED),
        };
        let set = mir::Statement::Set(held, self.expression(body, operand)?);
        let thrown = mir::Expression::New(thrown.id, made.id, vec![error]);
        // The return ends what the statement holds so far, as it does after a `??`.
        let value = read(ok.id, value);
        let returned = mir::Expression::Leave(Box::new(mir::Statement::Return(Some(thrown))), gives);
        let value =
            mir::Expression::Conditional(Box::new(is_case(held, err.id, tag)), Box::new(returned), Box::new(value));

        Ok(mir::Expression::Around(vec![set], Box::new(value), Vec::new()))
    }

    /// The call that works out the computed property `property` of `object`, when it reads one. `receiver` is the
    /// object a `?.` has tested.
    fn computed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
        property: &ClassLikeMemberSelector<'_>,
        receiver: Option<mir::Expression>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = property else {
            return Ok(None);
        };
        let named = self.named_class(body, object);
        let on_a_class = named.is_some();
        let Some(instance) = named.or_else(|| self.class_of(body, object)) else {
            return Ok(None);
        };
        let template = body.tables.templates.get(&instance.class);
        let computed = inheritance::declaration(&body.tables.templates, &instance.class, name.value)
            .is_some_and(|(_, method)| method.computed);
        if computed
            && !on_a_class
            && let Some(slot) = inheritance::virtual_slot(body.tables, &instance.class, name.value)
        {
            let object = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            let called = mir::Expression::Invoke(slot.index, slot.returns, vec![object]);

            return Ok(Some(match slot.returns {
                Some(returns) => self.narrowed(body, expression, returns, called),
                None => called,
            }));
        }
        if !computed {
            // What a class holds in a field is read from it. Anything else an interface states runs through its slot.
            let held = template.is_some_and(|template| template.fields.iter().any(|(field, _)| field == name.value));
            let slot = Self::implemented_by(body.tables, &instance)
                .iter()
                .find_map(|interface| self.slot(body.tables, interface, name.value));
            let Some(slot) = slot.filter(|_| !held && !on_a_class) else {
                return Ok(None);
            };
            let object = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            let called = mir::Expression::Invoke(slot.index, slot.returns, vec![object]);

            return Ok(Some(match slot.returns {
                Some(returns) => self.narrowed(body, expression, returns, called),
                None => called,
            }));
        }
        let Some(signature) = self.method_of(body.tables, &instance, name.value, Vec::new()) else {
            return self.refuse(expression, "This property");
        };
        let mut values = Vec::new();
        if !signature.is_static {
            values.push(match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            });
        } else if !on_a_class {
            return self.refuse(expression, "A static property read on an object");
        }
        let called = mir::Expression::Call(signature.id, values);

        Ok(Some(match signature.returns {
            Some(returns) => self.narrowed(body, expression, returns, called),
            None => called,
        }))
    }

    /// The value of a constant read through its class's name, which the checker gives as the type of the read.
    fn constant(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        access: &PropertyAccess<'_>,
    ) -> Option<mir::Expression> {
        let Expression::ConstantAccess(name) = access.object else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return None;
        }
        let found = self.checked.types().expression_type(expression);
        if found.is_true() || found.is_false() {
            return Some(mir::Expression::Bool(found.is_true()));
        }

        found
            .get_single_literal_int_value()
            .map(mir::Expression::Int)
            .or_else(|| found.get_single_literal_float_value().map(mir::Expression::Float))
            .or_else(|| found.get_single_literal_string_value().map(|text| mir::Expression::Text(text.to_vec())))
            .or_else(|| {
                let ClassLikeMemberSelector::Identifier(read) = &access.property else {
                    return None;
                };
                let class = self.checked.names().get(&name.name).to_ascii_lowercase();
                let declared = body.tables.templates.get(&class)?;
                if let Some((_, enum_key, case)) = declared.case_constants.iter().find(|(held, ..)| held == read.value)
                {
                    return self.case_of(body, expression, enum_key, case);
                }
                let float = declared.constants.iter().find(|(held, _)| held == read.value);
                let collection = || declared.reflected_constants.iter().find_map(|held| held.held(read.value));

                float.map(|(_, value)| mir::Expression::Float(*value)).or_else(collection)
            })
    }

    /// A read of a constant of this file whose value is a string put together from other constants: it is put
    /// together where it is read.
    fn built_constant(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        access: &PropertyAccess<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(read)) =
            (access.object, &access.property)
        else {
            return Ok(None);
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class))
            || self.constant(body, expression, access).is_some()
        {
            return Ok(None);
        }
        let class = self.checked.names().get(&name.name);
        let classes = self.classes(self.checked.program().statements.as_slice())?;
        let members = classes.iter().filter(|item| self.checked.names().get(item.name) == class);
        let value = members.flat_map(|item| item.members.iter()).find_map(|member| {
            let ClassLikeMember::Constant(constant) = member else {
                return None;
            };
            let item = constant.items.iter().find(|item| item.name.value == read.value)?;

            matches!(item.value, Expression::CompositeString(_) | Expression::Binary(_)).then_some(item.value)
        });
        match value {
            Some(value) if self.type_of(body, value)? == Type::Text => self.expression(body, value).map(Some),
            _ => Ok(None),
        }
    }

    fn declared(&self, class: Item<'program>) -> Result<Declared, Unsupported> {
        let mut fields = Vec::new();
        let mut constants = Vec::new();
        let mut case_constants = Vec::new();
        let mut named_constants = Vec::new();
        let mut statics = Vec::new();
        let mut code_statics = Vec::new();
        let mut static_constructor = false;
        let mut unset = Vec::new();
        let mut methods = Vec::new();
        let mut cases = Vec::new();
        let backed_struct = class.kind == Kind::Struct && class.backing.is_some();
        let union = carries_data(class);
        if union {
            fields.push((b"#tag".to_vec(), Written::Value(Type::Int)));
        }
        let backed = if union { VALUE } else { b"value" };
        match class.backing {
            Some(_) if backed_struct => {}
            Some(Hint::Integer(_)) => fields.push((backed.to_vec(), Written::Value(Type::Int))),
            Some(Hint::String(_)) => fields.push((backed.to_vec(), Written::Value(Type::Text))),
            Some(hint) => return self.refuse(hint, "An enum backed by other than `int` or `string`"),
            None => {}
        }
        // Each case of an enum keeps the name it is declared by.
        if class.kind == Kind::Enum && !union {
            fields.push((b"name".to_vec(), Written::Value(Type::Text)));
        }
        let type_parameters = if self.key(class) == EXPRESSION { Vec::new() } else { names_of(class.type_parameters) };
        let mut constructor = DeclaredMethod {
            type_parameters: Vec::new(),
            bounds: Vec::new(),
            name: CONSTRUCTOR.to_vec(),
            parameters: Vec::new(),
            named: Vec::new(),
            returns: None,
            is_static: false,
            is_virtual: false,
            is_abstract: false,
            computed: false,
            is_async: false,
            yields: false,
            variadic: false,
            optional: Vec::new(),
            when_used: !union && self.key(class).starts_with(b"sharp\\"),
            receives: false,
            by_ref: false,
            test: None,
        };
        let mut constructs = false;
        let mut empty_constructor = false;
        let mut abstract_fields = Vec::new();
        let mut override_properties = Vec::new();
        // Each parameter of an event is a property of it.
        for parameter in class.event.into_iter().flat_map(|parameters| &parameters.parameters) {
            let written = self.parameter(parameter, &type_parameters)?;
            fields.push((variable_name(parameter.variable.name), written.clone()));
            constructor.parameters.push(written);
            constructor.named.push(parameter.variable.name.to_vec());
            constructs = true;
        }
        for member in class.members {
            if let ClassLikeMember::Property(property) = member
                && !is_static_property(property)
                && property.modifiers().iter().any(|modifier| matches!(modifier, Modifier::Override(_)))
            {
                for variable in property.variables() {
                    override_properties.push(variable_name(variable.name));
                }
            }
            match member {
                ClassLikeMember::Property(Property::Computed(property)) if is_lazy(property) => {
                    if redispatches(&property.modifiers) {
                        return self.refuse(member, "A `virtual` or `override` `lazy` property");
                    }
                    let Some(hint) = &property.hint else {
                        return self.refuse(member, "A property with no type");
                    };
                    let declared =
                        self.run_property(&property.modifiers, property.variable.name, hint, &type_parameters)?;
                    let kept = if declared.is_static { &mut statics } else { &mut fields };
                    kept.push((storage(&declared.name, true), self.written(hint, &type_parameters)?));
                    kept.push((lazy_flag(&declared.name), Written::Value(Type::Bool)));
                    methods.push(declared);
                }
                ClassLikeMember::Property(Property::Computed(property)) => {
                    methods.push(self.computed_property(property, &type_parameters)?);
                }
                ClassLikeMember::Property(Property::Hooked(property)) if is_extern(property) => {
                    let Some(hint) = &property.hint else {
                        return self.refuse(member, "A property with no type");
                    };
                    let variable = property.item.variable().name;
                    let name = variable_name(variable);
                    let mut read = self.run_property(&property.modifiers, variable, hint, &type_parameters)?;
                    read.name = [name.as_slice(), READS].concat();
                    read.computed = false;
                    methods.push(read);
                    if property.hook_list.hooks.iter().any(writes) {
                        methods.push(declared_accessor(setter(&name), self.written(hint, &type_parameters)?, false));
                    }
                }
                ClassLikeMember::Property(read @ Property::Hooked(property)) if self.accessors(property).is_some() => {
                    let Some(accessors) = self.accessors(property) else {
                        return self.refuse(member, "A property that runs code");
                    };
                    let is_static = is_static_property(read);
                    if accessors.set.is_some() && redispatches(&property.modifiers) {
                        return self.refuse(member, "A `virtual` or `override` property with a `set` body");
                    }
                    let Some(hint) = &property.hint else {
                        return self.refuse(member, "A property with no type");
                    };
                    let name = variable_name(property.item.variable().name);
                    let written = self.written(hint, &type_parameters)?;
                    if accessors.get.is_some() {
                        let variable = property.item.variable().name;
                        methods.push(self.run_property(&property.modifiers, variable, hint, &type_parameters)?);
                    }
                    if let Some((_, body)) = accessors.set
                        && (body.is_some() || accessors.get.is_some() || accessors.observed)
                    {
                        methods.push(declared_accessor(setter(&name), written.clone(), is_static));
                    }
                    if property.hook_list.hooks.iter().any(|hook| hook.name.value == b"willSet") {
                        methods.push(declared_accessor(will_setter(&name), written.clone(), is_static));
                    }
                    if accessors.observed && !is_static && !fields.iter().any(|(field, _)| field == BUILT) {
                        fields.push((BUILT.to_vec(), Written::Value(Type::Bool)));
                    }
                    if self.checked.names().has_storage(&property.hook_list) {
                        let held = (storage(&name, accessors.get.is_some()), written);
                        if !is_static {
                            fields.push(held);
                        } else {
                            let parameters: Vec<&[u8]> = type_parameters.iter().map(Vec::as_slice).collect();
                            if read.initial_value_runs_after_class(&parameters) {
                                code_statics.push(held.0.clone());
                            }
                            statics.push(held);
                        }
                    }
                }
                ClassLikeMember::Property(Property::Hooked(property)) if get_body(property).is_some() => {
                    let Some(hint) = &property.hint else {
                        return self.refuse(member, "A property with no type");
                    };
                    let declared =
                        self.run_property(&property.modifiers, property.item.variable().name, hint, &type_parameters)?;
                    if declared.is_static {
                        return self.refuse(member, "A static property with a body");
                    }
                    methods.push(declared);
                }
                ClassLikeMember::Property(property) => {
                    let (name, hint, _) = self.property(property)?;
                    let field = (name, self.written(hint, &type_parameters)?);
                    if property.modifiers().contains_late() {
                        unset.push(field.0.clone());
                    }
                    if property.modifiers().iter().any(|modifier| matches!(modifier, Modifier::Abstract(_))) {
                        abstract_fields.push(field.0.clone());
                    }
                    // Each set of type arguments has a class of its own, and so statics of its own.
                    if is_static_property(property) {
                        let parameters: Vec<&[u8]> = type_parameters.iter().map(Vec::as_slice).collect();
                        if property.initial_value_runs_after_class(&parameters) {
                            code_statics.push(field.0.clone());
                        }
                        statics.push(field);
                    } else {
                        // A number has no null to say it was never written, and a null could not say whether a `T?` was, so
                        // a flag follows a `late` one.
                        let flagged = property.modifiers().contains_late()
                            && matches!(
                                field.1,
                                Written::Value(Type::Int | Type::Float | Type::Bool) | Written::Nullable(_)
                            );
                        let flag = flagged.then(|| (written_flag(&field.0), Written::Value(Type::Bool)));
                        fields.push(field);
                        fields.extend(flag);
                    }
                }
                ClassLikeMember::Method(method) if method.name.value == class.name.value && is_static(method) => {
                    static_constructor = true;
                }
                ClassLikeMember::Method(method) if method.name.value == class.name.value => {
                    constructs = true;
                    empty_constructor =
                        matches!(&method.body, MethodBody::Concrete(block) if block.statements.is_empty());
                    constructor.optional = self.optional(method)?;
                    for parameter in &method.parameter_list.parameters {
                        let written = self.parameter(parameter, &type_parameters)?;
                        if !parameter.modifiers.is_empty() || parameter.hooks.is_some() {
                            fields.push((variable_name(parameter.variable.name), written.clone()));
                        }
                        constructor.variadic = parameter.ellipsis.is_some();
                        constructor.parameters.push(written);
                        constructor.named.push(parameter.variable.name.to_vec());
                    }
                }
                ClassLikeMember::Extension(extension) => {
                    for member in &extension.members {
                        match self.declared_extension(extension, member, &type_parameters) {
                            Ok(declared) => methods.push(declared),
                            Err(_) if self.key(class).starts_with(b"sharp\\") => {}
                            Err(unsupported) => return Err(unsupported),
                        }
                    }
                }
                ClassLikeMember::Method(method) => match self.declared_method(method, &type_parameters) {
                    Ok(mut declared) => {
                        let key = self.key(class);
                        // A library class declares more than any one program uses. A method only a call reaches, which
                        // no interface or base class dispatches, is compiled where it is called, as a static method
                        // always is, and so is a method of a library's effect that overrides one of its base.
                        // No code calls the request's `context`: the start of each request does.
                        declared.when_used = key.starts_with(b"sharp\\")
                            && key != web::FEATURE.as_bytes()
                            && (!declared.is_virtual && (class.inheritance.is_none() || declared.is_static)
                                || class.is_effect
                                    && method
                                        .modifiers
                                        .iter()
                                        .any(|modifier| matches!(modifier, Modifier::Override(_)))
                                || [
                                    b"sharp\\listmembers".as_slice(),
                                    b"sharp\\text\\stringmembers",
                                    b"sharp\\encoding\\json",
                                    b"sharp\\encoding\\toml",
                                    b"sharp\\encoding\\yaml",
                                    b"sharp\\int",
                                    b"sharp\\float",
                                    b"sharp\\classmembers",
                                ]
                                .contains(&key.as_slice()));
                        // An interface's slot takes each argument as written, so it has no `...`.
                        if declared.variadic && class.inheritance.is_some() {
                            return self.refuse(method, "A `...` method of a class that names an interface");
                        }
                        methods.push(declared);
                    }
                    // A library method that is not compiled yet is left out, and a call of it is refused.
                    Err(_) if self.key(class).starts_with(b"sharp\\") => {}
                    Err(unsupported) => return Err(unsupported),
                },
                // Each case of an enum with data is a class of its own.
                ClassLikeMember::EnumCase(_) if union => {}
                ClassLikeMember::EnumCase(case) => {
                    if !self.checked.file().is_standard_library {
                        named_constants.push(case.item.name().value.to_vec());
                    }
                    cases.push(self.case_declared(case)?);
                }
                // A law is proven when the program is checked, and a constant's value stands where it is read, so neither
                // runs code.
                ClassLikeMember::Law(_) => {}
                ClassLikeMember::Constant(constant) => {
                    for item in &constant.items {
                        if let Some(value) = platform_float(item.value) {
                            constants.push((item.name.value.to_vec(), value));
                        }
                        if let Expression::Access(Access::Property(access)) = item.value
                            && let (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(case)) =
                                (access.object, &access.property)
                            && matches!(self.checked.names().binding(&name.name), Some(Binding::Class))
                        {
                            let class = self.checked.names().get(&name.name).to_ascii_lowercase();
                            case_constants.push((item.name.value.to_vec(), class, case.value.to_vec()));
                        }
                        if !self.checked.file().is_standard_library {
                            named_constants.push(item.name.value.to_vec());
                        }
                        // A value that is no literal is worked out once, on the first use of the class's statics, and
                        // a read of the constant then reads the static that holds it.
                        let held = constant.hint.as_ref().map(|hint| self.written(hint, &type_parameters));
                        if let Some(Ok(written)) = held
                            && !matches!(item.value, Expression::Literal(_))
                            && !self.checked.file().is_standard_library
                            && !constants.iter().any(|(name, _)| name == item.name.value)
                            && !case_constants.iter().any(|(name, ..)| name == item.name.value)
                        {
                            statics.push((item.name.value.to_vec(), written));
                        }
                    }
                }
                ClassLikeMember::Operator(operator) => {
                    methods.push(self.declared_operator(operator, &type_parameters)?)
                }
                ClassLikeMember::Indexer(indexer) => {
                    methods.extend(self.declared_indexer(indexer, &type_parameters)?);
                }
                ClassLikeMember::NamedConstructor(constructor) => {
                    methods.push(self.declared_named_constructor(class, constructor, &type_parameters)?);
                }
                _ => return self.refuse(member, "A member that is not a field, a case, a method or an operator"),
            }
        }
        let mut computes_value = false;
        let mut wraps = None;
        if let Some(backing) = class.backing.filter(|_| backed_struct) {
            let written = self.written(backing, &type_parameters)?;
            wraps = match written {
                Written::Value(Type::Int) => Some(b"int".to_vec()),
                Written::Value(Type::Float) => Some(b"float".to_vec()),
                Written::Value(Type::Text) => Some(b"string".to_vec()),
                Written::Value(Type::Bool) => Some(b"bool".to_vec()),
                _ => None,
            };
            if holds_value(class) {
                fields.push((b"value".to_vec(), written.clone()));
                if !constructs {
                    constructor.parameters.push(written);
                }
            } else {
                computes_value = true;
            }
        }
        // Much of what a member's reflection reads is not compiled yet, so each member compiles only where it is read.
        let reflects =
            [b"sharp\\property".as_slice(), b"sharp\\field", b"sharp\\method", b"sharp\\parameter", b"sharp\\constant"];
        if reflects.contains(&self.key(class).as_slice()) {
            for method in &mut methods {
                method.when_used = true;
            }
        }
        methods.push(constructor);
        // PHP# writes a base class and interfaces in one list, after `:`.
        let mut implements = self.heritage(class.inheritance, &type_parameters)?;
        let iterates = self.iterates(class.inheritance, &type_parameters)?;
        let thrown = |base: &[u8]| {
            exception_of(base).or_else(|| base.eq_ignore_ascii_case(b"exception").then_some(mir::Exception::Base))
        };
        let exception = implements.iter().find_map(|(base, _)| thrown(base));
        implements.retain(|(base, _)| thrown(base).is_none());
        if exception.is_some() && !type_parameters.is_empty() {
            return self.refuse(class.name, "A generic exception class");
        }

        let bounds = self.bounds_of(class.type_parameters, &type_parameters);
        let reflected = self.reflected(class, &type_parameters)?;
        let members = self.declared_members(class, &type_parameters);
        let reflected_methods = self.declared_reflected_methods(class, &type_parameters);
        let reflected_constants = self.declared_constants(class.members);

        Ok(Declared {
            file: self.checked.file().name.to_vec(),
            key: self.key(class),
            // The name PHP# writes, with its namespace.
            name: self.checked.names().get(class.name).split(|byte| *byte == b'\\').collect::<Vec<_>>().join(&b'.'),
            type_parameters,
            bounds,
            covariant: Vec::new(),
            fields,
            statics,
            code_statics,
            static_constructor,
            unset,
            abstract_fields,
            override_properties,
            methods,
            defaults: Vec::new(),
            late: late_methods(class.members),
            late_clones: late_clones(class.members),
            implements,
            iterates,
            base: None,
            constructs,
            empty_constructor,
            impure_construction: mago_analyzer::effects::constructs_with_effect(
                self.codebase,
                self.codebase.class_key(word(self.checked.names().get(class.name))),
            ),
            reflected,
            members,
            reflected_methods,
            attributes: self.declared_attributes(class.name, class.attributes, class.members),
            reflected_constants,
            exception,
            is_interface: false,
            is_abstract: class.is_abstract,
            synchronized: class.is_synchronized,
            kind: if union { Kind::Union } else { class.kind },
            computes_value,
            value: None,
            cases,
            constants,
            case_constants,
            named_constants,
            initialized: self.initialized(class),
            backed: class.backing.is_some(),
            wraps,
            unions: self.unions(class),
            json: self.json_of(class),
            variant: self.variant_of(self.codebase.class_key(word(self.checked.names().get(class.name)))),
        })
    }

    /// The family the class `name` is a variant of, and the name it goes by in it, spec section 10.
    fn variant_of(&self, name: mago_word::Word) -> Option<(Vec<u8>, Vec<u8>)> {
        let variant = self.codebase.get_class_like(name)?;
        let family = self.codebase.family_of(variant)?;
        let tag = self.codebase.variant_name(variant)?;

        Some((family.name.as_bytes().to_ascii_lowercase(), tag.to_vec()))
    }

    /// Whether each type the hint names is a built-in one or a class.
    fn writes_any(&self, hint: &Hint<'_>, scope: &[Vec<u8>]) -> bool {
        match hint {
            Hint::Union(union) => self.writes_any(union.left, scope) && self.writes_any(union.right, scope),
            hint => writes_built_in(hint) || self.writes_classes(hint, scope),
        }
    }

    /// Whether the hint names a class, or a union of classes.
    fn writes_classes(&self, hint: &Hint<'_>, scope: &[Vec<u8>]) -> bool {
        match hint {
            Hint::Identifier(name) => {
                !scope.iter().any(|parameter| parameter == name.value()) && self.checked.names().resolve(name).is_some()
            }
            Hint::Union(union) => self.writes_classes(union.left, scope) && self.writes_classes(union.right, scope),
            Hint::Intersection(both) => self.writes_classes(both.left, scope) && self.writes_classes(both.right, scope),
            Hint::Parenthesized(inner) => self.writes_classes(inner.hint, scope),
            _ => false,
        }
    }

    /// Each field the main constructor or a property of the class gives a type that holds a union.
    fn unions(&self, class: Item<'program>) -> Vec<Union> {
        let mut typed = Vec::new();
        for member in class.members {
            match member {
                ClassLikeMember::Method(method) if method.name.value == class.name.value && !is_static(method) => {
                    for parameter in &method.parameter_list.parameters {
                        typed.extend(parameter.hint.as_ref().map(|hint| (parameter.variable.name, hint)));
                    }
                }
                ClassLikeMember::Property(property) if !is_static_property(property) => {
                    for variable in property.variables() {
                        typed.extend(property.hint().map(|hint| (variable.name, hint)));
                    }
                }
                _ => {}
            }
        }
        let scope = names_of(class.type_parameters);
        let holds_union = |hint: &Hint<'_>| {
            let union = |node: &Node<'_, '_>| matches!(node, Node::Hint(Hint::Union(_))).then_some(());

            !Node::Hint(hint).filter_map(union).is_empty()
        };

        typed
            .into_iter()
            .filter(|(_, hint)| holds_union(hint))
            .map(|(name, hint)| {
                let (mut inner, mut nullable) = (hint, false);
                loop {
                    match inner {
                        Hint::Nullable(held) => (inner, nullable) = (held.hint, true),
                        Hint::Parenthesized(held) => inner = held.hint,
                        _ => break,
                    }
                }
                let mut members = Vec::new();
                let mut pending = vec![inner];
                while let Some(hint) = pending.pop() {
                    match hint {
                        Hint::Union(union) => pending.extend([union.right, union.left]),
                        Hint::Parenthesized(held) => pending.push(held.hint),
                        hint => members.push(self.written(hint, &scope)),
                    }
                }
                let members = members.into_iter().collect::<Result<Vec<_>, _>>().unwrap_or_default();
                let members = if matches!(inner, Hint::Union(_)) { members } else { Vec::new() };

                Union { field: variable_name(name), members, nullable }
            })
            .collect()
    }

    /// The stored properties of the class that `parse` reads and that have an initial value.
    fn initialized(&self, class: Item<'program>) -> Vec<Vec<u8>> {
        let name = self.codebase.class_key(word(self.checked.names().get(class.name)));
        if !self.codebase.parses(name) {
            return Vec::new();
        }
        let fields = self.codebase.struct_parse_fields(name).into_iter();

        fields.filter(|field| field.has_default).map(|field| field.name.to_vec()).collect()
    }

    /// What `Json.encode` writes for an object of `class`: the fields its `parse` reads, spec section 10. None for a
    /// class it does not write yet: one with no generated `parse`, an enum with no backing, and a `Secret`,
    /// which is never written as it is held. An enum with data writes by the classes of its cases. A backed
    /// struct that computes its value is not written yet.
    fn json_of(&self, class: Item<'program>) -> Option<mir::Json<Vec<u8>>> {
        let name = self.codebase.class_key(word(self.checked.names().get(class.name)));
        // A `Hashed` writes the hash it holds, spec section 24.
        if self.key(class) == b"sharp\\security\\hashed" {
            let (key, held) = (b"hashed".to_vec(), b"hash".to_vec());
            let hash = mir::Member { key, held, omits_null: false, sealed: Vec::new() };

            return Some(mir::Json::Object { tag: None, fields: vec![hash] });
        }
        if self.key(class) == b"sharp\\security\\secret" {
            return Some(mir::Json::Secret(b"value".to_vec()));
        }
        if carries_data(class) {
            return None;
        }
        let value = || mir::Json::Value(b"value".to_vec());
        match class.kind {
            Kind::Enum => return class.backing.map(|_| value()),
            Kind::Struct if class.backing.is_some() => return Some(value()),
            _ => {}
        }
        self.json_object(name, false)
    }

    /// The JSON object `Json.encode` writes for an object of the class `name`: its family's key and its name when it is
    /// a variant, then each field its `parse` reads. None for one with neither, unless it is the class of an enum's `case`,
    /// whose fields are what it carries.
    fn json_object(&self, name: mago_word::Word, case: bool) -> Option<mir::Json<Vec<u8>>> {
        let family = self.codebase.family_of(self.codebase.get_class_like(name)?);
        if !self.codebase.parses(name) && family.is_none() && !case {
            return None;
        }
        let tag = match family {
            Some(family) => {
                let variant = self.codebase.get_class_like(name)?;

                Some((family.tag_key(self.codebase)?.to_vec(), self.codebase.variant_name(variant)?.to_vec()))
            }
            None => None,
        };
        let fields =
            if self.codebase.parses(name) || case { self.codebase.struct_parse_fields(name) } else { Vec::new() };
        let fields = fields
            .into_iter()
            .filter(|field| {
                let property = word([b"$".as_slice(), field.name].concat());

                self.codebase.get_declaring_property(field.declaring, property).is_some()
            })
            .map(|field| {
                let sealed =
                    if Types::holds_secret(field.r#type) { self.field_name(name, field.name) } else { Vec::new() };

                mir::Member { key: field.key.to_vec(), held: field.name.to_vec(), omits_null: field.omits_null, sealed }
            })
            .collect();

        Some(mir::Json::Object { tag, fields })
    }

    /// `App.SmtpAccount.password`, the name of the field `field` of the class `name` a `Secret` is encrypted for.
    fn field_name(&self, name: mago_word::Word, field: &[u8]) -> Vec<u8> {
        let class = self.codebase.get_class_like(name).map_or(name, |class| class.original_name);
        let dotted = class.as_bytes().iter().map(|&byte| if byte == b'\\' { b'.' } else { byte });

        dotted.chain(*b".").chain(field.iter().copied()).collect()
    }

    /// The class of each case of an enum with data: its tag, then the fields it carries. A case that carries none is
    /// one object.
    fn declared_cases(&self, class: Item<'program>) -> Result<Vec<Declared>, Unsupported> {
        let mut declared = Vec::new();
        let cases = class.members.iter().filter_map(|member| match member {
            ClassLikeMember::EnumCase(case) => Some(case),
            _ => None,
        });
        let type_parameters = names_of(class.type_parameters);
        let value_type = match class.backing {
            Some(Hint::Integer(_)) => Some(Type::Int),
            Some(Hint::String(_)) => Some(Type::Text),
            _ => None,
        };
        let holds_data = class.members.iter().any(
            |member| matches!(member, ClassLikeMember::EnumCase(case) if matches!(case.item, EnumCaseItem::Data(_))),
        );
        for (tag, case) in (0..).zip(cases) {
            let mut fields = vec![(b"#tag".to_vec(), Written::Value(Type::Int))];
            fields.extend(value_type.map(|kind| (VALUE.to_vec(), Written::Value(kind))));
            let mut methods = Vec::new();
            let mut cases = Vec::new();
            let mut value = None;
            let name = match &case.item {
                EnumCaseItem::Unit(item) => {
                    cases.push((item.name.value.to_vec(), Some(mir::CaseValue::Int(tag))));
                    item.name.value
                }
                EnumCaseItem::Data(item) => {
                    if let Some(backing) = &item.backing {
                        value = Some(self.case_value(case, backing.value)?);
                    }
                    let mut parameters = Vec::new();
                    for parameter in &item.parameter_list.parameters {
                        let written = self.parameter(parameter, &type_parameters)?;
                        fields.push((variable_name(parameter.variable.name), written.clone()));
                        parameters.push(written);
                    }
                    cases.push((item.name.value.to_vec(), Some(mir::CaseValue::Int(tag))));
                    methods.push(DeclaredMethod {
                        name: CONSTRUCTOR.to_vec(),
                        type_parameters: Vec::new(),
                        bounds: Vec::new(),
                        parameters,
                        named: Vec::new(),
                        returns: None,
                        is_static: false,
                        is_virtual: false,
                        is_abstract: false,
                        computed: false,
                        is_async: false,
                        yields: false,
                        variadic: false,
                        optional: Vec::new(),
                        when_used: false,
                        receives: false,
                        by_ref: false,
                        test: None,
                    });
                    item.name.value
                }
                EnumCaseItem::Backed(item) if class.machine => {
                    value = Some(self.case_value(case, item.value)?);
                    cases.push((item.name.value.to_vec(), Some(mir::CaseValue::Int(tag))));
                    item.name.value
                }
                EnumCaseItem::Backed(_) => return self.refuse(case, "A case with a value beside one with data"),
            };
            if class.machine {
                methods.extend(self.declared_moves(class, case, &type_parameters)?);
            }
            let full = [self.checked.names().get(class.name), b"\\", name].concat();
            declared.push(Declared {
                file: self.checked.file().name.to_vec(),
                key: full.to_ascii_lowercase(),
                name: full.split(|byte| *byte == b'\\').collect::<Vec<_>>().join(&b'.'),
                type_parameters: type_parameters.clone(),
                bounds: self.bounds_of(class.type_parameters, &type_parameters),
                covariant: Vec::new(),
                fields,
                statics: Vec::new(),
                code_statics: Vec::new(),
                static_constructor: false,
                unset: Vec::new(),
                abstract_fields: Vec::new(),
                override_properties: Vec::new(),
                methods,
                defaults: Vec::new(),
                late: Vec::new(),
                late_clones: Vec::new(),
                // A case is what its enum is, so it implements the enum's interfaces.
                implements: self.heritage(class.inheritance, &type_parameters)?,
                iterates: None,
                base: None,
                constructs: false,
                empty_constructor: false,
                impure_construction: false,
                reflected: None,
                members: Vec::new(),
                reflected_methods: Vec::new(),
                attributes: Vec::new(),
                reflected_constants: Vec::new(),
                computes_value: false,
                value: value.clone(),
                variant: {
                    let of: &[u8] = self.checked.names().get(class.name);
                    let name = [of, b"\\", case.item.name().value].concat();

                    self.variant_of(self.codebase.class_key(word(&name)))
                },
                json: {
                    let of: &[u8] = self.checked.names().get(class.name);
                    let name = [of, b"\\", case.item.name().value].concat();
                    let name = self.codebase.class_key(word(&name));
                    let family = self.codebase.get_class_like(name).and_then(|found| self.codebase.family_of(found));
                    // A backed machine with no tag and no case that holds data is stored as its case's value.
                    if value.is_some() && family.is_none() && !holds_data {
                        Some(mir::Json::Value(VALUE.to_vec()))
                    } else {
                        self.json_object(name, true)
                    }
                },
                exception: None,
                is_interface: false,
                is_abstract: false,
                synchronized: false,
                kind: Kind::Union,
                cases,
                constants: Vec::new(),
                case_constants: Vec::new(),
                named_constants: Vec::new(),
                initialized: Vec::new(),
                backed: false,
                wraps: None,
                unions: Vec::new(),
            });
        }

        Ok(declared)
    }

    /// The methods of a machine's case: those in its block, and those of the machine's body it has none of.
    fn declared_moves(
        &self,
        class: Item<'program>,
        case: &'program EnumCase<'program>,
        type_parameters: &[Vec<u8>],
    ) -> Result<Vec<DeclaredMethod>, Unsupported> {
        let mut methods: Vec<DeclaredMethod> = Vec::new();
        for (member, _) in moves_of(class, case) {
            let declared = match member {
                ClassLikeMember::Method(method) => self.declared_method(method, type_parameters)?,
                ClassLikeMember::Property(Property::Computed(property)) => {
                    self.computed_property(property, type_parameters)?
                }
                _ => return self.refuse(member, "A member of a machine's case that is no method"),
            };
            if methods.iter().all(|method| method.name != declared.name) {
                methods.push(declared);
            }
        }

        Ok(methods)
    }

    /// The `int` or `string` the literal writes for the case.
    fn case_value(&self, case: &EnumCase<'_>, value: &Expression<'_>) -> Result<mir::CaseValue, Unsupported> {
        let (negated, value) = match value {
            Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Negation(_)) => {
                (true, unary.operand)
            }
            value => (false, value),
        };
        if let Expression::Literal(Literal::String(text)) = value
            && let Some(text) = text.value
        {
            return Ok(mir::CaseValue::Text(text.to_vec()));
        }
        let value = match value {
            Expression::Literal(Literal::Integer(integer)) => integer.value.and_then(|value| i64::try_from(value).ok()),
            _ => None,
        };
        match value {
            Some(value) => Ok(mir::CaseValue::Int(if negated { -value } else { value })),
            None => self.refuse(case, "A case whose value is no `int` or `string` literal"),
        }
    }

    fn case_declared(&self, case: &EnumCase<'_>) -> Result<(Vec<u8>, Option<mir::CaseValue>), Unsupported> {
        if !matches!(case.body, EnumCaseBody::Terminator(_)) || !case.modifiers.is_empty() {
            return self.refuse(case, "A case of a machine");
        }
        match &case.item {
            EnumCaseItem::Unit(item) => Ok((item.name.value.to_vec(), None)),
            EnumCaseItem::Backed(item) => Ok((item.name.value.to_vec(), Some(self.case_value(case, item.value)?))),
            EnumCaseItem::Data(_) => self.refuse(case, "A case that carries data"),
        }
    }

    /// The name, type and first value of a property that is one slot of its object: a field, or an auto-property.
    fn property<'member>(
        &self,
        property: &'member Property<'program>,
    ) -> Result<(Vec<u8>, &'member Hint<'program>, Option<&'program Expression<'program>>), Unsupported> {
        let (hint, item, initial) = match property {
            Property::Plain(plain) => {
                let mut items = plain.items.iter();
                let (Some(item), None) = (items.next(), items.next()) else {
                    return self.refuse(property, "A declaration of several fields");
                };

                (&plain.hint, item, None)
            }
            Property::Hooked(hooked)
                if hooked.behaviors.is_none()
                    && hooked.hook_list.hooks.iter().all(|hook| matches!(hook.body, PropertyHookBody::Abstract(_))) =>
            {
                let initial = hooked.initial_value.as_ref().map(|initial| initial.value);

                (&hooked.hint, &hooked.item, initial)
            }
            Property::Hooked(hooked) if self.accessors(hooked).is_some() => {
                let initial = hooked.initial_value.as_ref().map(|initial| initial.value);

                (&hooked.hint, &hooked.item, initial)
            }
            Property::Hooked(hooked) if hooked.behaviors.is_some() => {
                return self.refuse(property, "A property with a behavior");
            }
            _ => return self.refuse(property, "A property that runs code"),
        };
        let Some(hint) = hint else {
            return self.refuse(property, "A field with no type");
        };
        let (variable, value) = match item {
            PropertyItem::Abstract(item) => (&item.variable, initial),
            PropertyItem::Concrete(item) => (&item.variable, Some(item.value)),
        };

        let gets = match property {
            Property::Hooked(hooked) => self.accessors(hooked).is_some_and(|accessors| accessors.get.is_some()),
            _ => false,
        };

        Ok((storage(&variable_name(variable.name), gets), hint, value))
    }

    /// Whether an object holds a value for the property.
    fn has_slot(&self, property: &'program Property<'program>) -> bool {
        match property {
            Property::Hooked(hooked) if is_extern(hooked) => false,
            Property::Hooked(hooked) => {
                self.accessors(hooked).is_none() || self.checked.names().has_storage(&hooked.hook_list)
            }
            _ => true,
        }
    }

    /// The accessors of a property that uses `field` or has a `set` body.
    fn accessors(&self, property: &'program HookedProperty<'program>) -> Option<Accessors<'program>> {
        let hooks = &property.hook_list.hooks;
        let named = |hook: &PropertyHook<'_>| hook.is_observer() || writes(hook) || hook.name.value == b"get";
        if property.behaviors.is_some() || !hooks.iter().all(named) {
            return None;
        }
        let get = hooks.iter().find(|hook| hook.name.value == b"get").and_then(hook_body);
        let set = hooks.iter().find(|hook| writes(hook)).map(|hook| (hook, hook_body(hook)));
        let observed = hooks.iter().any(PropertyHook::is_observer);
        let runs = observed || set.is_some_and(|(_, body)| body.is_some());

        (runs || self.checked.names().uses_field(&property.hook_list)).then_some(Accessors { get, set, observed })
    }

    fn parameter(&self, parameter: &FunctionLikeParameter<'_>, scope: &[Vec<u8>]) -> Result<Written, Unsupported> {
        if parameter.behaviors.is_some() {
            return self.refuse(parameter, "A parameter with a behavior");
        }
        match &parameter.hint {
            Some(hint) if parameter.ellipsis.is_some() => Ok(Written::List(Box::new(self.written(hint, scope)?))),
            Some(hint) => self.written(hint, scope),
            None => self.refuse(parameter, "A parameter with no type"),
        }
    }

    /// The value of each parameter of `method` that has one.
    fn optional(&self, method: &Method<'_>) -> Result<Vec<Fallback>, Unsupported> {
        self.optional_of(&method.parameter_list)
    }

    /// The default value of each parameter of the list that has one.
    fn optional_of(&self, list: &FunctionLikeParameterList<'_>) -> Result<Vec<Fallback>, Unsupported> {
        let mut optional = Vec::new();
        for parameter in &list.parameters {
            let Some(default) = &parameter.default_value else {
                if !optional.is_empty() && parameter.ellipsis.is_none() {
                    return self.refuse(parameter, "A parameter with no default value after one with one");
                }
                continue;
            };
            match self.written_value(default.value) {
                Ok(value) => optional.push(value),
                Err(refused) => return self.refuse(parameter, refused),
            }
        }

        Ok(optional)
    }

    /// The value `value` writes, or what of it is not compiled.
    fn written_value(&self, value: &Expression<'_>) -> Result<Fallback, &'static str> {
        const OTHER: &str = "A default value other than a written one";

        Ok(match value {
            Expression::Literal(Literal::Null(_)) => Fallback::Null,
            Expression::Literal(Literal::True(_)) => Fallback::Bool(true),
            Expression::Literal(Literal::False(_)) => Fallback::Bool(false),
            Expression::Literal(Literal::Integer(integer)) => match integer.value.map(i64::try_from) {
                Some(Ok(value)) => Fallback::Int(value),
                _ => return Err("A default value past `int`'s range"),
            },
            Expression::Literal(Literal::Float(float)) => Fallback::Float(float.value.into_inner()),
            Expression::Literal(Literal::String(text)) => {
                Fallback::Text(text.value.ok_or("This default value")?.to_vec())
            }
            Expression::Array(array) if array.elements.is_empty() => Fallback::EmptyList,
            // Arithmetic on `int`s runs each time a call leaves the parameter out, so it throws there as it overflows.
            Expression::Binary(binary) => {
                let operator = match binary.operator {
                    BinaryOperator::Addition(_) => mir::Binary::Add,
                    BinaryOperator::Subtraction(_) => mir::Binary::Subtract,
                    BinaryOperator::Multiplication(_) => mir::Binary::Multiply,
                    _ => return Err(OTHER),
                };
                let [left, right] = [binary.lhs, binary.rhs].map(|side| self.written_value(side).map(Box::new));

                Fallback::Arithmetic(operator, left?, right?)
            }
            Expression::Access(Access::Property(access)) => match (access.object, &access.property) {
                (Expression::Call(Call::Method(call)), ClassLikeMemberSelector::Identifier(field))
                    if self.is_current_position(call) =>
                {
                    let field = match field.value {
                        b"file" => CallerField::File,
                        b"line" => CallerField::Line,
                        b"column" => CallerField::Column,
                        b"function" => CallerField::Function,
                        _ => return Err(OTHER),
                    };
                    let declared = self.caller(field, call.span().start.offset).ok_or(OTHER)?;

                    Fallback::Caller(field, Box::new(declared))
                }
                (Expression::Self_(_), ClassLikeMemberSelector::Identifier(constant)) => {
                    Fallback::SelfConstant(constant.value.to_vec())
                }
                (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(limit))
                    if matches!(limit.value, b"MAX" | b"MIN")
                        && self.checked.names().get(&name.name).eq_ignore_ascii_case(b"sharp\\int") =>
                {
                    Fallback::Int(if limit.value == b"MAX" { i64::MAX } else { i64::MIN })
                }
                (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(case))
                    if matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) =>
                {
                    let class = self.checked.names().get(&name.name).to_ascii_lowercase();
                    Fallback::Case(class, case.value.to_vec())
                }
                _ => return Err(OTHER),
            },
            Expression::Instantiation(made) => {
                let name = match made.class {
                    Expression::ConstantAccess(name) => &name.name,
                    Expression::Identifier(name) => name,
                    _ => return Err(OTHER),
                };
                let mut arguments = Vec::new();
                for argument in made.argument_list.iter().flat_map(|list| list.arguments.iter()) {
                    let Argument::Positional(argument) = argument else {
                        return Err("A named argument");
                    };
                    arguments.push(self.written_value(argument.value)?);
                }

                Fallback::Made(self.checked.names().get(name).to_ascii_lowercase(), arguments)
            }
            // A static method with nothing to give it runs each time a call leaves the parameter out.
            Expression::Call(Call::Method(call)) => match (call.object, &call.method) {
                (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(method))
                    if call.argument_list.arguments.is_empty()
                        && matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) =>
                {
                    let class = self.checked.names().get(&name.name).to_ascii_lowercase();
                    Fallback::Static(class, method.value.to_vec())
                }
                _ => return Err(OTHER),
            },
            _ => return Err(OTHER),
        })
    }

    fn is_current_position(&self, call: &MethodCall<'_>) -> bool {
        let (Expression::ConstantAccess(class), ClassLikeMemberSelector::Identifier(method)) =
            (call.object, &call.method)
        else {
            return false;
        };

        method.value == b"current"
            && call.argument_list.arguments.is_empty()
            && self.checked.names().get(&class.name).eq_ignore_ascii_case(b"sharp\\position")
    }

    /// The `field` of the position `offset` is at, or none outside a method or a property, which name the function.
    fn caller(&self, field: CallerField, offset: u32) -> Option<Fallback> {
        let file = self.checked.file();

        Some(match field {
            CallerField::File => Fallback::Text(file.name.to_vec()),
            CallerField::Line => Fallback::Int(i64::from(file.line_number(offset) + 1)),
            CallerField::Column => Fallback::Int(i64::from(file.column_number(offset) + 1)),
            CallerField::Function => Fallback::Text(self.function_at(offset)?),
        })
    }

    /// The full dotted name of the method or property that holds `offset`.
    fn function_at(&self, offset: u32) -> Option<Vec<u8>> {
        let holds = |span: Span| span.start.offset <= offset && offset < span.end.offset;
        let classes = Node::Program(self.checked.program()).filter_map(|node| match node {
            Node::Class(class) => Some((class.span(), &class.name, &class.members)),
            Node::Struct(r#struct) => Some((r#struct.span(), &r#struct.name, &r#struct.members)),
            Node::Enum(r#enum) => Some((r#enum.span(), &r#enum.name, &r#enum.members)),
            Node::Interface(interface) => Some((interface.span(), &interface.name, &interface.members)),
            _ => None,
        });
        let (_, class, members) = classes.into_iter().find(|(span, ..)| holds(*span))?;
        let name = match members.iter().find(|member| holds(member.span()))? {
            ClassLikeMember::Method(method) => method.name.value,
            ClassLikeMember::Property(Property::Computed(property)) => property.variable.name,
            ClassLikeMember::Property(Property::Hooked(property)) => property.item.variable().name,
            _ => return None,
        };
        let mut function = self.checked.names().get(class).to_vec();
        for byte in &mut function {
            if *byte == b'\\' {
                *byte = b'.';
            }
        }
        function.push(b'.');
        function.extend_from_slice(&variable_name(name));

        Some(function)
    }

    /// The value the call `expression` gives a parameter of the type that it leaves out, or none for a default that
    /// is not compiled.
    fn omitted(
        &self,
        tables: &Tables,
        expression: &Expression<'_>,
        fallback: &Fallback,
        kind: Type,
    ) -> Option<mir::Expression> {
        match fallback {
            Fallback::Caller(field, _) => {
                self.caller(*field, expression.span().start.offset)?.value(kind, &tables.classes)
            }
            fallback => self.filled_default(tables, fallback, kind),
        }
    }

    /// The type `hint` writes, where `scope` names the type parameters in reach.
    fn written(&self, hint: &Hint<'_>, scope: &[Vec<u8>]) -> Result<Written, Unsupported> {
        Ok(match hint {
            Hint::Integer(_) => Written::Value(Type::Int),
            Hint::Float(_) => Written::Value(Type::Float),
            Hint::Bool(_) => Written::Value(Type::Bool),
            Hint::String(_) => Written::Value(Type::Text),
            // PHP#'s `Any`.
            Hint::Mixed(_) => Written::Value(Type::Mixed),
            // What may not be written through a value changes nothing about how it is held.
            Hint::Readonly(readonly) => self.written(readonly.hint, scope)?,
            Hint::Nullable(nullable) => Written::Nullable(Box::new(self.written(nullable.hint, scope)?)),
            Hint::Parenthesized(inner) => self.written(inner.hint, scope)?,
            // `T|Async<T>` is held as its `Async`: a lambda that lands there gives one that is ready to run.
            Hint::Union(union) if self.given_or_async(union.left, union.right, scope).is_some() => {
                Written::Async(self.given_or_async(union.left, union.right, scope).map(Box::new))
            }
            // A union with an intersection in it keeps each of its types, which the plain PHP boundary tests.
            Hint::Union(_) if self.writes_classes(hint, scope) && Self::has_intersection(hint) => {
                let mut parts = Vec::new();
                self.united(hint, scope, &mut parts)?;

                Written::Either(parts)
            }
            // A union of classes holds an object of one of them.
            Hint::Union(union) if self.writes_classes(union.left, scope) && self.writes_classes(union.right, scope) => {
                Written::Value(Type::Object)
            }
            // An intersection of classes is the one object that is each of them.
            Hint::Intersection(_) if self.writes_classes(hint, scope) => {
                let mut parts = Vec::new();
                self.intersected(hint, scope, &mut parts)?;

                Written::Both(parts)
            }
            // A union with a built-in type holds a value of any type, which its tests tell apart.
            Hint::Union(union) if self.writes_any(union.left, scope) && self.writes_any(union.right, scope) => {
                Written::Value(Type::Mixed)
            }
            Hint::Tuple(tuple) => {
                let elements = tuple.elements.iter().map(|element| self.written(&element.hint, scope));

                Written::Tuple(elements.collect::<Result<_, _>>()?)
            }
            Hint::Function(function) => {
                let returns = match function.return_type {
                    Hint::Void(_) => None,
                    returns => Some(Box::new(self.written(returns, scope)?)),
                };
                let parameters = function
                    .parameters
                    .iter()
                    .map(|parameter| self.written(parameter, scope))
                    .collect::<Result<_, _>>()?;
                let effects = function
                    .uses
                    .iter()
                    .flat_map(|uses| uses.names.iter())
                    .filter(|effect| effect.value != b"none")
                    .map(|effect| self.checked.names().get(effect).to_vec())
                    .collect();

                Written::Function(returns, parameters, effects)
            }
            Hint::Identifier(name) if scope.iter().any(|parameter| parameter == name.value()) => {
                Written::Parameter(name.value().to_vec())
            }
            // Reflection gives `Self` the class it reads, so it names `Self` in the scope.
            Hint::Self_(_) if scope.iter().any(|parameter| parameter == SELF) => Written::Parameter(SELF.to_vec()),
            // The class that declares what `Self` is written in.
            Hint::Self_(keyword) => match self.enclosing(keyword.span.start.offset) {
                Some(class) => Written::Class(class, Vec::new()),
                None => return self.refuse(hint, "`Self` outside a class"),
            },
            // A class value is held as its class's name, whatever class it names.
            Hint::Generic(generic) if generic.name.value == b"Class" => Written::Value(Type::Text),
            // A `Pointer` is held as its address.
            Hint::Generic(generic) if generic.name.value == b"Pointer" => Written::Value(Type::Int),
            Hint::Identifier(name) if self.checked.names().get(name).eq_ignore_ascii_case(number::NUMBER) => {
                Written::Value(Type::Text)
            }
            Hint::Identifier(name) if self.checked.names().get(name).eq_ignore_ascii_case(number::MODE) => {
                Written::Value(Type::Int)
            }
            // A C number or string type of `Sharp.Interop` is held as the `int`, `float` or `string` it holds.
            Hint::Identifier(name) if c_backing(self.checked.names().get(name)).is_some() => {
                Written::Value(match c_backing(self.checked.names().get(name)) {
                    Some(CBacking::Float) => Type::Float,
                    Some(CBacking::String) => Type::Text,
                    _ => Type::Int,
                })
            }
            // A name the resolver gives no class, as a built-in type's.
            Hint::Identifier(name) if self.checked.names().resolve(name).is_some() => {
                Written::Class(self.checked.names().get(name).to_ascii_lowercase(), Vec::new())
            }
            Hint::Generic(generic) if generic.is_iterable() => match generic.type_arguments.arguments.iter().next() {
                Some(element) => Written::Iterable(Box::new(self.written(element, scope)?)),
                None => return self.refuse(hint, "An `Iterable` with no element type"),
            },
            Hint::Generic(generic) if generic.name.value == b"Async" && generic.type_arguments.arguments.len() == 1 => {
                match generic.type_arguments.arguments.iter().next() {
                    Some(Hint::Void(_)) => Written::Async(None),
                    Some(gives) => Written::Async(Some(Box::new(self.written(gives, scope)?))),
                    None => return self.refuse(hint, "An `Async` with no type"),
                }
            }
            Hint::Generic(generic) if generic.name.value == b"List" && generic.type_arguments.arguments.len() == 1 => {
                let element = generic.type_arguments.arguments.iter().next();
                match element {
                    Some(element) => Written::List(Box::new(self.written(element, scope)?)),
                    None => return self.refuse(hint, "A `List` with no element type"),
                }
            }
            Hint::Generic(generic) if generic.name.value == b"Map" && generic.type_arguments.arguments.len() == 2 => {
                let mut arguments = generic.type_arguments.arguments.iter();
                match (arguments.next(), arguments.next()) {
                    (Some(key), Some(value)) => {
                        Written::Map(Box::new(self.written(key, scope)?), Box::new(self.written(value, scope)?))
                    }
                    _ => return self.refuse(hint, "A `Map` with no key and value types"),
                }
            }
            Hint::Generic(generic) if generic.name.value == b"Set" && generic.type_arguments.arguments.len() == 1 => {
                match generic.type_arguments.arguments.iter().next() {
                    Some(element) => Written::Set(Box::new(self.written(element, scope)?)),
                    None => return self.refuse(hint, "A `Set` with no element type"),
                }
            }
            Hint::Generic(generic)
                if !generic.is_iterable()
                    && generic.case.is_none()
                    && self.checked.names().resolve(&generic.name).is_some() =>
            {
                let arguments = generic
                    .type_arguments
                    .arguments
                    .iter()
                    .map(|argument| self.written(argument, scope))
                    .collect::<Result<Vec<_>, _>>()?;

                let class = self.checked.names().get(&generic.name).to_ascii_lowercase();
                if class == WEAK_MAP {
                    return Ok(Written::Value(Type::Object));
                }
                let arguments = if class == EXPRESSION { Vec::new() } else { arguments };

                Written::Class(class, arguments)
            }
            Hint::Object(_) => Written::Value(Type::Object),
            _ => return self.refuse(hint, "A type other than `int`, `float`, `bool`, `string` and a class"),
        })
    }

    /// Whether the union `hint` has an intersection in it.
    fn has_intersection(hint: &Hint<'_>) -> bool {
        match hint {
            Hint::Intersection(_) => true,
            Hint::Union(union) => Self::has_intersection(union.left) || Self::has_intersection(union.right),
            Hint::Parenthesized(inner) => Self::has_intersection(inner.hint),
            _ => false,
        }
    }

    /// The type each side of the union `hint` writes.
    fn united(&self, hint: &Hint<'_>, scope: &[Vec<u8>], parts: &mut Vec<Written>) -> Result<(), Unsupported> {
        match hint {
            Hint::Union(union) => {
                self.united(union.left, scope, parts)?;
                self.united(union.right, scope, parts)
            }
            Hint::Parenthesized(inner) if matches!(inner.hint, Hint::Union(_)) => self.united(inner.hint, scope, parts),
            part => {
                parts.push(self.written(part, scope)?);
                Ok(())
            }
        }
    }

    /// The type each class or interface of the intersection `hint` writes.
    fn intersected(&self, hint: &Hint<'_>, scope: &[Vec<u8>], parts: &mut Vec<Written>) -> Result<(), Unsupported> {
        match hint {
            Hint::Intersection(both) => {
                self.intersected(both.left, scope, parts)?;
                self.intersected(both.right, scope, parts)
            }
            Hint::Parenthesized(inner) => self.intersected(inner.hint, scope, parts),
            part => {
                parts.push(self.written(part, scope)?);
                Ok(())
            }
        }
    }

    /// The `T` that the two sides of a union write, one as itself and the other as `Async<T>`.
    fn given_or_async(&self, left: &Hint<'_>, right: &Hint<'_>, scope: &[Vec<u8>]) -> Option<Written> {
        let pairs = [(left, right), (right, left)];

        pairs.into_iter().find_map(|(given, waited)| {
            let Hint::Generic(generic) = waited else {
                return None;
            };
            if generic.name.value != b"Async" || generic.type_arguments.arguments.len() != 1 {
                return None;
            }
            let held = self.written(generic.type_arguments.arguments.iter().next()?, scope).ok()?;

            (self.written(given, scope).ok()? == held).then_some(held)
        })
    }

    fn value_type(&self, body: &Body<'_>, hint: &Hint<'_>) -> Result<Type, Unsupported> {
        let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
        let Some(found) = self.written(hint, &scope)?.with(body.arguments) else {
            return self.refuse(hint, "A `List` of a `T?`, or a type parameter with no type");
        };
        let held = match &found {
            Concrete::Nullable(held) => held.as_ref(),
            found => found,
        };
        if let Concrete::Object(instance) = held
            && !body.tables.interfaces.contains_key(&instance.class)
            && !body.tables.templates.contains_key(&instance.class)
            && !self.is_plain(body, &instance.class)
        {
            return self.refuse(hint, "A type that is no class of the program");
        }

        Ok(found.kind())
    }

    /// A class's constructor, which gives its fields their first values and then runs the body it declares.
    fn constructor(
        &self,
        tables: &Tables,
        class: Item<'program>,
        instance: &Instance,
        signature: &Signature,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let declared = class.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value == class.name.value && !is_static(method) => {
                Some(method)
            }
            _ => None,
        });
        let parameters = class.event.or(declared.map(|method| &method.parameter_list)).map(|list| &list.parameters);
        let mut body = Self::start(tables, instance, signature);
        let mut kinds = signature.parameters.iter();
        let mut promoted = Vec::new();
        let mut declared_locals = Vec::new();
        for parameter in parameters.into_iter().flatten() {
            let Some(kind) = kinds.next() else {
                return self.refuse(parameter, "This parameter");
            };
            let name = variable_name(parameter.variable.name);
            let local = body.declare(&name, *kind);
            declared_locals.push((name.clone(), parameter.variable.span.start.offset, local));
            if class.event.is_some() || !parameter.modifiers.is_empty() || parameter.hooks.is_some() {
                promoted.push((parameter, name, local));
            }
        }
        // A class that declares no constructor takes its base's parameters and passes them on.
        let extends = tables.templates.get(&instance.class).is_some_and(|template| template.base.is_some())
            || tables.plain_base(&instance.class).is_some();
        let passed: Vec<mir::Local> = if declared.is_none() && extends {
            signature.parameters.iter().map(|kind| body.temporary(*kind)).collect()
        } else {
            Vec::new()
        };
        // A backed struct with no fields holds what its constructor takes, which it gets when it declares none.
        let value = if class.kind == Kind::Struct && class.backing.is_some() && holds_value(class) {
            match declared_locals.first() {
                Some((_, _, local)) => Some(*local),
                None => signature.parameters.first().map(|kind| body.temporary(*kind)),
            }
        } else {
            None
        };
        let parameter_count = body.locals.len();
        let mut statements = self.shared_parameters(&mut body, &declared_locals);
        if let Some(local) = value {
            let (object, id, index, _) = self.field_of_this(&body, b"value", class.name)?;
            statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                Box::new(object),
                id,
                index,
                Box::new(mir::Expression::Local(local)),
            )));
        }
        for member in class.members {
            if let ClassLikeMember::Property(property) = member
                && !runs_on_read(property)
                && !is_static_property(property)
                && self.has_slot(property)
            {
                let (name, _, value) = self.property(property)?;
                if let Some(value) = value {
                    let (object, id, index, kind) = self.field_of_this(&body, &name, property)?;
                    let value = self.expression_as(&mut body, value, Some(kind))?;
                    statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                        Box::new(object),
                        id,
                        index,
                        Box::new(value),
                    )));
                }
            }
        }
        for (parameter, name, local) in promoted {
            let (object, id, index, _) = self.field_of_this(&body, &name, parameter)?;
            statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                Box::new(object),
                id,
                index,
                Box::new(mir::Expression::Local(local)),
            )));
        }
        if let Some(method) = declared {
            let parameters = method.parameter_list.parameters.iter();
            let checks = self.condition_checks(
                tables,
                &mut body,
                instance,
                CONSTRUCTOR,
                class.name.span,
                method.condition,
                parameters,
            )?;
            statements.extend(checks);
        }
        let thrown = tables.templates.get(&instance.class).is_some_and(|template| template.exception.is_some());
        let initializer = declared.and_then(|method| method.initializer.as_ref());
        match initializer {
            Some(initializer) if thrown => {
                let (object, _) = body.this.as_ref().map_or_else(
                    || self.refuse(class.name, "This constructor"),
                    |(local, instance)| Ok((mir::Expression::Local(*local), instance)),
                )?;
                let Some(kind) = tables.templates.get(&instance.class).and_then(|template| template.exception) else {
                    return self.refuse(class.name, "This constructor");
                };
                let (message, cause) = self.raised(&mut body, kind, &initializer.argument_list, class.name)?;
                statements.push(mir::Statement::Message(object.clone(), message));
                if let Some(cause) = cause {
                    let caused = mir::Expression::Caused(Box::new(object), Box::new(cause));
                    statements.push(mir::Statement::Evaluate(caused));
                }
            }
            Some(initializer) => {
                statements.push(self.base_constructor(
                    &mut body,
                    Some(initializer),
                    &[],
                    &initializer.argument_list,
                )?);
            }
            None if thrown => return self.refuse(class.name, "An exception class with no `super(…)`"),
            None if extends => statements.push(self.base_constructor(&mut body, None, &passed, class.name)?),
            None => {}
        }
        if let Some(method) = declared {
            let MethodBody::Concrete(block) = &method.body else {
                return self.refuse(method, "A constructor with no body");
            };
            statements.append(&mut self.statements(&mut body, block.statements.as_slice())?);
        }
        let name = [class.name.value, b"::", CONSTRUCTOR].concat();

        Ok((
            signature.id,
            mir::Function {
                name,
                parameters: parameter_count,
                locals: body.locals,
                returns: None,
                asynchronous: false,
                yields: None,
                body: statements,
            },
        ))
    }

    /// The function that sets a class's statics up on their first use and gives their object, and the function of its
    /// static constructor.
    fn statics(
        &self,
        tables: &Tables,
        class: Item<'program>,
        instance: &Instance,
        info: &ClassInfo,
        statics: &Statics,
    ) -> Result<Vec<(mir::FunctionId, mir::Function)>, Unsupported> {
        let mut body = Body {
            awaits: false,
            tables,
            this: None,
            arguments: &info.arguments,
            locals: Vec::new(),
            scopes: vec![HashMap::default()],
            loops: Vec::new(),
            cells: HashMap::default(),
            captured: Vec::new(),
            returns: Some(Type::Object),
            yields: None,
            any_items: false,
            copies: Vec::new(),
            field: None,
        };
        let object = || Box::new(mir::Expression::Statics(statics.class));
        let read = |index| mir::Expression::Field(object(), statics.class, index);
        let write = |index, value| {
            mir::Statement::Evaluate(mir::Expression::SetField(object(), statics.class, index, Box::new(value)))
        };
        let mut initial = vec![write(STARTED, mir::Expression::Bool(true))];
        let mut constructor = None;
        // Each constant first value is there before any that runs as code.
        let mut code = Vec::new();
        let parameters: Vec<&[u8]> = info.arguments.iter().map(|(name, _)| name.as_slice()).collect();
        // Whether a first value that is not compiled fails, which the class keeps for each later use.
        let mut fails = false;
        for member in class.members {
            match member {
                ClassLikeMember::Property(property) if is_static_property(property) && !runs_on_read(property) => {
                    let (name, _, value) = self.property(property)?;
                    let (Some(value), Some((index, kind))) = (value, statics.fields.get(&name).copied()) else {
                        return self.refuse(property, "A static field with no initial value");
                    };
                    let written = match self.expression_as(&mut body, value, Some(kind)) {
                        Ok(value) => write(index, value),
                        // A library class declares more than any one program uses, so a first value that is not
                        // compiled yet fails where the statics are first used.
                        Err(unsupported) if self.checked.file().is_standard_library => {
                            fails = true;

                            throw_uncompiled(unsupported.construct, self.checked.names().get(class.name))
                        }
                        Err(unsupported) => return Err(unsupported),
                    };
                    if property.initial_value_runs_after_class(&parameters) {
                        code.push(written);
                    } else {
                        initial.push(written);
                    }
                }
                ClassLikeMember::Constant(constant) => {
                    for item in &constant.items {
                        let Some((index, kind)) = statics.fields.get(item.name.value).copied() else {
                            continue;
                        };
                        let value = self.expression_as(&mut body, item.value, Some(kind))?;
                        initial.push(write(index, value));
                    }
                }
                ClassLikeMember::Method(method) if method.name.value == class.name.value && is_static(method) => {
                    constructor = Some(method);
                }
                _ => {}
            }
        }
        initial.append(&mut code);
        let name = |part: &[u8]| [class.name.value, b"::", part].concat();
        let mut functions = Vec::new();
        if let Some(id) = statics.constructor {
            initial.push(mir::Statement::Evaluate(mir::Expression::Call(id, Vec::new())));
            fails = true;
        }
        if fails {
            let thrown = body.temporary(Type::Object);
            let caught = || Box::new(mir::Expression::Local(thrown));
            let start = [
                b"The static constructor of ".as_slice(),
                &self.checked.names().get(class.name).split(|byte| *byte == b'\\').collect::<Vec<_>>().join(&b'.'),
                b" threw ",
            ]
            .concat();
            let failure = mir::Expression::Join(vec![
                mir::Expression::Text(start),
                mir::Expression::ExceptionClass(caught()),
                mir::Expression::Text(b": ".to_vec()),
                mir::Expression::ExceptionMessage(caught()),
            ]);
            let kept = mir::Catch {
                plain: Vec::new(),
                types: Vec::new(),
                local: Some(thrown),
                body: vec![write(FAILURE, failure), mir::Statement::Throw(mir::Expression::Local(thrown))],
            };
            initial = vec![mir::Statement::Try { body: initial, catches: vec![kept], finally: Vec::new() }];
        }
        if let (Some(method), Some(id)) = (constructor, statics.constructor) {
            let mut ran = Body {
                awaits: false,
                tables,
                this: None,
                arguments: &info.arguments,
                locals: Vec::new(),
                scopes: vec![HashMap::default()],
                loops: Vec::new(),
                cells: HashMap::default(),
                captured: Vec::new(),
                returns: None,
                yields: None,
                any_items: false,
                copies: Vec::new(),
                field: None,
            };
            let MethodBody::Concrete(block) = &method.body else {
                return self.refuse(method, "A static constructor with no body");
            };
            let statements = self.statements(&mut ran, block.statements.as_slice())?;
            functions.push((
                id,
                mir::Function {
                    name: name(b"static"),
                    parameters: 0,
                    locals: ran.locals,
                    returns: None,
                    asynchronous: false,
                    yields: None,
                    body: statements,
                },
            ));
        }
        let failed = mir::Statement::If {
            condition: mir::Expression::IsNull(Box::new(read(FAILURE))),
            then: Vec::new(),
            otherwise: vec![mir::Statement::Throw(mir::Expression::Exception(
                mir::Exception::InvalidOperation,
                Box::new(read(FAILURE)),
            ))],
        };
        // The first chain of calls that uses the statics runs their first values, while each other one waits.
        let runtime = |name, kind| mir::Expression::Runtime(name, kind, vec![*object()]);
        let named = mir::Expression::Text(instance.class.clone());
        let state = body.temporary(Type::Int);
        let is = |number| {
            let held = Box::new(mir::Expression::Local(state));
            let number = Box::new(mir::Expression::Int(number));

            mir::Expression::Binary(mir::Binary::Equal, Type::Int, held, number)
        };
        let ready = mir::Statement::Evaluate(runtime("sharp_statics_ready", Type::Bool));
        let run = vec![mir::Statement::Try { body: initial, catches: Vec::new(), finally: vec![ready] }];
        let waited = mir::Statement::If { condition: is(2), then: vec![Self::deadlock()], otherwise: vec![failed] };
        let entered = mir::Expression::Runtime("sharp_statics_enter", Type::Int, vec![*object(), named]);
        let entered = mir::Statement::Set(state, entered);
        let used = mir::Statement::If { condition: is(1), then: run, otherwise: vec![waited] };
        let mut body_statements = vec![entered];
        // A use of a class's statics is a use of those of each class above it first.
        let above = inheritance::lineage(&tables.templates, &instance.class).into_iter().skip(1).find_map(|above| {
            let above = Instance { class: above.key.clone(), arguments: Vec::new() };

            tables.classes.get(&above)?.statics.as_ref()
        });
        if let Some(above) = above {
            body_statements.push(mir::Statement::Evaluate(mir::Expression::Call(above.function, Vec::new())));
        }
        body_statements.push(used);
        body_statements.push(mir::Statement::Return(Some(mir::Expression::Statics(statics.class))));
        functions.push((
            statics.function,
            mir::Function {
                name: name(b"statics"),
                parameters: 0,
                locals: body.locals,
                returns: Some(Type::Object),
                asynchronous: false,
                yields: None,
                body: body_statements,
            },
        ));

        Ok(functions)
    }

    /// The function that gives a constant's value to plain PHP, which reads it by the name `const$` and the constant's.
    fn constant_read(
        &self,
        tables: &Tables,
        (owner, members): (
            &'program LocalIdentifier<'program>,
            &'program Sequence<'program, ClassLikeMember<'program>>,
        ),
        info: Option<&ClassInfo>,
        name: &[u8],
        id: mir::FunctionId,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let value = members.iter().find_map(|member| {
            let ClassLikeMember::Constant(constant) = member else {
                return None;
            };

            constant.items.iter().find(|item| item.name.value == name).map(|item| item.value)
        });
        let case = info.and_then(|info| info.cases.get(name).map(|index| mir::Expression::Case(info.id, *index)));
        if value.is_none() && case.is_none() {
            return self.refuse(owner, "A constant with no value");
        }
        let mut body = Body {
            awaits: false,
            tables,
            this: None,
            arguments: info.map_or(&[][..], |info| info.arguments.as_slice()),
            locals: Vec::new(),
            scopes: vec![HashMap::default()],
            loops: Vec::new(),
            cells: HashMap::default(),
            captured: Vec::new(),
            returns: None,
            yields: None,
            any_items: false,
            copies: Vec::new(),
            field: None,
        };
        let read = match (value, case) {
            (Some(value), _) => self.type_of(&body, value).and_then(|kind| {
                let held = self.expression(&mut body, value)?;

                self.boxed_as(&body, value, kind, held)
            }),
            (None, case) => Ok(mir::Expression::Boxed(Type::Object, Box::new(case.unwrap_or(mir::Expression::Int(0))))),
        };
        // A value plain PHP cannot hold, such as a function, is refused where plain PHP reads it, and not before.
        let given = match read {
            Ok(given) => mir::Statement::Return(Some(given)),
            Err(_) => {
                let class = String::from_utf8_lossy(owner.value);
                let name = String::from_utf8_lossy(name);
                let message = format!("{class}::{name} is a value plain PHP cannot read.");

                mir::Statement::Throw(mir::Expression::Exception(
                    mir::Exception::Error,
                    Box::new(mir::Expression::Text(message.into_bytes())),
                ))
            }
        };

        Ok((
            id,
            mir::Function {
                name: [owner.value, b"::const$", name].concat(),
                parameters: 0,
                locals: body.locals,
                returns: Some(Type::Mixed),
                asynchronous: false,
                yields: None,
                body: vec![given],
            },
        ))
    }

    /// What plain PHP walks an object of an `Iterable` class by: the array its `elements` gives, which holds the two
    /// halves of each `[key, value]` element as an entry.
    fn iterator_read(
        &self,
        tables: &Tables,
        class: Item<'program>,
        instance: &Instance,
        info: &ClassInfo,
        id: mir::FunctionId,
    ) -> (mir::FunctionId, mir::Function) {
        let mut body = Body {
            awaits: false,
            tables,
            this: None,
            arguments: &info.arguments,
            locals: vec![Type::Object],
            scopes: vec![HashMap::default()],
            loops: Vec::new(),
            cells: HashMap::default(),
            captured: Vec::new(),
            returns: None,
            yields: None,
            any_items: false,
            copies: Vec::new(),
            field: None,
        };
        let walked = Self::elements_of(tables, instance).zip(self.accessor(tables, instance, ELEMENTS)).and_then(
            |(kind, (elements, ..))| {
                let held = body.temporary(Type::Async);
                let out = body.temporary(Type::Array);
                let element = mir::Expression::Current(held, kind);
                let place = mir::Place::Local(out);
                let turn = match tuple_of(kind).as_deref() {
                    Some(&[key, value]) => {
                        let pair = body.temporary(kind);
                        let first = boxed_as_any(key, self.element(&body, pair, &[key, value], 0))?;
                        let second = boxed_as_any(value, self.element(&body, pair, &[key, value], 1))?;

                        vec![mir::Statement::Set(pair, element), mir::Statement::ArraySet(place, first, second)]
                    }
                    _ => vec![mir::Statement::ArrayPush(place, boxed_as_any(kind, element)?)],
                };
                let source = elements.call(vec![mir::Expression::Local(mir::Local(0))]);
                let mut written = vec![mir::Statement::Set(out, mir::Expression::ArrayOf(Vec::new()))];
                written.append(&mut read_all(held, source, turn));
                let result = mir::Expression::Boxed(Type::Array, Box::new(mir::Expression::Local(out)));
                written.push(mir::Statement::Return(Some(result)));

                Some(written)
            },
        );
        let written = walked.unwrap_or_else(|| {
            let message = format!("{} is no Iterable plain PHP can walk.", String::from_utf8_lossy(class.name.value));

            vec![mir::Statement::Throw(mir::Expression::Exception(
                mir::Exception::Error,
                Box::new(mir::Expression::Text(message.into_bytes())),
            ))]
        });

        (
            id,
            mir::Function {
                name: [class.name.value, b"::getIterator"].concat(),
                parameters: 1,
                locals: body.locals,
                returns: Some(Type::Mixed),
                asynchronous: false,
                yields: None,
                body: written,
            },
        )
    }

    /// The object, class, index and type of the static `access` names, when it names one.
    fn static_field(
        &self,
        body: &Body<'_>,
        access: &PropertyAccess<'_>,
    ) -> Option<(mir::Expression, mir::ClassId, usize, Type)> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return None;
        };
        let named = self.named_class(body, access.object)?;
        // A set of type arguments the program has no class for yet is noted, and the program is lowered again with it.
        if !named.arguments.is_empty() && !body.tables.classes.contains_key(&named) {
            let info = self.info(body.tables, &named)?;
            let template = body.tables.templates.get(&named.class)?;
            let index = template.statics.iter().position(|(held, _)| held == name.value)?;
            let kind = template.statics[index].1.with(&info.arguments)?.kind();

            return Some((mir::Expression::Call(mir::FunctionId(0), Vec::new()), info.id, index, kind));
        }
        let lineage = inheritance::lineage(&body.tables.templates, &named.class);
        let mut held = lineage.into_iter().filter_map(|class| {
            let arguments = if class.key == named.class { named.arguments.clone() } else { Vec::new() };
            let instance = Instance { class: class.key.clone(), arguments };

            body.tables.classes.get(&instance)?.statics.as_ref()
        });
        // The statics of the lowest class that has some are set up, with those above it, whichever class declares it.
        let lowest = held.next()?;
        let (statics, (index, kind)) = std::iter::once(lowest)
            .chain(held)
            .find_map(|statics| Some((statics, statics.fields.get(name.value).copied()?)))?;
        let declaring = mir::Expression::Call(statics.function, Vec::new());
        let object = if lowest.function == statics.function {
            declaring
        } else {
            let lowest = mir::Expression::Call(lowest.function, Vec::new());

            mir::Expression::Then(Box::new(lowest), Box::new(declaring))
        };

        Some((object, statics.class, index, kind))
    }

    /// The body of one of the class's functions, holding its object when it has one.
    fn start<'tables>(tables: &'tables Tables, instance: &Instance, signature: &'tables Signature) -> Body<'tables> {
        let mut body = Body {
            awaits: false,
            tables,
            this: None,
            arguments: &signature.arguments,
            locals: Vec::new(),
            scopes: vec![HashMap::default()],
            loops: Vec::new(),
            cells: HashMap::default(),
            captured: Vec::new(),
            // A body with `yield` gives its values as it goes, and returns none.
            returns: if signature.yields.is_some() { None } else { signature.gives.unwrap_or(signature.returns) },
            yields: signature.yields,
            any_items: signature.any_items,
            copies: Vec::new(),
            field: None,
        };
        if !signature.is_static {
            body.this = Some((body.temporary(Type::Object), instance.clone()));
        }

        body
    }

    /// A library class declares more than any one program uses, and a method of its that is not compiled yet
    /// throws where the program calls it.
    fn refused(
        &self,
        tables: &Tables,
        name: Vec<u8>,
        instance: &Instance,
        signature: &Signature,
        unsupported: Unsupported,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        if !self.checked.file().is_standard_library {
            return Err(unsupported);
        }
        let mut body = Self::start(tables, instance, signature);
        for kind in &signature.parameters {
            body.temporary(*kind);
        }
        let function = mir::Function {
            parameters: body.locals.len(),
            returns: body.returns,
            asynchronous: signature.gives.is_some(),
            yields: signature.yields,
            body: vec![throw_uncompiled(unsupported.construct, &name)],
            locals: body.locals,
            name,
        };

        Ok((signature.id, function))
    }

    fn method(
        &self,
        tables: &Tables,
        owner: &[u8],
        instance: &Instance,
        signature: &Signature,
        method: Runs<'_>,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let mut body = Self::start(tables, instance, signature);
        let written = method.parameters.into_iter().flat_map(|list| list.parameters.iter());
        let written = method.receiver.into_iter().chain(written);
        let mut declared = Vec::new();
        for (place, (parameter, kind)) in written.zip(&signature.parameters).enumerate() {
            let name = variable_name(parameter.variable.name);
            let local = body.declare(&name, *kind);
            match signature.by_ref.filter(|_| place == 0) {
                Some(held) => {
                    let cell = tables.add_class(b"cell", vec![held], None);
                    body.cells.insert(local, (cell, held));
                }
                None => declared.push((name, parameter.variable.span.start.offset, local)),
            }
        }
        if let (Some(offset), Some(kind)) = (method.assigned, signature.parameters.last()) {
            let local = body.declare(b"value", *kind);
            declared.push((b"value".to_vec(), offset, local));
        }
        body.field =
            method.field.map(|gets| (storage(method.name, gets), signature.is_static.then(|| instance.clone())));
        let parameters = body.locals.len();
        let mut shared = self.shared_parameters(&mut body, &declared);
        if matches!(method.body, Code::Body(_) | Code::Named(_)) {
            let parameters = method.parameters.into_iter().flat_map(|list| list.parameters.iter());
            let checks = self.condition_checks(
                tables,
                &mut body,
                instance,
                method.name,
                method.name_span,
                method.condition,
                parameters,
            )?;
            shared.extend(checks);
        }
        let (returns, asynchronous, yields) = (body.returns, signature.gives.is_some(), signature.yields);
        // The initial values of a property, which the standard library reads by plain PHP's reflection.
        let initial = self.checked.file().is_standard_library
            && owner == b"ClassMembers"
            && matches!(method.name, b"hasDefaultValue" | b"defaultValue");
        // What `TimeZone` asks PHP's `DateTimeZone`, which timelib answers.
        let zone = match method.name {
            b"listed" => Some(("sharp_zone_names", Type::List(mir::Element::Counted))),
            b"offsetSeconds" => Some(("sharp_zone_offset", Type::Int)),
            b"changes" => Some(("sharp_zone_changes", Type::Bool)),
            b"hasRules" => Some(("sharp_zone_has_rules", Type::Bool)),
            b"isInDatabase" => Some(("sharp_zone_is_in_database", Type::Bool)),
            _ => None,
        };
        let zone = zone.filter(|_| owner == b"TimeZone");
        // What `Query` asks PHP's `parse_str`.
        let query = returns.filter(|_| owner == b"Query" && method.name == b"values");
        // The number a text writes, which `Int` and `Float` find by a pattern and then digit by digit, and the characters
        // of a text.
        let number = match (owner, method.name) {
            (b"Int", b"read") => Some(("sharp_int_read", Type::MaybeInt)),
            (b"Int", b"digits") => Some(("sharp_int_digits", Type::Text)),
            (b"Float", b"read") => Some(("sharp_float_read", Type::Float)),
            (b"Float", b"isNumber") => Some(("sharp_float_is_written", Type::Bool)),
            (b"Decimal", b"isWritten") => Some(("sharp_number_is_written", Type::Bool)),
            (b"BigInteger", b"isWritten") => Some(("sharp_int_is_written", Type::Bool)),
            (b"Int", b"format") => Some(("sharp_int_format", Type::Text)),
            (b"Int", b"toHex") => Some(("sharp_int_hex", Type::Text)),
            (b"Date", b"padded") => Some(("sharp_int_padded", Type::Text)),
            (b"Digits", b"at") => Some(("sharp_text_digits_at", Type::MaybeInt)),
            (b"Digits", b"from") => Some(("sharp_text_digits_from", Type::Int)),
            (b"Digits", b"isMarked") => Some(("sharp_text_is_marked", Type::Bool)),
            (b"StringMembers", b"codePoints") => Some(("sharp_code_points", Type::List(mir::Element::Word))),
            (b"StringMembers", b"characters") => Some(("sharp_characters", Type::List(mir::Element::Counted))),
            _ => None,
        };
        // The kinds of characters the text may be of, as the runtime numbers them.
        let kinds = match method.name {
            b"isUppercase" => Some(0b1),
            b"isLowercase" => Some(0b10),
            b"isLetter" => Some(0b11),
            b"isDigit" => Some(0b100),
            b"isLetterOrDigit" => Some(0b111),
            b"isWhitespace" => Some(0b1000),
            _ => None,
        };
        let kinds = kinds.filter(|_| owner == b"StringMembers" && self.checked.file().is_standard_library);
        let native = zone.or(query.map(|returns| ("sharp_parse_query", returns))).or(number);
        let native = native.filter(|_| self.checked.file().is_standard_library);
        let mut statements = match method.body {
            _ if let Some((symbol, gives)) = native => {
                let values = (0..parameters).map(|at| mir::Expression::Local(mir::Local(at))).collect();
                let given = mir::Expression::Runtime(symbol, gives, values);
                // A `float?` comes from the runtime as a `float`, and null as the one that is not equal to itself.
                if gives == Type::Float && returns == Some(Type::MaybeFloat) {
                    let read = body.temporary(Type::Float);
                    let local = || Box::new(mir::Expression::Local(read));
                    let there = mir::Expression::Binary(mir::Binary::Equal, Type::Float, local(), local());
                    let some = Box::new(mir::Expression::Some(local()));
                    let none = Box::new(mir::Expression::Null(Type::MaybeFloat));

                    vec![
                        mir::Statement::Set(read, given),
                        mir::Statement::Return(Some(mir::Expression::Conditional(Box::new(there), some, none))),
                    ]
                } else {
                    vec![mir::Statement::Return(Some(given))]
                }
            }
            _ if initial => {
                let values = (0..parameters).map(|at| mir::Expression::Local(mir::Local(at))).collect();
                let read = self.initial_read(body.tables, values, method.name == b"defaultValue");

                vec![mir::Statement::Return(Some(read))]
            }
            Code::Body(code) => match code {
                MethodBody::Concrete(block) => self.statements(&mut body, block.statements.as_slice())?,
                MethodBody::Expression(arrow) if returns.is_some() => {
                    self.any_items.set(body.any_items);
                    vec![self.returned(&mut body, arrow.expression, returns)?]
                }
                MethodBody::Expression(arrow) => vec![self.effect(&mut body, arrow.expression)?],
                // The one native body of the standard library that compiles.
                MethodBody::Abstract(_)
                    if self.checked.file().is_standard_library
                        && owner == b"SystemEnvironment"
                        && method.name == b"commandLine" =>
                {
                    let called =
                        mir::Expression::Runtime("sharp_command_line", Type::List(mir::Element::Counted), Vec::new());

                    vec![mir::Statement::Return(Some(called))]
                }
                MethodBody::Abstract(_) if let Some(statements) = self.foreign(&body, method.name_span, code)? => {
                    statements
                }
                MethodBody::Abstract(_) => match (self.imported(method.name_span), method.parameters) {
                    (Some(function), Some(parameters)) => {
                        vec![mir::Statement::Return(Some(self.import(&body, &function, parameters, code)?))]
                    }
                    _ => return self.refuse(code, "A method with no body"),
                },
            },
            Code::Named(named) => self.named_constructor_body(&mut body, instance, named)?,
            Code::Block(block) => self.statements(&mut body, block.statements.as_slice())?,
            Code::Value(value) => {
                self.any_items.set(body.any_items);
                vec![self.returned(&mut body, value, returns)?]
            }
            Code::Effect(value) => vec![self.effect(&mut body, value)?],
            Code::Lazy(value) if signature.is_static => {
                self.static_lazy(&mut body, instance, owner, method.name, &method.name_span, value)?
            }
            Code::Lazy(value) => {
                let kept = self.field_of_this(&body, &storage(method.name, true), &method.name_span)?;
                let (_, _, flag, _) = self.field_of_this(&body, &lazy_flag(method.name), &method.name_span)?;
                let (object, class, index, kind) = kept;
                let value = self.expression_as(&mut body, value, Some(kind))?;
                let named = [owner, b".", method.name].concat();

                Self::lazy(&mut body, object, class, (index, flag), &named, value)
            }
            Code::Extern(key) => self.extern_body(&mut body, instance, signature, &method, key)?,
            Code::Store => {
                let (object, class, index, _) = self.own_field(&body, &method.name_span)?;
                let Some((value, _)) = body.read(b"value") else {
                    return self.refuse(&method.name_span, "This `set`");
                };

                vec![mir::Statement::Evaluate(mir::Expression::SetField(
                    Box::new(object),
                    class,
                    index,
                    Box::new(value),
                ))]
            }
        };
        // A number that is written as bcmath writes it is its own text. The method's own body reads any other.
        if matches!(owner, b"Decimal" | b"BigInteger")
            && method.name == b"numberOf"
            && self.checked.file().is_standard_library
        {
            let found = body.temporary(Type::Text);
            let local = || mir::Expression::Local(found);
            let text = mir::Expression::Local(mir::Local(0));
            let is_none = Box::new(mir::Expression::IsNull(Box::new(local())));
            let ahead = [
                mir::Statement::Set(found, mir::Expression::Runtime("sharp_number_of", Type::Text, vec![text])),
                mir::Statement::If {
                    condition: mir::Expression::Unary(mir::Unary::Not, is_none),
                    then: vec![mir::Statement::Return(Some(local()))],
                    otherwise: Vec::new(),
                },
            ];
            statements.splice(..0, ahead);
        }
        if matches!(owner, b"Decimal" | b"BigInteger")
            && method.name == b"isWritten"
            && self.checked.file().is_standard_library
        {
            let text = mir::Expression::Local(mir::Local(0));
            let ahead = mir::Statement::If {
                condition: mir::Expression::Runtime(
                    "sharp_number_is",
                    Type::Bool,
                    vec![text, mir::Expression::Bool(owner == b"BigInteger")],
                ),
                then: vec![mir::Statement::Return(Some(mir::Expression::Bool(true)))],
                otherwise: Vec::new(),
            };
            statements.insert(0, ahead);
        }
        if owner == b"Url" && method.name == b"places" && self.checked.file().is_standard_library {
            let places =
                mir::Expression::Runtime("sharp_url_places", Type::Int, vec![mir::Expression::Local(mir::Local(0))]);
            statements = vec![mir::Statement::Return(Some(places))];
        }
        if let Some(kinds) = kinds {
            let found = body.temporary(Type::Int);
            let number = |value| Box::new(mir::Expression::Int(value));
            let compare = |operator, value| {
                let found = Box::new(mir::Expression::Local(found));

                mir::Expression::Binary(operator, Type::Int, found, number(value))
            };
            let text = mir::Expression::Local(mir::Local(0));
            let asked =
                mir::Expression::Runtime("sharp_text_kinds", Type::Int, vec![text, mir::Expression::Int(kinds)]);
            let known = mir::Statement::Return(Some(compare(mir::Binary::Equal, 1)));
            let is_known = compare(mir::Binary::GreaterOrEqual, 0);
            let told = format!("`{}` reads UTF-8 text, and the text is not.", String::from_utf8_lossy(method.name));
            let told = Box::new(mir::Expression::Text(told.into_bytes()));
            let refused = mir::Expression::Exception(mir::Exception::Argument, told);
            statements = vec![
                mir::Statement::Set(found, asked),
                mir::Statement::If { condition: is_known, then: vec![known], otherwise: Vec::new() },
                mir::Statement::Throw(self.at(&method.name_span, refused)),
            ];
        }
        let name = [owner, b"::", method.name, method.suffix].concat();
        if method.watched {
            let watcher = self.accessor(tables, instance, &will_setter(method.name));
            let (Some((watcher, ..)), Some((value, _))) = (watcher, body.read(b"value")) else {
                return self.refuse(&method.name_span, "This `willSet`");
            };
            if signature.is_static {
                shared.push(mir::Statement::Evaluate(watcher.call(vec![value])));
            } else {
                let (object, class, index, _) = self.field_of_this(&body, BUILT, &method.name_span)?;
                let condition = mir::Expression::Field(Box::new(object.clone()), class, index);
                let then = vec![mir::Statement::Evaluate(watcher.call(vec![object, value]))];
                shared.push(mir::Statement::If { condition, then, otherwise: Vec::new() });
            }
        }
        if self.checked.file().is_standard_library && owner == b"Json" && method.name == b"parse" {
            shared.extend(self.typed_first(&mut body, signature));
        }
        shared.extend(statements);
        if let Some(observer) = method.observer {
            let then = match observer {
                PropertyHookConcreteBody::Expression(observer) => vec![self.effect(&mut body, observer.expression)?],
                PropertyHookConcreteBody::Block(block) => self.statements(&mut body, block.statements.as_slice())?,
            };
            if signature.is_static {
                shared.extend(then);
            } else {
                let (object, class, index, _) = self.field_of_this(&body, BUILT, &method.name_span)?;
                let condition = mir::Expression::Field(Box::new(object), class, index);
                shared.push(mir::Statement::If { condition, then, otherwise: Vec::new() });
            }
        }

        let synchronized = !signature.is_static
            && method.name != CONSTRUCTOR
            && yields.is_none()
            && tables.templates.get(&instance.class).is_some_and(|template| template.synchronized);
        if synchronized {
            shared = self.monitored(&mut body, owner, asynchronous, shared);
        }
        let locals = body.locals;

        Ok((signature.id, mir::Function { name, parameters, locals, returns, asynchronous, yields, body: shared }))
    }

    /// What a named constructor runs: it makes the object with the main constructor, runs its body on it, and gives it.
    fn named_constructor_body(
        &self,
        body: &mut Body<'_>,
        instance: &Instance,
        named: &NamedConstructor<'_>,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let tables = body.tables;
        let (Some(info), Some(constructor), Some(initializer)) = (
            self.info(tables, instance),
            self.method_of(tables, instance, CONSTRUCTOR, Vec::new()),
            named.initializer.as_ref(),
        ) else {
            return self.refuse(named, "This named constructor");
        };
        let MethodBody::Concrete(block) = &named.body else {
            return self.refuse(named, "A named constructor with no body");
        };
        if initializer.is_super() || constructor.variadic.is_some() {
            return self.refuse(named, "A named constructor that does not call the main constructor with `this(…)`");
        }
        if !Node::Block(block).filter_map(|node| matches!(node, Node::Return(_)).then_some(())).is_empty() {
            return self.refuse(named, "A `return` in a named constructor");
        }
        let mut values = Vec::new();
        for (argument, kind) in initializer.argument_list.arguments.iter().zip(&constructor.parameters) {
            let Argument::Positional(argument) = argument else {
                return self.refuse(named, "A named argument");
            };
            values.push(self.expression_as(body, argument.value, Some(*kind))?);
        }
        let required = constructor.parameters.len().saturating_sub(constructor.optional.len());
        for index in values.len()..constructor.parameters.len() {
            let fallback = index.checked_sub(required).and_then(|at| constructor.optional.get(at));
            let Some(value) =
                fallback.and_then(|fallback| self.filled_default(tables, fallback, constructor.parameters[index]))
            else {
                return self.refuse(named, "A call that leaves arguments out");
            };
            values.push(value);
        }
        let this = body.temporary(Type::Object);
        body.this = Some((this, instance.clone()));
        let made = mir::Expression::New(info.id, constructor.id, values);
        let mut statements = vec![mir::Statement::Evaluate(mir::Expression::Assign(this, Box::new(made)))];
        statements.append(&mut self.statements(body, block.statements.as_slice())?);
        if let Some((index, _)) = info.fields.get(BUILT) {
            statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                Box::new(mir::Expression::Local(this)),
                info.id,
                *index,
                Box::new(mir::Expression::Bool(true)),
            )));
        }
        statements.push(mir::Statement::Return(Some(mir::Expression::Local(this))));

        Ok(statements)
    }

    /// A `new` of a named constructor, which calls the static method it is.
    fn new_named(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        instantiation: &Instantiation<'_>,
        made: Option<Instance>,
        name: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        if instantiation.initializer.is_some() {
            return self.refuse(expression, "A named constructor with an object initializer");
        }
        // A named constructor is not inherited, so the class declares it itself.
        let found = made
            .filter(|instance| {
                body.tables
                    .templates
                    .get(&instance.class)
                    .is_some_and(|template| template.methods.iter().any(|method| method.name == name))
            })
            .and_then(|instance| self.method_of(body.tables, &instance, name, Vec::new()));
        let Some(constructor) = found.filter(|constructor| constructor.is_static) else {
            return self.refuse(expression, "A `new` of a named constructor of other than a class of the program");
        };
        let values = match &instantiation.argument_list {
            Some(arguments) => self.arguments(
                body,
                expression,
                arguments,
                &constructor.parameters,
                constructor.variadic,
                &constructor.optional,
            )?,
            None if constructor.parameters.is_empty() => Vec::new(),
            None => return self.refuse(expression, "A call that leaves arguments out"),
        };

        Ok(mir::Expression::Call(constructor.id, values))
    }

    /// Spec section 34: `statements`, run while the chain of calls that runs them holds `this`. An `async` method pauses
    /// while another chain holds it, and lets the calls beside it go on.
    fn monitored(
        &self,
        body: &mut Body<'_>,
        owner: &[u8],
        asynchronous: bool,
        statements: Vec<mir::Statement>,
    ) -> Vec<mir::Statement> {
        let Some(this) = body.this.as_ref().map(|(local, _)| *local) else {
            return statements;
        };
        let object = || mir::Expression::Local(this);
        let entry = body.temporary(Type::Int);
        let is = |number| {
            let entry = Box::new(mir::Expression::Local(entry));

            mir::Expression::Binary(mir::Binary::Equal, Type::Int, entry, Box::new(mir::Expression::Int(number)))
        };
        let asks = |native| {
            let named = mir::Expression::Text(owner.to_vec());

            mir::Statement::Set(entry, mir::Expression::Runtime(native, Type::Int, vec![object(), named]))
        };
        let refused = mir::Statement::If { condition: is(2), then: vec![Self::deadlock()], otherwise: Vec::new() };
        let leave =
            mir::Statement::Evaluate(mir::Expression::Runtime("sharp_synchronized_leave", Type::Bool, vec![object()]));
        if asynchronous {
            let pause = mir::Statement::If {
                condition: is(1),
                then: vec![mir::Statement::Evaluate(mir::Expression::Pause)],
                otherwise: vec![mir::Statement::Break(0)],
            };
            let mut held = vec![
                mir::Statement::Loop {
                    condition: mir::Expression::Bool(true),
                    body: vec![asks("sharp_synchronized_try"), pause],
                    step: Vec::new(),
                    test_first: true,
                },
                refused,
            ];
            held.extend(statements);

            return vec![mir::Statement::Try { body: held, catches: Vec::new(), finally: vec![leave] }];
        }
        // A call that entered beside a paused one of its request holds nothing to leave.
        let entered = mir::Statement::If { condition: is(0), then: vec![leave], otherwise: Vec::new() };

        vec![
            asks("sharp_synchronized_lock"),
            refused,
            mir::Statement::Try { body: statements, catches: Vec::new(), finally: vec![entered] },
        ]
    }

    /// The throw of the `DeadlockError` of the wait the runtime just refused.
    fn deadlock() -> mir::Statement {
        let message = mir::Expression::Runtime("sharp_deadlock", Type::Text, Vec::new());

        mir::Statement::Throw(mir::Expression::Exception(mir::Exception::Deadlock, Box::new(message)))
    }

    /// The body of a `static lazy`, which is that of a `lazy` property of the class's statics.
    fn static_lazy(
        &self,
        body: &mut Body<'_>,
        instance: &Instance,
        owner: &[u8],
        name: &[u8],
        span: &Span,
        value: &Expression<'_>,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let statics = body.tables.classes.get(instance).and_then(|class| class.statics.as_ref());
        let found = statics.and_then(|statics| {
            let kept = *statics.fields.get(&storage(name, true))?;
            let flag = *statics.fields.get(&lazy_flag(name))?;

            Some((statics.class, statics.function, kept, flag))
        });
        let Some((class, function, (index, kind), (flag, _))) = found else {
            return self.refuse(span, "This `static lazy`");
        };
        let object = body.temporary(Type::Object);
        let named = [owner, b".", name].concat();
        let value = self.expression_as(body, value, Some(kind))?;
        let mut statements = vec![mir::Statement::Set(object, mir::Expression::Call(function, Vec::new()))];
        statements.extend(Self::lazy(body, mir::Expression::Local(object), class, (index, flag), &named, value));

        Ok(statements)
    }

    /// The body of a `lazy` property of the object: the first read computes the value, under the claim of its chain of
    /// calls, so others wait, and a throw leaves it for the next read.
    fn lazy(
        body: &mut Body<'_>,
        object: mir::Expression,
        class: mir::ClassId,
        (index, flag): (usize, usize),
        named: &[u8],
        value: mir::Expression,
    ) -> Vec<mir::Statement> {
        let held = || object.clone();
        let computed = || mir::Expression::Field(Box::new(held()), class, flag);
        let slot = || mir::Expression::Int(i64::try_from(index).unwrap_or(0));
        let fence = |native| mir::Statement::Evaluate(mir::Expression::Runtime(native, Type::Bool, Vec::new()));
        let write = |index, value| {
            mir::Statement::Evaluate(mir::Expression::SetField(Box::new(held()), class, index, Box::new(value)))
        };
        let fills = vec![write(index, value), fence("sharp_publish"), write(flag, mir::Expression::Bool(true))];
        let entry = body.temporary(Type::Int);
        let named = mir::Expression::Text(named.to_vec());
        let entered = mir::Expression::Runtime("sharp_lazy_enter", Type::Int, vec![held(), slot(), named]);
        let refused = mir::Statement::If {
            condition: mir::Expression::Binary(
                mir::Binary::Equal,
                Type::Int,
                Box::new(mir::Expression::Local(entry)),
                Box::new(mir::Expression::Int(2)),
            ),
            then: vec![Self::deadlock()],
            otherwise: Vec::new(),
        };
        let leave =
            mir::Statement::Evaluate(mir::Expression::Runtime("sharp_lazy_leave", Type::Bool, vec![held(), slot()]));
        let again = mir::Statement::If { condition: computed(), then: Vec::new(), otherwise: fills };
        let first = vec![
            mir::Statement::Set(entry, entered),
            refused,
            mir::Statement::Try { body: vec![again], catches: Vec::new(), finally: vec![leave] },
        ];

        vec![
            mir::Statement::If { condition: computed(), then: Vec::new(), otherwise: first },
            fence("sharp_acquire"),
            mir::Statement::Return(Some(mir::Expression::Field(Box::new(held()), class, index))),
        ]
    }

    fn field_of_this(
        &self,
        body: &Body<'_>,
        name: &[u8],
        node: &impl HasSpan,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Type), Unsupported> {
        let found = body.this.as_ref().and_then(|(local, instance)| {
            let class = body.tables.classes.get(instance)?;
            let (index, kind) = class.fields.get(name)?;

            Some((mir::Expression::Local(*local), class.id, *index, *kind))
        });
        match found {
            Some(found) => Ok(found),
            None => self.refuse(node, "A member that is no field"),
        }
    }

    /// The object, class, index and type of `field`, in an accessor.
    fn own_field(
        &self,
        body: &Body<'_>,
        node: &impl HasSpan,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Type), Unsupported> {
        match &body.field {
            Some((name, Some(instance))) => {
                let statics = body.tables.classes.get(instance).and_then(|class| class.statics.as_ref());
                match statics.and_then(|statics| Some((statics, *statics.fields.get(name)?))) {
                    Some((statics, (index, kind))) => {
                        Ok((mir::Expression::Call(statics.function, Vec::new()), statics.class, index, kind))
                    }
                    None => self.refuse(node, "A member that is no field"),
                }
            }
            Some((name, None)) => self.field_of_this(body, name, node),
            None => self.refuse(node, "A `field` outside an accessor"),
        }
    }

    fn is_field(&self, name: &ConstantAccess<'_>) -> bool {
        matches!(self.checked.names().binding(&name.name), Some(Binding::Field))
    }

    /// The object, class, index and type of the field `access` reads or writes.
    fn field(
        &self,
        body: &mut Body<'_>,
        access: &PropertyAccess<'_>,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Type), Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return self.refuse(access.object, "A computed member name");
        };
        if let Some(found) = self.static_field(body, access) {
            return Ok(found);
        }
        let (class, index, kind) = self.member(body, access.object, name.value)?;
        let object = self.expression(body, access.object)?;

        Ok((object, class, index, kind))
    }

    /// The class, index and type of the field `name` of the objects `object` gives.
    fn member(
        &self,
        body: &Body<'_>,
        object: &Expression<'_>,
        name: &[u8],
    ) -> Result<(mir::ClassId, usize, Type), Unsupported> {
        if let Some(element) = self.element_member(body, object, name) {
            return Ok(element);
        }
        let class = self.class_of(body, object).and_then(|instance| self.info(body.tables, &instance));
        match class.and_then(|class| class.fields.get(name).map(|(index, kind)| (class.id, *index, *kind))) {
            Some(found) => Ok(found),
            None => self.refuse(object, "A member that is no field of a class of the program"),
        }
    }

    /// Keeps the object `object` gives in a local of its own, and tests it for null.
    fn tested(
        &self,
        body: &mut Body<'_>,
        object: &Expression<'_>,
    ) -> Result<(mir::Expression, mir::Local), Unsupported> {
        let value = self.expression(body, object)?;
        let held = body.temporary(self.type_of(body, object)?);

        Ok((mir::Expression::IsNull(Box::new(mir::Expression::Assign(held, Box::new(value)))), held))
    }

    /// The `return`, `continue` or `break` the right side of a `??` runs.
    fn leave(&self, body: &mut Body<'_>, leave: &Leave<'_>) -> Result<mir::Statement, Unsupported> {
        Ok(match leave {
            Leave::Return(r#return) => mir::Statement::Return(match r#return.value {
                Some(value) => {
                    self.any_items.set(body.any_items);
                    Some(self.given_back(body, value)?)
                }
                None => None,
            }),
            Leave::Continue(r#continue) => {
                mir::Statement::Continue(body.loops_out(r#continue.label.as_ref().map(|label| label.value)))
            }
            Leave::Break(r#break) => {
                mir::Statement::Break(body.loops_out(r#break.label.as_ref().map(|label| label.value)))
            }
        })
    }

    /// `left ?? right`: the left value unless it is null, and only then the right one.
    fn coalesce(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        left: &Expression<'_>,
        right: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = self.type_of(body, expression)?;
        // What is never null never gives way to the right value.
        if !self.may_be_null(body, left) {
            return self.expression_as(body, left, Some(kind));
        }
        let stored = self.type_of(body, left)?;
        if kind == Type::Float && stored == Type::MaybeInt {
            return self.refuse(expression, "A `??` of an `int?` and a `float`");
        }
        let (tested, held) = self.tested(body, left)?;
        let mut value = mir::Expression::Local(held);
        if stored.is_maybe() && !kind.is_maybe() {
            value = mir::Expression::Unwrap(Box::new(value));
        }
        // What a narrowed `(int|string)?` still holds lands among values of any type, as `?? ""` gives one.
        if kind == Type::Mixed {
            let held = match stored {
                Type::MaybeInt => Type::Int,
                Type::MaybeFloat => Type::Float,
                Type::MaybeBool => Type::Bool,
                other => other,
            };
            let Some(boxed) = boxed_as_any(held, value) else {
                return self.refuse(expression, "A `??` of these values");
            };
            value = boxed;
        }
        let other = match right.unparenthesized() {
            Expression::Leave(leave) => mir::Expression::Leave(Box::new(self.leave(body, leave)?), kind),
            _ => self.branch(body, right, kind)?,
        };

        Ok(mir::Expression::Conditional(Box::new(tested), Box::new(other), Box::new(value)))
    }

    /// The record of an example's claim, when `expression` is a call of the recording class's `value`.
    fn recorded(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let (method, argument_list) = match expression.unparenthesized() {
            Expression::Call(Call::Method(call)) => (&call.method, &call.argument_list),
            Expression::Call(Call::StaticMethod(call)) => (&call.method, &call.argument_list),
            _ => return Ok(None),
        };
        let records = body.tables.records.as_ref();
        let target = self.checked.types().call_target(expression);
        let names =
            records.zip(target).is_some_and(|(records, target)| target.class.as_bytes().eq_ignore_ascii_case(records));
        if !names || !matches!(method, ClassLikeMemberSelector::Identifier(name) if name.value == b"value") {
            return Ok(None);
        }
        let mut arguments = argument_list.arguments.iter();
        let (Some(Argument::Positional(line)), Some(Argument::Positional(value)), None) =
            (arguments.next(), arguments.next(), arguments.next())
        else {
            return self.refuse(expression, "A record of other than a line and a value").map(Some);
        };
        let line = self.expression(body, line.value)?;
        let found = self.checked.types().expression_type(value.value);
        let shape = if found.is_null() {
            Some(b"n".to_vec())
        } else if matches!(value.value.unparenthesized(), Expression::NameOf(_)) {
            claim_shape(&Concrete::Value(Type::Text))
        } else {
            // A claim of an object states only that it is one, or null.
            self.concrete(found, body.arguments).as_ref().and_then(|found| match found {
                Concrete::Object(_) => Some(b"o".to_vec()),
                Concrete::Value(Type::Mixed) => Some(b"a".to_vec()),
                Concrete::Nullable(held) if matches!(**held, Concrete::Object(_)) => Some(b"?o".to_vec()),
                found => claim_shape(found),
            })
        };
        let Some(shape) = shape else {
            return self.refuse(value.value, "A claimed value that is an object");
        };
        let value = match shape.as_slice() {
            b"n" => mir::Expression::Null(Type::Object),
            _ => self.expression(body, value.value)?,
        };

        Ok(Some(mir::Statement::Record { line, value, shape }))
    }

    /// Whether `object` is a `?.` chain that may be null. The checker refuses a `.` on any other `T?`.
    fn chains(&self, body: &Body<'_>, object: &Expression<'_>) -> bool {
        let names = matches!(object, Expression::ConstantAccess(name)
            if matches!(self.checked.names().binding(&name.name), Some(Binding::This | Binding::Class | Binding::TypeParameter { .. })));

        // `super<Interface>` is this object, which the analysis gives no type.
        // A type written with its arguments, as `List<int>`, is a name, which the analysis gives no type.
        let unnamed = matches!(
            object,
            Expression::SuperOf(_) | Expression::Parent(_) | Expression::GenericClass(_) | Expression::Self_(_)
        );
        !names && !unnamed && self.may_be_null(body, object)
    }

    /// The call at `expression`, which runs only when `object` is not null.
    fn safe_call(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let (tested, held) = self.tested(body, object)?;
        let mut receiver = mir::Expression::Local(held);
        // The method of an `int?`, a `float?` or a `bool?` takes the value it holds.
        if body.locals.get(held.0).is_some_and(|held| held.is_maybe()) {
            receiver = mir::Expression::Unwrap(Box::new(receiver));
        }
        let value = self.call(body, expression, Some(receiver))?;

        self.unless_null(body, expression, tested, value)
    }

    /// `value`, which the `?.` call `expression` runs only where `tested` finds no null.
    fn unless_null(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        tested: mir::Expression,
        mut value: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = self.type_of(body, expression)?;
        if kind.is_maybe() && !gives_maybe(body, &value) {
            value = mir::Expression::Some(Box::new(value));
        }

        Ok(mir::Expression::Conditional(Box::new(tested), Box::new(mir::Expression::Null(kind)), Box::new(value)))
    }

    /// The property the access at `expression` reads, only when `object` is not null.
    fn safe_property(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
        property: &ClassLikeMemberSelector<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = property else {
            return self.refuse(object, "A computed member name");
        };
        let (tested, held) = self.tested(body, object)?;
        let kind = self.type_of(body, expression)?;
        let receiver = mir::Expression::Local(held);
        let extern_read = self
            .class_of(body, object)
            .and_then(|instance| self.accessor(body.tables, &instance, &[name.value, READS].concat()));
        let computed = match extern_read {
            Some((get, ..)) => Some(get.call(vec![receiver.clone()])),
            None => self.computed(body, expression, object, property, Some(receiver.clone()))?,
        };
        let value = match computed {
            Some(value) if kind.is_maybe() && !gives_maybe(body, &value) => mir::Expression::Some(Box::new(value)),
            Some(value) => value,
            None => {
                let (class, index, stored) = self.member(body, object, name.value)?;
                let value = mir::Expression::Field(Box::new(receiver), class, index);
                if kind.is_maybe() && !stored.is_maybe() { mir::Expression::Some(Box::new(value)) } else { value }
            }
        };

        Ok(mir::Expression::Conditional(Box::new(tested), Box::new(mir::Expression::Null(kind)), Box::new(value)))
    }

    fn is_enum(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let class = self.class_of(body, expression).and_then(|instance| self.info(body.tables, &instance));

        class.is_some_and(|class| class.kind == Kind::Enum)
    }

    /// The `==` of two values of one enum with data that declares none.
    fn case_equality(&self, body: &Body<'_>, lhs: &Expression<'_>, rhs: &Expression<'_>) -> Option<mir::FunctionId> {
        let held = |side| {
            let instance = self.class_of(body, side)?;

            Some(enum_of(&body.tables.templates, &instance).unwrap_or(instance))
        };
        let instance = held(lhs)?;
        body.tables.templates.get(&instance.class).filter(|template| template.kind == Kind::Union)?;
        if held(rhs)? != instance || body.tables.equalities.contains_key(&instance) {
            return None;
        }
        // Each case's class is noted as used, so the function has one to compare.
        for (_, case) in case_classes(&body.tables.templates, &instance) {
            self.info(body.tables, &case)?;
        }

        body.tables.enum_equality(&instance)
    }

    /// Whether `expression` is read as an interface that only enums with no data implement, none declaring `==`, so two
    /// of its values are equal when they are the same case.
    fn holds_plain_cases(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let Some(read) = self.class_of(body, expression) else {
            return false;
        };
        if !body.tables.interfaces.contains_key(&read.class) {
            return false;
        }
        let templates = &body.tables.templates;

        templates.values().all(|template| {
            let implements = closure(&body.tables.interfaces, &template.implements, &[])
                .iter()
                .any(|instance| instance.class == read.class);

            !implements
                || (template.kind == Kind::Enum
                    && !templates.values().any(|case| case.base.as_ref() == Some(&template.key))
                    && !body.tables.equalities.keys().any(|compared| compared.class == template.key))
        })
    }

    /// Whether the checker found that `expression` may give null.
    fn may_be_null(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let found = self.checked.types().expression_type(expression);

        found.is_null() || matches!(self.concrete(found, body.arguments), Some(Concrete::Nullable(_)))
    }

    /// `written`, which holds a value of the type `held`, as `expression` reads it: the checker narrows a `T?` to `T`
    /// where it proves that the value is not null.
    fn narrowed(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        held: Type,
        written: mir::Expression,
    ) -> mir::Expression {
        if held.is_maybe() && !self.may_be_null(body, expression) {
            return mir::Expression::Unwrap(Box::new(written));
        }
        // An `Any` the checker proved is of one type, or of one or null, is read as that type.
        if held == Type::Mixed
            && let Some(found) = self.concrete(self.checked.types().expression_type(expression), body.arguments)
        {
            let one = match &found {
                Concrete::Nullable(held) => held.as_ref(),
                found => found,
            };
            if matches!(one, Concrete::Value(_) | Concrete::Object(_)) && one.kind() != Type::Mixed {
                return mir::Expression::Unboxed(found.kind(), Box::new(written));
            }
        }

        written
    }

    /// The type the checker found `expression` to have.
    /// What a call the table answers is read as: the scalar or collection the checker gives it, and a value of any
    /// type otherwise, which `is`, `as` and `??` then read.
    fn table_kind(&self, body: &Body<'_>, expression: &Expression<'_>) -> (Type, TableAnswer) {
        let union = self.checked.types().expression_type(expression);
        // A resource has no type of its own, and the checker's type of what else it may be is not all it can be.
        if union.types.iter().any(|atomic| matches!(atomic, TAtomic::Resource(_))) {
            return (Type::Mixed, TableAnswer::Any);
        }
        let Some(found) = self.concrete(union, body.arguments) else {
            return (Type::Mixed, TableAnswer::Any);
        };

        Self::answer_of(&found)
    }

    /// What a value of any type is read as, where it is a value of `found`.
    fn answer_of(found: &Concrete) -> (Type, TableAnswer) {
        let nullable = matches!(found, Concrete::Nullable(_));
        match found.kind() {
            kind @ (Type::Bool
            | Type::Int
            | Type::Float
            | Type::Text
            | Type::MaybeBool
            | Type::MaybeInt
            | Type::MaybeFloat) => (kind, TableAnswer::Scalar { nullable }),
            kind @ (Type::List(_) | Type::Table { .. }) => match any_shape(found) {
                Some(shape) => (kind, TableAnswer::Collection(shape)),
                None => (Type::Mixed, TableAnswer::Any),
            },
            _ => (Type::Mixed, TableAnswer::Any),
        }
    }

    /// The call of the table's row that `global.name(…)` is, or none when the table has no row that answers it.
    fn table_call(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Some((row, written)) = row_number(name, arguments.arguments.len()) else {
            return Ok(None);
        };
        let writes = |place: usize| place < 32 && written & (1 << place) != 0;
        let mut passed = vec![mir::Expression::Int(row)];
        let mut outputs = Vec::new();
        for (place, argument) in arguments.arguments.iter().enumerate() {
            let Argument::Positional(argument) = argument else {
                return self.refuse(expression, "A named argument to a function of the runtime's table");
            };
            if argument.ellipsis.is_some() {
                return self.refuse(expression, "A spread argument to a function of the runtime's table");
            }
            if !writes(place) {
                passed.push(self.expression_as(body, argument.value, Some(Type::Mixed))?);
                continue;
            }
            // What the row writes is all it has of the argument, so the local's value is never read.
            let Expression::ConstantAccess(output) = argument.value else {
                return self.refuse(expression, "An argument a function writes that is no local");
            };
            let Some((mir::Expression::Local(local), held)) = body.read(output.name.value()) else {
                return self.refuse(expression, "An argument a function writes that is no local");
            };
            let (kind, answer) = self.table_kind(body, argument.value);
            if kind != held {
                return self.refuse(expression, "An argument a function writes into a local of another type");
            }
            passed.push(mir::Expression::Null(Type::Mixed));
            outputs.push((place, local, (kind, answer)));
        }
        let (kind, answer) = self.table_kind(body, expression);
        if name == b"hash"
            && kind == Type::Text
            && let Some(symbol) = builtins::digest(&passed)
            && let Some(mir::Expression::Boxed(_, text)) = passed.pop()
        {
            return Ok(Some(mir::Expression::Runtime(symbol, Type::Text, vec![*text])));
        }
        let called = mir::Expression::Runtime("sharp_library_row", Type::Mixed, passed);
        if outputs.is_empty() {
            return Ok(Some(table_answer(body, name, called, kind, answer)));
        }
        let left = body.temporary(Type::Mixed);
        let entry = |at: usize| {
            let array = mir::Expression::Cast(Type::Array, Box::new(mir::Expression::Local(left)));
            let at = mir::Expression::Int(i64::try_from(at).unwrap_or(i64::MAX));

            mir::Expression::ArrayGet(Box::new(array), Box::new(mir::Expression::Boxed(Type::Int, Box::new(at))))
        };
        let mut value = table_answer(body, name, entry(0), kind, answer);
        for (place, local, (kind, answer)) in outputs.into_iter().rev() {
            let written = table_answer(body, name, entry(place + 1), kind, answer);
            let written = mir::Expression::Assign(local, Box::new(written));
            value = mir::Expression::Then(Box::new(written), Box::new(value));
        }

        Ok(Some(mir::Expression::Then(Box::new(mir::Expression::Assign(left, Box::new(called))), Box::new(value))))
    }

    fn type_of(&self, body: &Body<'_>, expression: &Expression<'_>) -> Result<Type, Unsupported> {
        // The checker gives a PHP function's `false` beside its value, which compiled code holds as null.
        if let Some(builtin) = builtin_of(expression) {
            return Ok(builtin.kind());
        }
        if let Expression::As(converted) = expression.unparenthesized()
            && let Some(builtin) = builtin_of(converted.value)
        {
            return Ok(builtin.kind());
        }
        if table_row(expression).is_some() {
            return Ok(self.table_kind(body, expression).0);
        }
        if let Expression::Conditional(conditional) = expression.unparenthesized()
            && self.never_holds(body, conditional.condition)
        {
            return self.type_of(body, conditional.r#else);
        }
        // `??` of such a result is never that `false`.
        if let Expression::Binary(binary) = expression.unparenthesized()
            && matches!(binary.operator, BinaryOperator::NullCoalesce(_))
            && let Expression::As(converted) = binary.lhs.unparenthesized()
            && let Some(builtin) = builtin_of(converted.value)
        {
            return Ok(builtin.returns);
        }
        if let Expression::NameOf(_) = expression.unparenthesized() {
            return Ok(Type::Text);
        }
        // `??` of a function value is that function's type, since the value after it takes the same.
        if let Expression::Binary(binary) = expression.unparenthesized()
            && matches!(binary.operator, BinaryOperator::NullCoalesce(_))
            && let Ok(kind @ Type::Function(_)) = self.type_of(body, binary.lhs)
        {
            return Ok(kind);
        }
        match self.concrete(self.checked.types().expression_type(expression), body.arguments) {
            Some(found) => Ok(found.kind()),
            None => match expression.unparenthesized() {
                // A local holding a value of any type, as a call of the runtime's table gives one of a union.
                Expression::ConstantAccess(name) if let Some((_, Type::Mixed)) = body.read(name.name.value()) => {
                    Ok(Type::Mixed)
                }
                _ if self.is_plain_call(body, expression) => Ok(Type::Mixed),
                // The two branches of a `?:` the checker joins into several types are one type when they agree, and a
                // branch that reads a variable the test binds is the type of the other.
                Expression::Conditional(conditional) if binds_branch(conditional) => {
                    self.type_of(body, conditional.r#else)
                }
                Expression::Conditional(conditional)
                    if let Some(then) = conditional.then
                        && let Ok(right) = self.type_of(body, conditional.r#else)
                        && self.type_of(body, then).is_ok_and(|left| left == right) =>
                {
                    Ok(right)
                }
                _ => self.refuse(expression, "A value that is no `int`, `float`, `bool`, `string` or object"),
            },
        }
    }

    fn statements(
        &self,
        body: &mut Body<'_>,
        statements: &[Statement<'_>],
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        body.scopes.push(HashMap::default());
        let mut written = Vec::new();
        self.until_disposed(body, statements, &mut written)?;
        body.scopes.pop();

        Ok(written)
    }

    /// Writes each of `statements`. Those after a `using` run before its value is disposed, however they end, so the
    /// newest `using` is disposed first.
    fn until_disposed(
        &self,
        body: &mut Body<'_>,
        statements: &[Statement<'_>],
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let (scopes, loops) = (body.scopes.len(), body.loops.len());
        for (place, statement) in statements.iter().enumerate() {
            let used = match statement {
                Statement::LocalDeclaration(declaration) if declaration.is_using() => {
                    Some(self.used_until_disposed(body, declaration, written))
                }
                _ => None,
            };
            let lowered = match used {
                Some(Ok(disposed)) => {
                    let mut rest = Vec::new();
                    self.until_disposed(body, &statements[place + 1..], &mut rest)?;
                    written.push(mir::Statement::Try { body: rest, catches: Vec::new(), finally: vec![disposed] });

                    return Ok(());
                }
                Some(Err(unsupported)) => Err(unsupported),
                None => self.copied_statement(body, statement, written),
            };
            match lowered {
                Ok(()) => {}
                // A library's statement that is not compiled yet throws where the program reaches it.
                Err(unsupported) if self.checked.file().is_standard_library => {
                    body.scopes.truncate(scopes);
                    body.loops.truncate(loops);
                    let file = unsupported.file.rsplit('/').next().unwrap_or_default();
                    written.push(throw_uncompiled(unsupported.construct, file.as_bytes()));
                    break;
                }
                Err(unsupported) => return Err(unsupported),
            }
        }

        Ok(())
    }

    /// Writes the statement, with the copies of the `extern` collections it changes in place read before it and
    /// written back after it.
    fn copied_statement(
        &self,
        body: &mut Body<'_>,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let (mark, start) = (body.copies.len(), written.len());
        self.statement(body, statement, written)?;
        if body.copies.len() > mark {
            let copies = body.copies.split_off(mark);
            let after: Vec<mir::Statement> = copies.iter().map(|(_, after)| after.clone()).collect();
            let tail = written.split_off(start);
            written.extend(copies.into_iter().map(|(before, _)| before));
            written.extend(tail);
            written.extend(after);
        }

        Ok(())
    }

    /// Declares the local of a `using`, and gives the statement that disposes its value.
    fn used_until_disposed(
        &self,
        body: &mut Body<'_>,
        declaration: &LocalDeclaration<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<mir::Statement, Unsupported> {
        let LocalTarget::Name(name) = &declaration.target else {
            return self.refuse(declaration.value, "A `using` of several locals");
        };
        let kind = self.type_of(body, declaration.value)?;
        let held = body.temporary(kind);
        written.push(mir::Statement::Set(held, self.expression_as(body, declaration.value, Some(kind))?));
        let read = || mir::Expression::Local(held);
        written.push(self.declare(body, name.value, name.span.start.offset, kind, read()));
        let Some(instance) = self.class_of(body, declaration.value) else {
            return self.refuse(declaration.value, "A `using` of this type");
        };
        let dispose = if let Some(slot) = inheritance::virtual_slot(body.tables, &instance.class, b"dispose") {
            mir::Expression::Invoke(slot.index, slot.returns, vec![read()])
        } else if let Some(signature) = self.method_of(body.tables, &instance, b"dispose", Vec::new()) {
            mir::Expression::Call(signature.id, vec![read()])
        } else {
            return self.refuse(declaration.value, "A `using` of this type");
        };
        let missing = mir::Expression::IsNull(Box::new(read()));

        Ok(mir::Statement::If {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(missing)),
            then: vec![mir::Statement::Evaluate(dispose)],
            otherwise: Vec::new(),
        })
    }

    /// A loop's condition, where `continue` and `break` leave that loop, which `label` names.
    fn condition_of(
        &self,
        body: &mut Body<'_>,
        label: Option<&Label<'_>>,
        condition: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        body.loops.push(label.map(|label| label.name.value.to_vec()));
        let written = self.expression(body, condition);
        body.loops.pop();

        written
    }

    /// The statements of one pass of a loop, which `label` names.
    fn turn(
        &self,
        body: &mut Body<'_>,
        label: Option<&Label<'_>>,
        statements: &[Statement<'_>],
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        body.loops.push(label.map(|label| label.name.value.to_vec()));
        let written = self.statements(body, statements);
        body.loops.pop();

        written
    }

    fn statement(
        &self,
        body: &mut Body<'_>,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        match statement {
            Statement::Block(block) => written.append(&mut self.statements(body, block.statements.as_slice())?),
            Statement::PatternMatch(found) => self.match_statement(body, found, written)?,
            Statement::LocalDeclaration(declaration) => match &declaration.target {
                LocalTarget::Name(_) => written.push(self.declaration(body, declaration)?),
                LocalTarget::Unpack(unpack) => {
                    let kind = self.type_of(body, declaration.value)?;
                    let elements = tuple_of(kind).filter(|elements| elements.len() >= unpack.names.len());
                    let Some(elements) = elements else {
                        return self.refuse(declaration.value, "An unpacking of a value that is no tuple");
                    };
                    let held = body.temporary(kind);
                    // A value of any type the checker proved a tuple is read into one.
                    let found = self.checked.types().expression_type(declaration.value);
                    let value = match (self.raw(body, declaration.value)?, self.concrete(found, body.arguments)) {
                        (Some(read), Some(Concrete::Tuple(elements))) => {
                            let any = body.temporary(Type::Mixed);
                            written.push(mir::Statement::Set(any, read));
                            let (test, tuple, _) = self.tuple_test(body, any, declaration.value, &elements)?;

                            mir::Expression::Then(Box::new(test), Box::new(tuple))
                        }
                        _ => self.expression(body, declaration.value)?,
                    };
                    written.push(mir::Statement::Set(held, value));
                    for (index, (name, element)) in unpack.names.iter().zip(&elements).enumerate() {
                        let value = self.element(body, held, &elements, index);
                        written.push(self.declare(body, name.value, name.span.start.offset, *element, value));
                    }
                }
            },
            Statement::Expression(statement) => written.push(self.effect(body, statement.expression)?),
            Statement::Emit(emit) => self.emit(body, emit, written)?,
            Statement::Return(r#return) => {
                let value = match r#return.value {
                    Some(value) => {
                        self.any_items.set(body.any_items);
                        Some(self.given_back(body, value)?)
                    }
                    None => None,
                };
                written.push(mir::Statement::Return(value));
            }
            Statement::Try(r#try) => written.push(self.attempt(body, r#try)?),
            Statement::Noop(_) => {}
            Statement::If(r#if) => {
                let IfBody::Statement(if_body) = &r#if.body else {
                    return self.refuse(statement, "This `if`");
                };
                let mut otherwise = match &if_body.else_clause {
                    Some(clause) => self.statements(body, std::slice::from_ref(clause.statement))?,
                    None => Vec::new(),
                };
                for clause in if_body.else_if_clauses.iter().rev() {
                    let condition = self.expression(body, clause.condition)?;
                    let then = self.statements(body, std::slice::from_ref(clause.statement))?;
                    otherwise = vec![mir::Statement::If { condition, then, otherwise }];
                }
                let condition = self.expression(body, r#if.condition)?;
                let then = self.statements(body, std::slice::from_ref(if_body.statement))?;
                written.push(mir::Statement::If { condition, then, otherwise });
            }
            Statement::While(r#while) => {
                let condition = self.condition_of(body, r#while.label.as_ref(), r#while.condition)?;
                let turn = self.turn(body, r#while.label.as_ref(), r#while.body.statements())?;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: true });
            }
            Statement::DoWhile(r#do) => {
                let turn = self.turn(body, r#do.label.as_ref(), std::slice::from_ref(r#do.statement))?;
                let condition = self.condition_of(body, r#do.label.as_ref(), r#do.condition)?;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: false });
            }
            Statement::For(r#for) => {
                body.scopes.push(HashMap::default());
                // A counter a lambda captures is a new variable in each pass, which the step then moves on.
                let mut renewed = None;
                if let Some(declaration) = &r#for.declaration {
                    written.push(self.declaration(body, declaration)?);
                    if let LocalTarget::Name(name) = &declaration.target
                        && self.changing.contains(&name.span.start.offset)
                        && let Some(local) = body.local(&variable_name(name.value))
                        && let Some((class, _)) = body.cells.get(&local).copied()
                    {
                        let held = mir::Expression::Field(Box::new(mir::Expression::Local(local)), class, 0);
                        renewed = Some(mir::Statement::Set(local, cell_of(class, held)));
                    }
                }
                for initialization in r#for.initializations.iter() {
                    written.push(self.effect(body, initialization)?);
                }
                let mut conditions = r#for.conditions.iter();
                let condition = match (conditions.next(), conditions.next()) {
                    (None, _) => mir::Expression::Bool(true),
                    (Some(condition), None) => self.condition_of(body, r#for.label.as_ref(), condition)?,
                    _ => return self.refuse(statement, "A `for` with several conditions"),
                };
                let step = r#for.increments.iter().map(|increment| self.effect(body, increment));
                let step = renewed.into_iter().map(Ok).chain(step).collect::<Result<Vec<_>, _>>()?;
                let turn = self.turn(body, r#for.label.as_ref(), r#for.body.statements())?;
                body.scopes.pop();
                written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });
            }
            Statement::ForOf(each) => self.each(body, each, written)?,
            Statement::Break(r#break) if r#break.level.is_none() => {
                let out = body.loops_out(r#break.label.as_ref().map(|label| label.value));
                written.push(mir::Statement::Break(out));
            }
            Statement::Continue(r#continue) if r#continue.level.is_none() => {
                let out = body.loops_out(r#continue.label.as_ref().map(|label| label.value));
                written.push(mir::Statement::Continue(out));
            }
            _ => return self.refuse(statement, "This statement"),
        }

        Ok(())
    }

    /// A `for … of` over a `List`, a `Set` or a `Map`: a loop over the elements, or the keys and values, as they stood
    /// when the loop began, which a write in it copies.
    /// Declares each variable a loop takes its turn's values in, from `values`, which holds the key and the value of a
    /// `Map`, or the one element of anything else.
    fn bind(
        &self,
        body: &mut Body<'_>,
        each: &ForOf<'_>,
        mut values: Vec<(Type, mir::Expression)>,
        turn: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        // A `Map`'s entry is a tuple of its key and value, and a loop that unpacks takes the elements of one.
        let targets = match &each.target {
            ForOfTarget::Value(target) => {
                if let [(key, _), (value, _)] = values.as_slice() {
                    let elements = [*key, *value];
                    let entry = self.tuple(
                        body,
                        &elements,
                        std::mem::take(&mut values).into_iter().map(|(_, value)| value).collect(),
                    );
                    values.push((tuple_type(elements.to_vec()), entry));
                }
                vec![target]
            }
            ForOfTarget::Unpack(target) => {
                if let [(element, _)] = values.as_slice() {
                    let element = *element;
                    let Some(elements) = tuple_of(element).filter(|elements| elements.len() >= 2) else {
                        return self.refuse(each.expression, "A loop that unpacks a value that is no tuple");
                    };
                    let held = body.temporary(element);
                    turn.extend(
                        std::mem::take(&mut values).into_iter().map(|(_, value)| mir::Statement::Set(held, value)),
                    );
                    values.extend([0, 1].map(|at| (elements[at], self.element(body, held, &elements, at))));
                }
                vec![&target.first, &target.second]
            }
        };
        for (target, (element, value)) in targets.into_iter().zip(values) {
            let kind = match target.hint {
                Some(hint) => self.value_type(body, hint)?,
                None => element,
            };
            if kind != element {
                return self.refuse(each.expression, "A loop variable of another type than the elements");
            }
            // Each pass has a variable of its own, so a lambda keeps the one of its pass.
            turn.push(self.declare(body, target.name.value, target.name.span.start.offset, element, value));
        }

        Ok(())
    }

    fn each(
        &self,
        body: &mut Body<'_>,
        each: &ForOf<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        if let Some((element, source)) = self.iterable(body, each.expression)? {
            body.scopes.push(HashMap::default());
            let held = body.temporary(Type::Async);
            let mut turn = Vec::new();
            self.bind(body, each, vec![(element, mir::Expression::Current(held, element))], &mut turn)?;
            turn.append(&mut self.turn(body, each.label.as_ref(), std::slice::from_ref(each.body))?);
            body.scopes.pop();
            written.append(&mut read_all(held, source, turn));

            return Ok(());
        }
        if self.keyed_by_members(body, each.expression) {
            return self.refuse(each.expression, "A read of the keys of a `Map` or a `Set` of members");
        }
        let table = self.table_of(body, each.expression)?;
        let read = |local| Box::new(mir::Expression::Local(local));
        body.scopes.push(HashMap::default());
        // `list.entries()` is read from the list itself, with no `Map` of it.
        let entries = match each.expression.unparenthesized() {
            Expression::Call(Call::Method(call))
                if matches!(&call.method, ClassLikeMemberSelector::Identifier(name) if name.value == b"entries")
                    && self.table_of(body, call.object)?.is_none()
                    && self.class_of(body, call.object).is_none() =>
            {
                let element = self.element_of(body, call.object)?;

                (table == Some((Type::Int, Some(element)))).then_some((call.object, element))
            }
            _ => None,
        };
        let table = table.filter(|_| entries.is_none());
        // An `int|string` key is held as a value of any type, which an entry holds as neither of its words.
        if let Some((key, value)) = table.filter(|(key, _)| *key != Type::Mixed) {
            return self.each_entry(body, each, (key, value), written);
        }
        let mut before = Vec::new();
        // A `Map` that holds null gives no `List` of its values, so each is read by its key.
        let mut nulls = None;
        // The lists a turn reads one element of each from, and what its elements are.
        let lists = match table {
            _ if let Some((list, element)) = entries => {
                let list = self.expression(body, list)?;
                if element == Type::Text
                    && let Some(cut) = self.cut_of(body, &list)
                {
                    return self.each_part(body, each, cut, true, written);
                }

                vec![(element, list)]
            }
            Some((key, None)) => {
                let set = self.expression(body, each.expression)?;

                vec![(key, mir::Expression::Keys(Box::new(set), key, None))]
            }
            Some((key, Some(value))) => {
                let map = body.temporary(Type::Table { text: false, values: value.element() });
                before.push(mir::Statement::Set(map, self.expression(body, each.expression)?));
                if self.holds_null(body, each.expression) {
                    nulls = Some((map, key, value));
                    vec![(key, mir::Expression::Keys(read(map), key, None))]
                } else {
                    let values = mir::Expression::Values(read(map), value, None);

                    vec![(key, mir::Expression::Keys(read(map), key, None)), (value, values)]
                }
            }
            None => {
                let element = self.element_of(body, each.expression)?;
                // A written list the loop reads is a `List`, though the checker types it by its items.
                let list = match each.expression.unparenthesized() {
                    Expression::Array(array) if array.colon.is_none() => {
                        let mut items = Vec::with_capacity(array.elements.len());
                        for value in array.elements.iter() {
                            items.push(match value {
                                ArrayElement::Value(value) => (false, value.value),
                                ArrayElement::Variadic(value) => (true, value.value),
                                _ => return self.refuse(each.expression, "A literal that has keys or holes"),
                            });
                        }
                        self.listed(body, each.expression, element, &items)?
                    }
                    _ => self.expression(body, each.expression)?,
                };
                if element == Type::Text
                    && let Some(cut) = self.cut_of(body, &list)
                {
                    return self.each_part(body, each, cut, false, written);
                }

                vec![(element, list)]
            }
        };
        let index = body.temporary(Type::Int);
        let mut turn = Vec::new();
        let mut count = None;
        let mut values = Vec::new();
        for (element, list) in lists {
            let held = body.temporary(Type::List(element.element()));
            before.push(mir::Statement::Set(held, list));
            count.get_or_insert_with(|| mir::Expression::Count(read(held)));
            values.push((element, mir::Expression::Index(read(held), read(index), element)));
        }
        let Some(count) = count else {
            return self.refuse(each.expression, "A loop over nothing");
        };
        if entries.is_some() {
            values.insert(0, (Type::Int, *read(index)));
        }
        if let Some((map, key, value)) = nulls
            && let Some((_, held)) = values.first()
        {
            let found = stored(*read(map), held.clone(), key, value);
            values.push((value, found));
        }
        self.bind(body, each, values, &mut turn)?;
        written.append(&mut before);
        written.push(mir::Statement::Set(index, mir::Expression::Int(0)));
        let condition = mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), Box::new(count));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), Box::new(mir::Expression::Int(1)));
        let step = vec![mir::Statement::Evaluate(mir::Expression::Assign(index, Box::new(next)))];
        turn.append(&mut self.turn(body, each.label.as_ref(), std::slice::from_ref(each.body))?);
        body.scopes.pop();
        written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });

        Ok(())
    }

    /// A loop over the entries of a `Map` or a `Set`, each read where it lies. The loop holds the collection, so a turn
    /// that writes to it writes to a copy.
    fn each_entry(
        &self,
        body: &mut Body<'_>,
        each: &ForOf<'_>,
        (key, value): (Type, Option<Type>),
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let read = |local| Box::new(mir::Expression::Local(local));
        let values = value.map_or(mir::Element::Word, Type::element);
        let map = body.temporary(Type::Table { text: key == Type::Text, values });
        let source = self.expression(body, each.expression)?;
        let place = body.temporary(Type::Int);
        let mut parts = vec![(key, mir::Expression::EntryKey(read(map), read(place), key, None))];
        parts.extend(value.map(|value| (value, mir::Expression::EntryValue(read(map), read(place), value, None))));
        let mut turn = vec![mir::Statement::If {
            condition: mir::Expression::IsGone(read(map), read(place), None),
            then: vec![mir::Statement::Continue(0)],
            otherwise: Vec::new(),
        }];
        self.bind(body, each, parts, &mut turn)?;
        turn.append(&mut self.turn(body, each.label.as_ref(), std::slice::from_ref(each.body))?);
        body.scopes.pop();
        let places = Box::new(mir::Expression::Places(read(map)));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(place), Box::new(mir::Expression::Int(1)));
        written.extend([
            mir::Statement::Set(map, source),
            mir::Statement::Set(place, mir::Expression::Int(0)),
            mir::Statement::Loop {
                condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(place), places),
                body: turn,
                step: vec![mir::Statement::Evaluate(mir::Expression::Assign(place, Box::new(next)))],
                test_first: true,
            },
        ]);

        Ok(())
    }

    /// The type of the elements of the `Iterable` `expression` gives, and the paused body that gives them: itself, or
    /// what its class's `elements` gives. None for a `List`, a `Set`, a `Map` or another value.
    fn iterable(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
    ) -> Result<Option<(Type, mir::Expression)>, Unsupported> {
        if let Some(Concrete::Iterable(element)) = self.value_of(body, expression) {
            return Ok(Some((element.kind(), self.expression(body, expression)?)));
        }
        let Some(instance) = self.class_of(body, expression) else {
            return Ok(None);
        };
        let Some(element) = Self::elements_of(body.tables, &instance) else {
            return Ok(None);
        };
        let Some((elements, ..)) = self.accessor(body.tables, &instance, ELEMENTS) else {
            return self.refuse(expression, "A loop over this class");
        };
        let object = self.expression(body, expression)?;

        Ok(Some((element, elements.call(vec![object]))))
    }

    /// The type of the elements a class's or an interface's `elements()` gives.
    fn elements_of(tables: &Tables, instance: &Instance) -> Option<Type> {
        let declared = tables.templates.get(&instance.class).or_else(|| tables.interfaces.get(&instance.class))?;
        let method = declared.methods.iter().find(|method| method.name == ELEMENTS && method.parameters.is_empty())?;
        let arguments = bound(&declared.type_parameters, &instance.arguments)?;
        match method.returns.as_ref()?.with(&arguments)? {
            Concrete::Iterable(element) => Some(element.kind()),
            _ => None,
        }
    }

    /// What the checker found `expression` to give, without its null.
    fn value_of(&self, body: &Body<'_>, expression: &Expression<'_>) -> Option<Concrete> {
        // `this` and a class's name are checked by what they name.
        if let Expression::ConstantAccess(name) = expression.unparenthesized()
            && matches!(
                self.checked.names().binding(&name.name),
                Some(Binding::This | Binding::Class | Binding::TypeParameter { .. })
            )
        {
            return None;
        }
        match self.concrete(self.checked.types().expression_type(expression), body.arguments)? {
            Concrete::Nullable(held) => Some(*held),
            found => Some(found),
        }
    }

    /// The types of the keys and, for a `Map`, the values of the `Map` or `Set` `expression` gives, or none when it
    /// gives neither.
    fn table_of(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
    ) -> Result<Option<(Type, Option<Type>)>, Unsupported> {
        // `this` and a class's name are no collection, and the checker gives a class's name no type.
        if let Expression::ConstantAccess(name) = expression.unparenthesized()
            && matches!(
                self.checked.names().binding(&name.name),
                Some(Binding::This | Binding::Class | Binding::TypeParameter { .. })
            )
        {
            return Ok(None);
        }
        let found = match self.concrete(self.checked.types().expression_type(expression), body.arguments) {
            Some(Concrete::Nullable(held)) => Some(*held),
            found => found,
        };

        match found {
            Some(found) => self.table_types(body.tables, &found, expression),
            None => Ok(None),
        }
    }

    fn table_types(
        &self,
        tables: &Tables,
        found: &Concrete,
        at: &Expression<'_>,
    ) -> Result<Option<(Type, Option<Type>)>, Unsupported> {
        let (key, value) = match found {
            Concrete::Map(key, value) => (key, Some(value.kind())),
            Concrete::Set(element) => (element, None),
            _ => return Ok(None),
        };
        if keys::written(key) {
            return Ok(Some((Type::Text, value)));
        }
        // A key is one word compared as it is, or a `string` by its bytes: an enum's case is its one object. An
        // `int|string` key is held as a value of any type, whose tag says which of the two it is.
        let keys = match key.as_ref() {
            Concrete::Value(Type::Int | Type::Text | Type::Mixed) => true,
            Concrete::Object(held) if tables.hashes.contains_key(held) || tables.compared_by_class(held) => true,
            // A library class's `==` and `hash` are compiled where they are called, so a key notes them, and the program
            // is lowered again with them.
            Concrete::Object(held)
                if tables.templates.get(&held.class).is_some_and(|template| {
                    template.methods.iter().any(|method| method.name == HASH && method.when_used)
                }) =>
            {
                self.info(tables, held);
                for name in [EQUALITY, HASH] {
                    self.used.borrow_mut().insert(Specialization(Use::Method(held.clone(), name.to_vec(), Vec::new())));
                }
                true
            }
            key => is_case_key(tables, key),
        };
        if !keys {
            return self
                .refuse(at, "A key other than an `int`, a `string`, an enum's case or a struct or class with `==`");
        }

        Ok(Some((key.kind(), value)))
    }

    /// The class of the objects that hold a tuple of the `elements`.
    fn tuple_class(&self, body: &Body<'_>, elements: &[Type]) -> mir::ClassId {
        body.tables.add_class(b"tuple", elements.to_vec(), None)
    }

    /// A new tuple of the values.
    fn tuple(&self, body: &Body<'_>, elements: &[Type], values: Vec<mir::Expression>) -> mir::Expression {
        let class = self.tuple_class(body, elements);
        let values = values.into_iter().enumerate().collect();

        mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, values)
    }

    /// The element at `index` of the tuple of the `elements` that `held` holds.
    fn element(&self, body: &Body<'_>, held: mir::Local, elements: &[Type], index: usize) -> mir::Expression {
        let class = self.tuple_class(body, elements);

        mir::Expression::Field(Box::new(mir::Expression::Local(held)), class, index)
    }

    /// The tuple of the type `kind` that the literal `array` writes.
    fn tupled(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        array: &Array<'_>,
        kind: Type,
    ) -> Result<mir::Expression, Unsupported> {
        let elements =
            tuple_of(kind).filter(|elements| elements.len() == array.elements.len() && array.colon.is_none());
        let Some(elements) = elements else {
            return self.refuse(expression, "This literal as a tuple");
        };
        let mut values = Vec::new();
        for (value, element) in array.elements.iter().zip(&elements) {
            let ArrayElement::Value(value) = value else {
                return self.refuse(expression, "A literal that has keys, holes or a spread as a tuple");
            };
            values.push(self.expression_as(body, value.value, Some(*element))?);
        }

        Ok(self.tuple(body, &elements, values))
    }

    /// The class, index and type of the element `name` of the tuple `object` gives, or none when it gives no tuple.
    fn element_member(
        &self,
        body: &Body<'_>,
        object: &Expression<'_>,
        name: &[u8],
    ) -> Option<(mir::ClassId, usize, Type)> {
        // `this` and a class's name are no tuple, and the checker gives a class's name no type.
        if let Expression::ConstantAccess(held) = object.unparenthesized()
            && matches!(
                self.checked.names().binding(&held.name),
                Some(Binding::This | Binding::Class | Binding::TypeParameter { .. })
            )
        {
            return None;
        }
        let elements = tuple_of(self.type_of(body, object).ok()?)?;
        let found = self.checked.types().expression_type(object);
        let list = found.types.iter().find_map(|atomic| match atomic {
            TAtomic::Array(TArray::List(list)) => Some(list),
            _ => None,
        })?;
        let names = list.tuple_names.as_ref()?;
        let index = names.iter().position(|held| held.is_some_and(|held| held.as_bytes() == name))?;

        Some((self.tuple_class(body, &elements), index, *elements.get(index)?))
    }

    /// Whether `expression` gives a `Map` whose values can be null, which no `List` of its values holds.
    fn holds_null(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let found = self.checked.types().expression_type(expression);
        let held = match self.concrete(found, body.arguments) {
            Some(Concrete::Nullable(held)) => Some(*held),
            found => found,
        };

        matches!(held, Some(Concrete::Map(_, value)) if matches!(*value, Concrete::Nullable(_)))
    }

    /// `Internal.compare` of two values of one type that has an order of its own: a tuple, or an object, which its class's
    /// `operator <=>` orders, either of which may be null.
    fn key_order(
        &self,
        body: &mut Body<'_>,
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let [Argument::Positional(left), Argument::Positional(right)] = arguments.arguments.as_slice() else {
            return Ok(None);
        };
        let concrete =
            |side: &Expression<'_>| self.concrete(self.checked.types().expression_type(side), body.arguments);
        let Some(key) = concrete(left.value).filter(|key| concrete(right.value).as_ref() == Some(key)) else {
            return Ok(None);
        };
        if matches!(key, Concrete::Value(_)) {
            return Ok(None);
        }
        let tables = body.tables;
        let operator = |instance: &Instance| {
            self.method_of(tables, instance, COMPARISON, Vec::new()).map(|signature| signature.id)
        };
        let kind = key.kind();
        let [one, other] = [body.temporary(kind), body.temporary(kind)];
        let Some(order) =
            body.tables.order(&key, mir::Expression::Local(one), mir::Expression::Local(other), &operator)
        else {
            return Ok(None);
        };
        let left = mir::Expression::Assign(one, Box::new(self.expression_as(body, left.value, Some(kind))?));
        let right = mir::Expression::Assign(other, Box::new(self.expression_as(body, right.value, Some(kind))?));
        let compared = mir::Expression::Then(Box::new(right), Box::new(order));

        Ok(Some(mir::Expression::Then(Box::new(left), Box::new(compared))))
    }

    /// The key the function of a `sortedBy` gives, when an order of its own orders it: a tuple, or an object, which its
    /// class's `operator <=>` orders, either of which may be null.
    fn ordered_key(&self, body: &Body<'_>, function: &Expression<'_>) -> Option<Concrete> {
        if let Some(elements) = self.tuple_key(body, function) {
            return Some(Concrete::Tuple(elements));
        }
        let found = self.checked.types().expression_type(function);
        let [TAtomic::Callable(TCallable::Signature(signature))] = found.types.as_ref() else {
            return None;
        };
        let key = self.concrete(signature.get_return_type()?, body.arguments)?;
        let object = match &key {
            Concrete::Nullable(held) => held.as_ref(),
            key => key,
        };

        matches!(object, Concrete::Object(_)).then_some(key)
    }

    /// Whether the function a lambda or a value writes may give null.
    fn gives_null(&self, body: &Body<'_>, function: &Expression<'_>) -> bool {
        let found = self.checked.types().expression_type(function);
        let [TAtomic::Callable(TCallable::Signature(signature))] = found.types.as_ref() else {
            return false;
        };
        let returned = signature.get_return_type().and_then(|returned| self.concrete(returned, body.arguments));

        matches!(returned, Some(Concrete::Nullable(_)))
    }

    /// The elements of the tuple the key function of a `sortedBy` gives, when it gives one. A literal it gives is a
    /// tuple, since no other `List` has an order.
    fn tuple_key(&self, body: &Body<'_>, function: &Expression<'_>) -> Option<Vec<Concrete>> {
        let found = self.checked.types().expression_type(function);
        let [TAtomic::Callable(TCallable::Signature(signature))] = found.types.as_ref() else {
            return None;
        };
        let returned = signature.get_return_type()?;
        let [TAtomic::Array(TArray::List(list))] = returned.types.as_ref() else {
            return None;
        };
        if list.tuple_names.is_none() && !list.element_type.is_never() {
            return None;
        }
        let elements = list.known_elements.as_ref()?.values();

        elements.map(|(_, element)| self.concrete(element, body.arguments)).collect()
    }

    /// The function that gives the `List` of the tuple of each key of a `Map` and its value. It takes the keys, then the
    /// `Map`.
    fn pairs(&self, body: &Body<'_>, key: Type, value: Type) -> mir::FunctionId {
        let [keys, map, result, index, held] = [0, 1, 2, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let kind = tuple_type(vec![key, value]);
        let list = Type::List(kind.element());
        let found = stored(*read(map), *read(held), key, value);
        let pair = self.tuple(body, &[key, value], vec![*read(held), found]);
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(keys)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![
                mir::Statement::Set(held, mir::Expression::Index(read(keys), read(index), key)),
                mir::Statement::Append(mir::Place::Local(result), pair),
            ],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let table = Type::Table { text: key == Type::Text, values: value.element() };
        let locals = vec![Type::List(key.element()), table, list, Type::Int, key];
        let written = vec![
            mir::Statement::Set(result, mir::Expression::List(kind.element(), Vec::new())),
            mir::Statement::Set(index, *int(0)),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];

        body.tables.written("toList", 2, locals, list, written)
    }

    /// The function that gives each value of a `Map` of a `T?`, in the order of the keys, as a value of any type, which
    /// the `List` of a `T?` holds.
    fn mixed_values(&self, body: &Body<'_>, key: Type, value: Type) -> mir::FunctionId {
        let [keys, map, result, index, held] = [0, 1, 2, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let list = Type::List(mir::Element::Mixed);
        let found = mir::Expression::Boxed(value, Box::new(stored(*read(map), *read(held), key, value)));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(keys)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![
                mir::Statement::Set(held, mir::Expression::Index(read(keys), read(index), key)),
                mir::Statement::Append(mir::Place::Local(result), found),
            ],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let table = Type::Table { text: key == Type::Text, values: value.element() };
        let locals = vec![Type::List(key.element()), table, list, Type::Int, key];
        let written = vec![
            mir::Statement::Set(result, mir::Expression::List(mir::Element::Mixed, Vec::new())),
            mir::Statement::Set(index, *int(0)),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];

        body.tables.written("values", 2, locals, list, written)
    }

    /// The function that gathers the entries of the `Map` another function gives for each value of a `List`.
    fn flat_entries(&self, body: &Body<'_>, element: Type, kind: Type, key: Type, value: Type) -> mir::FunctionId {
        let [list, taken, result, index, held, answered] = [0, 1, 2, 3, 4, 5].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let int = |value| Box::new(mir::Expression::Int(value));
        let entry = tuple_type(vec![key, value]);
        let gathered = Type::List(entry.element());
        let table = Type::Table { text: key == Type::Text, values: value.element() };
        let pairs = self.pairs(body, key, value);
        let answer = mir::Expression::Invoke(0, Some(table), vec![*read(taken), *read(held)]);
        let keys = mir::Expression::Keys(read(answered), key, None);
        let entries = mir::Expression::Call(pairs, vec![keys, *read(answered)]);
        let place = Box::new(mir::Place::Local(result));
        let extend = mir::Expression::Mutate("sharp_list_extend_references", place, vec![entries], None);
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), int(1));
        let count = Box::new(mir::Expression::Count(read(list)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![
                mir::Statement::Set(held, mir::Expression::Index(read(list), read(index), element)),
                mir::Statement::Set(answered, answer),
                mir::Statement::Evaluate(extend),
            ],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let locals = vec![Type::List(element.element()), kind, gathered, Type::Int, element, table];
        let written = vec![
            mir::Statement::Set(result, mir::Expression::List(entry.element(), Vec::new())),
            mir::Statement::Set(index, *int(0)),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];

        body.tables.written("flatMap", 2, locals, gathered, written)
    }

    /// Whether `expression` is a `List` of `List`s of values that are held as they are or by one reference.
    fn holds_lists_of_values(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);

        matches!(found, Some(Concrete::List(held)) if matches!(
            held.as_ref(),
            Concrete::List(value)
                if matches!(
                    value.as_ref(),
                    Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text)
                        | Concrete::Object(_)
                        | Concrete::Tuple(_)
                        | Concrete::List(_)
                )
        ))
    }

    /// Whether the expression runs none of the program's code and changes nothing, so it gives the same once more.
    fn gives_the_same(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        match expression.unparenthesized() {
            Expression::Literal(_) | Expression::ConstantAccess(_) => true,
            Expression::Binary(binary) => {
                (binary.operator.is_arithmetic() || binary.operator.is_bitwise())
                    && self.gives_the_same(body, binary.lhs)
                    && self.gives_the_same(body, binary.rhs)
            }
            Expression::Access(Access::Property(access)) => {
                let ClassLikeMemberSelector::Identifier(name) = &access.property else {
                    return false;
                };
                let is_field = self
                    .class_of(body, access.object)
                    .is_some_and(|instance| self.accessor(body.tables, &instance, name.value).is_none());

                is_field && self.gives_the_same(body, access.object)
            }
            Expression::Call(Call::Method(call)) => {
                matches!(&call.method, ClassLikeMemberSelector::Identifier(name) if name.value == b"count")
                    && self.is_list(body, call.object)
                    && self.gives_the_same(body, call.object)
            }
            _ => false,
        }
    }

    /// Where the `List` that `expression` reads is held.
    fn place(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Place, Unsupported> {
        Ok(match expression.unparenthesized() {
            Expression::ConstantAccess(held) => match body.local(held.name.value()) {
                Some(local) => match body.cells.get(&local) {
                    Some((class, _)) => mir::Place::Field(mir::Expression::Local(local), *class, 0),
                    None => mir::Place::Local(local),
                },
                None => return self.refuse(expression, "A write of other than a local or a field"),
            },
            Expression::Access(Access::Property(access)) => {
                if let Some(local) = self.extern_copy(body, access)? {
                    return Ok(mir::Place::Local(local));
                }
                if self.written_through(body, access)?.is_some() {
                    return self.refuse(expression, "A change in place of a property with a `set` body");
                }
                let (object, class, index, _) = self.field(body, access)?;
                mir::Place::Field(object, class, index)
            }
            // Such a `List` changes where it lies in the `List` that holds it.
            Expression::ArrayAccess(access)
                // Its index is read once more by a write that reads the value first, so it runs nothing.
                if self.is_list(body, access.array)
                    && self.holds_lists_of_values(body, access.array)
                    && self.gives_the_same(body, access.index) =>
            {
                let outer = self.place(body, access.array)?;
                let list = self.expression(body, access.array)?;
                let held = body.temporary(Type::Int);
                let at = self.expression_as(body, access.index, Some(Type::Int))?;
                let past = outside(held, at, list, mir::Binary::GreaterOrEqual);
                let at = mir::Expression::Conditional(
                    Box::new(past),
                    Box::new(missing_index(held, Type::Int)),
                    Box::new(mir::Expression::Local(held)),
                );

                mir::Place::Element(Box::new(outer), Box::new(at))
            }
            _ => return self.refuse(expression, "A write of other than a local or a field"),
        })
    }

    /// The type of the elements of the `List` `expression` gives.
    fn element_of(&self, body: &Body<'_>, expression: &Expression<'_>) -> Result<Type, Unsupported> {
        // `this` and a class's name are no list, and the checker gives a class's name no type.
        if let Expression::ConstantAccess(name) = expression.unparenthesized()
            && matches!(
                self.checked.names().binding(&name.name),
                Some(Binding::This | Binding::Class | Binding::TypeParameter { .. })
            )
        {
            return self.refuse(expression, "A collection other than a `List`");
        }
        match self.concrete(self.checked.types().expression_type(expression), body.arguments) {
            Some(Concrete::List(element)) => Ok(element.slot()),
            Some(Concrete::Nullable(held)) => match *held {
                Concrete::List(element) => Ok(element.slot()),
                _ => self.refuse(expression, "A collection other than a `List`"),
            },
            // The checker types a written list by its items, so what they share is what it holds.
            _ => match expression.unparenthesized() {
                Expression::Array(array) if array.colon.is_none() => {
                    let kinds: Option<Vec<Type>> = array
                        .elements
                        .iter()
                        .map(|element| match element {
                            ArrayElement::Value(value) => self.type_of(body, value.value).ok(),
                            _ => None,
                        })
                        .collect();
                    let kinds = kinds.unwrap_or_default();
                    let Some(&first) = kinds.first() else {
                        return self.refuse(expression, "A collection other than a `List`");
                    };
                    if kinds.iter().all(|&kind| kind == first) {
                        return Ok(first);
                    }
                    // Items of one value type, of which some may be null, are held as `T?`s.
                    let held = [Type::Int, Type::Float, Type::Bool, Type::Text]
                        .into_iter()
                        .find(|held| kinds.iter().all(|kind| kind == held || *kind == held.maybe()));
                    match held {
                        Some(held) => Ok(Concrete::Nullable(Box::new(Concrete::Value(held))).slot()),
                        None => self.refuse(expression, "A collection other than a `List`"),
                    }
                }
                _ => self.refuse(expression, "A collection other than a `List`"),
            },
        }
    }

    fn is_list(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        self.element_of(body, expression).is_ok()
    }

    fn declaration(
        &self,
        body: &mut Body<'_>,
        declaration: &LocalDeclaration<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let LocalTarget::Name(name) = &declaration.target else {
            return self.refuse(declaration.value, "A declaration of several locals");
        };
        let kind = match declaration.hint {
            Some(hint) => self.value_type(body, hint)?,
            None => self.type_of(body, declaration.value)?,
        };
        // A literal whose values are all `null` has no `Map`'s type of its own, so the written one gives it.
        let value = match (declaration.hint, declaration.value.unparenthesized()) {
            (Some(hint), Expression::Array(array)) if self.table_of(body, declaration.value)?.is_none() => {
                let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
                let written = self.written(hint, &scope)?.with(body.arguments);
                let types = match written {
                    Some(written) => self.table_types(body.tables, &written, declaration.value)?,
                    None => None,
                };
                match types {
                    Some(types) => self.entries(body, declaration.value, array, types)?,
                    None => self.expression_as(body, declaration.value, Some(kind))?,
                }
            }
            _ => self.expression_as(body, declaration.value, Some(kind))?,
        };

        Ok(self.declare(body, name.value, name.span.start.offset, kind, value))
    }

    /// Declares the local whose name starts at `offset`, with the value.
    fn declare(
        &self,
        body: &mut Body<'_>,
        name: &[u8],
        offset: u32,
        kind: Type,
        value: mir::Expression,
    ) -> mir::Statement {
        if !self.changing.contains(&offset) && !self.received.contains(name) {
            return mir::Statement::Set(body.declare(name, kind), value);
        }
        let class = body.tables.add_class(b"cell", vec![kind], None);
        let local = body.declare(name, Type::Object);
        body.cells.insert(local, (class, kind));

        mir::Statement::Set(local, cell_of(class, value))
    }

    /// Moves each parameter a lambda captures and code changes into an object of its own, before the body runs.
    fn shared_parameters(&self, body: &mut Body<'_>, parameters: &[(Vec<u8>, u32, mir::Local)]) -> Vec<mir::Statement> {
        parameters
            .iter()
            .filter(|(_, offset, _)| self.changing.contains(offset))
            .map(|(name, offset, local)| {
                self.declare(body, name, *offset, body.locals[local.0], mir::Expression::Local(*local))
            })
            .collect()
    }

    /// A statement that runs `expression` for what it does.
    fn effect(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Statement, Unsupported> {
        if let Expression::Yield(found) = expression.unparenthesized() {
            let Some(element) = body.yields else {
                return self.refuse(expression, "A `yield` outside a method that returns an `Iterable`");
            };

            return match found {
                Yield::Value(YieldValue { value: Some(value), .. }) => {
                    Ok(mir::Statement::Yield(self.expression_as(body, value, Some(element))?))
                }
                Yield::Spread(spread) => {
                    let source = self.expression_as(body, spread.iterator, Some(Type::Async))?;
                    let each = body.temporary(Type::Async);
                    let turn = vec![mir::Statement::Yield(mir::Expression::Current(each, element))];

                    Ok(mir::Statement::If {
                        condition: mir::Expression::Bool(true),
                        then: read_all(each, source, turn),
                        otherwise: Vec::new(),
                    })
                }
                _ => self.refuse(expression, "A `yield` with no value or with a key"),
            };
        }
        if let Expression::Call(Call::Method(call)) = expression.unparenthesized()
            && matches!(call.object, Expression::Access(Access::Property(_)))
            && self.writes_response(expression)
        {
            let mut arguments = call.argument_list.arguments.iter();
            let (Some(Argument::Positional(text)), None) = (arguments.next(), arguments.next()) else {
                return self.refuse(expression, "A `write` of other than one argument");
            };
            let mut parts = Vec::new();
            self.text(body, text.value, &mut parts)?;

            return Ok(mir::Statement::Respond(parts));
        }

        if let Expression::Call(Call::Method(call)) = expression.unparenthesized()
            && let Some(written) = self.console_write(expression)
        {
            if !matches!(call.object, Expression::Access(Access::Property(_))) {
                return self.refuse(expression, "A `Console` that is no property");
            }
            self.system_console(expression.span().start.offset)?;
            let mut arguments = call.argument_list.arguments.iter();
            let (Some(Argument::Positional(text)), None) = (arguments.next(), arguments.next()) else {
                return self.refuse(expression, "A `write` or a `writeLine` of other than one argument");
            };
            let mut parts = Vec::new();
            self.text(body, text.value, &mut parts)?;

            return Ok(written(parts));
        }

        if let Expression::Call(Call::Method(call)) = expression.unparenthesized()
            && let ClassLikeMemberSelector::Identifier(name) = &call.method
            && name.value == b"add"
            && self.is_list(body, call.object)
            && !self.chains(body, call.object)
        {
            let mut arguments = call.argument_list.arguments.iter();
            let (Some(Argument::Positional(value)), None) = (arguments.next(), arguments.next()) else {
                return self.refuse(expression, "An `add` of other than one argument");
            };
            let element = self.element_of(body, call.object)?;
            let place = self.place(body, call.object)?;

            return Ok(mir::Statement::Append(place, self.expression_as(body, value.value, Some(element))?));
        }

        if let Expression::Call(Call::Method(call)) = expression.unparenthesized()
            && let ClassLikeMemberSelector::Identifier(name) = &call.method
            && name.value == b"clear"
            && call.argument_list.arguments.is_empty()
            && matches!(self.table_of(body, call.object)?, Some((_, None)))
        {
            return Ok(mir::Statement::Clear(self.place(body, call.object)?, None));
        }

        if let Expression::Assignment(assignment) = expression.unparenthesized()
            && assignment.operator.is_assign()
            && let Expression::ArrayAccess(access) = assignment.lhs.unparenthesized()
            && let Some((key, Some(value))) = self.table_of(body, access.array)?
        {
            let place = Box::new(self.place(body, access.array)?);
            let held = Box::new(self.expression_as(body, access.index, Some(key))?);
            let written = Box::new(self.expression_as(body, assignment.rhs, Some(value))?);

            return Ok(mir::Statement::Evaluate(mir::Expression::Put(place, held, Some(written), key)));
        }

        if let Some(recorded) = self.recorded(body, expression)? {
            return Ok(recorded);
        }

        let safely = match expression.unparenthesized() {
            Expression::Call(Call::NullSafeMethod(call)) => Some(call.object),
            Expression::Call(Call::Method(call)) if self.chains(body, call.object) => Some(call.object),
            _ => None,
        };
        if let Some(object) = safely {
            let (tested, held) = self.tested(body, object)?;
            let called = self.call(body, expression.unparenthesized(), Some(mir::Expression::Local(held)))?;

            return Ok(mir::Statement::If {
                condition: tested,
                then: Vec::new(),
                otherwise: vec![mir::Statement::Evaluate(called)],
            });
        }

        if let Expression::Throw(throw) = expression.unparenthesized() {
            return Ok(mir::Statement::Throw(self.thrown(body, throw.exception)?));
        }

        // A step whose value nothing reads writes a field as it writes a local.
        let step = match expression.unparenthesized() {
            Expression::UnaryPostfix(unary) => Some(match unary.operator {
                UnaryPostfixOperator::PostIncrement(_) => (unary.operand, mir::Binary::Add),
                UnaryPostfixOperator::PostDecrement(_) => (unary.operand, mir::Binary::Subtract),
            }),
            _ => None,
        };
        let written = match step {
            Some((operand, operator)) => self.at(expression, self.step(body, operand, operator, false)?.0),
            None => self.expression(body, expression)?,
        };

        Ok(mir::Statement::Evaluate(written))
    }

    /// The empty `Map` or `Set` that `new` of one with no values makes, or none for any other `new`.
    fn new_empty(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        instantiation: &mago_syntax::cst::Instantiation<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        if instantiation.argument_list.as_ref().is_some_and(|list| !list.arguments.is_empty()) {
            return Ok(None);
        }
        let name = match instantiation.class {
            Expression::ConstantAccess(name) => &name.name,
            Expression::Identifier(name) => name,
            _ => return Ok(None),
        };
        let Some(list) = &instantiation.type_arguments else {
            return Ok(None);
        };
        let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
        let mut held = Vec::new();
        for hint in list.arguments.iter() {
            let Some(found) = self.written(hint, &scope)?.with(body.arguments) else {
                return Ok(None);
            };
            held.push(Box::new(found));
        }
        let found = match (name.value(), held.pop(), held.pop()) {
            (b"Map", Some(value), Some(key)) => Concrete::Map(key, value),
            (b"Set", Some(element), None) => Concrete::Set(element),
            _ => return Ok(None),
        };
        let Some((key, value)) = self.table_types(body.tables, &found, expression)? else {
            return Ok(None);
        };
        let values = value.map_or(mir::Element::Word, Type::element);

        Ok(Some(mir::Expression::Table { key, values, entries: Vec::new() }))
    }

    /// What a `throw` throws.
    /// Gives the value after `=>`, or throws where it is a `throw`.
    fn returned(
        &self,
        body: &mut Body<'_>,
        value: &Expression<'_>,
        returns: Option<Type>,
    ) -> Result<mir::Statement, Unsupported> {
        if matches!(value.unparenthesized(), Expression::Throw(_)) {
            return self.effect(body, value);
        }

        Ok(mir::Statement::Return(Some(self.expression_as(body, value, returns)?)))
    }

    /// One side of a ternary of the type, which may throw in place of a value.
    fn branch(&self, body: &mut Body<'_>, side: &Expression<'_>, kind: Type) -> Result<mir::Expression, Unsupported> {
        if let Expression::Throw(throw) = side.unparenthesized() {
            return Ok(mir::Expression::Throw(Box::new(self.thrown(body, throw.exception)?), kind));
        }

        self.expression_as(body, side, Some(kind))
    }

    fn thrown(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        // What is no `new` here is an exception already, which the checker makes sure of.
        let Expression::Instantiation(instantiation) = expression.unparenthesized() else {
            return self.expression(body, expression);
        };
        let Some(instance) = self.class_of(body, expression) else {
            return self.refuse(expression, "A `throw` of other than a class");
        };
        if body.tables.templates.get(&instance.class).is_some_and(|template| template.exception.is_some()) {
            let new = self.expression(body, expression)?;
            return Ok(self.at(expression, new));
        }
        let Some(kind) = exception_of(&instance.class) else {
            if self.is_plain(body, &instance.class) {
                return self.expression(body, expression);
            }
            return self.refuse(expression, "An exception type that is none of `Sharp`'s");
        };
        let Some(arguments) = &instantiation.argument_list else {
            return self.refuse(expression, "An exception with no message");
        };
        let (message, cause) = self.raised(body, kind, arguments, expression)?;
        let new = self.at(expression, mir::Expression::Exception(kind, Box::new(message)));

        Ok(match cause {
            Some(cause) => mir::Expression::Caused(Box::new(new), Box::new(cause)),
            None => new,
        })
    }

    /// The message and the cause the arguments of an exception of `kind` give. Its other parameters, a parameter's name
    /// or a code, take a literal, which no compiled code reads yet.
    fn raised(
        &self,
        body: &mut Body<'_>,
        kind: mir::Exception,
        arguments: &ArgumentList<'_>,
        node: impl HasSpan,
    ) -> Result<(mir::Expression, Option<mir::Expression>), Unsupported> {
        let (message_at, cause_at) = match kind {
            mir::Exception::Argument => (0, 2),
            mir::Exception::ArgumentOutOfRange => (1, 2),
            _ => (0, 1),
        };
        let (mut message, mut cause) = (None, None);
        for (written, argument) in arguments.arguments.iter().enumerate() {
            let (parameter, value) = match argument {
                Argument::Positional(argument) => (Some(written), argument.value),
                Argument::Named(argument) => (self.checked.types().named_parameter(argument), argument.value),
            };
            let literal = matches!(value.unparenthesized(), Expression::Literal(_));
            if parameter == Some(message_at) {
                message = Some(value);
            } else if parameter == Some(cause_at) {
                if message.is_none() && !literal {
                    return self.refuse(value, "A cause written before the message");
                }
                cause = (!literal).then_some(value);
            } else if !literal {
                return self.refuse(value, "A parameter's name or a code that is no literal");
            }
        }
        let Some(message) = message else {
            return self.refuse(&node, "An exception with no message");
        };
        if self.type_of(body, message)? != Type::Text {
            return self.refuse(message, "A message that is no `string`");
        }
        let message = self.expression(body, message)?;
        let cause = cause.map(|cause| self.expression_as(body, cause, Some(Type::Object))).transpose()?;

        Ok((message, cause))
    }

    /// Whether objects of the class are exceptions: one of `Sharp`'s, `Throwable`, or a program's own.
    fn is_exception(tables: &Tables, instance: &Instance) -> bool {
        instance.class == b"throwable"
            || exception_of(&instance.class).is_some()
            || tables.templates.get(&instance.class).is_some_and(|template| template.exception.is_some())
    }

    /// Whether `condition` tests an exception for a class the program compiles none of, so no exception is one and
    /// what runs only then is not compiled.
    fn never_holds(&self, body: &Body<'_>, condition: &Expression<'_>) -> bool {
        let Expression::Is(test) = condition.unparenthesized() else { return false };
        let Pattern::Type(TypePattern { hint: Hint::Identifier(name), variable: None, .. }) = test.pattern else {
            return false;
        };
        let class = self.checked.names().get(name).to_ascii_lowercase();

        class != b"throwable"
            && exception_of(&class).is_none()
            && !body.tables.templates.contains_key(&class)
            && self.class_of(body, test.value).is_some_and(|instance| Self::is_exception(body.tables, &instance))
    }

    /// `expression`, with the line `node` is on.
    fn at(&self, node: &impl HasSpan, expression: mir::Expression) -> mir::Expression {
        let file = self.checked.file();
        let line = file.line_number(node.span().start.offset) + 1;
        let file = String::from_utf8_lossy(&file.name).into_owned();

        mir::Expression::At(mir::Site { file, line }, Box::new(expression))
    }

    fn attempt(&self, body: &mut Body<'_>, attempt: &Try<'_>) -> Result<mir::Statement, Unsupported> {
        let tried = self.statements(body, attempt.block.statements.as_slice())?;
        let mut catches = Vec::new();
        for clause in attempt.catch_clauses.iter() {
            let mut plain = Vec::new();
            let types = self.caught(body.tables, &clause.hint, &mut plain)?;
            body.scopes.push(HashMap::default());
            let local =
                clause.variable.as_ref().map(|variable| body.declare(&variable_name(variable.name), Type::Object));
            let taken = self.statements(body, clause.block.statements.as_slice())?;
            body.scopes.pop();
            catches.push(mir::Catch { types, plain, local, body: taken });
        }
        let finally = match &attempt.finally_clause {
            Some(clause) => self.statements(body, clause.block.statements.as_slice())?,
            None => Vec::new(),
        };

        Ok(mir::Statement::Try { body: tried, catches, finally })
    }

    /// The tags of the exception types a `catch` of `hint` takes, or none of them when it takes every one. `plain`
    /// gets each class of plain PHP it names.
    fn caught(&self, tables: &Tables, hint: &Hint<'_>, plain: &mut Vec<Vec<u8>>) -> Result<Vec<u64>, Unsupported> {
        match hint {
            Hint::Parenthesized(parenthesized) => self.caught(tables, parenthesized.hint, plain),
            Hint::Union(union) => {
                let mut left = self.caught(tables, union.left, plain)?;
                let right = self.caught(tables, union.right, plain)?;
                if left.is_empty() || right.is_empty() {
                    return Ok(Vec::new());
                }
                left.extend(right);
                Ok(left)
            }
            Hint::Identifier(name) if self.checked.names().resolve(name).is_some() => {
                let class = self.checked.names().get(name).to_ascii_lowercase();
                if class == b"throwable" {
                    return Ok(Vec::new());
                }
                let instance = Instance { class: class.clone(), arguments: Vec::new() };
                if tables.templates.get(&class).is_some_and(|template| template.exception.is_some())
                    && let Some(info) = tables.classes.get(&instance)
                {
                    return Ok(vec![mir::Exception::tag_of(info.id)]);
                }
                let mut kinds = match exception_of(&class) {
                    Some(kind) => vec![kind],
                    // A class of plain PHP takes each exception of `Sharp` that extends it, and the plain ones.
                    None if !tables.templates.contains_key(&class) && !class.starts_with(b"sharp\\") => {
                        let below = mir::Exception::ALL.into_iter().filter(|kind| extends_plain(*kind, &class));
                        let below = below.collect();
                        self.plain_called(&class, b"");
                        plain.push(class.clone());
                        below
                    }
                    // No `catch` can be handed a `TimeoutException`: `new` of one is not compiled, and a request's end
                    // passes every `catch`. So it takes a tag no object has.
                    None if class == b"sharp\\timeoutexception" => return Ok(vec![u64::MAX]),
                    None => {
                        let construct = "A `catch` of a class that is no exception of `Sharp` or of the program";
                        return self.refuse(hint, construct);
                    }
                };
                let kind = exception_of(&class);
                // `ArgumentOutOfRangeException` extends `ArgumentException`.
                if kind == Some(mir::Exception::Argument) {
                    kinds.push(mir::Exception::ArgumentOutOfRange);
                }
                // `DeadlockError` extends `InvalidOperationException`.
                if kind == Some(mir::Exception::InvalidOperation) {
                    kinds.push(mir::Exception::Deadlock);
                }
                // PHP's `ArgumentCountError` extends `TypeError`.
                if kind == Some(mir::Exception::Type) {
                    kinds.push(mir::Exception::ArgumentCount);
                }
                let own = tables.classes.iter().filter_map(|(instance, info)| {
                    let base = tables.templates.get(&instance.class)?.exception?;
                    kinds.contains(&base).then(|| mir::Exception::tag_of(info.id))
                });
                let mut tags: Vec<u64> = own.collect();
                tags.sort_unstable();
                tags.extend(kinds.into_iter().map(mir::Exception::tag));
                // No tags would take every exception, so a class of plain PHP alone takes one no object has until
                // the program holds its plain PHP.
                if tags.is_empty() {
                    tags.push(u64::MAX);
                }

                Ok(tags)
            }
            _ => self.refuse(hint, "This `catch`"),
        }
    }

    /// Whether the call writes to the response of the request the program answers, which a test of it has none of: it
    /// writes to the response a `TestServer` records.
    fn writes_response(&self, expression: &Expression<'_>) -> bool {
        !self.tests
            && self.checked.types().call_target(expression).is_some_and(|target| {
                target.class.as_bytes().eq_ignore_ascii_case(web::RESPONSE.as_bytes())
                    && target.name.as_bytes() == b"write"
            })
    }

    /// The statement that writes the parts of the text, where the expression writes one to the system's console.
    fn console_write(&self, expression: &Expression<'_>) -> Option<fn(Vec<mir::Part>) -> mir::Statement> {
        let target = self.checked.types().call_target(expression)?;
        if self.tests || !target.class.as_bytes().eq_ignore_ascii_case(CONSOLE.as_bytes()) {
            return None;
        }

        match target.name.as_bytes() {
            b"write" => Some(mir::Statement::Write),
            b"writeLine" => Some(mir::Statement::WriteLine),
            _ => None,
        }
    }

    /// The parts of a `string` that is written out, which builds no `string` for a literal or an interpolation.
    fn text(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        parts: &mut Vec<mir::Part>,
    ) -> Result<(), Unsupported> {
        match expression.unparenthesized() {
            Expression::Literal(Literal::String(text)) => match text.value {
                Some(value) => parts.push(mir::Part::Text(value.to_vec())),
                None => return self.refuse(expression, "A string with no value"),
            },
            Expression::CompositeString(CompositeString::Interpolated(string)) => {
                for part in string.parts.iter() {
                    let value = match part {
                        StringPart::Literal(literal) => match literal.value {
                            Some(value) => {
                                parts.push(mir::Part::Text(value.to_vec()));
                                continue;
                            }
                            None => return self.refuse(expression, "A string with no value"),
                        },
                        StringPart::Expression(value) => value,
                        StringPart::BracedExpression(braced) => braced.expression,
                    };
                    parts.push(match self.type_of(body, value)? {
                        Type::Int | Type::Small(_) => mir::Part::Int(self.expression(body, value)?),
                        Type::Text => mir::Part::Value(self.expression(body, value)?),
                        Type::Bool => {
                            let written = |text: &[u8]| Box::new(mir::Expression::Text(text.to_vec()));
                            let held = Box::new(self.expression(body, value)?);
                            mir::Part::Value(mir::Expression::Conditional(held, written(b"true"), written(b"false")))
                        }
                        // An object shows what its `toString()` gives.
                        Type::Object => {
                            let tables = body.tables;
                            if let Some(instance) = self.class_of(body, value)
                                && self.is_plain(body, &instance.class)
                            {
                                let held = self.expression(body, value)?;

                                parts.push(mir::Part::Value(self.plain_text(&instance.class, held)));
                                continue;
                            }
                            let found = self.class_of(body, value).and_then(|instance| {
                                let shown = self.accessor(tables, &instance, b"toString")?;

                                Some((self.method_of(tables, &instance, b"toString", Vec::new()), shown))
                            });
                            let Some((method, (shown, parameters, Some(Type::Text)))) = found else {
                                return self.refuse(value, "An interpolated object with no `toString()`");
                            };
                            let mut values = vec![self.expression(body, value)?];
                            // The call gives each parameter the default the method declares.
                            for (at, kind) in parameters.iter().enumerate() {
                                let default = method.as_ref().and_then(|method| method.optional.get(at));
                                let Some(value) = default.and_then(|default| default.value(*kind, &tables.classes))
                                else {
                                    return self.refuse(value, "An interpolated object whose `toString` takes a value");
                                };
                                values.push(value);
                            }

                            mir::Part::Value(shown.call(values))
                        }
                        Type::Float => {
                            let held = vec![self.expression(body, value)?];
                            mir::Part::Value(mir::Expression::Runtime("sharp_float_to_text", Type::Text, held))
                        }
                        // A union of built-in types shows what the one it holds shows.
                        Type::Mixed
                            if self
                                .checked
                                .types()
                                .expression_type(value)
                                .types
                                .iter()
                                .all(|atomic| matches!(atomic, TAtomic::Scalar(_))) =>
                        {
                            let held = vec![self.expression(body, value)?];
                            mir::Part::Value(mir::Expression::Runtime("sharp_any_to_text", Type::Text, held))
                        }
                        Type::Array
                        | Type::Mixed
                        | Type::Async
                        | Type::List(_)
                        | Type::Table { .. }
                        | Type::Packed(_)
                        | Type::Function(_)
                        | Type::Tuple(_)
                        | Type::Struct(_)
                        | Type::MaybeInt
                        | Type::MaybeFloat
                        | Type::MaybeBool => {
                            return self.refuse(value, "An interpolated value other than an `int`, `bool` or `string`");
                        }
                    });
                }
            }
            _ => {
                if self.type_of(body, expression)? != Type::Text {
                    return self.refuse(expression, "A `writeLine` of other than a `string`");
                }
                parts.push(mir::Part::Value(self.expression(body, expression)?));
            }
        }

        Ok(())
    }

    /// The `string` the parts write one after another.
    fn joined(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let mut parts = Vec::new();
        self.text(body, expression, &mut parts)?;

        Ok(mir::Expression::Join(
            parts
                .into_iter()
                .map(|part| match part {
                    mir::Part::Text(text) => mir::Expression::Text(text),
                    mir::Part::Int(value) => mir::Expression::IntToText(Box::new(value)),
                    mir::Part::Value(value) => value,
                })
                .collect(),
        ))
    }

    /// `expression` written where `kind` is expected, which turns an `int` into a `float`.
    fn expression_as(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        kind: Option<Type>,
    ) -> Result<mir::Expression, Unsupported> {
        let any_items = self.any_items.take();
        // A condition lands where each of its two values does.
        if kind == Some(Type::Async)
            && let Expression::Conditional(conditional) = expression.unparenthesized()
            && let Some(then) = conditional.then
        {
            self.any_items.set(any_items);
            let then = self.expression_as(body, then, kind)?;
            self.any_items.set(any_items);
            let otherwise = self.expression_as(body, conditional.r#else, kind)?;
            let condition = self.expression(body, conditional.condition)?;

            return Ok(mir::Expression::Conditional(Box::new(condition), Box::new(then), Box::new(otherwise)));
        }
        // Where a `string` is expected, only a `Map` or a `Set` takes a member, as its key.
        if kind == Some(Type::Text)
            && let Some(key) = self.member_key(body, expression)?
        {
            return Ok(key);
        }
        // A lambda takes and gives what the place it lands in states.
        if let Some(kind @ Type::Function(_)) = kind {
            if matches!(expression.unparenthesized(), Expression::ArrowFunction(_) | Expression::Closure(_)) {
                return self.lambda(body, expression.unparenthesized(), Some(kind));
            }
            if let Expression::Access(Access::Property(access)) = expression.unparenthesized()
                && let ClassLikeMemberSelector::Identifier(name) = &access.property
                && matches!(function_of(kind), Some((_, Some(Type::Async))))
                && let Some(named) = self.named_class(body, access.object)
                && let Some(value) = self.static_reference(body, expression, &named, name.value, true)
            {
                return Ok(value);
            }
            if let Expression::Access(Access::Property(access)) = expression.unparenthesized()
                && let Some(value) = self.method_value(body, expression, access, Some(kind))?
            {
                return Ok(value);
            }
            if let Expression::ConstantAccess(name) = expression.unparenthesized()
                && body.read(name.name.value()).is_some_and(|(_, held)| held != kind)
            {
                return self.refuse(expression, "A function value where one of another type is read");
            }
        }
        // A literal of objects of different classes that lands where a `List` is read is that `List`, not a tuple.
        if kind == Some(Type::List(mir::Element::Counted))
            && let Expression::Array(array) = expression.unparenthesized()
            && array.colon.is_none()
            && matches!(self.type_of(body, expression), Ok(Type::Tuple(_)))
        {
            let mut items = Vec::new();
            for element in array.elements.iter() {
                match element {
                    ArrayElement::Value(value) if self.type_of(body, value.value)? == Type::Object => {
                        items.push((false, value.value));
                    }
                    _ => return self.refuse(expression, "A `List` of values of different types"),
                }
            }

            return self.listed(body, expression, Type::Object, &items);
        }
        // A literal that lands where a tuple is read is that tuple.
        if let Some(kind @ Type::Tuple(_)) = kind
            && let Expression::Array(array) = expression.unparenthesized()
        {
            return self.tupled(body, expression, array, kind);
        }
        // A literal that lands where values of any type are read takes each as one.
        if let Some(kind) = kind
            && let Expression::Array(array) = expression.unparenthesized()
            && (!array.elements.is_empty() || kind == Type::Mixed)
            && let Some(literal) = self.any_literal(body, expression, array, kind)?
        {
            return Ok(literal);
        }
        // An empty literal holds what the place it lands in holds.
        if let Some(Type::Table { text, values }) = kind
            && let Expression::Array(array) = expression.unparenthesized()
            && array.elements.is_empty()
        {
            let key = if text { Type::Text } else { Type::Int };

            return Ok(mir::Expression::Table { key, values, entries: Vec::new() });
        }
        // An empty literal holds what the place it lands in holds.
        if let Some(Type::List(element)) = kind
            && let Expression::Array(array) = expression.unparenthesized()
            && array.elements.is_empty()
            && array.colon.is_none()
        {
            return Ok(mir::Expression::List(element, Vec::new()));
        }
        if let Some(kind) = kind
            && let Expression::Literal(Literal::Null(_)) = expression.unparenthesized()
        {
            return Ok(mir::Expression::Null(kind));
        }
        if kind == Some(Type::Mixed) {
            return self.boxed(body, expression);
        }
        // An `Async` is its own object. A `List` and an object of a class that names `Iterable` give one.
        // The engine declares the loop of `HttpHeaders` an array, and the compiler writes it an `Iterable` already.
        if kind == Some(Type::Async) && !self.calls_native(expression, b"headerEntries") {
            match self.value_of(body, expression) {
                Some(found @ Concrete::List(_)) => {
                    let Concrete::List(element) = &found else {
                        return self.refuse(expression, "A `List` of these values read as an `Iterable`");
                    };
                    if matches!(**element, Concrete::Nullable(_)) {
                        return self.refuse(expression, "A `List` of a `T?` read as an `Iterable`");
                    }
                    let held = body.temporary(found.kind());
                    let list = self.expression(body, expression)?;
                    let Some(made) = body.tables.iterable_of(&found, list, held, any_items) else {
                        return self.refuse(expression, "A `List` of these values read as an `Iterable`");
                    };

                    return Ok(made);
                }
                Some(found @ Concrete::Map(..)) => {
                    let Concrete::Map(key, value) = &found else {
                        return self.refuse(expression, "A `Map` of these values read as an `Iterable`");
                    };
                    if !matches!(key.kind(), Type::Int | Type::Text) || matches!(**value, Concrete::Nullable(_)) {
                        return self.refuse(expression, "A `Map` of these values read as an `Iterable`");
                    }
                    let held = body.temporary(found.kind());
                    let map = self.expression(body, expression)?;
                    let Some(made) = body.tables.iterable_of(&found, map, held, any_items) else {
                        return self.refuse(expression, "A `Map` of these values read as an `Iterable`");
                    };

                    return Ok(made);
                }
                Some(Concrete::Object(_)) => {
                    if let Some((_, source)) = self.iterable(body, expression)? {
                        return Ok(source);
                    }
                }
                _ => {}
            }
        }
        let mut written = self.expression(body, expression)?;
        let Some(kind) = kind else {
            return Ok(written);
        };
        if matches!(kind, Type::Float | Type::MaybeFloat) {
            match self.type_of(body, expression)? {
                Type::Int => written = mir::Expression::IntToFloat(Box::new(written)),
                Type::MaybeInt => return self.refuse(expression, "An `int?` where a `float?` is read"),
                _ => {}
            }
        }
        if kind.is_maybe() && !self.may_be_null(body, expression) {
            written = mir::Expression::Some(Box::new(written));
        }

        Ok(written)
    }

    fn expression(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        if let Some(&(_, held)) = body.captured.iter().find(|(span, _)| *span == expression.span()) {
            return Ok(mir::Expression::Local(held));
        }
        let written = self.unsited(body, expression)?;
        // The operators are what can throw.
        Ok(match expression {
            Expression::Binary(_)
            | Expression::UnaryPrefix(_)
            | Expression::UnaryPostfix(_)
            | Expression::Assignment(_)
            | Expression::Instantiation(_)
            | Expression::ArrayAccess(_) => self.at(expression, written),
            _ if self.checks(expression) => {
                let check = self.comparison_check(body, expression)?.unwrap_or(written);

                self.checking(expression, check)
            }
            _ => written,
        })
    }

    /// Whether the app's code calls a method of `Expect`.
    fn checks(&self, expression: &Expression<'_>) -> bool {
        let Expression::Call(Call::Method(call)) = expression else {
            return false;
        };
        let name = match call.object {
            Expression::ConstantAccess(class)
                if matches!(self.checked.names().binding(&class.name), Some(Binding::Class)) =>
            {
                &class.name
            }
            Expression::Identifier(class) => class,
            _ => return false,
        };

        !self.checked.file().is_standard_library && self.checked.names().get(name).eq_ignore_ascii_case(EXPECT)
    }

    /// `Expect.that(left == right)` of a comparison, as the engine compiles it: `Expectations.compared`, which takes each
    /// operand's source and value, so a failure prints them. Each operand is evaluated once, and a literal passes no
    /// source. None for any other check.
    fn comparison_check(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Expression::Call(Call::Method(call)) = expression else {
            return Ok(None);
        };
        let Some(Argument::Positional(argument)) = call.argument_list.arguments.first() else {
            return Ok(None);
        };
        let Expression::Binary(binary) = argument.value.unparenthesized() else {
            return Ok(None);
        };
        if !binary.operator.is_comparison() {
            return Ok(None);
        }
        let expectations = Instance { class: EXPECTATIONS.to_vec(), arguments: Vec::new() };
        // A library method compiles where it is called, so this asks for it as a call does.
        let compared = self.method_of(body.tables, &expectations, b"compared", Vec::new());
        let Some(compared) = compared.map(|signature| signature.id) else {
            return self.refuse(expression, "A comparison in a check");
        };
        let contents = self.checked.file().contents();
        let text = |span: Span| {
            let range = span.start.offset as usize..span.end.offset as usize;

            mir::Expression::Text(contents.get(range).unwrap_or_default().to_vec())
        };
        let mut assigned = Vec::new();
        for side in [binary.lhs, binary.rhs] {
            if matches!(side.unparenthesized(), Expression::Literal(_)) {
                continue;
            }
            let kind = self.type_of(body, side)?;
            let value = self.expression(body, side)?;
            let held = body.temporary(kind);
            assigned.push(mir::Expression::Assign(held, Box::new(value)));
            body.captured.push((side.span(), held));
        }
        let mut arguments = vec![self.expression(body, argument.value)?];
        for (position, side) in [binary.lhs, binary.rhs].into_iter().enumerate() {
            if position == 1 {
                arguments.push(text(binary.operator.span()));
            }
            arguments.push(if matches!(side.unparenthesized(), Expression::Literal(_)) {
                mir::Expression::Text(Vec::new())
            } else {
                text(side.span())
            });
            arguments.push(self.expression_as(body, side, Some(Type::Mixed))?);
        }
        body.captured.clear();
        let call = mir::Expression::Call(compared, arguments);

        Ok(Some(
            assigned.into_iter().rev().fold(call, |then, first| mir::Expression::Then(Box::new(first), Box::new(then))),
        ))
    }

    /// The check, after the test program keeps its line, which a failure of it reports.
    fn checking(&self, node: &impl HasSpan, check: mir::Expression) -> mir::Expression {
        let file = self.checked.file();
        let line = i64::from(file.line_number(node.span().start.offset) + 1);
        let given = vec![mir::Expression::Text(file.name.to_vec()), mir::Expression::Int(line)];
        let kept = mir::Expression::Runtime("sharp_test_checks", Type::Bool, given);

        mir::Expression::Then(Box::new(kept), Box::new(check))
    }

    fn unsited(&self, body: &mut Body<'_>, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        if let Some(value) = self.pointer_expression(body, expression)? {
            return Ok(value);
        }
        Ok(match expression {
            Expression::Parenthesized(parenthesized) => self.expression(body, parenthesized.expression)?,
            Expression::ArrowFunction(_) | Expression::Closure(_) => self.lambda(body, expression, None)?,
            Expression::Call(Call::Function(call)) => {
                // A local is called by its bare name.
                let held = match call.function.unparenthesized() {
                    Expression::Identifier(name) => body.read(name.value()),
                    Expression::ConstantAccess(name) => body.read(name.name.value()),
                    _ => None,
                };
                let (callee, kind) = match held {
                    Some(held) => held,
                    None => (self.expression(body, call.function)?, self.type_of(body, call.function)?),
                };

                self.called_value(body, expression, callee, kind, &call.argument_list)?
            }
            // A class value is its class's name as PHP writes it. A class with type arguments, and a type that is no
            // class, have another text.
            Expression::TypeOf(type_of) => self.type_of_value(body, expression, type_of)?,
            Expression::Is(test) => {
                if let Some(tested) = self.thrown_test(body, test.value, test.pattern)? {
                    return Ok(tested);
                }
                // An enum with data and a machine hold which case they are, so their own object is tested.
                let union = self.is_of(body, test.value, &[Kind::Union]);
                if self.is_given_as(test.value, test.pattern)? {
                    return self.present(body, expression, test.value, test.pattern);
                }
                let (value, kind) = match self.raw(body, test.value)? {
                    Some(value) => (value, Type::Mixed),
                    None if union
                        && (!self.may_be_null(body, test.value) || self.tests_case(body, test.value, test.pattern)) =>
                    {
                        (self.expression(body, test.value)?, self.type_of(body, test.value)?)
                    }
                    // An object is tested as a value of any type, which holds its class.
                    None if self.tests_class(test.pattern)
                        && self.type_of(body, test.value)? == Type::Object
                        && !self.may_be_null(body, test.value) =>
                    {
                        let object = Box::new(self.expression(body, test.value)?);

                        (mir::Expression::Boxed(Type::Object, object), Type::Mixed)
                    }
                    // A value that holds no null is compared with the value the pattern writes.
                    None if matches!(test.pattern, Pattern::Value(_))
                        && matches!(
                            self.type_of(body, test.value)?,
                            Type::Text | Type::Int | Type::Float | Type::Bool
                        )
                        && !self.may_be_null(body, test.value) =>
                    {
                        (self.expression(body, test.value)?, self.type_of(body, test.value)?)
                    }
                    None => return self.present(body, expression, test.value, test.pattern),
                };
                let held = body.temporary(kind);
                let tested = self.pattern(body, held, test.value, test.pattern)?;
                let assigned = mir::Expression::Assign(held, Box::new(value));

                mir::Expression::Then(Box::new(assigned), Box::new(tested))
            }
            Expression::As(converted) if builtin_of(converted.value).is_some() => {
                self.expression(body, converted.value)?
            }
            Expression::As(converted) => self.converted(body, converted.value, converted.hint)?,
            Expression::Literal(Literal::String(text)) => match text.value {
                Some(value) => mir::Expression::Text(value.to_vec()),
                None => return self.refuse(expression, "A string with no value"),
            },
            Expression::CompositeString(CompositeString::Interpolated(_)) => self.joined(body, expression)?,
            Expression::Literal(Literal::True(_)) => mir::Expression::Bool(true),
            Expression::Literal(Literal::False(_)) => mir::Expression::Bool(false),
            Expression::Literal(Literal::Integer(integer)) => {
                match integer.value.and_then(|value| i64::try_from(value).ok()) {
                    Some(value) => mir::Expression::Int(value),
                    None => return self.refuse(expression, "An integer past the `int` range"),
                }
            }
            Expression::Literal(Literal::Float(float)) => mir::Expression::Float(float.value.into_inner()),
            Expression::ConstantAccess(name) => match self.checked.names().binding(&name.name) {
                Some(Binding::Local(_)) => match body.read(name.name.value()) {
                    Some((read, kind)) => self.narrowed(body, expression, kind, read),
                    None => return self.refuse(expression, "A name that is no local"),
                },
                Some(Binding::This) => match &body.this {
                    Some((local, _)) => mir::Expression::Local(*local),
                    None => return self.refuse(expression, "This `this`"),
                },
                Some(Binding::Field) => {
                    let (object, class, index, kind) = self.own_field(body, expression)?;
                    self.narrowed(body, expression, kind, mir::Expression::Field(Box::new(object), class, index))
                }
                _ => return self.refuse(expression, "A name that is no local"),
            },
            Expression::Access(Access::Property(access)) if self.chains(body, access.object) => {
                self.safe_property(body, expression, access.object, &access.property)?
            }
            // A C number or string type of `Sharp.Interop` is held as the value it holds, which `value` reads as it is.
            Expression::Access(Access::Property(access))
                if matches!(&access.property, ClassLikeMemberSelector::Identifier(name) if name.value == b"value")
                    && self
                        .checked
                        .types()
                        .expression_type(access.object)
                        .get_single_named_object()
                        .is_some_and(|object| c_backing(object.name.as_bytes()).is_some()) =>
            {
                self.expression(body, access.object)?
            }
            Expression::Access(Access::Property(access)) => {
                if names_global(access.object)
                    && let ClassLikeMemberSelector::Identifier(name) = &access.property
                    && let Some(value) = builtins::constant(name.value)
                {
                    return Ok(value);
                }
                let on_self = matches!(access.object, Expression::Self_(_));
                if on_self
                    && let ClassLikeMemberSelector::Identifier(name) = &access.property
                    && let Some(named) = self.named_class(body, access.object)
                    && let Some(value) = constants::late_constant(&body.tables.templates, &named.class, name.value)
                {
                    return Ok(value);
                }
                if let ClassLikeMemberSelector::Identifier(name) = &access.property
                    && !on_self
                {
                    if self.names_mode(access.object) {
                        return self.rounding_mode(expression, name.value);
                    }
                    if self.holds_number(access.object) {
                        return self.number_member(body, expression, access.object, name.value, None);
                    }
                }
                if !on_self
                    && let Some(value) = self.computed(body, expression, access.object, &access.property, None)?
                {
                    return Ok(value);
                }
                if !on_self && let Some(value) = self.contains_value(body, access)? {
                    return Ok(value);
                }
                if let ClassLikeMemberSelector::Identifier(name) = &access.property
                    && let Some(named) = self.named_class(body, access.object)
                    && let Some(value) = self.static_reference(body, expression, &named, name.value, false)
                {
                    return Ok(value);
                }
                if let Some(value) = self.built_constant(body, expression, access)? {
                    return Ok(value);
                }
                if let Some(value) = self.method_value(body, expression, access, None)? {
                    return Ok(value);
                }
                let value = self.case(body, expression, access).or_else(|| match self.static_field(body, access) {
                    // The checker may know what a static holds here, which another write can change.
                    Some(_) => None,
                    None => self.constant(body, expression, access),
                });
                if value.is_none()
                    && let Some(read) = self.plain_property(body, expression, access)?
                {
                    return Ok(read);
                }
                match value {
                    Some(found) => found,
                    None => {
                        let (object, class, index, kind) = self.field(body, access)?;
                        self.narrowed(body, expression, kind, mir::Expression::Field(Box::new(object), class, index))
                    }
                }
            }
            Expression::Instantiation(instantiation) => {
                // A `new Self` in a method that runs for a class below its own makes that class.
                let late = match instantiation.class {
                    Expression::Self_(_) => self.late_self.borrow().clone(),
                    _ => None,
                };
                if let Some(named) = &instantiation.constructor {
                    let made = late.or_else(|| self.class_of(body, expression));

                    return self.new_named(body, expression, instantiation, made, named.name.value);
                }
                if self.holds_number(expression) {
                    return self.new_number(body, expression, instantiation.argument_list.as_ref());
                }
                if let Expression::Parenthesized(value) = instantiation.class {
                    return self.new_of_value(body, expression, value.expression, instantiation);
                }
                if self.is_weak_map(expression) {
                    return Ok(mir::Expression::Runtime("sharp_weak_map", Type::Object, Vec::new()));
                }
                // A `new Map<K, V>()` or `new Set<T>()` with no values is the empty one.
                if let Some(empty) = self.new_empty(body, expression, instantiation)? {
                    return Ok(empty);
                }
                let sharps = |instance: Instance| exception_of(&instance.class).is_some();
                if self.class_of(body, expression).is_some_and(sharps) {
                    return self.thrown(body, expression);
                }
                let found = late.or_else(|| self.class_of(body, expression)).and_then(|instance| {
                    let class = self.info(body.tables, &instance)?;
                    let constructor = self.method_of(body.tables, &instance, CONSTRUCTOR, Vec::new())?;

                    Some((class.id, constructor))
                });
                let Some((class, constructor)) = found else {
                    if let Some(made) = self.plain_new(body, expression, instantiation)? {
                        return Ok(made);
                    }
                    return self.refuse(expression, "A `new` of other than a class of the program");
                };
                let values = match &instantiation.argument_list {
                    Some(arguments) => self.arguments(
                        body,
                        expression,
                        arguments,
                        &constructor.parameters,
                        constructor.variadic,
                        &constructor.optional,
                    )?,
                    None if constructor.parameters.is_empty() => Vec::new(),
                    None => return self.refuse(expression, "A call that leaves arguments out"),
                };
                let new = mir::Expression::New(class, constructor.id, values);
                let made = match &instantiation.initializer {
                    Some(initializer) => self.initialize(body, expression, new, initializer.values.iter())?,
                    None => new,
                };
                self.set_built(body, expression, made, true)
            }
            Expression::With(with) => {
                let class = self.class_of(body, with.object).and_then(|instance| self.info(body.tables, &instance));
                let Some(class) = class else {
                    return self.refuse(expression, "A `with` of other than a class or a struct of the program");
                };
                let copy = mir::Expression::Copy(class.id, Box::new(self.expression(body, with.object)?));
                // A copy is a new object being built, which computes each `lazy` property again.
                let copy = self.set_built(body, expression, copy, false);
                let copy = self.forget_lazy(body, expression, copy);
                let made = self.initialize(body, expression, copy, with.initializer.values.iter())?;
                self.set_built(body, expression, made, true)
            }
            Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::NullCoalesce(_)) => {
                self.coalesce(body, expression, binary.lhs, binary.rhs)?
            }
            Expression::Binary(binary) if compares_null(binary).is_some() => {
                let Some((value, negated)) = compares_null(binary) else {
                    return self.refuse(expression, "This operator");
                };
                let mut tested = self.expression(body, value)?;
                if !self.may_be_null(body, value) && self.type_of(body, value)?.maybe().is_maybe() {
                    tested = mir::Expression::Some(Box::new(tested));
                }
                let tested = mir::Expression::IsNull(Box::new(tested));
                if negated { mir::Expression::Unary(mir::Unary::Not, Box::new(tested)) } else { tested }
            }
            Expression::Binary(binary) if self.declared_call(body, expression, &[binary.lhs, binary.rhs]).is_some() => {
                self.operator_call(body, expression, binary)?
            }
            Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Await(_)) => {
                self.awaited(body, expression, unary.operand)?
            }
            Expression::UnaryPrefix(unary) if self.declared_call(body, expression, &[unary.operand]).is_some() => {
                let Some((function, parameters, _)) = self.declared_call(body, expression, &[unary.operand]) else {
                    return self.refuse(expression, "This operator");
                };
                let operand = self.expression_as(body, unary.operand, parameters.first().copied())?;
                mir::Expression::Call(function, vec![operand])
            }
            Expression::Binary(binary) => {
                let lhs = self.expression(body, binary.lhs)?;
                let rhs = self.expression(body, binary.rhs)?;
                match binary.operator {
                    BinaryOperator::And(_) => mir::Expression::And(Box::new(lhs), Box::new(rhs)),
                    BinaryOperator::Or(_) => mir::Expression::Or(Box::new(lhs), Box::new(rhs)),
                    // A function that gives `false` in place of an array on PHP's engine gives a `List` that is never it.
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if matches!(binary.rhs, Expression::Literal(Literal::False(_)))
                            && matches!(&lhs, mir::Expression::Local(held)
                                if matches!(body.locals.get(held.0), Some(Type::List(_)))) =>
                    {
                        let differs = matches!(operator, BinaryOperator::NotEqual(_));

                        mir::Expression::Then(Box::new(lhs), Box::new(mir::Expression::Bool(differs)))
                    }
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if self.compares_with_written_list(body, binary.lhs, binary.rhs) =>
                    {
                        let list = Some(Type::List(mir::Element::Mixed));
                        let sides = vec![
                            self.expression_as(body, binary.lhs, list)?,
                            self.expression_as(body, binary.rhs, list)?,
                        ];
                        let equal = mir::Expression::Runtime("sharp_any_list_equals", Type::Bool, sides);
                        match operator {
                            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                            _ => equal,
                        }
                    }
                    // `===` on a value of any type asks whether both are one value of one type, or one object.
                    operator @ (BinaryOperator::Identical(_) | BinaryOperator::NotIdentical(_))
                        if self.type_of(body, binary.lhs)? == Type::Mixed
                            || self.type_of(body, binary.rhs)? == Type::Mixed =>
                    {
                        let sides = vec![
                            self.expression_as(body, binary.lhs, Some(Type::Mixed))?,
                            self.expression_as(body, binary.rhs, Some(Type::Mixed))?,
                        ];
                        let same = mir::Expression::Runtime("sharp_any_identical", Type::Bool, sides);
                        match operator {
                            BinaryOperator::NotIdentical(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(same)),
                            _ => same,
                        }
                    }
                    // A struct and a value of any type are equal when that value holds an equal one of the struct.
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if self.compares_any_with_object(body, binary.lhs, binary.rhs)? =>
                    {
                        let negated = matches!(operator, BinaryOperator::NotEqual(_));
                        let equal = self.any_equals_object(body, expression, [(binary.lhs, lhs), (binary.rhs, rhs)])?;
                        if negated { mir::Expression::Unary(mir::Unary::Not, Box::new(equal)) } else { equal }
                    }
                    // A union's value and one of its types are compared as two values of any type.
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if (self.type_of(body, binary.lhs)? == Type::Mixed)
                            != (self.type_of(body, binary.rhs)? == Type::Mixed) =>
                    {
                        let sides = vec![
                            self.expression_as(body, binary.lhs, Some(Type::Mixed))?,
                            self.expression_as(body, binary.rhs, Some(Type::Mixed))?,
                        ];
                        let equal = mir::Expression::Runtime("sharp_any_equals", Type::Bool, sides);
                        match operator {
                            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                            _ => equal,
                        }
                    }
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if self.compares_by_value(body, binary.lhs, binary.rhs) =>
                    {
                        let side = |side: &Expression<'_>| match self
                            .concrete(self.checked.types().expression_type(side), body.arguments)
                        {
                            Some(Concrete::Nullable(held)) => Some((*held, true)),
                            found => found.map(|found| (found, false)),
                        };
                        let written = |side: &Expression<'_>| matches!(side.unparenthesized(), Expression::Array(_));
                        let (mut lhs, mut rhs) = (lhs, rhs);
                        let compared = match (side(binary.lhs), side(binary.rhs)) {
                            (Some((left, maybe)), Some((right, other))) if left == right => {
                                Some(if maybe || other { nullable(left) } else { left })
                            }
                            // A list written beside a `Set` is a `Set`.
                            (Some((set @ Concrete::Set(_), false)), _) if written(binary.rhs) => {
                                rhs = self.expression_as(body, binary.rhs, Some(set.kind()))?;
                                Some(set)
                            }
                            (_, Some((set @ Concrete::Set(_), false))) if written(binary.lhs) => {
                                lhs = self.expression_as(body, binary.lhs, Some(set.kind()))?;
                                Some(set)
                            }
                            _ => None,
                        };
                        let Some(function) = compared.and_then(|compared| body.tables.equality_of(&compared)) else {
                            return self.refuse(expression, "An `==` of these two values");
                        };
                        let equal = mir::Expression::Call(function, vec![lhs, rhs]);
                        match operator {
                            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                            _ => equal,
                        }
                    }
                    operator @ (BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_))
                        if self.type_of(body, binary.lhs)? == Type::Object
                            && (!self.is_enum(body, binary.lhs) || self.has_equality(body, binary.lhs))
                            && !self.holds_plain_cases(body, binary.lhs) =>
                    {
                        if self.may_be_null(body, binary.lhs) || self.may_be_null(body, binary.rhs) {
                            return self.refuse(expression, "An `==` of a struct that may be null");
                        }
                        if let Some(function) = self.case_equality(body, binary.lhs, binary.rhs) {
                            let equal = mir::Expression::Call(function, vec![lhs, rhs]);

                            return Ok(match operator {
                                BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                                _ => equal,
                            });
                        }
                        // An interface's `==` takes a value of each class that has the interface.
                        let of_interface = [binary.lhs, binary.rhs]
                            .into_iter()
                            .filter_map(|side| self.class_of(body, side))
                            .find(|instance| body.tables.interfaces.contains_key(&instance.class));
                        let instance = self
                            .class_of(body, binary.lhs)
                            .filter(|instance| self.class_of(body, binary.rhs).as_ref() == Some(instance));
                        let instance = of_interface
                            .clone()
                            .filter(|instance| body.tables.equalities.contains_key(instance))
                            .or(instance);
                        let compared = of_interface.filter(|held| !body.tables.equalities.contains_key(held));
                        if compared.is_some_and(|held| body.tables.compared_by_class(&held)) {
                            let equal = mir::Expression::Runtime("sharp_object_equals", Type::Bool, vec![lhs, rhs]);

                            return Ok(match operator {
                                BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                                _ => equal,
                            });
                        }
                        // A struct the program does not hold yet has its `==` once it does.
                        let function = instance.and_then(|instance| match body.tables.equalities.get(&instance) {
                            Some(function) => Some(*function),
                            None => (!body.tables.classes.contains_key(&instance))
                                .then(|| self.info(body.tables, &instance))
                                .flatten()
                                .map(|_| mir::FunctionId(0)),
                        });
                        let Some(function) = function else {
                            return self.refuse(expression, "An `==` of other than two values of one struct");
                        };
                        let equal = mir::Expression::Call(function, vec![lhs, rhs]);
                        match operator {
                            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(equal)),
                            _ => equal,
                        }
                    }
                    BinaryOperator::Exponentiation(_) if matches!(self.type_of(body, expression), Ok(Type::Float)) => {
                        let float = |side: mir::Expression, of: &Expression<'_>| -> Result<_, Unsupported> {
                            Ok(match self.type_of(body, of)? {
                                Type::Int => mir::Expression::IntToFloat(Box::new(side)),
                                _ => side,
                            })
                        };
                        let sides = vec![float(lhs, binary.lhs)?, float(rhs, binary.rhs)?];
                        mir::Expression::Runtime("sharp_pow", Type::Float, sides)
                    }
                    operator => {
                        let Some(operator) = operator_of(operator) else {
                            return self.refuse(expression, "This operator");
                        };
                        let mut sides = (self.type_of(body, binary.lhs)?, self.type_of(body, binary.rhs)?);
                        let (mut lhs, mut rhs) = (lhs, rhs);
                        // A `==` of a `T?` and a `T` compares them as two `T?`s.
                        if matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual) {
                            if sides.0.is_maybe() && !sides.1.is_maybe() && sides.0 == sides.1.maybe() {
                                rhs = mir::Expression::Some(Box::new(rhs));
                                sides.1 = sides.0;
                            } else if sides.1.is_maybe() && !sides.0.is_maybe() && sides.1 == sides.0.maybe() {
                                lhs = mir::Expression::Some(Box::new(lhs));
                                sides.0 = sides.1;
                            }
                        }
                        self.binary(expression, operator, sides, lhs, rhs)?
                    }
                }
            }
            Expression::UnaryPrefix(unary) => match &unary.operator {
                UnaryPrefixOperator::PreIncrement(_) => {
                    let (written, kind) = self.step(body, unary.operand, mir::Binary::Add, false)?;
                    self.narrowed(body, expression, kind, written)
                }
                UnaryPrefixOperator::PreDecrement(_) => {
                    let (written, kind) = self.step(body, unary.operand, mir::Binary::Subtract, false)?;
                    self.narrowed(body, expression, kind, written)
                }
                UnaryPrefixOperator::Plus(_) => self.expression(body, unary.operand)?,
                operator => {
                    let operand = Box::new(self.expression(body, unary.operand)?);
                    let kind = self.type_of(body, unary.operand)?;
                    match (operator, kind) {
                        (UnaryPrefixOperator::Negation(_), Type::Int) => {
                            mir::Expression::Unary(mir::Unary::NegateInt, operand)
                        }
                        (UnaryPrefixOperator::Negation(_), Type::Float) => {
                            mir::Expression::Unary(mir::Unary::NegateFloat, operand)
                        }
                        (UnaryPrefixOperator::Not(_), Type::Bool) => mir::Expression::Unary(mir::Unary::Not, operand),
                        (UnaryPrefixOperator::BitwiseNot(_), Type::Int) => {
                            mir::Expression::Unary(mir::Unary::BitwiseNot, operand)
                        }
                        (UnaryPrefixOperator::IntCast(..), Type::Float) => mir::Expression::FloatToInt(operand),
                        (UnaryPrefixOperator::IntCast(..), Type::Int) => *operand,
                        (UnaryPrefixOperator::FloatCast(..), Type::Int) => mir::Expression::IntToFloat(operand),
                        (UnaryPrefixOperator::FloatCast(..), Type::Float) => *operand,
                        (UnaryPrefixOperator::StringCast(..), Type::Int) => mir::Expression::IntToText(operand),
                        (UnaryPrefixOperator::StringCast(..), Type::Text) => *operand,
                        _ => return self.refuse(expression, "This operator"),
                    }
                }
            },
            Expression::UnaryPostfix(unary) => {
                let operator = match unary.operator {
                    UnaryPostfixOperator::PostIncrement(_) => mir::Binary::Add,
                    UnaryPostfixOperator::PostDecrement(_) => mir::Binary::Subtract,
                };
                match self.step(body, unary.operand, operator, true)? {
                    (mir::Expression::Assign(local, value), kind) => {
                        self.narrowed(body, expression, kind, mir::Expression::Replace(local, value))
                    }
                    (written, kind) => self.narrowed(body, expression, kind, written),
                }
            }
            Expression::Assignment(assignment) => {
                let operator = operator_of_assignment(&assignment.operator);
                let coalesces = matches!(assignment.operator, AssignmentOperator::Coalesce(_));
                if operator.is_none() && !coalesces && !assignment.operator.is_assign() {
                    return self.refuse(expression, "This assignment");
                }
                let (target, kind, read) = self.target(body, assignment.lhs)?;
                // `??=` writes only where its target holds null, and gives what the target then holds.
                if coalesces {
                    // The read comes first, so the object of a property is worked out before it.
                    let (first, target) = match target {
                        Target::Local(local) => (None, Target::Local(local)),
                        Target::Field(mir::Expression::Assign(kept, object), class, index) => {
                            let target = Target::Field(mir::Expression::Local(kept), class, index);

                            (Some(mir::Expression::Assign(kept, object)), target)
                        }
                        Target::Field(object @ mir::Expression::Local(_), class, index) => {
                            (None, Target::Field(object, class, index))
                        }
                        _ => return self.refuse(expression, "A `??=` of other than a local or a property"),
                    };
                    let value = self.expression_as(body, assignment.rhs, Some(kind))?;
                    let mut held = mir::Expression::Conditional(
                        Box::new(mir::Expression::IsNull(Box::new(read.clone()))),
                        Box::new(write(target, value)),
                        Box::new(read),
                    );
                    if let Some(first) = first {
                        held = mir::Expression::Then(Box::new(first), Box::new(held));
                    }

                    return Ok(self.narrowed(body, expression, kind, held));
                }
                // Nothing reads the local that keeps the object, but for the write itself.
                let target = match target {
                    Target::Field(mir::Expression::Assign(_, object), class, index) if operator.is_none() => {
                        Target::Field(*object, class, index)
                    }
                    target => target,
                };
                let mut first = None;
                let locked = Self::statics_written(body, &target);
                let value = match operator {
                    None => self.expression_as(body, assignment.rhs, Some(kind))?,
                    // `total += price` runs the `+` that a class declares, as `total = total + price` does.
                    Some(_)
                        if let Some((function, parameters, _)) =
                            self.declared_call(body, expression, &[assignment.lhs, assignment.rhs]) =>
                    {
                        if self.may_be_null(body, assignment.lhs) || self.may_be_null(body, assignment.rhs) {
                            return self.refuse(expression, "An operator on a value that may be null");
                        }
                        let rhs = self.expression_as(body, assignment.rhs, parameters.get(1).copied())?;

                        mir::Expression::Call(function, vec![read, rhs])
                    }
                    Some(operator) => {
                        let mut rhs = self.expression(body, assignment.rhs)?;
                        let sides = (self.type_of(body, assignment.lhs)?, self.type_of(body, assignment.rhs)?);
                        // The right side runs before the statics lock, which is held over no code of the program.
                        if locked.is_some() {
                            let held = body.temporary(sides.1);
                            first = Some(mir::Expression::Assign(held, Box::new(rhs)));
                            rhs = mir::Expression::Local(held);
                        }
                        let read = self.narrowed(body, assignment.lhs, kind, read);
                        let value = self.binary(expression, operator, sides, read, rhs)?;
                        if kind.is_maybe() { mir::Expression::Some(Box::new(value)) } else { value }
                    }
                };
                let mut written = write(target, value);
                if let (Some((object, class)), Some(_)) = (locked, operator) {
                    written = mir::Expression::Locked(Box::new(object), class, Box::new(written));
                }
                if let Some(first) = first {
                    written = mir::Expression::Then(Box::new(first), Box::new(written));
                }
                self.narrowed(body, expression, kind, written)
            }
            Expression::Conditional(conditional) if self.never_holds(body, conditional.condition) => {
                let kind = self.type_of(body, conditional.r#else)?;
                self.branch(body, conditional.r#else, kind)?
            }
            Expression::Conditional(conditional) => {
                let Some(then) = conditional.then else {
                    return self.refuse(expression, "A `?:`");
                };
                let kind = self.type_of(body, expression)?;
                mir::Expression::Conditional(
                    Box::new(self.expression(body, conditional.condition)?),
                    Box::new(self.branch(body, then, kind)?),
                    Box::new(self.branch(body, conditional.r#else, kind)?),
                )
            }
            Expression::Array(array) if matches!(self.type_of(body, expression), Ok(Type::Tuple(_))) => {
                let kind = self.type_of(body, expression)?;
                self.tupled(body, expression, array, kind)?
            }
            Expression::Array(array) if self.table_of(body, expression)?.is_some() => {
                self.table_literal(body, expression, array)?
            }
            Expression::NameOf(name_of) => mir::Expression::Text(name_of.named().to_vec()),
            Expression::Array(array) if array.colon.is_none() => {
                let element = self.element_of(body, expression)?;
                let mut items = Vec::new();
                for value in array.elements.iter() {
                    items.push(match value {
                        ArrayElement::Value(value) => (false, value.value),
                        ArrayElement::Variadic(value) => (true, value.value),
                        _ => return self.refuse(expression, "A literal that has keys or holes"),
                    });
                }
                self.listed(body, expression, element, &items)?
            }
            Expression::ArrayAccess(access) if let Some(read) = self.accessor_read(access) => {
                self.accessor_of(body, read)?
            }
            Expression::ArrayAccess(access) if let Some((read_on, method, fact)) = self.method_facts(access) => {
                self.method_fact(body, read_on, method, fact)?
            }
            Expression::ArrayAccess(access) if matches!(self.type_of(body, access.array), Ok(Type::Tuple(_))) => {
                let elements = tuple_of(self.type_of(body, access.array)?).unwrap_or_default();
                let index = match access.index.unparenthesized() {
                    Expression::Literal(Literal::Integer(index)) => index.value.and_then(|at| usize::try_from(at).ok()),
                    _ => None,
                };
                let Some((index, kind)) = index.and_then(|index| Some((index, *elements.get(index)?))) else {
                    return self.refuse(expression, "A tuple's element at an index that is no literal");
                };
                let tuple = self.expression(body, access.array)?;
                let class = self.tuple_class(body, &elements);
                self.narrowed(body, expression, kind, mir::Expression::Field(Box::new(tuple), class, index))
            }
            Expression::ArrayAccess(access) if self.table_of(body, access.array)?.is_some() => {
                let Some((key, Some(value))) = self.table_of(body, access.array)? else {
                    return self.refuse(expression, "A read of a `Set` by index");
                };
                let map = self.expression(body, access.array)?;
                let index = self.expression_as(body, access.index, Some(key))?;
                mir::Expression::Lookup(Box::new(map), Box::new(index), key, value)
            }
            Expression::ArrayAccess(access) if self.class_of(body, access.array).is_some() => {
                let Some(instance) = self.class_of(body, access.array) else {
                    return self.refuse(expression, "A read of this index");
                };
                self.indexed(body, expression, access, &instance)?
            }
            // A `string`'s index gives the byte there, as the engine reads it.
            Expression::ArrayAccess(access) if matches!(self.type_of(body, access.array), Ok(Type::Text)) => {
                let text = self.expression_as(body, access.array, Some(Type::Mixed))?;
                let index = self.expression_as(body, access.index, Some(Type::Mixed))?;
                let read = mir::Expression::Runtime("sharp_offset_get", Type::Mixed, vec![text, index]);

                mir::Expression::Unboxed(Type::Text, Box::new(read))
            }
            Expression::ArrayAccess(access) => {
                let element = self.element_of(body, access.array)?;
                let list = self.expression(body, access.array)?;
                let index = self.expression(body, access.index)?;
                let read = mir::Expression::Index(Box::new(list), Box::new(index), element);

                self.narrowed(body, expression, element, read)
            }
            Expression::PatternMatch(found) => self.matched(body, expression, found)?,
            Expression::Propagate(propagate) => self.propagated(body, expression, propagate.value)?,
            Expression::Call(Call::NullSafeMethod(call)) => self.safe_call(body, expression, call.object)?,
            Expression::Call(Call::NullSafeFunction(call)) => {
                let (tested, held) = self.tested(body, call.function)?;
                let kind = self.type_of(body, call.function)?;
                let callee = mir::Expression::Local(held);
                let value = self.called_value(body, expression, callee, kind, &call.argument_list)?;

                self.unless_null(body, expression, tested, value)?
            }
            // A `.` after a `?.` goes on only where the chain so far is not null, as `?.` does.
            Expression::Call(Call::Method(call)) if self.chains(body, call.object) => {
                self.safe_call(body, expression, call.object)?
            }
            Expression::Call(_) => self.call(body, expression, None)?,
            Expression::Access(Access::NullSafeProperty(access)) => {
                self.safe_property(body, expression, access.object, &access.property)?
            }
            _ => return self.refuse(expression, "This expression"),
        })
    }

    /// The `match` as a chain: each arm tests the subject, and the first that takes it gives the value.
    fn matched(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        found: &PatternMatch<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = self.type_of(body, expression)?;
        let (held, value, arms, last) = self.arms(body, found)?;
        let mut chain = None;
        for (test, arm) in arms.into_iter().rev() {
            body.scopes.push(HashMap::default());
            let (test, scope) = self.tested_arm(body, held, found, &test)?;
            body.scopes.push(scope);
            let PatternMatchArmBody::Expression(result) = arm else {
                return self.refuse(expression, "A block in a `match` that gives a value");
            };
            let result = self.branch(body, result, kind)?;
            body.scopes.pop();
            chain = Some(match chain {
                Some(rest) => mir::Expression::Conditional(Box::new(test), Box::new(result), Box::new(rest)),
                None if last => mir::Expression::Then(Box::new(test), Box::new(result)),
                None => return self.refuse(expression, "A `match` whose arms may all miss"),
            });
        }
        let Some(chain) = chain else {
            return self.refuse(expression, "An empty `match`");
        };

        Ok(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(value))), Box::new(chain)))
    }

    /// The `match` that starts a statement, as a chain of `if`s.
    fn match_statement(
        &self,
        body: &mut Body<'_>,
        found: &PatternMatch<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let (held, value, arms, last) = self.arms(body, found)?;
        let mut chain: Option<Vec<mir::Statement>> = None;
        for (test, arm) in arms.into_iter().rev() {
            body.scopes.push(HashMap::default());
            let (test, scope) = self.tested_arm(body, held, found, &test)?;
            body.scopes.push(scope);
            let statements = match arm {
                PatternMatchArmBody::Expression(result) => vec![self.effect(body, result)?],
                PatternMatchArmBody::Block(block) => self.statements(body, block.statements.as_slice())?,
            };
            body.scopes.pop();
            chain = Some(match chain {
                Some(rest) => vec![mir::Statement::If { condition: test, then: statements, otherwise: rest }],
                None if last => [vec![mir::Statement::Evaluate(test)], statements].concat(),
                None => return self.refuse(found.expression, "A `match` whose arms may all miss"),
            });
        }
        written.push(mir::Statement::Set(held, value));
        written.extend(chain.unwrap_or_default());

        Ok(())
    }

    /// The local that holds the subject, its value, each arm's pattern with its guard and body, a default last, and
    /// whether the last arm takes whatever reaches it.
    #[allow(clippy::type_complexity)]
    fn arms<'arm>(
        &self,
        body: &mut Body<'_>,
        found: &'arm PatternMatch<'arm>,
    ) -> Result<(mir::Local, mir::Expression, Vec<(Tested<'arm>, &'arm PatternMatchArmBody<'arm>)>, bool), Unsupported>
    {
        // An `Any` may hold null, which its arms take as any other value.
        let (value, kind) = match self.raw(body, found.expression)? {
            Some(value) => (value, Type::Mixed),
            None if self.may_be_null(body, found.expression)
                && self.type_of(body, found.expression)? != Type::Object
                && !self.is_of(body, found.expression, &[Kind::Enum, Kind::Union]) =>
            {
                return self.refuse(found.expression, "A `match` on a value that may be null");
            }
            None => (self.expression(body, found.expression)?, self.type_of(body, found.expression)?),
        };
        let held = body.temporary(kind);
        let mut arms = Vec::new();
        let mut default = None;
        for arm in &found.arms {
            match arm {
                PatternMatchArm::Pattern(arm) => arms.push((Some((arm.pattern, arm.guard.as_ref())), &arm.body)),
                PatternMatchArm::Default(arm) => default = Some((None, &arm.body)),
            }
        }
        // With no default, the checker proved the arms cover every case of an enum and every member of an object's
        // type, so the last one is taken when those before it are not.
        let covered = (kind == Type::Object || self.is_of(body, found.expression, &[Kind::Enum, Kind::Union]))
            && arms.last().is_some_and(|(tested, _)| matches!(tested, Some((_, None))));
        let last = default.is_some() || covered;
        arms.extend(default);

        Ok((held, value, arms, last))
    }

    /// The test of an arm, and the names its pattern declares, which its body reads.
    fn tested_arm(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        found: &PatternMatch<'_>,
        tested: &Tested<'_>,
    ) -> Result<(mir::Expression, HashMap<Vec<u8>, mir::Local>), Unsupported> {
        let mut test = match tested {
            Some((pattern, _)) => self.pattern(body, held, found.expression, pattern)?,
            None => mir::Expression::Bool(true),
        };
        if let Some((_, Some(guard))) = tested {
            let condition = self.expression(body, guard.condition)?;
            test = mir::Expression::And(Box::new(test), Box::new(condition));
        }

        Ok((test, body.scopes.pop().unwrap_or_default()))
    }

    /// `value is T name` of an exception, which the exception's tag answers, or none for any other value.
    fn thrown_test(
        &self,
        body: &mut Body<'_>,
        value: &Expression<'_>,
        pattern: &Pattern<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Pattern::Type(TypePattern { hint, fields: None, properties: None, variable }) = pattern else {
            return Ok(None);
        };
        let tables = body.tables;
        if !matches!(hint, Hint::Identifier(_))
            || !self.class_of(body, value).is_some_and(|instance| Self::is_exception(tables, &instance))
        {
            return Ok(None);
        }
        let mut plain = Vec::new();
        let tags = self.caught(tables, hint, &mut plain)?;
        // A class of plain PHP has no tags yet, so the object is asked.
        if !plain.is_empty() {
            return Ok(None);
        }
        let held = body.temporary(Type::Object);
        let assigned = mir::Expression::Assign(held, Box::new(self.expression(body, value)?));
        let read = Box::new(mir::Expression::Local(held));
        // Every exception is a `Throwable`, so only null is none.
        let test = if tags.is_empty() {
            mir::Expression::Unary(mir::Unary::Not, Box::new(mir::Expression::IsNull(read)))
        } else {
            mir::Expression::ThrownIs(tags, read)
        };
        if let Some(variable) = variable
            && let Some(scope) = body.scopes.last_mut()
        {
            scope.insert(variable.value.to_vec(), held);
        }

        Ok(Some(mir::Expression::Then(Box::new(assigned), Box::new(test))))
    }

    /// Whether the pattern tests for a class by its name.
    fn tests_class(&self, pattern: &Pattern<'_>) -> bool {
        let Pattern::Type(TypePattern { hint, fields: None, properties: None, .. }) = pattern else {
            return false;
        };
        match hint {
            Hint::Identifier(name) => self.checked.names().resolve(name).is_some(),
            // A type with type arguments names a class, an interface or a collection.
            Hint::Generic(_) => true,
            _ => false,
        }
    }

    /// Whether the pattern asks for a case of the enum with data that the value may be.
    fn tests_case(&self, body: &Body<'_>, value: &Expression<'_>, pattern: &Pattern<'_>) -> bool {
        match pattern {
            Pattern::Parenthesized(inner) => self.tests_case(body, value, inner.pattern),
            Pattern::Not(not) => self.tests_case(body, value, not.pattern),
            Pattern::Type(TypePattern { hint, properties: None, .. }) => {
                self.class_of(body, value).is_some_and(|instance| self.names_case_of(hint, &Concrete::Object(instance)))
            }
            Pattern::Value(Expression::Access(Access::Property(access))) => {
                self.case_named(body, value, access).is_some()
            }
            _ => false,
        }
    }

    /// Whether the value is of an enum of the kind.
    fn is_of(&self, body: &Body<'_>, value: &Expression<'_>, kinds: &[Kind]) -> bool {
        self.class_of(body, value).is_some_and(|instance| {
            body.tables.templates.get(&instance.class).is_some_and(|template| kinds.contains(&template.kind))
        })
    }

    /// `test`, which reads the enum with data that `held` holds, for a subject that may also be null.
    fn where_there(
        &self,
        body: &Body<'_>,
        held: mir::Local,
        subject: &Expression<'_>,
        test: mir::Expression,
    ) -> mir::Expression {
        if !self.may_be_null(body, subject) {
            return test;
        }
        let missing = mir::Expression::IsNull(Box::new(mir::Expression::Local(held)));
        let is_there = mir::Expression::Unary(mir::Unary::Not, Box::new(missing));

        mir::Expression::And(Box::new(is_there), Box::new(test))
    }

    /// Whether `value is List<string>` asks for what a native function gives, or else null.
    fn is_given_as(&self, value: &Expression<'_>, pattern: &Pattern<'_>) -> Result<bool, Unsupported> {
        let texts = Type::List(mir::Element::Counted);
        let Pattern::Type(TypePattern { hint, fields: None, properties: None, .. }) = pattern else {
            return Ok(false);
        };
        if builtin_of(value).is_none_or(|builtin| builtin.returns != texts) {
            return Ok(false);
        }

        Ok(self.written(hint, &[])?.with(&[]) == Some(Concrete::List(Box::new(Concrete::Value(Type::Text)))))
    }

    /// `value is T name`, for a `value` of the type `T?`: whether it holds a value, which `name` then holds.
    fn present(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        value: &Expression<'_>,
        pattern: &Pattern<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        // A name holds what its value gave, such as the null a PHP function's `false` is, which the checker's type of
        // it leaves out.
        let local = match value.unparenthesized() {
            Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name), Some(Binding::Local(_))) =>
            {
                body.read(name.name.value())
            }
            _ => None,
        };
        // Its read is taken as it is held, since a read of the name drops the null the checker sees none of.
        let (read, kind) = match local {
            Some((read, kind)) => (Some(read), kind),
            None => (None, self.type_of(body, value)?),
        };
        let (negated, inner) = match pattern {
            Pattern::Not(not) => (true, not.pattern),
            other => (false, other),
        };
        if matches!(inner, Pattern::Value(Expression::Literal(Literal::Null(_))))
            && (kind.is_maybe() || kind.is_counted() && self.may_be_null(body, value))
        {
            let test = mir::Expression::IsNull(Box::new(self.expression(body, value)?));

            return Ok(if negated { mir::Expression::Unary(mir::Unary::Not, Box::new(test)) } else { test });
        }
        let Pattern::Type(TypePattern { hint, fields: None, properties: None, variable }) = inner else {
            return self.refuse(expression, "An `is` of other than an `Any`");
        };
        // An `Iterable` made of a `List` or a `Map` is asked as the one it was made of, and any other is none of them.
        if kind == Type::Async && !self.may_be_null(body, value) {
            let origin = body.temporary(Type::Object);
            let held = body.temporary(Type::Mixed);
            let source = self.expression(body, value)?;
            let assigned = mir::Expression::Assign(origin, Box::new(mir::Expression::Origin(Box::new(source))));
            let read = Box::new(mir::Expression::Local(origin));
            let boxed = mir::Expression::Invoke(0, Some(Type::Mixed), vec![*read.clone()]);
            let gets = mir::Expression::Assign(held, Box::new(boxed));
            let test = self.any_pattern(body, held, expression, inner)?;
            let made = mir::Expression::And(
                Box::new(mir::Expression::Unary(mir::Unary::Not, Box::new(mir::Expression::IsNull(read)))),
                Box::new(mir::Expression::Then(Box::new(gets), Box::new(test))),
            );
            let found = if negated { mir::Expression::Unary(mir::Unary::Not, Box::new(made)) } else { made };

            return Ok(mir::Expression::Then(Box::new(assigned), Box::new(found)));
        }
        // A class value is its class's name, and `is Class<Object>` asks whether it names a class of the program.
        if kind == Type::Text
            && let Hint::Generic(generic) = hint
            && generic.name.value.eq_ignore_ascii_case(b"Class")
        {
            let held = body.temporary(kind);
            let assigned = mir::Expression::Assign(held, Box::new(self.expression(body, value)?));
            let mut classes: Vec<_> =
                body.tables.facts.iter().map(|facts| (facts.value.clone(), mir::Expression::Bool(true))).collect();
            classes.sort_by(|(one, _), (other, _)| one.cmp(other));
            let mut found = reflect::halved(classes, held, &mir::Expression::Bool(false));
            if let Some(variable) = variable
                && let Some(scope) = body.scopes.last_mut()
            {
                scope.insert(variable.value.to_vec(), held);
            }
            if negated {
                found = mir::Expression::Unary(mir::Unary::Not, Box::new(found));
            }

            return Ok(mir::Expression::Then(Box::new(assigned), Box::new(found)));
        }
        // A test of a `T?` for `T` is a test that it holds a value.
        let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
        let found = self.concrete(self.checked.types().expression_type(value), body.arguments);
        // Or the class the value's type names, so any object there is one of it.
        let its_class = matches!(hint, Hint::Identifier(name)
        if self.class_of(body, value).is_some_and(|instance| {
            instance.arguments.is_empty() && instance.class.eq_ignore_ascii_case(self.checked.names().get(name))
        }));
        // A built-in that gives `false` where it fails gives no value here, so a test of its `T|false` for `T` tests that
        // it holds one.
        let failed = self.checked.types().expression_type(value).is_falsable() && kind.is_counted();
        let names_it = its_class
            || failed
            || matches!(hint, Hint::Integer(_) | Hint::String(_))
            || matches!(&found, Some(Concrete::Nullable(held))
                if self.written(hint, &scope)?.with(body.arguments).as_ref() == Some(&**held));
        // `is bool` of what gives no `bool` asks for a PHP function's `false`.
        let failed = matches!(hint, Hint::Bool(_))
            && variable.is_none()
            && !matches!(found, Some(Concrete::Value(Type::Bool | Type::MaybeBool)));
        if failed && (kind.is_maybe() || kind.is_counted()) {
            let read = match read {
                Some(read) => read,
                None => self.expression(body, value)?,
            };
            let test = mir::Expression::IsNull(Box::new(read));

            return Ok(if negated { mir::Expression::Unary(mir::Unary::Not, Box::new(test)) } else { test });
        }
        // Any other class, struct or interface is asked of the object itself.
        if !its_class
            && kind == Type::Object
            && let Some(classes) = self.object_classes(body, hint)?
        {
            let held = body.temporary(kind);
            let assigned = mir::Expression::Assign(held, Box::new(self.expression(body, value)?));
            let mut found = object_of(held, classes);
            if let Some(variable) = variable
                && let Some(scope) = body.scopes.last_mut()
            {
                scope.insert(variable.value.to_vec(), held);
            }
            if negated {
                found = mir::Expression::Unary(mir::Unary::Not, Box::new(found));
            }

            return Ok(mir::Expression::Then(Box::new(assigned), Box::new(found)));
        }
        // A value of the type the test asks for, which holds no null, is one of it.
        let own = matches!(
            (hint, kind),
            (Hint::Integer(_), Type::Int)
                | (Hint::Float(_), Type::Float)
                | (Hint::Bool(_), Type::Bool)
                | (Hint::String(_), Type::Text)
        );
        if own && variable.is_none() && builtin_of(value).is_none() && !self.may_be_null(body, value) {
            let value = self.expression(body, value)?;

            return Ok(mir::Expression::Then(Box::new(value), Box::new(mir::Expression::Bool(!negated))));
        }
        if !names_it {
            return self.refuse(expression, "An `is` of other than an `Any`");
        }
        let gives_none = builtin_of(value).is_some() || failed || self.may_be_null(body, value);
        if !(kind.is_maybe() || kind.is_counted() && gives_none) {
            return self.refuse(expression, "An `is` of other than an `Any`");
        }
        let written = self.expression(body, value)?;
        // A local holds such a result as the built-in gave it.
        let kind = match &written {
            mir::Expression::Local(local) if failed => body.locals[local.0],
            _ => kind,
        };
        let held = body.temporary(kind);
        let read = match read {
            Some(read) => read,
            None => self.expression(body, value)?,
        };
        let assigned = mir::Expression::Assign(held, Box::new(read));
        let missing = mir::Expression::IsNull(Box::new(mir::Expression::Local(held)));
        let mut found = mir::Expression::Unary(mir::Unary::Not, Box::new(missing));
        if let Some(variable) = variable {
            let name = variable.value.to_vec();
            if kind.is_maybe() {
                let bound = body.declare(
                    &name,
                    match kind {
                        Type::MaybeFloat => Type::Float,
                        Type::MaybeBool => Type::Bool,
                        _ => Type::Int,
                    },
                );
                let read = mir::Expression::Unwrap(Box::new(mir::Expression::Local(held)));
                let bind = mir::Expression::Assign(bound, Box::new(read));
                let bind = mir::Expression::Then(Box::new(bind), Box::new(mir::Expression::Bool(true)));
                found = mir::Expression::And(Box::new(found), Box::new(bind));
            } else if let Some(scope) = body.scopes.last_mut() {
                scope.insert(name, held);
            }
        }

        // `is not T name` holds the value too, for the code that runs where the test is false.
        if negated {
            found = mir::Expression::Unary(mir::Unary::Not, Box::new(found));
        }

        Ok(mir::Expression::Then(Box::new(assigned), Box::new(found)))
    }

    /// Whether the subject, which `held` holds, matches `pattern`.
    fn pattern(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        subject: &Expression<'_>,
        pattern: &Pattern<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        // Compiled code holds a `T|Async<T>` as the `Async<T>` alone, so a test could not tell which it was given.
        let tested = self.checked.types().expression_type(subject);
        if tested.types.len() > 1 && matches!(self.concrete(tested, body.arguments), Some(Concrete::Async(_))) {
            return self.refuse(subject, "A type test of a `T|Async<T>`");
        }
        let kind = body.locals[held.0];
        if kind == Type::Mixed && !matches!(pattern, Pattern::Parenthesized(_) | Pattern::Not(_) | Pattern::Binary(_)) {
            return self.any_pattern(body, held, subject, pattern);
        }
        Ok(match pattern {
            Pattern::Parenthesized(inner) => self.pattern(body, held, subject, inner.pattern)?,
            Pattern::Not(not) => {
                let test = self.pattern(body, held, subject, not.pattern)?;
                mir::Expression::Unary(mir::Unary::Not, Box::new(test))
            }
            Pattern::Binary(binary) => {
                let left = Box::new(self.pattern(body, held, subject, binary.left)?);
                let right = Box::new(self.pattern(body, held, subject, binary.right)?);
                if binary.operator.value.eq_ignore_ascii_case(b"and") {
                    mir::Expression::And(left, right)
                } else {
                    mir::Expression::Or(left, right)
                }
            }
            Pattern::Value(Expression::Access(Access::Property(access)))
                if self.case_named(body, subject, access).is_some() =>
            {
                let Some((class, tag)) = self.case_named(body, subject, access) else {
                    return self.refuse(subject, "This case");
                };
                self.where_there(body, held, subject, is_case(held, class, tag))
            }
            Pattern::Value(Expression::Literal(Literal::Null(_))) if kind.is_counted() => {
                mir::Expression::IsNull(Box::new(mir::Expression::Local(held)))
            }
            Pattern::Value(value) => {
                let value = self.compared(body, value, kind)?;
                mir::Expression::Binary(
                    mir::Binary::Equal,
                    kind,
                    Box::new(mir::Expression::Local(held)),
                    Box::new(value),
                )
            }
            Pattern::Comparison(comparison) => {
                let Some(operator) = operator_of(comparison.operator) else {
                    return self.refuse(subject, "This comparison");
                };
                if !matches!(kind, Type::Int | Type::Float) {
                    return self.refuse(subject, "A comparison pattern of other than a number");
                }
                let value = self.compared(body, comparison.value, kind)?;
                mir::Expression::Binary(operator, kind, Box::new(mir::Expression::Local(held)), Box::new(value))
            }
            // A class, a struct or an interface, or a union of them, asks what the object is, and null is none.
            Pattern::Type(TypePattern { hint, fields: None, properties: None, variable })
                if kind == Type::Object && self.object_classes(body, hint)?.is_some() =>
            {
                let Some(classes) = self.object_classes(body, hint)? else {
                    return self.refuse(subject, "This pattern");
                };
                let test = object_of(held, classes);
                let Some(variable) = variable else {
                    return Ok(test);
                };
                let bound = body.declare(variable.value, kind);
                let bind = mir::Expression::Assign(bound, Box::new(mir::Expression::Local(held)));
                let bind = mir::Expression::Then(Box::new(bind), Box::new(mir::Expression::Bool(true)));

                mir::Expression::And(Box::new(test), Box::new(bind))
            }
            // `Enum.Case(…)` tests the case, then each field it carries.
            Pattern::Type(tested @ TypePattern { hint: Hint::Identifier(_), properties: None, .. }) => {
                let test = self.data_pattern(body, held, subject, tested, None)?;

                self.where_there(body, held, subject, test)
            }
            _ => return self.refuse(subject, "This pattern"),
        })
    }

    /// Whether the object `held` holds is the case `tested` names, and its fields match. `of` is the enum's object
    /// when it is a case's field, and is else what `subject` gives.
    fn data_pattern(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        subject: &Expression<'_>,
        tested: &TypePattern<'_>,
        of: Option<&Instance>,
    ) -> Result<mir::Expression, Unsupported> {
        let Hint::Identifier(name) = &tested.hint else {
            return self.refuse(subject, "This pattern");
        };
        let key = self.checked.names().get(name).to_ascii_lowercase();
        let template = body.tables.templates.get(&key).filter(|template| template.kind == Kind::Union);
        let case = template.and_then(|template| {
            let arguments = match of {
                _ if template.type_parameters.is_empty() => Vec::new(),
                Some(of) => of.arguments.clone(),
                None => self.class_of(body, subject)?.arguments,
            };

            Some((template, self.info(body.tables, &Instance { class: key, arguments })?))
        });
        let Some((template, class)) = case else {
            return self.refuse(subject, "A pattern of a type that is no case of an enum with data");
        };
        let Some((_, Some(mir::CaseValue::Int(tag)))) = template.cases.first() else {
            return self.refuse(subject, "A pattern of a whole enum");
        };
        let mut test = is_case(held, class.id, *tag);
        let patterns = tested.fields.iter().flat_map(|fields| fields.fields.iter());
        let data = 1 + usize::from(template.value.is_some());
        for (index, (pattern, (_, written))) in (data..).zip(patterns.zip(template.fields.iter().skip(data))) {
            let Some(field) = written.with(&class.arguments) else {
                return self.refuse(subject, "A case's field of this type");
            };
            let read = mir::Expression::Field(Box::new(mir::Expression::Local(held)), class.id, index);
            let matched = self.field_pattern(body, subject, read, &field, pattern)?;
            test = mir::Expression::And(Box::new(test), Box::new(matched));
        }
        if let Some(variable) = &tested.variable {
            let bound = body.declare(variable.value, body.locals[held.0]);
            let bind = mir::Expression::Assign(bound, Box::new(mir::Expression::Local(held)));
            let bind = mir::Expression::Then(Box::new(bind), Box::new(mir::Expression::Bool(true)));
            test = mir::Expression::And(Box::new(test), Box::new(bind));
        }

        Ok(test)
    }

    /// Whether `hint` names a case of the enum with data a field holds.
    fn names_case_of(&self, hint: &Hint<'_>, field: &Concrete) -> bool {
        let (Hint::Identifier(name), Concrete::Object(of)) = (hint, field) else {
            return false;
        };
        let key = self.checked.names().get(name).to_ascii_lowercase();

        key.strip_prefix(of.class.as_slice()).is_some_and(|case| case.starts_with(b"\\"))
    }

    /// Whether a case's field, which `read` gives, matches `pattern`.
    fn field_pattern(
        &self,
        body: &mut Body<'_>,
        subject: &Expression<'_>,
        read: mir::Expression,
        field: &Concrete,
        pattern: &Pattern<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = field.kind();
        Ok(match pattern {
            Pattern::Type(TypePattern {
                hint: Hint::Identifier(name),
                fields: None,
                properties: None,
                variable: None,
            }) if name.value() == b"_" => mir::Expression::Bool(true),
            // A field's own type takes every value of it, so it only names the value.
            Pattern::Type(TypePattern { hint, fields: None, properties: None, variable })
                if !self.names_case_of(hint, field) =>
            {
                let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
                if self.written(hint, &scope)?.with(body.arguments).as_ref() != Some(field) {
                    return self.refuse(subject, "A type test of a case's field");
                }
                match variable {
                    Some(variable) => {
                        let local = body.declare(variable.value, kind);
                        let named = mir::Expression::Assign(local, Box::new(read));
                        mir::Expression::Then(Box::new(named), Box::new(mir::Expression::Bool(true)))
                    }
                    None => mir::Expression::Bool(true),
                }
            }
            // A case that carries nothing tests the field's object for the case, with the type arguments it has.
            Pattern::Value(Expression::Access(Access::Property(access)))
                if self.case_of_field(body, field, access).is_some() =>
            {
                let Some((class, tag)) = self.case_of_field(body, field, access) else {
                    return self.refuse(subject, "This case");
                };
                let held = mir::Expression::Field(Box::new(read), class, TAG);
                let tag = Box::new(mir::Expression::Int(tag));
                mir::Expression::Binary(mir::Binary::Equal, Type::Int, Box::new(held), tag)
            }
            Pattern::Value(value) => {
                let value = self.compared(body, value, kind)?;
                mir::Expression::Binary(mir::Binary::Equal, kind, Box::new(read), Box::new(value))
            }
            // A case that carries data tests the field's object, held once.
            Pattern::Type(tested @ TypePattern { properties: None, .. }) if matches!(field, Concrete::Object(_)) => {
                let Concrete::Object(of) = field else {
                    return self.refuse(subject, "This pattern of a case's field");
                };
                let held = body.temporary(kind);
                let test = self.data_pattern(body, held, subject, tested, Some(of))?;
                let kept = mir::Expression::Assign(held, Box::new(read));
                mir::Expression::Then(Box::new(kept), Box::new(test))
            }
            _ => return self.refuse(subject, "This pattern of a case's field"),
        })
    }

    /// The class and tag of the case that `access` names of the enum with data a field holds.
    fn case_of_field(
        &self,
        body: &Body<'_>,
        field: &Concrete,
        access: &PropertyAccess<'_>,
    ) -> Option<(mir::ClassId, i64)> {
        let (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(case), Concrete::Object(held)) =
            (access.object, &access.property, field)
        else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class))
            || self.checked.names().get(&name.name).to_ascii_lowercase() != held.class
        {
            return None;
        }
        let class = [held.class.as_slice(), b"\\", &case.value.to_ascii_lowercase()].concat();
        let template = body.tables.templates.get(&class).filter(|template| template.kind == Kind::Union)?;
        let Some((_, Some(mir::CaseValue::Int(tag)))) = template.cases.first() else {
            return None;
        };
        let info = self.info(body.tables, &Instance { class, arguments: held.arguments.clone() })?;

        Some((info.id, *tag))
    }

    /// The value a pattern compares the matched value of the type with.
    fn compared(
        &self,
        body: &mut Body<'_>,
        value: &Expression<'_>,
        kind: Type,
    ) -> Result<mir::Expression, Unsupported> {
        // An enum's case is one object, which is what `==` compares unless the enum declares its own.
        let case = match value {
            Expression::Access(Access::Property(access)) => self.case(body, value, access).is_some(),
            _ => false,
        };
        let comparable = match kind {
            Type::Int | Type::Float | Type::Bool | Type::Text => true,
            Type::Object => case && !self.has_equality(body, value),
            _ => false,
        };
        if !comparable {
            return self.refuse(value, "A pattern of this value");
        }

        self.expression_as(body, value, Some(kind))
    }

    /// The class and tag of the case of an enum with data that `access` names, when it names one.
    fn case_named(
        &self,
        body: &Body<'_>,
        subject: &Expression<'_>,
        access: &PropertyAccess<'_>,
    ) -> Option<(mir::ClassId, i64)> {
        let (Expression::ConstantAccess(name), ClassLikeMemberSelector::Identifier(case)) =
            (access.object, &access.property)
        else {
            return None;
        };
        if !matches!(self.checked.names().binding(&name.name), Some(Binding::Class)) {
            return None;
        }
        let class = self.checked.names().get(&name.name).to_ascii_lowercase();
        let (class, template) = self.data_case(body, subject, &class, case.value)?;
        let Some((_, Some(mir::CaseValue::Int(tag)))) = template.cases.first() else {
            return None;
        };

        Some((class.id, *tag))
    }

    /// A new `Map` or `Set` of the literal's entries.
    fn table_literal(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        array: &Array<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        // An empty literal has no type of its own, and the checker gives the place it lands in one.
        let Some(types) = self.table_of(body, expression)? else {
            return self.refuse(expression, "A `Map` or `Set` literal whose types the checker does not give");
        };

        self.entries(body, expression, array, types)
    }

    /// The `Map` of the key and value types, or the `Set` of the element type, that `array` writes.
    fn entries(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        array: &Array<'_>,
        (key, value): (Type, Option<Type>),
    ) -> Result<mir::Expression, Unsupported> {
        if value.is_none() && array.elements.iter().any(|element| matches!(element, ArrayElement::Variadic(_))) {
            let mut items = Vec::new();
            for element in array.elements.iter() {
                items.push(match element {
                    ArrayElement::Value(element) => (false, element.value),
                    ArrayElement::Variadic(element) => (true, element.value),
                    _ => return self.refuse(expression, "A literal that has keys or holes"),
                });
            }
            let list = self.listed(body, expression, key, &items)?;
            let Some(walk) = body.tables.walk(b"toSet", key, None, None) else {
                return self.refuse(expression, "A `Set` literal that spreads values of this type");
            };

            return Ok(mir::Expression::Call(walk, vec![list]));
        }
        let mut entries = Vec::new();
        for element in array.elements.iter() {
            entries.push(match (element, value) {
                (ArrayElement::KeyValue(element), Some(value)) => (
                    self.expression_as(body, element.key, Some(key))?,
                    Some(self.expression_as(body, element.value, Some(value))?),
                ),
                (ArrayElement::Value(element), None) => (self.expression_as(body, element.value, Some(key))?, None),
                _ => return self.refuse(expression, "A literal that spreads"),
            });
        }
        let values = value.map_or(mir::Element::Word, Type::element);

        Ok(mir::Expression::Table { key, values, entries })
    }

    /// The function, what it takes and what it gives of the operator the program declares that `expression` runs on one
    /// of `operands`, as the checker chose it.
    fn declared_call(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        operands: &[&Expression<'_>],
    ) -> Option<(mir::FunctionId, Vec<Type>, Option<Type>)> {
        let target = self.checked.types().call_target(expression)?;
        let class = target.class.as_bytes();
        let named = operands
            .iter()
            .filter_map(|operand| self.class_of(body, operand))
            .find(|instance| instance.class.eq_ignore_ascii_case(class));
        // An operator an interface gives is one function for every object whose class implements the interface.
        let given = || {
            let key = class.to_ascii_lowercase();
            let declared = body.tables.interfaces.get(&key)?;
            let every = declared.type_parameters.is_empty()
                && declared.defaults.iter().any(|held| held == target.name.as_bytes())
                && operands.iter().all(|operand| self.class_of(body, operand).is_some());

            every.then_some(Instance { class: key, arguments: Vec::new() })
        };
        let instance = named.or_else(given)?;
        let signature = self.method_of(body.tables, &instance, target.name.as_bytes(), Vec::new())?;

        Some((signature.id, signature.parameters.clone(), signature.returns))
    }

    /// The call a binary operator the program declares runs as: `!=` negates `==`, and an ordering compares what
    /// `<=>` gives with zero.
    fn operator_call(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        binary: &Binary<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let Some((function, parameters, _)) = self.declared_call(body, expression, &[binary.lhs, binary.rhs]) else {
            return self.refuse(expression, "This operator");
        };
        if self.may_be_null(body, binary.lhs) || self.may_be_null(body, binary.rhs) {
            return self.lifted_equality(body, expression, binary, function);
        }
        let lhs = self.expression_as(body, binary.lhs, parameters.first().copied())?;
        let rhs = self.expression_as(body, binary.rhs, parameters.get(1).copied())?;
        let call = mir::Expression::Call(function, vec![lhs, rhs]);

        Ok(match binary.operator {
            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(call)),
            BinaryOperator::LessThan(_)
            | BinaryOperator::LessThanOrEqual(_)
            | BinaryOperator::GreaterThan(_)
            | BinaryOperator::GreaterThanOrEqual(_) => {
                let Some(operator) = operator_of(binary.operator) else {
                    return self.refuse(expression, "This operator");
                };
                let zero = Box::new(mir::Expression::Int(0));
                mir::Expression::Binary(operator, Type::Int, Box::new(call), zero)
            }
            _ => call,
        })
    }

    /// `==` or `!=` of two values of which one may be null, spec section 19: null equals only null, and two values
    /// run the declared `==`, `function`.
    fn lifted_equality(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        binary: &Binary<'_>,
        function: mir::FunctionId,
    ) -> Result<mir::Expression, Unsupported> {
        let equality = matches!(binary.operator, BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_));
        let objects =
            self.type_of(body, binary.lhs)? == Type::Object && self.type_of(body, binary.rhs)? == Type::Object;
        if !equality || !objects {
            return self.refuse(expression, "An operator on a value that may be null");
        }
        let lhs = self.expression(body, binary.lhs)?;
        let rhs = self.expression(body, binary.rhs)?;
        let [left, right] = [body.temporary(Type::Object), body.temporary(Type::Object)];
        let held = |local| Box::new(mir::Expression::Local(local));
        let is_null = |local| Box::new(mir::Expression::IsNull(held(local)));
        let call = mir::Expression::Call(function, vec![*held(left), *held(right)]);
        let other =
            mir::Expression::Conditional(is_null(right), Box::new(mir::Expression::Bool(false)), Box::new(call));
        let found = mir::Expression::Conditional(is_null(left), is_null(right), Box::new(other));
        let found = mir::Expression::Then(Box::new(mir::Expression::Assign(right, Box::new(rhs))), Box::new(found));
        let found = mir::Expression::Then(Box::new(mir::Expression::Assign(left, Box::new(lhs))), Box::new(found));

        Ok(match binary.operator {
            BinaryOperator::NotEqual(_) => mir::Expression::Unary(mir::Unary::Not, Box::new(found)),
            _ => found,
        })
    }

    /// Whether `==` compares a `List<Any?>` with a list written beside it whose elements the identity of a value of
    /// any type compares as `==` does: each a written value, a class value or an enum's case.
    fn compares_with_written_list(&self, body: &Body<'_>, lhs: &Expression<'_>, rhs: &Expression<'_>) -> bool {
        let any = Concrete::List(Box::new(Concrete::Value(Type::Mixed)));
        let concrete = |of: &Expression<'_>| self.concrete(self.checked.types().expression_type(of), body.arguments);
        let identical = |element: &Expression<'_>| match element.unparenthesized() {
            Expression::Literal(_) | Expression::TypeOf(_) => true,
            element => matches!(concrete(element), Some(Concrete::Object(held))
                if body.tables.templates.get(&held.class).is_some_and(|template| template.kind == Kind::Enum)),
        };
        let written = |of: &Expression<'_>| match of.unparenthesized() {
            Expression::Array(array) => array
                .elements
                .iter()
                .all(|element| matches!(element, ArrayElement::Value(value) if identical(value.value))),
            _ => false,
        };

        [(lhs, rhs), (rhs, lhs)]
            .into_iter()
            .any(|(held, beside)| written(beside) && concrete(held).as_ref() == Some(&any))
    }

    /// Whether `==` compares these two by what they hold: tuples, `List`s, `Set`s, and a struct that may be null.
    fn compares_by_value(&self, body: &Body<'_>, lhs: &Expression<'_>, rhs: &Expression<'_>) -> bool {
        if matches!(self.type_of(body, lhs), Ok(Type::Tuple(_) | Type::List(_))) {
            return true;
        }

        [lhs, rhs].into_iter().any(|side| {
            match self.concrete(self.checked.types().expression_type(side), body.arguments) {
                Some(Concrete::Set(_) | Concrete::Map(..)) => true,
                Some(Concrete::Nullable(held)) => matches!(*held, Concrete::Object(_) | Concrete::Map(..)),
                _ => false,
            }
        })
    }

    /// Whether one side of a comparison is a value of any type, and the other an object that its `==` compares.
    fn compares_any_with_object(
        &self,
        body: &Body<'_>,
        lhs: &Expression<'_>,
        rhs: &Expression<'_>,
    ) -> Result<bool, Unsupported> {
        let sides = [(lhs, self.type_of(body, lhs)?), (rhs, self.type_of(body, rhs)?)];
        let compared = |side: &Expression<'_>| {
            self.class_of(body, side).is_some_and(|instance| {
                let template = body.tables.templates.get(&instance.class);

                template.is_some_and(|held| held.kind == Kind::Struct) || self.has_equality(body, side)
            })
        };

        Ok(sides.iter().any(|(_, kind)| *kind == Type::Mixed)
            && sides.iter().any(|(side, kind)| *kind == Type::Object && compared(side)))
    }

    /// Whether a value of any type and a struct, each as written and compiled, are `==`.
    fn any_equals_object(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        sides: [(&Expression<'_>, mir::Expression); 2],
    ) -> Result<mir::Expression, Unsupported> {
        const OTHER: &str = "An `==` of a value of any type and an object of a class with `==`";
        let [(one, first), (two, second)] = sides;
        let any_first = self.type_of(body, one)? == Type::Mixed;
        let object = if any_first { two } else { one };
        let Some(instance) = self.class_of(body, object).filter(|_| !self.may_be_null(body, object)) else {
            return self.refuse(expression, OTHER);
        };
        let kind = body.tables.templates.get(&instance.class).map(|held| &held.kind);
        let (Some(Kind::Struct), Some(class)) = (kind, self.info(body.tables, &instance)) else {
            return self.refuse(expression, OTHER);
        };
        let function = body.tables.equalities.get(&instance).copied();
        let function =
            function.or_else(|| (!body.tables.classes.contains_key(&instance)).then_some(mir::FunctionId(0)));
        let Some(function) = function else {
            return self.refuse(expression, OTHER);
        };
        let held = [body.temporary(self.type_of(body, one)?), body.temporary(self.type_of(body, two)?)];
        let [any, value] = if any_first { held } else { [held[1], held[0]] };
        let unboxed = mir::Expression::Unboxed(Type::Object, Box::new(mir::Expression::Local(any)));
        let mut given = [unboxed, mir::Expression::Local(value)];
        if !any_first {
            given.reverse();
        }
        let of_it = mir::Expression::IsOf(vec![class.id], Box::new(mir::Expression::Local(any)));
        let equal = mir::Expression::Call(function, given.into());
        let found = mir::Expression::And(Box::new(of_it), Box::new(equal));
        let second = mir::Expression::Assign(held[1], Box::new(second));
        let found = mir::Expression::Then(Box::new(second), Box::new(found));
        let first = mir::Expression::Assign(held[0], Box::new(first));

        Ok(mir::Expression::Then(Box::new(first), Box::new(found)))
    }

    /// Whether the value's class declares `==`.
    fn has_equality(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        self.class_of(body, expression).is_some_and(|instance| body.tables.equalities.contains_key(&instance))
    }

    /// `object`, once each value is written to the field it names.
    fn initialize<'value>(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: mir::Expression,
        values: impl Iterator<Item = &'value NamedValue<'value>>,
    ) -> Result<mir::Expression, Unsupported> {
        let found = self.class_of(body, expression).and_then(|instance| {
            let class = self.info(body.tables, &instance)?;

            Some((instance, class))
        });
        let Some((instance, class)) = found else {
            return self.refuse(expression, "An initializer of other than a class or a struct of the program");
        };
        let values: Vec<&NamedValue<'_>> = values.collect();
        let through = values.iter().any(|value| self.setter_of(body.tables, &instance, value.name.value).is_some());
        let held = body.temporary(Type::Object);
        let mut written = Vec::new();
        let mut writes = Vec::new();
        for value in values {
            if let Some((set, kind)) = self.setter_of(body.tables, &instance, value.name.value) {
                let value = self.expression_as(body, value.value, Some(kind))?;
                writes.push(set.call(vec![mir::Expression::Local(held), value]));
                continue;
            }
            let Some((index, kind)) = class.fields.get(value.name.value).copied() else {
                return self.refuse(expression, "An initializer of a member that is no field");
            };
            let value = self.expression_as(body, value.value, Some(kind))?;
            if through {
                let object = Box::new(mir::Expression::Local(held));
                writes.push(mir::Expression::SetField(object, class.id, index, Box::new(value)));
            } else {
                written.push((index, value));
            }
        }
        if !through {
            return Ok(mir::Expression::Initialize(Box::new(object), class.id, written));
        }
        // Each value is written as it is listed, since a `set` body may read what was written before it.
        let written = writes
            .into_iter()
            .rev()
            .fold(mir::Expression::Local(held), |then, write| mir::Expression::Then(Box::new(write), Box::new(then)));

        Ok(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(object))), Box::new(written)))
    }

    /// `object`, marked as built or not, when its class has a `willSet` or a `didSet`.
    fn set_built(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: mir::Expression,
        built: bool,
    ) -> mir::Expression {
        let class = self.class_of(body, expression).and_then(|instance| self.info(body.tables, &instance));
        let Some((class, index)) = class.and_then(|class| Some((class.id, class.fields.get(BUILT)?.0))) else {
            return object;
        };
        let held = body.temporary(Type::Object);
        let marked = mir::Expression::SetField(
            Box::new(mir::Expression::Local(held)),
            class,
            index,
            Box::new(mir::Expression::Bool(built)),
        );
        let marked = mir::Expression::Then(Box::new(marked), Box::new(mir::Expression::Local(held)));

        mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(object))), Box::new(marked))
    }

    /// `object`, with no `lazy` property computed.
    fn forget_lazy(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: mir::Expression,
    ) -> mir::Expression {
        let class = self.class_of(body, expression).and_then(|instance| self.info(body.tables, &instance));
        let Some(class) = class else {
            return object;
        };
        let mut flags: Vec<usize> =
            class.fields.iter().filter(|(name, _)| name.ends_with(LAZY)).map(|(_, (index, _))| *index).collect();
        if flags.is_empty() {
            return object;
        }
        flags.sort_unstable();
        let held = body.temporary(Type::Object);
        let forgotten = flags.into_iter().rev().fold(mir::Expression::Local(held), |then, index| {
            let cleared = mir::Expression::SetField(
                Box::new(mir::Expression::Local(held)),
                class.id,
                index,
                Box::new(mir::Expression::Bool(false)),
            );

            mir::Expression::Then(Box::new(cleared), Box::new(then))
        });

        mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(object))), Box::new(forgotten))
    }

    /// The `set` method of the property `name` of the objects of `instance`, and the type it takes.
    fn setter_of(&self, tables: &Tables, instance: &Instance, name: &[u8]) -> Option<(Accessor, Type)> {
        let (set, parameters, _) = self.accessor(tables, instance, &setter(name))?;

        Some((set, parameters.first().copied()?))
    }

    /// The write `access` names, when a `set` method takes it.
    fn written_through(
        &self,
        body: &mut Body<'_>,
        access: &PropertyAccess<'_>,
    ) -> Result<Option<(Target, Type, mir::Expression)>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        let named = self.named_class(body, access.object);
        let Some(instance) = named.clone().or_else(|| self.class_of(body, access.object)) else {
            return Ok(None);
        };
        let Some((set, kind)) = self.setter_of(body.tables, &instance, name.value) else {
            return Ok(None);
        };
        if named.is_some() {
            let read = match self.accessor(body.tables, &instance, name.value) {
                Some((get, ..)) => get.call(Vec::new()),
                None => {
                    let Some((object, class, index, _)) = self.static_field(body, access) else {
                        return self.refuse(access.object, "A member that is no field");
                    };

                    mir::Expression::Field(Box::new(object), class, index)
                }
            };

            return Ok(Some((Target::Indexed(set, Vec::new(), body.temporary(kind)), kind, read)));
        }
        let held = body.temporary(Type::Object);
        let object = self.expression(body, access.object)?;
        let reads = self.accessor(body.tables, &instance, &[name.value, READS].concat());
        let read = match reads.or_else(|| self.accessor(body.tables, &instance, name.value)) {
            Some((get, ..)) => get.call(vec![mir::Expression::Local(held)]),
            None => {
                let (class, index, _) = self.member(body, access.object, name.value)?;

                mir::Expression::Field(Box::new(mir::Expression::Local(held)), class, index)
            }
        };
        let values = vec![mir::Expression::Assign(held, Box::new(object))];

        Ok(Some((Target::Indexed(set, values, body.temporary(kind)), kind, read)))
    }

    /// Where an assignment to `target` writes, its type, and what reads the value it holds before the write.
    fn target(
        &self,
        body: &mut Body<'_>,
        target: &Expression<'_>,
    ) -> Result<(Target, Type, mir::Expression), Unsupported> {
        match target.unparenthesized() {
            Expression::ConstantAccess(name) if self.is_field(name) => {
                let (object, class, index, kind) = self.own_field(body, target)?;
                let read = mir::Expression::Field(Box::new(object.clone()), class, index);

                Ok((Target::Field(object, class, index), kind, read))
            }
            Expression::ConstantAccess(name) => match body.local(name.name.value()) {
                Some(local) => Ok(match body.cells.get(&local).copied() {
                    Some((class, kind)) => {
                        let object = mir::Expression::Local(local);
                        let read = mir::Expression::Field(Box::new(object.clone()), class, 0);

                        (Target::Field(object, class, 0), kind, read)
                    }
                    None => (Target::Local(local), body.locals[local.0], mir::Expression::Local(local)),
                }),
                None => self.refuse(target, "A write of other than a local or a field"),
            },
            Expression::Access(Access::Property(access)) => {
                if let Some(written) = self.written_through(body, access)? {
                    return Ok(written);
                }
                let (object, class, index, kind) = self.field(body, access)?;
                // `this` is one object throughout.
                if body.this.as_ref().is_some_and(|(this, _)| object == mir::Expression::Local(*this)) {
                    let read = mir::Expression::Field(Box::new(object.clone()), class, index);

                    return Ok((Target::Field(object, class, index), kind, read));
                }
                // A write that reads the field first works out the object once, and keeps it in a local of its own.
                let kept = body.temporary(Type::Object);
                let read = mir::Expression::Field(Box::new(mir::Expression::Local(kept)), class, index);
                let object = mir::Expression::Assign(kept, Box::new(object));

                Ok((Target::Field(object, class, index), kind, read))
            }
            Expression::ArrayAccess(access) if self.class_of(body, access.array).is_some() => {
                let Some((instance, (set, parameters, _))) = self
                    .class_of(body, access.array)
                    .and_then(|instance| Some((instance.clone(), self.accessor(body.tables, &instance, SET)?)))
                else {
                    return self.refuse(target, "A write of an indexer with no `set`");
                };
                let [index_type, kind] = parameters[..] else {
                    return self.refuse(target, "An indexer of other than one parameter");
                };
                // The object and the index are worked out once, for the read and for the write.
                let (object_kept, index_kept) = (body.temporary(Type::Object), body.temporary(index_type));
                let object = self.expression(body, access.array)?;
                let index = self.expression_as(body, access.index, Some(index_type))?;
                let kept = vec![mir::Expression::Local(object_kept), mir::Expression::Local(index_kept)];
                let read = match self.accessor(body.tables, &instance, GET) {
                    Some((get, ..)) => get.call(kept),
                    None => mir::Expression::Local(index_kept),
                };
                let values = vec![
                    mir::Expression::Assign(object_kept, Box::new(object)),
                    mir::Expression::Assign(index_kept, Box::new(index)),
                ];

                Ok((Target::Indexed(set, values, body.temporary(kind)), kind, read))
            }
            Expression::ArrayAccess(access) => {
                if self.table_of(body, access.array)?.is_some() {
                    return self.refuse(target, "A compound write of a `Map`'s value");
                }
                let element = self.element_of(body, access.array)?;
                // A write that reads the element first works out the list's object and the index once.
                let (place, list) = match self.place(body, access.array)? {
                    place @ mir::Place::Element(..) => (place, self.expression(body, access.array)?),
                    mir::Place::Local(local) => (mir::Place::Local(local), mir::Expression::Local(local)),
                    mir::Place::Field(object, class, field) => {
                        let kept = body.temporary(Type::Object);
                        let read = mir::Expression::Local(kept);
                        let object = mir::Expression::Assign(kept, Box::new(object));
                        let list = mir::Expression::Field(Box::new(read), class, field);

                        (mir::Place::Field(object, class, field), list)
                    }
                };
                let at = body.temporary(Type::Int);
                let index = self.expression(body, access.index)?;
                let read = mir::Expression::Index(Box::new(list), Box::new(mir::Expression::Local(at)), element);

                Ok((Target::Element(place, mir::Expression::Assign(at, Box::new(index))), element, read))
            }
            _ => self.refuse(target, "A write of other than a local or a field"),
        }
    }

    /// The object and the class of the statics a write of `target` changes, when it changes one.
    fn statics_written(body: &Body<'_>, target: &Target) -> Option<(mir::Expression, mir::ClassId)> {
        let (object, class) = match target {
            Target::Field(object, class, _) | Target::Element(mir::Place::Field(object, class, _), _) => {
                (object, *class)
            }
            _ => return None,
        };
        let statics = body.tables.classes.values().filter_map(|info| info.statics.as_ref());

        statics.into_iter().any(|statics| statics.class == class).then(|| (object.clone(), class))
    }

    /// Adds or takes one from `target`, and gives its new value.
    fn step(
        &self,
        body: &mut Body<'_>,
        target: &Expression<'_>,
        operator: mir::Binary,
        gives_old: bool,
    ) -> Result<(mir::Expression, Type), Unsupported> {
        let (written, stored, mut read) = self.target(body, target)?;
        let kind = self.type_of(body, target)?;
        // A step of what is no local gives the value it read, which a temporary keeps past the write.
        let old = (gives_old && !matches!(written, Target::Local(_))).then(|| body.temporary(stored));
        if let Some(old) = old {
            read = mir::Expression::Assign(old, Box::new(read));
        }
        let read = self.narrowed(body, target, stored, read);
        let one = match kind {
            Type::Int => mir::Expression::Int(1),
            Type::Float => mir::Expression::Float(1.0),
            _ => return self.refuse(target, "A step of other than a number"),
        };
        let mut value = mir::Expression::Binary(operator, kind, Box::new(read), Box::new(one));
        if stored.is_maybe() {
            value = mir::Expression::Some(Box::new(value));
        }

        let locked = Self::statics_written(body, &written);
        let mut written = write(written, value);
        if let Some((object, class)) = locked {
            written = mir::Expression::Locked(Box::new(object), class, Box::new(written));
        }
        Ok(match old {
            Some(old) => (mir::Expression::Then(Box::new(written), Box::new(mir::Expression::Local(old))), stored),
            None => (written, stored),
        })
    }

    /// An operator on two values, which turns the `int` side of a mixed pair into a `float`.
    fn binary(
        &self,
        expression: &Expression<'_>,
        operator: mir::Binary,
        sides: (Type, Type),
        mut lhs: mir::Expression,
        mut rhs: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = match sides {
            (Type::Int, Type::Float) => {
                lhs = mir::Expression::IntToFloat(Box::new(lhs));
                Type::Float
            }
            (Type::Float, Type::Int) => {
                rhs = mir::Expression::IntToFloat(Box::new(rhs));
                Type::Float
            }
            (left, right) if left == right => left,
            _ => return self.refuse(expression, "An operator on two types"),
        };
        let compiled = match kind {
            Type::Int | Type::Small(_) => true,
            Type::Float => matches!(
                operator,
                mir::Binary::Add
                    | mir::Binary::Subtract
                    | mir::Binary::Multiply
                    | mir::Binary::Divide
                    | mir::Binary::Equal
                    | mir::Binary::NotEqual
                    | mir::Binary::Less
                    | mir::Binary::LessOrEqual
                    | mir::Binary::Greater
                    | mir::Binary::GreaterOrEqual
                    | mir::Binary::Compare
            ),
            Type::Bool | Type::Object | Type::Struct(_) => {
                matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual)
            }
            Type::List(_)
            | Type::Table { .. }
            | Type::Packed(_)
            | Type::Function(_)
            | Type::Tuple(_)
            | Type::Async
            | Type::Array
            | Type::Mixed => false,
            Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => {
                matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual)
            }
            // `+` joins two `string`s.
            Type::Text => matches!(
                operator,
                mir::Binary::Add
                    | mir::Binary::Equal
                    | mir::Binary::NotEqual
                    | mir::Binary::Less
                    | mir::Binary::LessOrEqual
                    | mir::Binary::Greater
                    | mir::Binary::GreaterOrEqual
                    | mir::Binary::Compare
            ),
        };
        if !compiled {
            return self.refuse(expression, "This operator on these values");
        }
        if kind == Type::Text && operator == mir::Binary::Add {
            return Ok(mir::Expression::Join(vec![lhs, rhs]));
        }

        Ok(mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)))
    }

    /// What the call of a member of a collection reads more than once: the collection, or the object whose field a
    /// member that changes it changes.
    fn read_again<'call, 'code>(
        &self,
        body: &Body<'_>,
        expression: &'call Expression<'code>,
    ) -> Result<Option<&'call Expression<'code>>, Unsupported> {
        let Expression::Call(Call::Method(MethodCall {
            object,
            method: ClassLikeMemberSelector::Identifier(name),
            ..
        })) = expression
        else {
            return Ok(None);
        };
        let reads = matches!(name.value, b"max" | b"min" | b"toList" | b"sortedBy" | b"filter");
        let changes = matches!(
            name.value,
            b"removeLast" | b"removeFirst" | b"removeAt" | b"removeAll" | b"remove" | b"insert" | b"set" | b"getOrPut"
        );
        if !reads && !changes
            || matches!(object, Expression::GenericClass(_) | Expression::Self_(_) | Expression::SuperOf(_))
        {
            return Ok(None);
        }
        let walks = !matches!(name.value, b"max" | b"min") && reads;
        if !(self.table_of(body, object)?.is_some() || !walks && self.is_list(body, object)) {
            return Ok(None);
        }
        if reads {
            return Ok(Some(object));
        }
        let mut place = *object;
        loop {
            place = match place.unparenthesized() {
                // A class's name is no object, so nothing of it is held.
                Expression::Access(Access::Property(access)) => {
                    return Ok(self.named_class(body, access.object).is_none().then_some(access.object));
                }
                Expression::ArrayAccess(access) => access.array,
                _ => return Ok(None),
            };
        }
    }

    /// A call of a method, on an object, on `this` or on a class's name.
    /// `receiver` is the object of a `?.` call, which is kept and not null where the call runs.
    fn call(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        receiver: Option<mir::Expression>,
    ) -> Result<mir::Expression, Unsupported> {
        let Some(read) = self.read_again(body, expression)?.filter(|_| receiver.is_none()) else {
            return self.called(body, expression, receiver);
        };
        if body.captured.iter().any(|(span, _)| *span == read.span()) {
            return self.called(body, expression, receiver);
        }
        let value = self.expression(body, read)?;
        if is_kept(&value) {
            return self.called(body, expression, receiver);
        }
        let kind = self.type_of(body, read)?;
        let held = body.temporary(kind);
        body.captured.push((read.span(), held));
        let called = self.called(body, expression, receiver);
        body.captured.pop();
        let first = mir::Expression::Assign(held, Box::new(value));

        Ok(mir::Expression::Then(Box::new(first), Box::new(called?)))
    }

    /// [`Front::call`], once what it reads more than once is held.
    fn called(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        receiver: Option<mir::Expression>,
    ) -> Result<mir::Expression, Unsupported> {
        let (object, name, arguments) = match expression {
            Expression::Call(Call::Method(call)) => (Some(call.object), &call.method, &call.argument_list),
            Expression::Call(Call::NullSafeMethod(call)) => (Some(call.object), &call.method, &call.argument_list),
            Expression::Call(Call::StaticMethod(call)) => (None, &call.method, &call.argument_list),
            _ => return self.refuse(expression, "This call"),
        };
        let ClassLikeMemberSelector::Identifier(name) = name else {
            return self.refuse(expression, "A call of a computed name");
        };
        if let Some(Expression::GenericClass(generic)) = object
            && name.value == b"parse"
            && (self.names_collection(generic.class) || self.parses_itself(body.tables, generic.class))
        {
            return self.parsed(body, expression, arguments);
        }
        // A struct or a class that declares no `parse` has the one the language gives it.
        if let Some(class) = object
            && name.value == b"parse"
            && matches!(class, Expression::ConstantAccess(_))
            && self.parses_itself(body.tables, class)
        {
            return self.parsed(body, expression, arguments);
        }
        // `Self` is no value, so a call on it is the call of a static method.
        let on_self = matches!(object, Some(Expression::Self_(_)));
        if on_self && body.this.is_some() {
            return self.refuse(expression, "A call on `Self` in an object's method");
        }
        let object = object.filter(|_| !on_self);
        // Only a generic class of the program has code of its own for each set of type arguments.
        if let Some(object @ Expression::GenericClass(_)) = object
            && !self.class_of(body, object).is_some_and(|instance| {
                body.tables.templates.get(&instance.class).is_some_and(|template| !template.type_parameters.is_empty())
            })
        {
            return self.refuse(expression, "A call on a type with type arguments, as `List<int>.parse(…)`,");
        }
        let tables = body.tables;
        let safely = receiver.is_some();
        if matches!(name.value, b"parallel" | b"parallelAtMost")
            && let Some(object) = object
            && self.names_async(object)
        {
            return self.run_at_once(body, expression, name.value, arguments);
        }
        if let Some(object) = object
            && self.holds_number(object)
        {
            if receiver.is_some() {
                return self.refuse(expression, "A call on a `Number` after `?.`");
            }
            return self.number_member(body, expression, object, name.value, Some(arguments));
        }
        if let Some(object) = object
            && self.is_weak_map(object)
        {
            return self.weak_map(body, expression, object, name.value, arguments);
        }
        if let Some(object) = object
            && names_global(object)
            && let Some(value) = self.array_function(body, expression, name.value, arguments)?
        {
            return Ok(value);
        }
        // `Engine.ask` is answered by PHP#'s engine, and a compiled program runs in none.
        if name.value == b"ask"
            && let Some(Expression::ConstantAccess(held)) = object
            && self.checked.names().resolve(&held.name).is_some_and(|name| name.eq_ignore_ascii_case(b"Mago\\Engine"))
        {
            self.plain_called(b"runtimeexception", b"");

            return Ok(mir::Expression::Runtime("sharp_engine_ask", Type::Mixed, Vec::new()));
        }
        if name.value == b"cases"
            && let Some(object) = object
            && let Some(found) = self.listed_cases(body, object)
        {
            return Ok(found);
        }
        if matches!(name.value, b"from" | b"tryFrom")
            && let Some(object) = object
            && let Some(found) = self.backed_case(body, expression, object, name.value, arguments)?
        {
            return Ok(found);
        }
        if name.value == b"cases"
            && arguments.arguments.is_empty()
            && let Some(object) = object
            && let Some(cases) = self.every_case(body, object)
        {
            return Ok(cases);
        }
        if let Some(object) = object
            && (names_global(object) || self.names_internal(object))
        {
            if !names_global(object)
                && let Some(value) = self.route_native(body, expression, name.value, arguments)?
            {
                return Ok(value);
            }
            if !names_global(object)
                && let Some((function, parameters)) = self.headers_native(body, name.value)
            {
                let values = self.arguments(body, expression, arguments, &parameters, None, &[])?;

                return Ok(mir::Expression::Call(function, values));
            }
            if !names_global(object)
                && let Some(value) = self.scope_native(body, expression, name.value, arguments)?
            {
                return Ok(value);
            }
            if self.names_internal(object)
                && let Some(value) = self.task_native(body, expression, name.value, arguments)?
            {
                return Ok(value);
            }
            if !names_global(object)
                && name.value == b"defaultValue"
                && let [Argument::Positional(declaring), Argument::Positional(method), Argument::Positional(position)] =
                    arguments.arguments.as_slice()
            {
                return self.default_value(body, declaring.value, method.value, position.value);
            }
            if self.names_internal(object)
                && name.value == b"propertyType"
                && let [Argument::Positional(read_on), Argument::Positional(property)] = arguments.arguments.as_slice()
            {
                return self.property_type(body, read_on.value, property.value);
            }
            if self.names_internal(object)
                && name.value == b"methodTypeParameters"
                && let [Argument::Positional(declaring), Argument::Positional(method)] = arguments.arguments.as_slice()
            {
                return self.method_type_parameters(body, [declaring.value, method.value]);
            }
            if self.names_internal(object)
                && name.value == b"makeGenericMethod"
                && let [Argument::Positional(declaring), Argument::Positional(method), Argument::Positional(given)] =
                    arguments.arguments.as_slice()
            {
                return self.generic_method(body, [declaring.value, method.value, given.value]);
            }
            if self.names_internal(object)
                && matches!(name.value, b"createDelegate" | b"createInvoker")
                && let [Argument::Positional(read_on), _, Argument::Positional(method), _, Argument::Positional(types)] =
                    arguments.arguments.as_slice()
            {
                let spreads = name.value == b"createInvoker";

                return self.invoker(body, expression, read_on.value, method.value, types.value, spreads);
            }
            if self.names_internal(object)
                && matches!(name.value, b"methodType" | b"methodVisibility" | b"parameters")
                && let [Argument::Positional(read_on), Argument::Positional(method)] = arguments.arguments.as_slice()
            {
                return self.method_read(body, name.value, read_on.value, method.value);
            }
            if self.names_internal(object)
                && name.value == b"constant"
                && let [Argument::Positional(declaring), Argument::Positional(constant)] =
                    arguments.arguments.as_slice()
            {
                return self.constant_value(body, declaring.value, constant.value);
            }
            if self.names_internal(object) && matches!(name.value, b"attributes" | b"attributeData") {
                let read: Vec<_> = arguments
                    .arguments
                    .iter()
                    .filter_map(|argument| match argument {
                        Argument::Positional(value) => Some(value.value),
                        Argument::Named(_) => None,
                    })
                    .collect();
                if let &[declaring, kind, member, index, wanted, ..] = read.as_slice() {
                    let data = name.value == b"attributeData";

                    return self.attributes_read(body, expression, data, [declaring, kind, member, index, wanted]);
                }
            }
            if self.names_internal(object)
                && name.value == b"entityMapping"
                && let [Argument::Positional(class)] = arguments.arguments.as_slice()
            {
                return self.entity_mapping(body, class.value);
            }
            if self.names_internal(object)
                && name.value == b"entityRow"
                && let [Argument::Positional(class), Argument::Positional(values)] = arguments.arguments.as_slice()
            {
                return self.entity_row(body, class.value, values.value);
            }
            if self.names_internal(object)
                && name.value == b"entityRowAt"
                && let [Argument::Positional(class), Argument::Positional(answer), Argument::Positional(row)] =
                    arguments.arguments.as_slice()
            {
                return self.entity_row_at(body, [class.value, answer.value, row.value]);
            }
            if self.names_internal(object)
                && name.value == b"createInstance"
                && let [Argument::Positional(of), Argument::Positional(values)] = arguments.arguments.as_slice()
            {
                return self.created(body, expression, of.value, values.value);
            }
            if self.names_internal(object)
                && matches!(name.value, b"read" | b"readProperty")
                && let [Argument::Positional(receiver), Argument::Positional(class), Argument::Positional(member)] =
                    arguments.arguments.as_slice()
            {
                return self.value_read(
                    body,
                    [receiver.value, class.value, member.value],
                    name.value == b"readProperty",
                );
            }
            if self.names_internal(object)
                && matches!(name.value, b"write" | b"fill")
                && let [
                    Argument::Positional(receiver),
                    Argument::Positional(class),
                    Argument::Positional(member),
                    Argument::Positional(value),
                ] = arguments.arguments.as_slice()
            {
                let values = [receiver.value, class.value, member.value, value.value];

                return self.value_written(body, values, name.value == b"fill");
            }
            if self.names_internal(object)
                && matches!(name.value, b"backingType" | b"variants")
                && let [Argument::Positional(class)] = arguments.arguments.as_slice()
                && let Some(fact) = self.class_fact(body, name.value, class.value, None)?
            {
                return Ok(fact);
            }
            if self.names_internal(object) && matches!(name.value, b"readField" | b"writeField") {
                let read: Vec<_> = arguments
                    .arguments
                    .iter()
                    .filter_map(|argument| match argument {
                        Argument::Positional(value) => Some(value.value),
                        Argument::Named(_) => None,
                    })
                    .collect();

                return self.field_used(body, &read);
            }
            if self.names_internal(object) && matches!(name.value, b"readField" | b"writeField") {
                let read: Vec<_> = arguments
                    .arguments
                    .iter()
                    .filter_map(|argument| match argument {
                        Argument::Positional(value) => Some(value.value),
                        Argument::Named(_) => None,
                    })
                    .collect();

                return self.field_used(body, &read);
            }
            if self.names_internal(object)
                && name.value == b"isAssignable"
                && let [Argument::Positional(given), Argument::Positional(wanted)] = arguments.arguments.as_slice()
            {
                return self.assignable(body, given.value, wanted.value);
            }
            if self.names_internal(object)
                && let Some((symbol, returns)) = match name.value {
                    b"typeKind" => Some(("sharp_class_kind", Type::Text)),
                    b"typeParts" => Some(("sharp_class_parts", Type::List(mir::Element::Counted))),
                    _ => None,
                }
                && let [Argument::Positional(of)] = arguments.arguments.as_slice()
            {
                let value = self.expression(body, of.value)?;

                return Ok(mir::Expression::Runtime(symbol, returns, vec![value]));
            }
            if self.names_internal(object)
                && name.value == b"makeGenericType"
                && let [Argument::Positional(of), Argument::Positional(given)] = arguments.arguments.as_slice()
            {
                return self.generic_type(body, of.value, given.value);
            }
            // `TestServer` runs the app's front controller on a context it made.
            if self.names_internal(object)
                && name.value == b"runFront"
                && let [Argument::Positional(_), Argument::Positional(context)] = arguments.arguments.as_slice()
                && let Some(front) = tables.front
            {
                let context = self.expression(body, context.value)?;

                return Ok(mir::Expression::Call(front, vec![context]));
            }
            if self.names_internal(object) && name.value == b"parseAs" {
                return self.parsed_as(body, expression, arguments);
            }
            // PHP's `get_class` of an object is the name its class value holds.
            if names_global(object)
                && name.value == b"get_class"
                && let [Argument::Positional(of)] = arguments.arguments.as_slice()
                && self.type_of(body, of.value)? == Type::Object
            {
                return Ok(mir::Expression::ClassOf(Box::new(self.expression(body, of.value)?)));
            }
            let builtin = if names_global(object) {
                builtins::function(name.value, arguments.arguments.len())
            } else {
                builtins::internal(name.value, arguments.arguments.len())
            };
            let Some(mut builtin) = builtin else {
                if names_global(object)
                    && let Some(call) = self.table_call(body, expression, name.value, arguments)?
                {
                    return Ok(call);
                }
                return self.refuse(expression, "A call of this PHP function or native");
            };
            if builtin.symbol == builtins::INCLUDE_GLOBAL {
                self.used.borrow_mut().insert(Specialization(Use::IncludesFiles));
            }
            // A built-in of a `string` takes no `List` or `Map` in its place, as `str_replace` may be given: the
            // runtime's table answers that call.
            if names_global(object) {
                for (argument, parameter) in arguments.arguments.iter().zip(builtin.parameters) {
                    if let Argument::Positional(argument) = argument
                        && *parameter == Type::Text
                        && matches!(self.type_of(body, argument.value)?, Type::List(_) | Type::Table { .. })
                    {
                        return match self.table_call(body, expression, name.value, arguments)? {
                            Some(call) => Ok(call),
                            None => self.refuse(expression, "A call of this PHP function or native"),
                        };
                    }
                }
            }
            if name.value == b"intval"
                && names_global(object)
                && let [Argument::Positional(first)] = arguments.arguments.as_slice()
                && self.type_of(body, first.value)? == Type::Float
            {
                return Ok(mir::Expression::FloatToInt(Box::new(self.expression(body, first.value)?)));
            }
            if name.value == b"abs"
                && let Some(Argument::Positional(first)) = arguments.arguments.first()
                && self.type_of(body, first.value)? == Type::Int
            {
                builtin = builtins::INT_ABS;
            }
            if names_global(object)
                && let [Argument::Positional(first), Argument::Positional(_)] = arguments.arguments.as_slice()
                && let Some(floats) = builtins::of_floats(name.value)
                && self.type_of(body, first.value)? == Type::Float
            {
                builtin = floats;
            }
            if builtin.symbol == "sharp_intval"
                && let Some(Argument::Positional(first)) = arguments.arguments.first()
                && self.type_of(body, first.value)? != Type::Text
            {
                return self.refuse(expression, "`intval` of other than a `string`");
            }
            let mut variadic = matches!(builtin.symbol, "sharp_sprintf_values" | "sharp_pack").then_some(Type::Mixed);
            // `pack` of a spread `List<int>` takes the list as it is.
            if builtin.symbol == "sharp_pack"
                && let Some(Argument::Positional(spread)) = arguments.arguments.iter().nth(1)
                && spread.ellipsis.is_some()
                && matches!(
                    self.concrete(self.checked.types().expression_type(spread.value), body.arguments),
                    Some(Concrete::List(element)) if matches!(*element, Concrete::Value(Type::Int))
                )
            {
                builtin = builtins::PACK_INTS;
                variadic = Some(Type::Int);
            }
            if builtin.symbol == "sharp_compare"
                && let Some(order) = self.key_order(body, arguments)?
            {
                return Ok(order);
            }
            let mut values = self.arguments(body, expression, arguments, builtin.parameters, variadic, &[])?;

            // A `Hashed` hashes and checks a string as it is, and any other value's stored text.
            if matches!(builtin.symbol, "sharp_hash_value" | "sharp_verify_hash")
                && let Some(value) = values.pop()
            {
                let flags = mir::Expression::Int(STORED_JSON_FLAGS);
                let text = mir::Expression::Runtime("sharp_hashed_text", Type::Text, vec![value, flags]);
                values.push(json_written(body, text, Type::Text));
            }

            if builtin.symbol == "sharp_byte_values" {
                let bytes = arguments.arguments.first().is_some_and(|format| {
                    let Argument::Positional(format) = format else { return false };
                    matches!(format.value, Expression::Literal(Literal::String(text)) if text.value == Some(b"C*"))
                });
                if !bytes {
                    return self.refuse(expression, "`unpack` of a format other than `C*`");
                }
                values.remove(0);
            }

            // The pattern of `lines()` asks for no more than where each line ends.
            if builtin.symbol == "sharp_preg_split" && values.first() == Some(&mir::Expression::Text(LINES.to_vec())) {
                return Ok(mir::Expression::Runtime("sharp_text_lines", builtin.returns, values.split_off(1)));
            }

            if builtin.symbol == "sharp_preg_replace_counted" {
                let Some(mir::Expression::Local(count)) = values.pop() else {
                    return self.refuse(expression, "`preg_replace` that counts into other than a local");
                };
                let held = body.temporary(builtin.returns);
                let replaced = mir::Expression::Runtime(builtin.symbol, builtin.returns, values);
                let counted = mir::Expression::Runtime("sharp_preg_replaced", Type::Int, Vec::new());
                let kept = mir::Expression::Then(
                    Box::new(mir::Expression::Assign(count, Box::new(counted))),
                    Box::new(mir::Expression::Local(held)),
                );

                return Ok(mir::Expression::Then(
                    Box::new(mir::Expression::Assign(held, Box::new(replaced))),
                    Box::new(kept),
                ));
            }

            // What PHP writes through a reference, `preg_match`'s `$matches`, is read once the call is made.
            let matched = match builtin.symbol {
                "sharp_preg_match_groups" => Some(("sharp_preg_matched", builtins::GROUPS)),
                "sharp_preg_match_sets" => {
                    // `PREG_SET_ORDER` is 2.
                    if !matches!(values.pop(), Some(mir::Expression::Int(2))) {
                        return self.refuse(expression, "`preg_match_all` in an order other than `PREG_SET_ORDER`");
                    }
                    Some(("sharp_preg_sets", builtins::SETS))
                }
                _ => None,
            };
            let called = match matched {
                Some((taken, kind)) => {
                    let Some(mir::Expression::Local(groups)) = values.pop() else {
                        return self.refuse(expression, "A match that writes its groups into other than a local");
                    };
                    let held = body.temporary(builtin.returns);
                    let found = mir::Expression::Runtime(builtin.symbol, builtin.returns, values);
                    let taken = mir::Expression::Runtime(taken, kind, Vec::new());
                    let kept = mir::Expression::Then(
                        Box::new(mir::Expression::Assign(groups, Box::new(taken))),
                        Box::new(mir::Expression::Local(held)),
                    );

                    mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(found))), Box::new(kept))
                }
                None if builtin.symbol == "sharp_compare" => ordering::compared(values),
                None => mir::Expression::Runtime(builtin.symbol, builtin.returns, values),
            };

            match builtin.symbol {
                "sharp_json_encode" | "sharp_stored_value" | "sharp_yaml_encode" | "sharp_toml_encode" => {
                    return Ok(json_written(body, called, builtin.returns));
                }
                "sharp_json_decode" => return Ok(decoded(body, called, "sharp_json_failed", "sharp_json_error")),
                "sharp_resolve" => return Ok(resolved(body, called, builtin.returns)),
                builtins::INCLUDE_GLOBAL => return Ok(refused(body, called, mir::Exception::Io)),
                builtins::WRITE_ELEMENT => return Ok(refused(body, called, mir::Exception::Argument)),
                "sharp_yaml_decode" | "sharp_toml_decode" => {
                    return Ok(decoded(body, called, "sharp_document_failed", "sharp_document_error"));
                }
                _ => {}
            }

            return Ok(if builtin.missing {
                let held = body.temporary(builtin.returns);
                let none = mir::Expression::Binary(
                    mir::Binary::Less,
                    builtin.returns,
                    Box::new(mir::Expression::Assign(held, Box::new(called))),
                    Box::new(mir::Expression::Int(0)),
                );
                let found = mir::Expression::Some(Box::new(mir::Expression::Local(held)));

                mir::Expression::Conditional(
                    Box::new(none),
                    Box::new(mir::Expression::Null(builtin.kind())),
                    Box::new(found),
                )
            } else {
                called
            });
        }
        // `Enum.Case(…)` makes an object of the case's class.
        // With type arguments written, as `Result<int, E>.Ok(…)`, the case takes those, and otherwise the result's.
        let (enumeration, given_by) = match object {
            Some(Expression::GenericClass(generic)) => (generic.class, object),
            Some(object) => (object, Some(expression)),
            None => (expression, None),
        };
        if let Expression::ConstantAccess(class) = enumeration
            && let Some(given_by) = given_by
            && matches!(self.checked.names().binding(&class.name), Some(Binding::Class))
        {
            let class = self.checked.names().get(&class.name).to_ascii_lowercase();
            if let Some((case, _)) = self.data_case(body, given_by, &class, name.value) {
                let instance = Instance {
                    class: [class.as_slice(), b"\\", &name.value.to_ascii_lowercase()].concat(),
                    arguments: case.arguments.iter().map(|(_, argument)| argument.clone()).collect(),
                };
                let Some(constructor) = self.method_of(tables, &instance, CONSTRUCTOR, Vec::new()) else {
                    return self.refuse(expression, "This case");
                };
                let values = self.arguments(
                    body,
                    expression,
                    arguments,
                    &constructor.parameters,
                    constructor.variadic,
                    &constructor.optional,
                )?;

                return Ok(mir::Expression::New(case.id, constructor.id, values));
            }
        }
        // `super.name(…)` runs the method of the class above, on this object.
        if let Some(Expression::Parent(keyword)) = object {
            // A static method holds no object: its `Self` is the class it runs for, and its base is that class's.
            let own = || {
                let late = self.late_self.borrow().clone();
                late.or_else(|| {
                    Some(Instance { class: self.enclosing(keyword.span.start.offset)?, arguments: Vec::new() })
                })
            };
            let (this, base, from) = match self.base_of(body) {
                Some((this, base)) => (Some(this), base, None),
                None => {
                    let Some(own) = own() else {
                        return self.refuse(expression, "A call of a base method");
                    };
                    let Some(base) = tables.templates.get(&own.class).and_then(|template| template.base.clone()) else {
                        return self.refuse(expression, "A call of a base method");
                    };
                    (None, Instance { class: base, arguments: Vec::new() }, Some(own))
                }
            };
            // A base method that reads `Self` has a copy for the class that calls it.
            let copy = from.filter(|_| {
                tables
                    .templates
                    .get(&base.class)
                    .is_some_and(|template| template.late_clones.iter().any(|held| held == name.value))
            });
            let taken = match copy {
                Some(own) => tables.signatures.get(&(own, name.value.to_vec(), Vec::new())).map(Arc::clone),
                None => self.method_of(tables, &base, name.value, Vec::new()),
            };
            let Some(taken) = taken else {
                return self.refuse(expression, "A call of a base method");
            };
            let this = this.unwrap_or(mir::Expression::Null(Type::Object));
            let mut values = if taken.is_static { Vec::new() } else { vec![this] };
            values.append(&mut self.arguments(
                body,
                expression,
                arguments,
                &taken.parameters,
                taken.variadic,
                &taken.optional,
            )?);

            return Ok(mir::Expression::Call(taken.id, values));
        }
        // `super<Interface>.name(…)` runs the body the interface gives, on this object.
        if let Some(Expression::SuperOf(of)) = object {
            let interface = self.checked.names().get(&of.interface).to_ascii_lowercase();
            let implemented = body.this.as_ref().map_or_else(Vec::new, |(_, this)| Self::implemented_by(tables, this));
            let found = implemented.into_iter().find(|implemented| implemented.class == interface);
            let direct = found.map_or_else(Vec::new, |found| with_parents(&tables.interfaces, &found));
            let Some(taken) = given_body(&tables.interfaces, &tables.signatures, &direct, name.value) else {
                return self.refuse(expression, "A call of a base method");
            };
            let mut values = vec![mir::Expression::Local(mir::Local(0))];
            values.append(&mut self.arguments(body, expression, arguments, &taken.parameters, None, &[])?);

            return Ok(mir::Expression::Call(taken.id, values));
        }
        if let Some(object) = object
            && let Some((key, value)) = self.table_of(body, object)?
        {
            let (values, swapped) = self.in_parameter_order(expression, arguments)?;
            let values: Vec<_> = values.into_iter().map(|argument| argument.value).collect();
            let member = matches!(
                name.value,
                b"count" | b"isEmpty" | b"isNotEmpty" | b"get" | b"set" | b"has" | b"keys" | b"values" | b"remove"
            );
            if value == Some(Type::Mixed) && !member {
                return self.refuse(expression, "This method of a `Map` of `Any?`");
            }
            if self.keyed_by_members(body, object)
                && (!member && !matches!(name.value, b"add" | b"contains") || name.value == b"keys")
            {
                return self.refuse(expression, "This method of a `Map` or a `Set` keyed by members or sets");
            }
            let changes = matches!(name.value, b"set" | b"add" | b"remove" | b"getOrPut");
            if changes {
                if receiver.is_some() {
                    return self.refuse(expression, "A change after `?.`");
                }
                let place = Box::new(self.place(body, object)?);
                let held = match values.first() {
                    Some(held) => Box::new(self.expression_as(body, held, Some(key))?),
                    None => return self.refuse(expression, "A change with no argument"),
                };

                return Ok(match (name.value, value, values.get(1)) {
                    (b"set", Some(value), Some(written)) => {
                        let written = self.expression_as(body, written, Some(value))?;
                        let (held, written) =
                            if swapped { run_before(body, value, written, *held) } else { (*held, written) };
                        mir::Expression::Put(place, Box::new(held), Some(Box::new(written)), key)
                    }
                    (b"add", None, None) => mir::Expression::Put(place, held, None, key),
                    (b"getOrPut", Some(value), Some(made)) if !value.is_maybe() => {
                        let kind = self.type_of(body, made)?;
                        let taken = function_of(kind)
                            .filter(|(parameters, returns)| parameters.is_empty() && *returns == Some(value));
                        if taken.is_none() {
                            return self.refuse(expression, "A default of this type");
                        }
                        let function = self.expression_as(body, made, Some(kind))?;
                        let made = mir::Expression::Invoke(0, Some(value), vec![function]);
                        let map = self.expression(body, object)?;
                        let kept = body.temporary(key);
                        let read = || mir::Expression::Local(kept);
                        let has = mir::Expression::Assign(kept, held);
                        let has = mir::Expression::Has(Box::new(map.clone()), Box::new(has), key);
                        let put = mir::Expression::Put(place, Box::new(read()), Some(Box::new(made)), key);
                        let added =
                            mir::Expression::Then(Box::new(put), Box::new(stored(map.clone(), read(), key, value)));
                        let found = stored(map, read(), key, value);
                        mir::Expression::Conditional(Box::new(has), Box::new(found), Box::new(added))
                    }
                    (b"remove", _, None) => mir::Expression::Remove(place, held, key),
                    _ => return self.refuse(expression, "This method of a `Map` or a `Set`"),
                });
            }
            let table = Box::new(match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            });
            let size = mir::Expression::Size;
            let zero = Box::new(mir::Expression::Int(0));

            return Ok(match (name.value, value, values.as_slice()) {
                (b"count", _, []) => size(table),
                (b"isEmpty", _, []) => {
                    mir::Expression::Binary(mir::Binary::Equal, Type::Int, Box::new(size(table)), zero)
                }
                (b"isNotEmpty", _, []) => {
                    mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, Box::new(size(table)), zero)
                }
                (b"get", Some(value), [held]) => {
                    let held = self.expression_as(body, held, Some(key))?;
                    mir::Expression::Lookup(table, Box::new(held), key, value)
                }
                (b"has", Some(_), [held]) | (b"contains", None, [held]) => {
                    mir::Expression::Has(table, Box::new(self.expression_as(body, held, Some(key))?), key)
                }
                (b"keys", Some(_), []) | (b"toList", None, []) => mir::Expression::Keys(table, key, None),
                (b"toList", Some(value), []) => {
                    let keys = mir::Expression::Keys(table.clone(), key, None);
                    let pairs = self.pairs(body, key, value);
                    mir::Expression::Call(pairs, vec![keys, *table])
                }
                // No `List` holds a `T?` yet.
                (b"values", Some(value), [])
                    if matches!(self.type_of(body, expression), Ok(Type::List(element)) if element == value.element())
                        && !value.is_maybe()
                        && !self.holds_null(body, object) =>
                {
                    mir::Expression::Values(table, value, None)
                }
                // A `Map` of a `T?` reads its values as the values of any type a `List` of a `T?` holds.
                (b"sortedBy", Some(value), [argument]) if value.is_maybe() || self.holds_null(body, object) => {
                    let values = self.mixed_values(body, key, value);
                    let keys = mir::Expression::Keys(table.clone(), key, None);
                    let source = mir::Expression::Call(values, vec![keys, *table]);
                    return self.walked(body, expression, b"sortedBy", source, Type::Mixed, Some(argument));
                }
                // A `Map`'s members read its values, and a `Set`'s its values, which are its keys.
                (
                    walked @ (b"map" | b"sumOf" | b"any" | b"first" | b"firstOrNull" | b"sortedBy" | b"associateBy"
                    | b"groupBy"),
                    Some(value),
                    [argument],
                ) if !value.is_maybe() && !self.holds_null(body, object) => {
                    let source = mir::Expression::Values(table, value, None);
                    return self.walked(body, expression, walked, source, value, Some(argument));
                }
                (
                    walked @ (b"map" | b"sumOf" | b"any" | b"first" | b"firstOrNull" | b"sortedBy" | b"filter"),
                    None,
                    [argument],
                ) => {
                    let walked = if walked == b"filter" { b"filterElements" } else { walked };
                    let source = mir::Expression::Keys(table, key, None);
                    return self.walked(body, expression, walked, source, key, Some(argument));
                }
                (b"filter", Some(value), [argument]) if !value.is_maybe() => {
                    let kind = self.type_of(body, argument)?;
                    let taken = function_of(kind)
                        .filter(|(parameters, returns)| *parameters == [value] && *returns == Some(Type::Bool));
                    if taken.is_none() {
                        return self.refuse(expression, "A function of this type over a `Map`");
                    }
                    let function = self.expression_as(body, argument, Some(kind))?;
                    let walk = body.tables.filter_entries(key, value, kind);
                    let keys = mir::Expression::Keys(table.clone(), key, None);
                    mir::Expression::Call(walk, vec![keys, function, *table])
                }
                (b"union" | b"intersect" | b"subtract" | b"isSubsetOf", None, [other]) => {
                    if self.keyed_by_members(body, object) {
                        return self.refuse(expression, "This method of a `Set` of these values");
                    }
                    let set = Type::Table { text: key == Type::Text, values: mir::Element::Word };
                    let other = self.expression_as(body, other, Some(set))?;
                    let keys = |table| mir::Expression::Keys(Box::new(table), key, None);
                    // A union adds the other set's values to this one. Each other member walks this set's values.
                    let (source, taken) =
                        if name.value == b"union" { (keys(other), *table) } else { (keys(*table), other) };
                    let Some(walk) = body.tables.walk(name.value, key, Some((set, key)), None) else {
                        return self.refuse(expression, "This method of a `Set` of these values");
                    };
                    mir::Expression::Call(walk, vec![source, taken])
                }
                _ => return self.refuse(expression, "This method of a `Map` or a `Set`"),
            });
        }
        if let Some(object) = object
            && self.is_list(body, object)
            && !self.runs_library(expression, name.value)
        {
            let element = self.element_of(body, object)?;
            // The runtime has no other function over values of any type.
            let kept = matches!(
                name.value,
                b"count"
                    | b"isEmpty"
                    | b"isNotEmpty"
                    | b"add"
                    | b"getOrNull"
                    | b"map"
                    | b"filter"
                    | b"any"
                    | b"first"
                    | b"firstOrNull"
                    | b"last"
                    | b"clear"
                    | b"removeAll"
                    | b"sortedBy"
                    | b"sortedByDescending"
            );
            if element == Type::Mixed && !kept && !lists::MEMBERS.contains(&name.value) {
                return self.refuse(expression, "This method of a `List` of `Any?`");
            }
            let null_safe = receiver.is_some();
            let list = Box::new(match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            });
            let (values, swapped) = self.in_parameter_order(expression, arguments)?;
            if element == Type::Mixed && lists::MEMBERS.contains(&name.value) {
                let name = name.value;
                return self.nullable_list_member(body, expression, name, object, *list, &values, swapped, null_safe);
            }
            let mut values = values.into_iter();
            let count = mir::Expression::Count;
            let zero = Box::new(mir::Expression::Int(0));

            return Ok(match (name.value, values.next(), values.next()) {
                (b"count", None, _) => count(list),
                (b"toList", None, _) => *list,
                (b"isEmpty", None, _) => {
                    mir::Expression::Binary(mir::Binary::Equal, Type::Int, Box::new(count(list)), zero)
                }
                (b"isNotEmpty", None, _) => {
                    mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, Box::new(count(list)), zero)
                }
                (b"getOrNull", Some(index), None) => {
                    let index = Box::new(self.expression(body, index.value)?);
                    let found = mir::Expression::Find(list, index, element);

                    self.narrowed(body, expression, element, found)
                }
                (b"last", None, _) => {
                    let found = self.walked(body, expression, b"last", *list, element, None)?;

                    self.narrowed(body, expression, element, found)
                }
                (extreme @ (b"max" | b"min"), None, _) if element == Type::Int => {
                    let symbol = if extreme == b"max" { "sharp_max" } else { "sharp_min" };
                    let empty = is_empty((*list).clone());
                    let extreme = mir::Expression::Runtime(symbol, Type::Int, vec![*list]);
                    mir::Expression::Conditional(Box::new(empty), Box::new(empty_list(element)), Box::new(extreme))
                }
                (b"clear", None, _) => {
                    let place = self.changed(body, expression, object, null_safe)?;
                    mir::Expression::Mutate(clearing(element), place, Vec::new(), None)
                }
                (b"removeLast" | b"removeFirst", None, _) => {
                    let place = self.changed(body, expression, object, null_safe)?;
                    let at = if name.value == b"removeFirst" {
                        mir::Expression::Int(0)
                    } else {
                        let count = Box::new(mir::Expression::Count(list.clone()));
                        mir::Expression::Binary(
                            mir::Binary::Subtract,
                            Type::Int,
                            count,
                            Box::new(mir::Expression::Int(1)),
                        )
                    };
                    let removed = mir::Expression::Mutate(removing(element), place, vec![at], Some(element));
                    let empty = Box::new(is_empty(*list));
                    mir::Expression::Conditional(empty, Box::new(empty_list(element)), Box::new(removed))
                }
                (b"removeAt", Some(at), None) => {
                    let place = self.changed(body, expression, object, null_safe)?;
                    let held = body.temporary(Type::Int);
                    let at = self.expression_as(body, at.value, Some(Type::Int))?;
                    let past = outside(held, at, (*list).clone(), mir::Binary::GreaterOrEqual);
                    let removed = mir::Expression::Mutate(
                        removing(element),
                        place,
                        vec![mir::Expression::Local(held)],
                        Some(element),
                    );
                    let removed = mir::Expression::Conditional(
                        Box::new(past),
                        Box::new(missing_index(held, element)),
                        Box::new(removed),
                    );
                    let empty = Box::new(is_empty(*list));
                    mir::Expression::Conditional(empty, Box::new(empty_list(element)), Box::new(removed))
                }
                (b"insert", Some(at), Some(value)) => {
                    let place = self.changed(body, expression, object, null_safe)?;
                    let held = body.temporary(Type::Int);
                    let at = self.expression_as(body, at.value, Some(Type::Int))?;
                    let value = self.expression_as(body, value.value, Some(element))?;
                    let (at, value) = if swapped { run_before(body, element, value, at) } else { (at, value) };
                    let past = outside(held, at, *list, mir::Binary::Greater);
                    let symbol = match element.element() {
                        mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => "sharp_list_insert_words",
                        mir::Element::Byte => "sharp_list_insert_bytes",
                        mir::Element::Counted | mir::Element::Flat(_) => "sharp_list_insert_references",
                        mir::Element::Mixed => return self.refuse(expression, "`insert` of a `List` of `Any?`"),
                    };
                    let inserted = mir::Expression::Mutate(
                        symbol,
                        place,
                        vec![mir::Expression::Local(held), value],
                        Some(Type::Bool),
                    );
                    mir::Expression::Conditional(
                        Box::new(past),
                        Box::new(missing_index(held, Type::Bool)),
                        Box::new(inserted),
                    )
                }
                (b"remove", Some(value), None) => {
                    let symbol = match element {
                        Type::Int => "sharp_list_remove_int",
                        Type::Float => "sharp_list_remove_float",
                        Type::Bool => "sharp_list_remove_bool",
                        Type::Text => "sharp_list_remove_text",
                        _ => {
                            let kind = self.type_of(body, object)?;
                            let held = self.concrete(self.checked.types().expression_type(object), body.arguments);
                            let found = match &held {
                                Some(Concrete::List(held)) => body.tables.list_position(kind, held, element),
                                _ => None,
                            };
                            let Some(function) = found else {
                                return self.refuse(expression, "`remove` of a `List` of these values");
                            };
                            let place = self.changed(body, expression, object, null_safe)?;
                            let value = self.expression_as(body, value.value, Some(element))?;
                            let at = body.temporary(Type::Int);
                            let found = mir::Expression::Call(function, vec![(*list).clone(), value]);
                            let found = Box::new(mir::Expression::Assign(at, Box::new(found)));
                            let missing = mir::Expression::Binary(
                                mir::Binary::Less,
                                Type::Int,
                                found,
                                Box::new(mir::Expression::Int(0)),
                            );
                            let at = vec![mir::Expression::Local(at)];
                            let removed = mir::Expression::Mutate(removing(element), place, at, Some(element));
                            let gone = mir::Expression::Then(Box::new(removed), Box::new(mir::Expression::Bool(true)));

                            return Ok(mir::Expression::Conditional(
                                Box::new(missing),
                                Box::new(mir::Expression::Bool(false)),
                                Box::new(gone),
                            ));
                        }
                    };
                    let place = self.changed(body, expression, object, null_safe)?;
                    let value = self.expression_as(body, value.value, Some(element))?;
                    mir::Expression::Mutate(symbol, place, vec![value], Some(Type::Bool))
                }
                (b"set", Some(at), Some(value)) => {
                    let place = self.changed(body, expression, object, null_safe)?;
                    let held = body.temporary(Type::Int);
                    let at = self.expression_as(body, at.value, Some(Type::Int))?;
                    let value = self.expression_as(body, value.value, Some(element))?;
                    let (at, value) = if swapped { run_before(body, element, value, at) } else { (at, value) };
                    let past = outside(held, at, *list, mir::Binary::GreaterOrEqual);
                    let symbol = match element.element() {
                        mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => "sharp_list_set_words",
                        mir::Element::Byte => "sharp_list_set_bytes",
                        mir::Element::Counted | mir::Element::Flat(_) => "sharp_list_set_references",
                        mir::Element::Mixed => "sharp_list_set_mixed",
                    };
                    let index = mir::Expression::Local(held);
                    let replaced = mir::Expression::Mutate(symbol, place, vec![index, value], Some(element));
                    mir::Expression::Conditional(
                        Box::new(past),
                        Box::new(missing_index(held, element)),
                        Box::new(replaced),
                    )
                }
                (b"removeAll", Some(argument), None) => {
                    let place = self.changed(body, expression, object, null_safe)?;
                    let count = Box::new(mir::Expression::Count(list.clone()));
                    let kept = self.walked(body, expression, b"reject", *list, element, Some(argument.value))?;
                    let written = match *place {
                        mir::Place::Element(..) => {
                            return self.refuse(expression, "`removeAll` on a `List` in a `List`");
                        }
                        mir::Place::Local(local) => mir::Expression::Assign(local, Box::new(kept)),
                        mir::Place::Field(held, class, index) => {
                            mir::Expression::SetField(Box::new(held), class, index, Box::new(kept))
                        }
                    };
                    let left = Box::new(mir::Expression::Count(Box::new(written)));
                    mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, count, left)
                }
                (walked @ (b"toSet" | b"entries"), None, _) => {
                    return self.walked(body, expression, walked, *list, element, None);
                }
                (
                    walked @ (b"map"
                    | b"filter"
                    | b"any"
                    | b"sumOf"
                    | b"first"
                    | b"firstOrNull"
                    | b"indexOf"
                    | b"minBy"
                    | b"maxBy"
                    | b"associateBy"
                    | b"sortedBy"
                    | b"sortedByDescending"
                    | b"flatMap"
                    | b"sortedWith"
                    | b"groupBy"),
                    Some(argument),
                    None,
                ) => {
                    let gives_one = matches!(walked, b"first" | b"firstOrNull");
                    let found = self.walked(body, expression, walked, *list, element, Some(argument.value))?;
                    if !gives_one {
                        return Ok(found);
                    }

                    self.narrowed(body, expression, element, found)
                }
                (b"reversed", None, _) => {
                    let symbol = match element {
                        Type::Int | Type::Float => "sharp_list_reversed_words",
                        Type::Bool => "sharp_list_reversed_bytes",
                        _ if element.is_counted() => "sharp_list_reversed_references",
                        _ => return self.refuse(expression, "`reversed` of a `List` of these values"),
                    };
                    mir::Expression::Runtime(symbol, Type::List(element.element()), vec![*list])
                }
                (b"contains", Some(value), None) => {
                    let symbol = match element {
                        Type::Int => "sharp_list_has_int",
                        Type::Float => "sharp_list_has_float",
                        Type::Bool => "sharp_list_has_bool",
                        Type::Text => "sharp_list_has_text",
                        _ => {
                            let kind = self.type_of(body, object)?;
                            let held = self.concrete(self.checked.types().expression_type(object), body.arguments);
                            let found = match &held {
                                Some(Concrete::List(held)) => body.tables.list_position(kind, held, element),
                                _ => None,
                            };
                            let Some(function) = found else {
                                return self.refuse(expression, "`contains` of a `List` of these values");
                            };
                            let value = self.expression_as(body, value.value, Some(element))?;
                            let at = Box::new(mir::Expression::Call(function, vec![*list, value]));
                            let zero = Box::new(mir::Expression::Int(0));

                            return Ok(mir::Expression::Binary(mir::Binary::GreaterOrEqual, Type::Int, at, zero));
                        }
                    };
                    let value = self.expression_as(body, value.value, Some(element))?;
                    mir::Expression::Runtime(symbol, Type::Bool, vec![*list, value])
                }
                _ => return self.refuse(expression, "This method of a `List`"),
            });
        }
        if matches!(name.value, b"getMessage" | b"getPrevious" | b"getFile" | b"getLine")
            && let Some(object) = object
            && self.class_of(body, object).is_some_and(|instance| {
                // A `catch` of an exception class of plain PHP holds one too.
                Self::is_exception(tables, &instance)
                    || (!tables.templates.contains_key(&instance.class)
                        && self.codebase.is_instance_of(word(&instance.class), word("throwable")))
            })
        {
            let exception = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };

            return Ok(match name.value {
                b"getMessage" => mir::Expression::ExceptionMessage(Box::new(exception)),
                b"getFile" => mir::Expression::Runtime("sharp_exception_file", Type::Text, vec![exception]),
                b"getLine" => mir::Expression::Runtime("sharp_exception_line", Type::Int, vec![exception]),
                _ => mir::Expression::ExceptionPrevious(Box::new(exception)),
            });
        }
        // A tuple's element that holds a function is called by its name.
        if let Some(object) = object
            && let Some((class, index, kind @ Type::Function(_))) = self.element_member(body, object, name.value)
        {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            let callee = mir::Expression::Field(Box::new(held), class, index);

            return self.called_value(body, expression, callee, kind, arguments);
        }
        // A field that holds a function is called as a method is.
        if let Some(object) = object
            && let Some(instance) = self.class_of(body, object)
            && let Some(info) = self.info(tables, &instance)
            && let Some((index, kind @ Type::Function(_))) = info.fields.get(name.value).copied()
        {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            let callee = mir::Expression::Field(Box::new(held), info.id, index);

            return self.called_value(body, expression, callee, kind, arguments);
        }
        let target =
            self.checked.types().call_target(expression).map(|target| target.class.as_bytes().to_ascii_lowercase());
        if target.as_deref() == Some(b"sharp\\classmembers")
            && name.value == b"name"
            && let Some(object) = object
        {
            let value = self.expression(body, object)?;

            return Ok(mir::Expression::Runtime("sharp_class_name", Type::Text, vec![value]));
        }
        if target.as_deref() == Some(b"sharp\\classmembers")
            && name.value == b"declared"
            && let [Argument::Positional(value)] = arguments.arguments.as_slice()
        {
            return self.declared_class(body, value.value);
        }
        if target.as_deref() == Some(b"sharp\\classmembers")
            && name.value == b"isInitialized"
            && let [Argument::Positional(declaring), Argument::Positional(member), Argument::Positional(receiver)] =
                arguments.arguments.as_slice()
        {
            return self.holds_value(body, [declaring.value, member.value, receiver.value]);
        }
        let given = match arguments.arguments.as_slice() {
            [] => Some(None),
            [Argument::Positional(value)] => Some(Some(value.value)),
            _ => None,
        };
        if target.as_deref() == Some(b"sharp\\classmembers")
            && let Some(given) = given
            && let Some(object) = object
            && let Some(fact) = self.class_fact(body, name.value, object, given)?
        {
            return Ok(fact);
        }
        if target.as_deref() == Some(b"sharp\\class")
            && let [Argument::Positional(value)] = arguments.arguments.as_slice()
        {
            return self.class_of_value(body, expression, value.value);
        }
        if target.as_deref() == Some(b"sharp\\method")
            && matches!(name.value, b"createDelegate" | b"createInvoker")
            && !self.checked.file().is_standard_library
            && let Some(object) = object
        {
            return self.invoker_of_app(body, expression, object, name.value == b"createInvoker");
        }
        if target.as_deref() == Some(b"sharp\\field")
            && matches!(name.value, b"get" | b"set")
            && !self.checked.file().is_standard_library
            && let Some(object) = object
        {
            let read: Vec<_> = arguments
                .arguments
                .iter()
                .filter_map(|argument| match argument {
                    Argument::Positional(value) => Some(value.value),
                    Argument::Named(_) => None,
                })
                .collect();

            return self.field_of_app(body, expression, object, &read);
        }
        if target.as_deref() == Some(b"sharp\\property")
            && matches!(name.value, b"get" | b"set")
            && !self.checked.file().is_standard_library
            && let Some(object) = object
        {
            let read: Vec<_> = arguments
                .arguments
                .iter()
                .filter_map(|argument| match argument {
                    Argument::Positional(value) => Some(value.value),
                    Argument::Named(_) => None,
                })
                .collect();

            return self.property_of_app(body, expression, object, &read);
        }
        let slot = target.as_ref().and_then(|class| self.called_slot(body, class, object, name.value));
        if let Some(slot) = slot {
            let Some(object) = object else {
                return self.refuse(expression, "A call of a method with no object");
            };
            let mut values = vec![match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            }];
            if let Some(target) = &target {
                self.slot_arguments(body, expression, arguments, &slot, target, name.value, &mut values)?;
            }
            let called = mir::Expression::Invoke(slot.index, slot.returns, values);

            return Ok(match slot.returns {
                Some(returns) if !safely => self.narrowed(body, expression, returns, called),
                _ => called,
            });
        }
        let types = self
            .checked
            .types()
            .inferred_type_arguments(expression)
            .unwrap_or_default()
            .iter()
            .map(|found| self.concrete(found, body.arguments))
            .collect::<Option<Vec<_>>>();
        let type_argument = object.filter(|object| {
            matches!(object, Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name), Some(Binding::TypeParameter { .. })))
        });
        let type_argument = type_argument.and_then(|object| self.named_class(body, object));
        let instance = target.clone().and_then(|class| {
            if type_argument.is_some() {
                return type_argument;
            }
            let object = object.and_then(|object| self.class_of(body, object));
            match object {
                Some(instance) if instance.class == class => Some(instance),
                // A case of an enum with data takes its enum's methods, with its type arguments.
                Some(instance)
                    if instance.class.strip_prefix(class.as_slice()).is_some_and(|case| case.starts_with(b"\\")) =>
                {
                    Some(Instance { class, arguments: instance.arguments })
                }
                // A call on a class's name, which is compiled for a class that has no type parameters.
                _ => tables
                    .templates
                    .get(&class)
                    .filter(|template| template.type_parameters.is_empty())
                    .map(|_| Instance { class, arguments: Vec::new() }),
            }
        });
        let instance = match instance {
            Some(instance) => {
                let Some(class) = inheritance::only_implementation(&tables.templates, &instance.class, name.value)
                else {
                    return self.refuse(expression, "A call of a generic method that more than one class has");
                };

                Some(Instance { class, arguments: instance.arguments })
            }
            None => None,
        };
        let signature = instance.zip(types).and_then(|(instance, types)| {
            let generic = tables
                .templates
                .get(&instance.class)?
                .methods
                .iter()
                .any(|method| method.name == name.value && !method.type_parameters.is_empty());

            self.method_of(tables, &instance, name.value, if generic { types } else { Vec::new() })
        });
        let Some(signature) = signature else {
            if let Some(called) = self.plain_call(body, expression, object, receiver, name.value, arguments)? {
                return Ok(called);
            }
            return self.refuse(expression, "A call of a method that is not the program's");
        };
        let names_a_class = |object: &Expression<'_>| {
            matches!(object, Expression::GenericClass(_))
                || matches!(object, Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name),
                    Some(Binding::Class | Binding::TypeParameter { .. })))
        };
        let names_this = |object: &Expression<'_>| {
            matches!(object, Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name), Some(Binding::This)))
        };
        // `Self` is the class the method is called on, and the method is compiled for the class that declares it.
        let late = signature.is_static
            && target
                .as_ref()
                .and_then(|class| tables.templates.get(class))
                .is_some_and(|template| template.late.iter().any(|method| method == name.value));
        let calls_its_own = matches!(object, Some(Expression::ConstantAccess(called))
            if matches!(self.checked.names().binding(&called.name), Some(Binding::Class))
                && target.as_deref() == Some(&*self.checked.names().get(&called.name).to_ascii_lowercase()));
        // A method that calls on `Self` is itself only called on the class that declares it.
        let signature = if late && !calls_its_own && !on_self {
            // The method runs once for each class below its own, when it reads `Self` only to make an object.
            let called = match object {
                Some(Expression::ConstantAccess(called))
                    if matches!(self.checked.names().binding(&called.name), Some(Binding::Class)) =>
                {
                    Some(self.checked.names().get(&called.name).to_ascii_lowercase())
                }
                _ => None,
            };
            let own = called.map(|class| (Instance { class, arguments: Vec::new() }, name.value.to_vec(), Vec::new()));
            match own.and_then(|key| tables.signatures.get(&key)) {
                Some(clone) if clone.id != signature.id => Arc::clone(clone),
                _ => {
                    return self.refuse(expression, "A call of a method that reads `Self` on other than its own class");
                }
            }
        } else {
            signature
        };
        let mut values = Vec::new();
        // An extension's method takes the value it is called on as its first argument.
        let extends = object.is_some_and(|object| !names_a_class(object))
            && target.and_then(|class| tables.templates.get(&class)).is_some_and(|template| {
                template.methods.iter().any(|method| method.name == name.value && method.receives)
            });
        let mut written_back = None;
        match object {
            Some(object) if extends && signature.by_ref.is_some() => {
                let held = match object.unparenthesized() {
                    Expression::ConstantAccess(name) => {
                        body.local(name.name.value()).filter(|local| body.cells.contains_key(local))
                    }
                    _ => None,
                };
                values.push(match (held, object.unparenthesized()) {
                    (Some(local), _) => mir::Expression::Local(local),
                    (None, Expression::Access(Access::Property(access)))
                        if self.written_through(body, access)?.is_none() =>
                    {
                        let (holder, class, index, _) = self.field(body, access)?;
                        written_back = Some((class, index));

                        holder
                    }
                    _ => return self.refuse(object, "A `ref` extension of other than a local or a field"),
                });
            }
            Some(object) if extends => values.push(match receiver {
                Some(receiver) => receiver,
                None => self.expression_as(body, object, signature.parameters.first().copied())?,
            }),
            Some(object) if !signature.is_static => values.push(match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            }),
            Some(object) if !names_this(object) && !names_a_class(object) => {
                return self.refuse(expression, "A call of a static method on an object");
            }
            None if !signature.is_static => {
                return self.refuse(expression, "A call of a method with no object");
            }
            _ => {}
        }
        values.append(&mut self.arguments(
            body,
            expression,
            arguments,
            signature.parameters.get(usize::from(extends)..).unwrap_or_default(),
            signature.variadic,
            &signature.optional,
        )?);
        let function = match (written_back, signature.by_ref) {
            (Some((class, index)), Some(held)) => Self::through_cell(tables, &signature, held, class, index),
            _ => signature.id,
        };
        let called = mir::Expression::Call(function, values);

        // A `?.` call's own type holds the null of its object, so its caller wraps what the method gives.
        Ok(match signature.returns {
            Some(returns) if !safely => self.narrowed(body, expression, returns, called),
            _ => called,
        })
    }

    /// The function that calls a `ref` extension on the field `index` of an object: it gives the method the field's value
    /// in a cell, and writes back what the cell holds however the method ends.
    fn through_cell(
        tables: &Tables,
        signature: &Signature,
        held: Type,
        class: mir::ClassId,
        index: usize,
    ) -> mir::FunctionId {
        let cell = tables.add_class(b"cell", vec![held], None);
        let mut locals = signature.parameters.clone();
        let parameters = locals.len();
        let holder = mir::Local(0);
        let kept = mir::Local(parameters);
        let result = mir::Local(parameters + 1);
        let returns = signature.returns.unwrap_or(Type::Bool);
        locals.extend([Type::Object, returns]);
        let read = |local| Box::new(mir::Expression::Local(local));
        let mut arguments = vec![mir::Expression::Local(kept)];
        arguments.extend((1..parameters).map(|place| mir::Expression::Local(mir::Local(place))));
        let applied = mir::Expression::Call(signature.id, arguments);
        let called = match signature.returns {
            Some(_) => mir::Statement::Set(result, applied),
            None => mir::Statement::Evaluate(applied),
        };
        let value = mir::Expression::Field(read(kept), cell, 0);
        let back = mir::Expression::SetField(read(holder), class, index, Box::new(value));
        let none = signature.returns.is_none().then_some(mir::Statement::Set(result, mir::Expression::Bool(true)));
        let field = mir::Expression::Field(read(holder), class, index);
        let mut body = vec![mir::Statement::Set(kept, cell_of(cell, field))];
        body.push(mir::Statement::Try {
            body: vec![called],
            catches: Vec::new(),
            finally: vec![mir::Statement::Evaluate(back)],
        });
        body.extend(none);
        body.push(mir::Statement::Return(Some(mir::Expression::Local(result))));
        // `holder` is the first parameter, whose type `signature` gives as the receiver's cell.
        locals[0] = Type::Object;

        tables.written("ref", parameters, locals, returns, body)
    }

    /// Whether the call of `name` on a `List` runs a method written in PHP#: an extension of the program's own, or one
    /// of the library's that no code here replaces.
    fn runs_library(&self, expression: &Expression<'_>, name: &[u8]) -> bool {
        self.checked.types().call_target(expression).is_some_and(|target| {
            !target.class.as_bytes().eq_ignore_ascii_case(b"Sharp\\ListMembers")
                || matches!(
                    name,
                    b"indexOfFirst"
                        | b"zip"
                        | b"windowed"
                        | b"partition"
                        | b"binarySearch"
                        | b"partitionPoint"
                        | b"distinct"
                        | b"slice"
                        | b"chunked"
                        | b"all"
                        | b"fold"
                        | b"toCsv"
                        | b"toBytes"
                        | b"parallel"
                )
        })
    }

    /// What one of PHP's functions over an array gives, for each that takes a `List` of any element, or none for any
    /// other function.
    fn array_function(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        if !matches!(name, b"array_slice" | b"array_reduce" | b"array_unique" | b"array_values") {
            return Ok(None);
        }
        let values: Vec<&Expression<'_>> = arguments
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Positional(argument) => Some(argument.value),
                _ => None,
            })
            .collect();
        let Some(source) = values.first().copied() else {
            return self.refuse(expression, "This call of a PHP function");
        };
        // `array_values` of a `List`, as `array_unique` gives, is that `List`. Of a `Map`, the runtime's table answers.
        if name == b"array_values" {
            let listed = match source.unparenthesized() {
                // What these give of a `List` is a `List`, though it is typed by its keys, as `List.distinct` reads it.
                Expression::Call(Call::Method(call)) if names_global(call.object) => matches!(
                    &call.method,
                    ClassLikeMemberSelector::Identifier(given) if matches!(given.value, b"array_unique" | b"array_slice")
                ),
                // A local holds what was compiled into it, where the checker types `unpack`'s list by its keys.
                Expression::ConstantAccess(local) if let Some((_, held)) = body.read(local.name.value()) => {
                    matches!(held, Type::List(_))
                }
                _ => matches!(self.type_of(body, source)?, Type::List(_)),
            };

            return if listed { self.expression(body, source).map(Some) } else { Ok(None) };
        }
        let element = self.element_of(body, source)?;
        let list = self.expression(body, source)?;
        let whole = Type::List(element.element());
        let references = match element.element() {
            mir::Element::Word | mir::Element::Maybe | mir::Element::Small(_) => 0,
            mir::Element::Byte => 1,
            mir::Element::Counted | mir::Element::Flat(_) => 2,
            mir::Element::Mixed if name == b"array_slice" => 3,
            mir::Element::Mixed => return self.refuse(expression, "This function over a `List` of `Any?`"),
        };

        Ok(Some(match (name, values.get(1), values.get(2)) {
            (b"array_slice", Some(start), Some(length)) => {
                let symbols = [
                    "sharp_list_slice_words",
                    "sharp_list_slice_bytes",
                    "sharp_list_slice_references",
                    "sharp_list_slice_mixed",
                ];
                let start = self.expression_as(body, start, Some(Type::Int))?;
                let length = self.expression_as(body, length, Some(Type::Int))?;

                mir::Expression::Given(symbols[references], whole, vec![list, start, length])
            }
            (b"array_reduce", Some(operation), Some(initial)) => {
                let kind = self.type_of(body, operation)?;
                let Some((_, Some(result))) = function_of(kind) else {
                    return self.refuse(expression, "A function of this type over a collection");
                };
                let operation = self.expression_as(body, operation, Some(kind))?;
                let initial = self.expression_as(body, initial, Some(result))?;
                let fold = body.tables.fold(element, kind, result);

                mir::Expression::Call(fold, vec![list, operation, initial])
            }
            (b"array_unique", _, _) if matches!(element, Type::Int | Type::Text) => {
                let Some(walk) = body.tables.walk(b"toSet", element, None, None) else {
                    return self.refuse(expression, "`distinct` of a `List` of these values");
                };

                mir::Expression::Keys(Box::new(mir::Expression::Call(walk, vec![list])), element, None)
            }
            _ => return self.refuse(expression, "`distinct` of a `List` of these values"),
        }))
    }

    /// The function the compiler writes for a native of `HttpHeaders` that throws or gives each header in turn, and
    /// the types it takes.
    fn headers_native(&self, body: &Body<'_>, name: &[u8]) -> Option<(mir::FunctionId, Vec<Type>)> {
        let tables = body.tables;
        let read = |local| mir::Expression::Local(mir::Local(local));
        let runtime = |symbol, returns, values| mir::Expression::Runtime(symbol, returns, values);
        let returned = |value| mir::Statement::Return(Some(value));

        match name {
            b"headers" => {
                let map = Type::Table { text: true, values: mir::Element::Counted };
                let refused = runtime("sharp_headers_refusal", Type::Text, vec![read(0)]);
                let empty = mir::Expression::Text(Vec::new());
                let holds =
                    mir::Expression::Binary(mir::Binary::NotEqual, Type::Text, Box::new(read(1)), Box::new(empty));
                let thrown = mir::Expression::Exception(mir::Exception::Argument, Box::new(read(1)));
                let body = vec![
                    mir::Statement::Set(mir::Local(1), refused),
                    mir::Statement::If {
                        condition: holds,
                        then: vec![mir::Statement::Throw(thrown)],
                        otherwise: Vec::new(),
                    },
                    returned(runtime("sharp_headers", Type::Mixed, vec![read(0)])),
                ];

                Some((tables.written("headers", 1, vec![map, Type::Text], Type::Mixed, body), vec![map]))
            }
            b"headerEntries" => {
                let strings = Type::List(Type::Text.element());
                let pair = [Type::Text, Type::Text];
                let class = tables.add_class(b"tuple", pair.to_vec(), None);
                let [names, values, index] = [0, 1, 2].map(mir::Local);
                let at = |list| mir::Expression::Index(Box::new(read(list)), Box::new(read(2)), Type::Text);
                let entry = mir::Expression::Initialize(
                    Box::new(mir::Expression::Allocate(class)),
                    class,
                    vec![(0, at(names.0)), (1, at(values.0))],
                );
                let count = mir::Expression::Count(Box::new(read(names.0)));
                let condition =
                    mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(read(index.0)), Box::new(count));
                let one = Box::new(mir::Expression::Int(1));
                let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(read(index.0)), one);
                let walk = vec![
                    mir::Statement::Set(index, mir::Expression::Int(0)),
                    mir::Statement::Loop {
                        condition,
                        body: vec![mir::Statement::Yield(entry)],
                        step: vec![mir::Statement::Set(index, next)],
                        test_first: true,
                    },
                ];
                let walked = tables.number_function();
                tables.write_function(
                    walked,
                    mir::Function {
                        name: format!("headerEntries${}", walked.0).into_bytes(),
                        parameters: 2,
                        locals: vec![strings, strings, Type::Int],
                        returns: None,
                        asynchronous: false,
                        yields: Some(tuple_type(pair.to_vec())),
                        body: walk,
                    },
                );
                let lists = vec![
                    runtime("sharp_header_names", strings, vec![read(0)]),
                    runtime("sharp_header_values", strings, vec![read(0)]),
                ];
                let body = vec![returned(mir::Expression::Call(walked, lists))];

                Some((tables.written("headerEntries", 1, vec![Type::Mixed], Type::Async, body), vec![Type::Mixed]))
            }
            _ => None,
        }
    }

    /// What a call of a native of `Database.transaction` gives, or none for any other native. The runtime keeps the
    /// dispatches each open transaction holds.
    fn scope_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &ArgumentList<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let tables = body.tables;
        let read = |local| mir::Expression::Local(mir::Local(local));
        let written = |name: &str, locals, returns, asynchronous, statements| {
            let number = tables.number_function();
            let function = mir::Function {
                name: format!("{name}${}", number.0).into_bytes(),
                parameters: 1,
                locals,
                returns,
                asynchronous,
                yields: None,
                body: statements,
            };
            tables.write_function(number, function);

            number
        };

        Ok(Some(match name {
            b"holdEmits" => mir::Expression::Runtime("sharp_emits_hold", Type::Int, Vec::new()),
            b"dropEmits" => {
                let hold = self.arguments(body, expression, arguments, &[Type::Int], None, &[])?;
                let drop = mir::Expression::Runtime("sharp_emits_drop", Type::Bool, vec![read(0)]);
                let statements = vec![mir::Statement::Evaluate(drop)];

                mir::Expression::Call(written("dropEmits", vec![Type::Int], None, false, statements), hold)
            }
            // The dispatches leave the hold at this call, and the `Async` it gives runs each in turn.
            b"releaseEmits" => {
                let hold = self.arguments(body, expression, arguments, &[Type::Int], None, &[])?;
                let dispatches = Type::List(Type::Async.element());
                let list = || Box::new(read(0));
                let index = || Box::new(read(1));
                let count = Box::new(mir::Expression::Count(list()));
                let one = Box::new(mir::Expression::Int(1));
                let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, index(), one);
                let turn = mir::Expression::Await(Box::new(mir::Expression::Index(list(), index(), Type::Async)), None);
                let each = mir::Statement::Loop {
                    condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, index(), count),
                    body: vec![mir::Statement::Evaluate(turn)],
                    step: vec![mir::Statement::Set(mir::Local(1), next)],
                    test_first: true,
                };
                let start = mir::Statement::Set(mir::Local(1), mir::Expression::Int(0));
                let run = written("dispatchHeld", vec![dispatches, Type::Int], None, true, vec![start, each]);
                let released = mir::Expression::Runtime("sharp_emits_release", dispatches, vec![read(0)]);
                let given = mir::Statement::Return(Some(mir::Expression::Call(run, vec![released])));
                let release = written("releaseEmits", vec![Type::Int], Some(Type::Async), false, vec![given]);

                mir::Expression::Call(release, hold)
            }
            b"scopeValue" => {
                let key = self.arguments(body, expression, arguments, &[Type::Text], None, &[])?;

                mir::Expression::Runtime("sharp_scope_value", Type::Mixed, key)
            }
            // The scope holds for as long as the call runs, so an `Async` of the compiler's own enters it, awaits the
            // call, and leaves it.
            b"scoped" => {
                let call = arguments.arguments.iter().nth(2).and_then(|argument| match argument {
                    Argument::Positional(argument) => Some(argument.value),
                    _ => None,
                });
                let found =
                    call.and_then(|call| self.concrete(self.checked.types().expression_type(call), body.arguments));
                let Some(Concrete::Async(gives)) = found else {
                    return self.refuse(expression, "This call of `Internal.scoped`");
                };
                let gives = gives.as_deref().map(Concrete::kind);
                // An `Async` takes each value in one word, so the value is made an `Any` inside it.
                let held = match arguments.arguments.iter().nth(1) {
                    Some(Argument::Positional(argument)) => self.type_of(body, argument.value)?,
                    _ => return self.refuse(expression, "This call of `Internal.scoped`"),
                };
                if !matches!(held, Type::Bool | Type::Int | Type::Float | Type::Text | Type::Object) {
                    return self.refuse(expression, "A scope that holds a value of this type");
                }
                let parameters = vec![Type::Text, held, Type::Async];
                let values = self.arguments(body, expression, arguments, &parameters, None, &[])?;
                let awaited = mir::Expression::Await(Box::new(read(2)), gives);
                let ran = match gives {
                    Some(_) => vec![mir::Statement::Return(Some(awaited))],
                    None => vec![mir::Statement::Evaluate(awaited), mir::Statement::Return(None)],
                };
                let value = mir::Expression::Boxed(held, Box::new(read(1)));
                let enter = mir::Expression::Runtime("sharp_scope_enter", Type::Bool, vec![read(0), value]);
                let leave = mir::Expression::Runtime("sharp_scope_leave", Type::Bool, Vec::new());
                let number = tables.number_function();
                let function = mir::Function {
                    name: format!("scoped${}", number.0).into_bytes(),
                    parameters: parameters.len(),
                    locals: parameters,
                    returns: gives,
                    asynchronous: true,
                    yields: None,
                    body: vec![
                        mir::Statement::Evaluate(enter),
                        mir::Statement::Try {
                            body: ran,
                            catches: Vec::new(),
                            finally: vec![mir::Statement::Evaluate(leave)],
                        },
                    ],
                };
                tables.write_function(number, function);

                mir::Expression::Call(number, values)
            }
            _ => return Ok(None),
        }))
    }

    /// Whether `expression` calls the native `name`.
    fn calls_native(&self, expression: &Expression<'_>, name: &[u8]) -> bool {
        matches!(expression.unparenthesized(), Expression::Call(Call::Method(call))
            if self.names_internal(call.object)
                && matches!(&call.method, ClassLikeMemberSelector::Identifier(method) if method.value == name))
    }

    /// Whether `expression` is `Internal`, the class of the natives.
    /// The class value, the method's name and the place of the fact that `Internal.methodFacts(…)[place]` reads.
    fn method_facts(
        &self,
        access: &'program ArrayAccess<'program>,
    ) -> Option<(&'program Expression<'program>, &'program Expression<'program>, usize)> {
        let Expression::Call(Call::Method(call)) = access.array.unparenthesized() else {
            return None;
        };
        let Expression::Literal(Literal::Integer(place)) = access.index else {
            return None;
        };
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return None;
        };
        let [Argument::Positional(read_on), Argument::Positional(method)] = call.argument_list.arguments.as_slice()
        else {
            return None;
        };
        let facts = name.value == b"methodFacts" && self.names_internal(call.object);

        facts.then(|| Some((read_on.value, method.value, usize::try_from(place.value?).ok()?)))?
    }

    fn names_internal(&self, expression: &Expression<'_>) -> bool {
        self.names_class(expression, b"Sharp\\Internal")
    }

    /// Whether the standard library's `expression` names PHP's `RoundingMode`.
    fn names_mode(&self, expression: &Expression<'_>) -> bool {
        self.checked.file().is_standard_library && self.names_class(expression, number::MODE)
    }

    fn names_class(&self, expression: &Expression<'_>, class: &[u8]) -> bool {
        matches!(expression, Expression::ConstantAccess(name)
            if matches!(self.checked.names().binding(&name.name), Some(Binding::Class))
                && self.checked.names().get(&name.name).eq_ignore_ascii_case(class))
    }

    /// The class `expression` names, less the type arguments written after it.
    fn without_type_arguments<'expression>(
        expression: &'expression Expression<'expression>,
    ) -> &'expression Expression<'expression> {
        match expression {
            Expression::GenericClass(generic) => generic.class,
            other => other,
        }
    }

    /// Calls the function value `callee` of the function type `kind`.
    /// The place of the `List` that a member which changes it is called on.
    fn changed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
        null_safe: bool,
    ) -> Result<Box<mir::Place>, Unsupported> {
        if null_safe {
            return self.refuse(expression, "A change after `?.`");
        }

        Ok(Box::new(self.place(body, object)?))
    }

    /// A call of the member `name` of a `List` of `element`s that [`Tables::walk`] writes, on the list `source`.
    fn walked(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        source: mir::Expression,
        element: Type,
        argument: Option<&Expression<'_>>,
    ) -> Result<mir::Expression, Unsupported> {
        if let (b"indexOf", Type::Int, Some(argument)) = (name, element, argument) {
            let wanted = self.expression_as(body, argument, Some(Type::Int))?;
            let found = body.temporary(Type::Int);
            let place = mir::Expression::Runtime("sharp_list_place_of_int", Type::Int, vec![source, wanted]);
            let place = Box::new(mir::Expression::Assign(found, Box::new(place)));
            let none = mir::Expression::Binary(mir::Binary::Less, Type::Int, place, Box::new(mir::Expression::Int(0)));
            let some = mir::Expression::Some(Box::new(mir::Expression::Local(found)));
            let null = mir::Expression::Null(Type::MaybeInt);

            return Ok(mir::Expression::Conditional(Box::new(none), Box::new(null), Box::new(some)));
        }
        let mut values = vec![source];
        let argument = match argument {
            Some(argument) if name == b"indexOf" => {
                values.push(self.expression_as(body, argument, Some(element))?);
                Some((element, element))
            }
            Some(argument)
                if matches!(name, b"sortedBy" | b"sortedByDescending" | b"minBy" | b"maxBy")
                    && self.ordered_key(body, argument).is_some() =>
            {
                let key = self.ordered_key(body, argument);
                let operator = |instance: &Instance| {
                    self.method_of(body.tables, instance, COMPARISON, Vec::new()).map(|signature| signature.id)
                };
                let [left, right] = [0, 1].map(|local| mir::Expression::Local(mir::Local(local)));
                let ordering = key.as_ref().and_then(|key| {
                    let held = key.kind();
                    let compared = body.tables.order(key, left, right, &operator)?;
                    let body_of_order = vec![mir::Statement::Return(Some(compared))];
                    let order = body.tables.written("order", 2, vec![held, held], Type::Int, body_of_order);

                    Some((held, order))
                });
                let Some((held, order)) = ordering else {
                    return self.refuse(expression, "A key of these values");
                };
                let kind = function_type((vec![element], Some(held)));
                values.push(self.expression_as(body, argument, Some(kind))?);
                let walk = match name {
                    b"minBy" | b"maxBy" => body.tables.walk(name, element, Some((kind, held)), Some(order)),
                    _ => Some(body.tables.sort_by_order(element, kind, held, order, name == b"sortedByDescending")),
                };
                let Some(walk) = walk else {
                    return self.refuse(expression, "This method of a collection of these values");
                };

                return Ok(mir::Expression::Call(walk, values));
            }
            Some(argument) if name == b"sortedWith" => {
                let kind = self.type_of(body, argument)?;
                let taken = function_of(kind)
                    .filter(|(parameters, returns)| *parameters == [element, element] && *returns == Some(Type::Int));
                if taken.is_none() {
                    return self.refuse(expression, "A comparison of this type");
                }
                let order = self.expression_as(body, argument, Some(kind))?;
                let sort = body.tables.sort_with(element, kind, &order);
                values.push(order);

                return Ok(mir::Expression::Call(sort, values));
            }
            Some(argument) => {
                let mut kind = self.type_of(body, argument)?;
                // A lambda over a `List` of a `T?` takes each element as the value of any type the list holds.
                if element == Type::Mixed
                    && matches!(argument, Expression::ArrowFunction(_) | Expression::Closure(_))
                    && let Some((taken, returns)) = function_of(kind)
                    && taken.len() == 1
                {
                    kind = function_type((vec![element], returns));
                }
                let taken = function_of(kind).filter(|(parameters, _)| *parameters == [element]);
                // A function that gives a `Map` flattens into its entries.
                if name == b"flatMap"
                    && let Some((_, Some(Type::Table { .. }))) = taken
                    && let Some(Concrete::List(entry)) =
                        self.concrete(self.checked.types().expression_type(expression), body.arguments)
                    && let Concrete::Tuple(held) = *entry
                    && let [key, value] = held.as_slice()
                {
                    let function = self.expression_as(body, argument, Some(kind))?;
                    let walk = self.flat_entries(body, element, kind, key.kind(), value.kind());
                    values.push(function);

                    return Ok(mir::Expression::Call(walk, values));
                }
                let Some((_, Some(mut given))) = taken else {
                    return self.refuse(expression, "A function of this type over a collection");
                };
                // A `sortedBy` takes a key that may be null as a value of any type.
                if matches!(name, b"sortedBy" | b"sortedByDescending") && self.gives_null(body, argument) {
                    given = Type::Mixed;
                    kind = function_type((vec![element], Some(given)));
                }
                // A `map` to a `T?` gives each value as a value of any type, which its `List` holds.
                if name == b"map" && self.element_of(body, expression).ok() == Some(Type::Mixed) {
                    given = Type::Mixed;
                    kind = function_type((vec![element], Some(given)));
                }
                values.push(self.expression_as(body, argument, Some(kind))?);
                Some((kind, given))
            }
            None => None,
        };
        // What runs none of the function drops it.
        if let ([source, order], Some((_, given))) = (values.as_slice(), argument)
            && given == element
            && let Some(sort) = body.tables.sort_values(name, element, order)
        {
            return Ok(mir::Expression::Call(sort, vec![source.clone()]));
        }
        let walk = match argument {
            _ if self.keyed_by_members(body, expression) => None,
            Some((kind, given)) if name == b"groupBy" => body.tables.group(element, kind, given),
            _ => body.tables.walk(name, element, argument, None),
        };
        let Some(walk) = walk else {
            return self.refuse(expression, "This method of a collection of these values");
        };

        Ok(mir::Expression::Call(walk, values))
    }

    fn called_value(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        callee: mir::Expression,
        kind: Type,
        arguments: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let Some((parameters, returns)) = function_of(kind) else {
            return self.refuse(expression, "A call of a value that is no function");
        };
        // A call of a method's value may leave out trailing arguments, and runs the function of the slot that counts
        // them.
        let positional = arguments
            .arguments
            .iter()
            .all(|argument| matches!(argument, Argument::Positional(argument) if argument.ellipsis.is_none()));
        let omitted = if positional { parameters.len().saturating_sub(arguments.arguments.len()) } else { 0 };
        let taken = &parameters[..parameters.len() - omitted];
        let mut values = vec![callee];
        values.append(&mut self.arguments(body, expression, arguments, taken, None, &[])?);

        Ok(mir::Expression::Invoke(omitted, returns, values))
    }

    /// A lambda: a function of its own, and an object that holds what it captures, whose one slot runs it.
    /// The bindings of the modules the checked file declares, each with the kind of its module and as the file writes
    /// it, a test module's left out.
    fn module_bindings(&self) -> Vec<(ModuleKind, &'check BindingMetadata, &'check ModuleBinding<'program>)> {
        let written = Node::Program(self.checked.program()).filter_map(|node| match node {
            Node::Binding(binding) => Some(*binding),
            _ => None,
        });

        self.codebase
            .modules
            .iter()
            .filter(|module| module.file.as_bytes() == self.checked.file().name.as_ref())
            .flat_map(|module| module.bindings.iter().map(move |binding| (module.kind, binding)))
            .filter_map(|(kind, binding)| {
                let written = written.iter().find(|written| written.span() == binding.span)?;

                Some((kind, binding, *written))
            })
            .collect()
    }

    /// The function `number` that gives the value of a binding's expression from the services its parameters take.
    fn binding(
        &self,
        tables: &Tables,
        number: mir::FunctionId,
        binding: &ModuleBinding<'_>,
        value: &Expression<'_>,
    ) -> Result<(mir::FunctionId, mir::Function), Unsupported> {
        let mut body = Body {
            awaits: false,
            tables,
            this: None,
            arguments: &[],
            locals: Vec::new(),
            scopes: vec![HashMap::default()],
            cells: HashMap::default(),
            captured: Vec::new(),
            returns: Some(Type::Object),
            yields: None,
            any_items: false,
            copies: Vec::new(),
            field: None,
            loops: Vec::new(),
        };
        let mut declared = Vec::new();
        for parameter in binding.parameter_list.iter().flat_map(|list| list.parameters.iter()) {
            let name = variable_name(parameter.variable.name);
            let local = body.declare(&name, Type::Object);
            declared.push((name, parameter.variable.span.start.offset, local));
        }
        let parameters = body.locals.len();
        let mut statements = self.shared_parameters(&mut body, &declared);
        let value = self.expression_as(&mut body, value, Some(Type::Object))?;
        statements.push(mir::Statement::Return(Some(value)));

        Ok((
            number,
            mir::Function {
                name: b"binding".to_vec(),
                parameters,
                locals: body.locals,
                returns: Some(Type::Object),
                asynchronous: false,
                yields: None,
                body: statements,
            },
        ))
    }

    fn lambda(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        expected: Option<Type>,
    ) -> Result<mir::Expression, Unsupported> {
        let (parameter_list, code, is_async) = match expression {
            Expression::ArrowFunction(lambda) => {
                (&lambda.parameter_list, Ok(lambda.expression), lambda.r#async.is_some())
            }
            Expression::Closure(lambda) => (&lambda.parameter_list, Err(&lambda.body), lambda.r#async.is_some()),
            _ => return self.refuse(expression, "This lambda"),
        };
        let code = match code {
            Ok(value) => Lambda::Value(value),
            Err(block) => Lambda::Block(block),
        };
        let kind = match expected {
            Some(kind) => kind,
            None => self.type_of(body, expression)?,
        };
        let Some((taken, returns)) = function_of(kind) else {
            return self.refuse(expression, "A lambda of a type that is no function");
        };
        if parameter_list.parameters.len() != taken.len() {
            return self.refuse(expression, "A lambda that leaves parameters out");
        }
        // A lambda that gives a `T` where a `T|Async<T>` is read is compiled as an `async` one.
        let answers = match &code {
            _ if is_async || returns != Some(Type::Async) => Vec::new(),
            Lambda::Value(value) => vec![*value],
            Lambda::Block(block) => returned(block),
            Lambda::Listed(_) => Vec::new(),
        };
        let mut ready = None;
        let mut waited = false;
        for value in answers {
            let found = self.checked.types().expression_type(value);
            match self.concrete(found, body.arguments) {
                Some(Concrete::Async(_)) if found.types.len() > 1 => {
                    return self.refuse(value, "A lambda that gives a `T|Async<T>` in one expression");
                }
                Some(Concrete::Async(_)) => waited = true,
                given => ready = ready.or(given),
            }
        }
        let awaits = waited && ready.is_some();
        let is_async = is_async || ready.is_some();
        // An `async` lambda gives its `Async`, and its body returns what that gives.
        let returns = if let Some(ready) = ready {
            Some(ready.kind())
        } else if is_async {
            let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);
            let Some(Concrete::Function(Some(found), ..)) = found else {
                return self.refuse(expression, "An `async` lambda of a type that is no function");
            };
            match *found {
                Concrete::Async(gives) => gives.as_deref().map(Concrete::kind),
                _ => return self.refuse(expression, "An `async` lambda that gives no `Async`"),
            }
        } else {
            returns
        };
        let parameters: Vec<_> = parameter_list.parameters.iter().zip(taken).collect();

        self.closed(body, expression, &parameters, returns, (is_async, awaits), code)
    }

    /// The function value of a method of an object written without a call, or none for any other member.
    fn method_value(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        access: &PropertyAccess<'_>,
        expected: Option<Type>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        let Some(instance) = self.class_of(body, access.object) else {
            return Ok(None);
        };
        // A field is read as one, and so is an `extern` property, which may share its name with a method.
        let read = [name.value, READS].concat();
        let is_property = self.info(body.tables, &instance).is_none_or(|class| class.fields.contains_key(name.value))
            || self.method_of(body.tables, &instance, &read, Vec::new()).is_some();
        let found = (!is_property).then(|| self.method_of(body.tables, &instance, name.value, Vec::new())).flatten();
        let (Some(signature), Some((called, ..))) = (found, self.accessor(body.tables, &instance, name.value)) else {
            return Ok(None);
        };
        if signature.is_static {
            return self.refuse(expression, "A static method, or one that takes a `Console`, as a value");
        }
        let kind = match expected {
            Some(kind) => kind,
            None => self.type_of(body, expression)?,
        };
        let Some((taken, mut returns)) = function_of(kind) else {
            return self.refuse(expression, "A method as a value that is no function");
        };
        // A method that gives a value where its `Async` is taken runs as an `async` function.
        let converted = returns == Some(Type::Async) && signature.returns != Some(Type::Async);
        if converted {
            returns = signature.returns;
        }
        if taken != signature.parameters || returns != signature.returns {
            return self.refuse(expression, "A method as a value of another type");
        }

        let number = body.tables.number_function();
        let class = body.tables.add_class(b"lambda", vec![Type::Object], Some(number));
        let closure = mir::Local(0);
        let mut locals = vec![Type::Object];
        locals.extend(&taken);
        let mut values = vec![mir::Expression::Field(Box::new(mir::Expression::Local(closure)), class, 0)];
        values.extend((1..locals.len()).map(|index| mir::Expression::Local(mir::Local(index))));
        let call = called.call(values);
        let statement = match returns {
            Some(_) => mir::Statement::Return(Some(call)),
            None => mir::Statement::Evaluate(call),
        };
        body.tables.write_function(
            number,
            mir::Function {
                name: b"lambda".to_vec(),
                parameters: locals.len(),
                locals,
                returns,
                asynchronous: converted,
                yields: None,
                body: vec![statement],
            },
        );
        let object = self.expression(body, access.object)?;
        let allocated = mir::Expression::Allocate(class);

        Ok(Some(mir::Expression::Initialize(Box::new(allocated), class, vec![(0, object)])))
    }

    /// The value a `return` in `body` gives.
    fn given_back(&self, body: &mut Body<'_>, value: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let waited = body.awaits
            && matches!(
                self.concrete(self.checked.types().expression_type(value), body.arguments),
                Some(Concrete::Async(_))
            );
        if !waited {
            return self.expression_as(body, value, body.returns);
        }
        let run = self.expression_as(body, value, Some(Type::Async))?;

        Ok(mir::Expression::Await(Box::new(run), body.returns))
    }

    /// The function value of a lambda written at `expression`, which holds the locals that code captures.
    fn closed(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        taken: &[(&FunctionLikeParameter<'_>, Type)],
        returns: Option<Type>,
        (is_async, awaits): (bool, bool),
        code: Lambda<'_, '_>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut captured = Vec::new();
        for (name, local) in self.checked.names().captures(&expression.span()) {
            let name = variable_name(name);
            let Some(held) = body.local(&name) else {
                return self.refuse(expression, "A lambda that captures this local");
            };
            let cell = body.cells.get(&held).copied();
            if self.changing.contains(&local.declaration.start.offset) && cell.is_none() {
                return self.refuse(expression, "A lambda that captures this changing local");
            }
            captured.push((name, held, body.locals[held.0], cell));
        }
        let uses_this = !Node::Expression(expression)
            .filter_map(|node| match node {
                Node::ConstantAccess(name)
                    if matches!(self.checked.names().binding(&name.name), Some(Binding::This)) =>
                {
                    Some(())
                }
                Node::SuperOf(_) => Some(()),
                _ => None,
            })
            .is_empty();
        let this = body.this.clone().filter(|_| uses_this);

        let mut fields: Vec<Type> = captured.iter().map(|(_, _, kind, _)| *kind).collect();
        fields.extend(this.as_ref().map(|_| Type::Object));
        let number = body.tables.number_function();
        let value = self
            .concrete(self.checked.types().expression_type(expression), body.arguments)
            .filter(|found| matches!(found, Concrete::Function(..)))
            .and_then(|found| type_of::type_text(&body.tables.templates, &body.tables.interfaces, &found));
        let class = body.tables.add_valued_class(b"lambda", fields, Some(number), value);
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);
        if let Some(Concrete::Function(_, written, _)) = &found
            && let Some(taken) = body.tables.lambda_taken(written, taken)
        {
            body.tables.sign_lambda(class, number, taken);
        }

        let mut inner = Body {
            awaits,
            tables: body.tables,
            this: None,
            arguments: body.arguments,
            locals: Vec::new(),
            scopes: vec![HashMap::default()],
            loops: Vec::new(),
            cells: HashMap::default(),
            captured: Vec::new(),
            returns,
            yields: None,
            any_items: false,
            copies: Vec::new(),
            // A lambda holds no `field` of its accessor yet, so one that writes it is refused.
            field: None,
        };
        let object = inner.temporary(Type::Object);
        let mut declared = Vec::new();
        for (parameter, kind) in taken {
            let name = variable_name(parameter.variable.name);
            let local = inner.declare(&name, *kind);
            declared.push((name, parameter.variable.span.start.offset, local));
        }
        let parameters = inner.locals.len();
        let read = |index| mir::Expression::Field(Box::new(mir::Expression::Local(object)), class, index);
        let mut statements = Vec::new();
        for (index, (name, _, kind, cell)) in captured.iter().enumerate() {
            let local = inner.declare(name, *kind);
            if let Some(cell) = cell {
                inner.cells.insert(local, *cell);
            }
            statements.push(mir::Statement::Set(local, read(index)));
        }
        if let Some((_, instance)) = &this {
            let local = inner.temporary(Type::Object);
            statements.push(mir::Statement::Set(local, read(captured.len())));
            inner.this = Some((local, instance.clone()));
        }
        statements.append(&mut self.shared_parameters(&mut inner, &declared));
        match code {
            Lambda::Value(value) if returns.is_some() => {
                statements.push(self.returned(&mut inner, value, returns)?);
            }
            Lambda::Value(value) => statements.push(self.effect(&mut inner, value)?),
            Lambda::Block(block) => {
                statements.append(&mut self.statements(&mut inner, block.statements.as_slice())?);
            }
            Lambda::Listed(values) => {
                let mut listed = Vec::with_capacity(values.len());
                for value in values {
                    listed.push(match value {
                        Some(value) => self.expression_as(&mut inner, value, Some(Type::Mixed))?,
                        None => mir::Expression::Null(Type::Mixed),
                    });
                }
                let listed = mir::Expression::List(mir::Element::Mixed, listed);
                statements.push(mir::Statement::Return(Some(listed)));
            }
        }
        body.tables.write_function(
            number,
            mir::Function {
                name: b"lambda".to_vec(),
                parameters,
                locals: inner.locals,
                returns,
                asynchronous: is_async,
                yields: None,
                body: statements,
            },
        );

        let mut values: Vec<(usize, mir::Expression)> =
            captured.iter().enumerate().map(|(index, (_, held, ..))| (index, mir::Expression::Local(*held))).collect();
        values.extend(
            body.this.as_ref().filter(|_| uses_this).map(|(local, _)| (captured.len(), mir::Expression::Local(*local))),
        );
        let allocated = mir::Expression::Allocate(class);

        Ok(mir::Expression::Initialize(Box::new(allocated), class, values))
    }

    /// `list.contains` as a value, which tests the `List` as it is when the value is made, or none for another member.
    fn contains_value(
        &self,
        body: &mut Body<'_>,
        access: &PropertyAccess<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        if name.value != b"contains" || !self.is_list(body, access.object) {
            return Ok(None);
        }
        let element = self.element_of(body, access.object)?;
        let symbol = match element {
            Type::Int => "sharp_list_has_int",
            Type::Float => "sharp_list_has_float",
            Type::Bool => "sharp_list_has_bool",
            Type::Text => "sharp_list_has_text",
            _ => return Ok(None),
        };
        let list = Type::List(element.element());
        let kind = function_type((vec![element], Some(Type::Bool)));
        let number = body.tables.number_function();
        let class = body.tables.add_class(b"lambda", vec![list], Some(number));
        let [object, sought] = [0, 1].map(mir::Local);
        let held = mir::Expression::Field(Box::new(mir::Expression::Local(object)), class, 0);
        let found = mir::Expression::Runtime(symbol, Type::Bool, vec![held, mir::Expression::Local(sought)]);
        body.tables.write_function(
            number,
            mir::Function {
                name: b"lambda".to_vec(),
                parameters: 2,
                locals: vec![kind, element],
                returns: Some(Type::Bool),
                asynchronous: false,
                yields: None,
                body: vec![mir::Statement::Return(Some(found))],
            },
        );
        let values = vec![(0, self.expression(body, access.object)?)];

        Ok(Some(mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, values)))
    }

    /// The `Expression` that a parameter typed `Expression<F>` takes for the lambda `arrow`, argument `position` of
    /// `call`: its SQL for SQLite, MySQL and PostgreSQL, the values it captures, which are read when the query runs,
    /// and the `Decimal` columns it compares or orders.
    fn query(
        &self,
        body: &Body<'_>,
        call: &Expression<'_>,
        lambda: &Expression<'_>,
        arrow: &ArrowFunction<'_>,
        position: usize,
    ) -> Result<mir::Expression, Unsupported> {
        let Expression::Call(Call::Method(method)) = call.unparenthesized() else {
            return self.refuse(call, "A query's lambda outside a method call");
        };
        let ClassLikeMemberSelector::Identifier(method) = &method.method else {
            return self.refuse(call, "A computed member name");
        };
        let method = String::from_utf8_lossy(method.value);
        // Only `set` takes two lambdas, which its parameters' names tell apart.
        let parameter = match position {
            0 if method == "set" => "property",
            _ if method == "set" => "value",
            _ => "predicate",
        };
        let Some(translation) = self.checked.types().query_lambda(arrow, &method, parameter) else {
            return self.refuse(call, "This query's lambda");
        };
        let instance = Instance { class: EXPRESSION.to_vec(), arguments: Vec::new() };
        let tables = body.tables;
        let constructor = self.method_of(tables, &instance, CONSTRUCTOR, Vec::new());
        let (Some(class), Some(constructor)) = (self.info(tables, &instance), constructor) else {
            return self.refuse(call, "A query's lambda");
        };
        let Some(Type::List(mir::Element::Counted)) = constructor.parameters.last().copied() else {
            return self.refuse(call, "A query's lambda");
        };
        let text = |sql: String| mir::Expression::Text(sql.into_bytes());
        let values = self.closed(
            body,
            lambda,
            &[],
            Some(Type::List(mir::Element::Mixed)),
            (false, false),
            Lambda::Listed(&translation.captures),
        )?;
        let decimals = translation.decimals.into_iter().map(text).collect();
        let arguments = vec![
            text(translation.sqlite),
            text(translation.mysql),
            text(translation.postgres),
            values,
            mir::Expression::List(mir::Element::Counted, decimals),
        ];

        Ok(mir::Expression::New(class.id, constructor.id, arguments))
    }

    /// The interfaces `instance`, a class or an interface, is or implements.
    fn implemented_by(tables: &Tables, instance: &Instance) -> Vec<Instance> {
        if tables.interfaces.contains_key(&instance.class) {
            return with_parents(&tables.interfaces, instance);
        }
        let Some(template) = tables.templates.get(&instance.class) else {
            return Vec::new();
        };

        bound(&template.type_parameters, &instance.arguments)
            .map_or_else(Vec::new, |arguments| closure(&tables.interfaces, &template.implements, &arguments))
    }

    /// The slot of the interface's method. One the program has no slot for yet is noted as [`Self::info`] notes a
    /// class, and the program is lowered again with it.
    fn slot(&self, tables: &Tables, interface: &Instance, name: &[u8]) -> Option<Slot> {
        if let Some(slot) = tables.slots.get(&(interface.clone(), name.to_vec())) {
            return Some(slot.clone());
        }
        let declared = tables.interfaces.get(&interface.class)?;
        let arguments = bound(&declared.type_parameters, &interface.arguments)?;
        let method = declared.methods.iter().find(|method| method.name == name)?;
        let taken = signature(method, arguments, mir::FunctionId(0))?;
        self.used.borrow_mut().insert(Specialization(Use::Class(interface.clone())));

        Some(Slot { index: 0, parameters: taken.parameters, returns: taken.returns })
    }

    /// Adds the arguments of a call through `slot` to `values`, which holds the object. An argument left out has the
    /// default of the method the call reaches, which depends on the object's class.
    #[allow(clippy::too_many_arguments)]
    fn slot_arguments(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
        slot: &Slot,
        target: &[u8],
        name: &[u8],
        values: &mut Vec<mir::Expression>,
    ) -> Result<(), Unsupported> {
        let parameters = &slot.parameters;
        if arguments.arguments.len() >= parameters.len() {
            values.append(&mut self.arguments(body, expression, arguments, parameters, None, &[])?);

            return Ok(());
        }
        let tables = body.tables;
        // The classes the call may reach, grouped by the defaults their method gives.
        let mut reached: Vec<(Vec<Fallback>, Vec<mir::ClassId>)> = Vec::new();
        for (instance, class) in &tables.classes {
            let under = inheritance::is_a(&tables.templates, &instance.class, target)
                || Self::implemented_by(tables, instance).iter().any(|interface| interface.class == target);
            let Some(method) = under.then(|| self.method_of(tables, instance, name, Vec::new())).flatten() else {
                continue;
            };
            match reached.iter_mut().find(|(optional, _)| *optional == method.optional) {
                Some((_, classes)) => classes.push(class.id),
                None => reached.push((method.optional.clone(), vec![class.id])),
            }
        }
        reached.sort_by_key(|(_, classes)| classes.iter().map(|class| class.0).min());
        let mut reached = reached.into_iter();
        let Some((optional, _)) = reached.next() else {
            return self.refuse(expression, "A call that leaves arguments out of a method no class has");
        };
        let mut filled = self.arguments(body, expression, arguments, parameters, None, &optional)?;
        let positional = arguments.arguments.iter().filter(|argument| matches!(argument, Argument::Positional(_)));
        let positional = positional.count();
        let named: Vec<usize> = arguments
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                Argument::Named(argument) => self.checked.types().named_parameter(argument),
                Argument::Positional(_) => None,
            })
            .collect();
        let others: Vec<_> = reached.collect();
        if let (false, Some(object)) = (others.is_empty(), values.first_mut()) {
            let held = body.temporary(Type::Object);
            *object = mir::Expression::Assign(held, Box::new(object.clone()));
            for (optional, classes) in others {
                let required = parameters.len().saturating_sub(optional.len());
                for index in (positional..parameters.len()).filter(|index| !named.contains(index)) {
                    let fallback = index.checked_sub(required).and_then(|at| optional.get(at));
                    let Some(value) = fallback
                        .and_then(|fallback| self.omitted(body.tables, expression, fallback, parameters[index]))
                    else {
                        return self.refuse(expression, "A call that leaves out an argument of this default value");
                    };
                    let object = mir::Expression::Boxed(Type::Object, Box::new(mir::Expression::Local(held)));
                    let here = mir::Expression::IsOf(classes.clone(), Box::new(object));
                    let otherwise = Box::new(filled[index].clone());
                    filled[index] = mir::Expression::Conditional(Box::new(here), Box::new(value), otherwise);
                }
            }
        }
        values.append(&mut filled);

        Ok(())
    }

    /// Whether the call `call` takes an `Iterable` of values of any type as its parameter at `position`.
    fn takes_any_items(&self, body: &Body<'_>, call: &Expression<'_>, position: usize) -> bool {
        let Some(target) = self.checked.types().call_target(call) else {
            return false;
        };
        let tables = body.tables;
        let class = target.class.as_bytes();
        let Some((key, _)) = tables.templates.iter().find(|(key, _)| key.eq_ignore_ascii_case(class)) else {
            return false;
        };
        let Some((_, method)) = inheritance::declaration(&tables.templates, key, target.name.as_bytes()) else {
            return false;
        };

        let taken = method.parameters.get(position).and_then(|taken| taken.with(&[]));

        matches!(taken, Some(Concrete::Iterable(element)) if matches!(*element, Concrete::Value(Type::Mixed)))
    }

    fn arguments(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
        parameters: &[Type],
        variadic: Option<Type>,
        optional: &[Fallback],
    ) -> Result<Vec<mir::Expression>, Unsupported> {
        let fixed = parameters.len() - usize::from(variadic.is_some());
        let mut given = Vec::with_capacity(arguments.arguments.len());
        // Each named argument with the parameter it fills, in the order written.
        let mut named = Vec::new();
        for argument in &arguments.arguments {
            match argument {
                Argument::Positional(argument) => given.push((argument.ellipsis.is_some(), argument.value)),
                Argument::Named(argument) => {
                    let filled = self.checked.types().named_parameter(argument);
                    let Some(parameter) = filled.filter(|&parameter| parameter < fixed) else {
                        return self.refuse(expression, "A named argument that fills no parameter of its own");
                    };
                    named.push((parameter, argument.value));
                }
            }
        }
        let spread_early = given.iter().take(fixed).any(|(spread, _)| *spread);
        let spread_extra = variadic.is_none() && given.iter().any(|(spread, _)| *spread);
        if spread_early || spread_extra {
            return self.refuse(expression, "A `...` argument that fills a parameter which is not `...`");
        }
        let required = fixed.saturating_sub(optional.len());
        if given.len() + named.len() < required || variadic.is_none() && given.len() > fixed {
            return self.refuse(expression, "A call that leaves arguments out");
        }
        let rest = given.split_off(fixed.min(given.len()));
        let mut filled: Vec<Option<mir::Expression>> = parameters.iter().take(fixed).map(|_| None).collect();
        // Arguments run in the order written. Those written out of their parameters' order run first, into locals.
        // A default that runs code runs after every argument, as one that fills a parameter before a named one would not.
        let runs = !named.is_empty() && optional.iter().any(|fallback| matches!(fallback, Fallback::Static(..)));
        let ordered = !runs && named.is_sorted_by_key(|(parameter, _)| *parameter);
        let mut before = Vec::new();
        for (parameter, value) in given.into_iter().map(|(_, value)| value).enumerate().chain(named) {
            let kind = parameters[parameter];
            let value = match value {
                // Only an `Expression<F>` takes a lambda as an object.
                Expression::ArrowFunction(arrow) if kind == Type::Object => {
                    self.query(body, expression, value, arrow, parameter)?
                }
                value => {
                    self.any_items.set(kind == Type::Async && self.takes_any_items(body, expression, parameter));
                    self.expression_as(body, value, Some(kind))?
                }
            };
            filled[parameter] = Some(if ordered {
                value
            } else {
                let held = body.temporary(kind);
                before.push(mir::Expression::Assign(held, Box::new(value)));
                mir::Expression::Local(held)
            });
        }
        let mut values = Vec::with_capacity(parameters.len());
        let tables = body.tables;
        for (index, value) in filled.into_iter().enumerate() {
            let fallback = || {
                let fallback = optional.get(index.checked_sub(required)?)?;
                let Fallback::Static(class, method) = fallback else {
                    return self.omitted(tables, expression, fallback, parameters[index]);
                };
                let instance = Instance { class: class.clone(), arguments: Vec::new() };
                let called = self.method_of(tables, &instance, method, Vec::new())?;
                let fits =
                    called.is_static && called.parameters.is_empty() && called.returns == Some(parameters[index]);

                fits.then(|| mir::Expression::Call(called.id, Vec::new()))
            };
            let Some(value) = value.or_else(fallback) else {
                return self.refuse(expression, "A call that leaves out an argument of this default value");
            };
            values.push(value);
        }
        if let Some(first) = values.first_mut() {
            let run = before.into_iter().rev();
            *first = run.fold(first.clone(), |then, step| mir::Expression::Then(Box::new(step), Box::new(then)));
        }
        if let Some(element) = variadic {
            values.push(self.listed(body, expression, element, &rest)?);
        }

        Ok(values)
    }

    /// A new `List` of `element`s: each of `items`, and each element of one the source spreads with `...`.
    fn listed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        element: Type,
        items: &[(bool, &Expression<'_>)],
    ) -> Result<mir::Expression, Unsupported> {
        let mut parts = Vec::new();
        let mut plain = Vec::new();
        for &(spread, item) in items {
            if !spread {
                plain.push(self.expression_as(body, item, Some(element))?);
                continue;
            }
            let found = self.type_of(body, item)?;
            let part = if found == Type::List(element.element()) {
                self.expression(body, item)?
            } else if element == Type::Mixed && matches!(found, Type::List(_)) {
                // A `List` of any value takes a copy of one of another element.
                let value = self.boxed(body, item)?;
                let copied = TableAnswer::Collection(b"La".to_vec());
                table_answer(body, b"...", value, Type::List(element.element()), copied)
            } else {
                return self.refuse(expression, "A `...` of other than a `List` of the same elements");
            };
            if !plain.is_empty() {
                parts.push(mir::Expression::List(element.element(), std::mem::take(&mut plain)));
            }
            parts.push(part);
        }
        if !plain.is_empty() || parts.is_empty() {
            parts.push(mir::Expression::List(element.element(), plain));
        }
        let joined = parts
            .into_iter()
            .reduce(|left, right| mir::Expression::ListJoin(element.element(), Box::new(left), Box::new(right)));

        Ok(joined.unwrap_or_else(|| mir::Expression::List(element.element(), Vec::new())))
    }

    /// The arguments of a member of a collection in the order of its parameters, and whether a named one was written
    /// before the one it follows there.
    fn in_parameter_order<'arena>(
        &self,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'arena>,
    ) -> Result<(Vec<PositionalArgument<'arena>>, bool), Unsupported> {
        let mut placed = Vec::with_capacity(arguments.arguments.len());
        for (written, argument) in arguments.arguments.iter().enumerate() {
            placed.push(match argument {
                Argument::Positional(argument) => (written, argument.clone()),
                Argument::Named(argument) => {
                    let Some(parameter) = self.checked.types().named_parameter(argument) else {
                        return self.refuse(expression, "A named argument that fills no parameter of its own");
                    };
                    (parameter, PositionalArgument { ellipsis: None, value: argument.value })
                }
            });
        }
        let swapped = !placed.is_sorted_by_key(|(parameter, _)| *parameter);
        placed.sort_by_key(|(parameter, _)| *parameter);
        if placed.iter().enumerate().any(|(index, (parameter, _))| index != *parameter) {
            return self.refuse(expression, "A call that leaves arguments out");
        }

        Ok((placed.into_iter().map(|(_, argument)| argument).collect(), swapped))
    }

    /// Refuses a project whose modules give `Console` anything but `SystemConsole`.
    fn system_console(&self, offset: u32) -> Result<(), Unsupported> {
        let console = self.codebase.class_key(word(CONSOLE.as_bytes()));
        let system = SYSTEM_CONSOLE.as_bytes();
        let rebound = self
            .codebase
            .modules
            .iter()
            .filter(|module| module.kind != ModuleKind::Test)
            .flat_map(|module| &module.bindings)
            .filter(|binding| binding.service_id == console)
            .any(|binding| {
                !matches!(binding.value, BindingValueMetadata::Class(class, _)
                    if class.as_bytes().eq_ignore_ascii_case(system))
            });
        if rebound {
            return Err(self.unsupported(offset, "A `Console` other than `SystemConsole`"));
        }

        Ok(())
    }
}

/// Whether `expression` is `global`, which reaches PHP's root namespace.
fn names_global(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::ConstantAccess(name) if name.name.value() == b"global")
}

/// How sharp/runtime reads a value of the type, or none for one it reads no such value of.
/// Whether a value of the type is an enum's case that is a key as its one object, with no `==` of its own.
fn is_case_key(tables: &Tables, kind: &Concrete) -> bool {
    let Concrete::Object(held) = kind else {
        return false;
    };
    tables
        .templates
        .get(&held.class)
        .is_some_and(|held| held.kind == Kind::Enum && held.methods.iter().all(|method| method.name != EQUALITY))
}

fn shape_of(kind: &Concrete) -> Option<Vec<u8>> {
    let (prefix, held) = match kind {
        Concrete::Value(Type::Int) => return Some(b"i".to_vec()),
        Concrete::Value(Type::Float) => return Some(b"f".to_vec()),
        Concrete::Value(Type::Bool) => return Some(b"b".to_vec()),
        Concrete::Value(Type::Text) => return Some(b"s".to_vec()),
        Concrete::Value(_)
        | Concrete::Object(_)
        | Concrete::Function(..)
        | Concrete::Tuple(_)
        | Concrete::Async(_)
        | Concrete::Both(_)
        | Concrete::Either(_)
        | Concrete::Iterable(_) => return None,
        // A list of a `T?` holds each element as a value of any type.
        Concrete::List(element) if matches!(**element, Concrete::Nullable(_)) => return Some(b"La".to_vec()),
        Concrete::List(element) => (b'L', element),
        Concrete::Set(element) => (b'S', element),
        Concrete::Map(key, value) => {
            let mut shape = b"M".to_vec();
            shape.append(&mut shape_of(key)?);
            shape.append(&mut shape_of(value)?);

            return Some(shape);
        }
        Concrete::Nullable(held) => (b'?', held),
    };
    let mut shape = shape_of(held)?;
    shape.insert(0, prefix);

    Some(shape)
}

/// The shape a claimed value is read by: as [`shape_of`] gives it, and `T`, the number of elements and each one's shape
/// for a tuple, alone or in a `List`.
fn claim_shape(kind: &Concrete) -> Option<Vec<u8>> {
    match kind {
        Concrete::Tuple(elements) => {
            let mut shape = vec![b'T', u8::try_from(elements.len()).ok()?];
            for element in elements {
                shape.append(&mut claim_shape(element)?);
            }

            Some(shape)
        }
        Concrete::List(element) if !matches!(**element, Concrete::Nullable(_)) => {
            claim_shape(element).map(|held| [b"L".as_slice(), &held].concat())
        }
        Concrete::Nullable(element) => claim_shape(element).map(|held| [b"?".as_slice(), &held].concat()),
        _ => shape_of(kind),
    }
}

/// `first` and `second`, where `second`, a `kind`, was written before `first` and so runs before it.
fn run_before(
    body: &mut Body<'_>,
    kind: Type,
    second: mir::Expression,
    first: mir::Expression,
) -> (mir::Expression, mir::Expression) {
    let held = body.temporary(kind);
    let run = mir::Expression::Assign(held, Box::new(second));

    (mir::Expression::Then(Box::new(run), Box::new(first)), mir::Expression::Local(held))
}

/// A parameter's default value, as the source writes it.
#[derive(Debug, Clone, PartialEq)]
enum Fallback {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
    EmptyList,
    /// The case of the enum, a lowercase name.
    Case(Vec<u8>, Vec<u8>),
    /// What the class's static method of the name, which takes nothing, gives.
    Static(Vec<u8>, Vec<u8>),
    /// The operator of two written `int`s.
    Arithmetic(mir::Binary, Box<Fallback>, Box<Fallback>),
    /// A `new` of the class, a lowercase name, with written arguments.
    Made(Vec<u8>, Vec<Fallback>),
    /// The constant of the name that `Self` has, which is the class a call names: [`Fallback::late`] gives its value.
    SelfConstant(Vec<u8>),
    /// One field of `Position.current()`, spec section 27: a direct call gives its own position, and every other call
    /// the value here, of the default's own position.
    Caller(CallerField, Box<Fallback>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum CallerField {
    File,
    Line,
    Column,
    Function,
}

impl Fallback {
    /// As a test's label shows the argument, which PHP's `json_encode` writes.
    fn json(&self) -> String {
        match self {
            Fallback::Bool(value) => value.to_string(),
            Fallback::Int(value) => value.to_string(),
            Fallback::Text(value) => {
                let mut json = String::from("\"");
                for character in String::from_utf8_lossy(value).chars() {
                    match character {
                        '"' | '\\' | '/' => json.extend(['\\', character]),
                        '\n' => json.push_str("\\n"),
                        '\r' => json.push_str("\\r"),
                        '\t' => json.push_str("\\t"),
                        ' '..='~' => json.push(character),
                        _ => {
                            for unit in character.encode_utf16(&mut [0; 2]) {
                                let _ = write!(json, "\\u{unit:04x}");
                            }
                        }
                    }
                }
                json.push('"');

                json
            }
            Fallback::Null
            | Fallback::Float(_)
            | Fallback::EmptyList
            | Fallback::Case(..)
            | Fallback::Static(..)
            | Fallback::Arithmetic(..)
            | Fallback::SelfConstant(_)
            | Fallback::Made(..) => "null".to_owned(),
            Fallback::Caller(_, declared) => declared.json(),
        }
    }

    /// The value in a parameter of the type, or none for one it does not stand in as written. A `new` is made by
    /// [`Front::filled_default`].
    fn value(&self, kind: Type, classes: &HashMap<Instance, Arc<ClassInfo>>) -> Option<mir::Expression> {
        let written = match (self, kind) {
            (Fallback::Caller(_, declared), _) => return declared.value(kind, classes),
            (Fallback::Case(class, case), Type::Object) => {
                let class = classes.get(&Instance { class: class.clone(), arguments: Vec::new() })?;
                mir::Expression::Case(class.id, *class.cases.get(case)?)
            }
            (Fallback::Null, _) => return Some(mir::Expression::Null(kind)),
            (Fallback::Bool(value), Type::Bool | Type::MaybeBool) => mir::Expression::Bool(*value),
            (Fallback::Int(value), Type::Int | Type::MaybeInt) => mir::Expression::Int(*value),
            (Fallback::Int(value), Type::Float | Type::MaybeFloat) => {
                mir::Expression::IntToFloat(Box::new(mir::Expression::Int(*value)))
            }
            (Fallback::Arithmetic(operator, left, right), Type::Int | Type::MaybeInt) => {
                let [left, right] = [left, right].map(|side| side.value(Type::Int, classes).map(Box::new));
                mir::Expression::Binary(*operator, Type::Int, left?, right?)
            }
            (Fallback::Float(value), Type::Float | Type::MaybeFloat) => mir::Expression::Float(*value),
            (Fallback::Text(value), Type::Text) => mir::Expression::Text(value.clone()),
            (Fallback::EmptyList, Type::List(element)) => mir::Expression::List(element, Vec::new()),
            (Fallback::EmptyList, Type::Table { text, values }) => {
                let key = if text { Type::Text } else { Type::Int };
                mir::Expression::Table { key, values, entries: Vec::new() }
            }
            _ => return None,
        };

        Some(match kind {
            Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => mir::Expression::Some(Box::new(written)),
            _ => written,
        })
    }
}

/// The value of `global.M_PI` or `global.M_E`, which `Math` gives its constants, to the last bit of a `float`.
fn platform_float(value: &Expression<'_>) -> Option<f64> {
    let Expression::Access(Access::Property(access)) = value else {
        return None;
    };
    let (Expression::ConstantAccess(global), ClassLikeMemberSelector::Identifier(name)) =
        (access.object, &access.property)
    else {
        return None;
    };
    match (global.name.value(), name.value) {
        (b"global", b"M_PI") => Some(std::f64::consts::PI),
        (b"global", b"M_E") => Some(std::f64::consts::E),
        _ => None,
    }
}

/// The other side of a `==` or a `!=` with `null`, and whether it is a `!=`.
fn compares_null<'ast, 'arena>(binary: &'ast Binary<'arena>) -> Option<(&'ast Expression<'arena>, bool)> {
    let negated = match binary.operator {
        BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => false,
        BinaryOperator::NotEqual(_) | BinaryOperator::NotIdentical(_) => true,
        _ => return None,
    };
    let is_null = |side: &Expression<'_>| matches!(side.unparenthesized(), Expression::Literal(Literal::Null(_)));
    if is_null(binary.rhs) {
        return Some((binary.lhs, negated));
    }

    is_null(binary.lhs).then_some((binary.rhs, negated))
}

/// The type of `Sharp` the class of the lowercase name is.
/// Whether `hint` writes a built-in type, or a union of them.
fn writes_built_in(hint: &Hint<'_>) -> bool {
    match hint {
        Hint::Integer(_) | Hint::Float(_) | Hint::Bool(_) | Hint::String(_) => true,
        Hint::Generic(generic) => matches!(generic.name.value, b"List" | b"Map" | b"Set"),
        Hint::Union(union) => writes_built_in(union.left) && writes_built_in(union.right),
        _ => false,
    }
}

fn exception_of(class: &[u8]) -> Option<mir::Exception> {
    // `TypeError` is PHP's own, which `Property.set` throws for a value of another type.
    if class == b"typeerror" {
        return Some(mir::Exception::Type);
    }
    if class == b"argumentcounterror" {
        return Some(mir::Exception::ArgumentCount);
    }
    if class == b"pdoexception" {
        return Some(mir::Exception::Database);
    }
    let name = class.strip_prefix(b"sharp\\")?;

    // `Error` is PHP's own, and `Sharp.Error` is an interface.
    let named =
        |kind: &mir::Exception| *kind != mir::Exception::Error && kind.name().as_bytes().eq_ignore_ascii_case(name);

    mir::Exception::ALL.into_iter().find(named)
}

/// Whether the exception of `Sharp` extends the class of plain PHP with the lowercase name.
fn extends_plain(kind: mir::Exception, class: &[u8]) -> bool {
    let parents: &[&[u8]] = match kind {
        mir::Exception::Argument | mir::Exception::ArgumentOutOfRange => &[b"valueerror", b"error"],
        mir::Exception::InvalidOperation | mir::Exception::Deadlock => &[b"logicexception", b"exception"],
        mir::Exception::Format => &[b"unexpectedvalueexception", b"runtimeexception", b"exception"],
        mir::Exception::DivideByZero => &[b"divisionbyzeroerror", b"arithmeticerror", b"error"],
        mir::Exception::Overflow => &[b"arithmeticerror", b"error"],
        mir::Exception::Io | mir::Exception::Database => &[b"runtimeexception", b"exception"],
        mir::Exception::Base => &[b"exception"],
        mir::Exception::Error => &[b"error"],
        mir::Exception::Type | mir::Exception::ArgumentCount => &[b"error"],
    };

    parents.contains(&class)
}

fn interfaces_of<'program>(statements: &'program [Statement<'program>]) -> Vec<&'program Interface<'program>> {
    let mut interfaces = Vec::new();
    for statement in statements {
        match statement {
            Statement::Namespace(namespace) => interfaces.extend(interfaces_of(namespace.statements().as_slice())),
            Statement::Interface(interface) => interfaces.push(interface),
            _ => {}
        }
    }

    interfaces
}

/// The names of the type parameters of `list`.
fn names_of(list: Option<&TypeParameterList<'_>>) -> Vec<Vec<u8>> {
    list.iter().flat_map(|list| list.parameters.iter()).map(|parameter| parameter.name.value.to_vec()).collect()
}

/// A method or an operator of a class, which runs as a function under its name.
#[derive(Clone, Copy)]
struct Runs<'program> {
    name: &'program [u8],
    /// The receiver of an extension's method, which is its first parameter.
    receiver: Option<&'program FunctionLikeParameter<'program>>,
    parameters: Option<&'program FunctionLikeParameterList<'program>>,
    body: Code<'program>,
    /// What a method takes, which its body checks first.
    condition: Option<&'program WhenCondition<'program>>,
    /// Where a `set` is written, which takes the value it writes as `value` after its parameters.
    assigned: Option<u32>,
    /// In a property's accessor, whether the property's `get` has a body, which names its field.
    field: Option<bool>,
    /// What follows `name` in the name of the method it runs as: [`SETS`], [`WILL_SETS`] or nothing.
    suffix: &'static [u8],
    /// Where its name is written.
    name_span: Span,
    /// Whether a `set` has a `willSet` to call before it, once the object is built.
    watched: bool,
    /// The `didSet` that runs after a `set`, once the object is built.
    observer: Option<&'program PropertyHookConcreteBody<'program>>,
}

impl Runs<'_> {
    /// Whether `name` is the method it runs as.
    fn is_named(&self, name: &[u8]) -> bool {
        name.strip_suffix(self.suffix) == Some(self.name)
    }
}

/// What a function runs: a method's body, or the value of a computed property.
#[derive(Clone, Copy)]
enum Code<'program> {
    Body(&'program MethodBody<'program>),
    /// A named constructor, which makes the object its body runs on.
    Named(&'program NamedConstructor<'program>),
    Value(&'program Expression<'program>),
    Block(&'program Block<'program>),
    /// The expression of a `set => …`, run for what it does.
    Effect(&'program Expression<'program>),
    /// A `set;` whose property's `get` has a body: it writes the field.
    Store,
    /// The value of a `lazy` property, which its first read computes and keeps.
    Lazy(&'program Expression<'program>),
    /// The read or the write of an `extern` property by the key, which the class above answers for.
    Extern(&'program [u8]),
}

/// The accessors of a property that uses `field` or has a `set` body.
#[derive(Clone, Copy)]
struct Accessors<'program> {
    get: Option<&'program PropertyHookConcreteBody<'program>>,
    /// The `set` or `init`, and its body, or none for one that only writes the field.
    set: Option<(&'program PropertyHook<'program>, Option<&'program PropertyHookConcreteBody<'program>>)>,
    /// Whether it has a `willSet` or a `didSet`.
    observed: bool,
}

/// Whether the hook writes its property: a `set` or an `init`.
/// Whether the property is `extern`, which holds no value: its class above reads and writes it by name.
fn is_extern(property: &HookedProperty<'_>) -> bool {
    property.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Extern(_)))
}

/// The key the `extern` property is read and written under: the one `[Key]` names, else its own name.
fn extern_key<'program>(property: &'program HookedProperty<'program>, name: &'program [u8]) -> &'program [u8] {
    let attributes = property.attribute_lists.iter().flat_map(|list| list.attributes.iter());
    for attribute in attributes {
        let written = attribute.name.value();
        if written.rsplit(|byte| *byte == b'\\').next().is_none_or(|last| last != b"Key") {
            continue;
        }
        let first = attribute.argument_list.as_ref().and_then(|list| list.arguments.first());
        if let Some(Expression::Literal(Literal::String(key))) = first.and_then(|argument| argument.value())
            && let Some(key) = key.value
        {
            return key;
        }
    }

    name
}

fn writes(hook: &PropertyHook<'_>) -> bool {
    matches!(hook.name.value, b"set" | b"init")
}

fn hook_body<'program>(hook: &'program PropertyHook<'program>) -> Option<&'program PropertyHookConcreteBody<'program>> {
    match &hook.body {
        PropertyHookBody::Concrete(body) => Some(body),
        PropertyHookBody::Abstract(_) => None,
    }
}

/// The type a field of a number, a `bool` or a `string` writes, as PHP names it, and none for any other.
fn scalar_text(kind: mir::Type, written: &Written) -> Vec<u8> {
    let name: &[u8] = match kind {
        mir::Type::Int => b"int",
        mir::Type::Float => b"float",
        mir::Type::Bool => b"bool",
        mir::Type::Text => b"string",
        _ => return Vec::new(),
    };
    if matches!(written, Written::Nullable(_)) { [b"?".as_slice(), name].concat() } else { name.to_vec() }
}

/// The type a field of a union of numbers, `bool`, `string` and null writes, as PHP names it, and none for any other.
fn union_text(spelled: Option<&[u8]>) -> Vec<u8> {
    let Some(spelled) = spelled.and_then(|spelled| std::str::from_utf8(spelled).ok()) else {
        return Vec::new();
    };
    let parts: Vec<&str> = spelled.split('|').map(str::trim).collect();
    let known = ["string", "int", "float", "bool", "null"];
    if parts.len() < 2 || !parts.iter().all(|part| known.contains(part)) {
        return Vec::new();
    }

    // PHP names the members of a union in its own order.
    known.into_iter().filter(|part| parts.contains(part)).collect::<Vec<_>>().join("|").into_bytes()
}

/// The type a field of a class writes as PHP names it, and the class it holds an object of, where it holds one.
fn object_text(
    held: Option<&Concrete>,
    templates: &HashMap<Vec<u8>, Declared>,
    interfaces: &HashMap<Vec<u8>, Declared>,
) -> (Vec<u8>, Vec<u8>) {
    let (inner, nullable) = match held {
        Some(Concrete::Nullable(inner)) => (&**inner, true),
        Some(held) => (held, false),
        None => return (Vec::new(), Vec::new()),
    };
    let Concrete::Object(instance) = inner else {
        return (Vec::new(), Vec::new());
    };
    if !instance.arguments.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let Some(name) = type_of::type_text(templates, interfaces, inner) else {
        return (Vec::new(), Vec::new());
    };
    let written = if nullable { [b"?".as_slice(), &name].concat() } else { name.clone() };

    (written, name)
}

/// Each field of a PHP# class under the name PHP reads it by, in the order of the fields. A field the compiler adds
/// has no name, so no call reads it by one.
fn named_fields(
    template: &Declared,
    kinds: &[mir::Type],
    held: &[Concrete],
    templates: &HashMap<Vec<u8>, Declared>,
    interfaces: &HashMap<Vec<u8>, Declared>,
) -> Vec<mir::Property> {
    let named = template.fields.iter().zip(kinds).enumerate().map(|(at, ((field, written), kind))| {
        let member = template
            .members
            .iter()
            .find(|member| !member.is_static && (member.name == *field || storage(&member.name, true) == *field));
        let visibility = match member.map(|member| member.visibility) {
            Some(b"Protected") => 1,
            Some(b"Private") | None => 2,
            Some(_) => 0,
        };
        let (text, takes) = object_text(held.get(at), templates, interfaces);
        let writers = match member.and_then(|member| member.writer) {
            Some(b"Protected") => 1,
            Some(b"Private") => 2,
            Some(_) => 0,
            None => 3,
        };

        mir::Property {
            name: member.map_or_else(Vec::new, |member| member.name.clone()),
            visibility,
            declared_by: template.name.clone(),
            written: if *kind == mir::Type::Object {
                text
            } else if *kind == mir::Type::Mixed {
                union_text(member.and_then(|member| member.spelled()))
            } else {
                scalar_text(*kind, written)
            },
            word: None,
            set: None,
            takes,
            state: 0,
            writers,
            nullable: matches!(written, Written::Nullable(_)),
            strict: true,
        }
    });

    named.collect()
}

/// The field that holds the value of the property `name`. One whose `get` has a body is read through it, so its field
/// takes a name no member has.
fn storage(name: &[u8], gets: bool) -> Vec<u8> {
    if gets { [name, b"#field"].concat() } else { name.to_vec() }
}

/// The method a write of the property `name` calls.
fn setter(name: &[u8]) -> Vec<u8> {
    [name, SETS].concat()
}

/// The method the `willSet` of the property `name` runs as, so its `return` ends it and the write still runs.
fn will_setter(name: &[u8]) -> Vec<u8> {
    [name, WILL_SETS].concat()
}

fn is_lazy(property: &ComputedProperty<'_>) -> bool {
    property.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Lazy(_)))
}

/// The field that says whether the `lazy` property `name` was computed.
/// The field that says whether the `late` number `name` was written.
fn written_flag(name: &[u8]) -> Vec<u8> {
    [name, b" written"].concat()
}

fn lazy_flag(name: &[u8]) -> Vec<u8> {
    [name, LAZY].concat()
}

fn redispatches(modifiers: &Sequence<'_, Modifier<'_>>) -> bool {
    modifiers
        .iter()
        .any(|modifier| matches!(modifier, Modifier::Virtual(_) | Modifier::Abstract(_) | Modifier::Override(_)))
}

/// A method a write runs, which takes the value it writes.
fn declared_accessor(name: Vec<u8>, kind: Written, is_static: bool) -> DeclaredMethod {
    DeclaredMethod {
        name,
        type_parameters: Vec::new(),
        bounds: Vec::new(),
        parameters: vec![kind],
        named: Vec::new(),
        returns: None,
        is_static,
        is_virtual: false,
        is_abstract: false,
        computed: false,
        is_async: false,
        yields: false,
        variadic: false,
        optional: Vec::new(),
        when_used: false,
        receives: false,
        by_ref: false,
        test: None,
    }
}

/// What a property with only a `get` that runs code runs.
fn get_body<'program>(
    property: &'program HookedProperty<'program>,
) -> Option<&'program PropertyHookConcreteBody<'program>> {
    let mut hooks = property.hook_list.hooks.iter();
    let (Some(hook), None) = (hooks.next(), hooks.next()) else {
        return None;
    };
    let plain = property.behaviors.is_none() && property.initial_value.is_none();
    match &hook.body {
        PropertyHookBody::Concrete(body) if plain && hook.name.value.eq_ignore_ascii_case(b"get") => Some(body),
        _ => None,
    }
}

/// Whether a read of the property's name runs code, so no object has a slot for it.
fn runs_on_read(property: &Property<'_>) -> bool {
    match property {
        Property::Computed(_) => true,
        Property::Hooked(hooked) => get_body(hooked).is_some(),
        Property::Plain(_) => false,
    }
}

fn is_static(method: &Method<'_>) -> bool {
    method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Static(_)))
}

fn is_static_property(property: &Property<'_>) -> bool {
    let modifiers = match property {
        Property::Plain(plain) => &plain.modifiers,
        Property::Hooked(hooked) => &hooked.modifiers,
        Property::Computed(computed) => &computed.modifiers,
    };

    modifiers.iter().any(|modifier| matches!(modifier, Modifier::Static(_)))
}

/// An arm's pattern and guard, or none for the default.
type Tested<'arm> = Option<(&'arm Pattern<'arm>, Option<&'arm MatchGuard<'arm>>)>;

/// Whether `held` holds an object, and no null.
fn is_present(held: mir::Local) -> mir::Expression {
    let missing = mir::Expression::IsNull(Box::new(mir::Expression::Local(held)));

    mir::Expression::Unary(mir::Unary::Not, Box::new(missing))
}

/// Whether `held` holds an object of one of the classes.
fn object_of(held: mir::Local, classes: Vec<mir::ClassId>) -> mir::Expression {
    let value = mir::Expression::Boxed(Type::Object, Box::new(mir::Expression::Local(held)));
    let of_one = mir::Expression::IsOf(classes, Box::new(value));

    mir::Expression::And(Box::new(is_present(held)), Box::new(of_one))
}

/// Whether the object of an enum with data that `held` holds is the case with the tag. Every case's class holds its
/// tag in the same place.
fn is_case(held: mir::Local, class: mir::ClassId, tag: i64) -> mir::Expression {
    let read = mir::Expression::Field(Box::new(mir::Expression::Local(held)), class, TAG);

    mir::Expression::Binary(mir::Binary::Equal, Type::Int, Box::new(read), Box::new(mir::Expression::Int(tag)))
}

/// Whether a case of the enum `class` carries data.
/// The enum with data that `instance` is a case of.
fn enum_of(templates: &HashMap<Vec<u8>, Declared>, instance: &Instance) -> Option<Instance> {
    let end = instance.class.iter().rposition(|byte| *byte == b'\\')?;
    let owner = templates.get(&instance.class[..end]).filter(|owner| owner.kind == Kind::Union)?;

    Some(Instance { class: owner.key.clone(), arguments: instance.arguments.clone() })
}

/// Each case of the enum with data `instance`, with the tag its objects hold, in the order of the tags.
fn case_classes(templates: &HashMap<Vec<u8>, Declared>, instance: &Instance) -> Vec<(i64, Instance)> {
    let prefix = [instance.class.as_slice(), b"\\"].concat();
    let mut found: Vec<(i64, Instance)> = templates
        .values()
        .filter(|template| template.kind == Kind::Union && template.key.starts_with(&prefix))
        .filter_map(|template| match template.cases.first() {
            Some((_, Some(mir::CaseValue::Int(tag)))) => {
                Some((*tag, Instance { class: template.key.clone(), arguments: instance.arguments.clone() }))
            }
            _ => None,
        })
        .collect();
    found.sort_by_key(|(tag, _)| *tag);

    found
}

/// Whether a backed struct holds its value: it has no field, and computes no `value`.
fn holds_value(class: Item<'_>) -> bool {
    !class.members.iter().any(|member| match member {
        ClassLikeMember::Property(Property::Computed(property)) => variable_name(property.variable.name) == b"value",
        ClassLikeMember::Property(Property::Hooked(property)) if get_body(property).is_some() => {
            variable_name(property.item.variable().name) == b"value"
        }
        ClassLikeMember::Property(property) => !is_static_property(property),
        ClassLikeMember::Method(method) if method.name.value == class.name.value && !is_static(method) => method
            .parameter_list
            .parameters
            .iter()
            .any(|parameter| !parameter.modifiers.is_empty() || parameter.hooks.is_some()),
        _ => false,
    })
}

fn carries_data(class: Item<'_>) -> bool {
    class.machine
        || class.members.iter().any(
            |member| matches!(member, ClassLikeMember::EnumCase(case) if matches!(case.item, EnumCaseItem::Data(_))),
        )
}

/// Each member that gives a method of the machine's `case`, with the members it is one of: those of the case's block,
/// then those of the machine's body that need an object.
fn moves_of<'program>(
    class: Item<'program>,
    case: &'program EnumCase<'program>,
) -> impl Iterator<Item = (&'program ClassLikeMember<'program>, &'program Sequence<'program, ClassLikeMember<'program>>)>
{
    let block = match &case.body {
        EnumCaseBody::Members(block) => Some(&block.members),
        EnumCaseBody::Terminator(_) => None,
    };
    let block = block.into_iter().flat_map(|members| members.iter().map(move |member| (member, members)));
    let body = class.members.iter().filter(|member| match member {
        ClassLikeMember::Method(method) => !is_static(method),
        ClassLikeMember::Property(Property::Computed(_)) => true,
        _ => false,
    });

    block.chain(body.map(move |member| (member, class.members)))
}

/// Whether a `module` names `Dispatcher`, so it binds what runs the listeners of each `emit`.
fn binds_dispatcher(module: &Statement<'_>) -> bool {
    !Node::Statement(module)
        .filter_map(|node| match node {
            Node::Identifier(name) => name.value().ends_with(b"Dispatcher").then_some(()),
            _ => None,
        })
        .is_empty()
}

fn methods_of(class: Item<'_>) -> impl Iterator<Item = Runs<'_>> {
    runs_of(class.members, class.name.value)
}

/// What each member that runs code runs, but the constructor, which `owner` names.
fn runs_of<'program>(
    members: &'program Sequence<'program, ClassLikeMember<'program>>,
    owner: &'program [u8],
) -> impl Iterator<Item = Runs<'program>> {
    members.iter().flat_map(move |member| -> Vec<Runs<'program>> {
        match member {
            ClassLikeMember::Extension(extension) => extension
                .members
                .iter()
                .filter_map(|member| {
                    let ClassLikeMember::Method(method) = member else {
                        return None;
                    };
                    let receiver = if is_static(method) { None } else { extension.receiver_parameter() };

                    Some(Runs {
                        name: method.name.value,
                        receiver,
                        parameters: Some(&method.parameter_list),
                        body: Code::Body(&method.body),
                        condition: None,
                        assigned: None,
                        field: None,
                        suffix: b"",
                        watched: false,
                        name_span: method.name.span,
                        observer: None,
                    })
                })
                .collect(),
            ClassLikeMember::Indexer(indexer) => {
                let runs = |name, accessor: &'program IndexerAccessor<'program>, assigned| Runs {
                    name,
                    receiver: None,
                    parameters: Some(&indexer.parameter_list),
                    body: Code::Body(&accessor.body),
                    condition: None,
                    assigned,
                    field: None,
                    suffix: b"",
                    watched: false,
                    name_span: accessor.name.span,
                    observer: None,
                };
                let get = indexer.get().map(|get| runs(GET, get, None));
                let set = indexer.set().map(|set| runs(SET, set, Some(set.name.span.start.offset)));

                get.into_iter().chain(set).collect()
            }
            ClassLikeMember::Property(Property::Hooked(property)) => accessor_runs(property),
            member => runs(member, owner).into_iter().collect(),
        }
    })
}

/// What `member` runs, when it is one method, operator or computed property.
fn runs<'program>(member: &'program ClassLikeMember<'program>, owner: &'program [u8]) -> Option<Runs<'program>> {
    match member {
        ClassLikeMember::Method(method) if method.name.value != owner => Some(Runs {
            name: method.name.value,
            receiver: None,
            parameters: Some(&method.parameter_list),
            body: Code::Body(&method.body),
            condition: method.condition,
            assigned: None,
            field: None,
            suffix: b"",
            watched: false,
            name_span: method.name.span,
            observer: None,
        }),
        ClassLikeMember::NamedConstructor(constructor) => Some(Runs {
            name: constructor.name.value,
            receiver: None,
            parameters: Some(&constructor.parameter_list),
            body: Code::Named(constructor),
            condition: constructor.condition,
            assigned: None,
            field: None,
            suffix: b"",
            watched: false,
            name_span: constructor.name.span,
            observer: None,
        }),
        ClassLikeMember::Operator(operator) => Some(Runs {
            name: php_operator_name(&operator.symbol, operator.parameter_list.parameters.len())?,
            receiver: None,
            parameters: Some(&operator.parameter_list),
            body: Code::Body(&operator.body),
            condition: None,
            assigned: None,
            field: None,
            suffix: b"",
            watched: false,
            name_span: operator.span(),
            observer: None,
        }),
        ClassLikeMember::Property(Property::Computed(property)) => Some(Runs {
            name: property.variable.name.strip_prefix(b"$").unwrap_or(property.variable.name),
            receiver: None,
            parameters: None,
            condition: None,
            body: if is_lazy(property) {
                Code::Lazy(property.body.expression)
            } else {
                Code::Value(property.body.expression)
            },
            assigned: None,
            field: None,
            suffix: b"",
            watched: false,
            name_span: property.variable.span,
            observer: None,
        }),
        _ => None,
    }
}

/// What a property's `get` and `set` run.
fn accessor_runs<'program>(property: &'program HookedProperty<'program>) -> Vec<Runs<'program>> {
    let variable = property.item.variable();
    let name = variable.name.strip_prefix(b"$").unwrap_or(variable.name);
    if is_extern(property) {
        let key = extern_key(property, name);

        return property
            .hook_list
            .hooks
            .iter()
            .filter(|hook| hook.name.value == b"get" || writes(hook))
            .map(|hook| {
                let sets = writes(hook);

                Runs {
                    name,
                    receiver: None,
                    parameters: None,
                    condition: None,
                    body: Code::Extern(key),
                    assigned: sets.then_some(hook.name.span.start.offset),
                    field: None,
                    suffix: if sets { SETS } else { READS },
                    name_span: hook.name.span,
                    watched: false,
                    observer: None,
                }
            })
            .collect();
    }
    let hooks = &property.hook_list.hooks;
    let gets = hooks.iter().any(|hook| hook.name.value == b"get" && hook_body(hook).is_some());
    let will = hooks.iter().any(|hook| hook.name.value == b"willSet");
    let did = hooks.iter().find(|hook| hook.name.value == b"didSet").and_then(hook_body);

    hooks
        .iter()
        .filter(|hook| hook.name.value != b"didSet")
        .filter_map(|hook| {
            let sets = writes(hook);
            let suffix = match hook.name.value {
                b"get" => b"".as_slice(),
                b"willSet" => WILL_SETS,
                _ => SETS,
            };
            let takes = !suffix.is_empty();
            let body = match hook_body(hook) {
                Some(PropertyHookConcreteBody::Expression(body)) if takes => Code::Effect(body.expression),
                Some(PropertyHookConcreteBody::Expression(body)) => Code::Value(body.expression),
                Some(PropertyHookConcreteBody::Block(block)) => Code::Block(block),
                None if sets => Code::Store,
                None => return None,
            };

            Some(Runs {
                name,
                receiver: None,
                parameters: None,
                condition: None,
                body,
                assigned: takes.then_some(hook.name.span.start.offset),
                field: Some(gets),
                suffix,
                name_span: hook.name.span,
                watched: sets && will,
                observer: did.filter(|_| sets),
            })
        })
        .collect()
}

fn variable_name(name: &[u8]) -> Vec<u8> {
    name.strip_prefix(b"$").unwrap_or(name).to_vec()
}

/// The write of `value` to `target`, which gives the value.
fn write(target: Target, value: mir::Expression) -> mir::Expression {
    match target {
        Target::Local(local) => mir::Expression::Assign(local, Box::new(value)),
        Target::Element(place, index) => mir::Expression::SetElement(Box::new(place), Box::new(index), Box::new(value)),
        Target::Indexed(set, mut values, kept) => {
            values.push(mir::Expression::Assign(kept, Box::new(value)));

            mir::Expression::Then(Box::new(set.call(values)), Box::new(mir::Expression::Local(kept)))
        }
        Target::Field(object, class, index) => {
            mir::Expression::SetField(Box::new(object), class, index, Box::new(value))
        }
    }
}

/// The operator of `operator`, where one of the middle form answers it.
fn operator_of(operator: BinaryOperator<'_>) -> Option<mir::Binary> {
    Some(match operator {
        BinaryOperator::Addition(_) => mir::Binary::Add,
        BinaryOperator::Subtraction(_) => mir::Binary::Subtract,
        BinaryOperator::Multiplication(_) => mir::Binary::Multiply,
        BinaryOperator::Division(_) => mir::Binary::Divide,
        BinaryOperator::Modulo(_) => mir::Binary::Remainder,
        BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => mir::Binary::Equal,
        BinaryOperator::NotEqual(_) | BinaryOperator::NotIdentical(_) => mir::Binary::NotEqual,
        BinaryOperator::LessThan(_) => mir::Binary::Less,
        BinaryOperator::LessThanOrEqual(_) => mir::Binary::LessOrEqual,
        BinaryOperator::GreaterThan(_) => mir::Binary::Greater,
        BinaryOperator::GreaterThanOrEqual(_) => mir::Binary::GreaterOrEqual,
        BinaryOperator::Spaceship(_) => mir::Binary::Compare,
        BinaryOperator::Exponentiation(_) => mir::Binary::Power,
        BinaryOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        BinaryOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        BinaryOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        BinaryOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        BinaryOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

/// The operator a compound assignment applies, as `+=` applies `+`.
fn operator_of_assignment(operator: &AssignmentOperator) -> Option<mir::Binary> {
    Some(match operator {
        AssignmentOperator::Addition(_) => mir::Binary::Add,
        AssignmentOperator::Subtraction(_) => mir::Binary::Subtract,
        AssignmentOperator::Multiplication(_) => mir::Binary::Multiply,
        AssignmentOperator::Division(_) => mir::Binary::Divide,
        AssignmentOperator::Modulo(_) => mir::Binary::Remainder,
        AssignmentOperator::Exponentiation(_) => mir::Binary::Power,
        AssignmentOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        AssignmentOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        AssignmentOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        AssignmentOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        AssignmentOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

/// Whether the call `value` gives a `T?`.
fn gives_maybe(body: &Body<'_>, value: &mir::Expression) -> bool {
    match value {
        mir::Expression::Find(_, _, element) => element.maybe().is_maybe(),
        mir::Expression::Invoke(_, returns, _) => returns.is_some_and(Type::is_maybe),
        mir::Expression::Call(id, _) => body
            .tables
            .signatures
            .values()
            .any(|signature| signature.id == *id && signature.returns.is_some_and(Type::is_maybe)),
        _ => false,
    }
}

/// Whether the `?:` has a test that binds a variable, and takes that variable as its first branch.
fn binds_branch(conditional: &mago_syntax::cst::Conditional<'_>) -> bool {
    let Expression::Is(test) = conditional.condition.unparenthesized() else { return false };
    let Pattern::Type(TypePattern { variable: Some(bound), .. }) = test.pattern else { return false };

    matches!(conditional.then.map(Expression::unparenthesized),
        Some(Expression::ConstantAccess(name)) if name.name.value() == bound.value)
}

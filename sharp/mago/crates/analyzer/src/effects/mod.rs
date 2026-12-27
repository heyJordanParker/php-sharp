//! The effects of PHP# code, spec section 29.
//!
//! Mago analyzes files in parallel against signatures only, so no body knows its callees' effects while it is
//! analyzed. Each body records what it does by itself in an [`EffectSummary`] during its file's analysis, and
//! [`Effects::solve`] combines every summary once all files are analyzed.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use mago_codex::graph::strongly_connected_parts;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::SharpType;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::generic::TGenericParameter;
use mago_codex::ttype::get_sharp_type;
use mago_codex::ttype::union::TUnion;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::ACCEPTS_ANY_EFFECT;
use mago_names::EMIT_EFFECT;
use mago_names::binding::php_variable_name;
use mago_names::display_sharp_member;
use mago_names::scope::NamespaceScope;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_span::Span;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::ascii_lowercase_word;
use mago_word::empty_word;
use mago_word::word;

use crate::code::IssueCode;
use crate::utils::names::sharp_class_like_name;
use crate::utils::names::sharp_effect_name;

pub(crate) mod check;
pub mod groups;
pub mod positions;
pub(crate) mod summary;

/// A reason a body is impure other than a change of state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(crate) enum Effect {
    /// An effect named by its class, such as `Sharp\Http`: one an `extern` line lists for the plain PHP called, or the
    /// effect class of an object code reaches.
    Class(Word),
    /// A call into plain PHP whose `extern` line says `uses any`, which may have any effect, spec section 29.
    Any,
    /// An `emit`, spec section 15, which has the effect `Sharp\Events` whatever its listeners do. Its cause is the
    /// event's class and an empty member.
    Emit,
}

impl Effect {
    /// The effect as a `uses` names it, by full class name: its class, and `Sharp\Events` for an `emit`. `None` for a
    /// call whose `extern` line says `uses any`, which no `uses` names.
    pub(crate) fn named(self) -> Option<Word> {
        match self {
            Effect::Class(effect) => Some(effect),
            Effect::Emit => Some(events()),
            Effect::Any => None,
        }
    }
}

/// The state a body changes, named by the root of the place it writes. The same roots name the values a call passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub(crate) enum Changed {
    /// The object the body runs on.
    This,
    /// An object `this` holds in a field, or one such an object holds. Changing it changes no field of `this`, so a
    /// getter may, spec section 6.1, and a `readonly` value may not, since readonly reaches everything read through it,
    /// spec section 13.
    HeldByThis,
    /// What the caller passed as the parameter at this index.
    Parameter(u32),
    /// An object the parameter at this index holds in a field, or one such an object holds. A new object passed as the
    /// parameter is new, and what it was given is not.
    HeldByParameter(u32),
    /// State every body reaches, such as a static property.
    Shared,
    /// What a lambda holds that was declared outside it, at the offset of its declaration. It stays one through the
    /// lambdas around it, and ends at the method that declares it.
    Captured(u32),
    /// The result of the PHP# call at this offset, which is `Shared` when a body the call runs returns an object a
    /// static holds, and otherwise new: what the call is given has roots of its own. The solve resolves it.
    Result(u32),
    /// What is read out of the result of the call at this offset, which is `Shared` when a body the call runs returns
    /// an object a static holds, or a new one that holds such an object.
    Inside(u32),
}

impl Changed {
    /// The root of an object read from a place of this root: one `this` holds is held by `this`.
    pub(crate) fn held(self) -> Self {
        match self {
            Changed::This => Changed::HeldByThis,
            Changed::Parameter(index) => Changed::HeldByParameter(index),
            root => root,
        }
    }

    /// Whether this root is `this` or an object `this` holds, which a `readonly` value reaches.
    fn is_reached_from_this(self) -> bool {
        matches!(self, Changed::This | Changed::HeldByThis)
    }
}

/// The roots of a value. A value with no root is fresh: the body made it, so changing it changes nothing given.
pub(crate) type Roots = BTreeSet<Changed>;

/// A PHP# body.
///
/// It is a method by its lowercase class and method names, an accessor by its lowercase class, its
/// property's PHP name (`$total`) and `get` or `set`, a lambda by the name its function value's `source` gives it, an
/// initial value that is not constant, which runs in the constructor, or a static's on the first use of its class's
/// statics, by its lowercase class and its property's PHP name, a parameter's default that is not constant, which
/// runs each time a call leaves the argument out, by its method's lowercase class and method names and its PHP name, a
/// module binding's expression, by the name of the lambda it is scanned as, or a class constant's value, by its
/// lowercase class and its name. No call reaches a binding or a constant: the container runs one, and a read the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Body {
    Method(Word, Word),
    /// The `when` of a method, spec section 7, by its class and lowercase name.
    Condition(Word, Word),
    Accessor(Word, Word, Word),
    Lambda(Word),
    InitialValue(Word, Word),
    Default(Word, Word, Word),
    Binding(Word),
    Constant(Word, Word),
}

/// What a function value runs.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Runs {
    /// A PHP# lambda or method, whose effects only the solve knows.
    Body(Body),
    /// A method whose effects need no solve, as its full class name and its member, with the effects a call of it has:
    /// a plain PHP method's, which its `extern` line declares, an effect class's method's, and a PHP# method's
    /// without a body, which its `uses` lists.
    Declared { callee: (Word, Word), effects: Vec<Effect> },
    /// A plain PHP method or function that no `extern` line declares, as its full class name and its member, and the
    /// line it needs, as [`EffectSummary::undeclared`] holds one.
    Undeclared { callee: (Word, Word), line: (Word, Word) },
}

/// A lambda or a method value a body gives a place whose PHP# function type lists its effects. Spec section 29 holds
/// it to that list.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FunctionValue {
    pub(crate) runs: Runs,
    /// The effects the place's function type lists, by full class name.
    pub(crate) allowed: Vec<Word>,
    pub(crate) span: Span,
    /// What cannot hold the value, with each type as the value's file writes it, such as "a pure `Function<int(int)>`".
    pub(crate) holder: String,
    /// The code a value of the wrong type gets in this place, such as `invalid-argument`.
    pub(crate) code: IssueCode,
}

/// A call of a PHP# method without `readonly` through a readonly value, spec section 13. Only the solve knows whether
/// the method changes `this`, which its message says. Each text is as the calling file writes it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ReadonlyCall {
    pub(crate) callee: Body,
    pub(crate) span: Span,
    /// The code that calls: `render`, or `This lambda`.
    pub(crate) caller: String,
    /// The call, `order.markPaid`, and its readonly value, `order`.
    pub(crate) call: String,
    pub(crate) receiver: String,
    /// The method's name, its class and its declaration up to its parameters: `totalIn`, `Order` and
    /// `totalIn(string currency)`.
    pub(crate) method: String,
    pub(crate) class: String,
    pub(crate) declaration: String,
}

/// An error as the analysis gives it, kept as its parts so a stored summary holds it: each primary annotation, with the
/// span it marks and its message.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Report {
    pub(crate) code: IssueCode,
    pub(crate) message: String,
    pub(crate) annotations: Vec<(Span, Option<String>)>,
    pub(crate) notes: Vec<String>,
    pub(crate) help: Option<String>,
}

impl Report {
    /// The report of `issue` under `code`.
    pub(crate) fn of(code: IssueCode, issue: &Issue) -> Report {
        Report {
            code,
            message: issue.message.clone(),
            annotations: issue
                .annotations
                .iter()
                .filter(|annotation| annotation.is_primary())
                .map(|annotation| (annotation.span, annotation.message.clone()))
                .collect(),
            notes: issue.notes.clone(),
            help: issue.help.clone(),
        }
    }

    fn issue(&self) -> Issue {
        let mut issue = Issue::error(self.message.clone()).with_code(self.code.as_str());
        for (span, message) in &self.annotations {
            let annotation = Annotation::primary(*span);
            issue = issue.with_annotation(match message {
                Some(message) => annotation.with_message(message.clone()),
                None => annotation,
            });
        }
        for note in &self.notes {
            issue = issue.with_note(note.clone());
        }

        match &self.help {
            Some(help) => issue.with_help(help.clone()),
            None => issue,
        }
    }
}

/// An error about a string fixed at compile time, spec sections 12 and 24, whose value some calls compute from fixed
/// values: it holds only where each of those calls has no effects, which only the solve knows. A call with an effect
/// depends on more than its inputs, so the value is from data and the error `otherwise` stands, if there is one.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FixedCall {
    pub(crate) callees: Vec<FunctionLikeIdentifier>,
    pub(crate) reported: Report,
    pub(crate) otherwise: Option<Report>,
}

/// A call from one PHP# body to another, with the roots of what it passes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Call {
    pub(crate) callee: Body,
    pub(crate) span: Span,
    pub(crate) receiver: Roots,
    /// The roots of what the receiver holds that are not its own, as a new object holds what it was given.
    pub(crate) held: Roots,
    /// The roots of each argument, by the callee's parameter index.
    pub(crate) arguments: Vec<Roots>,
    /// The roots of what each argument holds that are not its own, by the same index, as [`Self::held`] has them.
    pub(crate) arguments_held: Vec<Roots>,
    /// The call's type arguments, by the callee's own type parameter index, as a read of attributes or a parse through
    /// one takes them, which [`through`] and [`Effects::solve`] substitute.
    pub(crate) type_arguments: Vec<TypeArgument>,
}

/// What a class value's `parse` or `createInstance` builds, spec section 25: a class it names, or the type argument at
/// an index of the body's own method, which each call gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Built {
    Class(Word),
    TypeParameter(u32),
}

/// What a call's type argument is to a read of the attributes of the class it names, `attributes<TAttribute>()`, spec
/// sections 1 and 25.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum TypeArgument {
    /// A type. `class` is the class-like it names, if it names one, whose attributes a read creates with no effects
    /// when [`built_by_sharp`] holds for it in the codebase the effects are solved against, and with every effect
    /// otherwise. `unbuildable` is the class whose construction has an effect that a `parse` of the type builds, as
    /// [`parse_builds`] finds it.
    Type { class: Option<Word>, unbuildable: Option<Word> },
    /// The type parameter at this index of the calling body's own method, which its callers give in turn.
    Parameter(u32),
}

/// Whether building a value of `class` has no effect, spec sections 1, 25 and 29: a PHP# class-like that no plain PHP
/// class extends or implements, since the value built is of the class or of one that extends or implements it, and
/// whose constructor, each one's own or inherited, PHP# declares, so it has no effect. An attribute read,
/// `new (type)(…)` and `createInstance` build such a value.
pub(crate) fn built_by_sharp(codebase: &CodebaseMetadata, class: Word) -> bool {
    let is_sharp = |class: Word| codebase.get_class_like(class).is_some_and(|class| class.flags.is_sharp());
    let written_in_sharp = |class: Word| {
        is_sharp(class)
            && codebase
                .get_declaring_method_class(class, word("__construct"))
                .is_none_or(|constructor| is_sharp(word(constructor.as_bytes())))
    };

    written_in_sharp(class)
        && codebase.get_all_descendants(class).iter().all(|descendant| written_in_sharp(word(descendant.as_bytes())))
}

/// The effect building an object of `class` has, spec sections 25 and 29, or `None` when its construction is pure: a
/// class [`built_by_sharp`], or one whose constructor's `extern` line, its own or its class's, says `uses none`. A
/// plain PHP class without a constructor runs no code to build. A constructor no line declares may have any effect.
pub(crate) fn construction_effect(codebase: &CodebaseMetadata, class: Word) -> Option<Effect> {
    if built_by_sharp(codebase, class) {
        return None;
    }
    let constructor = word("__construct");
    let declaring = codebase.get_declaring_method_class(class, constructor)?;
    if codebase.get_class_like(declaring).is_some_and(|declaring| declaring.flags.is_sharp()) {
        return None;
    }
    let Some(line) = codebase.extern_of_method(declaring, constructor) else {
        return Some(Effect::Any);
    };

    summary::plain_php_effects(line).into_iter().next()
}

/// Whether building an object of `class` has no effect, as [`construction_effect`] gives it.
pub(crate) fn construction_is_pure(codebase: &CodebaseMetadata, class: Word) -> bool {
    construction_effect(codebase, class).is_none()
}

/// The first class whose construction has an effect that a `parse` of a value of `parsed` builds, spec section 25,
/// anywhere inside it: the type's own class, a collection's keys and elements, a nullable's inner type, the fields a
/// struct's or class's `parse` reads, and each variant of a family, as the parse reads them. Each type parameter the
/// walk meets goes to `parameter`, since the type argument a call gives it is built too. `walked` holds the classes
/// already walked.
pub(crate) fn parse_builds(
    codebase: &CodebaseMetadata,
    parsed: &TUnion,
    parameter: &mut impl FnMut(&TGenericParameter),
    walked: &mut Vec<Word>,
) -> Option<Word> {
    parsed.types.iter().find_map(|atomic| match atomic {
        TAtomic::GenericParameter(generic) => {
            parameter(generic);

            None
        }
        _ => match get_sharp_type(atomic)? {
            SharpType::List(element) | SharpType::Set(element) | SharpType::Iterable(element) => {
                parse_builds(codebase, element, parameter, walked)
            }
            SharpType::Map(key, value) => parse_builds(codebase, key, parameter, walked)
                .or_else(|| parse_builds(codebase, value, parameter, walked)),
            SharpType::Class(class, _) => class_parse_builds(codebase, class, parameter, walked),
            _ => None,
        },
    })
}

/// [`parse_builds`] of a value of `class`: the class itself when its construction has an effect, and otherwise what
/// the parse of each of its fields, or of each of its variants for a family, builds.
fn class_parse_builds(
    codebase: &CodebaseMetadata,
    class: Word,
    parameter: &mut impl FnMut(&TGenericParameter),
    walked: &mut Vec<Word>,
) -> Option<Word> {
    if !construction_is_pure(codebase, class) {
        return Some(class);
    }
    let metadata = codebase.get_class_like(class).filter(|metadata| metadata.flags.is_sharp())?;
    if walked.contains(&metadata.name) {
        return None;
    }
    walked.push(metadata.name);
    if metadata.tag_key(codebase).is_some() {
        return codebase
            .variants(metadata)
            .into_iter()
            .find_map(|(_, variant)| class_parse_builds(codebase, variant.name, parameter, walked));
    }
    if !codebase.parses(metadata.name) {
        return None;
    }
    let fields: Vec<TUnion> =
        codebase.struct_parse_fields(metadata.name).into_iter().map(|field| field.r#type.clone()).collect();

    fields.iter().find_map(|field| parse_builds(codebase, field, parameter, walked))
}

/// Whether `body` builds an object of a class that PHP# declares, as each class it extends is: its constructor, a named
/// constructor, a declared `parse`, a default of one of them, or an initial value, spec section 29.
fn builds_in_sharp(codebase: &CodebaseMetadata, body: Body) -> bool {
    // The class's row answers all of this but its parents, so only a class with a parent is decoded.
    let generated_parse = |class: Word, method: Word| {
        codebase
            .class_like_row(class)
            .is_some_and(|row| method == if row.exact_names { word("parse") } else { ascii_lowercase_word(b"parse") })
    };
    let class = match (check::building(codebase, body), body) {
        (Some((class, _)), _) => class,
        (None, Body::Method(class, method)) if generated_parse(class, method) => class,
        _ => return false,
    };
    let is_sharp = |class: Word| codebase.class_like_row(class).is_some_and(|row| row.flags.is_sharp());

    codebase.class_like_row(class).is_some_and(|row| {
        is_sharp(class)
            && (!row.has_parent_class
                || codebase.get_class_like(class).is_some_and(|metadata| {
                    metadata.all_parent_classes.iter().all(|parent| is_sharp(codebase.class_key(*parent)))
                }))
    })
}

/// The calls of a method that maps routes which run after its first `Routes` call.
///
/// It holds the method as messages name it, as `Front.main`, that first call as written and its line, and each later
/// call outside a `Routes` call, in the order of the source, as written, with whether the body's own summary gives it
/// an effect and the bodies it calls.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AfterRoutes {
    pub(crate) method: String,
    pub(crate) routes_call: String,
    pub(crate) line: u32,
    pub(crate) calls: Vec<AfterRoutesCall>,
}

/// A call that runs after a method's first `Routes` call.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AfterRoutesCall {
    pub(crate) span: Span,
    pub(crate) written: String,
    pub(crate) has_effect: bool,
    pub(crate) callees: Vec<Body>,
}

/// A call a body can't see into: the root of the object it is given, the call, its callee and the place written.
pub(crate) type OpaqueCall = (Option<Changed>, Span, (Word, Word), Word);

/// A call of a method without a body: a root of what it is given, the call, its callee and the method called.
pub(crate) type AbstractCall = (Option<Changed>, Span, (Word, Word), Body);

/// A call of `parallel().map` or `parallel().filter`, spec section 12: the function they run on other threads shares
/// nothing it changes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Parallel {
    /// `map` or `filter`.
    pub(crate) method: Word,
    pub(crate) span: Span,
    /// The function as the source writes it.
    pub(crate) written: Word,
    /// What the function runs, `None` for a function value PHP# can't see into.
    pub(crate) runs: Option<Runs>,
    pub(crate) asynchronous: bool,
    /// The list's items or the function's result, when its type can't be copied: what the message says the function
    /// does, `takes` or `returns`, and the class.
    pub(crate) uncopied: Option<(Word, Word)>,
}

/// A call of `Database.transaction`, spec section 29: the database can refuse the transaction and run its body again.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Transaction {
    /// The body as the call gives it.
    pub(crate) span: Span,
    /// What the body runs.
    pub(crate) runs: Runs,
}

/// What one PHP# body does by itself: the effects of the plain PHP it calls, the PHP# bodies it calls, and the state
/// it changes. A lambda is part of the body that calls it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EffectSummary {
    pub(crate) body: Body,
    /// The body's member as messages name it: `price`, `total` for an accessor of `total`, or `operator +`.
    pub(crate) member: Word,
    /// Each effect, with the call that has it and that call's callee as its full class name and its member, with an
    /// empty class for a function and an empty member for a constructor.
    pub(crate) effects: Vec<(Effect, Span, (Word, Word))>,
    /// Each read of the attributes of the class the body's own type parameter at an index names, as
    /// `type.attributes<TAttribute>()` in `has<TAttribute>`, with the call and its callee: each call of the body gives
    /// it the effects of the class it names.
    pub(crate) attribute_reads: Vec<(u32, Span, (Word, Word))>,
    /// Each class value's build `parse` or `createInstance` makes, with the call and the member, `parse` or
    /// `createInstance`: of a class the class value names, or of the type argument at an index of the body's own
    /// method, which each call gives.
    pub(crate) builds: Vec<(Built, Span, Word)>,
    pub(crate) calls: Vec<Call>,
    /// The roots of the values the body returns, and of what those values hold.
    pub(crate) returns: Roots,
    pub(crate) returns_inside: Roots,
    /// Each change, with the write and the place written as the source writes it.
    pub(crate) changes: Vec<(Changed, Span, Word)>,
    /// Each change that makes a new value from the old one, so running it twice counts twice.
    pub(crate) counts: Vec<(Changed, Span, Word)>,
    pub(crate) transactions: Vec<Transaction>,
    pub(crate) function_values: Vec<FunctionValue>,
    /// Each call the body can't see into: of a function value, with no root and no callee, or of plain PHP on or with
    /// an object, with the object's root. Each comes with the callee and the place written.
    pub(crate) opaque_calls: Vec<OpaqueCall>,
    /// Each call of a method without a body, with a root of what it is given, `None` when it is given nothing the body
    /// shares. What an implementation changes is known only from its own body.
    pub(crate) abstract_calls: Vec<AbstractCall>,
    /// Each read of a value that can't be copied to another thread, a field of `this` or a variable a lambda captures,
    /// with its root, `This` or `Captured`, the place written and the class of the value.
    pub(crate) uncopied_reads: Vec<(Changed, Span, Word, Word)>,
    pub(crate) parallel: Vec<Parallel>,
    pub(crate) readonly_calls: Vec<ReadonlyCall>,
    pub(crate) fixed_calls: Vec<FixedCall>,
    /// Each call, `new` or property read of plain PHP that no `extern` line declares, spec section 29, with the line
    /// it needs: the full name of the class that declares the member reached, and an empty member, or an empty class
    /// and the full name of a function.
    pub(crate) undeclared: Vec<(Span, (Word, Word))>,
    /// The `none` a method with a body writes after `uses`, which changes nothing, spec section 29, since the method's
    /// effects come from its code.
    pub(crate) uses_none: Option<Span>,
    /// The `Routes` calls of a method that maps routes, and each call that runs after the first of them, spec
    /// section 29: the matched route's handler runs once `main` returns, so none of those calls may have an effect.
    pub(crate) after_routes: Option<AfterRoutes>,
    /// The name each import of the body's file gives its class, and the file's namespace and imports, as
    /// `Context::imported_names` and `Context::scope` hold them, shared by the file's bodies. A message about the body
    /// names classes, and the imports its code needs, as its file does.
    pub(crate) imports: Arc<WordMap<Word>>,
    pub(crate) scope: Arc<NamespaceScope>,
}

impl EffectSummary {
    /// Makes each of `summaries` whose `scope` or `imports` equals an earlier one's hold that one's `Arc`, giving back
    /// the sharing a cold compile has: its file's bodies hold one copy, and decoding a stored summary gives each its
    /// own.
    pub fn share_file_context(summaries: &mut [EffectSummary]) {
        let mut scopes: Vec<Arc<NamespaceScope>> = Vec::new();
        let mut imports: Vec<Arc<WordMap<Word>>> = Vec::new();
        for summary in summaries {
            summary.scope = first_equal(&mut scopes, &summary.scope);
            summary.imports = first_equal(&mut imports, &summary.imports);
        }
    }
}

/// The `Arc` among `kept` equal to `value`, or `value` itself, which `kept` then holds.
fn first_equal<T>(kept: &mut Vec<Arc<T>>, value: &Arc<T>) -> Arc<T>
where
    T: Eq,
{
    if let Some(found) = kept.iter().find(|candidate| *candidate == value) {
        return Arc::clone(found);
    }
    kept.push(Arc::clone(value));

    Arc::clone(value)
}

/// Why a body is impure, as the first call or write in it that leads there. Each name is a full class name and a
/// member, with an empty class for a function or a place written, and an empty member for a constructor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Impurity {
    /// The call or write in the checked body.
    pub(crate) span: Span,
    /// The PHP# bodies the call reaches, from the one the checked body calls down to the one that is impure by
    /// itself. Empty when the checked body is impure by itself.
    pub(crate) path: Vec<(Word, Word)>,
    /// The plain PHP callee, such as `Lib\Clock` and `now`, or the place written, such as `this.count`.
    pub(crate) cause: (Word, Word),
    /// The effect of the call, or `None` when the cause is a place written.
    pub(crate) effect: Option<Effect>,
    /// Whether the path ends at a member of the standard library that may have every effect, spec section 29, as
    /// `Property.get`, whose plain PHP call with `uses any` the caller can't state otherwise.
    pub(crate) every_effect: bool,
}

/// The cause of the effect a member of an effect class has by itself, spec section 29, which no call or write gives:
/// an empty class and an empty member.
pub(crate) fn member_of_effect_class() -> (Word, Word) {
    (empty_word(), empty_word())
}

impl Impurity {
    /// The reason as a sentence's predicate, such as "calls `Pdf.render`, which may have any effect", with each class
    /// named by `class_name` and each effect by `effect_name`.
    pub(crate) fn describe(&self, class_name: &dyn Fn(Word) -> String, effect_name: &dyn Fn(Word) -> String) -> String {
        if self.cause == member_of_effect_class()
            && let Some(Effect::Class(effect)) = self.effect
        {
            let class = format!("a member of the effect class `{}`", effect_name(effect));

            return match self.path.last() {
                Some(body) => format!("reaches `{}`, {class}", written(*body, class_name)),
                None => format!("is {class}"),
            };
        }

        if self.every_effect
            && let Some(body) = self.path.last()
        {
            return format!("reaches `{}`, which may have every effect", written(*body, class_name));
        }

        let cause = written(self.cause, class_name);
        match (self.path.last().map(|body| written(*body, class_name)), self.effect) {
            (None, Some(Effect::Class(effect))) => {
                format!("calls `{cause}`, which has the effect `{}`", effect_name(effect))
            }
            (None, Some(Effect::Any)) => format!("calls `{cause}`, which may have any effect"),
            (None, Some(Effect::Emit)) => {
                format!("emits `{cause}`, which has the effect `{}`", effect_name(events()))
            }
            (_, None) => self.describe_change(class_name),
            (Some(body), Some(Effect::Class(effect))) => {
                format!("reaches `{body}`, which calls `{cause}` with the effect `{}`", effect_name(effect))
            }
            (Some(body), Some(Effect::Any)) => format!("reaches `{body}`, which calls `{cause}` with any effect"),
            (Some(body), Some(Effect::Emit)) => {
                format!("reaches `{body}`, which emits `{cause}` with the effect `{}`", effect_name(events()))
            }
        }
    }

    /// The reason of an impurity that changes a place, which has no effect, as [`Self::describe`] gives it, such as
    /// "changes `this.count`", with each class named by `class_name`.
    pub(crate) fn describe_change(&self, class_name: &dyn Fn(Word) -> String) -> String {
        let cause = written(self.cause, class_name);
        match self.path.last() {
            Some(body) => format!("reaches `{}`, which changes `{cause}`", written(*body, class_name)),
            None => format!("changes `{cause}`"),
        }
    }
}

/// A class name and a member as a message writes them, the class named by `class_name`: `Clock.now`, or a function
/// value's `step` as written with no class, `Pdf.render` for the function `Vendor\Pdf\render`, named through its
/// namespace as spec section 23 calls it, as `Foundation.now` for Laravel's `now()`, and `Clock` with no member.
fn written((class, member): (Word, Word), class_name: &dyn Fn(Word) -> String) -> String {
    if class.is_empty() {
        let name = member;
        match name.as_bytes().iter().rposition(|byte| *byte == b'\\') {
            Some(separator) => display_sharp_member(
                class_name(word(&name.as_bytes()[..separator])),
                String::from_utf8_lossy(&name.as_bytes()[separator + 1..]),
            ),
            None => member.to_string(),
        }
    } else if member.is_empty() {
        class_name(class)
    } else {
        display_sharp_member(class_name(class), member)
    }
}

/// What a body does: an effect, a change of a root, or a read of the attributes of the type the type parameter at an
/// index of the body's own method names, whose effects each call gives, as [`through`] and [`Effects::solve`] substitute
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum Item {
    Effect(Effect),
    Changed(Changed),
    /// A change of a root that makes a new value from the old one, with the write and the place written. Each write is
    /// an item of its own, so each one a transaction's body reaches is refused at its line.
    Counts(Changed, Span, Word),
    AttributesOf(u32),
    /// A `parse` or `createInstance`, the member, of the type argument at an index of the body's own method, which
    /// each call gives, spec section 25.
    Builds(u32, Word),
    /// A `parse` or `createInstance`, the member, of a class whose construction has an effect, which the build is
    /// refused for where the class is known: the class value names it, or a call gives it as the type argument.
    Unbuildable(Word, Word),
    /// A call the body can't see into, on the object of a root when it has one, with the place written.
    Opaque(Option<Changed>, Word),
    /// A call of a method without a body, on a root of what it is given when it has one.
    Abstract(Option<Changed>, Body),
    /// A read of a value of the class, at the place written, that can't be copied to another thread.
    Uncopied(Changed, Word, Word),
}

impl Item {
    /// The effect the item has where it is, `None` for a change. A read of attributes that no call has named the type
    /// of may have every effect, as a read of a plain PHP class's does.
    fn effect(self) -> Option<Effect> {
        match self {
            Item::Effect(effect) => Some(effect),
            Item::AttributesOf(_) => Some(Effect::Any),
            Item::Changed(_)
            | Item::Counts(..)
            | Item::Builds(..)
            | Item::Unbuildable(..)
            | Item::Opaque(..)
            | Item::Abstract(..)
            | Item::Uncopied(..) => None,
        }
    }
}

/// Where an item of a body comes from: its own call or write, or a call whose callee has `via`'s item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Origin {
    span: Span,
    cause: (Word, Word),
    via: Option<(usize, Item)>,
}

/// The solved effects and changes of every PHP# body.
#[derive(Debug)]
pub struct Effects {
    bodies: Vec<Body>,
    /// Each body's lowercase class name and its member as messages name it.
    names: Vec<(Word, Word)>,
    /// Whether each body is a member of the standard library, whose calls a caller sees only through that member.
    standard_library: Vec<bool>,
    /// The imports and the scope of each body's file, which name the classes of a message about the body.
    imports: Vec<Arc<WordMap<Word>>>,
    scopes: Vec<Arc<NamespaceScope>>,
    index: HashMap<Body, usize>,
    /// Each body's items, its own in source order first, and each once.
    solved: Vec<Vec<(Item, Origin)>>,
    /// Each function value, with the position of the body that gives it, whose file names the classes of a message.
    function_values: Vec<(FunctionValue, usize)>,
    /// Each call of a method without `readonly` through a readonly value, with the position of the body that makes it.
    readonly_calls: Vec<(ReadonlyCall, usize)>,
    fixed_calls: Vec<FixedCall>,
    /// Each use of plain PHP no `extern` line declares, once, with the line it needs and the position of the body that
    /// makes it, whose file names the line's class: the body's own, and a value of the plain PHP method or function a
    /// function value gives a place.
    undeclared: Vec<(Span, (Word, Word), usize)>,
    /// Each `none` a method with a body writes after `uses`, with the position of the body.
    uses_none: Vec<(Span, usize)>,
    after_routes: Vec<AfterRoutes>,
    /// Each call of `parallel().map` or `parallel().filter`, with the position of the body that makes it.
    parallel: Vec<(Parallel, usize)>,
    transactions: Vec<Transaction>,
    /// The file of each call, with the position of each body it reaches.
    calls: Vec<(FileId, Vec<usize>)>,
    /// The files the solve read, which [`Effects::solved_from`] names.
    solved_from: positions::SolvedFrom,
    /// Whether [`Effects::move_to`] moved a position, so a store holds an earlier one.
    moved: bool,
}

/// What a stored [`Effects`] holds: each file's imports and scope once, which each body names by its place among them,
/// as the bodies of one file share one copy.
#[derive(serde::Serialize, serde::Deserialize)]
struct StoredEffects<'effects> {
    bodies: Cow<'effects, [Body]>,
    names: Cow<'effects, [(Word, Word)]>,
    standard_library: Cow<'effects, [bool]>,
    imports: Vec<Arc<WordMap<Word>>>,
    scopes: Vec<Arc<NamespaceScope>>,
    /// The place of each body's imports in `imports` and of its scope in `scopes`.
    contexts: Vec<(usize, usize)>,
    /// Each distinct item and cause once, which `solved` names by place: a large project's bodies hold each many times.
    items: Vec<Item>,
    causes: Vec<(Word, Word)>,
    solved: Vec<Vec<StoredItem>>,
    function_values: Cow<'effects, [(FunctionValue, usize)]>,
    readonly_calls: Cow<'effects, [(ReadonlyCall, usize)]>,
    fixed_calls: Cow<'effects, [FixedCall]>,
    undeclared: Cow<'effects, [Undeclared]>,
    uses_none: Cow<'effects, [(Span, usize)]>,
    after_routes: Cow<'effects, [AfterRoutes]>,
    parallel: Cow<'effects, [(Parallel, usize)]>,
    transactions: Cow<'effects, [Transaction]>,
    calls: Cow<'effects, [(FileId, Vec<usize>)]>,
    solved_from: Cow<'effects, [(FileId, [u8; 32])]>,
}

/// One item of a body's solve: the places of the item and of its cause, its origin's span, and the position of the
/// callee it comes through with the place of that callee's item.
type StoredItem = (u32, Span, u32, Option<(usize, u32)>);

/// The place of `value` in `values`, which `places` finds, adding it when it is new.
fn place_of<T>(value: T, values: &mut Vec<T>, places: &mut HashMap<T, u32>) -> u32
where
    T: Copy + Eq + std::hash::Hash,
{
    *places.entry(value).or_insert_with(|| {
        values.push(value);
        (values.len() - 1) as u32
    })
}

/// A use of plain PHP no `extern` line declares, with the line it needs and the position of the body that makes it.
type Undeclared = (Span, (Word, Word), usize);

/// Each of `values` once, by its `Arc`, and the place of each among them.
fn shared<T>(values: &[Arc<T>]) -> (Vec<Arc<T>>, Vec<usize>) {
    let mut places: HashMap<*const T, usize> = HashMap::default();
    let mut kept = Vec::new();
    let at = values
        .iter()
        .map(|value| {
            *places.entry(Arc::as_ptr(value)).or_insert_with(|| {
                kept.push(Arc::clone(value));
                kept.len() - 1
            })
        })
        .collect();

    (kept, at)
}

impl serde::Serialize for Effects {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let (imports, import_places) = shared(&self.imports);
        let (scopes, scope_places) = shared(&self.scopes);
        let (mut items, mut item_places) = (Vec::new(), HashMap::default());
        let (mut causes, mut cause_places) = (Vec::new(), HashMap::default());
        let solved = self
            .solved
            .iter()
            .map(|body| {
                body.iter()
                    .map(|(item, origin)| {
                        (
                            place_of(*item, &mut items, &mut item_places),
                            origin.span,
                            place_of(origin.cause, &mut causes, &mut cause_places),
                            origin.via.map(|(callee, item)| (callee, place_of(item, &mut items, &mut item_places))),
                        )
                    })
                    .collect()
            })
            .collect();
        let stored = StoredEffects {
            bodies: Cow::Borrowed(&self.bodies),
            names: Cow::Borrowed(&self.names),
            standard_library: Cow::Borrowed(&self.standard_library),
            imports,
            scopes,
            contexts: import_places.into_iter().zip(scope_places).collect(),
            items,
            causes,
            solved,
            function_values: Cow::Borrowed(&self.function_values),
            readonly_calls: Cow::Borrowed(&self.readonly_calls),
            fixed_calls: Cow::Borrowed(&self.fixed_calls),
            undeclared: Cow::Borrowed(&self.undeclared),
            uses_none: Cow::Borrowed(&self.uses_none),
            after_routes: Cow::Borrowed(&self.after_routes),
            parallel: Cow::Borrowed(&self.parallel),
            transactions: Cow::Borrowed(&self.transactions),
            calls: Cow::Borrowed(&self.calls),
            solved_from: Cow::Borrowed(&self.solved_from),
        };

        serde::Serialize::serialize(&stored, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Effects {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let stored = StoredEffects::deserialize(deserializer)?;
        let mut imports = Vec::with_capacity(stored.contexts.len());
        let mut scopes = Vec::with_capacity(stored.contexts.len());
        for (import, scope) in stored.contexts {
            let (Some(import), Some(scope)) = (stored.imports.get(import), stored.scopes.get(scope)) else {
                return Err(serde::de::Error::custom("a body names a file context the stored effects don't hold"));
            };
            imports.push(Arc::clone(import));
            scopes.push(Arc::clone(scope));
        }
        let item = |at: u32| {
            let unknown = || serde::de::Error::custom("a solved body names an item the stored effects don't hold");
            stored.items.get(at as usize).copied().ok_or_else(unknown)
        };
        let solved = stored
            .solved
            .iter()
            .map(|body| {
                body.iter()
                    .map(|&(own, span, cause, via)| {
                        let unknown =
                            || serde::de::Error::custom("a solved body names a cause the stored effects don't hold");
                        let cause = stored.causes.get(cause as usize).copied().ok_or_else(unknown)?;
                        let via = match via {
                            Some((callee, carried)) => Some((callee, item(carried)?)),
                            None => None,
                        };

                        Ok((item(own)?, Origin { span, cause, via }))
                    })
                    .collect::<Result<Vec<_>, D::Error>>()
            })
            .collect::<Result<Vec<_>, D::Error>>()?;
        let mut index = HashMap::default();
        for (position, body) in stored.bodies.iter().enumerate() {
            index.entry(*body).or_insert(position);
        }

        Ok(Effects {
            bodies: stored.bodies.into_owned(),
            names: stored.names.into_owned(),
            standard_library: stored.standard_library.into_owned(),
            imports,
            scopes,
            index,
            solved,
            function_values: stored.function_values.into_owned(),
            readonly_calls: stored.readonly_calls.into_owned(),
            fixed_calls: stored.fixed_calls.into_owned(),
            undeclared: stored.undeclared.into_owned(),
            uses_none: stored.uses_none.into_owned(),
            after_routes: stored.after_routes.into_owned(),
            parallel: stored.parallel.into_owned(),
            transactions: stored.transactions.into_owned(),
            calls: stored.calls.into_owned(),
            solved_from: std::sync::Arc::new(stored.solved_from.into_owned()),
            moved: false,
        })
    }
}

impl Effects {
    /// The files the solve read, each with the ID of the summaries it read of it.
    #[must_use]
    pub fn solved_from(&self) -> &[(FileId, [u8; 32])] {
        &self.solved_from
    }

    /// Whether a position of the solve moved since a store gave it.
    #[must_use]
    pub fn has_moved(&self) -> bool {
        self.moved
    }

    /// Keeps `files` as the ones the solve read.
    pub fn set_solved_from(&mut self, files: Vec<(FileId, [u8; 32])>) {
        self.solved_from = std::sync::Arc::new(files);
    }
}

impl EffectSummary {
    /// The body this summary describes.
    #[must_use]
    pub fn body(&self) -> Body {
        self.body
    }
}

/// The standard library's effect summaries, which a solve reads only for the bodies a project's bodies reach.
pub trait LibrarySummaries {
    /// The summary of the library body `body`, when the library has one.
    fn summary(&self, body: &Body) -> Option<&EffectSummary>;

    /// Each library body that overrides `body`, as [`overridden_bodies`] names what a body overrides, whose summaries a
    /// call of `body` may run.
    fn overriders(&self, body: &Body) -> &[Body];
}

/// A library of no summaries, for a solve over the summaries of its own files only.
struct NoLibrary;

impl LibrarySummaries for NoLibrary {
    fn summary(&self, _: &Body) -> Option<&EffectSummary> {
        None
    }

    fn overriders(&self, _: &Body) -> &[Body] {
        &[]
    }
}

/// The bodies `body` overrides, one for each parent class of its class.
///
/// A call to a method that can be overridden runs
/// any override, so it reaches every override's body. A call that leaves out an argument runs the default of the
/// override it reaches at that place, and a parameter an override adds after the method's own is one every call through
/// the method leaves out. A constructor overrides none: `new Saved()`, `: super()` and `: this()` each run the one
/// constructor they name.
#[must_use]
pub fn overridden_bodies(codebase: &CodebaseMetadata, body: Body) -> Vec<Body> {
    let (Body::Method(class, method) | Body::Default(class, method, _)) = body else {
        return Vec::new();
    };
    // The class's row says it has no parent to override, so the class isn't decoded to find none.
    if method.as_bytes() == b"__construct" || codebase.class_like_row(class).is_none_or(|row| !row.has_parent_class) {
        return Vec::new();
    }
    let place = |parameter: Word| {
        codebase.get_method(class, method).and_then(|own| own.parameters.iter().position(|own| own.name.0 == parameter))
    };
    codebase
        .get_class_like(class)
        .into_iter()
        .flat_map(|class| &class.all_parent_classes)
        .map(|parent| {
            let parent = codebase.class_key(*parent);
            match body {
                Body::Default(_, _, parameter) => place(parameter)
                    .and_then(|place| codebase.get_method(parent, method)?.parameters.get(place))
                    .map_or(Body::Method(parent, method), |at| Body::Default(parent, method, at.name.0)),
                _ => Body::Method(parent, method),
            }
        })
        .collect()
}

/// What a solve takes its groups' answers from, and where it keeps those it makes.
struct Kept<'kept> {
    names: &'kept [groups::SummaryName],
    previous: &'kept mut groups::Previous,
    next: &'kept mut groups::SolvedGroups,
    solved: &'kept mut usize,
}

impl Effects {
    /// Combines `summaries` into what each body does through every call: one solve over the strongly connected
    /// parts of the call graph, callees first, each part iterated until nothing grows.
    #[must_use]
    pub fn solve(codebase: &CodebaseMetadata, summaries: &[&EffectSummary]) -> Effects {
        Self::solve_reaching(codebase, summaries, &NoLibrary)
    }

    /// [`Self::solve`] over `summaries` and the summaries of `library` they reach: a library summary joins the solve
    /// when a body already in it calls the summary's body, or a method it overrides, and the library summaries it
    /// reaches join in turn. The solve holds the bodies the project reaches, and each one's effects are the ones a
    /// solve over every library summary gives it.
    #[must_use]
    pub fn solve_reaching<'summary>(
        codebase: &CodebaseMetadata,
        summaries: &[&'summary EffectSummary],
        library: &'summary dyn LibrarySummaries,
    ) -> Effects {
        Self::solve_keeping(codebase, summaries, library, None)
    }

    /// [`Self::solve_reaching`] over `summaries` named by `names`, which takes from `previous` the answer of each group
    /// of methods that call each other whose key it holds, and solves the rest. It gives the answers this solve made,
    /// for the next, and how many groups it solved.
    #[must_use]
    pub fn solve_changed<'summary>(
        codebase: &CodebaseMetadata,
        summaries: &[&'summary EffectSummary],
        names: &[groups::SummaryName],
        library: Option<&'summary dyn LibrarySummaries>,
        previous: groups::SolvedGroups,
    ) -> (Effects, groups::SolvedGroups, usize) {
        let (mut next, mut previous) = previous.into_solve();
        let mut solved = 0;
        let kept = Kept { names, previous: &mut previous, next: &mut next, solved: &mut solved };
        let effects = Self::solve_keeping(codebase, summaries, library.unwrap_or(&NoLibrary), Some(kept));

        (effects, next, solved)
    }

    fn solve_keeping<'summary>(
        codebase: &CodebaseMetadata,
        summaries: &[&'summary EffectSummary],
        library: &'summary dyn LibrarySummaries,
        kept: Option<Kept<'_>>,
    ) -> Effects {
        let given = summaries.len();
        let mut reached: Vec<&'summary EffectSummary> = summaries.to_vec();
        let mut known: HashSet<Body> = summaries.iter().map(|summary| summary.body).collect();
        let mut next = 0;
        while let Some(&summary) = reached.get(next) {
            next += 1;
            for call in &summary.calls {
                let callee = library.summary(&call.callee);
                let overriders = library.overriders(&call.callee).iter().filter_map(|body| library.summary(body));
                for found in callee.into_iter().chain(overriders) {
                    if known.insert(found.body) {
                        reached.push(found);
                    }
                }
            }
        }
        let summaries: &[&EffectSummary] = &reached;

        let mut index = HashMap::default();
        for (position, summary) in summaries.iter().enumerate() {
            index.entry(summary.body).or_insert(position);
        }

        let mut overrides: HashMap<Body, Vec<usize>> = HashMap::default();
        for (position, summary) in summaries.iter().enumerate() {
            for overridden in overridden_bodies(codebase, summary.body) {
                overrides.entry(overridden).or_default().push(position);
            }
        }

        // A callee with no summary contributes nothing but its overrides. A call of a method without a body has the
        // effects its `uses` lists instead of a callee.
        let bodies_of = |callee: &Body| -> Vec<usize> {
            index.get(callee).into_iter().chain(overrides.get(callee).into_iter().flatten()).copied().collect()
        };
        let targets: Vec<Vec<Vec<usize>>> = summaries
            .iter()
            .map(|summary| summary.calls.iter().map(|call| bodies_of(&call.callee)).collect())
            .collect();

        let successors: Vec<Vec<usize>> =
            targets.iter().map(|calls| calls.iter().flatten().copied().collect()).collect();

        // The bodies that return an object a static holds, or a new one that holds such an object, directly or
        // through a call, and each body's results of calls that are one.
        let mut returns_shared = vec![false; summaries.len()];
        let mut returns_shared_inside = vec![false; summaries.len()];
        let mut shared_results: Vec<HashSet<Changed>> = vec![HashSet::default(); summaries.len()];
        loop {
            let mut grew = false;
            for (position, summary) in summaries.iter().enumerate() {
                for (call, call_targets) in summary.calls.iter().zip(&targets[position]) {
                    let offset = call.span.start.offset;
                    if call_targets.iter().any(|&target| returns_shared[target]) {
                        grew |= shared_results[position].insert(Changed::Result(offset));
                        grew |= shared_results[position].insert(Changed::Inside(offset));
                    }
                    if call_targets.iter().any(|&target| returns_shared_inside[target]) {
                        grew |= shared_results[position].insert(Changed::Inside(offset));
                    }
                }

                let is_shared = |root: &Changed| resolved(*root, &shared_results[position]) == Some(Changed::Shared);
                if !returns_shared[position] && summary.returns.iter().any(is_shared) {
                    returns_shared[position] = true;
                    grew = true;
                }
                if !returns_shared_inside[position] && summary.returns_inside.iter().any(is_shared) {
                    returns_shared_inside[position] = true;
                    grew = true;
                }
            }

            if !grew {
                break;
            }
        }
        let calls: Vec<Vec<Call>> = summaries
            .iter()
            .zip(&shared_results)
            .map(|(summary, shared)| {
                let resolve =
                    |roots: &Roots| -> Roots { roots.iter().filter_map(|root| resolved(*root, shared)).collect() };
                summary
                    .calls
                    .iter()
                    .map(|call| Call {
                        receiver: resolve(&call.receiver),
                        held: resolve(&call.held),
                        arguments: call.arguments.iter().map(resolve).collect(),
                        arguments_held: call.arguments_held.iter().map(resolve).collect(),
                        type_arguments: call.type_arguments.clone(),
                        ..*call
                    })
                    .collect()
            })
            .collect();

        // Building an object of a class PHP# declares, with every parent, has no effect, spec section 29: a call of its
        // constructor, a named constructor, a declared `parse`, one of their defaults or an initial value brings in
        // the changes it makes but no effect, which the check refuses in the body itself.
        // An object a call returns is one the caller didn't have, such as a row read from the database, so a count of
        // it is no count of the caller's.
        let held_calls: Vec<Vec<Call>> = summaries
            .iter()
            .map(|summary| {
                let held = |roots: &Roots| -> Roots {
                    let returned = roots.iter().any(|root| matches!(root, Changed::Result(_) | Changed::Inside(_)));
                    if returned { Roots::new() } else { roots.clone() }
                };
                summary
                    .calls
                    .iter()
                    .map(|call| Call {
                        receiver: held(&call.receiver),
                        held: held(&call.held),
                        arguments: call.arguments.iter().map(held).collect(),
                        arguments_held: call.arguments_held.iter().map(held).collect(),
                        type_arguments: call.type_arguments.clone(),
                        ..*call
                    })
                    .collect()
            })
            .collect();

        let built_in_sharp: Vec<bool> =
            summaries.iter().map(|summary| builds_in_sharp(codebase, summary.body)).collect();

        // A property's read and write have no effect, spec section 6.1: a call of any accessor body brings in the
        // changes it makes but no effect, which the check refuses in the accessor's body.
        let accessors: Vec<bool> = summaries.iter().map(|summary| matches!(summary.body, Body::Accessor(..))).collect();

        // A body's items through every call, iterated over each strongly connected part, callees first, until
        // nothing grows. `quiet` is the solve for a body that builds `this`, spec section 6.2: no observer runs while
        // an object is built, so a write of `this` there or in a method it calls on `this` adds no observer, and a
        // call on `this` brings in the callee's quiet items, while any other call brings in its full ones.
        let fixpoint = |part: &[usize], solved: &mut Vec<Vec<(Item, Origin)>>, full: Option<&[Vec<(Item, Origin)>]>| {
            loop {
                let mut grew = false;
                for &body in part {
                    for ((call, held_call), call_targets) in
                        calls[body].iter().zip(&held_calls[body]).zip(&targets[body])
                    {
                        let on_this = call.receiver.contains(&Changed::This);
                        if full.is_some()
                            && on_this
                            && matches!(call.callee, Body::Accessor(_, _, kind)
                                    if matches!(kind.as_bytes(), b"willSet" | b"didSet"))
                        {
                            continue;
                        }
                        for &target in call_targets {
                            let source = match full {
                                Some(full) if !on_this => &full[target],
                                _ => &solved[target],
                            };
                            let reached: Vec<(usize, Item, Item)> = source
                                .iter()
                                .filter(|(item, _)| {
                                    let effectless = built_in_sharp[target] || accessors[target];
                                    !(effectless && matches!(item, Item::Effect(_)))
                                })
                                .flat_map(|(item, _)| {
                                    let call = if matches!(item, Item::Counts(..)) { held_call } else { call };
                                    through(codebase, *item, call).map(move |mapped| (target, *item, mapped))
                                })
                                .collect();
                            for (source, callee_item, item) in reached {
                                if !solved[body].iter().any(|(known, _)| *known == item) {
                                    let origin = Origin {
                                        span: call.span,
                                        cause: (empty_word(), empty_word()),
                                        via: Some((source, callee_item)),
                                    };
                                    solved[body].push((item, origin));
                                    grew = true;
                                }
                            }
                        }
                    }
                }

                if !grew {
                    break;
                }
            }
        };
        let own: Vec<Vec<(Item, Origin)>> =
            summaries.iter().zip(&shared_results).map(|(summary, shared)| own_items(summary, shared)).collect();
        let mut solved = own.clone();
        let mut quiet = own;
        let parts = strongly_connected_parts(&successors);
        match kept {
            None => {
                for part in &parts {
                    fixpoint(part, &mut solved, None);
                }
                for part in &parts {
                    fixpoint(part, &mut quiet, Some(&solved));
                }
            }
            Some(kept) => {
                // A summary the library gave is named by its own bytes, which change with the compiler alone.
                let names: Vec<groups::SummaryName> = kept
                    .names
                    .iter()
                    .copied()
                    .chain(summaries[given..].iter().map(|summary| groups::named(summary)))
                    .collect();
                let solve = groups::Solve {
                    codebase,
                    names: &names,
                    calls: &calls,
                    targets: &targets,
                    shared_results: &shared_results,
                    built_in_sharp: &built_in_sharp,
                    accessors: &accessors,
                };
                let count = summaries.len();
                let mut state = groups::Solved {
                    full: solved,
                    quiet,
                    full_hashes: vec![[0; 32]; count],
                    quiet_hashes: vec![[0; 32]; count],
                };
                for part in &parts {
                    let key = solve.key(part, &state);
                    if !solve.take(kept.previous, kept.next, key, part, &mut state) {
                        fixpoint(part, &mut state.full, None);
                        fixpoint(part, &mut state.quiet, Some(&state.full));
                        solve.keep_group(kept.next, key, part, &mut state);
                        *kept.solved += 1;
                    }
                }
                solved = state.full;
                quiet = state.quiet;
            }
        }
        for (body, quiet) in quiet.into_iter().enumerate() {
            if built_in_sharp[body] {
                solved[body] = quiet;
            }
        }

        Effects {
            bodies: summaries.iter().map(|summary| summary.body).collect(),
            names: summaries
                .iter()
                .map(|summary| match summary.body {
                    Body::Method(class, _)
                    | Body::Condition(class, _)
                    | Body::Accessor(class, _, _)
                    | Body::InitialValue(class, _)
                    | Body::Default(class, _, _)
                    | Body::Constant(class, _) => (class, summary.member),
                    Body::Lambda(_) | Body::Binding(_) => (empty_word(), summary.member),
                })
                .collect(),
            standard_library: summaries
                .iter()
                .map(|summary| match summary.body {
                    Body::Method(class, _)
                    | Body::Condition(class, _)
                    | Body::Accessor(class, _, _)
                    | Body::InitialValue(class, _)
                    | Body::Default(class, _, _)
                    | Body::Constant(class, _) => {
                        codebase.class_like_row(class).is_some_and(|row| codebase.is_standard_library_file(row.file_id))
                    }
                    Body::Lambda(_) | Body::Binding(_) => false,
                })
                .collect(),
            imports: summaries.iter().map(|summary| Arc::clone(&summary.imports)).collect(),
            scopes: summaries.iter().map(|summary| Arc::clone(&summary.scope)).collect(),
            index,
            solved,
            function_values: summaries
                .iter()
                .enumerate()
                .flat_map(|(position, summary)| {
                    summary.function_values.iter().map(move |value| (value.clone(), position))
                })
                .collect(),
            readonly_calls: summaries
                .iter()
                .enumerate()
                .flat_map(|(position, summary)| summary.readonly_calls.iter().map(move |call| (call.clone(), position)))
                .collect(),
            fixed_calls: summaries.iter().flat_map(|summary| summary.fixed_calls.iter().cloned()).collect(),
            undeclared: undeclared(summaries),
            uses_none: summaries
                .iter()
                .enumerate()
                .filter_map(|(position, summary)| Some((summary.uses_none?, position)))
                .collect(),
            after_routes: summaries.iter().filter_map(|summary| summary.after_routes.clone()).collect(),
            parallel: summaries
                .iter()
                .enumerate()
                .flat_map(|(position, summary)| summary.parallel.iter().map(move |site| (site.clone(), position)))
                .collect(),
            transactions: summaries.iter().flat_map(|summary| summary.transactions.iter().cloned()).collect(),
            solved_from: positions::SolvedFrom::default(),
            moved: false,
            calls: summaries
                .iter()
                .zip(targets)
                .flat_map(|(summary, targets)| {
                    summary.calls.iter().zip(targets).map(|(call, targets)| (call.span.file_id, targets))
                })
                .collect(),
        }
    }

    /// Each body the solve holds: the bodies of the summaries it solved, and the library bodies they reach.
    pub fn bodies(&self) -> impl Iterator<Item = Body> + '_ {
        self.bodies.iter().copied()
    }

    /// The files whose PHP# bodies a call in each file reaches, an override a call can run included, so an edit of
    /// one can change the effects of the calling file's functions. A method and a parameter's default are in the
    /// method's file, and an accessor and an initial value in its class's.
    #[must_use]
    pub fn callee_files(&self, codebase: &CodebaseMetadata) -> HashMap<FileId, HashSet<FileId>> {
        // A solved body is one its class declares, so the class's row gives its file and no method is decoded.
        let file_of = |body: Body| match body {
            Body::Method(class, _)
            | Body::Condition(class, _)
            | Body::Default(class, _, _)
            | Body::Accessor(class, _, _)
            | Body::InitialValue(class, _) => codebase.class_like_row(class).map(|row| row.file_id),
            Body::Lambda(_) | Body::Binding(_) | Body::Constant(..) => {
                unreachable!("a call reaches a method, an accessor, an initial value or a default")
            }
        };

        let mut files: HashMap<FileId, HashSet<FileId>> = HashMap::default();
        for (caller, targets) in &self.calls {
            for &target in targets {
                if let Some(callee) = file_of(self.bodies[target])
                    && callee != *caller
                {
                    files.entry(*caller).or_default().insert(callee);
                }
            }
        }

        files
    }

    /// Why `method` is impure, as a sentence's predicate that names classes as the method's file does, or `None` when
    /// it has no effect and changes neither `this`, a parameter nor shared state. A constructor's changes to `this` do
    /// not count, because its object is new.
    ///
    /// It answers only for a PHP# method with a body. It returns `None` for a function, a closure, a plain PHP method
    /// and a native `extern` method, whose effects no summary records.
    #[must_use]
    pub fn impurity(&self, codebase: &CodebaseMetadata, method: &FunctionLikeIdentifier) -> Option<String> {
        let FunctionLikeIdentifier::Method(class, method) = method else {
            return None;
        };

        let class = codebase.class_key(*class);
        let body = Body::Method(class, codebase.method_key(class, *method));
        let imports = &self.imports[*self.index.get(&body)?];

        self.body_impurity(body).map(|impurity| {
            impurity.describe(&|class| sharp_class_like_name(codebase, imports, class), &|effect| {
                sharp_effect_name(codebase, imports, effect)
            })
        })
    }

    /// The effects of the PHP# method or lambda `function`, by full class name, each once, as a function type's `uses`
    /// lists them: each effect of the plain PHP and the effect classes it reaches, and `Sharp\Events` when it emits.
    /// A change of state is no effect. A method without a body has the effects its `uses` lists, as a call of it does,
    /// when it holds each implementation to them, spec section 29. `None` when it calls plain PHP whose `extern` line
    /// says `uses any`, which no function type lists, and for a function no summary records and no such declaration
    /// holds, such as a plain PHP one.
    #[must_use]
    pub fn function_effects(
        &self,
        codebase: &CodebaseMetadata,
        function: &FunctionLikeIdentifier,
    ) -> Option<Vec<Word>> {
        let body = match function {
            FunctionLikeIdentifier::Method(class, method) => {
                if let Some(declaration) = holding_declaration(codebase, *class, *method) {
                    return Some(declaration.uses.clone());
                }
                let class = codebase.class_key(*class);
                Body::Method(class, codebase.method_key(class, *method))
            }
            FunctionLikeIdentifier::Closure(name) => Body::Lambda(*name),
            FunctionLikeIdentifier::Function(_) => unreachable!("PHP# declares no function outside a class"),
        };

        self.effects_of(&[*self.index.get(&body)?])
    }

    /// The effects of the accessor `accessor`, `get` or `set`, of the property `property` of the PHP# class `class`, as
    /// [`Self::function_effects`] gives a method's: those of its body and, for a `set`, of the observers that run inside
    /// it, spec section 6.2. An auto accessor runs no body of its own, so it has the effects of the observers alone.
    /// `None` when one of them calls plain PHP whose `extern` line says `uses any`, and for a property the class neither
    /// declares nor inherits.
    #[must_use]
    pub fn accessor_effects(
        &self,
        codebase: &CodebaseMetadata,
        class: Word,
        property: &[u8],
        accessor: &[u8],
    ) -> Option<Vec<Word>> {
        let property = php_variable_name(property);
        let declaring = *codebase.get_class_like(class)?.declaring_property_ids.get(&property)?;
        let declaring = codebase.class_key(declaring);
        let observers: &[&[u8]] = if accessor == b"set" { &[b"willSet", b"didSet"] } else { &[] };
        let positions: Vec<usize> = std::iter::once(accessor)
            .chain(observers.iter().copied())
            .filter_map(|body| self.index.get(&Body::Accessor(declaring, property, word(body))).copied())
            .collect();

        self.effects_of(&positions)
    }

    /// The effects the bodies at `positions` reach, each once, as [`Self::function_effects`] lists them, or `None` when
    /// one calls plain PHP whose `extern` line says `uses any`.
    fn effects_of(&self, positions: &[usize]) -> Option<Vec<Word>> {
        let mut effects = Vec::new();
        for (item, _) in positions.iter().flat_map(|position| &self.solved[*position]) {
            let Some(effect) = item.effect() else {
                continue;
            };
            let effect = effect.named()?;
            if !effects.contains(&effect) {
                effects.push(effect);
            }
        }

        Some(effects)
    }

    /// The issues of every effect rule. The getter rule reads only the solve, and the law rule reads which bodies are
    /// laws from `codebase`. Each message names classes as the file of the getter or law it refuses does.
    #[must_use]
    pub fn issues(&self, codebase: &CodebaseMetadata) -> IssueCollection {
        let mut issues = check::plain_php_has_extern_lines(self, codebase);
        issues.extend(check::getters_never_write_this(self, codebase));
        issues.extend(check::laws_must_be_pure(self, codebase));
        issues.extend(check::conditions_must_be_pure(self, codebase));
        issues.extend(check::function_values_must_fit_their_types(self, codebase));
        issues.extend(check::implementations_must_fit_their_declarations(self, codebase));
        issues.extend(check::bodies_write_no_uses_none(self, codebase));
        issues.extend(check::nothing_runs_after_routes(self));
        issues.extend(check::constructors_have_no_effects(self, codebase));
        issues.extend(check::accessors_have_no_effects(self, codebase));
        issues.extend(check::builds_have_pure_constructions(self, codebase));
        issues.extend(check::readonly_values_call_readonly_methods(self, codebase));
        issues.extend(check::fixed_calls_have_no_effects(self, codebase));
        issues.extend(check::values_have_no_effects(self, codebase));
        issues.extend(check::attributes_have_no_effects(self, codebase));
        issues.extend(check::parallel_functions_share_nothing(self, codebase));
        issues.extend(check::transaction_bodies_count_nothing(self));

        issues
    }

    /// Each call of a method without `readonly` through a readonly value, with what the method changes in `this`, the
    /// first write that leads there, or `None` when it changes nothing in `this` and only lacks the marker. The
    /// imports of the calling body's file name the classes of the write.
    fn readonly_calls(&self) -> impl Iterator<Item = (&ReadonlyCall, &WordMap<Word>, Option<Impurity>)> + '_ {
        self.readonly_calls.iter().map(|(call, caller)| {
            let change =
                self.first_item(call.callee, |item| matches!(item, Item::Changed(root) if root.is_reached_from_this()));

            (call, &*self.imports[*caller], change)
        })
    }

    /// The error each fixed string computed by calls gets, as [`FixedCall`] says: the one its calls' effects decide.
    fn fixed_call_issues(&self, codebase: &CodebaseMetadata) -> Vec<Issue> {
        self.fixed_calls
            .iter()
            .filter_map(|fixed| {
                let has_no_effects = fixed.callees.iter().all(|callee| {
                    matches!(callee, FunctionLikeIdentifier::Method(..))
                        && self.function_effects(codebase, callee).is_some_and(|effects| effects.is_empty())
                });
                let report = if has_no_effects { Some(&fixed.reported) } else { fixed.otherwise.as_ref() };

                report.map(Report::issue)
            })
            .collect()
    }

    /// Each use of plain PHP no `extern` line declares, with the line it needs, as [`EffectSummary::undeclared`] holds
    /// it, and the imports and the scope of the file that makes it.
    fn undeclared_uses(&self) -> impl Iterator<Item = (Span, (Word, Word), &WordMap<Word>, &NamespaceScope)> + '_ {
        self.undeclared
            .iter()
            .map(|(span, line, position)| (*span, *line, &*self.imports[*position], &*self.scopes[*position]))
    }

    fn body_impurity(&self, body: Body) -> Option<Impurity> {
        let constructor = matches!(body, Body::Method(_, method) if method.as_bytes() == b"__construct");

        self.first_item(body, |item| match item {
            Item::Opaque(..) | Item::Abstract(..) | Item::Uncopied(..) | Item::Changed(Changed::Captured(_)) => false,
            Item::Changed(root) => !(constructor && root.is_reached_from_this()),
            _ => true,
        })
    }

    /// Why `body` has an effect that `allowed` does not list.
    fn effect_outside(&self, codebase: &CodebaseMetadata, body: Body, allowed: &[Word]) -> Option<Impurity> {
        self.first_item(body, |item| item.effect().is_some_and(|effect| is_outside(codebase, effect, allowed)))
    }

    /// Every item `body` has.
    fn items(&self, body: Body) -> impl Iterator<Item = Item> + '_ {
        self.index.get(&body).into_iter().flat_map(|position| self.solved[*position].iter().map(|(item, _)| *item))
    }

    /// The implementations of the method without a body `called`.
    fn implementations<'effects>(
        &'effects self,
        codebase: &'effects CodebaseMetadata,
        called: Body,
    ) -> impl Iterator<Item = Body> + 'effects {
        let mut found: Vec<Body> =
            self.index.keys().copied().filter(|body| overridden_bodies(codebase, *body).contains(&called)).collect();
        found.sort_by_key(|body| self.index[body]);

        found.into_iter()
    }

    /// Each call of `Database.transaction`, with each count its body reaches: the root, the write and the place
    /// written.
    pub(crate) fn transaction_counts(&self) -> impl Iterator<Item = (&Transaction, Changed, Span, Word)> + '_ {
        self.transactions.iter().flat_map(move |site| {
            let body = match &site.runs {
                Runs::Body(body) => self.index.get(body),
                _ => None,
            };
            body.into_iter().flat_map(|position| &self.solved[*position]).filter_map(move |(item, _)| match item {
                Item::Counts(root, write, place) => Some((site, *root, *write, *place)),
                _ => None,
            })
        })
    }

    /// The issues `of_file` keeps beside the `solved` ones: a count in a transaction's body is the only error for its
    /// line, so the file's `async-shared-state` there, which would say to declare the class synchronized, goes.
    pub fn beside<'issues>(
        of_file: &'issues IssueCollection,
        solved: &'issues IssueCollection,
    ) -> impl Iterator<Item = &'issues Issue> {
        let code = IssueCode::AsyncSharedState.as_str();
        let counted: Vec<Span> =
            solved.iter().filter(|issue| issue.code.as_deref() == Some(code)).filter_map(Issue::primary_span).collect();

        of_file.iter().filter(move |issue| {
            issue.code.as_deref() != Some(code) || !issue.primary_span().is_some_and(|span| counted.contains(&span))
        })
    }

    /// Each call of `parallel().map` or `parallel().filter`, with the imports of its file.
    pub(crate) fn parallel_sites(&self) -> impl Iterator<Item = (&Parallel, &WordMap<Word>)> + '_ {
        self.parallel.iter().map(|(site, position)| (site, &*self.imports[*position]))
    }

    /// The first item of `body` that `keep` keeps, as the call or write in `body` that leads to it.
    fn first_item(&self, body: Body, keep: impl Fn(Item) -> bool) -> Option<Impurity> {
        self.first_items(body, keep).map(|(_, _, impurity)| impurity)
    }

    /// [`Self::first_item`], with the item `body` has and the item of the body where the chain of calls ends.
    fn first_items(&self, body: Body, keep: impl Fn(Item) -> bool) -> Option<(Item, Item, Impurity)> {
        let position = *self.index.get(&body)?;
        let &(mut item, mut origin) = self.solved[position]
            .iter()
            .filter(|(item, _)| keep(*item))
            .min_by_key(|(_, origin)| origin.span.start.offset)?;

        let own = item;
        let span = origin.span;
        let mut path = Vec::new();
        let mut every_effect = false;
        // Each item a call brings in was already its callee's, so the chain ends at a body's own call or write.
        while let Some((callee, callee_item)) = origin.via
            && let Some((_, callee_origin)) = self.solved[callee].iter().find(|(known, _)| *known == callee_item)
        {
            path.push(self.names[callee]);
            item = callee_item;
            origin = *callee_origin;
            // A plain PHP call with `uses any` in the standard library is the member's own, as `Property.get` runs any
            // `get`, so for code outside the library the chain ends at the member it calls.
            if !self.standard_library[position]
                && self.standard_library[callee]
                && matches!(item, Item::Effect(Effect::Any))
            {
                every_effect = true;
                break;
            }
        }

        // A read of attributes that no call named the type of reaches the standard library member it calls, as
        // `ClassMembers.attributes`, which may have every effect.
        if let Item::AttributesOf(_) = item {
            path.push(origin.cause);
            every_effect = true;
        }

        Some((own, item, Impurity { span, path, cause: origin.cause, effect: item.effect(), every_effect }))
    }

    /// The first function value given each place that has an effect its place's function type does not list, with
    /// what it runs as messages name it, a class and a member, the imports and the scope of the file that gives the
    /// value, and the call that has the effect: a call in the body it runs, or the value itself for a plain PHP method.
    fn unfit_function_values<'effects>(
        &'effects self,
        codebase: &'effects CodebaseMetadata,
    ) -> impl Iterator<
        Item = (&'effects FunctionValue, (Word, Word), &'effects WordMap<Word>, &'effects NamespaceScope, Impurity),
    > + 'effects {
        let mut reported: Vec<Span> = Vec::new();
        self.function_values.iter().filter_map(move |(value, giver)| {
            if reported.contains(&value.span) {
                return None;
            }

            let (name, impurity) = match &value.runs {
                Runs::Body(body) => {
                    (self.names[*self.index.get(body)?], self.effect_outside(codebase, *body, &value.allowed)?)
                }
                Runs::Declared { callee, effects } => {
                    let effect = effects.iter().find(|effect| is_outside(codebase, **effect, &value.allowed))?;

                    let impurity = Impurity {
                        span: value.span,
                        path: Vec::new(),
                        cause: *callee,
                        effect: Some(*effect),
                        every_effect: false,
                    };

                    (*callee, impurity)
                }
                // Its missing `extern` line is refused on its own.
                Runs::Undeclared { .. } => return None,
            };
            reported.push(value.span);

            Some((value, name, &*self.imports[*giver], &*self.scopes[*giver], impurity))
        })
    }

    /// Each method that maps routes with the first call after its first `Routes` call that has an effect.
    pub(crate) fn effects_after_routes(&self) -> impl Iterator<Item = (&AfterRoutes, &AfterRoutesCall)> + '_ {
        self.after_routes.iter().filter_map(|after| {
            let call = after.calls.iter().find(|call| {
                call.has_effect
                    || call
                        .callees
                        .iter()
                        .any(|callee| self.first_item(*callee, |item| item.effect().is_some()).is_some())
            })?;

            Some((after, call))
        })
    }

    /// Each `none` a method with a body writes after `uses`, with the method as messages name it, the imports of its
    /// file, and the first call in the body that has an effect, or `None` when the body has none.
    fn written_uses_none<'effects>(
        &'effects self,
        codebase: &'effects CodebaseMetadata,
    ) -> impl Iterator<Item = (Span, (Word, Word), &'effects WordMap<Word>, Option<Impurity>)> + 'effects {
        self.uses_none.iter().map(move |(span, position)| {
            (
                *span,
                self.names[*position],
                &*self.imports[*position],
                self.effect_outside(codebase, self.bodies[*position], &[]),
            )
        })
    }

    /// Each PHP# method, or default of one, with the first method without a body it implements whose `uses`, with the
    /// effect of the abstract effect class that declares it, does not list one of its effects, since a call of the
    /// declaration runs the defaults of the implementation it reaches. An effect class's implementation of its
    /// abstract effect is that effect, spec section 29, so it is held to nothing, and a fake is held to the effect:
    /// its class and member as messages name them, the declaration's class and metadata, the imports and the
    /// scope of its file, and the call that has the effect. An implementation of `Sharp\Dispatcher::dispatch` is held
    /// to nothing, spec section 15: it runs the listeners of every event, which may reach any effect.
    fn unfit_implementations<'effects>(
        &'effects self,
        codebase: &'effects CodebaseMetadata,
    ) -> impl Iterator<
        Item = (
            (Word, Word),
            Word,
            &'effects FunctionLikeMetadata,
            &'effects WordMap<Word>,
            &'effects NamespaceScope,
            Impurity,
        ),
    > + 'effects {
        self.bodies.iter().enumerate().filter(|(position, body)| self.index.get(body) == Some(position)).filter_map(
            move |(position, body)| {
                let (Body::Method(class, method) | Body::Default(class, method, _)) = *body else {
                    return None;
                };
                // A body that solved to nothing has no effect an ancestor's `uses` could leave out.
                if self.solved[position].is_empty() {
                    return None;
                }
                let metadata = codebase.get_class_like(class)?;

                metadata.all_parent_classes.iter().chain(&metadata.all_parent_interfaces).find_map(|ancestor| {
                    let declaration = holding_declaration(codebase, *ancestor, method)?;
                    let boundary = codebase
                        .class_like_row(*ancestor)
                        .filter(|row| row.flags.is_abstract_effect())
                        .map(|row| row.original_name);
                    if boundary.is_some() && metadata.flags.is_effect_class() {
                        return None;
                    }
                    let allowed: Vec<Word> = declaration.uses.iter().copied().chain(boundary).collect();
                    let impurity = self.effect_outside(codebase, *body, &allowed)?;

                    Some((
                        self.names[position],
                        *ancestor,
                        declaration,
                        &*self.imports[position],
                        &*self.scopes[position],
                        impurity,
                    ))
                })
            },
        )
    }

    /// Each body that `find` gives a reason for, with its member as messages name it, the imports and the scope of its
    /// file, and that reason.
    fn bodies_with<'effects>(
        &'effects self,
        find: impl Fn(&Self, Body) -> Option<Impurity> + 'effects,
    ) -> impl Iterator<Item = (Body, Word, &'effects WordMap<Word>, &'effects NamespaceScope, Impurity)> + 'effects
    {
        self.bodies.iter().enumerate().filter(|(position, body)| self.index.get(body) == Some(position)).filter_map(
            move |(position, body)| {
                find(self, *body).map(|impurity| {
                    (*body, self.names[position].1, &*self.imports[position], &*self.scopes[position], impurity)
                })
            },
        )
    }

    /// Each body that is impure, and why, as [`Self::bodies_with`] gives them.
    fn impure_bodies(&self) -> impl Iterator<Item = (Body, Word, &WordMap<Word>, &NamespaceScope, Impurity)> + '_ {
        self.bodies_with(Self::body_impurity)
    }

    /// Each `parse` or `createInstance` of a class whose construction has an effect, spec section 25, where the class is
    /// known: the call in the body whose class value names it, or the call that gives it as the type argument of a
    /// method that builds it. Each comes with the class, the member and the imports of the body's file.
    pub(crate) fn unbuildable(&self) -> impl Iterator<Item = (Span, Word, Word, &WordMap<Word>)> + '_ {
        self.bodies.iter().enumerate().filter(|(position, body)| self.index.get(body) == Some(position)).flat_map(
            move |(position, _)| {
                self.solved[position].iter().filter_map(move |(item, origin)| match *item {
                    Item::Unbuildable(class, member) => Some((origin.span, class, member, &*self.imports[position])),
                    _ => None,
                })
            },
        )
    }

    /// Each body that has an effect, a plain PHP call whose `extern` line says `uses any` included, and the first call
    /// that leads to one, as [`Self::bodies_with`] gives them. A change of state is no effect.
    fn bodies_with_effects(
        &self,
    ) -> impl Iterator<Item = (Body, Word, &WordMap<Word>, &NamespaceScope, Impurity)> + '_ {
        self.bodies_with(|effects, body| effects.first_item(body, |item| item.effect().is_some()))
    }

    /// Each body that changes the object it runs on, and the write that leads to it, as [`Self::bodies_with`] gives
    /// them: a `get` body never writes `this`, spec section 6.1.
    fn bodies_changing_this(
        &self,
    ) -> impl Iterator<Item = (Body, Word, &WordMap<Word>, &NamespaceScope, Impurity)> + '_ {
        self.bodies_with(|effects, body| effects.first_item(body, |item| item == Item::Changed(Changed::This)))
    }
}

/// Whether `allowed` does not list `effect`: an effect class it does not name, one of `uses any`, or an `emit` when
/// it does not name `Sharp\Events`. An effect is a class-like, named by its key, spec section 24, so the PHP# `Db` and
/// `DB` are two effects.
fn is_outside(codebase: &CodebaseMetadata, effect: Effect, allowed: &[Word]) -> bool {
    let named = match effect {
        Effect::Class(effect) => effect,
        Effect::Emit => events(),
        Effect::Any => return true,
    };
    let named = codebase.class_key(named);

    !allowed.iter().any(|known| codebase.class_key(*known) == named)
}

/// The effect an `emit` has, the class the standard library marks `EffectOfEmit`.
fn events() -> Word {
    word(EMIT_EFFECT)
}

/// The PHP# declaration without a body of `method` in `ancestor`, which holds each method that overrides it to its
/// `uses`, spec section 29, or `None` when there is none or the standard library marks it
/// [`ACCEPTS_ANY_EFFECT`], as `Dispatcher.dispatch`, which the engine calls with the listeners of every event (spec
/// section 15), and `Behavior<T>`'s `get` and `set`, which run as the accessors of a property that names the behavior
/// (spec section 6.4).
pub(crate) fn holding_declaration(
    codebase: &CodebaseMetadata,
    ancestor: Word,
    method: Word,
) -> Option<&FunctionLikeMetadata> {
    // Only an interface, a trait or an abstract class holds a method without a body, so the row of another class says
    // there is none and no method is decoded.
    let row = codebase.class_like_row(ancestor)?;
    if !(row.kind.is_interface() || row.kind.is_trait() || row.flags.is_abstract()) {
        return None;
    }
    codebase.get_method(ancestor, method).filter(|declaration| {
        declaration.flags.is_sharp()
            && declaration.method_metadata.as_ref().is_some_and(|method| method.is_abstract)
            && !declaration.has_attribute(codebase, word(ACCEPTS_ANY_EFFECT))
    })
}

/// Whether `name`, a class name as the binder resolves it, is an effect, spec section 29: an abstract effect class, the
/// standard library's among them, or `Events`.
fn is_effect(codebase: &CodebaseMetadata, name: Word) -> bool {
    codebase.class_key(name) == codebase.class_key(events())
        || codebase.get_class_like(name).is_some_and(|class| class.flags.is_abstract_effect())
}

/// Each use of plain PHP no `extern` line declares, spec section 29, once, with the line it needs and the position of
/// the body that makes it: each body's own, then each value of an undeclared plain PHP method or function a body gives
/// a place whose function type lists effects. A lambda runs inside each call it is passed to, so its uses are each
/// body's that walks it, and are kept once.
fn undeclared(summaries: &[&EffectSummary]) -> Vec<(Span, (Word, Word), usize)> {
    let own = summaries
        .iter()
        .enumerate()
        .flat_map(|(position, summary)| summary.undeclared.iter().map(move |(span, line)| (*span, *line, position)));
    let values = summaries.iter().enumerate().flat_map(|(position, summary)| {
        summary.function_values.iter().filter_map(move |value| match value.runs {
            Runs::Undeclared { line, .. } => Some((value.span, line, position)),
            _ => None,
        })
    });

    // A chain of calls into one class, as `Client.make().next().send()`, starts each call at one place, so the class
    // is reported there once.
    let mut undeclared: Vec<(Span, (Word, Word), usize)> = Vec::new();
    for (span, line, position) in own.chain(values) {
        if !undeclared.iter().any(|(known, known_line, _)| known.start == span.start && *known_line == line) {
            undeclared.push((span, line, position));
        }
    }

    undeclared
}

/// `root` with the result of a call resolved: `Shared` when `shared` holds it, and `None` when it is new.
fn resolved(root: Changed, shared: &HashSet<Changed>) -> Option<Changed> {
    match root {
        Changed::Result(_) | Changed::Inside(_) => shared.contains(&root).then_some(Changed::Shared),
        root => Some(root),
    }
}

/// A body's own effects and changes, in source order, an effect before a change at the same place.
fn own_items(summary: &EffectSummary, shared: &HashSet<Changed>) -> Vec<(Item, Origin)> {
    let mut items: Vec<(Item, Origin)> = Vec::new();
    let effects = summary.effects.iter().map(|(effect, span, cause)| (Item::Effect(*effect), *span, *cause));
    let attribute_reads =
        summary.attribute_reads.iter().map(|(index, span, cause)| (Item::AttributesOf(*index), *span, *cause));
    let builds = summary.builds.iter().map(|(built, span, member)| {
        let item = match *built {
            Built::Class(class) => Item::Unbuildable(class, *member),
            Built::TypeParameter(index) => Item::Builds(index, *member),
        };
        (item, *span, (empty_word(), *member))
    });
    let changes = summary.changes.iter().filter_map(|(changed, span, place)| {
        Some((Item::Changed(resolved(*changed, shared)?), *span, (empty_word(), *place)))
    });
    let counts = summary.counts.iter().filter_map(|(changed, span, place)| {
        Some((Item::Counts(resolved(*changed, shared)?, *span, *place), *span, (empty_word(), *place)))
    });
    // A call of plain PHP with a result nothing shares changes nothing shared.
    let opaque = summary.opaque_calls.iter().filter_map(|(root, span, callee, place)| {
        let root = match root {
            Some(root) => Some(resolved(*root, shared)?),
            None => None,
        };
        Some((Item::Opaque(root, *place), *span, *callee))
    });
    let uncopied = summary
        .uncopied_reads
        .iter()
        .map(|(root, span, place, class)| (Item::Uncopied(*root, *place, *class), *span, (empty_word(), *place)));
    let abstracts = summary.abstract_calls.iter().map(|(root, span, callee, called)| {
        (Item::Abstract(root.and_then(|root| resolved(root, shared)), *called), *span, *callee)
    });
    let own = effects.chain(attribute_reads).chain(builds).chain(changes).chain(counts);
    for (item, span, cause) in own.chain(opaque).chain(abstracts).chain(uncopied) {
        if !items.iter().any(|(known, _)| *known == item) {
            items.push((item, Origin { span, cause, via: None }));
        }
    }

    items.sort_by_key(|(_, origin)| origin.span.start.offset);
    items
}

/// What a callee's item is in the caller: an effect stays, a change maps through the roots the call passes, and a read
/// of attributes through a type parameter maps through the type argument the call gives it: none for a class
/// [`built_by_sharp`], spec sections 1 and 29, as `codebase` holds its descendants now, the caller's own type parameter
/// for one it passes on, and every effect for any other type.
fn through(codebase: &CodebaseMetadata, item: Item, call: &Call) -> std::vec::IntoIter<Item> {
    let roots: Vec<Changed> = match item {
        Item::Effect(_) | Item::AttributesOf(_) | Item::Builds(..) | Item::Unbuildable(..) => Vec::new(),
        Item::Changed(Changed::This) => call.receiver.iter().copied().collect(),
        Item::Changed(Changed::HeldByThis) => {
            call.receiver.iter().map(|root| root.held()).chain(call.held.iter().copied()).collect()
        }
        Item::Changed(Changed::Parameter(index)) => {
            call.arguments.get(index as usize).map(|roots| roots.iter().copied().collect()).unwrap_or_default()
        }
        Item::Changed(Changed::HeldByParameter(index)) => {
            let index = index as usize;
            let given = call.arguments.get(index).into_iter().flatten().map(|root| root.held());

            given.chain(call.arguments_held.get(index).into_iter().flatten().copied()).collect()
        }
        Item::Changed(Changed::Shared) => vec![Changed::Shared],
        Item::Changed(Changed::Captured(declaration)) if matches!(call.callee, Body::Lambda(_)) => {
            vec![Changed::Captured(declaration)]
        }
        Item::Changed(Changed::Captured(_) | Changed::Result(_) | Changed::Inside(_)) => Vec::new(),
        Item::Counts(..) | Item::Opaque(..) | Item::Abstract(..) | Item::Uncopied(..) => Vec::new(),
    };

    let counts: Vec<Item> = match item {
        Item::Counts(root, span, place) => through(codebase, Item::Changed(root), call)
            .filter_map(|mapped| match mapped {
                Item::Changed(root) => Some(Item::Counts(root, span, place)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };

    // A call the caller can't see into stays one, on the roots the caller passes its object from.
    let opaque: Vec<Item> = match item {
        Item::Opaque(None, _) => vec![item],
        Item::Opaque(Some(root), place) => through(codebase, Item::Changed(root), call)
            .filter_map(|mapped| match mapped {
                Item::Changed(root) => Some(Item::Opaque(Some(root), place)),
                _ => None,
            })
            .collect(),
        // A call given nothing shared may still change a static.
        Item::Abstract(root, called) => {
            let mapped: Vec<Item> = root
                .into_iter()
                .flat_map(|root| through(codebase, Item::Changed(root), call))
                .filter_map(|mapped| match mapped {
                    Item::Changed(root) => Some(Item::Abstract(Some(root), called)),
                    _ => None,
                })
                .collect();

            if mapped.is_empty() { vec![Item::Abstract(None, called)] } else { mapped }
        }
        // A thread copies an item whole, so only a read of the caller's own `this` is one of a field left uncopied.
        Item::Uncopied(Changed::This, ..) if call.receiver.contains(&Changed::This) => vec![item],
        Item::Uncopied(Changed::Captured(_), ..) if matches!(call.callee, Body::Lambda(_)) => vec![item],
        _ => Vec::new(),
    };

    let effect = match item {
        Item::Effect(_) => Some(item),
        Item::AttributesOf(index) => match call.type_arguments.get(index as usize) {
            Some(TypeArgument::Type { class: Some(class), .. }) => {
                (!built_by_sharp(codebase, *class)).then_some(Item::Effect(Effect::Any))
            }
            Some(TypeArgument::Parameter(own)) => Some(Item::AttributesOf(*own)),
            Some(TypeArgument::Type { class: None, .. }) | None => Some(Item::Effect(Effect::Any)),
        },
        // A build of the type argument the call gives is refused at the call when the type builds a class whose
        // construction has an effect, anywhere inside it, and passes on as the caller's own type parameter. A type no
        // call names is built at run time only when its construction is pure, so it reaches nothing.
        Item::Builds(index, member) => match call.type_arguments.get(index as usize) {
            Some(TypeArgument::Type { unbuildable: Some(class), .. }) => Some(Item::Unbuildable(*class, member)),
            Some(TypeArgument::Parameter(own)) => Some(Item::Builds(*own, member)),
            Some(TypeArgument::Type { unbuildable: None, .. }) | None => None,
        },
        // A refused build is the body's that names the class, and no caller's.
        Item::Changed(_)
        | Item::Counts(..)
        | Item::Unbuildable(..)
        | Item::Opaque(..)
        | Item::Abstract(..)
        | Item::Uncopied(..) => None,
    };

    effect
        .into_iter()
        .chain(roots.into_iter().map(Item::Changed))
        .chain(counts)
        .chain(opaque)
        .collect::<Vec<_>>()
        .into_iter()
}

//! A checked PHP# file as the declarations of the code laws reach, and the questions of its own laws.
//!
//! The translation reads the same `CheckedProgram` the bridge lowers to the `.sharpc` file: one checked tree, two back
//! ends. It translates only what a law reaches, and records each construct a law cannot reason about where it stands, so a
//! law that reaches it is refused with the construct named.

mod body;
mod loops;
mod machine;
pub(crate) mod names;
mod pattern;
pub(crate) mod proof;

use std::borrow::Cow;

use mago_analyzer::smaller::Smaller;
use mago_analyzer::smaller::Step;
use mago_codex::condition::takes;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::scanner::get_union_from_hint;
use mago_codex::ttype::resolution::TypeResolutionContext;
use mago_database::file::FileId;
use mago_names::binding::Binding;
use mago_names::binding::php_method_name;
use mago_names::binding::php_operator_name;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::DeclarationKind;
use mago_span::HasSpan;
use mago_span::Span;

use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Enum;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Extension;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Hint;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Inheritance;
use mago_syntax::cst::Interface;
use mago_syntax::cst::Law as LawNode;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::Module;
use mago_syntax::cst::ModuleMember;
use mago_syntax::cst::NamespaceBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Operator;
use mago_syntax::cst::PartialArgument;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyHookBody;
use mago_syntax::cst::PropertyHookConcreteBody;
use mago_syntax::cst::Sequence;
use mago_syntax::cst::Statement;
use mago_syntax::dialect::Dialect;
use mago_word::Word;
use mago_word::word;

use crate::issues;
use crate::reach::Question;
use crate::reach::Reach;
use crate::reach::ask;
use crate::reach::asked_by;
use crate::smt;
use crate::translate::body::Body;
use crate::translate::body::class_value;
use crate::translate::body::pair_method;
use crate::translate::machine::case_class;
use crate::translate::proof::Fact;
use crate::translate::proof::Proof;
use crate::translate::proof::Prover;

/// The law checker's translation of one accepted `.sharp` file: its laws and the declarations laws reach in it.
///
/// A standard library file's translation is kept in the library's codex without its laws, which its release proved, so
/// a project's laws take the declarations they reach from it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Translation {
    pub(crate) file: FileId,
    /// Workspace-relative, with `/` separators.
    pub(crate) name: Vec<u8>,
    #[serde(skip)]
    pub(crate) laws: Vec<Law>,
    pub(crate) declarations: Vec<Declaration>,
    /// What the translation asked the walk and of other files' declarations, in the order first asked.
    pub(crate) asked: Vec<Question>,
}

impl Translation {
    /// What the translation read of the walk and of other files: it holds while its file does and
    /// [`Reach::answers`] gives these the same hash.
    #[must_use]
    pub fn asked(&self) -> &[Question] {
        &self.asked
    }

    /// Names each file the translation names as `moved` gives it, a file it gives none for as it was: a standard library
    /// file's translation, written where the library's package is the workspace, moves to where a project installs the
    /// package.
    pub fn relocate(&mut self, moved: impl Fn(FileId) -> Option<(FileId, Vec<u8>)>) {
        let file = |file_id: FileId| moved(file_id).map_or(file_id, |(file_id, _)| file_id);
        if let Some((file_id, name)) = moved(self.file) {
            self.file = file_id;
            self.name = name;
        }
        for declaration in &mut self.declarations {
            declaration.span.file_id = file(declaration.span.file_id);
            for used in &mut declaration.uses {
                used.file = used.file.map(file);
            }
            for construct in &mut declaration.unmodeled {
                construct.span.file_id = file(construct.span.file_id);
            }
        }
    }
}

/// A [`Translation`] with its laws, as a compile keeps it for the next one, which checks the laws of a file whose
/// compiled code it kept without translating the file again.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct KeptTranslation(Translation, Vec<Law>);

impl From<&Translation> for KeptTranslation {
    fn from(translation: &Translation) -> Self {
        Self(translation.clone(), translation.laws.clone())
    }
}

impl From<KeptTranslation> for Translation {
    fn from(KeptTranslation(translation, laws): KeptTranslation) -> Self {
        Self { laws, ..translation }
    }
}

/// A law the file states.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Law {
    /// As PHP# writes it: `addKeepsCurrency`.
    pub(crate) name: String,
    /// The name of its statement: `App.Shared.Money.addKeepsCurrency`.
    pub(crate) statement: String,
    /// From `law` to the law's name, where its errors are reported.
    pub(crate) span: Span,
    pub(crate) proof: Proof,
    /// For a PHP# implementer's proof of an interface's law, spec sections 22 and 28, what an open proof reports on the
    /// implementer: "`MemoryLedger.credit` breaks `Ledger.creditAdds`.". None for any other law.
    pub(crate) broken: Option<String>,
    pub(crate) test: Option<TestClaim>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct TestClaim {
    pub(crate) test: String,
    pub(crate) claims: usize,
    pub(crate) span: Span,
    pub(crate) written: Vec<String>,
    /// The whole test method, which the fix deletes.
    pub(crate) method: Span,
    /// The file and offset of the closing brace of the class the claim calls, where the fix writes the laws.
    pub(crate) target: Option<(FileId, u32)>,
}

/// A law's statement and what its proof needs of it.
struct LawStatement {
    text: String,
    uses: Vec<Use>,
    unmodeled: Vec<Unmodeled>,
    /// Each parameter as the binder `(name : Type)`.
    binders: Vec<String>,
    /// Each parameter's name.
    parameters: Vec<String>,
    /// What it states of each value it takes: its type's range and its class-like's precondition.
    preconditions: Vec<String>,
}

/// One declaration: a type, a definition or a law's statement.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Declaration {
    /// Its name, as `names` writes it.
    pub(crate) key: String,
    pub(crate) span: Span,
    pub(crate) text: String,
    pub(crate) uses: Vec<Use>,
    pub(crate) unmodeled: Vec<Unmodeled>,
    pub(crate) role: Role,
    /// What a method makes smaller on each call it makes of itself or of a method that calls it back.
    pub(crate) measure: Option<Measure>,
    /// The assignment of a list pattern's rest in a method's body, with why a recursion says so.
    pub(crate) reassigned_rest: Option<(Span, String)>,
}

/// What a declaration is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Role {
    /// A class, an enum or an interface: a cycle of it with any other type is a type that holds itself.
    Type,
    /// A class's `__construct`, which builds its value: a cycle of them builds a type that holds itself.
    Constructor,
    /// A method, a law's statement or a parameter's default, which computes: a cycle of them is a recursion.
    Definition,
}

/// A declaration another one uses.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Use {
    pub(crate) key: String,
    /// The file that declares it, when the analysis knows it.
    pub(crate) file: Option<FileId>,
    /// As messages name it: `Money.add`.
    pub(crate) place: String,
    /// The smaller value the use passes, when it is a call of a method of the same class.
    pub(crate) smaller: Option<Smaller>,
    /// Whether it only names a type, as a parameter's or a field's declared type does, and reads nothing inside the
    /// type's values, so the type's own problems are not the user's.
    pub(crate) names_only: bool,
}

/// The parameter a recursive method's calls each make smaller, by the same step.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Measure {
    pub(crate) parameter: usize,
    pub(crate) step: Step,
}

impl Measure {
    /// The measure of a method, from the calls among `uses` that pass a smaller value, when they all make the same parameter smaller by the same step.
    fn of(uses: &[Use]) -> Option<Measure> {
        let mut calls = uses.iter().filter_map(|used| used.smaller);
        let first = calls.next()?;
        if !calls.all(|call| call.parameter == first.parameter && call.step == first.step) {
            return None;
        }

        Some(Measure { parameter: first.parameter, step: first.step })
    }
}

/// A construct the translation does not model.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Unmodeled {
    pub(crate) span: Span,
    /// What it is: `a float`.
    pub(crate) what: String,
    /// The declaration that holds it, as messages name it: `Price.ratio`.
    pub(crate) place: String,
    pub(crate) reason: Cow<'static, str>,
}

/// Translates the laws of `checked` and every declaration in it that a law of the project reaches.
///
/// A declaration of another file sits where `codebase`, the analysis `checked` was checked against, names it.
#[must_use]
pub fn translate(checked: &CheckedProgram<'_>, reach: &Reach, codebase: &CodebaseMetadata) -> Translation {
    let file = checked.file();
    let mut translator = Translator {
        checked,
        reach,
        codebase,
        translation: Translation {
            file: file.id,
            name: file.name.to_vec(),
            laws: Vec::new(),
            declarations: Vec::new(),
            asked: Vec::new(),
        },
    };

    let ((), asked) = asked_by(|| {
        for statement in &checked.program().statements {
            translator.statement(statement);
        }
    });
    translator.translation.asked = asked;

    translator.translation
}

const TEST: &[u8] = b"Sharp\\Testing\\Test";

/// How a field's type holds the type it is a field of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    Absent,
    /// It is the type.
    Itself,
    /// Inside `List`s, `Map`s' values and nullables, in any composition.
    Inside,
    /// Any other way, as a generic class of the type.
    Otherwise,
}

/// Refuses at `span` a type one of whose `fields` holds the type itself, but inside `List`s, `Map`s' values and
/// nullables alone.
fn refuse_self_holding(body: &mut Body<'_, '_>, span: Span, fields: &[Held]) {
    if fields.iter().any(|held| matches!(held, Held::Itself | Held::Otherwise)) {
        body.unmodeled(span, "a type that holds itself".to_owned(), issues::SELF_HOLDING);
    }
}

struct Translator<'translator, 'program> {
    checked: &'translator CheckedProgram<'program>,
    reach: &'translator Reach,
    codebase: &'translator CodebaseMetadata,
    translation: Translation,
}

impl Translator<'_, '_> {
    fn statement(&mut self, statement: &Statement) {
        match statement {
            Statement::Namespace(namespace) => {
                let statements = match &namespace.body {
                    NamespaceBody::Implicit(body) => &body.statements,
                    NamespaceBody::BraceDelimited(block) => &block.statements,
                };
                for statement in statements {
                    self.statement(statement);
                }
            }
            Statement::Class(class) => self.class(&class.name, class.inheritance.as_ref(), &class.members, false),
            Statement::Struct(r#struct) => {
                self.class(&r#struct.name, r#struct.inheritance.as_ref(), &r#struct.members, true);
            }
            Statement::Enum(r#enum) => self.r#enum(r#enum),
            Statement::Interface(interface) => self.interface(interface),
            Statement::Module(module) => self.module(module),
            _ => {}
        }
    }

    /// A module's laws, named by its class-like `<Namespace>.Module`, as a class's laws are named by the class. Only a
    /// folder's base module states laws, so a module that overrides another has none to translate.
    fn module(&mut self, module: &Module) {
        if module.parent.is_some() {
            return;
        }

        let full = word(self.checked.names().get(&module.module));

        let symbol = names::full_name(full.as_bytes());
        let short = names::short_name(full.as_bytes());
        for member in &module.members {
            if let ModuleMember::Law(law) = member {
                self.law(full, &symbol, &short, law);
            }
        }
    }

    /// A class, or a struct, which is the `final` class it lowers to, spec section 10, with the `==` it gets.
    fn class(
        &mut self,
        name: &LocalIdentifier,
        inheritance: Option<&Inheritance>,
        members: &Sequence<'_, ClassLikeMember<'_>>,
        r#struct: bool,
    ) {
        let full = word(self.checked.names().get(name));
        self.tests(full, members);
        if !self.states_laws(members) && !self.reach.reaches(full, b"") {
            return;
        }

        let symbol = names::full_name(full.as_bytes());
        let short = names::short_name(full.as_bytes());
        let mut body = Body::new(self.checked, self.reach, full, short.clone());
        // Spec section 28: the structure holds the fields of the PHP# class the class extends, which holds those of its
        // own PHP# parent. A plain PHP parent's state is no field: a law carries the value and reads none of it.
        let parent = inheritance
            .iter()
            .flat_map(|inheritance| inheritance.names())
            .map(|parent| word(self.checked.names().get(&parent)))
            .find(|parent| self.checked.types().class_declaration(*parent).kind == DeclarationKind::Class)
            .filter(|parent| self.reach.class(*parent).is_some_and(|reached| reached.sharp));

        let constructor = members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if php_method_name(method) == b"__construct" => Some(method),
            _ => None,
        });
        let mut fields: Vec<Field> = Vec::new();
        for member in members {
            match member {
                ClassLikeMember::Method(method) if php_method_name(method) == b"__construct" => {
                    for parameter in
                        method.parameter_list.parameters.iter().filter(|parameter| parameter.is_promoted_property())
                    {
                        fields.push(Field {
                            name: parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name),
                            hint: parameter.hint.as_ref(),
                            value: FieldValue::Parameter,
                        });
                    }
                }
                ClassLikeMember::Property(property) => {
                    let name = property.first_variable().name;
                    let name = name.strip_prefix(b"$").unwrap_or(name);
                    if self.reach.is_stored_field(full, name) {
                        fields.push(Field {
                            name,
                            hint: property.hint(),
                            value: property.initial_value().map_or(FieldValue::Absent, FieldValue::Initial),
                        });
                    }
                }
                _ => {}
            }
        }

        let parent_field = parent.map(|parent| (body.parent_field(parent), body.own_type(name.span, parent)));
        let mut types = Vec::new();
        let mut selectors = Vec::new();
        let mut held = Vec::new();
        let mut reads = Vec::new();
        for field in &fields {
            held.push(field.hint.map_or(Held::Absent, |hint| self.held(hint, full)));
            let r#type = body.declared_type(field.hint, name.span);
            if names::RESERVED.contains(&String::from_utf8_lossy(field.name).as_ref()) {
                body.unmodeled(
                    name.span,
                    format!("the property {short}.{}", String::from_utf8_lossy(field.name)),
                    issues::RESERVED_NAME,
                );
            }
            let read = names::member(&symbol, field.name);
            selectors.push(kept_field(&mut body, field.hint, (&read, &symbol, &r#type), &mut reads));
            types.push(r#type);
        }
        refuse_self_holding(&mut body, name.span, &held);
        if let Some((name, r#type)) = &parent_field {
            selectors.insert(0, format!("({} {type})", names::member(&symbol, name.as_bytes())));
        }
        let mut lines = vec![format!("(declare-datatype {symbol} ((«mk».{symbol} {})))", selectors.join(" "))];
        lines.extend(reads);
        let coercions = self.coercions(&mut body, &symbol, self.own_parents(full, inheritance));
        self.declare_type(body, symbol.clone(), name.span, lines, coercions);

        // Spec section 20.1: an implementer of a sealed interface is a value of the interface, which reads each of its
        // properties through the interface's accessor, and each property a PHP# parent declares through the accessor of
        // the parent's value. Each other value of the interface gives the property's default, which no read sees, since
        // the checker allows the read only where the value is the implementer.
        let own =
            fields.iter().zip(&types).map(|(field, r#type)| (String::from_utf8_lossy(field.name), r#type.clone()));
        for (field, r#type) in parent_field.map(|(field, r#type)| (field.into(), r#type)).into_iter().chain(own) {
            let mut body = Body::new(self.checked, self.reach, full, format!("{short}.{field}"));
            let Some((interface, constructor)) = body.sealed(name.span, full) else {
                break;
            };
            let key = names::member(&constructor, field.as_bytes());
            body.reads(full);
            let read = format!("({} ({constructor}.value value))", names::member(&symbol, field.as_bytes()));
            let line = format!("(define-fun {key} ((value {interface})) {type} {read})");
            self.declare(body, key, name.span, line, Role::Definition);
        }

        self.constructor(full, &symbol, &short, (name.span, parent), constructor, &fields, &types);
        self.valid(full, &symbol, &short, name.span, constructor, &fields);
        self.members(full, &symbol, &short, members.as_slice());
        if r#struct {
            self.value_equality(full, &symbol, &short, name.span, members, |body| {
                fields_equality(body, full, name.span, &fields, &held)
            });
        }
    }

    /// The `==` a struct, or an enum whose cases run as classes, gets when it declares none, spec section 19, as its
    /// `op_Equality` of `a` and `b`, the terms `equal` gives joined by `&&`. A struct compares each field with that
    /// field's own `==`, as [`fields_equality`] gives it, and an enum compares the case and its fields, as the solver's `=`
    /// on its type does. One that declares `operator ==` runs its own, as [`Translator::operator`] gives it.
    fn value_equality(
        &mut self,
        full: Word,
        symbol: &str,
        short: &str,
        span: Span,
        members: &Sequence<'_, ClassLikeMember<'_>>,
        equal: impl FnOnce(&mut Body<'_, '_>) -> Vec<String>,
    ) {
        let Some(name) = php_operator_name(&BinaryOperator::Equal(span), 2) else {
            unreachable!("`==` runs as a static method of its class");
        };
        let declared = members.iter().any(|member| {
            matches!(member, ClassLikeMember::Operator(operator) if matches!(operator.symbol, BinaryOperator::Equal(_)))
        });
        if declared || !self.reach.reaches(full, name) {
            return;
        }

        let mut body = Body::new(self.checked, self.reach, full, format!("{short}.operator =="));
        let r#type = body.class_type(span, full);
        let equal = equal(&mut body);
        let (mut lines, uses, unmodeled) = body.finish();
        lines.push(smt::ret(&smt::all(&equal)));

        self.define(
            names::member(symbol, name),
            span,
            &[format!("(a {type})"), format!("(b {type})")],
            "Bool",
            (lines, uses, unmodeled),
            None,
        );
    }

    /// `Class.__construct`, a `@[simp]` definition that builds the structure: the PHP# `parent`'s value from the
    /// constructor `: super(…)` calls, each promoted parameter, and each other property's initial value. A body that
    /// only checks the arguments and throws runs first, so its checks are a precondition of the value, spec section 28,
    /// and any other body is not modeled.
    #[allow(clippy::too_many_arguments)]
    fn constructor(
        &mut self,
        full: Word,
        symbol: &str,
        short: &str,
        (span, parent): (Span, Option<Word>),
        constructor: Option<&Method>,
        fields: &[Field],
        types: &[String],
    ) {
        let key = names::member(symbol, b"__construct");
        let mut body = Body::new(self.checked, self.reach, full, format!("new {short}"));
        let mut parameters = Vec::new();
        if let Some(constructor) = constructor {
            self.defaults(full, &key, &format!("new {short}"), &constructor.parameter_list);
            for parameter in constructor.parameter_list.parameters.iter() {
                let r#type = body.declared_type(parameter.hint.as_ref(), parameter.span());
                let name = parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name);
                parameters.push(format!("({} {type})", names::identifier(name)));
            }
            if let MethodBody::Concrete(block) = &constructor.body {
                body.when(constructor.condition);
                if block.statements.iter().all(checks_and_throws) {
                    body.statements(&block.statements);
                } else {
                    body.unmodeled(
                        block.span(),
                        format!("the body of the constructor of {short}"),
                        issues::CONSTRUCTOR_BODY,
                    );
                }
            }
        }

        let mut values = Vec::new();
        if let Some(parent) = parent {
            let initializer = constructor.and_then(|constructor| constructor.initializer.as_ref());
            let built = body.construct(
                initializer.map_or(span, HasSpan::span),
                parent,
                initializer.map(|initializer| &initializer.argument_list),
            );
            values.push(built);
        }
        for (field, r#type) in fields.iter().zip(types) {
            let value = match field.value {
                FieldValue::Parameter => names::identifier(field.name),
                FieldValue::Initial(value) => body.value_for(value, r#type),
                FieldValue::Absent if r#type.starts_with("(Option") => format!("(as none {type})"),
                FieldValue::Absent => "default".to_owned(),
            };
            values.push(value);
        }

        body.reads(full);
        let (mut lines, uses, unmodeled) = body.finish();
        lines.push(smt::ret(&smt::apply(&std::iter::once(format!("«mk».{symbol}")).chain(values).collect::<Vec<_>>())));
        let text =
            format!("(define-fun {key} ({}) (Res {symbol}) {})", parameters.join(" "), smt::fold(&lines, symbol));
        self.translation.declarations.push(Declaration {
            key,
            span,
            text,
            uses,
            unmodeled,
            role: Role::Constructor,
            measure: None,
            reassigned_rest: None,
        });
    }

    /// `Class.«$valid»`, what every value of the class keeps, spec section 28, when the reach finds it keeps anything:
    /// its constructor's checks, as the constructor returning on the value's own fields, when the body only checks, and
    /// what each value its fields hold keeps. It is a `simp` rewrite, as the constructor is, so a law's automatic steps
    /// read the precondition of a value a field holds as they read the value's own.
    fn valid(
        &mut self,
        full: Word,
        symbol: &str,
        short: &str,
        span: Span,
        constructor: Option<&Method>,
        fields: &[Field],
    ) {
        if !self.reach.is_valid(full) {
            return;
        }
        let key = names::member(symbol, b"$valid");
        let mut body = Body::new(self.checked, self.reach, full, format!("{short}.valid"));
        let mut parts = Vec::new();
        let mut uses = Vec::new();
        if let Some(constructor) = constructor
            && let MethodBody::Concrete(block) = &constructor.body
            && (constructor.condition.is_some() || !block.statements.is_empty())
            && block.statements.iter().all(checks_and_throws)
        {
            let construct = names::member(symbol, b"__construct");
            let arguments = constructor.parameter_list.parameters.iter().map(|parameter| {
                let name = parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name);

                format!("({} value)", names::member(symbol, name))
            });
            let built = smt::apply(&std::iter::once(construct.clone()).chain(arguments).collect::<Vec<_>>());
            parts.push(format!("((_ is ok) {built})"));
            uses.push(Use {
                key: construct,
                file: Some(self.translation.file),
                place: format!("new {short}"),
                smaller: None,
                names_only: false,
            });
        }
        for field in fields {
            parts.extend(body.kept_by_value(field.hint, &format!("({} value)", names::member(symbol, field.name))));
        }
        let (_, body_uses, unmodeled) = body.finish();
        uses.extend(body_uses);
        let recursive = uses.iter().any(|used| used.key == key);
        let text = smt::define(&key, &format!("(value {symbol})"), "Bool", &smt::all(&parts), recursive);
        self.translation.declarations.push(Declaration {
            key,
            span,
            text,
            uses,
            unmodeled,
            role: Role::Definition,
            measure: None,
            reassigned_rest: None,
        });
    }

    fn r#enum(&mut self, r#enum: &Enum) {
        let full = word(self.checked.names().get(&r#enum.name));
        if !self.states_laws(&r#enum.members) && !self.reach.reaches(full, b"") {
            return;
        }

        let symbol = names::full_name(full.as_bytes());
        let short = names::short_name(full.as_bytes());
        let mut body = Body::new(self.checked, self.reach, full, short.clone());
        let mut values = Vec::new();
        let mut cases = Vec::new();
        let mut fields = Vec::new();
        let mut held = Vec::new();
        let mut selected = Vec::new();
        let mut reads = Vec::new();
        for member in &r#enum.members {
            let ClassLikeMember::EnumCase(case) = member else {
                continue;
            };
            let name = case.item.name();
            cases.push(names::member(&symbol, name.value));
            if names::RESERVED.contains(&String::from_utf8_lossy(name.value).as_ref()) {
                body.unmodeled(
                    name.span,
                    format!("the case {short}.{}", String::from_utf8_lossy(name.value)),
                    issues::RESERVED_NAME,
                );
            }
            match &case.item {
                // Spec section 20: a case that carries data is a constructor of its fields.
                EnumCaseItem::Data(item) => {
                    for field in item.parameter_list.parameters.iter() {
                        let r#type = field.hint.as_ref().map_or_else(|| "Unit".to_owned(), |hint| body.r#type(hint));
                        held.push(field.hint.as_ref().map_or(Held::Absent, |hint| self.held(hint, full)));
                        let case = names::member(&symbol, name.value);
                        let read = names::member(&case, field.variable.name);
                        selected.push((
                            case,
                            kept_field(&mut body, field.hint.as_ref(), (&read, &symbol, &r#type), &mut reads),
                        ));
                        fields.push((name.value, field.variable.name));
                    }
                }
                EnumCaseItem::Backed(item) => values.push((name.value, body.value_of(item.value))),
                EnumCaseItem::Unit(_) => {}
            }
        }
        refuse_self_holding(&mut body, r#enum.name.span, &held);
        let constructors: Vec<String> = cases
            .iter()
            .map(|case| {
                let selectors: String = selected
                    .iter()
                    .filter(|(name, _)| name == case)
                    .flat_map(|(_, selector)| [" ", selector])
                    .collect();
                format!("({case}{selectors})")
            })
            .collect();
        let mut lines = vec![format!("(declare-datatype {symbol} ({}))", constructors.join(" "))];
        lines.extend(cases.iter().map(|case| format!("(define-sort {case} () {symbol})")));
        lines.extend(reads);
        let coercions = self.coercions(&mut body, &symbol, self.own_parents(full, r#enum.inheritance.as_ref()));
        self.declare_type(body, symbol.clone(), r#enum.name.span, lines, coercions);
        self.class_values(full, &symbol, &short, r#enum.name.span);

        // Spec section 20: a field of a case that carries data is a field of the case's constructor, which the enum's own
        // declaration makes, and a name of its own to what reads it.
        for (case, field) in fields {
            let key = names::member(&names::member(&symbol, case), field);
            let mut body =
                Body::new(self.checked, self.reach, full, format!("{short}.{}", String::from_utf8_lossy(case)));
            body.class_type(r#enum.name.span, full);
            self.declare(body, key, r#enum.name.span, String::new(), Role::Definition);
        }

        // Spec section 28: a value of an enum whose cases carry data keeps what each value its case's fields hold keeps.
        if self.reach.is_valid(full) {
            let key = names::member(&symbol, b"$valid");
            let mut body = Body::new(self.checked, self.reach, full, format!("{short}.valid"));
            let domain = body.class_type(r#enum.name.span, full);
            let mut parts = Vec::new();
            for member in &r#enum.members {
                let ClassLikeMember::EnumCase(case) = member else {
                    continue;
                };
                let EnumCaseItem::Data(item) = &case.item else {
                    continue;
                };
                // Each case has its own, so a law over one case reads no other case's checks.
                let name = names::member(&symbol, case.item.name().value);
                let held = names::member(&name, b"$valid");
                let mut of_case = Body::new(self.checked, self.reach, full, format!("{short}.valid"));
                let kept: Vec<String> = item
                    .parameter_list
                    .parameters
                    .iter()
                    .filter_map(|field| {
                        let field_name = field.variable.name.strip_prefix(b"$").unwrap_or(field.variable.name);

                        of_case.kept_by_value(
                            field.hint.as_ref(),
                            &format!("({} value)", names::member(&name, field_name)),
                        )
                    })
                    .collect();
                let of = of_case.class_type(r#enum.name.span, full);
                let text = smt::define(&held, &format!("(value {of})"), "Bool", &smt::all(&kept), false);
                self.declare(of_case, held.clone(), r#enum.name.span, text, Role::Definition);
                body.uses.push(Use {
                    key: held.clone(),
                    file: Some(self.translation.file),
                    place: format!("{short}.valid"),
                    smaller: None,
                    names_only: false,
                });
                if !kept.is_empty() {
                    parts.push(format!("(=> {} ({held} value))", smt::is("value", &format!("({name})"))));
                }
            }
            let recursive = body.uses.iter().any(|used| used.key == key);
            let text = smt::define(&key, &format!("(value {domain})"), "Bool", &smt::all(&parts), recursive);
            self.declare(body, key, r#enum.name.span, text, Role::Definition);
        }

        if let Some(backing) = &r#enum.backing_type_hint {
            let mut body = Body::new(self.checked, self.reach, full, format!("{short}.value"));
            let r#type = body.r#type(&backing.hint);
            let domain = body.class_type(r#enum.name.span, full);
            let mut arms = Vec::new();
            for (case, value) in &values {
                arms.push((format!("({})", names::member(&symbol, case)), value.clone()));
            }
            let key = names::member(&symbol, b"value");
            let text = smt::define(&key, &format!("(value {domain})"), &r#type, &smt::chosen("value", &arms), false);
            self.declare(body, key, r#enum.name.span, text, Role::Definition);

            // `from` and `tryFrom` give the case whose value matches. For any other value `from` throws `ValueError`, as
            // the engine does, and `tryFrom` gives null.
            for (method, nullable) in [(b"from".as_slice(), false), (b"tryFrom".as_slice(), true)] {
                if !self.reach.reaches(full, method) {
                    continue;
                }
                let place = format!("{short}.{}", String::from_utf8_lossy(method));
                let mut body = Body::new(self.checked, self.reach, full, place);
                let class = body.class_type(r#enum.name.span, full);
                let returns = if nullable { format!("(Option {class})") } else { class };
                let parameter = format!("(value {})", body.r#type(&backing.hint));
                let cases: Vec<String> = values
                    .iter()
                    .map(|(case, _)| body.held(r#enum.name.span, full, names::member(&symbol, case)))
                    .collect();
                let (mut lines, uses, unmodeled) = body.finish();
                for (case, (_, value)) in cases.into_iter().zip(&values) {
                    let found = if nullable { format!("(some {case})") } else { case };
                    lines.push(smt::branch(&format!("(= value {value})")));
                    lines.push(smt::ret(&found));
                    lines.push(smt::END.to_owned());
                }
                lines.push(if nullable { smt::ret(&format!("(as none {returns})")) } else { smt::THROW.to_owned() });
                self.define(
                    names::member(&symbol, method),
                    r#enum.name.span,
                    &[parameter],
                    &returns,
                    (lines, uses, unmodeled),
                    None,
                );
            }
        }
        // An enum whose cases carry no data has `cases()`, the list of its cases in the order it declares them.
        if self.reach.reaches(full, b"cases") {
            let mut body = Body::new(self.checked, self.reach, full, format!("{short}.cases"));
            let returns = format!("(Seq {})", body.class_type(r#enum.name.span, full));
            let cases: Vec<String> = cases.into_iter().map(|case| body.held(r#enum.name.span, full, case)).collect();
            let (mut lines, uses, unmodeled) = body.finish();
            lines.push(smt::ret(&smt::list(&cases, &returns)));
            self.define(
                names::member(&symbol, b"cases"),
                r#enum.name.span,
                &[],
                &returns,
                (lines, uses, unmodeled),
                None,
            );
        }

        self.members(full, &symbol, &short, r#enum.members.as_slice());
        if r#enum.runs_as_classes() {
            self.value_equality(full, &symbol, &short, r#enum.name.span, &r#enum.members, |_| {
                vec!["(= a b)".to_owned()]
            });
        }
        // Spec section 20.2: the class of a machine's case holds the members of its block, each a definition on the
        // machine's type, as `Shop.OrderStatus.Draft.pay`.
        for member in &r#enum.members {
            if let ClassLikeMember::EnumCase(case) = member {
                let class = word(case_class(full.as_bytes(), case.item.name().value));
                let place = format!("{short}.{}", String::from_utf8_lossy(case.item.name().value));
                self.members(class, &names::full_name(class.as_bytes()), &place, case.members());
            }
        }
        if let Some(machine) = self.checked.types().machine(word(full)) {
            self.invariants(r#enum, machine, full, &symbol, &short);
        }
    }

    /// How the declared type `hint` of a field of the class-like `full` holds it: inside the `List`s, `Map`s' values
    /// and nullables around it, as [`Body::valid`] steps into the same containers, or any other way. A field of an
    /// enum's case class holds the enum.
    fn held(&self, hint: &Hint, full: Word) -> Held {
        let is_own = |class: &[u8]| {
            class.eq_ignore_ascii_case(full.as_bytes())
                || class.iter().rposition(|byte| *byte == b'\\').is_some_and(|separator| {
                    let (r#enum, case) = (&class[..separator], &class[separator + 1..]);
                    r#enum.eq_ignore_ascii_case(full.as_bytes())
                        && self.checked.types().enum_case_class(word(r#enum), word(case)).is_some()
                })
        };
        // What a field of `List<T>` holds is inside where `T` is the type, or holds it inside.
        let inside = |hint: &Hint| match self.held(hint, full) {
            Held::Itself => Held::Inside,
            held => held,
        };
        match hint {
            Hint::Parenthesized(parenthesized) => self.held(parenthesized.hint, full),
            Hint::Nullable(nullable) => inside(nullable.hint),
            Hint::Self_(_) => Held::Itself,
            Hint::Identifier(identifier) if !self.checked.names().is_type_parameter(identifier) => {
                if is_own(self.checked.names().get(identifier)) { Held::Itself } else { Held::Absent }
            }
            Hint::Union(union) => {
                let absent = [union.left, union.right].iter().all(|part| self.held(part, full) == Held::Absent);
                if absent { Held::Absent } else { Held::Otherwise }
            }
            Hint::Generic(generic) => {
                let name = self.checked.names().resolve(&generic.name).unwrap_or(generic.name.value);
                match (names::short_name(name).as_str(), generic.type_arguments.arguments.as_slice()) {
                    ("List", [element]) => inside(element),
                    ("Map", [key, value]) if self.held(key, full) == Held::Absent => inside(value),
                    (_, arguments) => {
                        let absent = arguments.iter().all(|argument| self.held(argument, full) == Held::Absent);
                        if absent { Held::Absent } else { Held::Otherwise }
                    }
                }
            }
            _ => Held::Absent,
        }
    }

    /// An interface as a sort nothing is known of, so a proof holds for every class
    /// that implements it. A call of its methods is not translated, since the implementation that runs is chosen at run time.
    /// A sealed interface is the closed set of its implementers, spec section 20.1: a type with a constructor
    /// for each, which holds the implementer's own value, and every value of an implementer is the interface's. One that
    /// no class implements has no implementer to tell apart, and is as opaque as any other.
    fn interface(&mut self, interface: &Interface) {
        let full = word(self.checked.names().get(&interface.name));
        if !self.reach.reaches(full, b"") {
            return;
        }

        let symbol = names::full_name(full.as_bytes());
        let short = names::short_name(full.as_bytes());
        let mut body = Body::new(self.checked, self.reach, full, short.clone());
        let implementers = self.reach.implementers(full).unwrap_or_default();
        let lines = if implementers.is_empty() {
            vec![format!("(declare-sort {symbol} 0)")]
        } else {
            let constructors: Vec<String> = implementers
                .iter()
                .map(|implementer| {
                    let held = body.own_type(interface.name.span, *implementer);
                    let constructor = names::member(&symbol, names::short_name(implementer.as_bytes()).as_bytes());

                    format!("({constructor} ({constructor}.value {held}))")
                })
                .collect();
            vec![format!("(declare-datatype {symbol} ({}))", constructors.join(" "))]
        };
        // Spec section 20.1: an implementer's value is the sealed interface's, so the interface's declaration holds
        // the coercion to each interface an implementer's header names.
        let mut parents = self.header(interface.inheritance.as_ref());
        for implementer in implementers {
            parents.extend(self.reach.interfaces(*implementer).iter().map(|parent| (*parent, interface.name.span)));
        }
        let coercions = self.coercions(&mut body, &symbol, parents);
        self.declare_type(body, symbol.clone(), interface.name.span, lines, coercions);
        self.class_values(full, &symbol, &short, interface.name.span);
        self.members(full, &symbol, &short, interface.members.as_slice());
    }

    /// `Class.«$Class»`, the class of each value of the class-like `full` as a law reads a `Class<T>`, spec section 25,
    /// with one constructor for each class a value runs as, and `Class.«$classOf»`, the class a value runs as, which
    /// `Class.of` gives, when `full` is a family of classes, as [`Body::classes`] gives them.
    fn class_values(&mut self, full: Word, symbol: &str, short: &str, span: Span) {
        let body = Body::new(self.checked, self.reach, full, format!("{short}.class"));
        let Some(classes) = body.classes(full) else {
            return;
        };
        let r#type = names::member(symbol, b"$Class");
        let constructors: Vec<String> =
            classes.iter().map(|(constructor, _)| format!("({type}.{constructor})")).collect();
        let lines = vec![format!("(declare-datatype {type} ({}))", constructors.join(" "))];
        self.declare_type(body, r#type, span, lines, Vec::new());

        let mut body = Body::new(self.checked, self.reach, full, format!("{short}.class"));
        let domain = body.class_type(span, full);
        let r#type = body.class_value_type(full);
        let key = names::member(symbol, b"$classOf");
        let arms: Vec<(String, String)> =
            classes.iter().map(|(constructor, pattern)| (pattern.clone(), format!("{type}.{constructor}"))).collect();
        let text = smt::define(&key, &format!("(value {domain})"), &r#type, &smt::chosen("value", &arms), false);
        self.declare(body, key, span, text, Role::Definition);
    }

    /// A `Coe` from the class-like `symbol` to each interface of `parents` that a law reaches, once each, so a value of it
    /// passes where the interface is expected. Each parent is a full name and where it is named. The interface's value
    /// is `upcast`'s, of which nothing is known, as of every interface value. They follow the class-like's own
    /// declaration, so every declaration that uses it can use them. A sealed interface needs none, since an
    /// implementer's value is the interface's.
    fn coercions(
        &self,
        body: &mut Body<'_, '_>,
        symbol: &str,
        parents: impl IntoIterator<Item = (Word, Span)>,
    ) -> Vec<String> {
        let mut coerced: Vec<Word> = Vec::new();
        let mut coercions = Vec::new();
        for (parent, span) in parents {
            let translated = self.reach.class(parent).is_some_and(|reached| reached.sharp);
            if self.checked.types().class_declaration(parent).kind != DeclarationKind::Interface
                || !translated
                || !self.reach.reaches(parent, b"")
                || self.reach.implementers(parent).is_some()
                || coerced.iter().any(|known| self.reach.same_class(*known, parent))
            {
                continue;
            }

            let interface = body.class_type(span, parent);
            let view = format!("{symbol}.«as {}»", interface.replace(['«', '»'], ""));
            coercions.push(format!("(declare-fun {view} ({symbol}) {interface})"));
            coerced.push(parent);
        }

        coercions
    }

    /// The interfaces whose coercions the declaration of the class or enum `full` holds: those its header names, or
    /// none for an implementer of a sealed interface, whose value is the interface's, spec section 20.1, so the
    /// interface's declaration holds them.
    fn own_parents(&self, full: Word, inheritance: Option<&Inheritance>) -> Vec<(Word, Span)> {
        if self.reach.sealed_interfaces(full).is_empty() { self.header(inheritance) } else { Vec::new() }
    }

    /// Each class-like the header `inheritance` names, by its full name and where the header names it.
    fn header(&self, inheritance: Option<&Inheritance>) -> Vec<(Word, Span)> {
        inheritance
            .iter()
            .flat_map(|inheritance| inheritance.names())
            .map(|name| (word(self.checked.names().get(&name)), name.span()))
            .collect()
    }

    /// The reached methods, computed properties, extension members and constants, the reader of each property whose
    /// value each implementation gives, and every law, of a class-like. A machine's invariant is proved as
    /// [`Translator::invariants`] says, so it is no law here.
    fn members(&mut self, full: Word, symbol: &str, short: &str, members: &[ClassLikeMember<'_>]) {
        for member in members {
            match member {
                ClassLikeMember::Property(property) => {
                    self.reader(full, symbol, short, property);
                    self.computed_property(full, symbol, short, None, property);
                }
                ClassLikeMember::Method(method)
                    if php_method_name(method) != b"__construct" && self.reach.reaches(full, method.name.value) =>
                {
                    self.method(full, symbol, short, method, None, None);
                    self.taken(full, symbol, short, method);
                    for interface in self.reach.law_interfaces(full) {
                        if self.reach.method(interface, method.name.value).is_some() {
                            self.method(full, symbol, short, method, None, Some(interface));
                        }
                    }
                }
                ClassLikeMember::Operator(operator) => {
                    if let Some(name) = php_operator_name(&operator.symbol, operator.parameter_list.parameters.len()) {
                        if self.reach.reaches(full, name) {
                            self.operator(full, operator, (full.as_bytes(), name), None);
                        }
                        for inheritor in self.reach.inheritors(full, name).to_vec() {
                            self.operator(full, operator, (inheritor.as_bytes(), name), Some([inheritor, inheritor]));
                        }
                        for (left, right) in self.reach.family_pairs().into_iter().filter(|_| name == b"op_Equality") {
                            let types = (class_value(self.checked, left), class_value(self.checked, right));
                            if let Some(owner) = self.checked.types().taking_equality(&types.0, &types.1)
                                && self.reach.same_class(owner, full)
                            {
                                let method = pair_method(name, left.as_bytes(), right.as_bytes());
                                self.operator(full, operator, (full.as_bytes(), &method), Some([left, right]));
                            }
                        }
                    }
                }
                ClassLikeMember::Extension(extension) => self.extension(full, symbol, short, extension),
                ClassLikeMember::Constant(constant) => {
                    for item in constant.items.iter().filter(|item| self.reach.reaches(full, item.name.value)) {
                        let key = names::member(symbol, item.name.value);
                        let mut body = Body::new(
                            self.checked,
                            self.reach,
                            full,
                            format!("{short}.{}", String::from_utf8_lossy(item.name.value)),
                        );
                        let r#type = constant.hint.as_ref().map(|hint| body.r#type(hint));
                        let r#type = r#type.unwrap_or_else(|| body.own_sort(item.value));
                        let value = body.pure_value(item.value, &r#type);
                        let text = format!("(define-fun {key} () {type} {value})");
                        self.declare(body, key, item.name.span, text, Role::Definition);
                    }
                }
                ClassLikeMember::Law(law) if self.invariant_case(full.as_bytes(), law).is_none() => {
                    self.law(full, symbol, short, law);
                }
                _ => {}
            }
        }
    }

    /// The `when` of a method another can replace or implement, spec section 7, as `Class.«method$when»`: whether it
    /// holds, which each method that takes it asks first, as [`Body::taken_when`] says.
    fn taken(&mut self, full: Word, symbol: &str, short: &str, method: &Method) {
        let Some(condition) = method.condition else {
            return;
        };
        let replaceable = self.checked.types().class_declaration(word(full)).kind == DeclarationKind::Interface
            || method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Abstract(_) | Modifier::Virtual(_)));
        if !replaceable {
            return;
        }

        let name = String::from_utf8_lossy(method.name.value);
        let key = names::member(symbol, format!("{name}$when").as_bytes());
        let mut body = Body::new(self.checked, self.reach, full, format!("{short}.{name}"));
        let mut parameters = Vec::new();
        if !method.is_static() {
            parameters.push(format!("(this {})", body.class_type(method.name.span, full)));
        }
        body.takes(method.parameter_list.parameters.iter());
        for parameter in &method.parameter_list.parameters {
            parameters.push(binder(&mut body, parameter));
        }
        let translated = body.expression_body(condition.expression);
        self.define(key, condition.expression.span(), &parameters, "Bool", translated, None);
    }

    /// The reader of `property` when each implementation gives its value, as an interface's, an abstract one and an
    /// overridable computed one do: `opaque Class.property : Class → T`, which each implementation answers, so a law
    /// knows of the value only what holds for every implementation.
    fn reader(&mut self, full: Word, symbol: &str, short: &str, property: &Property) {
        let variable = property.first_variable();
        let name = variable.name.strip_prefix(b"$").unwrap_or(variable.name);
        if !self.reach.is_abstract_property(full, name) {
            return;
        }

        let key = names::member(symbol, name);
        let place = format!("{short}.{}", String::from_utf8_lossy(name));
        let mut body = Body::new(self.checked, self.reach, full, place.clone());
        if names::RESERVED.contains(&String::from_utf8_lossy(name).as_ref()) {
            body.unmodeled(variable.span, format!("the property {place}"), issues::RESERVED_NAME);
        }
        let receiver = body.class_type(variable.span, full);
        let r#type = body.declared_type(property.hint(), variable.span);
        // A property gives a value and never throws.
        let text = match body.range(property.hint(), "given").zip(property.hint()) {
            Some((range, hint)) => {
                let raw = names::member(&key, b"$given");
                let empty = body.empty(hint, &r#type);
                let read = smt::kept_read(&key, ("this", &receiver), &r#type, &range, &empty);

                format!("(declare-fun {raw} ({receiver}) {type})\n{read}")
            }
            None => format!("(declare-fun {key} ({receiver}) {type})"),
        };
        self.declare(body, key, variable.span, text, Role::Definition);
    }

    /// A method, or an extension's method, spec section 26, which runs as a static method that takes `receiver` first.
    /// With `reading`, the method as the proof that its class keeps that interface's laws reads it, spec sections 22 and
    /// 28: each value of the interface is one of the class, under the name [`Body::read_method`] gives it. An
    /// interface's method is a value nothing is known of but what the interface's laws say.
    fn method(
        &mut self,
        full: Word,
        symbol: &str,
        short: &str,
        method: &Method,
        receiver: Option<&FunctionLikeParameter>,
        reading: Option<Word>,
    ) {
        let place = format!("{short}.{}", String::from_utf8_lossy(method.name.value));
        let mut body = Body::new(self.checked, self.reach, full, place.clone());
        let key = match reading {
            Some(interface) => {
                body.reads_as(interface, word(full));
                let read = body.read_method(full, &String::from_utf8_lossy(method.name.value));
                names::member(symbol, read.as_bytes())
            }
            None => {
                self.defaults(full, &names::member(symbol, method.name.value), &place, &method.parameter_list);
                names::member(symbol, method.name.value)
            }
        };
        if names::RESERVED.contains(&String::from_utf8_lossy(method.name.value).as_ref()) {
            body.unmodeled(method.name.span, format!("the method {place}"), issues::RESERVED_NAME);
        }
        if method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Extern(_))) {
            body.unmodeled(method.name.span, format!("the native method {place}"), issues::EXTERN);
        }

        let mut parameters = Vec::new();
        if receiver.is_none() && !method.is_static() {
            parameters.push(format!("(this {})", body.class_type(method.name.span, full)));
        }
        body.takes(receiver.into_iter().chain(method.parameter_list.parameters.iter()));
        for parameter in receiver.into_iter().chain(method.parameter_list.parameters.iter()) {
            parameters.push(binder(&mut body, parameter));
        }
        // An extension's receiver comes before the arguments a call passes, so only a method's own calls recurse.
        if receiver.is_none() {
            body.recurse_on(method.parameter_list.parameters.iter());
        }
        let void = method.return_type_hint.as_ref().is_none_or(|hint| matches!(hint.hint, Hint::Void(_)));
        let returns =
            method.return_type_hint.as_ref().map_or_else(|| "Unit".to_owned(), |hint| body.r#type(&hint.hint));

        body.returns.clone_from(&returns);
        if !matches!(method.body, MethodBody::Abstract(_)) {
            if method.condition.is_some() {
                body.when(method.condition);
            } else {
                body.taken_when(
                    method.name.span,
                    &takes(self.codebase, full, word(method.name.value)),
                    method.is_static(),
                    &method.parameter_list,
                );
            }
        }

        let mut reassigned_rest = None;
        let translated = match &method.body {
            MethodBody::Concrete(block) => {
                body.statements(&block.statements);
                reassigned_rest = body.reassigned_rest.take();
                body.end_block(void)
            }
            MethodBody::Expression(expression) => body.expression_body(expression.expression),
            MethodBody::Abstract(_)
                if self.checked.types().class_declaration(word(full)).kind == DeclarationKind::Interface =>
            {
                // Spec section 28: an int an implementation gives is an int, so what it gives keeps its type's checks, and
                // any other value stands for a call that throws.
                let hint = method.return_type_hint.as_ref().map(|hint| &hint.hint);
                let text = match body.range(hint, "(got given)") {
                    Some(valid) => {
                        let raw = names::member(&key, b"$given");
                        let names: Vec<&str> = parameters
                            .iter()
                            .filter_map(|binder| binder.strip_prefix('(')?.split_once(' ').map(|(name, _)| name))
                            .collect();
                        let call = if names.is_empty() { raw.clone() } else { format!("({raw} {})", names.join(" ")) };
                        format!(
                            "(declare-fun {raw} ({}) (Res {returns}))\n(define-fun {key} ({}) (Res {returns}) (let ((given {call})) (ite (=> ((_ is ok) given) {valid}) given (as thrown (Res {returns})))))",
                            sorts_of(&parameters),
                            parameters.join(" ")
                        )
                    }
                    None => format!("(declare-fun {key} ({}) (Res {returns}))", sorts_of(&parameters)),
                };
                self.declare(body, key, method.name.span, text, Role::Definition);
                return;
            }
            MethodBody::Abstract(abstract_body) => {
                body.unmodeled(abstract_body.span(), format!("the abstract method {place}"), issues::OVERRIDABLE);
                body.finish()
            }
        };
        let measure = receiver.is_none().then(|| Measure::of(&translated.1)).flatten();
        self.define(key, method.name.span, &parameters, &returns, translated, measure);
        if let Some(declared) = self.translation.declarations.last_mut() {
            declared.reassigned_rest = reassigned_rest;
        }
    }

    /// Each parameter default of the method `key`, spec section 7, as the constant [`names::default`] names, which a
    /// call that leaves its argument out passes. A default a law can't read refuses only a law that leaves it out.
    fn defaults(&mut self, full: Word, key: &str, place: &str, parameters: &FunctionLikeParameterList) {
        for (position, parameter) in parameters.parameters.iter().enumerate() {
            let Some(default) = &parameter.default_value else {
                continue;
            };
            let name =
                String::from_utf8_lossy(parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name));
            let mut body = Body::new(self.checked, self.reach, full, format!("the default of `{name}` in {place}"));
            let r#type = body.declared_type(parameter.hint.as_ref(), parameter.span());
            let value = body.pure_value(default.value, &r#type);
            let key = names::default(key, position);
            self.declare(
                body,
                key.clone(),
                parameter.span(),
                format!("(define-fun {key} () {type} {value})"),
                Role::Definition,
            );
        }
    }

    /// An operator a class declares, spec section 19, as the static method `name` it runs as, which takes its operands.
    fn operator(&mut self, full: Word, operator: &Operator, (owner, name): (&[u8], &[u8]), classes: Option<[Word; 2]>) {
        let (symbol, short) = (names::full_name(owner), names::short_name(owner));
        let place = format!("{short}.operator {}", String::from_utf8_lossy(operator.symbol.as_bytes()));
        let mut body = Body::new(self.checked, self.reach, full, place.clone());
        body.takes(operator.parameter_list.parameters.iter());
        let parameters: Vec<String> = match classes {
            Some(classes) => {
                body.reads_parameters_as(
                    operator
                        .parameter_list
                        .parameters
                        .iter()
                        .zip(classes)
                        .map(|(parameter, class)| {
                            (
                                parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name).to_vec(),
                                class,
                            )
                        })
                        .collect(),
                );
                operator
                    .parameter_list
                    .parameters
                    .iter()
                    .zip(classes)
                    .map(|(parameter, class)| {
                        format!("({} {})", parameter_name(parameter), body.class_type(parameter.span(), class))
                    })
                    .collect()
            }
            None => operator.parameter_list.parameters.iter().map(|parameter| binder(&mut body, parameter)).collect(),
        };
        let returns = body.r#type(&operator.return_type_hint.hint);
        let translated = match &operator.body {
            MethodBody::Concrete(block) => body.block_body(block, false),
            MethodBody::Expression(expression) => body.expression_body(expression.expression),
            MethodBody::Abstract(abstract_body) => {
                body.unmodeled(abstract_body.span(), format!("the abstract operator {place}"), issues::OVERRIDABLE);
                body.finish()
            }
        };
        self.define(names::member(&symbol, name), operator.operator.span, &parameters, &returns, translated, None);
    }

    /// The reached members of an extension, spec section 26, each the static method it runs as, which takes the
    /// receiver first unless the member is static.
    fn extension(&mut self, full: Word, symbol: &str, short: &str, extension: &Extension) {
        let receiver = extension.receiver_parameter();

        for member in &extension.members {
            match member {
                ClassLikeMember::Method(method) if self.reach.reaches(full, method.name.value) => {
                    let receiver = receiver.filter(|_| !method.modifiers.contains_static());
                    self.method(full, symbol, short, method, receiver, None);
                }
                ClassLikeMember::Property(property) => {
                    self.computed_property(full, symbol, short, receiver, property);
                }
                _ => {}
            }
        }
    }

    /// A computed property, spec section 6, which runs its `get` body as a method of no arguments: of `this`, or, for an
    /// extension's, spec section 26, a static method that takes only `receiver`.
    fn computed_property(
        &mut self,
        full: Word,
        symbol: &str,
        short: &str,
        receiver: Option<&FunctionLikeParameter>,
        property: &Property,
    ) {
        let variable = property.first_variable();
        let name = variable.name.strip_prefix(b"$").unwrap_or(variable.name);
        if self.reach.method(full, name).is_none() {
            return;
        }

        let place = format!("{short}.{}", String::from_utf8_lossy(name));
        let mut body = Body::new(self.checked, self.reach, full, place.clone());
        if names::RESERVED.contains(&String::from_utf8_lossy(name).as_ref()) {
            body.unmodeled(variable.span, format!("the property {place}"), issues::RESERVED_NAME);
        }
        let parameter = match receiver {
            Some(receiver) => {
                body.takes([receiver]);
                binder(&mut body, receiver)
            }
            None => format!("(this {})", body.class_type(variable.span, full)),
        };
        let returns = body.declared_type(property.hint(), variable.span);
        body.returns.clone_from(&returns);
        let translated = match property {
            Property::Computed(computed) => body.expression_body(computed.body.expression),
            Property::Hooked(hooked) => {
                match hooked.hook_list.hooks.iter().find(|hook| hook.name.value == b"get").map(|hook| &hook.body) {
                    Some(PropertyHookBody::Concrete(PropertyHookConcreteBody::Block(block))) => {
                        body.block_body(block, false)
                    }
                    Some(PropertyHookBody::Concrete(PropertyHookConcreteBody::Expression(get))) => {
                        body.expression_body(get.expression)
                    }
                    _ => return,
                }
            }
            Property::Plain(_) => return,
        };
        self.define(names::member(symbol, name), variable.span, &[parameter], &returns, translated, None);
    }

    /// Declares the [`definition`] of `key`.
    fn define(
        &mut self,
        key: String,
        span: Span,
        parameters: &[String],
        returns: &str,
        translated: (Vec<String>, Vec<Use>, Vec<Unmodeled>),
        measure: Option<Measure>,
    ) {
        self.translation.declarations.push(definition(key, span, parameters, returns, translated, measure));
    }

    /// A law of the class-like `full`: its statement, as [`Translator::law_statement`] gives it, which assumes each law of
    /// an interface a parameter's type names, as [`Translator::facts`] gives them, and its questions, which
    /// [`Prover`] writes from its body. An interface's law asks none: each PHP# implementer proves it, as
    /// [`Translator::obligation`] says.
    fn law(&mut self, full: Word, symbol: &str, short: &str, law: &LawNode) {
        let name = String::from_utf8_lossy(law.name.value).into_owned();
        let key = names::member(symbol, law.name.value);
        let place = format!("{short}.{name}");
        let written = Span::between(law.law.span(), law.name.span);
        // A law the parser added for a class-like that declares `operator ==`, spec section 19, sits past the end of
        // the file's source, so its errors stand at the class-like's name.
        ask(Question::DeclaredAt(word(full)));
        let span = match self.codebase.get_class_like(full) {
            Some(declared) if written.start.offset as usize >= self.checked.file().contents().len() => {
                declared.name_span.unwrap_or(declared.span)
            }
            _ => written,
        };
        // Spec sections 22 and 28: an interface's law states what each PHP# implementer proves, and has no proof of
        // its own.
        if self.checked.types().class_declaration(word(full)).kind == DeclarationKind::Interface {
            let statement = self.law_statement(full, &key, &place, law, None, &[]);
            self.push_statement(key, span, statement);
            for implementer in self.reach.law_implementers(full).to_vec() {
                self.obligation(full, short, law, &name, implementer);
            }
            return;
        }

        let facts = self.facts(law);
        let mut statement = self.law_statement(full, &key, &place, law, None, &facts);
        let mut proof = Prover::new(self.checked, self.reach, full, place, law, key.clone()).assuming(facts).prove(
            &statement.binders,
            &statement.parameters,
            &statement.preconditions,
        );
        statement.uses.append(&mut proof.uses);
        statement.unmodeled.append(&mut proof.unmodeled);
        self.translation.laws.push(Law { name, statement: key.clone(), span, proof, broken: None, test: None });
        self.push_statement(key, span, statement);
    }

    fn tests(&mut self, full: Word, members: &Sequence<'_, ClassLikeMember<'_>>) {
        for member in members {
            if let ClassLikeMember::Method(method) = member
                && self.codebase.get_method(full, word(method.name.value)).is_some_and(|metadata| metadata.closed_test)
            {
                self.test(full, method);
            }
        }
    }

    fn written(&self, span: Span) -> String {
        let text = self.checked.file().contents().get(span.start.offset as usize..span.end.offset as usize);

        String::from_utf8_lossy(text.unwrap_or_default()).into_owned()
    }

    fn with_argument(&self, condition: &Expression, bound: Option<(&FunctionLikeParameter, &Expression)>) -> String {
        let span = condition.span();
        let mut source = self.written(span);
        let Some((parameter, value)) = bound else {
            return source;
        };
        let argument = self.written(value.span());
        let names = self.checked.names();
        let mut reads: Vec<Span> = Node::Expression(condition).filter_map(|node| match node {
            Node::ConstantAccess(access)
                if matches!(
                    names.binding(&access.name),
                    Some(Binding::Local(local)) if local.declaration == parameter.variable.span
                ) =>
            {
                Some(access.span())
            }
            _ => None,
        });
        reads.sort_by_key(|read| std::cmp::Reverse(read.start.offset));
        for read in reads {
            let (start, end) =
                ((read.start.offset - span.start.offset) as usize, (read.end.offset - span.start.offset) as usize);
            source.replace_range(start..end, &argument);
        }

        source
    }

    /// The file and the closing brace of the class the first static call of `conditions` names, where a law of the
    /// claim goes.
    fn called_class(&self, conditions: &[&Expression]) -> Option<(FileId, u32)> {
        let names = self.checked.names();
        let called = conditions.iter().find_map(|condition| {
            Node::Expression(condition)
                .filter_map(|node| match node {
                    Node::MethodCall(call) => {
                        names.static_call_class(call).map(|class| names.get(&class.name).to_vec())
                    }
                    _ => None,
                })
                .into_iter()
                .next()
        })?;
        ask(Question::DeclaredAt(mago_word::word(&called)));
        let class = self.codebase.get_class_like(mago_word::word(&called))?;

        Some((class.span.file_id, class.span.end.offset.checked_sub(1)?))
    }

    /// Whether the check compares text that the code works out, which keeps its test a test, spec section 5.
    fn compares_text_it_works_out(&self, condition: &Expression) -> bool {
        let types = self.checked.types();
        let compared: Vec<bool> = Node::Expression(condition).filter_map(|node| match node {
            Node::Binary(binary) if binary.operator.is_comparison() => Some(
                [binary.lhs, binary.rhs]
                    .into_iter()
                    .any(|operand| types.expression_type(operand).has_string() && !written_out(operand)),
            ),
            _ => None,
        });

        compared.contains(&true)
    }

    fn test(&mut self, full: Word, method: &Method) {
        let MethodBody::Concrete(block) = &method.body else {
            return;
        };
        let conditions: Vec<&Expression> = block
            .statements
            .iter()
            .filter_map(|statement| {
                let Statement::Expression(statement) = statement else {
                    return None;
                };
                let Expression::Call(Call::Method(call)) = statement.expression.unparenthesized() else {
                    return None;
                };
                match call.argument_list.arguments.as_slice() {
                    [Argument::Positional(condition)] => Some(condition.value),
                    _ => None,
                }
            })
            .collect();
        let cases: Vec<Option<(&FunctionLikeParameter, &Expression)>> =
            match method.parameter_list.parameters.as_slice() {
                [] => vec![None],
                [parameter] => method
                    .attribute_lists
                    .iter()
                    .flat_map(|list| list.attributes.iter())
                    .filter(|attribute| self.checked.names().get(&attribute.name).eq_ignore_ascii_case(TEST))
                    .flat_map(|attribute| attribute.argument_list.iter().flat_map(|list| list.arguments.iter()))
                    .filter_map(|argument| match argument {
                        PartialArgument::Named(named) if named.name.value == b"arguments" => Some(named.value),
                        _ => None,
                    })
                    .flat_map(|value| match value.unparenthesized() {
                        Expression::Array(array) => array.elements.iter().collect(),
                        _ => Vec::new(),
                    })
                    .filter_map(|element| match element {
                        ArrayElement::Value(element) => Some(Some((parameter, element.value))),
                        _ => None,
                    })
                    .collect(),
                _ => return,
            };
        if conditions.is_empty()
            || cases.is_empty()
            || conditions.iter().any(|condition| self.compares_text_it_works_out(condition))
        {
            return;
        }

        let symbol = names::full_name(full.as_bytes());
        let short = names::short_name(full.as_bytes());
        let name = String::from_utf8_lossy(method.name.value).into_owned();
        let numbered = method.parameter_list.parameters.len() == 1;
        let (group, span) = (names::member(&symbol, method.name.value), method.name.span);
        let mut written = Vec::new();
        let mut laws = Vec::new();
        for (case, bound) in cases.iter().enumerate() {
            let law = if numbered { format!("{name}Case{}", case + 1) } else { name.clone() };
            let claim = conditions
                .iter()
                .map(|condition| {
                    let source = self.with_argument(condition, *bound);
                    if conditions.len() > 1 { format!("({source})") } else { source }
                })
                .collect::<Vec<_>>()
                .join(" && ");
            written.push(format!("law {law}() => {claim};"));
            for condition in &conditions {
                laws.push((law.clone(), *bound, *condition));
            }
        }
        let claims = laws.len();
        let target = self.called_class(&conditions);
        for (index, (law, bound, condition)) in laws.into_iter().enumerate() {
            let key = names::member(&symbol, format!("{name}$check{}", index + 1).as_bytes());
            let place = format!("{short}.{law}");
            let mut body = Body::new(self.checked, self.reach, full, place);
            if let Some((parameter, value)) = bound {
                body.takes([parameter]);
                body.declare_parameter(parameter, value);
            }
            body.computes_exactly();
            let (lines, uses, unmodeled) = body.expression_body(condition);
            // As a written law, the claim holds unless it finishes `false`.
            let definition = format!("(define-fun {key} () Bool {})", smt::holds(&smt::fold(&lines, "Bool"), true));
            let proof = Proof::closed(&key, self.checked, condition);
            let claim = TestClaim {
                test: group.clone(),
                claims,
                span,
                written: written.clone(),
                method: method.span(),
                target,
            };
            self.translation.laws.push(Law {
                name: law,
                statement: key.clone(),
                span,
                proof,
                broken: None,
                test: Some(claim),
            });
            self.translation.declarations.push(Declaration {
                key,
                span,
                text: definition,
                uses,
                unmodeled,
                role: Role::Definition,
                measure: None,
                reassigned_rest: None,
            });
        }
    }

    /// The proof that the PHP# class `implementer` keeps `law`, a law of the interface `full`, spec sections 22 and 28:
    /// `law`'s statement with each value of the interface read as one of `implementer`, as [`Body::reads_as`] says,
    /// named `<implementer>.«creditAdds$Ledger»` and reported on `implementer`'s name.
    fn obligation(&mut self, full: Word, short: &str, law: &LawNode, name: &str, implementer: Word) {
        ask(Question::DeclaredAt(implementer));
        let (Some(reached), Some(declared)) =
            (self.reach.class(implementer), self.codebase.get_class_like(implementer))
        else {
            return;
        };
        let span = declared.name_span.unwrap_or(declared.span);
        let implementer_short = names::short_name(reached.name.as_bytes());
        let key = names::member(&names::full_name(reached.name.as_bytes()), format!("{name}${short}").as_bytes());
        let place = format!("{implementer_short}.{name}");
        let reading = (word(full), reached.name);
        let mut statement = self.law_statement(full, &key, &place, law, Some(reading), &[]);
        let mut proof = Prover::new(self.checked, self.reach, full, place, law, key.clone())
            .reading(reading.0, reading.1)
            .prove(&statement.binders, &statement.parameters, &statement.preconditions);
        statement.uses.append(&mut proof.uses);
        statement.unmodeled.append(&mut proof.unmodeled);

        let read = format!("${short}»");
        let mut methods: Vec<String> = Vec::new();
        for used in statement.uses.iter().filter(|used| used.key.ends_with(&read)) {
            let method = format!("`{}`", used.place);
            if !methods.contains(&method) {
                methods.push(method);
            }
        }
        let broken = match methods.as_slice() {
            [] => format!("`{implementer_short}` breaks `{short}.{name}`."),
            [method] => format!("{method} breaks `{short}.{name}`."),
            [rest @ .., last] => format!("{} and {last} break `{short}.{name}`.", rest.join(", ")),
        };
        self.translation.laws.push(Law {
            name: name.to_owned(),
            statement: key.clone(),
            span,
            proof,
            broken: Some(broken),
            test: None,
        });
        self.push_statement(key, span, statement);
    }

    /// The laws a law over a value of an interface takes as facts, spec section 28: each law of the interface a
    /// parameter's type names, which each PHP# implementer proves.
    fn facts(&self, law: &LawNode) -> Vec<Fact> {
        let mut facts: Vec<Fact> = Vec::new();
        for parameter in &law.parameter_list.parameters {
            let Some(Hint::Identifier(identifier)) = &parameter.hint else {
                continue;
            };
            let interface = word(self.checked.names().get(identifier));
            let Some(reached) = self.reach.class(interface) else {
                continue;
            };
            for (law_name, arity) in self.reach.interface_laws(interface) {
                let statement = names::member(&names::full_name(reached.name.as_bytes()), law_name.as_bytes());
                if facts.iter().any(|fact| fact.statement == statement) {
                    continue;
                }
                let _ = arity;
                let premise = names::member(&statement, b"$all");
                facts.push(Fact {
                    statement,
                    premise,
                    file: Some(reached.file),
                    place: format!(
                        "{}.{}",
                        names::short_name(reached.name.as_bytes()),
                        String::from_utf8_lossy(law_name.as_bytes())
                    ),
                });
            }
        }

        facts
    }

    /// The statement `protected def <key> (a : A) : Prop := [fact →] [condition = pure true →] [A.«$valid» a →] holds
    /// do …` of `law`, a law of `full`: the law holds for every value of its parameters that meets its `when` condition
    /// and keeps its class-like's precondition, as each value of it does, given each of `facts`, unless its claim
    /// finishes with `false`. A parameter of one case of a machine holds a value of that case alone that keeps the
    /// case's invariants, as [`machine::HeldCase::premises`] states it. The condition and the claim compute ints
    /// exactly, as [`Body::computes_exactly`] says.
    /// With `reading`, each value of an interface is read as one of an implementer, as [`Body::reads_as`] says.
    fn law_statement(
        &self,
        full: Word,
        key: &str,
        place: &str,
        law: &LawNode,
        reading: Option<(Word, Word)>,
        facts: &[Fact],
    ) -> LawStatement {
        let body_of = || {
            let mut body = Body::for_law(self.checked, self.reach, full, place.to_owned(), law);
            if let Some((interface, implementer)) = reading {
                body.reads_as(interface, implementer);
            }
            body
        };
        let mut body = body_of();
        let binders: Vec<String> =
            law.parameter_list.parameters.iter().map(|parameter| binder(&mut body, parameter)).collect();
        let parameters: Vec<String> =
            law.parameter_list.parameters.iter().map(|parameter| parameter_name(parameter)).collect();

        let (mut uses, mut unmodeled) = (Vec::new(), Vec::new());
        let mut premises = vec!["true".to_owned()];
        for fact in facts {
            premises.push(fact.premise.clone());
            uses.push(Use {
                key: fact.statement.clone(),
                file: fact.file,
                place: fact.statement.clone(),
                smaller: None,
                names_only: false,
            });
        }
        if let Some(condition) = &law.condition {
            let mut computed = body_of();
            computed.computes_exactly();
            let (mut lines, terms, condition_uses, condition_unmodeled) = computed.terms(&[], &[condition.expression]);
            lines.push(smt::ret(&terms[0]));
            premises.push(smt::holds(&smt::fold(&lines, "Bool"), false));
            uses.extend(condition_uses);
            unmodeled.extend(condition_unmodeled);
        }
        let mut preconditions = Vec::new();
        for parameter in law.parameter_list.parameters.iter() {
            let value = parameter_name(parameter);
            match self.held_case(parameter) {
                Some(held) => {
                    preconditions.extend(held.premises(&value));
                    uses.extend(held.uses);
                }
                None => preconditions.extend(body.valid(parameter.hint.as_ref(), &value)),
            }
        }
        premises.extend(preconditions.iter().cloned());
        body.computes_exactly();
        let (lines, claim_uses, claim_unmodeled) = body.expression_body(law.claim);
        let when = names::member(key, b"$when");
        let text = format!(
            "(define-fun {when} ({}) Bool (and {}))\n(define-fun {key} ({}) Bool (=> {} {}))",
            binders.join(" "),
            premises.join(" "),
            binders.join(" "),
            smt::apply(&std::iter::once(when.clone()).chain(parameters.iter().cloned()).collect::<Vec<_>>()),
            smt::holds(&smt::fold(&lines, "Bool"), true)
        );
        uses.extend(claim_uses);
        unmodeled.extend(claim_unmodeled);

        LawStatement { text, uses, unmodeled, binders, parameters, preconditions }
    }

    /// Declares the law statement `statement` under `key`.
    fn push_statement(&mut self, key: String, span: Span, statement: LawStatement) {
        let every = names::member(&key, b"$all");
        let applied = smt::apply(&[std::slice::from_ref(&key), &statement.parameters].concat());
        let claim = if statement.binders.is_empty() {
            applied
        } else {
            format!("(forall ({}) {applied})", statement.binders.join(" "))
        };
        self.translation.declarations.push(Declaration {
            text: format!("{}\n(define-fun {every} () Bool {claim})", statement.text),
            key,
            span,
            uses: statement.uses,
            unmodeled: statement.unmodeled,
            role: Role::Definition,
            measure: None,
            reassigned_rest: None,
        });
    }

    fn states_laws(&self, members: &Sequence<'_, ClassLikeMember<'_>>) -> bool {
        members.iter().any(|member| matches!(member, ClassLikeMember::Law(_)))
    }

    fn declare(&mut self, body: Body<'_, '_>, key: String, span: Span, text: String, role: Role) {
        let (_, uses, unmodeled) = body.finish();
        self.translation.declarations.push(Declaration {
            key,
            span,
            text,
            uses,
            unmodeled,
            role,
            measure: None,
            reassigned_rest: None,
        });
    }

    /// The class-like type `key`, of its `lines` and then the
    /// `coercions` to the interfaces it implements.
    fn declare_type(
        &mut self,
        body: Body<'_, '_>,
        key: String,
        span: Span,
        lines: Vec<String>,
        coercions: Vec<String>,
    ) {
        let (_, uses, unmodeled) = body.finish();
        self.translation.declarations.push(Declaration {
            key,
            span,
            text: lines.into_iter().chain(coercions).collect::<Vec<_>>().join("\n"),
            uses,
            unmodeled,
            role: Role::Type,
            measure: None,
            reassigned_rest: None,
        });
    }
}

/// A property of a class's structure, and where its value comes from when the constructor builds it.
struct Field<'field, 'arena> {
    name: &'field [u8],
    hint: Option<&'field Hint<'arena>>,
    value: FieldValue<'field, 'arena>,
}

enum FieldValue<'field, 'arena> {
    Parameter,
    Initial(&'field mago_syntax::cst::Expression<'arena>),
    Absent,
}

/// Whether the test writes the expression's text out: a literal, literals joined, or a parameter, whose values its
/// `[Test(arguments: ...)]` writes.
fn written_out(expression: &Expression) -> bool {
    match expression.unparenthesized() {
        Expression::Literal(_) | Expression::ConstantAccess(_) => true,
        Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::Addition(_)) => {
            written_out(binary.lhs) && written_out(binary.rhs)
        }
        _ => false,
    }
}

/// Whether each of the struct `full`'s `fields` holds equal values in `a` and `b`, by that field's own `==`, spec
/// section 19, each a term of `body`, whose refusals stand at `span`. `held` tells how each field holds the struct.
fn fields_equality(body: &mut Body<'_, '_>, full: Word, span: Span, fields: &[Field], held: &[Held]) -> Vec<String> {
    let mut equal = Vec::new();
    for (field, held) in fields.iter().zip(held) {
        let Some(hint) = field.hint else {
            equal.push(body.unmodeled(span, "a declaration without a type".to_owned(), issues::MISSING_TYPE));
            continue;
        };
        let field_type = get_union_from_hint(
            hint,
            Some(word(full)),
            body.checked.names(),
            &TypeResolutionContext::new(),
            Dialect::Sharp,
        );
        equal.push(body.fields_equal(span, full, (field.name, *held == Held::Inside), &field_type));
    }

    equal
}

/// `protected def key (parameters) : M returns := do …`, a definition a law unfolds, from its translated body.
fn definition(
    key: String,
    span: Span,
    parameters: &[String],
    returns: &str,
    (lines, uses, unmodeled): (Vec<String>, Vec<Use>, Vec<Unmodeled>),
    measure: Option<Measure>,
) -> Declaration {
    let recursive = uses.iter().any(|used| used.key == key);
    let define = if recursive { "define-fun-rec" } else { "define-fun" };
    let text = format!("({define} {key} ({}) (Res {returns}) {})", parameters.join(" "), smt::fold(&lines, returns));

    Declaration { key, span, text, uses, unmodeled, role: Role::Definition, measure, reassigned_rest: None }
}

/// The sorts of the binders `(name Sort)`.
/// The field of a datatype that `read`, a read of a value of `domain`, gives, of the declared type `hint` and the sort
/// `sort`. A field that holds an int is kept under `read.«$given»`, and `read` is added to `reads`, which keeps int's
/// range where the value is read.
fn kept_field(
    body: &mut Body<'_, '_>,
    hint: Option<&Hint>,
    (read, domain, sort): (&str, &str, &str),
    reads: &mut Vec<String>,
) -> String {
    let Some((range, hint)) =
        body.range(hint, "given").zip(hint).filter(|_| !sort.contains("(Seq ") && !sort.starts_with("(Map "))
    else {
        return format!("({read} {sort})");
    };
    let empty = body.empty(hint, sort);
    reads.push(smt::kept_read(read, ("value", domain), sort, &range, &empty));

    format!("({} {sort})", names::member(read, b"$given"))
}

fn sorts_of(binders: &[String]) -> String {
    let sorts: Vec<&str> = binders
        .iter()
        .filter_map(|binder| binder.split_once(' ').and_then(|(_, sort)| sort.strip_suffix(')')))
        .collect();

    sorts.join(" ")
}

/// `parameter` as the binder `(name : Type)`, with its sort as `body` translates it.
fn binder(body: &mut Body<'_, '_>, parameter: &FunctionLikeParameter) -> String {
    let r#type = body.declared_type(parameter.hint.as_ref(), parameter.span());

    format!("({} {type})", parameter_name(parameter))
}

/// `parameter`'s name as a question writes it.
pub(crate) fn parameter_name(parameter: &FunctionLikeParameter) -> String {
    names::identifier(parameter.variable.name.strip_prefix(b"$").unwrap_or(parameter.variable.name))
}

/// Whether `statement` only checks a condition and throws, as `if (nanosecond < 0) { throw new ValueError(…); }` does,
/// so a constructor body of such statements is a precondition of the value it builds, spec section 28.
fn checks_and_throws(statement: &Statement) -> bool {
    let Statement::If(r#if) = statement else {
        return false;
    };
    let IfBody::Statement(body) = &r#if.body else {
        return false;
    };

    body.else_if_clauses.is_empty() && body.else_clause.is_none() && throws(body.statement)
}

/// Whether `statement` is a `throw`, alone or as the one statement of a block.
fn throws(statement: &Statement) -> bool {
    match statement {
        Statement::Expression(statement) => matches!(statement.expression, Expression::Throw(_)),
        Statement::Block(block) => matches!(block.statements.as_slice(), [statement] if throws(statement)),
        _ => false,
    }
}

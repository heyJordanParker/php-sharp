//! Every issue the laws' check reports. Each one refuses the `.sharp` file it sits in.

use mago_analyzer::code::IssueCode;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_text_edit::TextEdit;

use crate::program::place_of;
use crate::translate::Law;
use crate::translate::TestClaim;
use crate::translate::Unmodeled;
use crate::translate::proof::Case;
use crate::translate::proof::LawCall;

pub(crate) const FLOAT: &str = "A law cannot reason about float arithmetic, which rounds; use int.";
pub(crate) const OVERRIDABLE: &str = "A law cannot know which implementation runs.";
pub(crate) const IDENTITY: &str = "A law sees an object as its values, so it has no identity to compare.";
pub(crate) const PROPERTY_WRITE: &str = "A law sees an object as its values, so nothing changes it in place.";
pub(crate) const EXCEPTION: &str =
    "Return a value that tells the failure apart, such as `null` or an enum case, in place of the exception.";
pub(crate) const TYPE_TEST: &str = "It reads types while the code runs.";
pub(crate) const STATIC_PROPERTY: &str = "It is state outside the arguments.";
pub(crate) const LAZY: &str = "A lazy sequence has no value to reason about.";
pub(crate) const EXTERN: &str = "Its body is native code, which a law cannot read.";
pub(crate) const RESERVED_NAME: &str =
    "The checker gives every class a member of that name, so a law cannot reach a member that has it.";
pub(crate) const PLAIN_PHP: &str =
    "Write the code the law reaches in PHP#, or pass the value plain PHP computes to the law as a parameter.";
pub(crate) const LOOP: &str = "Write the method as recursion that calls itself on a smaller value.";
pub(crate) const RECURSION: &str = "Write the method as recursion that calls itself on a smaller value: a list's rest from a list pattern, or an int one step towards a bound a condition tested.";
pub(crate) const NAMED_PATTERN: &str =
    "Write the test as the condition of an if or a ?:, and read the value it names in the branch it decides.";
pub(crate) const LAMBDA: &str = "Pass a lambda only to a List's `map` or `filter`, with a body that cannot throw, and call a PHP# method in place of any other function value.";
pub(crate) const INTERFACE_METHOD: &str = "Call the method on a value of a class that implements the interface, since a law cannot know which implementation runs.";
pub(crate) const ACCESSOR: &str = "Compute the value in a method, and give the property no accessor body.";
pub(crate) const CONSTRUCTOR_BODY: &str = "Write the constructor with promoted properties and a body that only checks its arguments and throws, and compute the values in a static method that calls `new`.";
pub(crate) const TYPE: &str = "Give it a type a law reasons about: int, bool, string, a List, a Map, or a PHP# class, enum or interface, with or without `?`.";
pub(crate) const MISSING_TYPE: &str = "Write its type.";
pub(crate) const TUPLE: &str = "Hold the values in a class with one property for each, in place of a tuple.";
pub(crate) const ELSE_IF: &str = "Write `else if`.";
pub(crate) const STATEMENT: &str = "Write the method with the statements a law reaches: `let` and `const`, assignments to locals, `if`, `match`, `return`, and loops that only count or sum.";
pub(crate) const LOCAL_ASSIGNMENT: &str = "Assign the value to a local declared with `let`.";
pub(crate) const UPDATE: &str = "Update an int with `+=`, `-=`, `*=`, `/=` or `%=`, or a string with `+=`.";
pub(crate) const OPERATOR: &str = "Write it with the operators a law reaches: `+ - * / %` on ints, `+` on strings, `< <= > >=` on ints, on strings and on two values of a class that declares `<=>`, `<=>` on ints, on strings and on those values, `== !=`, `! && ||` and `??`.";
pub(crate) const CLASS_OPERATOR: &str = "Compare the values the objects hold, such as their properties.";
pub(crate) const TEMPLATE: &str = "Join the strings with `+`.";
pub(crate) const NESTED_ASSIGNMENT: &str =
    "Assign the value in a statement of its own, before the expression that reads it.";
pub(crate) const EXPRESSION: &str = "Write the value with what a law reaches: literals, locals, operators, `new`, calls of PHP# methods, `match`, `is`, `?:` and `??`.";
pub(crate) const CONSTANT: &str = "Declare the value as a constant of a PHP# class, and read it as `Class.NAME`.";
pub(crate) const MATCH_SUBJECT: &str = "Compare the value with `==` in a `when` guard.";
pub(crate) const COMPARISON_PATTERN: &str = "Compare the value with `<`, `<=`, `>` or `>=` in a `when` guard.";
pub(crate) const GUARD: &str =
    "Write the guard without calls or arithmetic, which can throw, and compute such a value in the arm.";
pub(crate) const PATTERN_VALUE: &str = "Write the pattern's value as a literal or a constant.";
pub(crate) const CONSTANT_VALUE: &str = "Write the constant's value without calls or arithmetic, which can throw.";
pub(crate) const MEMBER_NAME: &str = "Name the member in the code.";
pub(crate) const BODYLESS: &str = "A law reads a method's body, and this method has none it can read.";
pub(crate) const ARGUMENT: &str = "Pass each argument by its position.";
pub(crate) const MEMBER: &str = "Read a property the class declares, or call one of its methods.";
pub(crate) const RECEIVER: &str = "Call it on a value of a PHP# class, enum or interface.";
pub(crate) const LAW_MATCH: &str =
    "Match a parameter of the law, a value a pattern of its body names, or a property of one.";
pub(crate) const SELF_HOLDING: &str = "A law reasons about a class only when its properties hold a value of the class \
                                      itself inside a `List`, a `Map`'s values or a nullable, and nowhere else.";

/// Why a law cannot call the method `method`, which a subclass can override: its class can be extended, so its `==` is one
/// any subclass can break.
pub(crate) fn overridable_method(method: &str) -> String {
    format!("{OVERRIDABLE} Make {method}() non-virtual, or the class sealed.")
}

/// Why a law cannot test which class a value of the interface `interface`, which is not sealed, is: its implementers
/// are open.
pub(crate) fn open_interface(interface: &str) -> String {
    format!("A law tells apart only the implementers of a sealed interface. Declare `{interface}` sealed.")
}

/// Why a law cannot read a collection other than a `List` or a `Map`, or a `List` member outside `members`, the members
/// it reads, each by its name and the arguments it takes.
pub(crate) fn list_members(members: &[(&str, usize)]) -> String {
    format!("Hold the values in a List, and read it with {}, an index, a list pattern or a spread.", named(members))
}

/// Why a law cannot read a `Map` member outside `members`, the members it reads, each by its name and the arguments it
/// takes.
pub(crate) fn map_members(members: &[(&str, usize)]) -> String {
    format!("Read a Map with {}, an index or a loop over its entries.", named(members))
}

/// `members`, each by its name and the arguments it takes, as a refusal names them: `` `count()` `` for a member of no
/// arguments, and `` `filter` `` for one of some.
fn named(members: &[(&str, usize)]) -> String {
    let named: Vec<String> = members
        .iter()
        .map(|(name, arguments)| if *arguments == 0 { format!("`{name}()`") } else { format!("`{name}`") })
        .collect();

    named.join(", ")
}

/// Why a law cannot take a value of a class that is a state of the sealed interfaces `first` and `second`: in a law, a
/// state's value is a value of its one sealed interface.
pub(crate) fn two_sealed_interfaces(first: &str, second: &str) -> String {
    format!("It is a state of both `{first}` and `{second}`, and a state belongs to one sealed interface in a law.")
}

/// A construct the translation does not model, which `law` reaches: on the construct when the law's file holds it, and
/// else on the law, pointing to the construct.
pub(crate) fn unmodeled(law: &Law, construct: &Unmodeled) -> Issue {
    let issue = Issue::error(format!(
        "Law {} reaches {} in {}. {}",
        law.name, construct.what, construct.place, construct.reason
    ))
    .with_code(IssueCode::UnmodeledConstruct.as_str());

    if construct.span.file_id == law.span.file_id {
        issue.with_annotation(Annotation::primary(construct.span))
    } else {
        issue
            .with_annotation(Annotation::primary(law.span))
            .with_annotation(Annotation::secondary(construct.span).with_message(construct.what.clone()))
    }
}

/// A law that reaches a declaration whose file the analysis refused, so no translation of it exists.
pub(crate) fn refused_reach(law: &Law, place: &str) -> Issue {
    unproven(
        law,
        format!(
            "Law {} is not proven: it reaches {place}, whose file has errors. Fix them, then run sharp build again.",
            law.name
        ),
    )
}

/// A law that reaches a declaration of an accepted file the translation left out: a bug in the checker.
pub(crate) fn untranslated(law: &Law, place: &str) -> Issue {
    unproven(
        law,
        format!(
            "Law {} is not proven: the checker left out {place}, which the law reaches. This is a bug in the PHP# checker; report it to its maintainers.",
            law.name
        ),
    )
}

/// A case of `law`'s proof that the automatic steps did not close, with its conditions, and the
/// goal still to show in PHP#, or the law's claim as written when the goal holds
/// a part PHP# writes no other way or is plain `false`, which shows nothing, and the call of the law itself on a smaller
/// value when the case knows one and makes no such call.
pub(crate) fn unproven_case(law: &Law, case: &Case, goal: Option<&str>) -> Issue {
    let goal = goal.filter(|goal| *goal != "false").unwrap_or(&law.proof.claim);
    let message = law.broken.clone().unwrap_or_else(|| format!("law {} is not proven", law.name));
    let issue = Issue::error(message)
        .with_code(IssueCode::LawUnproven.as_str())
        .with_annotation(Annotation::primary(law.span))
        .with_note(format!("{}still to show: {goal}", when(&case.conditions)));

    match &case.smaller {
        Some((parameter, call)) => issue.with_help(format!("the law for a smaller {parameter} is the call {call}")),
        None => issue,
    }
}

/// The invariant `law` of a machine, spec section 20.2, which breaks `after` the moves written there: the trace the search
/// found, "`open() → Draft`, `pay(cents: 0) → Paid(cents: 0)`".
pub(crate) fn broken_invariant(law: &Law, after: &str) -> Issue {
    unproven(law, format!("`{}` breaks after {after}", law.name))
}

/// The invariant `law` of a machine, spec section 20.2, whose proof after the entry point or move `after`, as written,
/// `pay(cents)`, stays open: the case of each enum value it is asked on, `split`, and the
/// invariant's claim as written.
pub(crate) fn unproven_invariant(law: &Law, after: &str, split: &[String]) -> Issue {
    let goal = &law.proof.claim;

    broken_invariant(law, &format!("`{after}`")).with_note(format!("{}still to show: {goal}", when(split)))
}

/// A call in `law`'s body of a law whose `when` condition the case of the call does not show, with the part of the
/// condition still to show in PHP#.
pub(crate) fn unshown_condition(law: &Law, call: &LawCall, goal: Option<&str>) -> Issue {
    let goal = goal.unwrap_or("its `when` condition");

    Issue::error(format!("law {} is not proven", law.name))
        .with_code(IssueCode::LawUnproven.as_str())
        .with_annotation(Annotation::primary(call.span).with_message("This call needs its law's `when` condition."))
        .with_note(format!("{}still to show for the call {}: {goal}", when(&call.conditions), call.written))
}

/// `issue` of a case that `values` break, spec section 28, so a false law shows where it fails: none where the code run
/// on the values found did not confirm them, and empty for a case that takes no value.
pub(crate) fn broken(issue: Issue, values: Option<&str>) -> Issue {
    match values.filter(|values| !values.is_empty()) {
        Some(values) => issue.with_note(format!("fails for: {values}")),
        None => issue,
    }
}

/// `issue` of `law`, a case of which is neither proven nor broken: no small value breaking it proves nothing, so the law
/// may be true and needs a proof.
pub(crate) fn unbroken(law: &Law, issue: Issue) -> Issue {
    let needs =
        if law.proof.alone { "write a proof body that shows it" } else { "its proof body has to show this case" };

    issue.with_note(format!("no small value breaks it, so it may be true: {needs}"))
}

/// A law whose one claim stays open, with the goal still to show.
pub(crate) fn unproven_goal(law: &Law, goal: &str) -> Issue {
    unproven(law, format!("law {} is not proven", law.name)).with_note(format!("still to show: {goal}"))
}

/// `issue` with the note that the steps of its case or its call ran out of their budget before they finished.
pub(crate) fn out_of_time(issue: Issue) -> Issue {
    issue.with_note("the proof ran out of time before it finished")
}

pub(crate) fn test_a_law_proves(test: &TestClaim) -> Issue {
    let mut issue = Issue::error("a law can prove this test, and it isn't written yet")
        .with_code(IssueCode::TestALawProves.as_str())
        .with_annotation(Annotation::primary(test.span).with_message("The checker can prove every check of this test."))
        .with_help(format!(
            "Write the law beside the class it tests, and delete the test:\n{}",
            test.written.join("\n")
        ));
    if let Some((file, closing)) = test.target {
        let laws = format!("\n    {}\n", test.written.join("\n\n    "));
        issue = issue
            .with_edit(file, TextEdit::insert(closing, laws))
            .with_edit(test.method.file_id, TextEdit::delete(test.method.start.offset..test.method.end.offset));
    }

    issue
}

/// A law whose proof calls the law `called` states, which is not proven.
pub(crate) fn through(law: &Law, called: &str) -> Issue {
    Issue::error(format!("law {} is not proven", law.name))
        .with_code(IssueCode::LawUnproven.as_str())
        .with_annotation(Annotation::primary(law.span))
        .with_note(format!("it calls the law {}, which is not proven", place_of(called)))
}

/// A call of a law that calls back the law it is in, through the laws it calls.
pub(crate) fn law_cycle(span: Span, called: &str) -> Issue {
    Issue::error("a law calls itself only on a smaller value")
        .with_code(IssueCode::LawRecursion.as_str())
        .with_annotation(
            Annotation::primary(span).with_message(format!("{} calls back the law this call is in.", place_of(called))),
        )
}

/// `when …, ` with `conditions` joined by `&&`, or nothing when there are none.
fn when(conditions: &[String]) -> String {
    if conditions.is_empty() { String::new() } else { format!("when {}, ", conditions.join(" && ")) }
}

/// A law whose question the solver does not take, for the reason `why`: a bug in the checker, never in the project.
pub(crate) fn refused_question(law: &Law, why: &str) -> Issue {
    unproven(
        law,
        format!(
            "Law {} is not proven: the checker translated the code it reaches wrongly. This is a bug in the PHP# checker; report it to its maintainers.",
            law.name
        ),
    )
    .with_note(format!("for the report: {why}"))
}

fn unproven(law: &Law, message: String) -> Issue {
    Issue::error(message).with_code(IssueCode::LawUnproven.as_str()).with_annotation(Annotation::primary(law.span))
}

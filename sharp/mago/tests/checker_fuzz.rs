//! Each program here is the smallest one of a fault that fuzzing the checker found, as `docs/checker-fuzz.md` lists
//! them by kind. A test states what the spec asks for, so it fails until the checker does it.
//!
//! A program's files each start with a line `// app/<Name>.sharp`, as the spec's examples name theirs, and hold the
//! namespace `App`. A line that ends with `// refused` is one `sharp build` must report an error on.

use crate::common::compiling::compile_lines;
use crate::common::compiling::each_edit_builds_as_a_first_build;
use crate::common::compiling::issue_lines;
use crate::common::compiling::lawful_project;
use crate::common::compiling::printed;

/// The files of `source`, by path.
fn files(source: &str) -> Vec<(&str, String)> {
    source
        .split("// app/")
        .skip(1)
        .map(|file| {
            let (name, code) = file.split_once('\n').unwrap();

            (
                &source[source.find(&format!("app/{name}")).unwrap()..][..name.len() + 4],
                format!("namespace App;\n{code}"),
            )
        })
        .collect()
}

/// What `sharp build` prints for the program `source`, its exit status, and its errors, each on one line.
fn build(source: &str) -> (Option<i32>, String, Vec<String>) {
    let files = files(source);
    let given: Vec<(&str, &str)> = files.iter().map(|(name, code)| (*name, code.as_str())).collect();
    let directory = lawful_project(&given);
    let output = compile_lines(directory.path());

    (output.status.code(), printed(&output), issue_lines(&output))
}

/// Asserts that `sharp build` refuses `source`, with an error on each line that ends with `// refused`.
fn refuses(source: &str) {
    let (status, text, issues) = build(source);

    assert_eq!(status, Some(1), "the program builds, and must be refused:\n{source}\n{text}");
    for (name, code) in files(source) {
        for (line, _) in code.lines().enumerate().filter(|(_, line)| line.ends_with("// refused")) {
            let place = format!("{name}:{}:", line + 1);
            assert!(issues.iter().any(|issue| issue.starts_with(&place)), "no error at {place}\n{text}");
        }
    }
}

/// Asserts that `sharp build` accepts `source`.
fn accepts(source: &str) {
    let (status, text, _) = build(source);

    assert_eq!(status, Some(0), "the program is refused, and must build:\n{source}\n{text}");
}

/// Asserts that `sharp build` reports the errors of `source` and ends as it does for any program it refuses.
fn reports(source: &str) {
    let (status, text, issues) = build(source);

    assert!(status == Some(1) && !issues.is_empty() && !text.contains("panicked at"), "{status:?}\n{source}\n{text}");
}

/// Asserts that a build after an edit of `before` into `after` gives what a first build of `after` gives.
fn rebuilds(before: &str, after: &str) {
    let first: Vec<(&'static str, String)> = owned(before);
    let second = owned(after);
    let edit = second
        .iter()
        .filter(|file| !first.contains(file))
        .map(|(name, code)| (*name, Some(code.clone())))
        .chain(
            first.iter().filter(|(name, _)| second.iter().all(|(kept, _)| kept != name)).map(|(name, _)| (*name, None)),
        )
        .collect();

    each_edit_builds_as_a_first_build(&[(first, vec![edit])]);
}

/// The files of `source`, with names that live as long as the test run, as a project's do.
fn owned(source: &str) -> Vec<(&'static str, String)> {
    files(source).into_iter().map(|(name, code)| (&*Box::leak(name.to_owned().into_boxed_str()), code)).collect()
}

// Nullability and narrowing: a local's type after branches, loops and `try`.

/// Runs `name(null, true)` and returns null as a `string`: the branch `||` enters with a null `given` is forgotten.
#[test]
fn a_value_may_still_be_null_after_an_if_whose_or_condition_held_without_it() {
    refuses(
        r#"// app/Guest.sharp

public class Guest
{
    public static string name(string? given, bool anonymous)
    {
        let name = given;
        if (name != null || anonymous) {
        } else {
            name = "guest";
        }

        return name; // refused
    }
}
"#,
    );
}

/// The same with the `else` branch leaving, and with `!(… && …)`.
#[test]
fn a_value_may_still_be_null_after_an_or_condition_whose_else_returns() {
    refuses(
        r#"// app/Guest.sharp

public class Guest
{
    public static string name(string? given, bool anonymous)
    {
        let name = given;
        if (!(name == null && !anonymous)) {
        } else {
            return "guest";
        }

        return name; // refused
    }
}
"#,
    );
}

/// Returns null as a `string`: what a loop in `finally` assigns is lost after the `try`.
#[test]
fn an_assignment_in_a_loop_of_a_finally_block_holds_after_the_try() {
    refuses(
        r#"// app/Batch.sharp

public class Batch
{
    public static string last(List<int> steps)
    {
        string? last = null;
        try {
            last = "done";
        } finally {
            for (const step of steps) {
                last = null;
            }
        }

        return last; // refused
    }
}
"#,
    );
}

/// Returns null as a `string`: what a `try` inside `finally` assigns is lost after the outer `try`.
#[test]
fn an_assignment_in_a_try_of_a_finally_block_holds_after_the_outer_try() {
    refuses(
        r#"// app/Batch.sharp

public class Batch
{
    public static void close() { throw new InvalidOperationException("closed"); }

    public static string last()
    {
        string? last = null;
        last = "done";
        try {
        } finally {
            try {
                Batch.close();
            } catch (InvalidOperationException failure) {
                last = null;
            }
        }

        return last; // refused
    }
}
"#,
    );
}

/// Passes a `Draft` as a `Sent`: after an early exit narrowed `mail`, the `catch` forgets what the `try` assigned before
/// the call that threw.
#[test]
fn a_catch_block_sees_what_the_try_assigned_before_it_threw() {
    refuses(
        r#"// app/Draft.sharp

public class Draft
{
    public Draft() { }
}
// app/Sent.sharp

public class Sent
{
    public Sent() { }
}
// app/Outbox.sharp

public class Outbox
{
    public static void flush() { throw new InvalidOperationException("offline"); }
    public static void archive(Sent mail) { }

    public static void send(Sent|Draft given)
    {
        let mail = given;
        if (mail is not Sent) {
            return;
        }
        try {
            mail = new Draft();
            Outbox.flush();
            mail = new Sent();
        } catch (InvalidOperationException failure) {
            Outbox.archive(mail); // refused
        }
    }
}
"#,
    );
}

/// Passes null as a `string`: after an early exit narrowed `name`, `finally` forgets what the `try` assigned before its
/// `return`.
#[test]
fn a_finally_block_sees_what_the_try_assigned_before_it_returned() {
    refuses(
        r#"// app/Session.sharp

public class Session
{
    public static void log(string name) { }

    public static void end(string? given, bool anonymous)
    {
        let name = given;
        if (name == null) {
            return;
        }
        try {
            if (anonymous) {
                name = null;
                return;
            }
        } finally {
            Session.log(name); // refused
        }
    }
}
"#,
    );
}

/// Returns null as a `string` on the loop's second round: the early exit proved "an id has a name", and the loop's own
/// assignment doesn't end that.
#[test]
fn an_assignment_in_a_loop_ends_what_an_early_exit_proved_of_two_values() {
    refuses(
        r#"// app/Profile.sharp

public class Profile
{
    public static string name(int? id, string? given)
    {
        let name = given;
        if (id != null && name == null) {
            return "none";
        }
        for (const round of [1, 2]) {
            if (id != null) {
                if (round == 1) {
                    name = null;
                } else {
                    return name; // refused
                }
            }
        }

        return "none";
    }
}
"#,
    );
}

/// `label(1)` gives null as a `string`: a lambda with a block body that reaches its closing brace.
#[test]
fn a_lambda_of_a_function_type_with_a_result_returns_on_every_path() {
    refuses(
        r#"// app/Labels.sharp

public class Labels
{
    public static string label(int count)
    {
        Function<string(int)> label = (int n) => {
            if (n > 1) {
                return "many";
            }
        };

        return label(count);
    }
}
"#,
    );
}

/// `[1, 5].map(…)` gives a `List<int>` that holds null, with no error while it runs.
#[test]
fn a_lambda_given_to_map_returns_on_every_path() {
    refuses(
        r#"// app/Counts.sharp

public class Counts
{
    public static List<int> above(List<int> counts) => counts.map((int n) => {
        if (n > 1) {
            return n;
        }
    });
}
"#,
    );
}

// Generics and variance.

/// `Main.wide(new Shout()).say(5)` passes an int to `Shout.say(string)`: an `in` type argument may not widen.
#[test]
fn an_in_type_argument_does_not_widen_to_a_union() {
    refuses(
        r#"// app/Speaker.sharp

public interface Speaker<in T>
{
    string say(T word);
}
// app/Shout.sharp

public class Shout : Speaker<string>
{
    public string say(string word) => word + "!";
}
// app/Main.sharp

public class Main
{
    public static Speaker<string|int> wide(Speaker<string> speaker) => speaker; // refused
}
"#,
    );
}

/// The same with a `?`: null reaches a `string` parameter.
#[test]
fn an_in_type_argument_does_not_widen_to_a_nullable_type() {
    refuses(
        r#"// app/Speaker.sharp

public interface Speaker<in T>
{
    string say(T word);
}
// app/Main.sharp

public class Main
{
    public static Speaker<string?> wide(Speaker<string> speaker) => speaker; // refused
}
"#,
    );
}

/// `Main.first(new Maybe<int>())` returns null as an `int`: the `?` of the parent's type argument is lost.
#[test]
fn a_member_of_a_generic_parent_keeps_the_question_mark_of_its_type_argument() {
    refuses(
        r#"// app/Holder.sharp

public class Holder<TItem>
{
    public Holder(private TItem item) { }
    public TItem get() => this.item;
}
// app/Maybe.sharp

public class Maybe<TValue> : Holder<TValue?>
{
    public Maybe() : super(null) { }
}
// app/Main.sharp

public class Main
{
    public static int first(Maybe<int> maybe) => maybe.get(); // refused
}
"#,
    );
}

/// The same with a union: a string comes out as an `int`.
#[test]
fn a_member_of_a_generic_parent_keeps_each_type_of_its_union_type_argument() {
    refuses(
        r#"// app/Holder.sharp

public class Holder<TItem>
{
    public Holder(public TItem item { get; }) { }
}
// app/Named.sharp

public class Named<TValue> : Holder<TValue|string>
{
    public Named() : super("none") { }
}
// app/Main.sharp

public class Main
{
    public static int first(Named<int> named) => named.item; // refused
}
"#,
    );
}

/// `Main.pears()` passes a `Pear` to `compare(Apple)`: the bound is read without `T`'s own type.
#[test]
fn a_bound_that_names_its_own_type_parameter_holds_for_the_type_argument() {
    refuses(
        r#"// app/Ranked.sharp

public interface Ranked<T>
{
    int compare(T other);
}
// app/Apple.sharp

public class Apple : Ranked<Apple>
{
    public int compare(Apple other) => 0;
}
// app/Pear.sharp

public class Pear : Ranked<Apple>
{
    public int compare(Apple other) => 1;
}
// app/Main.sharp

public class Main
{
    public static int order<T : Ranked<T>>(T a, T b) => a.compare(b);
    public static int pears() => Main.order(new Pear(), new Pear()); // refused
}
"#,
    );
}

/// `Main.label(new Plain())` throws a `TypeError`: a subclass of `Plain` is `Labelled`, and `Plain` is not. As
/// `Sized & Labelled`, the same parameter refuses it.
#[test]
fn a_value_goes_to_an_intersection_only_when_it_is_of_each_type() {
    refuses(
        r#"// app/Sized.sharp

public interface Sized
{
    int size();
}
// app/Labelled.sharp

public interface Labelled
{
    string label();
}
// app/Plain.sharp

public class Plain : Sized
{
    public int size() => 1;
}
// app/Tagged.sharp

public class Tagged : Plain, Labelled
{
    public Tagged() : super() { }
    public string label() => "tagged";
}
// app/Main.sharp

public class Main
{
    public static string read(Labelled & Sized item) => item.label();
    public static string label(Plain & Sized item) => Main.read(item); // refused
}
"#,
    );
}

/// `new Child().self()` throws a `TypeError`, since it returns a `Base`. The same body in a `virtual` method is refused.
#[test]
fn a_method_that_returns_self_returns_no_plain_object_of_its_class() {
    refuses(
        r#"// app/Base.sharp

public class Base
{
    public Base() { }
    public Self self() => new Base(); // refused
}
// app/Child.sharp

public class Child : Base
{
    public Child() : super() { }
    public string extra { get; } = "extra";
}
"#,
    );
}

/// The same for a static method, whose `Self` is the class it is called on: `Child.make()` throws.
#[test]
fn a_static_method_that_returns_self_returns_no_plain_object_of_its_class() {
    refuses(
        r#"// app/Base.sharp

public class Base
{
    public Base() { }
    public static Self make() => new Base(); // refused
}
"#,
    );
}

// Tuples.

/// `Main.first()` throws a `TypeError`, since `pair[0]` holds `"b"`.
#[test]
fn an_index_write_to_a_tuple_keeps_the_element_s_type() {
    refuses(
        r#"// app/Main.sharp

public class Main
{
    public static int head([int, string] pair) => pair[0];

    public static int first()
    {
        [int, string] pair = [1, "a"];
        pair[0] = "b"; // refused

        return Main.head(pair);
    }
}
"#,
    );
}

/// `Main.name()` throws a `TypeError`, since the tuple loses its first element and keeps its type.
#[test]
fn a_method_that_moves_a_tuple_s_elements_is_refused() {
    refuses(
        r#"// app/Main.sharp

public class Main
{
    public static string name()
    {
        [int, string] pair = [1, "a"];
        pair.add(5);
        pair.removeFirst();

        return pair[1];
    }
}
"#,
    );
}

/// `Main.head()` throws a `TypeError`, since `pair[0]` holds `"b"`.
#[test]
fn a_method_that_replaces_a_tuple_s_element_is_refused() {
    refuses(
        r#"// app/Main.sharp

public class Main
{
    public static int head()
    {
        [int, string] pair = [1, "a"];
        pair.set(0, "b"); // refused

        return pair[0];
    }
}
"#,
    );
}

// `readonly`.

/// The caller renames an order it was given `readonly`.
#[test]
fn a_readonly_value_in_a_returned_list_stays_readonly() {
    refuses(
        r#"// app/Order.sharp

public class Order
{
    public string name { get; set; } = "";
}
// app/Main.sharp

public class Main
{
    public static List<Order> wrap(readonly Order order) => [order]; // refused
}
"#,
    );
}

/// The same through an argument, a tuple, a `Map`, `Result.Ok` and a list's `map`.
#[test]
fn a_readonly_value_in_any_value_built_around_it_stays_readonly() {
    refuses(
        r#"// app/Order.sharp

public class Order
{
    public string name { get; set; } = "";
}
// app/Failure.sharp

public enum Failure : Error
{
    case Lost;

    public string message => "lost";
}
// app/Cart.sharp

public class Cart
{
    public List<Order> orders { get; } = [];
}
// app/Main.sharp

public class Main
{
    public static void rename(List<Order> orders) { orders[0].name = "renamed"; }
    public static void pass(readonly Order order) { Main.rename([order]); } // refused
    public static [Order, int] pair(readonly Order order) => [order, 1]; // refused
    public static Map<string, Order> keyed(readonly Order order) => ["a": order]; // refused
    public static Result<Order, Failure> found(readonly Order order) => Result.Ok(order); // refused
    public static List<Order> copied(readonly Cart cart) => cart.orders.map(order => order); // refused
}
"#,
    );
}

/// The loop that reads the generator renames an order it was given `readonly`.
#[test]
fn a_readonly_value_a_generator_yields_stays_readonly() {
    refuses(
        r#"// app/Order.sharp

public class Order
{
    public string name { get; set; } = "";
}
// app/Main.sharp

public class Main
{
    public static Iterable<Order> each(readonly Order order)
    {
        yield order; // refused
    }
}
"#,
    );
}

// Constructors.

/// `new Box()` throws "App.Box.name is read before its first write", which only a `late` member may do.
#[test]
fn a_constructor_reads_no_member_it_has_not_set_through_its_own_method() {
    refuses(
        r#"// app/Box.sharp

public class Box
{
    private string name;

    public Box()
    {
        const old = this.read(); // refused
        this.name = old;
    }

    public string read() => this.name;
}
"#,
    );
}

// Machines.

/// `twice()` ships a cancelled order, though `Cancelled` is a `final` case: `draft` was bound before the first move.
#[test]
fn a_move_of_a_case_the_property_no_longer_holds_is_refused() {
    refuses(
        r#"// app/Status.sharp

public machine Status
{
    case Draft
    {
        public Status.Shipped ship() => Status.Shipped;
        public Status.Cancelled cancel() => Status.Cancelled;
    }

    final case Shipped;
    final case Cancelled;

    public static Status.Draft open() => Status.Draft;
}
// app/Order.sharp

public class Order
{
    public Status status { get; private set; } = Status.open();

    public void twice()
    {
        if (this.status is Status.Draft draft) {
            this.status = draft.cancel();
            this.status = draft.ship(); // refused
        }
    }
}
"#,
    );
}

// Laws.

/// `Shift.Down.apply(3) >= 3` is false, and the law `rises` is proven for every `Step`.
#[test]
fn an_enum_proves_the_laws_of_the_interface_it_implements() {
    refuses(
        r#"// app/Step.sharp

public interface Step
{
    int apply(int n);

    law rises(Step step, int n) => step.apply(n) >= n;
}
// app/Shift.sharp

public enum Shift : Step
{
    case Down;

    public int apply(int n) => n - 1;
}
"#,
    );
}

/// The checker proves `gap` is always 0, and `Main.gap(new Same(), new Next(), 1)` is -1: each class proves the
/// interface's law with both values its own.
#[test]
fn an_interface_s_law_over_two_values_holds_across_its_classes() {
    refuses(
        r#"// app/Step.sharp

public interface Step
{
    int apply(int n);

    law agree(Step a, Step b, int n) => a.apply(n) == b.apply(n);
}
// app/Same.sharp

public class Same : Step
{
    public int apply(int n) => n;
}
// app/Next.sharp

public class Next : Step
{
    public int apply(int n) => n + 1;
}
// app/Main.sharp

public class Main
{
    public static int gap(Step a, Step b, int n) => a.apply(n) - b.apply(n);

    law noGap(Step a, Step b, int n) => Main.gap(a, b, n) == 0;
}
"#,
    );
}

/// Lean gives each structure a constructor `mk`, and the checker reports "a bug in the PHP# checker".
#[test]
fn a_law_reaches_a_method_named_as_lean_names_its_own() {
    accepts(
        r#"// app/Coin.sharp

public class Coin
{
    public Coin(public int cents { get; }) { }
}
// app/Main.sharp

public class Main
{
    public static Coin mk(int cents) => new Coin(cents);

    law keepsCents(int cents) => Main.mk(cents).cents == cents;
}
"#,
    );
}

/// The same for a name a pattern gives, which Lean reads as `Option.some`.
#[test]
fn a_law_reaches_a_pattern_that_names_its_value_some() {
    accepts(
        r#"// app/Stock.sharp

public enum Stock
{
    case Left(int some);
    case Gone;

    public int count() => match (this) {
        Stock.Left(int some) => some,
        Stock.Gone => 0,
    };

    law keepsCount(int n) => Stock.Left(n).count() == n;
}
"#,
    );
}

/// The checker reports "the checker left out Step.rises, which the law reaches. This is a bug in the PHP# checker".
#[test]
fn a_law_calls_an_interface_s_law_on_a_class_that_implements_it() {
    accepts(
        r#"// app/Step.sharp

public interface Step
{
    int apply(int n);

    law rises(Step step, int n) => step.apply(n) >= n;
}
// app/Same.sharp

public class Same : Step
{
    public int apply(int n) => n;
}
// app/Main.sharp

public class Main
{
    law sameRises(int n) => new Same().apply(n) >= n
    {
        Step.rises(new Same(), n);
    }
}
"#,
    );
}

/// The same for an event: "the checker left out Sold, which the law reaches. This is a bug in the PHP# checker".
#[test]
fn an_event_proves_the_laws_of_the_interface_it_implements() {
    accepts(
        r#"// app/Counted.sharp

public interface Counted
{
    int count { get; }

    law same(Counted counted) => counted.count == counted.count;
}
// app/Sold.sharp

public event Sold(int count) : Counted;
"#,
    );
}

// Crashes.

/// A program with no error stops the build with "resolved name not found at position".
#[test]
fn a_do_while_condition_tests_a_type() {
    accepts(
        r#"// app/Main.sharp

public class Main
{
    public static int? next(int n) => n < 3 ? n : null;

    public static int count()
    {
        let n = 0;
        int? found = null;
        do {
            n += 1;
            found = Main.next(n);
        } while (found is int|string);

        return n;
    }
}
"#,
    );
}

/// The build stops in `sharp-bridge` with "the analysis resolves the type of each declaration's hint", where a member
/// declared twice is an error.
#[test]
fn a_property_declared_in_the_constructor_and_the_body_is_reported() {
    reports(
        r#"// app/User.sharp

public class User
{
    public User(public string id { get; }) { }
    public int id { get; }
}
"#,
    );
}

/// The checker accepts it and the engine's compile ends the build: "Cannot declare promoted property outside a
/// constructor".
#[test]
fn accessors_on_a_method_s_parameter_are_reported() {
    reports(
        r#"// app/Point.sharp

public struct Point
{
    public Point(public int x { get; }) { }
    public Point same(int x { get; }) => this;
}
"#,
    );
}

/// "check_slice refuses the accessor modifier `Override`" in `sharp-bridge`. With `public` in place of `internal`, it is
/// the error "An accessor takes no `override`: remove it."
#[test]
fn a_wrong_modifier_on_an_internal_parameter_s_accessor_is_reported() {
    reports(
        r#"// app/Box.sharp

public class Box
{
    public Box(internal int total { get; override set; }) { }
}
"#,
    );
}

/// "resolved name not found at position", as an editor builds it while a person types the initial value.
#[test]
fn a_member_whose_initial_value_stops_at_new_is_reported() {
    reports(
        r#"// app/Main.sharp

public class Main
{
    private string name = new;
}
"#,
    );
}

/// "the codex scans each method the analyzer analyzes".
#[test]
fn a_member_with_an_unclosed_parameter_list_is_reported() {
    reports(
        r#"// app/Main.sharp

public class Main
{
    toString(;
}
"#,
    );
}

/// "expected class-like constant to have at least 1 item".
#[test]
fn a_constant_with_no_name_is_reported() {
    reports(
        r#"// app/Main.sharp

public class Main
{
    const;=
}
"#,
    );
}

/// "slice index starts at 86 but ends at 81", in the condition's text.
#[test]
fn a_type_test_with_an_unclosed_type_argument_is_reported() {
    reports(
        r#"// app/Main.sharp

public class Main
{
    private static bool either(Object value) => value is Function<int() >> + value is Function<int();
}
"#,
    );
}

/// The same in the analyzer, in the text of a call.
#[test]
fn a_call_with_an_unclosed_type_argument_is_reported() {
    reports(
        r#"// app/Main.sharp

public class Main
{
    public static void fill()
    {
        List<int>>(new List<int
    }
}
"#,
    );
}

/// The parser takes the `>>` as one closing `>`, so the program builds.
#[test]
fn a_type_with_one_closing_bracket_too_many_is_refused() {
    refuses(
        r#"// app/Main.sharp

public class Main
{
    public static int count()
    {
        List<int>> counts = [1]; // refused

        return counts.count();
    }
}
"#,
    );
}

// A build after an edit.

/// The build passes, and no later one reports the `match` that misses `Square`, until `Area.sharp` itself changes.
#[test]
fn a_new_implementer_of_a_sealed_interface_reaches_each_match_of_it() {
    const BEFORE: &str = r#"// app/Shape.sharp

public sealed interface Shape { }
// app/Circle.sharp

public class Circle : Shape { }
// app/Area.sharp

public class Area
{
    public static int of(Shape shape) => match (shape) { Circle => 3 };
}
"#;

    rebuilds(BEFORE, &format!("{BEFORE}// app/Square.sharp\n\npublic class Square : Shape {{ }}\n"));
}

/// The build passes, and `new Id("a")` runs the constructor of an `int`.
#[test]
fn a_struct_s_new_backing_type_reaches_the_files_that_read_it() {
    const BEFORE: &str = r#"// app/Id.sharp

public struct Id : string { }
// app/Main.sharp

public class Main
{
    public static Id first() => new Id("a");
}
"#;

    rebuilds(BEFORE, &BEFORE.replace("Id : string", "Id : int"));
}

/// The build passes, and `==` compares two structs that can't be compared.
#[test]
fn a_struct_that_loses_its_equality_reaches_the_files_that_compare_it() {
    const BEFORE: &str = r#"// app/Rate.sharp

public struct Rate
{
    public Rate(public int cents { get; }) { }
}
// app/Main.sharp

public class Main
{
    public static bool same(Rate a, Rate b) => a == b;
    public static int count(Map<Rate, int> rates) => rates.count();
}
"#;

    rebuilds(BEFORE, &BEFORE.replace("int cents", "Function<int()> cents"));
}

/// `Shop` stays refused for a method its interface now gives a body.
#[test]
fn a_new_default_body_reaches_the_classes_that_lack_the_method() {
    const BEFORE: &str = r#"// app/Named.sharp

public interface Named
{
    string title();
}
// app/Shop.sharp

public class Shop : Named { }
"#;

    rebuilds(BEFORE, &BEFORE.replace("title();", "title() => \"shop\";"));
}

/// `Report` stays refused with "Cannot find type `App.Sold`" once the event exists.
#[test]
fn an_event_declared_after_its_listener_reaches_it() {
    const BEFORE: &str = r#"// app/Report.sharp

public class Report
{
    public int sales { get; private set; } = 0;

    public void count(Sold sold) on Sold { this.sales += 1; }
}
"#;

    rebuilds(BEFORE, &format!("{BEFORE}// app/Sold.sharp\n\npublic event Sold();\n"));
}

/// `Module.sharp` stays refused with "Cannot find type `App.Courier`" once the class exists.
#[test]
fn a_class_declared_after_its_module_binding_reaches_it() {
    const BEFORE: &str = r#"// app/Module.sharp

module
{
    singleton Courier() = new Courier();
}
"#;

    rebuilds(
        BEFORE,
        &format!("{BEFORE}// app/Courier.sharp\n\npublic class Courier\n{{\n    public Courier() {{ }}\n}}\n"),
    );
}

/// The build passes, and `Shop` emits an event no file declares.
#[test]
fn an_event_that_is_gone_reaches_the_methods_that_emit_it() {
    const SHOP: &str = r#"// app/Shop.sharp

public class Shop
{
    public Shop() { }
    public async void sell() { await emit new Sold(1); }
}
"#;

    rebuilds(&format!("{SHOP}// app/Sold.sharp\n\npublic event Sold(int count);\n"), SHOP);
}

// Correct programs the checker refuses.

/// "List<TThing> cannot be used as List<int>".
#[test]
fn a_member_of_a_generic_parent_takes_the_type_argument_inside_another() {
    accepts(
        r#"// app/Shelf.sharp

public class Shelf<TItem>
{
    public Shelf(public TItem item { get; }) { }
}
// app/Crate.sharp

public class Crate<TThing> : Shelf<List<TThing>>
{
    public Crate(TThing thing) : super([thing]) { }
}
// app/Main.sharp

public class Main
{
    public static List<int> sizes(Crate<int> crate) => crate.item;
}
"#,
    );
}

/// "Redundant `==` comparison: left-hand side is always equal to right-hand side", on the arm with `when`.
#[test]
fn a_match_s_last_case_has_an_arm_with_when() {
    accepts(
        r#"// app/Status.sharp

public enum Status
{
    case Open;
    case Paid;
}
// app/Main.sharp

public class Main
{
    public static string label(Status status, bool late) => match (status) {
        Status.Open => "open",
        Status.Paid when late => "paid late",
        Status.Paid => "paid",
    };
}
"#,
    );
}

/// "This pattern never matches the value it tests", on `Status.Open`: a local is read by its type, spec section 21.
#[test]
fn a_match_reads_a_local_a_loop_assigned_by_its_declared_type() {
    accepts(
        r#"// app/Status.sharp

public enum Status
{
    case Open;
    case Paid;
}
// app/Main.sharp

public class Main
{
    public static string label()
    {
        Status status = Status.Open;
        for (const payment of [1]) {
            status = Status.Paid;
        }

        return match (status) { Status.Open => "open", Status.Paid => "paid" };
    }
}
"#,
    );
}

/// "`Main.trimmed("a")` is a string fixed at compile time": a method's result is read by its declared type, spec
/// section 21.
#[test]
fn a_method_that_returns_its_argument_gives_no_literal() {
    accepts(
        r#"// app/Main.sharp

public class Main
{
    public static string trimmed(string text) => text;
    public static int price(Map<string, int> prices) => prices[Main.trimmed("a")] ?? 0;
}
"#,
    );
}

/// "Cannot find type `App.Status.Open`": each case is its own type, spec section 20.
#[test]
fn a_case_of_an_enum_with_no_data_is_a_type() {
    accepts(
        r#"// app/Status.sharp

public enum Status
{
    case Open;
    case Paid;
}
// app/Main.sharp

public class Main
{
    public static string open(Status.Open status) => "open";
}
"#,
    );
}

/// "Comparisons do not chain", and "Expected `(`, found `.`" in the function type.
#[test]
fn a_case_is_a_type_argument_of_a_call_and_the_result_of_a_function_type() {
    accepts(
        r#"// app/Payment.sharp

public enum Payment
{
    case Paid(int cents);
    case Open;
}
// app/Main.sharp

public class Main
{
    public static T same<T>(T value) => value;
    public static Payment.Paid paid(Payment.Paid paid) => Main.same<Payment.Paid>(paid);
    public static Payment.Paid made(Function<Payment.Paid()> make) => make();
}
"#,
    );
}

/// "expected `Function<List<T>(T)>`, but found `Function<List<Any?>(Any?)>`": the lambda's parameter loses the method's type parameter.
#[test]
fn a_lambda_s_parameter_takes_the_type_parameter_of_its_method() {
    accepts(
        r#"// app/Main.sharp

public class Main
{
    public static Function<List<T>(T)> wrapper<T>() => value => [value];
}
"#,
    );
}

/// "provided type `Function<Any?(int)>` is less specific": inside the `if`, a lambda reads `names.isEmpty()` as `Any?`.
#[test]
fn a_lambda_reads_a_list_that_is_tested_empty_around_it() {
    accepts(
        r#"// app/Main.sharp

public class Main
{
    public static List<int> kept(List<string> names)
    {
        if (names.isEmpty()) {
            return [1].filter(n => names.isEmpty());
        }

        return [];
    }
}
"#,
    );
}

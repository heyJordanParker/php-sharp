# A call that breaks a method's condition fails the build

The thread is #th_3ldhhsuwrfz6.

## Problem

A method can say what its arguments must be only by throwing, so a wrong call compiles and stops the program:

```sharp
public static int refund(int paid, int cents)
{
    if (cents > paid) {
        throw new ArgumentException("refund takes at most what was paid");
    }
    return paid - cents;
}
Refunds.refund(5, 10);   // compiles, then exits 101
```

The developer learns of it when a user hits that line. The library does the same: `[1, 2, 3].chunked(0)` builds with no issue and exits 101 (#th_3ldhhsuwrfz6-2lpbpj). Source: the language owner's 12-19 words in the thread's first post.

## Modules

- `sharp/mago`: no change to its Module.md. Its Precedent.md gains one line:

```diff
+ - A method's condition: Ada 2012's `Pre`, shown at each call as SPARK does.
```

  - Capabilities: "A PHP# developer can check a project", "A PHP# developer can compile a project".
  - Depends on: no change. Lean proves laws alone, and no method's `when` starts it.

Overlaps: none. `when` keeps the one meaning it has on a law: what the parameters must meet.

## Capability changes

In `sharp/mago/Capabilities.md`, under Build:

```diff
+ - A PHP# developer can state which whole numbers a method or a constructor takes.
+ - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
```

## UX changes

In `sharp/mago/UX.md`, "Build a project" gains one sentence:

```diff
+ A call that doesn't show a method's `when` prints the call and what is still to show, and exits 1.
```

What a developer writes, and what the build answers:

```sharp
public static int refund(int paid, int cents) when cents <= paid => paid - cents;

Refunds.refund(5, 10);         // error: still to show for the call Refunds.refund(5, 10): 10 <= 5
Refunds.refund(paid, cents);   // error: still to show for the call ...: cents <= paid
if (cents <= paid) {
    Refunds.refund(paid, cents);   // builds
}
```

The error's help is the fix: `Test it before the call: if (cents <= paid) { … }`. For an argument that is no local, such as `order.paid`, it is `Give order.paid a local, test the local, and pass it.`

**What a call knows** of its arguments, each run on 0.24.102 or 0.24.110:

| Known | Not known |
| --- | --- |
| a literal | a property, even right after its test |
| a local or a parameter the path tested, by `if`, `else`, `while`, `?:` or `match` | the result of a call, as `items.count()` |
| the same after `if (…) { return; }` or a `throw` | a local written after the test, in a loop or a closure too |
| the caller's own `when`, which is new | |

One case of the left column fails today and is part of this work: after `if (cents < 0 || cents > paid) { return; }`, the checker forgets `cents <= paid`. It holds when the two tests are two `if`s.

**The condition's form.** Comparisons joined by `&&`. Each compares an `int` parameter with an `int` literal or another `int` parameter by `<`, `<=`, `>` or `>=`, or with a literal by `!=`. Any other is a compile error that names these forms, since a caller could test it and still not build. A call that leaves out a parameter with a default is checked with the default, which is a literal there.

**Where it stands.** After the parameters of a method or a constructor, a named one included. On a method that is `virtual`, `abstract` or an `override`, or that implements an interface's, it is a compile error, because a caller of the parent's method doesn't see it. A PHP# method is closed by default, so its own declaration decides this.

**A method with a `when` is called, never passed.** `list.map(Refunds.refund)` is a compile error that names the lambda to write, whose body is a call that shows the condition.

**A caller the build can't see** is still stopped: plain PHP, a framework, reflection, or a package an older `sharp` built. The method checks its condition as it starts, and throws `ArgumentException: Refunds.refund takes cents <= paid, and got cents = 10, paid = 5.`

## Precedent

Ada 2012's `Pre` aspect with SPARK, one system. The declaration states the condition, the compiler makes it a check at each call, and GNATprove "checks that the precondition of the called subprogram holds at the point of call" (SPARK User's Guide, Preconditions).

Dafny, which PHP# copies for laws, leaves no check in the compiled code, because it verifies every caller. PHP# runs beside plain PHP that no checker sees, as Ada runs beside code outside SPARK. So a wrong fact in the checker costs a missed error, never a wrong value.

Two deviations:

- **The check always runs.** Ada lets a build turn it off. Here it compares two ints.
- **`sharp build` shows it.** GNATprove is a tool of its own. PHP# checks types and laws in the build.

## Architecture

```text
sharp/mago/crates
├── syntax, formatter       edit: `when` after a method's and a constructor's parameters, as a law has it
├── semantics               edit: where it stands, and its form
├── codex                   edit: each method's comparisons, for a caller in any file
├── analyzer                edit: a relation outlives a narrowing, and each call shows its callee's
├── sharp-bridge            edit: the check at the method's start
└── sharp-lean              edit: reads `when` as that check
docs/spec.md                edit: the text below, in the section on methods
```

**`when` means one thing everywhere: the check `if (!(condition)) { throw … }` as the first statement.**

- The lowering writes that check through `method_body`, where a parameter's own entry statements already go.
- The analyzer starts the body with what holds after it, as after any `if` that throws.
- The law checker reads it as that throw written by hand, and proves what it proves of one today, no more: `new Cents(n).value >= 0` always, and `c.value >= 0` for any `Cents c` only when each stored property of `Cents` is get-only, so no `with`, `set` or `Field.set` writes one. `checks_arguments` in `reach.rs` decides that today. A throw breaks no law, so a law's own calls have nothing to show.

**The data** is a list of comparisons in the codex, so a call never reads another file's syntax:

```text
Comparison { left: Term, operator: Operator, right: Term }
Term       = Parameter(index) | Literal(i64)
```

**At a call,** `analyze_invocation`, which a method call and `new` share, puts each argument in place of its parameter. `: super(…)` and `: this(…)` are calls too. It decides each comparison from what the analyzer already holds there: the int range in the argument's type, and the relations between locals in `BlockContext.clauses`.

Each fact bounds a difference: `cents <= paid` is `cents - paid <= 0`, and `n >= 1` is `0 - n <= -1`. A comparison holds when the shortest path through those bounds gives it, the textbook method for difference constraints. So `a <= b` and `b <= c` give `a <= c`. `!=` holds when a bound keeps the two apart, or the path tested that value away.

**The relation the checker forgets.** `remove_reconciled_clauses` drops every clause about a local whose type a test narrowed, because the type now says the same. That is so for `cents < 0`, and not for `cents <= paid`, which no type can say. A clause that relates two locals will stay until either is written.

**The spec's text:**

```text
A method or a constructor states the whole numbers it takes with `when` after its parameters. Every call
shows the condition from what it knows: a literal, a test on the path, or the caller's own `when`. A call
that doesn't is a compile error that names what is still to show. The method checks the condition as it
starts, so a caller the checker doesn't see gets an `ArgumentException`.
```

Left out, each a thread of its own:

- **The library's throws**, 40 on a range and 4 on two arguments. Each one that moves is a new compile error in projects that build today.
- **"Not empty"**, 65 throws, and an object's state, 41. The checker knows nothing of a text after `isEmpty()`.

A `with` copy runs a property's `init` and no constructor, so it runs no `when`, as it runs no constructor's throw today, and no law counts on one there.

Rejected:

- **Lean for each call.** It adds 0.6 s to a project with no law, and comparing whole numbers doesn't need it.
- **`requires`.** A second word for what `when` says.

## Verification

- `cargo test -p mago-analyzer`: each cell of the "What a call knows" table, the joined `||` test, which fails today, and a chain of two relations.
- `cargo test -p mago-semantics`: each place and form that is refused, with its error.
- `cargo test -p mago --test compile`: plain PHP calls the compiled `refund(5, 10)` and gets the `ArgumentException` above.
- `cargo test -p mago-sharp-lean`: with `when value >= 0`, `neverNegative(Cents c) => c.value >= 0` proves for `value { get; }` and is refused for `{ get; init; }` and `{ get; set; }`. Released 0.24.110 gives those three answers for the throw.

## Done when

On the published release, in a `sharp new console` project:

1. `Refunds.refund(5, 10)` fails `sharp build` with `still to show for the call Refunds.refund(5, 10): 10 <= 5`.
2. `Refunds.refund(paid, cents)` with no test fails and names `cents <= paid`. Inside `if (cents <= paid)`, and after `if (cents < 0 || cents > paid) { return; }`, it builds, and `sharp run` prints `paid - cents`.
3. The same call after `paid = paid - 1` inside the `if` fails.
4. `new Span(3, 1)` fails for `Span(int low, int high) when low <= high`, and `new Span(1, 3)` builds.
5. `list.map(Refunds.refund)`, a `when` that calls a method, and a `when` on a `virtual` method each fail and say what to write.
6. A plain PHP file that calls `refund(5, 10)` gets the `ArgumentException`, and the program exits 101.
7. `sharp build` with 100 shown calls takes no longer than with the `when`s removed, beyond the spread of five runs of each, and starts no Lean.
8. A `feat:` commit with its changelog, once the language owner approved the syntax.

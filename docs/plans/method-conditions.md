# A call that breaks a method's condition fails the build

The thread is #th_3ldhhsuwrfz6.

## Problem

A method can say what it takes only by throwing, so a wrong call builds and stops the program when a user reaches it. `room.book(3, 5, 2, 1)` for a room that holds two builds on 0.24.114, and ends in `ArgumentException: more guests than the room holds`. The library does the same: `[1, 2, 3].chunked(0)` builds and exits 101. Source: the language owner's 12-19 words in the thread's first post.

Revision 2 took comparisons of `int` parameters alone. The language owner asked for a realistic method (#th_3ldhhsuwrfz6-31jtpj), and its condition couldn't be written: it adds two numbers, and reads a property.

## sharp/mago

### Capabilities

Its Build group:

```diff
  - A PHP# developer can check a project.
+ - A PHP# developer can state what a method or a constructor takes.
+ - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
  - A PHP# developer can have a project's laws proven.
```

### Precedent

```diff
+ - A method's condition: Ada 2012's `Pre`, shown at each call as SPARK does.
```

In Ada the condition is any Boolean expression, the compiler makes it a check, an overriding procedure inherits it (`Pre'Class`), and SPARK shows it at each call. Four deviations:

- **The check always runs.** Ada lets a build turn it off. Plain PHP calls PHP# methods too, and no checker sees that call.
- **`sharp build` shows it.** SPARK's prover is a tool of its own. PHP# checks types and laws in the build.
- **The checker computes, and searches for nothing.** SPARK hands each call to a solver that takes seconds. A save is checked in 350 ms, so the checker does whole-number arithmetic and compares tests. What it can't work out, the caller tests in the condition's own words, on a local where the value is a call's.
- **An override writes no condition of its own.** Ada lets it add one that takes more.

### API changes

none. `when` is syntax, and docs/spec.md holds it.

### Depends on

no change. Lean proves laws alone.

## Overlaps

none. `when` keeps its one meaning on a law, a `match` arm and a method: what must hold.

## UX changes

In `sharp/mago/UX.md`, "Build a project":

```diff
+ A call that doesn't show a method's `when` prints the call and what is still to show, and exits 1.
```

```sharp
internal string book(int first, int last, int adults, int children)
    when first >= 0 && last > first && last - first <= 30
        && adults >= 1 && children >= 0 && adults + children <= this.capacity
```

```text
error: still to show for the call room.book(first, last, adults, children):
       adults + children <= room.capacity
   = Help: Test it before the call: if (adults + children <= room.capacity) { … }
```

**What a condition is.** Any `bool` expression with no effect, over the parameters, `this` and constants. It is a compile error when it calls what has an effect, or names a member that a caller can't reach, since that caller could never test it.

**Where it stands.** After the parameters of a method, static or not, and of a constructor. An interface's, `abstract` or `virtual` method states it for every class that implements or overrides it. Writing a `when` on the override is a compile error, because a caller of the parent's method doesn't see it.

**A method with two parents takes what either one takes,** as Ada joins their `Pre'Class` with `or`. A class that gets `refund` from an interface with `when cents >= 1` and from one with none takes any number. One that gets it from two conditions checks `cents >= 1 || cents == -1`. So a caller that showed what its own type asks is never stopped, and the body knows only the joined condition.

**A method with a `when` is called, never passed.** `list.map(room.hold)` is a compile error that names the lambda to write.

**A value a call gives goes into a local first.** `room.book(nextFirst(), …)` can't be shown by testing `nextFirst()`, because the second call may give another number. The help for an argument, or for what the method is called on, that has an effect or can't be read as one expression, is that line:

```text
   = Help: Give nextFirst() a local, test the local, and pass it: const first = nextFirst();
```

**What a call knows:**

| It knows | Until |
| --- | --- |
| a plain number, text or list | always |
| each test the path passed, by `if`, `else`, `while`, `?:`, `match`, `&&`, or an early `return` or `throw` | a local it names is written |
| the caller's own `when` | the same |
| what a value's constructor states with `when`, for a type whose stored properties never change | always |

A test that reads a property that can change, as `cents <= account.balance`, holds until the next write, `await` or call that isn't the method itself.

## Architecture

```text
sharp/mago/crates
├── syntax, formatter    edit: `when` after a method's and a constructor's parameters
├── semantics            edit: where it stands
├── codex                edit: each method's condition, for a caller in any file
├── analyzer/facts.rs    new: what a path knows, and whether it gives a condition
├── analyzer             edit: each branch adds its test, and each call asks
├── sharp-bridge         edit: the check at the method's start, an inherited one included
└── sharp-lean           edit: reads `when` as that check
docs/spec.md             edit: the section on methods
```

**`when` is the check `if (!(condition)) { throw new ArgumentException(…); }` as the method's first statement.** The body starts with it known, and the law checker reads it as that throw written by hand. The message names the condition and the values: `Room.book takes adults + children <= this.capacity, and got adults = 2, children = 1.`

**Facts are their own list, apart from the analyzer's clauses.** A clause says what type a name has, and the analyzer drops it once the type says the same. So after `if (cents < 0 || cents > paid) { return; }` it forgets `cents <= paid`, and it can't hold a sum. A fact is a test as the path passed it. A branch adds its own, a join keeps what both sides hold, and a write removes each that names the target. This is available-expressions analysis, from any compiler textbook.

**One written form.** A condition, with the call's arguments in its parameters' places, and each fact become:

- a whole-number comparison: a sum of terms, each times a constant, at most a constant
- any other test: the expression itself, true or false

A call to a method that is one expression with no effect, and can't be overridden, becomes that expression. So `items.isEmpty()` and `items.count() == 0` are one test, and so are `order.isOpen()` and `order.status == Status.Open`, with no list of names in the checker.

**A comparison is given** when the facts and its opposite have no whole-number solution, by the Omega test, which Lean's `omega` runs too. **Any other test is given** when a fact is the same test, or its values are constants. `&&` needs both sides, `||` one side or the same `||` tested.

A fact the checker gets wrong costs a missed error, never a wrong value, because the check runs.

Rejected:

- **Lean for each call.** It adds 0.6 s to a project with no law.
- **`requires`.** A second word for what `when` says.
- **A warning.** An agent's wrong call then ships.

The library's own throws move to `when` in #th_bzv6ecswr7rb. Each one refuses calls that build today, so the language owner sees that list by itself.

## Verification

- `cargo test -p mago-analyzer facts`: each row of the table and each way it ends; a sum, a difference, a product with a constant; a private member refused; `isEmpty()` beside `count()`.
- `cargo test -p mago --test compile`: plain PHP calls `book(3, 5, 2, 1)` and an interface's method, and gets the `ArgumentException`.
- `cargo test -p mago-sharp-lean`: a law about a type whose constructor has a `when` proves what it proves of the same throw today, and no more.

## Done when

Before the push to `master`, on the `sharp` its CI run built, in a new console project:

1. `book` above builds as written. A caller that tests all but the last part fails, with the error above. With the test added it builds and runs.
2. `Stay(int first { get; }, int last { get; }) when last > first` refuses `new Stay(3, 1)`, and a method that takes a `Stay` knows `stay.last > stay.first`.
3. `when !name.isEmpty()` refuses `greet("")`, takes `greet("Ann")`, and takes `greet(name)` after `if (name.isEmpty()) { return; }`.
4. `account.withdraw(cents) when cents <= this.balance` builds right after the test, and fails when another call stands between.
5. An interface's `when` is shown by its callers, and checked in each class that implements it. A class behind two interfaces, one with a `when` and one without, is called through each, and neither call throws.
6. `room.book(nextFirst(), 5, 1, 0)` fails, and following its help builds.
7. `sharp build` with 100 shown calls takes no longer than without the `when`s, beyond the spread of five runs of each, and starts no Lean.
8. A `feat:` commit with its changelog, once the language owner approved the syntax.

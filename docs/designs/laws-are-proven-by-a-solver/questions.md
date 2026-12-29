# How a law is asked, and what each answer leads to

## The rules

- **A case is one question:** each `if`, each `match` arm and each `return` of a law's body. It asks for values that break the claim, so "no such value" means proven. The laws the body calls are facts in it.
- **A method that calls itself** is written out a fixed number of calls deep, as in Dafny. A call of the law itself on a smaller value is what proves a claim about it.
- **"A smaller value" is checked before any question,** in one place, the analyzer. Only Lean caught the one hole known in it, which 0.24.202 closes.
- **The limit is a count of the solver's steps for the whole law, never a time,** so a law ends the same way on every machine with the same Z3 build. "The three rounds" below holds the counts.

## Before the question

- **"A smaller value"** is checked in one place, `crates/analyzer/src/smaller.rs`, for laws and for methods. The half that stands in `sharp-lean/src/package.rs` moves there. Only Lean caught the one hole known in it, a list's `rest` that the code assigns. 0.24.202 closes it.
- **What the translation refuses today, it still refuses,** with the same text.

## The question

The claim of `Money.addKeepsCurrency`, turned round. "No such value" means proven:

```lisp
(declare-const a Money) (declare-const b Money)
(assert (not (=> ((_ is ok) (add a b))
                 (= (currency (got (add a b))) (currency a)))))
(check-sat)
```

- **A case is one question:** each `if`, each `match` arm and each `return` of a law's body. The laws it calls are facts in it, and a call's `when` is a question of its own.
- **Values:** a class, a struct and an enum are data types. A nullable value has a case for null. An `int` a method computes is a value or a throw, by the 64-bit limits, and a claim computes exactly, as today. A `List` is the solver's sequence. A `Map` is its keys in order and a table.
- **A value of an interface** is a value of a type that nothing is known of, with one function for each property and each pure method the interface declares, as Dafny does for a trait. A law over it is proven for every class, also one written later, because the build proves the interface's own laws for each class and refuses a plain PHP class there. Where the code shows its class, each of those functions, inherited ones too, answers as that class's own method does.
- **A call on a value of an interface without laws is refused, as today.** A plain PHP class can implement such an interface, and plain PHP proves nothing, so the law could be false for it.
- **A call that a question can't write is refused, as today:** a `virtual` method, a method of an interface that isn't pure, and a law that reaches a file with errors.
- **An `int` a law reads** stands in the 64-bit range: a parameter, a property, a method's result. A list or a map states it once for all its items.
- **An invariant that throws** counts as held, as every law holds where its code throws.
- **A `Map` that is filtered** comes with two facts: the filter keeps a key exactly when the map has it and its value passes, and a map that has a key isn't empty.
- **A method** is a definition the question carries. A lambda given to `filter`, `map`, `any`, `all` or a `Map`'s `==` makes one copy of it, and equal lambdas share the copy.
- **A method that calls itself** is written out up to 4 calls deep in rounds 1 and 2, and 2 deep in round 3, because a shorter question gets further there. It is written out until it ends when its arguments are literals. Dafny does both.
- **A joined list** given to such a method, such as `[first, ...rest]` with `b` behind it, comes with two facts: its first item, and its rest. Without them the solver never opens the method on the join. Dafny gives its solver such facts about sequences too.
- **A loop that counts or sums** is such a method over the list's rest.
- **Each value stands once** in a question, by `let`. A prototype that copied it wrote 678 MB for the 817 laws, and reading that took three quarters of the time. Written once, it is 22 MB.
- **A question holds only what its case reaches.**
- **A type that a question misses** is an error of the checker, which stops the build. So no law is left out without a word.

## The answer

- **"Yes, with values"** is a candidate. `evaluate` runs the case on those values, every call to its end within its own step count. A false goal makes the law broken, and `fails for` prints the values. A true goal, or a run that reaches its step count or something the conditions don't define, such as plain PHP, sends the law to the next round, and after the last it ends unproven.
- **Smaller values to print** are searched with 400,000 steps in all. The refusal shows the smallest found until then.
- **A law over an enum** is asked whole first, and case by case only where that doesn't prove it, so the refusal names the case.
- **Unknown:** the next round asks. After the last one, the law is unproven, and the build prints today's text.
- **"Still to show"** is the claim with each method replaced by the branch the case decides. The solver says which branch that is.
- **A machine's rule** is proven for each entry point and for each single move. When one fails, a second question holds an entry point and up to three moves, today's limit, and the build prints those moves, as today.
- **A `Res`, an `Option` and a `Map`** are one data type for each use, because Z3 can't tell apart two uses of a generic one.

## The three rounds

A changed law gets a short check, a search over lists of 1, 2 and 3 items, and a long check. **One count of 720,000 Z3 steps serves the whole law,** all its cases, rounds and smaller values, and `evaluate` has a count of its own for confirming. A case takes from what the law has left. The counts end a law the same way on every machine with the same Z3 build. Its processor seconds are measured apart, per law, by the build's log, as Done when 2 says:

- **Round 1:** 25,000 on a save, and at most 250,000. On the 830 false twins every model Z3 finds came within 217,161 steps (99% within 53,092), and every true law of the large project ends within 33,276.
- **The values of a refusal:** at most 30,000 for the lists of 1, 2 and 3 items (the largest search took 29,762) and at most 400,000 for the smaller values (the largest took 400,018, its own limit). Round 1 and these add to 680,000.
- **Round 2:** at most 60,000 for each of the three lengths, from what is left
- **Round 3:** what is left of the law's 720,000

Dafny stops a proof the same way, after 30 seconds by default. The shares come from one run of the 830 false twins, 1,399 cases, with every step of every round counted. No twin and no true law needed round 2 or round 3: they found a value in none of the 13 cases still open after round 1, which spent their 250,000 and found nothing, so the numbers of rounds 2 and 3 are the only ones with no measurement behind them. They split the 470,000 that round 1 leaves, and round 1 plus the values of a refusal never reach the count, so no round starves the next. All 830 are proven under each of 10 random seeds, Dafny's own test of a fragile proof.

- A first build starts with 250,000 steps in round 1, because nearly all its laws are true.
- `proofs.json` marks a law whose proof took over 25,000 steps, and a save starts that one with 250,000 too, so it skips the search over short lists.
- The limit counts Z3's steps, never the time, and the last round starts from nothing. So the order never decides how a law ends.
- A value from any round counts only once `evaluate` confirms it.

## A method is given as definitions alone

The prototype once wrote two methods that call each other two ways in one question, as Z3's own recursive functions and as copies written out by hand, and proved `n == 7` for every `n`. So each method is one function in a question, written one way: a few calls deep with its last call unknown, or as Z3's own recursive definition where the analyzer sees its recursion get smaller. The methods of a cycle are written together, as Dafny writes a cluster of functions. This rule removes that one contradiction. It is no proof that the translation keeps PHP#'s meaning: the tests of that meaning are, under "PHP#'s meaning against its runtime".

A fixed fact a form adds, such as a joined list's first item and rest, or an induction fact for the keys a filter keeps, is part of `meaning`, and the generated programs test it like every other form.

On today's prototype, `isEven` and `isOdd`, which call each other, leave `alwaysEven`, `neverEven` and `nonsense` refused with values: `n = 1`, `n = -9223372036854775805` and `n = -9223372036854775807`, in 0.037 processor seconds.

## PHP#'s meaning against its runtime

`sharp`'s CI generates small PHP# programs and inputs, as Csmith does for C compilers, from a grammar of every form `meaning` writes: `int` arithmetic at its limits, throws, recursion, `List`, `Map`, interfaces, and their combinations. Each runs three ways: `sharp run`, `evaluate` on its conditions, and Z3 on its conditions with the inputs fixed. All three must give the same value or the same throw. A form `meaning` writes that the grammar lacks doesn't compile, so no form goes untested.

## Each part of a claim turned false

A false twin of each law of the spec, the library and `sharp/mago/tests/laws.rs`, with one comparison or call of its claim turned false, must be refused. They stay as regression tests, in `sharp`'s CI, never in a project's build.

Each group of up to 16 cases of one file gets one Z3 context, built in a fixed order, and each case a fresh solver in it, so no question sees another's facts and its steps don't depend on the order threads take groups. The longest group starts first, so no core waits for another.

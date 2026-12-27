# How a law is asked, and what each answer leads to

## The rules

- **A case is one question:** each `if`, each `match` arm and each `return` of a law's body. It asks for values that break the claim, so "no such value" means proven. The laws the body calls are facts in it.
- **A method that calls itself** is written out a fixed number of calls deep, as in Dafny. A call of the law itself on a smaller value is what proves a claim about it.
- **"A smaller value" is checked before any question,** in one place, the analyzer. Only Lean caught the one hole known in it, which 0.24.202 closes.
- **The limit is a count of the solver's steps, never a time,** so a law ends the same way on every machine. "The three rounds" below holds the limits.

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
- **A solver holds only what its cases reach,** up to 16 of one file.
- **A type that a question misses** is an error of the checker, which stops the build. So no law is left out without a word.

## The answer

- **"Yes, with values"** makes the law false. The checker asks once more with those values fixed and every method defined in full. The answer decides whether `fails for` is printed. Values that rest on something the question doesn't define, such as plain PHP, are never printed.
- **Smaller values to print** are searched with 400,000 steps in all. The refusal shows the smallest found until then.
- **A law over an enum** is asked whole first, and case by case only where that doesn't prove it, so the refusal names the case.
- **Unknown:** the next round asks. After the last one, the build prints today's text.
- **"Still to show"** is the claim with each method replaced by the branch the case decides. The solver says which branch that is.
- **A machine's rule** is proven for each entry point and for each single move. When one fails, a second question holds an entry point and up to three moves, today's limit, and the build prints those moves, as today.
- **A `Res`, an `Option` and a `Map`** are one data type for each use, because Z3 can't tell apart two uses of a generic one.

## The three rounds

A changed law gets a short check, a search over lists of 1, 2 and 3 items, and a long check. **Together they may hold a core for 3 seconds,** because the language owner gives a whole first build no more. Z3's slowest rate is about 2,600,000 steps a second, on a list held to a million items. The large project's slowest is 6,700,000. One question gets 6,900,000 steps, 2.7 seconds at the slowest rate, and each round has a fixed part of them:

- **Round 1:** 25,000 on a save, and at most 600,000
- **Round 2:** 1,500,000 for each of the three lengths
- **Round 3:** 1,800,000, nearly three times the largest check of the large project, 630,123

Dafny stops a proof the same way, after 30 seconds by default. The sum comes from those 3 seconds, and never from one law. Round 2 has 1,500,000 because one of the 727 values needs 1,376,126, and 1,000,000 lost it. The 25,000 only chooses when the search for a value starts: with 25,000 or 600,000, each law and each false twin ends the same. All 830 are proven under each of 10 random seeds, Dafny's own test of a fragile proof.

- A first build starts with 600,000 steps in round 1, because nearly all its laws are true.
- `proofs.json` marks a law whose proof took over 25,000 steps, and a save starts that one with 600,000 too, so it skips the search over short lists.
- The limit counts Z3's steps, never the time, and the last round starts from nothing. So the order never decides how a law ends.
- A value from round 2 counts only when a last question confirms it, with every method written out in full for that value.

One solver serves up to 16 cases of a file and is then freed. The longest group starts first, so no core waits for another.

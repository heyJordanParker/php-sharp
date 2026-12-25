# How a law is asked, and what each answer leads to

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
- **A method** is a definition the question carries. A lambda given to `filter`, `map`, `any`, `all` or a `Map`'s `==` makes one copy of it, and equal lambdas share the copy.
- **A method that calls itself** is unfolded once for each call the case names, and until it ends when its arguments are literals. Dafny does both.
- **A loop that counts or sums** is such a method over the list's rest.
- **Facts about lists,** such as "a filter never gives more items", are written once in the checker. A test proves each by the solver, for the empty list and for one more item.
- **Each value stands once** in a question, by `let`. A prototype that copied it wrote 678 MB for the 817 laws, and reading that took three quarters of the time. Written once, it is 22 MB.
- **A question holds only what its case reaches.**

## The answer

- **"Yes, with values"** makes the law false. The checker asks once more with those values fixed and every method defined in full. The answer decides whether `fails for` is printed. Values that rest on something the question doesn't define, such as plain PHP, are never printed.
- **Unknown:** the checker tries today's small values the same way, then prints today's text.
- **"Still to show"** is the claim with each method replaced by the branch the case decides. The solver says which branch that is.
- **A machine's rule that breaks** prints its moves, as today. The question then holds an entry point and up to three moves, today's limit.
- **A solver that stops** is started again, and its law is asked once more, alone. A second stop is an error that names the law and says that the checker failed.
- **The limit** is 100,000 of the solver's steps. The most any of the 817 laws needs is 31,772.

# How a law is asked, and what each answer leads to

## The rules

- **A case is one question:** each `if`, each `match` arm and each `return` of a law's body. It asks for values that break the claim, so "no such value" means proven. The laws the body calls are facts in it.
- **A method that calls itself** is unfolded once for each call the case names, as Dafny does. A call of the law itself on a smaller value is what proves a claim about it.
- **"A smaller value" is checked before any question,** in one place, the analyzer. Only Lean caught the one hole known in it, which 0.24.202 closes.
- **The limit is a count of the solver's steps, never a time,** so a law ends the same way on every machine. A law that stays open takes 0.13 s at most, so an agent that breaks a law reads so well inside his 0.3 s.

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
- **A method** is a definition the question carries. A lambda given to `filter`, `map`, `any`, `all` or a `Map`'s `==` makes one copy of it, and equal lambdas share the copy.
- **A method that calls itself** is unfolded once for each call the case names, and until it ends when its arguments are literals. Dafny does both.
- **A loop that counts or sums** is such a method over the list's rest.
- **Facts about lists,** such as "a filter never gives more items", are written once in the checker. A test proves each by the solver, for the empty list and for one more item.
- **Each value stands once** in a question, by `let`. A prototype that copied it wrote 678 MB for the 817 laws, and reading that took three quarters of the time. Written once, it is 22 MB.
- **A question holds only what its case reaches.**

## The answer

- **"Yes, with values"** makes the law false. The checker asks once more with those values fixed and every method defined in full. The answer decides whether `fails for` is printed. Values that rest on something the question doesn't define, such as plain PHP, are never printed.
- **Unknown:** the build prints today's text. Two searches for values start with the question, each on a core of its own, so nobody waits for one after the other: cvc5's search by models, and today's small values. The first found values for 14 of the 33 false laws that stayed open, in 0.09 s at most.
- **"Still to show"** is the claim with each method replaced by the branch the case decides. The solver says which branch that is.
- **A machine's rule that breaks** prints its moves, as today. The question then holds an entry point and up to three moves, today's limit.
- **The limit** is 40,000 of the solver's steps. The most any of the 817 laws needs is 31,772, and half of them need under 923. At 100,000 one more false law of 817 shows its values, and the longest answer takes five times as long.

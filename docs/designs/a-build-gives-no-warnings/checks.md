# The call for each check

Every check that today gives a PHP# file a warning, a help or a note, found by reading every `Issue::warning`, `Issue::help` and `Issue::note` in `crates/analyzer/src` and `crates/semantics/src`: 101 analyzer codes and 8 checks of PHP#'s own, which raise from 9 places, since `is` and `as` share one check. Each code the analyzer raises as an error today stays an error.

A check is an error when what it flags is wrong by what `docs/spec.md` defines: the declared types, a literal written in the expression, and the narrowing of section 21. It is gone when it rests on anything else, or when correct code triggers it.

## Errors, 73

**Names**

- `method-name-case`
- `incorrect-class-like-casing`
- `incorrect-function-casing`
- PHP#'s own: a type or enum case name in the wrong case
- PHP#'s own: a type parameter not named `T` or `T` and a capital letter
- PHP#'s own: an interface named with an `I` prefix

**`readonly` that changes nothing**

- PHP#'s own: `is` and `as` that keep a value readonly
- PHP#'s own: `readonly` on a type that never changes
- PHP#'s own: `readonly` on a method with no `this` to keep
- PHP#'s own: `readonly Any`, which names the PHP# type to write

**Tests that can't matter**

- `redundant-condition`
- `redundant-comparison`
- `redundant-logical-operation`
- `redundant-null-coalesce`
- `redundant-nullsafe-operator`
- `redundant-type-comparison`
- `redundant-cast`
- `impossible-condition`
- `impossible-type-comparison`
- `impossible-nonnull-entry-check`
- `type-confirmation`, when it confirms a declared type

**Match arms that never matter**

- `match-arm-always-true`, but on the arm before a `default` the language requires
- `match-default-arm-always-executed`
- `match-expression-only-default-arm`
- `unreachable-match-arm`
- `unreachable-match-default-arm`

**Values that may not fit**

- `null-operand`
- `false-operand`
- `invalid-operand`
- `mixed-operand`
- `possibly-null-operand`
- `possibly-false-operand`
- `possibly-invalid-operand`
- `possibly-null-iterator`
- `possibly-false-iterator`
- `possibly-invalid-iterator`
- `possibly-null-array-access`
- `possibly-false-array-access`
- `possibly-invalid-array-access`
- `possibly-null-array-index`
- `possibly-invalid-clone`
- `possibly-invalid-property-write`
- `possibly-non-existent-method`
- `possibly-non-existent-property`
- `possibly-static-access-on-interface`
- `possibly-undefined-variable`
- `ambiguous-class-like-constant-access`
- `ambiguous-instantiation-target`
- `ambiguous-object-method-access`
- `ambiguous-object-property-access`
- `mixed-clone`
- `array-to-string-conversion`
- `implicit-to-string-cast`
- `implicit-resource-to-string-cast`
- `invalid-type-cast`
- `invalid-destructuring-source`
- `list-destructure-string-key`
- `named-argument-after-positional`
- `enum-iteration`
- `generic-object-iteration`
- `non-iterable-object-iteration`
- `hidden-generator-return`

**Code that does nothing**

- `unused-statement`
- `unused-method`
- `unused-property`
- `write-only-property`
- `unevaluated-code`
- `useless-control-flow`
- `invalid-effect`

**Types not written**

- `missing-constant-type`
- `missing-parameter-type`
- `missing-property-type`
- `missing-return-type`

## Gone, 36

**A deprecated call is still offered**, so it compiles, as Go compiles one. Its text stays in the package's docs, where Go keeps its `Deprecated:` paragraph. As an error, a release of the standard library or a package that deprecates a method would break every caller's build with the spec unchanged. A use the spec removes is an error by the spec.

- `deprecated-class`
- `deprecated-closure`
- `deprecated-constant`
- `deprecated-feature`
- `deprecated-function`
- `deprecated-method`

**Correct code triggers it**

- `rejected-nullable-parameter`: `Expect.require` exists to refuse null.
- `avoid-catching-error`: the container catches an error to throw it again.
- `unused-template-parameter`: a type parameter may only tell two types apart.
- `unused-parameter`: an interface's method takes what its callers pass.
- `mixed-assignment`: `Any` is held, then narrowed with `is`.
- `side-effects-in-condition`: `if (cart.remove(item))` is correct.
- `overly-wide-return-type`: an implementation returns what its interface declares.
- `experimental-usage`: a package may offer what it marks experimental.
- `possibly-undefined-int-array-index`: `items[0]` on a `List<int>` is how an index is read.
- `possibly-undefined-string-array-index`: an error already refuses the same line.
- PHP#'s own: a tuple of more than four, where readability is a person's call.

**It rests on what the spec doesn't define**

- `condition-is-too-complex`: the checker's own limit.
- `expression-is-too-complex`: the checker's own limit.
- `imprecise-type`: a narrower type the checker infers.
- `possibly-array-append-overflow`: a count the checker infers.
- `clone-inside-loop`: advice on speed.
- `class-must-be-final`: advice on style.
- `missing-api-or-internal`: a docblock tag.
- `non-documented-constant`, `non-documented-method`, `non-documented-property`: docblocks.
- `docblock-type-mismatch`, `redundant-docblock-type`: docblocks, which PHP# has none of.
- `psalm-trace`, `type-inspection`: the checker's debug output.

**PHP# has no such syntax**, so no PHP# line reaches it:

- `duplicate-switch-case`: PHP# has `match`.
- `reference-reused-from-confusing-scope`, `reference-to-undefined-variable`: PHP# has no `&`.
- `unsafe-instantiation`: PHP# has no `new static`.
- `string-member-selector`: PHP# has no `->{"name"}`.

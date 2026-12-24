# 108. A rule the build proves is a law, and a rule tried on values is a test

Some rules can't be proven, such as one about a `float`, about a text the build can't follow, or about a database. They still have to be checked on more values than a developer writes down.

## Decision

A rule the build proves is a law, and it stands in the app's code. A rule that is tried on many values is a test with a parameter, and it stands in `tests/`. Its `when` says which values `sharp test` picks, as `when` says which values any method takes.

## Options

### Chosen: a test with a parameter

Test code stays out of production, and `when` keeps one meaning.

### Rejected: `[Test]` on a law

It puts test code into production. A rule that was only tried would also read almost like one that is proven, so an agent would mix them up.

## Precedent

- **Chosen:** Hypothesis, Python's property tests. The values come from the parameter's type, its condition and the constants in the project's code.

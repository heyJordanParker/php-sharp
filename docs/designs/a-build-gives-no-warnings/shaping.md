# A PHP# build gives no warnings: Shaping

## Questions

1. Add, remove, refactor, or rewrite? Remove: three of the four levels go for PHP# code.
2. Which one system Precedent? The Go compiler, which has errors and no warnings.
3. Which project builds the Capability? PHP#, in `sharp/mago`.

## Energy level

A careful adjustment of one rule. What a check looks for stays as it is, but for the checks that flag correct code.

## Requirements

| R | Requirement | Status | Source |
|---|-------------|--------|--------|
| R0 | A PHP# program with a mistake the compiler knows of doesn't build | Core goal | "I do NOT want our language to have warnings" |
| R1 | No check of PHP# code leaves a choice open: what it flags is always wrong | Must-have | "make the calls & just leave the correct way no nuance" |
| R2 | An extension's check keeps the level its author gave it | Must-have | "3rd party code might want to add MORE chekcs on top" |
| R3 | A check written later can't bring a warning back | Must-have | follows from R0, which speaks of the language and not of today's list |
| R4 | A project is told what to write, and `sharp build` still fixes what it fixes today | Must-have | Capabilities: "A PHP# developer can apply a project's fixes." |
| R5 | Each check's call is made by someone, none left to a default | Must-have | "make the calls" |
| R6 | Code that built still builds on a newer `sharp` with the same spec | Must-have | follows from R1: a call that changes as the checker learns more is not made |

## Boundaries

- X1: No R without a quoted source, so no Capability nobody asked for.
- X2: No R for a case nobody ever hit.
- X3: The R list of the picked shape is frozen, and a change to it starts here.
- X4: The simplest shape that passes every R wins.
- X5: Every UX R passes the principle that only excellent UX ships.
- X6: The fit check names the Problem the request solves.
- X7: A plain PHP file keeps its levels, because it is not our language.

## Shapes

### A: One rule raises every issue of a PHP# file

| Part | Mechanism | Flag |
|------|-----------|:----:|
| A1 | One function in `crates/semantics` makes each issue whose place is in a PHP# file an error, unless an extension reported it | |
| A2 | The checks that flag correct code are named there once, and dropped | |
| A3 | A test of a named constant isn't flagged, and a law may state what always holds | |
| A4 | Every code carries its call, error or gone, in one `match` with no default | |
| A5 | A check knows a value only by its declared type, a literal in the expression, and section 21's narrowing | |

### B: Each check gets the level error where it is written

| Part | Mechanism | Flag |
|------|-----------|:----:|
| B1 | Every place that makes a warning, a help or a note for PHP# code makes an error | |

### C: The build fails on a warning

| Part | Mechanism | Flag |
|------|-----------|:----:|
| C1 | `minimum-fail-level`, which the checker had, is set to `note` for PHP# | |

## Fit check

Problem: a PHP# program with a known mistake in it builds.

| R | Requirement, in full | Status | CURRENT | A | B | C |
|---|----------------------|--------|:-------:|:-:|:-:|:-:|
| R0 | A PHP# program with a mistake the compiler knows of doesn't build | Core goal | ❌ | ✅ | ✅ | ✅ |
| R1 | No check of PHP# code leaves a choice open: what it flags is always wrong | Must-have | ❌ | ✅ | ✅ | ❌ |
| R2 | An extension's check keeps the level its author gave it | Must-have | ✅ | ✅ | ✅ | ❌ |
| R3 | A check written later can't bring a warning back | Must-have | ❌ | ✅ | ❌ | ✅ |
| R4 | A project is told what to write, and `sharp build` still fixes what it fixes today | Must-have | ✅ | ✅ | ✅ | ✅ |
| R5 | Each check's call is made by someone, none left to a default | Must-have | ❌ | ✅ | ✅ | ❌ |
| R6 | Code that built still builds on a newer `sharp` with the same spec | Must-have | ✅ | ✅ | ✅ | ✅ |

Notes:

- **CURRENT:** the run in `frame.md` prints three warnings and exits 0.
- **B at R3:** plain PHP shares the checker's code and keeps its levels. 43 checks were triggered with PHP# code, and more places exist that no line reached, so each new check would have to remember the rule.
- **C at R1 and R2:** the build would fail and still print "warning", for an extension's advice too. This follows from what the setting compares, and was not run.

- **A at R5:** revision 1 made an error of every check nobody judged, so the review refused it. Revision 2 gives A a part A4: `IssueCode::in_sharp()` names every code, with no default, and `checks.md` holds each call.
- **R6 for every shape:** each passes only with A5, the rule that a check knows only what the spec defines.

**Picked: A.** It was built and run once, and `design.md` holds the counts.

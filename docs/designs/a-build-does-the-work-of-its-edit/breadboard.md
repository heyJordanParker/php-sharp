# A build does the work of its edit: Breadboard of shape C

## Places

| # | Place | Description |
|---|-------|-------------|
| P1 | The shell | An agent saved a file and builds, tests or watches |
| P2 | A project's own check | Its author writes PHP# that asks about the program |
| P3 | PHP#'s own rules | A builder of PHP# writes a rule and its test |

## UI affordances

| # | Place | Component | UI affordance | Control | Wires Out | Returns To |
|---|-------|-----------|---------------|---------|-----------|------------|
| U1 | P1 | `sharp` | `sharp build`, `test`, `run`, `watch` | type | N1 | |
| U2 | P1 | `sharp` | the errors of the whole project | render | | |
| U3 | P1 | `sharp` | the exit code | render | | |
| U4 | P2 | `Sharp.Analysis` | a check's class | write | N7 | |
| U5 | P3 | `Sharp.Analysis` | a rule's class, with its error text | write | N4 | |

## Code affordances

| # | Place | Component | Code affordance | Control | Wires Out | Returns To |
|---|-------|-----------|-----------------|---------|-----------|------------|
| N1 | P1 | `orchestrator` | ask which files changed, or list them | call | N2 | |
| N2 | P1 | `tables` | open the image and its log | call | N3 | S1 |
| N3 | P1 | `syntax`, `tables` | read a changed file into rows, and match each member by name | call | N5, S1 | |
| N4 | P1 | the rules | check one body in one walk: its errors, its uses, its typed form | call | N6, S1 | |
| N5 | P1 | `tables` | which bodies use a changed declaration | call | N4 | |
| N6 | P1 | `native` | write a body's machine code from its typed form | call | S1 | |
| N7 | P1 | the project's checks | ask the files whose rows they read changed | call | S1 | |
| N8 | P1 | the prover | ask Z3 about a law whose rows changed | call | S1 | |
| N9 | P1 | `reporting` | print every error of the project | call | | U2, U3 |
| N10 | P1 | `tables` | append the new rows to the log | call | S1 | |

## Stores

| # | Place | Store | Description |
|---|-------|-------|-------------|
| S1 | P1 | `.sharp/project.tables` | names, types, declarations, bodies, uses, errors, proofs and machine code of the project |
| S2 | P1 | the packages' and library's tables | the same rows, made once for an installed set and never written by a build |

N5 reads the uses in S1, N9 the errors. S2 is read by N3 to N8.

## Slices

| Slice | Parts | Affordances | What its User sees and tries |
|---|---|---|---|
| 1 | Types, names and declarations are rows in one file | N1, N2, N3, N5, N10, S1, S2 | A save in the large project under 100 MB and at the save's limits |
| 2 | Calls, assignments, null and conditions are PHP# rules, and the old ones are gone | N4, U5 | A first build whose check of plain methods takes a tenth |
| 3 | Classes, generics, `match`, `try`, `async`, effects, unused code | N4 | A first build under 10 processor seconds beside its laws |
| 4 | A project's own checks are compiled PHP# | N7, U4 | A save with checks of its own costs about 2 ms more, and no PHP engine starts |
| 5 | The prover builds its questions from rows | N8 | A first build with every law under 3 processor seconds |
| 6 | One walk checks and writes the code | N6, N9 | A save at 8 ms of processor time on a Mac, and a first build that also leaves a program to run |

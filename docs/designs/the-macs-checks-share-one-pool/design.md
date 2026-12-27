# The Mac's checks of a land run all share its cores

## Request

> I want to time everything in processor seconds, not clock seconds. In all projects.

- **Processor seconds:** the time every core worked, added up. It says how much work a run does. Divided by the clock seconds, it says how many cores worked. Both are recorded today for most steps of the job, and this design rests on them.
- His limit for a run of tests is 2 minutes. This design ends one cause of the distance. The other cause, the work the tests themselves do, is a Problem of its own.

## Related requests

none

## Problem

A builder who finished a change waits for the land run before it reaches `master`. The Mac runs one land run at a time, so every other builder waits for it too. In run 52035462167 the Mac's job took 848 seconds. On the morning of 2026-12-27, nine runs waited in GitHub's queue at once.

## Why

Each fix reaches the people who wait for it sooner, and each builder gets the answer to their change sooner.

## Goal

none

## Current state

The job `MAC_TESTS` runs its steps one after another. Run 52035462167, on 8 cores:

| Step | Clock seconds | Processor seconds | Cores at work |
| --- | --- | --- | --- |
| Debug engine | 91 | 109 | 1.2 |
| Mago and its test binaries | 147 | 899 | 6.1 |
| Tests of PHP# and Mago | 305 | 1,739 | 5.7 |
| Plain PHP, the installs, the served project | 95 | not recorded | not recorded |
| Native compiler | 173 | at least 513 | at least 3 |

The whole job used 3,992 processor seconds, which 8 full cores do in 499 seconds.

## Root cause

1. A builder waited 848 seconds for work that fills 8 cores for 499.
2. The checks after the tests wait for the tests, and use nothing the tests make. They need the engine and Mago alone, which stand ready 305 seconds earlier. In the engine step, packages that don't need each other are unpacked one after another.
3. `sharp/bin/test` has a pool that keeps 8 pieces at work and starts the heaviest first. The other checks were each added as a step of the workflow, and GitHub runs steps in order.

**Root cause:** the decision that a check of the Mac is a workflow step, unless it is a test.
**Also causes:** nothing else met.
**Proof:** the clock and processor seconds of each step in run 52035462167, and the inputs each step names in `sharp.yml`.
**Decided by:** the php# orchestrator.

## Solution

Every check that runs on the built engine and Mago is a unit of the one pool in `sharp/bin/test`. The engine's build installs its packages at the same time, where one needs nothing of the other.

## Ways

| | Today | Steps in the background | A second pool beside the first | One pool |
| --- | --- | --- | --- | --- |
| Every check still runs, on the Mac, on the same build | yes | yes | yes | yes |
| No check waits for one it uses nothing of | no | yes | yes | yes |
| At most 8 pieces work at once | yes | no | no | yes |
| A failed check is named, with the command that runs it alone | yes | no | yes | yes |

More than 8 at once costs work: the laws' tests took 604 processor seconds at 8 at once and 884 at 10, as `sharp.yml` records.

## User's perspective

A builder has the Mac's answer sooner. Each check keeps its name and its output, and still fails the run. They give up nothing.

## UX

none

## Architecture

Before:

```mermaid
flowchart TB
  engine["Engine, one package after another"] --> mago["Mago and its test binaries"]
  mago --> tests["The pool: tests, examples, projects"]
  tests --> plain["Plain PHP"]
  plain --> install["The install, and the checks on it"]
  install --> native["Native compiler"]
```

After:

```mermaid
flowchart TB
  engine["Engine, its packages at the same time"] --> mago["Mago and its test binaries"]
  mago --> pool["The pool: tests, examples, projects, plain PHP, the install and its checks, native compiler"]
```

- **The boundary:** a workflow step builds what the checks run on. The pool runs the checks.
- **The five questions:**
  1. It copies Ninja: one list of pieces, each with what it needs, and one scheduler that starts a piece once its inputs exist and a core is free.
  2. `sharp/bin` has no Module files. Its pool already works this way.
  3. The work needs three facts: what each check needs, what it weighs, and how many cores there are. The pool holds all three.
  4. Today's pool supports it, but for a unit that keeps several cores busy. That is added.
  5. A caller has one call, `sharp/bin/test`, with an option for each kind of check.
- **Moved:** the workflow steps for plain PHP, the install, its three checks and the native compiler become units.
- **Decisions:** none.

## sharp/bin, `sharp/bin`

### Capabilities

It has no Capabilities.md.

```diff
- A builder can run the Mac's tests in one pool of its cores.
+ A builder can run every check of the Mac in one pool of its cores.
```

### Precedent

Ninja, for the pool. No deviation.

### API

```diff
  sharp/bin/test --no-build --mago --census --spec --differential --projects
+ sharp/bin/test ... --install --native
```

- `--install` adds plain PHP, and the laid out install with its three checks. The three start once the install is laid out. Two that use one port or one folder hold one key, as tests do today.
- `--native` adds what `sharp/bin/native-program` does: its libraries' build, then its test programs and its compiled program.
- `add_unit` takes how many slots a unit holds, 1 unless it says more. A unit that runs `cargo build` holds as many as the jobs it gives cargo. The pool never has more than its slots at work.
- Each unit has a weight from its last recorded seconds, so the heaviest starts first.

`sharp/bin/build-mago --engine` keeps its call. It installs these at the same time, and keeps each one's log whole:

- the Rust parts and the 9 third-party libraries
- the configured files
- the 57 packages of the engine's own objects

`make install` took 23 seconds at 0.7 cores, and nobody has measured what it waits for. The Builder measures that first, and changes only what the measurement names.

### Depends on

none

## GitHub's workflows, `.github/workflows`

### Capabilities

none

### Precedent

GitHub Actions, as today.

### API

`MAC_TESTS` keeps its name and its place in `CI_PASSED`. Its steps after Mago's build become one call of `sharp/bin/test`, and `TEST_PARTS` names each part that must report.

### Depends on

`sharp/bin`

## Related work

Decisions: none
Designs: none
Other projects: none

## Overlaps

none

## Verification

- **The pool:** `sharp/bin/test --no-build --install --native` on a Mac reports each moved check once. The pool's last line says that at most 8 slots were held.
- **A broken check:** for each moved check, a tree that breaks it fails that same call, and the failure names the check and the command that runs it alone.
- **The workflow:** a land run fails when a part of `TEST_PARTS` doesn't report, as today.
- **The engine:** `sharp/bin/build-mago --engine --debug` makes the same files as before, compared by their hashes.

## Done when

- The Mac's job takes at most 540 seconds in three green land runs, read with `gh run view <run> --json jobs`. The number is an estimate from the table: 45 for the engine, 147 for Mago, about 330 for the pool, and the checkout.
- Those runs report every check that a run before the change reported.
- The job's processor seconds rise by at most 5% against the run before the change.

## Revisions

1. The first.

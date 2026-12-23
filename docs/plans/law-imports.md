# the first build with laws reads 360 MB in place of 928

The thread is #th_xuec2l7qn4gt. The runs behind the facts are in #th_xuec2l7qn4gt-2ss0pj.

Requirements:
- The first law build after a restart, and every CI run, waits less. Root: this thread's Source.
- Every law proven today stays proven, and nothing unproven passes. Root: a developer trusts a proven law.

## Modules

`sharp/mago`, its law check. Overlaps: none.

## Capability changes

None.

## UX changes

None in what is printed. The 8-law project on the test host, median of 3:

| | Today | After |
| --- | --- | --- |
| first build after a restart | 5.83 s | 2.81 s |
| next builds | 1.34 s | 1.03 s |

## Architecture

**Precedent: Lean 4's own module system,** whose importers read a module's statements and leave its proofs on disk.

```text
sharp/mago/crates/sharp-lean/lean
├── Sharp/Lean/*.lean          edit: PHP#'s 7 library files become Lean modules
├── Sharp/Lean/Runner.lean     edit: the import, and hasGap
└── Sharp/Lean/Imports.lean    new, generated: the two lists, written when the runner is built
```

- **The import** reads statements at Lean's `exported` level. It reads a module's `.ir` file only when the module has no other data, which is 677 modules.
- **List 1, the modules read whole: 220.** The build walks every body that a function the translation can write reaches, 8,521 names, in 0.2 s.
- **List 2, the refused names: 190.** Every library name that is an axiom outside Lean's three standard ones, or rests on one. A proof is refused when it uses one, or any axiom the generated file declares. `sorry`, `native_decide`, `Lean.ofReduceBool` cited directly, and a library statement resting on it are each refused in the run, as today.
- Both lists are generated files that CI regenerates and compares, so a new Lean version can't leave them stale.

**Why list 1 covers what a proof reaches.** A proof unfolds the functions in its law, and those come from the translation, where the walk starts. A tactic can also reach instances the law never names. The log of all 201 law tests under today's runner holds 723 library functions, and the walk lacks 3 of them. All 3 are instances that search looked at, and none was unfolded. If a law ever needs a body the list lacks, it is reported as not proven. It can't pass wrongly.

**Rejected:**
- A second try with the whole library when a law isn't proven. A law that fails is the normal state while a developer writes it, and each such build would pay for both.
- Reading the library ahead in the background, which costs builds with no law the same reads.

**Done when**, before the push to `master`, on the `sharp` its CI run built:
1. The first build of the 8-law project after `sudo purge` takes at most 3.0 s and the next at most 1.2 s, median of 3 on the test host.
2. All of the repository's law tests pass, with every printed line the same.
3. A test refuses each: `sorry`, `native_decide`, an axiom cited directly, a library statement that rests on one, and an axiom of the generated file.
4. A test compares the unfolded names of the law tests with list 1, and fails when one with a hidden body is missing.
5. A `perf:` commit with its changelog.

After it lands, this thread goes back to todo with one question: which of the 171 MB of statements and the 93 MB runner a proof uses. The first build is then 1.8 s above the next, and the bar is 0.3 s.

## Amendment

- **There are three generated lists, not two.** The third is the 677 modules that load their `.ir` alone. It isn't worked out from Lean's import rules, which is how the script missed `Lean.Elab.Command.Scope`. The generator runs Lean's own import once with every file, then writes down each module that import holds with no other data. So the list is what Lean did, and a module can't be missed.
- **The lists are committed files.** The generator runs when Lean's version or PHP#'s 7 library files change, and CI runs it and compares only for such a change. Its 12.7 s is never part of a build of the runner.
- **Done when 4 is dropped.** A body list 1 lacks turns its law test red as not proven, which item 2 checks on every run, and no law can pass wrongly for it. A test of its own would cost a second run of every law test.

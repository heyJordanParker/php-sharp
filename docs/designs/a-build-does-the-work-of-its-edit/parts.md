# How each part of the compiler works

The parts of [design.md](design.md), for whoever builds one.

## The tables

`.sharp/project.tables` holds rows of fixed size that name each other by number: names, types, declarations, bodies, uses, errors, proofs and machine code. A type or a name is stored once, so two of them are equal when their numbers are. The file is mapped into memory and read in place, so a save decodes nothing and touches only the pages it needs.

A save appends its rows to a log beside the image. The next build that finds the log longer than an eighth of the image writes a new image and swaps it in by a rename. Two builds at once each read the image they opened, and the second to append takes the lock and checks its files again. A damaged file fails its checksum, and the build makes it anew from the sources.

Each row names its place by its declaration and the distance from that declaration's start, so a moved line changes no row but the declaration's own.

## Which files changed

On a Mac the build asks the system's own record of file changes, FSEvents, for everything since the last build. It writes a marker file first, and reads the record until the marker shows, as git's `fsmonitor` and Watchman do. The system keeps the record anyway, so nothing of ours stays alive. That takes 0.8 ms of processor time, where asking for the times of 5,853 files takes 21. In 4,200 edits on a Mac with a load of 40 to 60, none was missed. The system spends about 4 ms more on each round, for the edit and the marker together.

The build lists every file when there is no last build, when the record says it dropped something, when the disk's record has a new id, or when the marker has not shown after half a second. In 2,400 rounds on the test Mac that happened three times. Linux lists them always, for 6.8 ms.

## The walk

A changed file is read into rows, and each member is matched by name to the row it had. A member whose rows are the same is done. Of the others, a changed body is walked, and a changed declaration names every body that uses it, by the uses rows. Those are walked too.

One walk of a body asks each row's rule once. The rule gives the type, an error if there is one, the declarations it used, and the row of the middle form. No pass runs after it.

## The rules

The rules stand in `sharp/mago/rules`, a PHP# library that our own native compiler builds into `sharp`. They read the rows through `Sharp.Analysis`, the API a project's own check has today. A release of `sharp` is compiled by the release before it.

A kind of expression has its rule in one place. While the rules move, a method whose every row has a PHP# rule is walked by the new rules, and any other by the old checker, whole. Both print into the same rows, so no error is found twice. A slice that moves a rule deletes the old one once no method needs it.

## The generator

The generator writes a method's machine code from the middle form in one pass, for Mac and Linux on arm64 and Linux on x86-64. It copies TPDE's way. A method is patched into the last executable, so a build that runs links nothing. `sharp publish` gives the same middle form to LLVM, and the interpreter reads it as it does today.

## Data and files

Added: `.sharp/project.tables` and its log, `sharp/mago/crates/tables`, `sharp/mago/rules`.
Deleted: `.sharp/analysis-objects`, `inputs.json`, `compiled.bin` and `proofs.json`, the crates `analyzer`, `linter`, `codex`, `algebra`, `objects`, `database` and `server` as the last user of each goes, and the worker that runs a project's checks in PHP's engine.
A first build after the update makes the new file. Nothing a user made stands in the old ones.

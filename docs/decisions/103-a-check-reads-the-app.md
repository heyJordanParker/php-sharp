# 103. A check reads the app and never runs it

A project's own checks ran any code of the app, so a build compiled every file a check could reach, and then the whole app a second time for the check.

## Decision

A check reads the app and never runs it. It names the app with `typeof` and `nameof`, which names an enum case too, and `isCase` compares an attribute's argument with a case. Each other use of a class of the app in a check is the compile error `check-runs-the-app`. A build compiles the check's folder and the packages it names, and no other file of the app.

## Options

### Chosen: the check stays in its folder inside the app

A check that says `nameof(Orders.total)` stops the build when `total` is renamed. A rule that the app and a check both run goes into a package in the project's own folder.

### Rejected: a check in a package of its own

It can't write `nameof(Orders.total)`, so a rename would no longer stop the build.

### Rejected: what a check compares with moves into its folder

A rule of the app would live beside its lints.

### Rejected: compile only the files a check reaches

One name reached 1,500 files.

## Precedent

- **Chosen:** Roslyn's analyzers. An analyzer gets the program as the compiler read it, and never runs its code. One deviation: a PHP# check sits in the app and names it in code.

## Spec

- [Section 27, PHP# files](../spec.md#27-php-files)

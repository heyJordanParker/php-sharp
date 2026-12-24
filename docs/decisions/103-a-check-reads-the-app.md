# 103. A check reads the app and never runs it

A project's own checks run inside every build. A check that may run any code of the app needs the whole app compiled
before it starts, so each build compiles the app twice.

## Decision

A check gets the app as the compiler read it, as Roslyn's analyzers do, and never runs the app's code. It names a class,
a method, a property or an enum case in code, with `typeof` and `nameof`, so a rename that forgets the check stops the
build. A rule that the app and a check both run goes into a package that both use.

## Refused

- **A check runs the app's code.** Every build pays for a second compile of the app.
- **A check in a package of its own.** It can't write `nameof(Orders.total)`, so a rename no longer stops the build.
- **What a check compares with, moved into its folder.** A rule of the app then lives beside its lints.
- **Compiling only what a check reaches.** One name can reach the whole app.

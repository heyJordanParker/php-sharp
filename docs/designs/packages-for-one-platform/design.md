# A PHP# package lists a file that differs for each system

## Request

The language owner, 12-25, on a library that drives Chrome:

> ## **Packages for one platform**
> [...]
> this is a separate task
>
> separate work goes in separate threads
> (one thread = one task)

- This design holds that alone.

> why aren't the 3 other tasks defined?

- This is one of the three.

## Related requests

- **12-24:** "we'd implement a second package system??" So this is a table of `sharp.toml`, in the same lock, with the same commands.
- **12-23:** "we want it to work & cover the main cases". Packages in C, C++, Rust and Go are `packages-in-other-languages/design.md`, and use this table as every other package does.

## Problem

A developer writes a package around a program made for each system, as Chrome is. Google gives one archive for Linux and another for macOS. `sharp.toml` takes one address for a package, so theirs installs on one system.

They try pixi's table, and I ran it on 0.24.191. A `sharp.toml` with only `[target.osx-arm64.dependencies]` prints "Composer could not find a composer.json file".

## Why

A team on Macs deploys to Linux. Both need the same package from the same `sharp.toml`.

## Goal

"full stack apps on php# natively"

## Current state

`[dependencies]` holds for every system. An archive that holds plain files and no `sharp.toml` installs today, into `vendor/<its name>`.

## Solution

`sharp.toml` takes `[target.<platform>.dependencies]`. `sharp.lock` holds the packages of every platform, and each machine installs its own.

## User's perspective

- **They can** list a package for one system, and use one lock on all of them.
- **Stays:** every `sharp.toml` and `sharp.lock` of today, unchanged.
- **They give up** nothing.

## UX

The package from the Problem:

```toml title="sharp.toml"
[target.linux-64.dependencies]
"google/chrome" = { url = "https://storage.googleapis.com/.../linux64/chrome-headless-shell-linux64.zip" }

[target.osx-arm64.dependencies]
"google/chrome" = { url = "https://storage.googleapis.com/.../mac-arm64/chrome-headless-shell-mac-arm64.zip" }
```

1. They run `sharp restore` on the Mac. It prints "Locked 2 packages in sharp.lock." and "Installed 1 package."
2. They commit `sharp.lock`. On Linux, `sharp restore --locked` prints "Installed 1 package.", and the lock stays the same file.
3. They write `[target.linux64.dependencies]` by mistake, and it stops:

```text
error: sharp.toml's [target.linux64] is no platform. It takes: linux-64, linux-aarch64, osx-arm64, linux, osx.
```

```diff title="sharp/mago/UX.md, Install the packages"
+Sees: a package listed for another platform is locked and not installed, so the two numbers differ.
+Sees: a table for a platform PHP# has no release for prints the platforms it takes, and exits 1.
```

He ordered the table. Both lines are what pixi's table needs to be understood, and are new to him.

## Architecture

```diff
  sharp.toml ─▶ crates/database   reads [dependencies]
+                                 and [target.<platform>.dependencies]
              ─▶ crates/packages  solves once
+                                 solves once for each platform a table names, and once for the rest
              ─▶ sharp.lock       each package once, with its address and hash
+                                 and which platforms take it
              ─▶ install          every package of the lock
+                                 those of this machine's platform
```

- **A platform's list is `[dependencies]` with its own table on top.** The table wins for a name both hold, as in pixi.
- **A package is written once in the lock** when all platforms pin it alike. A name that differs is there twice, told apart by its address, as two versions in a workspace are today.
- **A published package keeps its tables,** so `sharp/browser` brings the right Chrome to the app that lists it.
- **An image gets its own.** `sharp publish --container` for `linux/amd64` on a Mac installs `linux-64`'s packages into the image.
- **Its cost:** a project without the table solves once, as today. With it, one more solve for each platform, from the same downloaded lists.

The five questions:

1. Yes, pixi, as the rest of `sharp.toml`.
2. Yes. No other Module changes.
3. Which platforms take a package. `sharp.toml` says it, and `sharp.lock` keeps the answer.
4. Yes. The lock already holds several environments, and a name twice.
5. Yes. No command is added.

Decision: none, since `sharp.toml` copies pixi already.

## sharp, `sharp/mago`

### Capabilities

```diff title="Projects and packages, after the line on registries, git, folders and archives"
  - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
+ - A PHP# developer can list a package for one platform alone. (not built)
```

Every other line stays.

### Precedent

Pixi, for `[target.<selector>.dependencies]`.

Deviations:

- A selector is a platform PHP# has a release for, `linux` or `osx`. Pixi also takes patterns and platforms a project names itself, for graphics cards.
- A selector that fits no platform is an error, where pixi warns. A line that never takes effect is a mistake.
- `[target.<platform>.constraints]`, `.tasks` and `.activation` are left out, and stop as any unknown table does.

### API

```diff title="sharp.toml"
  [dependencies]
  [feature.<name>.dependencies]
+ [target.<platform>.dependencies]
+ [feature.<name>.target.<platform>.dependencies]
```

`sharp add package <name> --platform linux-64` and `sharp remove package <name> --platform linux-64` write the table, as pixi's `--platform` does. `sharp list package` shows this machine's packages.

```diff title="sharp.lock"
  environments:
    default:
      packages:
      - composer: psr/log
+     platforms:
+       linux-64: [{composer: google/chrome, url: ".../linux64/chrome-headless-shell-linux64.zip"}]
+       osx-arm64: [{composer: google/chrome, url: ".../mac-arm64/chrome-headless-shell-mac-arm64.zip"}]
```

A lock with `platforms` is `version: 2`, so an older `sharp` says "Update sharp." Every other lock stays `version: 1`.

### Depends on

unchanged

## Related work

Decisions: none on packages.

Designs: `packages-in-other-languages/design.md` adds sources to the same table. `a-program-opens-pages-in-chrome/design.md` is its first user.

## Overlaps

none

## Verification

- **Tables:** a test for each selector, a name in both tables, a feature's table, and each refusal with its text.
- **Lock:** the same `sharp.toml` locked on Linux and on macOS gives the same bytes. The lock of a project without the table is byte for byte what the release before wrote.
- **Install:** a changed archive of this platform is refused by its hash, and one of another platform is never downloaded once locked.

## Done when

- The `sharp.toml` of `## UX`, with both full addresses, restores on Linux and on macOS from one `sharp.lock`. On each, `vendor/google/chrome` holds a Chrome that prints its version there.
- `sharp publish --container` for `linux/amd64` on a Mac gives an image that holds the Linux one alone.
- A package that has the two tables, listed by a second project, brings that project the right one on both.

## Revisions

- 1: the first.

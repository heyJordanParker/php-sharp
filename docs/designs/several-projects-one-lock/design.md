# Several projects share one lock, and a project's settings split across files

The thread is #th_iug4hw2ah46k.

## Problem

A team keeps several PHP# services in one repository. Each has its own `sharp.lock`, so two run different versions of one package and nothing reports it (#th_iug4hw2ah46k-3j3spj). A project that lists its neighbor by `path` installs it, and the build then says its classes don't exist (#th_iug4hw2ah46k-3j2qpj). A project's settings all sit in one file. How many teams hit this is unknown.

Source: the language owner approved `members`, one lock and `include` in #th_fgvsf6d2h76s, and wrote on 2026-12-22, in #th_fgvsf6d2h76s-3i51:
> Get them going

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can keep several projects in one repository under one sharp.lock.
+ - A PHP# developer can build, test, format and restore every project of a workspace at once.
+ - A PHP# developer can use one project of a workspace from another.
+ - A PHP# developer can write a library, a project with no program of its own.
+ - A PHP# developer can split sharp.toml across several files.
```

Every other line stays.

### Precedent

```diff
+ - Several projects under one lock: Cargo's virtual workspace. `members`, one lock at the root, a command at
+   the root acts on every member, and one in a member acts on that member.
```

Deviations:

- **Each member has its own `vendor/`,** where Cargo keeps one `target/`. An app loads its packages from the `vendor/` beside it, and its image is its own folder. So a member can't use a package only its neighbor lists.
- **One version of a package for the whole workspace,** where Cargo allows two majors. Members that use each other run in one program, and PHP loads one class of a name. pixi refuses the same conflict.
- **`include` has no Precedent.** Neither Cargo.toml nor pixi.toml has it. The language owner asked for it.

### API changes

```toml
# sharp.toml, at the root
include = ["config/tasks.toml"]

[workspace]
name = "acme/shop"
members = ["services/*"]
```

```toml
# services/api/sharp.toml
[workspace]
name = "acme/api"
namespace = "Acme.Api"

[dependencies]
"acme/billing" = { path = "../billing" }
```

**The root** is a `sharp.toml` with `members`. It holds no app, so `namespace`, `exclude`, `[dependencies]`, `[feature]`, `[server]`, `[container]` and `[extension-hosts]` there are errors that say to write them in a member.

**`members`** takes folders and patterns with `*`. A folder written out that has no `sharp.toml` is an error, and a pattern skips it. A member can't have `members`.

**What picks versions is written at the root:** `channels`, `channel-priority`, `exclude-newer`, `prerelease-mode`, `solve-strategy`, `[constraints]`, `[dependency-overrides]` and `[advisories]`. In a member each is an error that names the root's file.

**A command finds the root itself,** from the `sharp.toml` files above the project's folder. A project no root lists keeps its own lock, as today. A member with a `sharp.lock` of its own is an error that says to delete it.

| Command | At the root | In a member |
| --- | --- | --- |
| `restore` | locks all, installs every member | locks all, installs this member and those it uses |
| `build`, `test`, `format` | every member | this member. `build` and `test` first build those it uses |
| `update` | the whole lock | the whole lock |
| `list package`, `why` | the whole lock | this member's packages |
| `task` | the root's tasks | the member's tasks |
| any other that needs a project | an error that names the members | this member |

**A library is a project where no class declares `main`,** as a Cargo package with no `main.rs` is. Its public classes may have no user, so `unused-class` and `too-wide-member` don't run there. `composer.json` said this with `type: library`, and `sharp.toml` has nothing that does.

**`include`** stands at the top of any `sharp.toml` and lists files by their path from it.

- Their tables join the file's own. A key set in two files is an error that names both.
- A path inside an included file starts at the project's folder, so a table moves between files unchanged.
- An included file has no `include`.
- `add package` and `remove package` change the file that holds the table. A new package goes to `sharp.toml` if it has `[dependencies]`, else to the first included file that does.

### Depends on

What it depends on today.

## Overlaps

none

## UX changes

```diff
+ ## Install the packages of a workspace
+ Sees: `sharp restore` at the root prints "Locked 14 packages in sharp.lock for 3 projects.", then
+   "services/api: installed 9 packages." for each project, and exits 0. A conflict prints both projects and
+   the version each asks for, and exits 1.
+ Goes to: every project with its packages installed.
+ ## Build a workspace
+ Sees: `sharp build` at the root prints "services/api:" before each project's own lines, builds every project
+   even when one fails, ends with "Built 2 of 3 projects.", and exits 1 if any failed. `sharp test` does the same.
+ Goes to: each project's own .sharp/.
```

```text
error: this folder holds 3 projects and no app of its own. Run it in one of them:
  services/api, services/billing, services/jobs
```

```text
error: services/api and services/jobs can't share one version of psr/log.
  services/api asks for ^2.0, and services/jobs asks for ^3.0. Change one of them.
```

```text
error: `[tasks] seed` is set in sharp.toml and in config/tasks.toml. Keep one.
```

`sharp add package` names the file it changed.

## Architecture

1. **One Precedent:** Cargo's virtual workspace. Only `include` comes from nowhere, as asked.
2. **Each Module's Precedent still holds.** The .NET CLI names every command, and pixi the tables.
3. **From first principles** it needs which projects belong together, stored in `members`, one set of versions, stored in the lock, and which packages each project uses, worked out from its own `sharp.toml`.
4. **Today's Architecture supports it after one change.** Each command takes the current folder as the whole project and opens `sharp.toml` itself. They will read one loaded value.

```diff
+ sharp/mago/crates/database/src/workspace.rs   finds the root, reads the members, joins the included files
  sharp/mago/crates/database/src/project.rs     reads joined tables, and opens no file
  sharp/mago/crates/packages/                   one answer for many projects, a vendor/ for each
  sharp/mago/src/commands/                      each runs on the projects that value names
```

**That value holds** the project's folder, its joined settings, every file they came from, and its workspace. The compile record, `watch` and a task's `inputs` take their list of files from it, so an edit to an included file or the root's lock counts.

**The solver** gets one request with each member's requirements under its name, so an error can say who asked.

**The lock** gets one environment for each member, named by its path, as pixi.lock has several. `features` moves into the member's entry, since a package can be only for tests in one member and not in another. A folder package's `url` starts at the root. A lock outside a workspace keeps every byte.

**A member another one uses is copied into its `vendor/`,** as a folder package is today, without its `vendor/`, `.sharp/`, `tests/` and `.env`. A build first builds the members a project uses, so their errors name their own files, then copies what changed. `watch` watches them too. Members that use each other in a circle are an error that names it.

**A folder, git or archive package can be a PHP# project.** `source::held` reads its name, namespace and `[dependencies]` from its `sharp.toml`. Today it reads only `composer.json`. On 0.24.125 a neighbor's classes resolved once a `composer.json` gave its name and namespace.

**Rejected:** one `vendor/` at the root, which lets a member use a package it never listed and leaves it out of the image. Links in place of copies, since the build refuses a file that links out of the project. A root that is also an app, since `sharp build` there would mean two things.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| The lock | two members ask for `psr/log`, `^2.0 \|\| ^3.0` and `^3.0` | one lock with one `psr/log`, a 3.x |
| A conflict | change the first to `^2.0`, and restore | the error above, exit 1, the lock unchanged |
| A member's own packages | import a class of a package only the neighbor lists | refused as an unknown class |
| Members that use each other | edit the library, build the app alone, run it | the edited code runs |
| A library | a public class nobody uses, without and with a `main` | no error, then `unused-class` |
| Publishing | `sharp publish --container` in one member, and run it | it serves, and holds no other member's packages |
| `include` | the same settings in one file and in three | the same manifest |
| Watching | `sharp watch`, then edit an included file | a new build |
| One project | today's restore and compile tests | pass, with the same lock text |

## Done when

1. With `members = ["services/*"]` and three members, one a library the others use, `sharp restore && sharp build && sharp test` at the root passes with one `sharp.lock`.
2. `cd services/api && sharp run` serves its page.
3. `sharp task` at the root runs a task from `config/tasks.toml`.
4. Each check above gives its expected result.
5. A save in a project outside a workspace takes no longer than on the release before, by `benchmark/speed.php`.

## Revisions

- 1: the first.

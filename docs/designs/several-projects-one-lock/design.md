# Several projects share one lock, and a project's settings split across files

The thread is #th_iug4hw2ah46k.

## Problem

A team keeps several PHP# services in one repository. Each has its own `sharp.lock`, so two run different versions of one package and nothing reports it (#th_iug4hw2ah46k-3j3spj). A project that lists its neighbor by `path` installs it, and the build says its classes don't exist (#th_iug4hw2ah46k-3j2qpj). A project's settings all sit in one file. How many teams hit this is unknown.

Source: the language owner approved `members`, one lock and `include` in #th_fgvsf6d2h76s, and wrote on 2026-12-22, in #th_fgvsf6d2h76s-3i51:
> Get them going

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can keep several projects in one repository under one sharp.lock.
+ - A PHP# developer can build, test, format and restore every project of a workspace at once.
+ - A PHP# developer can use one project of a workspace from another.
+ - A PHP# developer can write a library, whose public classes need no user in its own project.
+ - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
+ - A PHP# developer can run every command from any folder inside a project.
+ - A PHP# developer can split sharp.toml across several files.
```

The other lines stay.

### Precedent

```diff
+ - Several projects under one lock: Cargo's virtual workspace. `members`, one lock at the root, a command at
+   the root acts on every member, and one in a member acts on that member.
```

Deviations:

- **Each member has its own `vendor/`,** where Cargo keeps one `target/`. An app loads its packages from the `vendor/` beside it, so a member can't use a package only its neighbor lists.
- **A member always names its root,** where Cargo needs `package.workspace` only outside the root's folder. Without it, a member copied alone into an image would lock new versions and say nothing.
- **`include` is in no manifest.** The language owner asked for it.

### API changes

```toml
# sharp.toml, at the root
include = ["config/tasks.toml"]

[workspace]
name = "acme/shop"
members = ["services/*"]
```

```toml
# services/billing/sharp.toml
[workspace]
name = "acme/billing"
namespace = "Acme.Billing"
root = "../.."
library = true
```

A member lists a neighbor as any folder package: `"acme/billing" = { path = "../billing" }`.

**The root** holds no app. `namespace`, `exclude`, `library`, `[dependencies]`, `[feature]`, `[server]`, `[container]` and `[extension-hosts]` there are errors that say to write them in a member.

**`members`** takes folders and patterns with `*`. A folder written out that has no `sharp.toml` is an error, and a pattern skips it. A member has no `members`.

**`root`** is required in a member. The root's commands refuse a member without it and name the line to add. A root that is absent, or doesn't list the member, is an error. `sharp new` inside a workspace writes the line.

**What picks versions is written at the root:** `channels`, `channel-priority`, `exclude-newer`, `prerelease-mode`, `solve-strategy`, `[constraints]`, `[dependency-overrides]` and `[advisories]`. In a member each is an error that names the root's file.

**A command's project** is the nearest `sharp.toml` at or above the current folder.

| Command | At the root | In a member |
| --- | --- | --- |
| `restore` | locks all, installs every member | locks all, installs this member and those it uses |
| `restore --locked`, `--frozen` | as today, on the root's lock | the same, reading only its own part and its neighbors' |
| `build`, `test`, `format` | every member | this member |
| `update` | the whole lock | the whole lock |
| `list package`, `why` | the whole lock | this member's packages |
| `task` | the root's tasks | the member's tasks |
| any other that needs a project | an error that names the members | this member |

**`library = true`** says other projects use this one, as Composer's `type: library` does. `unused-class` and `too-wide-member` don't run on its public API. It can have a `main` too.

**`include`** stands at the top of any `sharp.toml` and lists files by their path from it.

- A key set in two files is an error that names both.
- A path inside an included file starts at the project's folder.
- An included file has no `include`.
- `add package` and `remove package` change the file that holds the table, and name it.

### Depends on

What it depends on today.

## Overlaps

#th_7ldjwyf7jj5j, the registry, needs `library = true` and a package read from its `sharp.toml`. Both are built here.

## UX changes

```diff
+ ## Install the packages of a workspace
+ Sees: `sharp restore` at the root prints "Locked 14 packages in sharp.lock for 3 projects.", "services/api:
+   installed 9 packages." for each project, and each package held at two versions, and exits 0.
+ Goes to: every project with its packages installed.
+ ## Build a workspace
+ Sees: `sharp build` at the root prints "services/api:" before each project's own lines, builds every project
+   even when one fails, ends with "Built 2 of 3 projects.", and exits 1 if any failed. `sharp test` does the same.
+ Goes to: each project's own .sharp/.
```

```text
note: psr/log is 2.0.0 in services/billing and 3.0.2 in services/jobs.
  services/billing asks for ^2.0.
```

```text
error: services/api is part of the workspace at ../.., and no sharp.toml is there.
  Build the image from the workspace's folder, which holds sharp.lock and the projects this one uses.
```

```text
error: `[tasks] seed` is set in sharp.toml and in config/tasks.toml. Keep one.
```

## Architecture

1. **One Precedent:** Cargo's virtual workspace.
2. **Each Module's Precedent still holds.** The .NET CLI names every command, and pixi the tables.
3. **From first principles** it needs which projects belong together, the versions, and which packages each project uses.
4. **Today's Architecture supports it after one change.** Each command takes the current folder as the project and opens `sharp.toml` itself. They will read one loaded value.

```diff
+ sharp/mago/crates/database/src/workspace.rs   finds the project and its root, joins the included files
  sharp/mago/crates/database/src/project.rs     reads joined tables, and opens no file
  sharp/mago/crates/packages/                   one lock for many projects, a vendor/ for each
  sharp/mago/src/commands/                      each runs on the projects that value names
```

**That value holds** the project's folder, its joined settings, every file they came from, and its workspace. The compile record, `watch` and a task's `inputs` take their files from it, so an edit to an included file or the root's lock counts.

**Versions.** The lock has one environment for each member, named by its path, as pixi.lock has several. Members that use each other run in one program, so they share every version, and a conflict there is an error that names both. Other members may differ:

1. `restore` keeps every locked version that still fits.
2. A new package takes the version another member has, where it fits.
3. `update` looks for one version of each package for all. If there is none, it solves each group of members that use each other, in path order, by rule 2.

**Joining.** `restore` reads a member's own `sharp.lock` for rule 1, writes the root's lock, deletes the member's, and says so. No version moves. With `--locked` it is an error that says to run `sharp restore` at the root.

**A neighbor is built where it sits,** as in Cargo. `vendor/acme/billing` is a link to its folder, which `editable = true` makes today, and the build stops refusing such a link. Its compiled code goes to the app's own `.sharp/`, so an error names the real file, at build and at run time. `sharp publish` puts a copy in the link's place, without `vendor/`, `.sharp/`, `tests/` and `.env`. Members that use each other in a circle are an error.

**A folder, git or archive package can be a PHP# project.** `source::held` reads its `sharp.toml`. Today it reads only `composer.json`.

**Rejected:** one `vendor/` at the root, which lets a member use a package it never listed. A copy of each neighbor, which every save would refresh.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Joining | two services locked on `psr/log` 2.0.0 and 3.0.2 join, and restore | both versions stay, and the note above |
| Members that use each other | ask for `^2.0` and `^3.0` | an error naming both, the lock unchanged |
| An image | copy one member alone and `restore`, then the workspace and `restore --locked` | the error above, then the locked versions |
| A neighbor | edit the library, build the app alone, run it, and make the library throw | the edited code runs, and the trace names the library's file |
| Publishing | `sharp publish --container` in the app, and run it | it serves, with no other member's packages |
| A library | an unused public class, with and without `library` | no error, then `unused-class` |
| Folders | each command in `services/api/app` | the same as in `services/api` |
| `include` | one file split in three, then an edit under `watch` | the same manifest, then a new build |
| One project | today's restore and compile tests | pass, with the same lock text |

## Done when

1. With three members, one a library the others use, `sharp restore && sharp build && sharp test` at the root passes with one `sharp.lock`.
2. `cd services/api && sharp run` serves its page.
3. `sharp task` at the root runs a task from `config/tasks.toml`.
4. Each check above gives its expected result.
5. By `benchmark/speed.php`, a save outside a workspace takes no longer than on the release before, and a save in a neighbor no longer than the same save in the app's own `app/`.

## Revisions

- 1: the first.
- 2: members can hold different versions, `root` and `library` are written down, a neighbor is built where it sits, and joining keeps every locked version.

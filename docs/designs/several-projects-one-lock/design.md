# Several projects share one lock, and a project's settings split across files

Thread: #th_iug4hw2ah46k.

## Problem

A team keeps several PHP# services in one repository. Each has its own `sharp.lock`, so two run different versions of one package unnoticed (#th_iug4hw2ah46k-3j3spj). A project can install its neighbor by `path`, and the build finds none of its classes (#th_iug4hw2ah46k-3j2qpj). A project's settings all sit in one file.

Source: the language owner approved `members`, one lock and `include` in #th_fgvsf6d2h76s, and wrote on 2026-12-22, in #th_fgvsf6d2h76s-3i51:
> Get them going

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can keep several projects in one repository under one sharp.lock.
+ - A PHP# developer can build, test, format and restore all of them at once.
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

- **Each member has its own `vendor/`,** where Cargo keeps one `target/`.
- **A neighbor is copied into the app's `vendor/`,** where Cargo builds it in place. Today's engine finds compiled code by its source's folder, so one source can't be compiled for two apps. #th_ika7yk3twbiz removes that limit.
- **A member always names its root,** where Cargo needs `package.workspace` only outside the root's folder. Without it, a member copied alone into an image would lock new versions silently.
- **`include`** is the language owner's request. No manifest has it.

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

**The root** holds no app. Only `name`, `members`, `include`, `[tasks]` and the keys below go there. Any other is an error that says to write it in a member.

**`members`** takes folders and patterns with `*`. A named folder with no `sharp.toml` is an error, and a pattern skips it. A member has no `members`.

**`root`** is required in a member. A root that is absent, or doesn't list the member, is an error. `sharp new` in a workspace writes it.

**Written at the root only:** `channels`, `channel-priority`, `exclude-newer`, `prerelease-mode`, `solve-strategy`, `[constraints]`, `[dependency-overrides]` and `[advisories]`.

**A command's project** is the nearest folder, from the current one up, with a `sharp.toml` or a `composer.json`. A service whose `composer.json` lists its packages works as today, with or without a `sharp.toml`. `members` skips it, and the root's commands print its name.

| Command | At the root | In a member |
| --- | --- | --- |
| `restore` | locks all, installs every member | locks all, installs this member and those it uses |
| `restore --locked`, `--frozen` | as today, on the root's lock | the same, reading only its own part and its neighbors' |
| `build`, `test`, `format` | every member | this member |
| `update` | the whole lock | the whole lock |
| `list package`, `why` | the whole lock | this member's packages |
| `task` | the root's tasks | the member's tasks |
| others | an error that names the members | this member |

**`library = true`** says other projects use this one. `unused-class` and `too-wide-member` don't run on its public API. It may hold a `main`.

**`include`** at the top of any `sharp.toml` lists files by their path from it.

- A key set in two files is an error: `[tasks] seed` is set in sharp.toml and in config/tasks.toml. Keep one.
- A path inside an included file starts at the project's folder.
- `add package` and `remove package` change the file that holds the table, and name it.

### Depends on

As today.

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
```

```text
error: services/api is part of the workspace at ../.., and no sharp.toml is there.
  Build the image from the workspace's folder, which holds sharp.lock.
```

## Architecture

1. **One Precedent:** Cargo's workspace.
2. **Each Module's Precedent still holds.** .NET names the commands, and pixi the tables.
3. **From first principles** it needs the projects, their packages and the versions.
4. **Today's Architecture supports it after one change.** Each command takes the current folder as the project and opens `sharp.toml` itself. They will read one value.

```diff
+ sharp/mago/crates/database/src/workspace.rs   finds the project and its root, joins the included files
  sharp/mago/crates/database/src/project.rs     reads joined tables, and opens no file
  sharp/mago/crates/packages/                   one lock for many projects, a vendor/ for each
  sharp/mago/src/commands/                      each runs on the projects that value names
```

**That value also lists the files it came from.** The compile record, `watch` and a task's `inputs` use that list, so an edit to an included file or the root's lock counts.

**Versions.** The lock has one environment for each member, named by its path, as pixi.lock has several. It covers the member and the neighbors it uses, since they run as one program, and a conflict there is an error that names both. Two environments never have to agree, even when both use one library, because each app compiles its own copy of it.

1. `restore` keeps every locked version that still fits.
2. A new package takes the version another member has, where it fits.
3. `update` looks for one version of each package for all. If there is none, it solves each member alone, in path order, by rule 2.

**Joining.** `restore` reads each member's own `sharp.lock` for rule 1, writes the root's lock, deletes the member's, and says so. An app's own lock wins over its neighbor's, so what an app runs doesn't move. If a neighbor's range forces a move, `restore` prints the old and new version. With `--locked` it is an error that says to run `sharp restore` at the root.

**A neighbor's copy** leaves out `vendor/`, `.sharp/`, `tests/` and `.env`, and is read-only, as Go's module cache is. Each build first copies the files whose size or time changed, and deletes those the neighbor no longer has. For 2,000 files that took 0.12 s in a script. A build error names the neighbor's own file. A trace at run time names the copy. Members that use each other in a circle are an error.

**A folder, git or archive package can be a PHP# project:** `source::held` will read `sharp.toml` too.

**Rejected:** one `vendor/` at the root, since apps can hold different versions.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Joining | `api` on `psr/log` 3.0.0 uses `billing` on 3.0.2, and `jobs` on 2.0.0 joins | each app keeps its version |
| Conflicts | an app and its neighbor ask for `^2.0` and `^3.0`, then two apps that share a neighbor do | an error naming both, then two versions |
| An image | copy one member alone and `restore`, then the workspace and `restore --locked` | the error above, then the locked versions |
| A neighbor | edit the library, build the app alone, run it, and make the library throw | the edited code runs, and a build error names the library's file |
| A renamed class | rename one with `sharp move` in the library, then build the app that uses the old name | refused as an unknown class |
| A half-moved service | `restore` at the root with one beside two members | both install, it is named, and its files stay |
| Publishing | `sharp publish --container` in the app, then run it | only its own packages |
| A library | an unused public class, with and without `library` | no error, then `unused-class` |
| Folders | each command in `services/api/app` | the same as in `services/api` |
| `include` | split one file in three, then edit under `watch` | the same manifest, then a new build |
| One project | today's tests | pass, with the same lock |

## Done when

1. With three members, one a library the others use, `sharp restore && sharp build && sharp test` at the root passes with one `sharp.lock`.
2. `cd services/api && sharp run` serves its page.
3. `sharp task` at the root runs an included task.
4. Every check above passes.
5. By `benchmark/speed.php`, a save outside a workspace takes no longer than on the release before, and a save in a neighbor at most 0.1 s longer than the same save in the app's own `app/`, with 2,000 files in the neighbor.

## Revisions

- 1: the first.
- 2: `root`, `library`, and different versions.
- 3: versions for each app, and a neighbor is a copy.
- 4: the copy drops deleted files, and a half-moved service is skipped.

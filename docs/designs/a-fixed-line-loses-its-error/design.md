# A fixed line no longer keeps the error a project's own check gave it

## Request

None of his posts asks for this. It restores a line of `Capabilities.md`: "A PHP# developer can write checks of their own, which run in every build."

## Related requests

> **A check only reads the app** A save takes about 0.18 seconds. A rule that both the app and a check run goes into a package that both use.
> <cite>the language owner, 12-24</cite>

That decision stands. This design changes only how long an error of a check is kept.

## Problem

A developer's own check refuses a line. They fix the line and build again, and the build prints the same error over the fixed line. Every later build fails too, until they delete `.sharp/`. Each further edit can add one more old error.

It was found while trying 0.24.170 in a small shop, and 0.24.154 does the same. No project has reported it.

### Cause

A build keeps the errors of its checks for the next build. `after_round` in `sharp/mago/crates/orchestrator/src/service/incremental_analysis.rs` adds the new errors to the kept ones. It drops a kept error only when an after-analysis hook got the error's file again, or when the same error is reported again word for word. A before-analysis hook reads the whole program and reports everything again each time it runs, so its earlier errors should go whenever it runs again.

With it taken away: `after_round` kept nothing from earlier builds. The error was gone in the build after the fix.

With it back: the old error stayed in the build after the fix, and in the one after that.

## Why

A developer who fixes what a check refused gets a green build, and never deletes `.sharp/` by hand.

## Goal

None.

## Current state

An error of a before-analysis hook stays until `.sharp/` is deleted.

## Solution

The errors of the before-analysis hooks are kept in a list of their own. A build that runs the hooks replaces the whole list. A build that runs none, because nothing they read changed, prints the list again.

## User's perspective

A build after an edit prints the errors a build from an empty `.sharp/` prints. Nothing else changes: a check is written and registered as today, and a build costs what it costs today.

## UX

The developer's check refuses `app/Shop/Orders.sharp`. They change `Audience.Owner` to `Audience.Member` and run `sharp build`. It prints "No issues found."

`UX.md`: none. No section changes.

## Architecture

```text title="what one build after an edit does with the errors of the checks"
IncrementalAnalysisService
├── run_analyzer_selective
│   ├── before-analysis hooks, over the whole program   <- returned apart from the others
│   └── after-analysis hooks and worker reducers, over this build's files
├── before_issues        replaced whole when the hooks run   <- new, the before-analysis errors
└── lifecycle_issues     merged by after_round               <- holds only the others
```

`before_issues` is stored in `.sharp/` beside `lifecycle_issues`. A build where nothing the hooks read has changed starts no extension host, so the list has to outlive that build. The first build does the same as a build after an edit. A changed host starts a new analysis, as `hosts_key` does today.

The after-analysis hooks still get the before-analysis errors in their project result.

1. **One Precedent?** Roslyn, as `Precedent.md` names it: an analyzer that reads the whole compilation runs again for each new compilation, and its new diagnostics replace its old ones.
2. **For the whole Module?** Yes.
3. **What does the work need?** The errors the before-analysis hooks gave the last time they ran. They are stored once, in `before_issues`.
4. **Does today's Architecture support it?** Yes. Each kind of error already has its own list in the stored state, and these were put in the list of another kind.
5. **One simple call?** Yes. No call changes.

It adds no work to a build: the hooks run when they run today.

Refused:

- `after_round` keeping nothing: an after-analysis hook gets only the files a build analyzed, so its errors on the other files would vanish.
- `codebase_issues`, which every build empties: a build that starts no host would lose an error that still holds.
- A mark on each error that names its kind of hook: the merge would then filter what the build already returns apart.

## sharp, `sharp/mago`

### Capabilities

```diff
  - A developer can install PHP# with one command.
  - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
  - A PHP# developer can set the web server in sharp.toml.
  - A PHP# developer can set the extension hosts in sharp.toml.
  - A PHP# developer can write checks of their own, which run in every build.
  - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
  - A PHP# developer can move a composer.json project to a sharp.toml, once.
  - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
  - A PHP# developer can pin each package's version in composer.lock.
  - A PHP# developer can install a project's packages.
  - A PHP# developer can require a package and install it.
  - A PHP# developer can use any Composer repository.
  - A PHP# developer can run Composer plugins and scripts.
  - A PHP# developer can set which package versions are stable enough.
  - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
  - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
  - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
  - A PHP# developer can choose the registries and their order, and pin a package to one of them.
  - A PHP# developer can limit the version of a package the project doesn't list.
  - A PHP# developer can force the version of a package, whatever another package asks for.
  - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
  - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
  - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
  - A PHP# developer can remove and update a package.
  - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
  - A PHP# developer can see why a package is installed.
  - A PHP# developer can keep a registry's login outside the project.
  - A PHP# developer can keep several projects in one repository under one sharp.lock.
  - A PHP# developer can build, test, format and restore all of them at once.
  - A PHP# developer can use one project of a workspace from another.
  - A PHP# developer can write a library, whose public classes need no user in its own project.
  - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
  - A PHP# developer can run every command from any folder inside a project.
  - A PHP# developer can split sharp.toml across several files.
  - A PHP# developer can check a project.
  - A PHP# developer can see the line of code each error is about.
  - A PHP# developer can state what a method or a constructor takes.
  - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
  - A PHP# developer can have a project's laws proven.
  - A PHP# developer can compile a project.
  - A PHP# developer can have a project checked and compiled again after each save.
  - A PHP# developer can format a project.
  - A PHP# developer can apply a project's fixes.
  - A PHP# developer can publish a project with only what the runtime reads.
  - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
  - A PHP# developer can push that image to a registry with the login Docker already keeps.
  - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
  - A PHP# developer can publish one image for several processor types.
  - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
  - A PHP# developer can convert PHP files into PHP# files.
  - A PHP# developer can move a class into another namespace.
  - A PHP# developer can move every class of a namespace into another namespace.
  - A PHP# developer can build a project and run it.
  - A PHP# developer can choose the URL a web project listens on.
  - A PHP# developer can run the last build without building again.
  - A PHP# developer can run a lone file with no project around it.
  - A PHP# developer can keep a project running and restart it when a file changes.
  - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
  - A PHP# developer can run all of a project's tests.
  - A PHP# developer can test an app against a real database or server.
  - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
  - A PHP# developer can run a list's map or filter on every core.
  - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
  - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
  - A PHP# developer can set a task's folder and its environment variables.
  - A PHP# developer can run any installed package's program in a task, test-only packages included.
  - A PHP# developer can skip a task when nothing it reads or writes changed.
  - A PHP# developer can list the project's tasks with their descriptions.
  - A PHP# developer can add an empty migration.
  - A PHP# developer can apply a project's pending migrations.
  - A PHP# developer can print a key for the key ring SHARP_KEYS.
  - A PHP# developer can see a file's syntax tree.
  - A developer can write a highlighter from what each word of a file is.
  - A PHP# developer can see a file's outline.
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
```

### Precedent

As today: no line of `Precedent.md` changes.

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

As today: the engine, the standard library, Composer and Lean.

## Related work

`docs/designs/a-check-names-the-app` decides that a check reads the app and never runs it. It does not touch how long an error is kept.

## Overlaps

None.

## Plan

1. The test of check 1, red.
2. `run_analyzer_selective` returns the before-analysis errors apart, and its three callers replace `before_issues` with them when the hooks ran.

## Verification

1. A test builds a project whose before-analysis hook reports one class, fixes the class, and builds again. The second build prints what a build from an empty `.sharp/` prints, with none of the hook's errors. Today it prints the old one.
2. The same test makes the hook report something else on the same class. The build prints the new error once and the old one not at all.
3. The same test builds twice more with no edit while an error stands. Each build still prints it once.
4. `external_analyzer_lifecycle_is_exact_across_workers_and_incremental_runs` passes unchanged, so the errors of the other hooks are kept as today.

## Done when

- The error is gone in the build after the fix, with `.sharp/` kept: check 1.
- No old error stands beside a new one: check 2.
- An error that still holds is still printed: check 3.

## Revisions

- Revision 2: the errors get a list of their own. In `codebase_issues`, as revision 1 had it, an error that still holds was gone after a build that starts no host.
- Revision 1: first version.

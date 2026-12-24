# A project that installs PHP# with Composer builds

## Request

None of his posts asks for this. A Capability users lost: "A PHP# developer can check a project."

## Related requests

None on this check. A project's own packages move from Composer to `sharp.toml`, as `docs/designs/composer-leaves` says. Until that ships, this is how a Composer project gets `sharp`.

## Problem

A developer adds `heyjordanparker/mago-sharp` to `require-dev`, as `sharp/README.md` says, and runs `vendor/bin/sharp build`. The build refuses every use of the standard library. The largest project got 9,908 of these errors on unchanged code, and a new project of two files gets three. It can't build until the package moves to `require`, which puts the checker in the production image.

### Cause

The check refuses a class whose file lies in the folder of a development package. The package downloads `sharp` into its own folder, `composer/bin/<platform>/`, and the standard library ships beside `sharp`. So the library's files lie in a development package's folder, and the check takes them for that package's code.

With it taken away: I moved the downloaded folder out of `vendor/` and ran the same `sharp build` from there. It printed "No issues found."

With it back: I moved the folder back and built again. The three errors returned.

The installation guide hides it. It tells a project with `.sharp` files to require the package without `--dev`, while `sharp/README.md` says `require-dev`.

Our own test misses it, because it installs the library with Composer and runs a `sharp` that lies outside the project.

## Why

A developer can take a new version of PHP# and change nothing.

## Goal

None.

## Current state

The build prints `production-uses-dev-package` at each `Console`, `Clock` or `ExitCode`.

## Solution

The standard library belongs to the `sharp` that runs, wherever that lies. No package owns it.

## User's perspective

The project builds with the checker under `require-dev`, and a production install leaves the checker out. A production file that uses phpunit is refused as before.

## UX

The developer runs `vendor/bin/sharp build` and reads "No issues found."

`UX.md`: none.

## Architecture

```text title="who a class belongs to, asked for each class a production file names"
sharp build
└── CodebaseMetadata::dev_package(user, declared_in)
    ├── is declared_in a file of the standard library?   <- new, asked first: then no package
    └── does it lie in a development package's folder?    <- as today
```

`CodebaseMetadata::is_standard_library_file` already answers the first question for the other checks.

1. **One Precedent?** rustc's sysroot: the standard library is the running compiler's own, and no dependency's.
2. **For the whole Module?** Yes.
3. **What does the work need?** Whose file it is. The codebase stores that once.
4. **Does today's Architecture support it?** Yes. One check asked the folder and left out the stored fact.
5. **One simple call?** Yes, `dev_package` stays the one call.

A build compares one more file id for each class it looks up, which adds no wait a person can measure.

## sharp, `sharp/mago`

### Capabilities

```diff
  - A developer can install PHP# with one command.
  - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
  - A PHP# developer can set the web server in sharp.toml.
  - A PHP# developer can set the extension hosts in sharp.toml.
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
  - A PHP# developer can write checks of their own, which run in every build.
  - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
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

`docs/designs/composer-leaves` removes the Composer install later.

## Overlaps

None.

## Plan

1. `dev_package` answers none for a file of the standard library. The project builds.
2. The installation guide, in its three languages, says what `sharp/README.md` says: every project requires the package with `--dev`, the build stage runs `sharp publish`, and `composer install --no-dev` then drops the package.

## Verification

1. A test in `sharp/mago/crates/codex` or the analyzer's: a production file uses a class of the standard library whose folder lies in a development package's folder, and gets no error. It is red today.
2. The existing tests that refuse a class of a development package stay green.

## Done when

- A new project with the release `sharp` of the CI run inside `vendor/heyjordanparker/mago-sharp/composer/bin/<platform>/`, the package under `packages-dev` in `composer.lock`, and `Console` used in `app/Commands.sharp`: `sharp build` prints "No issues found." It prints 3 errors on 0.24.154.
- The README and the installation guide name `require-dev` as the one place for the package.

## Revisions

2. The installation guide says the same as the README.
1. First version.

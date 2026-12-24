# A save on a large project takes 0.25 seconds, 5 billion instructions and under 100 MB

## Request

The language owner, 12-24, on a save of a large project, PHP# beside Rust:

> Instructions          │ 8.7 billion   │ 60.5 billion │
> aim for 5
>
> Memory                │ 817 MB        │ 1,101 MB     │
> aim for under 100mb
>
> Time                  │ 1.08 s        │ 9.1 s        │
> aim for 0.25s

- **"aim for 5" and "aim for 0.25s":** a save asks only the questions its edit can change, and walks the project's folders once.
- **"aim for under 100mb":** a declaration is read from disk only when a question needs it.

On 12-23:

> it should all take less than .3 seconds for FULL coverage of any issue & instant feedback if the agent messed up something

- **"FULL coverage of any issue":** a save prints the same errors a first build prints.

## Related requests

The language owner, 12-12, on a check of every file after each save:

> yes, this shoudl be incremental. if it's not it's abug.

On 12-11:

> we should run the minimal set of instructions in the fastest possible way to get the correct result, not be cute about it

So this design adds no cache. The first build works everything out, and has its own design.

He also set a limit of 800 MB for `.sharp/`, which holds 647 MB on the frozen project.

> make sure we're testing the typical path not some edge case

So the benchmark's edit changes to one inside a method.

## Problem

An agent waits for the compiler after each edit. On the frozen project, which has 5,853 checked files, a save takes 1.08 s on 0.24.154.

That is the cheapest edit there is, an empty line at the end of a file. An edit inside a file moves the lines below it, and costs twice as much. Both were measured on a build of 0.24.154 with symbols:

- at the end of a file: 9.3 billion instructions, 859 MB
- above a method: 19.5 to 21.3 billion instructions, 1,173 to 1,188 MB

## Why

When the answer comes at once, an agent asks after every edit, and fixes a mistake while it is one line old.

## Goal

"Absurdly fast compilation, laws, and checking".

## Current state

A save analyzes only the files its edit reaches. Around that it works on the whole project:

1. It walks the folders for the compile, the list of PHP extensions and the checks. A build with nothing to do takes 0.72 s.
2. It reads over 100 MB of stored answers to use a few of them. An empty project's save holds 172 MB, because it reads every declaration of PHP and of the standard library.
3. It keeps what every method can do as one answer, which holds the line of each call. When a line moves, it works all of it out again.
4. It asks each file whether the edit changed something it reads.

## Solution

Each answer belongs to one declaration or one file and holds no line number. It is stored with the hash of each answer it read, so a save works it out again only when one of those changed, and reads no other.

## User's perspective

An edit anywhere in a file costs the same, and a larger project adds only the time to list its files. The errors stay the same, and the developer gives up nothing.

## UX

`sharp build` prints what it prints today, within 0.25 s. `UX.md`: none.

## Architecture

```text title="sharp build after an edit"
sharp build
├── walk the folders once                  <- was once for each reader
├── read the changed files
├── compare what they declare              <- without line numbers
├── find who names a changed declaration   <- was a question to every file
├── ask again, for those files and methods
│   ├── a file's errors
│   ├── what a method can do               <- each of these three
│   ├── who uses a class or a member          was one answer
│   ├── what a law reaches                    for the project
│   └── a file's compiled code
│       └── the same answer as before: stop here
├── print every error of the project       <- reads only the files that have one
└── write the answers that changed         <- was the whole record
```

```text title=".sharp/, the parts that change"
.sharp/
├── analysis-objects/       <- stays the one store, each object named by its content
│   ├── one object per file <- gains the file's part of the project-wide answers, and its compiled key
│   ├── names               <- new: each declaration, with its file
│   ├── named-by            <- new: each declaration, with the files that name it
│   ├── effects             <- deleted, 45 MB
│   ├── effect-summaries    <- deleted, 65 MB, now in each file's object
│   └── references, reach   <- deleted, 6 MB
├── inputs.json             <- becomes inputs.bin, which a save reads in place
└── compiled.bin            <- deleted, 7 MB
```

**Methods that call each other in a circle are worked out together**, as today. No circle in the frozen project holds more than 17 of its 25,341 bodies.

**One type reads every declaration**, of PHP, the standard library and the project, when it is first asked for. `LibraryCodex` already reads each library method this way.

### The five questions

1. **One Precedent?** Yes, rust-analyzer's salsa. It stops where an answer comes out the same, and holds that "typing inside a function's body never invalidates global derived data". One deviation: PHP# holds its answers on disk, because no process may stay alive.
2. **Does it hold for the whole Module?** Yes, once the three project-wide answers are gone.
3. **What does the work need?** The changed text, the declarations before it, and who names what changed.
4. **Does today's Architecture support that?** No. The service holds the project as one value, so it reads everything first. That value goes.
5. **One simple call?** Yes. A caller asks for an answer by its declaration, and the store reads it or works it out.

### Limits

| Part of a save | Seconds | Memory |
| --- | --- | --- |
| PHP and the standard library, as on an empty project | 0.05 | 50 MB |
| Walking the folders and finding what changed | 0.08 | 15 MB |
| The questions the edit reaches | 0.07 | 30 MB |
| Writing | 0.05 | none |

These are limits, and no measurements. Each push measures its own part, and a miss sends the design back. Reading the status of all 20,497 folders and 3,969 recorded files took 0.06 s.

### Decisions

`docs/decisions/104`, "An answer holds no position":

> An answer another file reads names a place by its declaration and the distance from its start, never by a line. Almost every edit moves lines. Only the printing of an error works out a line. Correcting stored lines after an edit was refused, because every reader would have to know which were corrected.

`docs/decisions/105`, "An answer belongs to one declaration or one file":

> The compiler stores no answer for the whole project. A rule about the whole project, such as an unused class, is asked of each class through the files that name it. One answer for the project was refused, because a save reads and writes it whole for one line, and so was a process that stays alive to hold it, because every checkout would keep one.

## sharp, `sharp/mago`

### Capabilities

No line changes.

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

```diff
- - What a save works out again: rust-analyzer's salsa. Each answer is worked out once per change and shared, and installed packages are durable inputs, checked again only when the installed set changes.
+ - What a save works out again: rust-analyzer's salsa. Each answer belongs to one declaration or one file, holds no line number, and is worked out once per change. Installed packages are durable inputs, checked again only when the installed set changes.
```

### API

No line changes.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which proves a project's laws on every build.

## Related work

- The accepted design "A check reads the app and never runs it" is built first, because it ends the second copy of every answer.

## Overlaps

- The one walk owns the list of files, which three readers claim.
- `inputs.bin` owns whether a file changed, which `compiled.bin` also claims.

## Plan

Each push keeps every error and compiled file the same.

1. `benchmark/speed.php` adds a statement inside a method, the edit a developer makes.
2. No answer holds a line, and what a method can do is its own answer. Every edit costs what one at a file's end does.
3. The folders are walked once, and `inputs.bin` replaces `inputs.json`. Every build is faster.
4. Declarations are read when asked for. A save on an empty project holds under 50 MB.
5. `named-by` answers who uses a declaration and what a law reaches, and a save asks only the files it lists. All three limits hold.

## Verification

1. **The same errors:** a test edits a generated project of 3,000 classes 200 times: a body, a signature, a parent, a moved line, a renamed and a deleted class, a law, and an effect three calls away. After each save, the errors and compiled files are byte for byte those of a first build.
2. **Only what the edit reaches:** the service counts its work for tests. A moved line asks nothing about another file. A changed body asks about its callers and stops at an equal answer.
3. **A circle:** two methods that call each other lose an effect once its line goes.
4. **A stopped or damaged build:** the next one keeps what was finished and works out the rest.

## Done when

`php benchmark/speed.php <sharp> --project <the frozen project> --edit <file>`, on the `sharp` the CI run built, before the last push, prints these for a statement added inside a method, once in a file few others name and once in the most used class:

1. at most 0.25 s, the median of 5, with the load beside it
2. at most 5 billion instructions
3. a peak under 100 MB

A first build takes no longer than on the commit before this work, and `.sharp/` stays under 800 MB. The three limits fail today.

## Revisions

1. First version.

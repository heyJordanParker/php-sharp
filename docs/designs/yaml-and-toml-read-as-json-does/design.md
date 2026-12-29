# A PHP# program reads and writes YAML and TOML as it does JSON

## Request

> also post a post to the php-sharp board reporting the lack of yaml support (12-29)

> I want this unblocked fast. (12-29)

> we also seem to use toml files but not have a toml parser. that's also odd (12-29)

> review this & make sure there's nothing bespoke; question until you can verify that those are clean, precedented, and the plan moves our internal use to them & issues no duplication (12-29)

## Related requests

> make the CORRECT way the ONLY way

> I WANT RAW SPEED

## Problem

`rulebook`, rewritten in PHP#, keeps its 22 pattern rules in `.yml` files and reads them with a key reader of its own, because `Sharp.Encoding` holds no `Yaml`. Every PHP# project has a `sharp.toml`, and no PHP# program can read it, because the library holds no `Toml` either.

## Why

A developer reads a config file in one typed line and gets errors that name the line, as with JSON today.

## Goal

The language owner's goal of a standard library no project works around.

## Current state

`Json.parse<T>` reads the text into a value tree with the Rust function `Internal.jsonDecode`, and gives it to `Internal.parseAs`, which builds `T` by its `parse`. `Json.encode` writes the fields that `parse` reads, the stored form `typeof(T).encode` gives. `sharp` reads and writes `sharp.lock`, a YAML file, with `serde_norway`, a YAML 1.1 parser built on libyaml, and `sharp.toml` with `toml` and `toml_edit`.

## Root cause

The library was built format by format, and JSON came first: its value tree, its typed mapping and its writer's mark, `EncodedAsJson`, carry JSON's name, so no second format had a place to join.

## Solution

Copy serde's data model whole: one value tree, one typed mapping and one stored form, and each format only a reader and a writer of the tree. `Yaml` and `Toml` join `Json` that way, each through one Rust crate, and `sharp` reads its own YAML with the same parser.

## Ways

| Wanted | A: serde's model, one crate per format | B: parsers written in PHP# |
| --- | --- | --- |
| One typed mapping for every format | yes | yes |
| YAML 1.2, so `no` stays text | yes | yes |
| One YAML parser in PHP# and in `sharp` | yes | no |
| No parser of our own to keep | yes | no |

B gives PHP# parsers of its own, and `sharp` would still read `sharp.lock` with another in Rust. A wins.

## User's perspective

A developer writes `Yaml.parse<RuleSet>($text)` or `Toml.parse<Project>($text)` and gets a `RuleSet`, or a `ParseError` that names the line, the column and the field. `Yaml.encode($rules)` and `Toml.encode($project)` write text that `parse` reads back to the same value.

## UX

```php
$rules = Yaml.parse<RuleSet>($text);   // Result<RuleSet, ParseError>
$project = Toml.parse<Project>($text);
$text = Toml.encode($project);
```

```text
4:9: severity: expected one of error, warning, got 'loud'
```

- A YAML document with a second document after it is a `ParseError` at the second `---`.
- A YAML key that is a list or a map is a `ParseError` at the key. A whole-number key reads as an `int` key, as in a `Map<int, T>`.
- A YAML tag outside YAML 1.2's core schema, such as `!!binary`, is a `ParseError` at the tag.
- A TOML date or time reads as its RFC 3339 text, so a `DateTime` field parses it as it parses JSON's.
- `Toml.encode` of a null field leaves the key out, which reads back as null. Its argument is a class, a struct or a `Map`, so `Toml.encode(5)` is a type error.

### Breadboard

none

## Architecture

`Sharp.Encoding.Yaml` and `Sharp.Encoding.Toml` each hold `parse<T>` and `encode`, written as `Json`'s are. `Internal.yamlDecode` and `Internal.tomlDecode` give `Internal.parseAs` the same tree `Internal.jsonDecode` gives, with each node's line and column for the error. `Internal.yamlEncode` writes the stored form with `serde-saphyr`'s serializer, and `Internal.tomlEncode` with `toml`'s, so PHP# writes no YAML or TOML of its own. The mark `EncodedAsJson` becomes `Encoded`, on all three `encode`s, with the same check. The two crates come in the native build alone, on the branch that removes PHP's engine, because no PHP engine runs a PHP# program once it lands.

`toml_edit` stays in `sharp`: `sharp add` changes `sharp.toml` and keeps its comments and order, which no value tree holds. `sharp/bin/build-mago` keeps its `sed` read of `.cargo/config.toml`, because it runs before any `sharp` exists. `rulebook`'s reader belongs to its own project, which moves to `Yaml.parse` once this ships.

## The standard library, `sharp/composer/library`

### Capabilities

- new: A PHP# developer can read a YAML file into a typed value.
- new: A PHP# developer can write a typed value as YAML.
- new: A PHP# developer can read a TOML file into a typed value.
- new: A PHP# developer can write a typed value as TOML.

### Precedent

serde's data model, one tree and one mapping for every format, which `Json` now copies whole.

### API

- new: `Yaml.parse<T>(string)` and `Toml.parse<T>(string)`, each `Result<T, ParseError>`.
- new: `Yaml.encode(value)` and `Toml.encode(value)`, each `string`.
- changed: <del>`EncodedAsJson`</del> <ins>`Encoded`</ins>, the mark of a parameter that is written as its stored form.

### Depends on

- new: the runtime's `yaml` and `toml` functions.

## The native runtime, `sharp/runtime`

### Capabilities

- None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.

Unchanged.

### Precedent

Swift's runtime. Unchanged.

### API

- changed: PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`. <ins>Beside them, `yaml` and `toml` read text into the tree `json` reads, with each node's line and column, and write that tree as text.</ins>
- unchanged: PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- unchanged: The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
- unchanged: What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
- unchanged: The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- unchanged: What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- unchanged: The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
- unchanged: A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.

### Depends on

- new: `saphyr-parser`, the YAML 1.2 parser of the saphyr project.
- new: `serde-saphyr`, the serde serializer on `saphyr-parser`, which `sharp` already builds with for `sharp.lock`.
- new: `toml`, the crate `sharp` already builds with, from the same workspace.
- unchanged: everything else the Module lists.

## sharp, `sharp/mago`

### Capabilities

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
- A PHP# developer can list a package for one platform alone.
- A PHP# developer can choose the registries and their order, and pin a package to one of them.
- A PHP# developer can limit the version of a package the project doesn't list.
- A PHP# developer can force the version of a package, whatever another package asks for.
- A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
- A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
- A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
- A PHP# developer can remove and update a package.
- A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
- A PHP# developer can see why a package is installed.
- A PHP# developer can use a JavaScript or TypeScript package from npm in a page. (not built)
- A PHP# developer can show a React, Svelte or Vue component from npm in a page. (not built)
- A PHP# developer can show a component of their own React, Svelte or Vue folder in a page. (not built)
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
- A PHP# developer can trust that a program that builds holds no mistake the compiler knows of.
- A PHP# developer can state what a method or a constructor takes.
- A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
- A PHP# developer can have a project's laws proven.
- A PHP# developer can see the smallest value tried that breaks a law. (not built)
- A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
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
- A PHP# developer can rename a declaration and every use of it.
- A PHP# developer can move a class into another namespace.
- A PHP# developer can move every class of a namespace into another namespace.
- A PHP# developer can build a project and run it.
- A PHP# developer can choose the URL a web project listens on.
- A PHP# developer can run the last build without building again.
- A PHP# developer can run a lone file with no project around it.
- A PHP# developer can keep a project running and restart it when a file changes.
- A PHP# developer can run the tests an edit can reach, and see how many it skipped.
- A PHP# developer can have the tests an edit can reach run again after each save, or only checked and compiled.
- A PHP# developer can run all of a project's tests.
- A PHP# developer can see each failed test with its place, both values and what it printed.
- A PHP# developer can have a test that never ends stopped, failed and named.
- A PHP# developer can test an app against a real database or server.
- A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
- A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
- A PHP# developer can make an outside service fail in a test. (not built)
- A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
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
- A PHP# developer can read how a part of the language works, with no network.
- A PHP# developer can see which part of the guide explains a build error.
- A PHP# developer can see a file's syntax tree.
- A developer can write a highlighter from what each word of a file is.
- A PHP# developer can see a file's outline.
- A PHP# developer can see what a declaration is, by its name, and every use of it.
- A PHP# developer can draw a machine's graph.
- A PHP# developer can check the effects a project declares against what its tests ran.
- A PHP# developer can inspect the configured extensions.
- A PHP# developer can list the files sharp processes.
- A PHP# developer can get shell completions.

Unchanged.

### Precedent

pixi, whose lock file is YAML. Unchanged.

### API

- The commands `sharp --help` lists.
  `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.

Unchanged: `sharp.lock` keeps its form.

### Depends on

- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.
- new: `sharp.lock` is read and written with <del>`serde_norway`</del> <ins>`serde-saphyr`</ins>, serde on the same `saphyr-parser`, so PHP# holds one YAML parser.

## Related work

Decisions: none.
Designs: none.
Other projects: `rulebook` moves its rules to `Yaml.parse<T>` in a thread of its own.

## Overlaps

none

## Verification

In `sharp/bin/native-program` and `sharp check`:

- `Yaml.parse<T>` and `Toml.parse<T>` read each valid file of yaml-test-suite and toml-test that a typed value holds, and refuse each invalid one at its line and column.
- `no`, `on` and `yes` in YAML read as text.
- Each format's `encode` of a value reads back `==` to it, for a struct, a family, a `Map<int, T>`, a `DateTime` and a null field.
- The UX's errors, one by one.
- `Toml.encode(5)` and a `Map` key with no text are compile errors.
- Every `sharp.lock` in the repository's tests reads and writes the same bytes as with `serde_norway`.

## Done when

- Verification passes on the Mac test host and on Linux.
- `rulebook`'s 22 rules read with `Yaml.parse<T>`.
- `Yaml.parse<T>` and `Toml.parse<T>` of 1 MB take at most twice the instructions of `Json.parse<T>` of the same data, counted with callgrind.

## Revisions

- 1: serde's data model, `saphyr-parser` and `toml` behind the library, `sharp.lock` on the same parser.
- 2: `Yaml.encode` writes with `serde-saphyr`, `Toml.encode` with `toml`.

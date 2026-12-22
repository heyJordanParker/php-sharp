# Composer leaves PHP#

The thread is #th_mxoecvugml7a.

## Problem

PHP# installs packages in two ways and reads two project formats. A project with a `composer.json` still runs Composer, a PHP program, so every archive and image carries it, and Composer needs a PHP engine to run.

The projects that must move first can't. `sharp init` refuses even a new Laravel app, because Laravel keeps PHP classes in `database/` beside `app/`. Moved by hand, the app is refused for a missing `Database\Factories\UserFactory`. I ran both on 0.24.125 with Laravel 13.

Two projects of ours run on PHP# with a `composer.json`, and both use Laravel.

Source: the language owner ruled in #th_dljnuvv3gz2s-2sibpj that support for Composer isn't kept, and wrote on 2026-12-22, in #th_fgvsf6d2h76s-3i51:
> Get them going

## sharp

`sharp/mago`, and the plugin in `sharp/composer`, which goes. The standard library's source stays in that folder.

### Capabilities

```diff
- - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
- - A PHP# developer can pin each package's version in composer.lock.
- - A PHP# developer can use any Composer repository.
- - A PHP# developer can run Composer plugins and scripts.
- - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
+ - A PHP# developer can require a PHP extension in sharp.toml.
+ - A PHP# developer can pin the PHP# release a project builds with in sharp.toml.
```

- Any registry that serves Composer's index still works, through `channels`.
- The release pin exists today, in `composer.lock`. It would go with that file.
- "Can move a composer.json project to a sharp.toml, once" stays for good.

### Precedent

```diff
+ - The project file, its lock, and moving another tool's project to it: pixi.
```

`requires-sharp` is its `requires-pixi`, and `sharp init` is its `pixi init --import`, the one command that reads the other format.

### API changes

```toml
[workspace]
name = "acme/shop"
namespace = "App"
requires-sharp = "0.24.130"

[dependencies]
"ext-redis" = "*"
"laravel/framework" = "^13.17"
"acme/shop-database" = { path = "database" }
```

**`requires-sharp`** takes a version or a range, and refuses any other release as the pin in `composer.lock` does today. Without it a project builds with any release.

**An `ext-` entry** asks for a PHP extension. The build loads it, and refuses the project when PHP# doesn't hold it. What a package asks for loads the same way. Today a `sharp.toml` project loads neither.

**A `path` entry is copied again by each build,** when its files changed. Today only `restore` copies it.

**`sharp init` moves these:**

| In `composer.json` | Where it goes |
| --- | --- |
| `name`, `version`, `app/`'s namespace, `extra.sharp` | as today |
| `type: library` | `library = true` |
| `require`, `require-dev`, `ext-*` | `[dependencies]`, `[feature.test.dependencies]`, locked at `composer.lock`'s versions |
| `repositories` | `channels`, or the entry's `git`, `path` or `url` |
| `autoload` entries inside `app/` or `tests/` whose namespace follows the folder | nothing, since the project's shape covers them |
| `autoload` entries in any other top folder, `classmap`, `files` and excludes too | one package for that folder: a `composer.json` in it with those entries, and a `path` entry |
| the pin in `composer.lock` | `requires-sharp`, at the release that runs `init` |
| `exclude-from-classmap` inside `app/` or `tests/` | `exclude` |
| `php`, `config`, the plugin | nothing |

**It names every other key it leaves out,** `scripts` among them, and says what to write instead. An `autoload` entry inside `app/` or `tests/` that breaks the shape stops it before it changes anything, and the error names the folder and its namespace.

**It then deletes** `composer.json`, `composer.lock` and `vendor/`. In a project with `laravel/framework`, `composer.json` stays with `app/`'s `autoload` entry and `extra`, because Laravel reads both from it. That file is Laravel's, and `sharp` doesn't use it.

A new Laravel app ends with two small `composer.json` files: Laravel's, and the one in `database/`.

### Depends on

```diff
- - Composer, libexec/sharp/composer.phar, which resolves and installs packages.
```

## Overlaps

#th_iug4hw2ah46k is built first. It adds `library = true` and the copy each build makes of a workspace neighbor, which this gives every `path` entry. It also keeps a service with packages in its `composer.json` working as today, and task 2 ends that.

## UX changes

```diff
  ## Move a composer.json project to sharp.toml
- Sees: `sharp init` prints "Moved composer.json's project settings to sharp.toml.", and exits 0.
- Goes to: the project with its sharp.toml.
+ Sees: `sharp init` prints "Moved composer.json to sharp.toml: 28 packages, 1 folder.", then each thing it left
+   out and what to write instead, and exits 0.
+ Goes to: `sharp restore`.
```

"Install the packages" and "Add a package" each lose their sentence about Composer's progress.

```text
error: composer.json lists packages, and PHP# no longer reads them there.
  Run `sharp init` to move them to sharp.toml.
```

## Architecture

1. **One Precedent:** pixi, for the file and for moving to it.
2. **Each Module's Precedent still holds.** .NET still names the commands.
3. **From first principles** a project needs one file that says what it is, and one program that installs its packages.
4. **Today's Architecture supports it.** `sharp restore` installs without Composer since 0.24.112.

A package's own `composer.json` is still read, since Packagist's packages describe themselves in it. `sharp restore` still writes `vendor/composer/`, where PHP packages read `InstalledVersions`.

**The work is two tasks:**

1. **Everything can move, and nothing is removed.** `sharp init`, `ext-`, `requires-sharp`, and the copy of a `path` entry. A `composer.json` beside `sharp.toml` may hold `autoload` and `extra`. One that lists packages works as today. `sharp format` writes a `mago.toml`'s settings to `sharp.toml`, and no longer to a new `composer.json`.
2. **Composer goes,** in one release:
   - every reader in #th_mxoecvugml7a-3k93pj, except `sharp init` and the check behind the error above
   - every carrier in #th_mxoecvugml7a-3k99pj: `composer.phar`, the plugin, and its release job
   - our own CI, benchmarks and scripts move to `sharp restore`

**Task 2 waits for one production project.** Its first step is a move to the newest release, which is work of its own: on the frozen project that alone gives 1,745 errors. Once task 1 is released, its orchestrator gets a task for both.

**The two packages stay on Packagist** at their last version, so an older project still installs.

**Rejected:**

- A `sharp.toml` key for each other source folder, which brings back the layouts the one project shape ended.
- Moving `database/`'s classes into `app/`. Laravel looks for factories in `Database\Factories`.
- Converting `scripts`, `conflict`, `replace` and `provide`, for two projects that move once.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Laravel | `init`, `restore`, `build` on a new Laravel 13 app | no edit by hand, and it builds |
| Its commands | add a command that makes a `User` factory, then `php artisan` runs it | it prints `Database\Factories\UserFactory` |
| An edit | change the factory, then `sharp build` | the new code runs, with no `restore` |
| The frozen project | the same three commands, on one release before and after the move | every error that differs is explained, and none is a missing class |
| Versions | each package before and after | the same |
| Packages in `composer.json`, after task 1 | `restore` beside a `sharp.toml` | installs as today |
| Extensions | a package that asks for `ext-redis` | the build lists `redis` |
| `requires-sharp` | another release than the one running | the refusal of today |
| `mago.toml` | `sharp format` beside a `sharp.toml` | no `composer.json` appears |
| A project not moved, after task 2 | `restore` and `build` | the error above |
| Our CI, after task 2 | a full run | green, with no `composer` command |

A hand-made move of a new Laravel app passes the first two today on 0.24.125, except for one wrong password error, #th_67bggubtxeu5.

## Done when

1. `sharp init && sharp restore && sharp build` passes on a new Laravel app, and `php artisan` runs its own command.
2. No archive or image holds `composer.phar`, and `sharp init` is the only command that takes anything from a project's `composer.json` or `composer.lock`.
3. Each check above gives its expected result.

## Revisions

- 1: the first.
- 2: one package for `database/`, a smaller `init`, and a new Laravel app as the main check.

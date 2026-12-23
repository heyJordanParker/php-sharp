# Composer leaves PHP#

The thread is #th_mxoecvugml7a.

## Problem

PHP# installs packages in two ways and reads two project formats. A project with a `composer.json` still runs Composer, a PHP program, so every archive and image carries it, and Composer needs a PHP engine to run.

The projects that must move first can't. `sharp init` refuses even a new Laravel app, because Laravel keeps PHP classes in `database/` beside `app/`. I ran it on 0.24.125 with Laravel 13.

Two of our projects run on PHP# with a `composer.json`, both with Laravel. The production one has its extension host's PHP# code in `tools/`, lists folders that are gone or hold no class, and has `Tests\Lib` in `tests/lib`. `sharp init` refuses that too.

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
- The release pin exists today, in `composer.lock`, and would go with it.
- "Can move a composer.json project to a sharp.toml, once" stays.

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

**`requires-sharp`** takes a version or a range, and refuses any other release as the pin in `composer.lock` does today.

**An `ext-` entry** asks for a PHP extension. The build loads it, or refuses the project when PHP# doesn't hold it. What a package asks for loads the same way. Today neither loads.

**A `path` folder inside the project is used where it is.** So `php artisan db:seed` runs an edited seeder at once, and finds one that `make:seeder` just wrote, as today. The build reads its classes there. It holds plain PHP only: section 35 of the spec still refuses a PHP# file outside `app/` and `tests/`.

**A workspace neighbor, or a `path` folder outside the project, is copied again by each build,** when its files changed. Today only `restore` copies it.

**`sharp init` moves these:**

| In `composer.json` | Where it goes |
| --- | --- |
| `name`, `version`, `app/`'s namespace, `extra.sharp` | as today |
| `type: library` | `library = true` |
| `require`, `require-dev`, `ext-*` | `[dependencies]`, `[feature.test.dependencies]`, locked at `composer.lock`'s versions |
| `repositories` | `channels`, or the entry's `git`, `path` or `url` |
| PHP# files outside `app/` and `tests/`, an extension host's too | into `app/`, with the host's `file`, as `sharp format` does today. Their namespace follows the folder, in every file that names it: `Database.Factories` becomes `App.Database.Factories`. For one Laravel finds by name, it prints what to write |
| `autoload` entries inside `app/` or `tests/` | nothing: the build maps each class there, PHP# or plain PHP, by its declared name, whatever its folder's letter case |
| `autoload` and `classmap` entries whose folder is gone or holds no class | nothing, and it names them |
| any other top folder's `autoload`, `classmap`, `files` and excludes | one package: a `composer.json` in that folder with those entries, and a `path` entry |
| the pin in `composer.lock` | `requires-sharp`, at the release that runs `init` |
| `exclude-from-classmap` | `exclude`, at the path its folder moved to |
| `php`, `config`, the plugin | nothing |

**A use from the project's plain PHP counts,** as section 5 of the spec says, in any folder but `vendor/`, `exclude` and the test folders. So `bootstrap/providers.php` keeps the provider it names in use.

**It names every other key it leaves out,** as `scripts`, and what to write instead.

**It then deletes** `composer.json`, `composer.lock` and `vendor/`. With `laravel/framework`, `composer.json` stays with `app/`'s `autoload` entry and `extra`, which only Laravel reads.

A new Laravel app ends with two small `composer.json` files: Laravel's, and the one in `database/`. Our production project ends with Laravel's alone.

### Depends on

```diff
- - Composer, libexec/sharp/composer.phar, which resolves and installs packages.
```

## Overlaps

#th_iug4hw2ah46k is built first. It adds `library = true` and the copy each build makes. Task 2 ends its support for a service with packages in `composer.json`.

## UX changes

The `UX.md` lines on Composer's progress go.

```diff
  ## Move a composer.json project to sharp.toml
- Sees: `sharp init` prints "Moved composer.json's project settings to sharp.toml.", and exits 0.
- Goes to: the project with its sharp.toml.
+ Sees: `sharp init` prints "Moved composer.json to sharp.toml: 28 packages, 1 folder.", then each thing it left
+   out and what to write instead, and exits 0.
+ Goes to: `sharp restore`.
```

```text
error: composer.json lists packages, and PHP# no longer reads them there.
  Run `sharp init` to move them to sharp.toml.
```

## Architecture

1. **One Precedent:** pixi, for the file and for moving to it.
2. **Each Module's Precedent still holds.** .NET still names the commands.
3. **From first principles** a project needs one file and one installer.
4. **Today's Architecture supports it.** `sharp restore` installs without Composer since 0.24.112.

A package's own `composer.json` is still read, since Packagist's packages describe themselves in it. `sharp restore` still writes `vendor/composer/`, where PHP packages read `InstalledVersions`.

**The work is two tasks:**

1. **Everything can move, and nothing is removed.** `sharp init`, `ext-`, `requires-sharp`, both kinds of `path` folder, and plain PHP in the class map. A `composer.json` beside `sharp.toml` may hold `autoload` and `extra`. One that lists packages works as today. `sharp format` moves `mago.toml`'s settings to `sharp.toml`.
2. **Composer goes,** in one release:
   - every reader in #th_mxoecvugml7a-3k93pj, except `sharp init` and the check behind the error above
   - every carrier in #th_mxoecvugml7a-3k99pj: `composer.phar`, the plugin, and its release job
   - our own CI, benchmarks and scripts move to `sharp restore`

**Task 2 follows task 1 on master,** once the frozen project passes its check below. A project names the release it runs, so one not yet moved keeps Composer until it upgrades. The production project gets a task to move once task 1 is released.

**The two packages stay on Packagist** for older projects.

**Rejected:**

- A `sharp.toml` key for each source folder, which brings back many layouts.
- Moving `database/`'s classes into `app/`. Laravel looks for factories in `Database\Factories`.
- Copying a project's folder into `vendor/`, where an edited seeder runs old code until a build.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Laravel | `init`, `restore`, `build` on a new Laravel 13 app | no edit by hand, and it builds |
| Its commands | `php artisan` runs an added command that makes a `User` factory | it prints the factory's class |
| An edit | change a factory, then `php artisan`, with no build | the new code runs |
| A new class | `php artisan make:seeder`, then `db:seed --class` with it | it runs, with no build |
| The production shape | the three commands on a test project with a host in `tools/`, its samples in an excluded `fixtures/`, a gone `database/factories`, a `bootstrap/` classmap with no class, and PHP#, plain PHP and TypeScript in `tests/lib` for `Tests\Lib`, on Linux too | it builds, its tests and host's rule run, no sample is compiled, `tests/lib` stays, and one `composer.json` is left |
| The frozen project | the three commands, on one release before and after the move | `init` finishes. Each build error that differs is explained, none a missing class |
| Versions | each package before and after | the same |
| Packages in `composer.json`, after task 1 | `restore` beside a `sharp.toml` | installs as today |
| Extensions | a package that asks for `ext-redis` | the build lists `redis` |
| `requires-sharp` | another release | the refusal of today |
| `mago.toml` | `sharp format` | no `composer.json` appears |
| A project not moved, after task 2 | `restore` and `build` | the error above |
| Our CI, after task 2 | a full run | green, with no `composer` command |

**What I ran on 0.24.125, by hand:**

- A new Laravel app with `database/` copied builds, except for one wrong password error, #th_67bggubtxeu5.
- With `database/` used where it is, PHP finds an edited factory and a new seeder with no build.
- `sharp format` moves a host from `tools/mago` to `app/Mago`, with its namespace and `file`.
- The build maps `Tests.Lib.Money` to `tests/lib/Money.sharp`. A plain PHP class beside it loads once the map names it.
- `exclude` keeps a broken sample in `app/Mago/fixtures` out of the build.

## Done when

1. `sharp init && sharp restore && sharp build` passes with no edit by hand on a new Laravel app and on the production shape, and `php artisan` runs the app's own command.
2. No archive or image holds `composer.phar`, and `sharp init` is the only command that takes anything from a project's `composer.json` or `composer.lock`.
3. Each check above gives its expected result.

## Revisions

- 1: first.
- 2: one package for `database/`, a smaller `init`.
- 3: a project's folder is used where it is, and the production shape moves.
- 4: excludes follow a moved folder, and the class map holds plain PHP.
- 5: task 2 waits for no production project.
- 6: a moved file's namespace follows its folder, and `bootstrap/` counts as a use.

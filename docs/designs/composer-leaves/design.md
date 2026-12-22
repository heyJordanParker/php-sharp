# Composer leaves PHP#

The thread is #th_mxoecvugml7a.

## Problem

PHP# installs packages in two ways and reads two project formats. A project with a `composer.json` still runs Composer, a PHP program, so every archive and image carries it, and Composer needs a PHP engine to run.

The projects that must move first can't. On 0.24.125 `sharp init` stopped twice on a copy of a production project, and a person then wrote 28 packages by hand (#th_mxoecvugml7a-3k8vpj). A Laravel project that has moved can't run its own commands: without a `composer.json`, Laravel throws `Unable to detect application namespace.`, and with one, `sharp` refuses the project. I ran both on 0.24.125 with Laravel 13.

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
- "Can move a composer.json project to a sharp.toml, once" stays, and will hold for every project below.

### Precedent

Pixi, as today. `requires-sharp` is its `requires-pixi`, and moving a project copies `pixi init --import`.

### API changes

```toml
[workspace]
name = "acme/shop"
namespace = "Acme.Shop"
requires-sharp = "0.24.130"

[dependencies]
"ext-redis" = "*"
"acme/legacy" = { path = "legacy", editable = true }
```

**`requires-sharp`** takes a version or a range, and refuses any other release as the pin in `composer.lock` does today. Without it a project builds with any release.

**An `ext-` entry** asks for a PHP extension. The build loads it, and refuses the project when PHP# doesn't hold it. What a package asks for loads the same way. Today a `sharp.toml` project loads neither.

**`composer.json` beside `sharp.toml` is a file of the app's own,** which `sharp` neither reads nor refuses. Laravel reads its `autoload` and `extra`.

**`sharp init` moves the whole project:**

| In the project | Where it goes |
| --- | --- |
| `name`, `version`, `app/`'s namespace, `extra.sharp` | as today |
| `require`, `require-dev`, `ext-*` | `[dependencies]`, `[feature.test.dependencies]`, locked at `composer.lock`'s versions |
| `repositories` | `channels`, or the entry's `git`, `path` or `url` |
| `minimum-stability` | `prerelease-mode` |
| `scripts` | `[tasks]`. The ones Composer ran by itself are printed, since no task does |
| another `autoload` folder of PHP | a folder package: a `composer.json` in it, and an `editable` entry |
| another `autoload-dev` folder | the same, in `[feature.test.dependencies]` |
| `mago.toml` | `sharp.toml`, where a key still exists |
| the pin in `composer.lock` | `requires-sharp`, at the release that runs `init` |
| `heyjordanparker/php-sharp-composer`, `php`, `config` | nothing |
| `conflict`, `replace`, `provide`, `bin` | nothing, and `init` names each |

It then deletes `composer.lock` and `vendor/`. It deletes `composer.json` too, unless the project uses `laravel/framework`, where it leaves `autoload` and `extra`. On a project that is half moved, as 0.24.111 made them, it finishes the move. It changes nothing when it stops with an error.

### Depends on

```diff
- - Composer: installs a project that has a composer.json.
```

## Overlaps

#th_iug4hw2ah46k reads a folder package's `sharp.toml`, and picks a command's project by `sharp.toml` or `composer.json`. Task 2 leaves only `sharp.toml` there.

## UX changes

```diff
  ## Move a composer.json project to sharp.toml
- Sees: `sharp init` prints "Moved composer.json's project settings to sharp.toml.", and exits 0.
- Goes to: the project with its sharp.toml.
+ Sees: `sharp init` prints "Moved composer.json to sharp.toml: 28 packages, 4 tasks, 2 folders.", then each thing
+   it left out and why, and exits 0.
+ Goes to: `sharp restore`.
```

```text
error: this project lists its packages in composer.json, which PHP# no longer reads.
  Run `sharp init` to move it to sharp.toml.
```

## Architecture

1. **One Precedent:** pixi, for the file and for moving to it.
2. **Each Module's Precedent still holds.**
3. **From first principles** a project needs one file that says what it is, and one program that installs its packages.
4. **Today's Architecture supports it.** `sharp restore` installs without Composer since 0.24.112.

A package's own `composer.json` inside `vendor/` is still read, since Packagist's packages describe themselves in it. `sharp restore` still writes `vendor/composer/`, where PHP packages read `InstalledVersions`.

**The work is two tasks:**

1. **Everything moves.** `sharp init`, `ext-`, `requires-sharp`, and `composer.json` left alone. `sharp format` stops writing a `composer.json` when it finds a `mago.toml`. Nothing is removed.
2. **Composer goes,** in one release, after a production project has restored and run from `sharp.toml`:
   - every reader of a project's `composer.json`, `composer.lock` and `config.vendor-dir`, listed in #th_mxoecvugml7a-3k93pj
   - `composer.phar` in the archives and images, the plugin, and the two Packagist packages' release job, listed in #th_mxoecvugml7a-3k99pj
   - our own CI, benchmarks and scripts move to `sharp restore`

**The two packages stay on Packagist** at their last version, so an older project still installs. No package there depends on `php-sharp-composer`.

**Rejected:** a `sharp.toml` key for each other source folder, which brings back the layouts the one project shape ended. Writing a `composer.json` for Laravel on each restore, a second copy of settings that nobody edits.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| The move | `sharp init`, `restore`, `build` and `test` on the frozen project, on its newest release | no edit by hand, and the same errors as before the move |
| Versions | compare each package before and after | the same version of each |
| A half-moved project | `init` on a web project made by 0.24.111 | it restores, builds and passes its test |
| Laravel | move a new Laravel app with one command of its own, then `php artisan list` | the command is listed |
| Extensions | a package that asks for `ext-redis` | the build lists `redis` |
| `requires-sharp` | another release than the one running | the refusal of today |
| `mago.toml` | `sharp format` beside a `sharp.toml` | no `composer.json` appears |
| No Composer | search the archives and images for `composer.phar` | none |
| A project not moved | any command | the error above |
| Our CI | a full run | green, with no `composer` command |

## Done when

1. `sharp init && sharp restore && sharp build` on the frozen project needs no edit by hand.
2. `php artisan list` shows a moved Laravel project's own commands.
3. No archive or image holds `composer.phar`, and no command reads a project's `composer.json` or `composer.lock`.
4. Each check above gives its expected result.

## Revisions

- 1: the first.

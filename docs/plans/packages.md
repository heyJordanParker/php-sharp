# `sharp` resolves and installs a project's packages itself, from sharp.toml

The thread is #th_dljnuvv3gz2s. The runs behind the facts are in #th_dljnuvv3gz2s-2qz0pj.

Requirements:
- A new project has every package feature of a modern manager, in one file. Root: #th_dljnuvv3gz2s-2o19pj.
- Nothing is shaped by composer.json or carried over from it. Root: #th_dljnuvv3gz2s-2q80pj.
- One table and one lock hold packages of every language. Root: #th_fgvsf6d2h76s-9gi.
- No PHP program runs to install a package. Root: the approved removal of PHP, #th_ika7yk3twbiz.

## Modules

`sharp/mago`, the `sharp` command, with the Module files of #th_ojtr4s2eiyav. Overlaps: none.

## Capability changes

```diff title="sharp/mago/Capabilities.md, Projects and packages"
+ - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
+ - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
+ - A PHP# developer can choose the registries and their order, and pin a package to one of them.
+ - A PHP# developer can limit the version of a package the project doesn't list.
+ - A PHP# developer can force the version of a package, whatever another package asks for.
+ - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
+ - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
+ - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
+ - A PHP# developer can remove and update a package.
+ - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
+ - A PHP# developer can see why a package is installed.
+ - A PHP# developer can keep a registry's login outside the project.
```

A project with a composer.json keeps today's lines and today's behavior.

## UX changes

```toml title="sharp.toml"
[workspace]
name = "acme/shop"
version = "1.2.0"
namespace = "Acme.Shop"
channels = ["packagist", "https://repo.acme.com"]    # packagist
channel-priority = "strict"                          # strict, flexible or disabled
exclude-newer = "7d"                                 # off
prerelease-mode = "if-necessary-or-explicit"         # pixi's five values and its default
solve-strategy = "highest"                           # highest, lowest or lowest-direct

[dependencies]
"nesbot/carbon" = "^3.8"
"acme/billing" = { version = "^2.1", channel = "https://repo.acme.com" }
"acme/fork" = { git = "https://github.com/acme/fork", branch = "main" }    # or tag, rev; subdirectory
"acme/shared" = { path = "../shared", editable = true }
"acme/theme" = { url = "https://acme.com/theme-1.0.zip" }

[feature.test.dependencies]
"acme/testing" = "^2.0"

[constraints]
"guzzlehttp/guzzle" = ">=7.4"

[dependency-overrides]
"psr/log" = "3.0.2"

[advisories]
ignore = ["CVE-2026-1234"]
```

```text
$ sharp add package nesbot/carbon            $ sharp list package --outdated
Added nesbot/carbon ^3.8 to sharp.toml.      Package         Locked   Allowed   Newest
Installed 5 packages.                        psr/log         3.0.2    3.0.2     3.1.0

$ sharp why psr/log                          $ sharp auth login https://repo.acme.com
acme/shop > monolog/monolog 3.14.0           Token:
  > psr/log ^2.0 || ^3.0                     Saved the login for repo.acme.com.
```

`sharp remove package <name>`, `sharp update [<name>]`, `sharp list package --vulnerable`, and `--feature <name>` on add and remove. `sharp new` writes no composer.json.

`sharp restore` works at any moment, as `pixi install` does:

| sharp.lock | `sharp restore` | `sharp restore --locked` | `sharp restore --frozen` |
| --- | --- | --- | --- |
| missing, as in a new project | resolves, writes it, installs | stops | stops |
| older than sharp.toml's tables | resolves what changed and keeps every other version, writes it, installs | stops | installs it as it is |
| current | installs from it, and resolves nothing | the same | the same |

```text
$ sharp new web shop && cd shop && sharp restore
Locked 1 package in sharp.lock.
Installed 1 package.
```

The Dockerfile and CI lines PHP# writes use `--locked`, so a build never ships versions no one committed.

```text
error: no version of psr/log fits:
  acme/shop asks for ^1.1
  monolog/monolog 3.14.0 asks for ^2.0 || ^3.0
  Change one, or force a version in [dependency-overrides].
error: psr/log 3.0.2 does not match sharp.lock. Its files changed since they were locked.
error: sharp.toml's dependencies changed since sharp.lock was written. Run `sharp restore`, and commit sharp.lock.
error: this project has no sharp.lock. Run `sharp restore`, and commit it.
error: "acme/fork" names both git and path. A package has one source.
error: https://repo.acme.com gives no release dates, so exclude-newer can't hold there.
  Write it as { channel = "https://repo.acme.com", exclude-newer = false }.
error: this project lists packages in both sharp.toml and composer.json. Keep one.
```

## Architecture

**Precedent: pixi,** v0.87.0, for the file, its values, the lock and the solver. Where pixi has no such thing: An `h1:` hash covers a package's files, since a GitHub zip's bytes change. cargo-deny's table ignores an advisory. The commands are `add package`, `list package` and `why`, as `sharp add package` does today.

```text
sharp/mago
├── crates/packages/              new Module: everything about packages, called by the commands
│   ├── version.rs                a version and a range, as Packagist writes them
│   ├── source.rs                 a registry, git, a folder, an archive: versions, needs, files
│   ├── solve.rs                  picks the versions, with resolvo
│   ├── lock.rs                   sharp.lock
│   └── install.rs                fetches to the cache, checks h1, fills vendor/
├── crates/database/src/project.rs    edit: reads the tables above
└── src/commands/                 edit: restore, add; new: remove, update, list, why, auth
```

- **Solver: resolvo,** which pixi uses. `[constraints]` is its own `constrains`, and the modes, overrides and pins are choices its caller makes. pubgrub has no field for a constraint.
- **Packagist is read as a registry,** through its published protocol: package files with release dates, private registries' packages.json, and its vulnerability list. At most 10 requests at once, as it asks.
- **What a package declares is honored:** what it requires, replaces, provides and conflicts with, since laravel/framework replaces 30-odd packages. Engine and extension requirements are met by the install's own engine.
- **vendor/ keeps its layout,** since packages read it as they run: installed.json, installed.php, `InstalledVersions` and the autoload maps, with every autoload form packages use, and vendor/bin. The build reads the same files as today, and nothing in it changes.
- **A package runs no code on install.** Composer plugins aren't loaded.
- **Which resolver takes an entry.** Its channel's kind, or the manifest inside its git, folder or archive source. Today every channel serves PHP packages. When another language is approved, its registry is one more channel kind and `source.rs` gains its reader: `"serde" = { version = "1", channel = "crates.io" }`.

```yaml title="sharp.lock"
version: 1
environments:
  default: {packages: [composer: psr/log]}
packages:
- composer: psr/log                 # the key names the kind of package, as pixi.lock's conda and pypi do
  version: 3.0.2
  url: https://api.github.com/repos/php-fig/log/zipball/f16e1d5
  h1: h1:5aqjPnrUzFGFGOZS90NZGMg+8DT6NZtTcx4QUB621oI=
```

- **A project with a composer.json** and no [dependencies] restores through the bundled Composer, as today. That path is not touched, and it goes with the engine.

**Rejected:** Composer run on a generated composer.json, as in rounds 3 and 4. It has no form for an override, for `flexible`, or for pixi's prerelease default. In the run above it refused a beta that only another beta needed.

**Done when**, each run before the push to `master`, on the `sharp` its CI run built:
1. For the web template, laravel/framework and symfony/ai-bundle, `sharp update` picks Composer 2.11.4's versions, and each difference is explained by a rule above.
2. The Laravel app of that set boots and serves a request, and its package discovery finds its packages.
3. Every line of the sharp.toml above has a test that fails when the line has no effect.
4. A restore from sharp.lock works with the network off, in a fresh clone, and refuses a package whose cached file changed.
5. Each command and refusal prints its text. Each cell of the restore table is a run, the new project first.
6. A login to a password-protected registry installs from it, and neither sharp.toml nor sharp.lock holds it.
7. A restore costs no more wall time than Composer's from its lock, cold and warm, both posted.
8. A project with a composer.json restores and builds as before.

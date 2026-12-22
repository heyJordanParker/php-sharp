# PHP# Packages, the registry PHP# libraries are published to

The thread is #th_7ldjwyf7jj5j.

## Problem

A developer who writes a PHP# library has nowhere to publish it. `sharp` reads Packagist, which lists a package only by its `composer.json`, and a PHP# project has a `sharp.toml`. So a library is shared by copying its folder or by its git address, with no versions to pick from. No one has published a PHP# library yet.

Source: the language owner approved the registry with `sharp push` and `sharp yank` in 6649fe37-77t, and wrote on 2026-12-22, in #th_fgvsf6d2h76s-3i51:
> Get them going

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can publish a library to PHP# Packages, from their machine or from GitHub Actions.
+ - A PHP# developer can hide a version of their library from new installs.
+ - A PHP# developer can install a PHP# library by its name.
```

The other lines stay.

### Precedent

```diff
+ - The registry and its commands: crates.io and Cargo. Versions never change, yank hides one, a static index
+   on file storage, and publishing from GitHub Actions with no stored token.
```

Deviations:

- **The index has Packagist's form,** not crates.io's. `sharp` already reads that form, and a second reader would do the same work.
- **A name belongs to a GitHub owner,** where a crate's belongs to whoever took it first. PHP names are already `vendor/name`.

### API changes

```toml
[workspace]
name = "acme/http"
version = "1.2.0"
namespace = "Acme.Http"
library = true
```

```text
sharp push [--dry-run]           publishes the project in this folder
sharp yank <version> [--undo]    hides that version of this project, or shows it again
sharp auth login php-sharp       signs in with GitHub, once for each machine
```

**`channels`** gets the name `php-sharp`, for `https://packages.phpsharp.dev`. A project that writes no `channels` gets `["php-sharp", "packagist"]`. One that writes them keeps what it wrote.

**`sharp push`** builds the project first, and refuses:

- a project without `library = true` or `version`
- files git has not committed
- a folder or git dependency with no version. `{ path = "../billing", version = "^1.2" }` builds from the folder here, and asks for the version once published, as in Cargo.
- a version that exists, or an archive over 10 MB, crates.io's limit

The archive holds the files git tracks, without `tests/`.

### Depends on

```diff
+ - PHP# Packages: what `sharp push` and `sharp yank` send, over HTTPS.
```

## PHP# Packages

New, `sharp/registry`, a PHP# web app. Its four Module files are written with it.

### Capabilities

```diff
+ - A PHP# developer can publish a version of a library that never changes afterwards.
+ - A GitHub owner's name is theirs: nobody else can publish under it.
+ - The owner of the registry can remove a version that harms its users.
```

### Precedent

crates.io, whole: a program that accepts a push, and files that readers fetch without it.

### API changes

```text
PUT    /packages/<vendor>/<name>/<version>         the archive
PUT    /packages/<vendor>/<name>/<version>/yank    hides it
DELETE /packages/<vendor>/<name>/<version>/yank    shows it again
```

Each takes a GitHub token as Bearer. An error is problem+json, as every PHP# app's is.

### Depends on

GitHub's API, a Cloudflare R2 bucket, and two Packagist libraries: `firebase/php-jwt` checks a GitHub Actions token, and `async-aws/s3` writes to R2.

## Overlaps

#th_iug4hw2ah46k builds `library = true` and reads a package's own `sharp.toml`. This starts after it.

## UX changes

```diff
+ ## Publish a library
+ Sees: `sharp push` prints "Published acme/http 1.2.0 to packages.phpsharp.dev." and the line that installs it,
+   `sharp add package acme/http`, and exits 0. `--dry-run` lists the files and publishes nothing.
+ Goes to: a version anyone can install.
+ ## Sign in to publish
+ Sees: `sharp auth login php-sharp` prints a code and opens github.com/login/device. Once entered, it prints
+   "Signed in as ana.", and exits 0.
+ Goes to: `sharp push`.
```

```text
error: you can't publish acme/http. It is published from github.com/acme/http, and ana can't push there.
```

```text
error: acme/http 1.2.0 is already published, and a version never changes. Raise `version` in sharp.toml.
```

## Architecture

1. **One Precedent:** crates.io.
2. **Each Module's Precedent still holds.** `sharp auth` keeps the login, as for every registry.
3. **From first principles** it needs each version's archive, a list of versions with their dependencies, and who may add to it.
4. **Today's Architecture supports it.** `Registry` in `packages/src/source.rs` reads this index with three additions, below.

**What storage holds,** and nothing else does. There is no database.

```text
packages.json                              where each file is, and the name of every package
p2/acme/http.json                          every version: dependencies, archive, hash, whether it is yanked
archives/acme/http/<sha256>.zip            never changes
owners/acme.json                           the GitHub owner's id, not public
```

**Reading never touches the program,** so installs keep working while it is down. `sharp` gets three additions:

- It asks for a package only when `packages.json` lists it in `available-packages`, Composer's own field. So a project that uses only Packagist makes one more request, not one for each package.
- A version marked `yanked` is picked only when the lock already has it.
- It refuses an archive whose SHA-256 is not the index's.

**A push** is written in this order: the archive, then the package's file, then `packages.json`. One that stops halfway shows nothing, and pushing again finishes it. The program runs on one machine and writes one push at a time, so two pushes never overwrite each other.

**Who may push:**

- **From GitHub Actions,** the workflow's identity token names the repository, its id and its owner's id. The program checks GitHub's signature and that the token was made for `packages.phpsharp.dev`.
- **From a machine,** the GitHub token has no scope, so it reads only what is public. The program asks GitHub whether it was issued to `sharp`, so another app's token is refused, and whether its user can push to the repository.
- **The first push of `acme/http`** must come from a public repository that GitHub's `acme` owns. It ties the package to that repository's id, and `acme` to that owner's id. So whoever registers a deleted GitHub name later gets none of its packages.
- **A package moves to another repository** when an admin of the first one pushes from the second.
- **A name Packagist lists** can be pushed only from the repository Packagist names for it. So nobody can put code in front of a PHP package that projects already use.

**Hosting** needs the language owner's yes:

| Part | Where | Cost a month |
| --- | --- | --- |
| The files | Cloudflare R2, at `packages.phpsharp.dev` | free to 10 GB and 10 million reads, then $0.0185 a GB |
| The program | a Hetzner `cx23`, at `push.phpsharp.dev`, in the account the business already has | €5.49 before tax |

It also needs phpsharp.dev's DNS moved from Porkbun to Cloudflare, since R2 serves a domain only from there, and a GitHub OAuth app for sign-in. A release of PHP# builds the program's image and starts it on that machine.

**Rejected:** the files on the program's own disk, since installs would stop when it does. A git repository as the index, which every reader clones, and which Cargo left for that reason. A token of our own for each user, which is one more secret to leak.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Pushing | push from a machine and from GitHub Actions, then install by name in a new project | it builds and runs |
| Rights | push as a user without access, with another app's token, from a fork, and with an expired token | four refusals, and storage unchanged |
| Names | push `monolog/monolog` from another repository | refused, naming the repository |
| Versions | push 1.2.0 twice, with changed files | the error above, and the same archive |
| Yank | yank 1.2.0, restore a lock that has it, then lock a new project | the first gets 1.2.0, the second doesn't |
| A stopped push | stop the program after each write, then push again | nothing shown until the push ends, then all of it |
| Two pushes | two packages at once, 50 times | both listed every time |
| The program down | stop it, then restore | the packages install |
| Speed | restore a project that uses only Packagist, with an empty cache, median of 5 | at most one more request, and no slower than the release before by 5% |

## Done when

1. A library in a public GitHub repository is published with `sharp push`, and a new project runs with it after `sharp add package`.
2. `sharp yank` hides a version from a new lock, and a lock that has it still restores.
3. Each check above gives its expected result against packages.phpsharp.dev.

## Revisions

- 1: the first.

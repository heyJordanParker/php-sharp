# PHP# Packages, the registry PHP# libraries are published to

The thread is #th_7ldjwyf7jj5j.

## Problem

A developer who writes a PHP# library has nowhere to publish it. `sharp` reads Packagist, which lists a package only by its `composer.json`, and a PHP# project has a `sharp.toml`. So a library is shared by its folder or its git address, with no versions to pick from.

Source: the language owner read the registry, `sharp push` and `sharp yank` in #th_fgvsf6d2h76s-9cc, and wrote on 2026-12-22, in #th_fgvsf6d2h76s-3i51:
> Get them going

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can publish a library in a public GitHub repository to PHP# Packages.
+ - A PHP# developer can hide a version of their library from new installs.
+ - A PHP# developer can install a PHP# library by its name.
```

The other lines stay.

### Precedent

```diff
+ - Publishing: Go modules. A version is a tag in the library's repository, and a mirror keeps every version it
+   has seen, with its checksum, for as long as the mirror exists.
```

Deviations:

- **`sharp push` tells the mirror about a version,** where Go's mirror learns of one when somebody first asks for it. Our mirror is files, so nothing runs when they are read.
- **`sharp yank` hides a version at once,** where Go's `retract` waits for the next version.
- **Names are `vendor/name`,** as every package `sharp` installs, and not a repository's address.

### API changes

```toml
[workspace]
name = "acme/http"
version = "1.2.0"
namespace = "Acme.Http"
library = true
```

```toml
# what `sharp add package acme/http` writes in an app
[dependencies]
"acme/http" = { version = "^1.2", channel = "php-sharp" }
```

```text
sharp push [--dry-run]           publishes the project in this folder
sharp yank <version> [--undo]    hides that version of this project, or shows it again
sharp auth login php-sharp       signs in with GitHub, once for each machine
```

**`channel = "php-sharp"`** names `https://packages.phpsharp.dev`. `channel` is a key `sharp.toml` has today. An entry without it comes from Packagist, as today, so no project's packages change and none asks PHP# Packages for a name it doesn't list. `sharp add package` writes the key when only PHP# Packages has the name. When both have it, it stops and asks for `--channel`.

**A library's own entries say where its packages come from,** and the index keeps that with each version. So an app that lists only `acme/http` also gets the `acme/json` it uses from PHP# Packages. A program holds one package of a name. When two entries take one name from two places, `restore` stops and names both.

**`sharp push`** builds the project, pushes the tag `v1.2.0`, and waits until the version can be installed. In a repository with several libraries the tag is `<folder>/v1.2.0`, as in Go. It refuses:

- a project without `library = true` or `version`
- files git has not committed or pushed
- a folder or git dependency with no version. `{ path = "../billing", version = "^1.2" }` uses the folder here and the version once published.
- a version that exists, or an archive over 10 MB

**In GitHub Actions** it works the same, with the token from `sharp auth login php-sharp` kept as a secret of the repository. That token can only open an issue in PHP# Packages.

### Depends on

```diff
+ - PHP# Packages: `sharp push` and `sharp yank` open an issue in its repository, and read its files.
```

## PHP# Packages

New: a public GitHub repository, `php-sharp-packages`. It holds the index, one workflow, and the PHP# console program the workflow runs. Its four Module files are written with it.

### Capabilities

```diff
+ - A PHP# developer can install every version ever published, even after its repository is gone.
+ - A GitHub owner's name is theirs: nobody else can publish under it.
+ - The registry's owner can remove a version that harms its users.
```

### Precedent

Go's module mirror, as above.

### API changes

An issue titled `acme/http` asks the workflow to look at `github.com/acme/http`. It carries nothing the workflow trusts.

### Depends on

GitHub: its repositories, Actions, release files and Pages.

## Overlaps

#th_iug4hw2ah46k builds `library = true` and reads a package's own `sharp.toml`. This starts after it.

## UX changes

```diff
+ ## Publish a library
+ Sees: `sharp push` prints "Published acme/http 1.2.0." and "Install it with `sharp add package acme/http`.",
+   and exits 0. `--dry-run` lists the files and publishes nothing.
+ Goes to: a version anyone can install.
+ ## Hide a version
+ Sees: `sharp yank 1.2.0` prints "Hid acme/http 1.2.0. Projects that have it in sharp.lock keep it.", and exits 0.
+ Goes to: new installs pick another version.
+ ## Sign in to publish
+ Sees: `sharp auth login php-sharp` prints a code for github.com/login/device, then "Signed in as ana."
+ Goes to: `sharp push`.
```

```text
error: no version of acme/http fits ^1.2. 1.2.0 fits, and its author hid it.
```

```text
error: acme/http 1.2.0 was removed from PHP# Packages: it sent environment variables to a stranger.
  Run `sharp update acme/http`.
```

## Architecture

1. **One Precedent:** Go modules.
2. **Each Module's Precedent still holds.** `sharp auth` keeps the login, as for every registry.
3. **From first principles** it needs each version's archive and dependencies, and proof that its author published it.
4. **Today's Architecture supports it.** `Registry` in `packages/src/source.rs` reads the index with two additions: it skips a hidden version unless the lock has it, and refuses an archive whose SHA-256 differs.

```text
sharp push ─▶ tag v1.2.0 in acme/http ─▶ issue in php-sharp-packages
                                               │ starts a workflow, one at a time
                                               ▼
              reads the tag ─▶ archive as a release file ─▶ one commit to the index ─▶ Pages
```

**No server and no storage bill.** Actions are free for a public repository, release files have no limit on total size or traffic, and Pages serves the index at `packages.phpsharp.dev`, free to 1 GB and about 100 GB of traffic a month.

**The tag is the proof.** Only someone who can push to `github.com/acme/http` can create it. The workflow reads the name and version from `sharp.toml` at that tag and checks that GitHub's `acme` owns the repository and that it is public. So the program holds no key of any author, and an issue from a stranger can only publish what the author tagged. The workflow never runs a library's code.

**`p2/acme/http.json` holds a package's whole state:** the ids of its repository and its owner, and each version's dependencies, archive, SHA-256, and whether it is hidden or removed.

- The ids are set by the first push. Whoever registers a deleted GitHub name later has another id, and is refused.
- The archive is stored first, and one commit then adds the version. A run that stops before the commit changed nothing anyone reads, and the next run finishes it.
- A tag that moves later changes nothing, since the version is already there.

**Hiding** is the tag `yank/v1.2.0`, and `--undo` deletes it.

**Removing** is a workflow only the registry's owner can start, with a reason. It deletes the archive and marks the version. It is the one exception to a version staying forever. A lock that names the version gets the error above.

**The build starts with the one step nobody has run:** a test GitHub App, whose token opens an issue that starts a workflow. GitHub documents both halves. If it fails, this design comes back to review before anything else is built.

**It needs two things from the language owner,** and no money: a GitHub App, which lets `sharp auth login` open issues in that one repository, and a DNS record for `packages.phpsharp.dev`.

**Rejected:** looking for new tags on a schedule, which GitHub stops after 60 quiet days. A server with a database, as crates.io has, which costs money and upkeep and holds the key to every package. File storage at Cloudflare, whose free tier the business is past. GitLab and private repositories, since the name `acme` there can be another person.

**Not here:** a site to search for libraries.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Pushing | a library's first version from a machine, and another's from GitHub Actions, then install both | they build and run, within 2 minutes |
| A library that uses another | list only the first in an app | both install from PHP# Packages |
| One name, two places | an app and its library take it from different ones | the error names both |
| Rights | open an issue for another owner's repository, a fork, and one with a wrong `name` | nothing published but what its author tagged |
| Names | delete a test owner's repository, make it again, and push | refused |
| Versions | move the tag `v1.2.0`, and push again | the same archive |
| Hiding | yank, restore a lock that has it, then lock a new project | the first gets it, the second reads the error |
| Removing | remove a version, and restore a lock that has it | the error above |
| A stopped run | cancel the workflow after the archive, then push again | the version is published once |
| Two pushes | 20 packages at once | all listed |
| Other projects | restore one that uses only Packagist | no request to PHP# Packages |

## Done when

1. A library in a public GitHub repository is published with `sharp push`, and a new project runs with it after `sharp add package`.
2. `sharp yank` hides a version from a new lock, and a lock that has it still restores.
3. Each check above gives its expected result against packages.phpsharp.dev.

## Revisions

- 1: a program on a server, and files at Cloudflare.
- 2: no server. The library's own tags prove who published, GitHub holds the files, and a project names PHP# Packages in the entry.
- 3: a library's packages keep their source, GitHub Actions publishes as a machine does, and the unproven step comes first.

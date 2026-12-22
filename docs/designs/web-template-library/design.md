# A new web project lists no package for the standard library

The thread is #th_ba33llimj6cv.

## Problem

A developer who installs or updates `sharp` just after a release can't restore a new web project. `sharp new web` lists the standard library as a package at `sharp`'s own version, and that package's tag is pushed minutes after the release is public. On 2026-12-22, in UTC:

| Release | Public | Package's commit | Gap |
| --- | --- | --- | --- |
| 0.24.115 | 11:27:29 | 11:30:36 | 3 min 7 s |
| 0.24.116 | 12:29:20 | 12:33:15 | 3 min 55 s |
| 0.24.117 | 13:10:56 | 13:14:36 | 3 min 40 s |
| 0.24.118 | 13:50:31 | 13:53:26 | 2 min 55 s |

Packagist lists the version some time after that. How many developers meet the gap is unknown. Source: a check of 0.24.108 in #th_onpfmgnxeegr, where `sharp new web` and a restore between the two failed.

The package does nothing in a new project. docs/spec.md says the library ships with `sharp`, and "A copy of the library in `vendor/` is never read". The template kept the line from the time the project's file was composer.json. A new console project lists no package.

## sharp/mago

### Capabilities

none. "A PHP# developer can install a project's packages" works again in those minutes.

### Precedent

The .NET CLI, unchanged. The base class library ships in the SDK, and the project `dotnet new web` writes lists no package for it.

### API changes

none.

### Depends on

none changes. The library already ships beside `sharp`.

## Overlaps

A new web project holds the library's version twice: in `sharp`, and in the line of sharp.toml that no build reads. `sharp` owns it, and the line goes.

## UX changes

none in UX.md. The new project's sharp.toml:

```diff
  [dependencies]
- "heyjordanparker/php-sharp-composer" = "0.24.118"
```

`sharp restore` in it prints "Locked 0 packages in sharp.lock." and "Installed 0 packages."

## Architecture

1. **One Precedent?** Yes, the .NET CLI.
2. **Does it still hold?** Yes. This removes a place where a new project differs from it.
3. **From first principles:** a project needs one library, the one its `sharp` was built with. That is one fact, held by the install.
4. **Does today's Architecture support that?** Yes. The compiler and the runtime read the library beside `sharp`, and only the template disagrees.

```text
sharp/mago/templates/web/sharp.toml    edit: the package's line goes
sharp/mago/src/commands/project.rs     edit: {{version}} goes, once no template names it
sharp/mago/tests/sharp_command.rs      edit: the new project's expected sharp.toml
sharp/bin/test                         edit: check_new_project swaps no package in before its restore
```

Rejected:

- **Publish the package before the release is public.** The release would still race Packagist's index, to deliver a file no build reads.
- **Retry the restore for some minutes.** The developer would wait for the same file.

The package itself stays, for composer.json projects. #th_mxoecvugml7a removes it. A project that lists it keeps it, and restores as today.

## Verification

Run on the published 0.24.118 on macOS, with the line taken out by hand: `sharp restore`, `sharp build` and `sharp publish` exit 0, `sharp run` answers 200, and `sharp add package psr/log` installs one package. `sharp test` passes its one test with no package installed.

- `cargo test -p mago --test sharp_command`: a new web project's sharp.toml lists no package. It fails before the change.
- `sharp/bin/test`, the unit "sharp new web, then sharp test, in an empty folder": passes on the project as written.

## Done when

1. On a build whose version Packagist doesn't have, `sharp new web shop && cd shop && sharp restore && sharp test` exits 0, and neither sharp.toml nor sharp.lock names `heyjordanparker/php-sharp-composer`.
2. `sharp run` in that project serves its page with status 200, on macOS, Linux arm64 and Linux x86_64.
3. A `fix:` commit with its changelog.

## Revisions

1. The first.
2. Done when 1 asks for the case that failed, a version Packagist doesn't have yet. It asked for Packagist out of reach, which nobody hit, and which a new console project fails today too.

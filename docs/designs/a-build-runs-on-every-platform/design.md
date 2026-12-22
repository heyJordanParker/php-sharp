# A build runs on every platform of its release

The thread is #th_5meai77hzcj5.

## Problem

A PHP# developer edits and builds on a Mac while a dev container serves the app from the same folder. Within a second of any `sharp build` on the Mac, every request answers 500, even when the build changed nothing. The app stays down until a build runs inside the container. The container logs:

```text
PHP Fatal error:  app/Web.sharp was compiled for a different PHP# engine. Install the mago-sharp release that matches this engine.
```

Both sides run the same release, so the message sends the developer to fix something that isn't wrong. Measured on the published 0.24.113, with `sharp run` and with `sharp watch`.

A compiled file in `.sharp/` holds two forms of the program: its syntax tree, which is equal on every platform, and the engine's code made from that tree, which only one platform's engine can load. The engine reads the code alone, and refuses the file when another platform wrote it.

Source: the engine lane's run in #th_nwhkpyzn3ntf-2z6zpj, measured again in #th_5meai77hzcj5-3dqtpj.

## sharp

`sharp/mago`, and the engine that reads `.sharp/`, in `ext/sharp`.

### Capabilities

none added, changed or removed. This repairs "A PHP# developer can run the last build without building again", which fails today when the last build ran on another platform.

### Precedent

.NET, which the Module copies for its commands. The compiled file already copies ReadyToRun, as `crates/sharp-bridge/src/unit.rs` says: an assembly holds portable code and, beside it, code for one platform. The .NET runtime uses the platform's code only on that platform, and compiles the portable code anywhere else (`IsNativeMachineFormat` in `src/coreclr/vm/peimagelayout.cpp`). PHP# copied the file and left out that second rule. This work adds it.

```diff
+ - The compiled file: .NET's ReadyToRun. It holds the file's tree, which every platform of a release runs, and the code of the platform that built it.
```

No deviation.

### API changes

```diff
- - .sharp/, the compiled project the runtime reads.
+ - .sharp/, the compiled project the runtime reads, on every platform of the release that built it.
```

`docs/spec.md`, after the three refusals of a `.sharp` file:

```diff
+ A project built on one platform runs on every platform of the same release. An engine that finds another platform's code in a compiled file compiles the file's tree when it loads the file, and opcache keeps the result.
```

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none. The refusal quoted above stops appearing between two platforms of one release. Between two releases it stays, and there its advice is right.

## Architecture

1. **One Precedent?** Yes, ReadyToRun, for the file and for how it is read.
2. **Does it still hold?** Yes. The work removes the one place that departs from it.
3. **From first principles:** the tree is the program, stored once. The code is worked out from the tree and the engine that runs it.
4. **Does today's Architecture support that?** Yes. The tree is in every compiled file of a project, and the engine already compiles it for a preload.

**What the engine asks.** Today it asks one question: did my exact build write this code? It will ask two:

| The code was written by | Today | After |
|---|---|---|
| this engine build | loads the code | loads the code |
| the same engine sources, built for another platform | refuses | compiles the tree |
| other engine sources, such as another release | refuses | refuses |

**How it tells them apart.** The build ID is the commit, any uncommitted change to the engine's sources, and the checksum of the linked Rust library. Between two platforms of one release only the checksum differs. The 16 bytes at the start of the code hash all three together. They will hold two hashes of 8 bytes: the sources, then the library. The file keeps its size and layout. The standard library's code folder stays named by all 16 bytes.

**Where the tree is compiled.** The path a preload takes. For such a file `sharp_stored_script` tells opcache it stores no script, so opcache compiles the file as it compiles any source, through `sharp_compile_file`, and keeps the result in shared memory. The file's revision is its key, which is the same on every platform, so a build that changes nothing leaves what opcache already holds valid. The check opcache runs on each request compiles nothing.

`sharp_extern_holders` also reads the code, for the attributes of a file's `extern` lines. For such a file it takes them from the tree too, by the compile `sharp_parse_externs` already does.

**What it costs.** The first load of each changed file compiles its tree, once per server process group. A console program with no opcache compiles each file it loads, on each run, until a build on its own platform. Turning trees into code is about 5% of a whole build of our largest test project.

**What a build does.** Unchanged. A build still replaces another platform's code with its own.

**Rejected:**

- **A folder of code per platform.** A Mac build can't write Linux code, so the container would still have none after an edit. It also adds 53 MB per platform to our largest test project.
- **The Mac build writing every platform's code.** The code is a dump of the running engine's structures, so writing it needs an engine of that platform.
- **The container building again by itself.** The two sides then replace each other's code on every save.

## Verification

- **Another platform's code, in `Zend/tests/sharp`:** a compiled file whose library hash is changed runs, prints what the untouched file prints, and does so with opcache on, with opcache off, and after a second request. It is refused today.
- **Another release's code:** the same file with its sources hash changed is still refused with today's message. `refusal_damaged.phpt` keeps its case for this.
- **`extern` attributes:** a file with an `extern` line on a class, a method and a function gives the same attributes from its tree as from its code.
- **A build that changes nothing:** the script opcache holds stays, shown by an unchanged count of opcache misses.
- **Two platforms:** the web template built on macOS arm64 is served by the Linux arm64 and the Linux x86_64 image of the same commit.

The served requests per second of an app built on its own platform stay within the noise of the release before.

## Done when

On the published release, with the web template served by the `-dev` image from a folder the Mac also builds, once with `sharp run` and once with `sharp watch`:

1. A `sharp build` on the Mac with nothing changed: every request for the next 30 s answers 200.
2. A `sharp build` on the Mac after an edit: within 5 s of its end requests answer 200 with the edited page, and every request for the next 30 s does.
3. A console project built on the Mac runs in the container with `sharp run --no-build`, and prints what it prints on the Mac.
4. A project built by the release before is still refused, with the message that names the matching release.

## Revisions

1. First version.

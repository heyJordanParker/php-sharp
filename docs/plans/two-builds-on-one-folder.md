# Two builds of one folder don't break each other

The thread is #th_nwhkpyzn3ntf.

## Problem

A developer who builds a project on a Mac while a dev container builds the same folder gets a failed build: `can't rename the file .sharp/objects/tmp_obj_41_2: No such file or directory`. The speed lane hit it on 2 of 2 builds (#th_kpnqzok3juob-2wm3pj).

`sharp build` holds a `flock` on `.sharp/write.lock`, so two builds of one folder take turns. On a folder a Mac shares into a container, the container got that lock while the Mac held it (#th_kpnqzok3juob-2wompj). Both builds then write at once, and two kinds of temporary file have a name the other build can pick too:

- an object or a pack: `tmp_obj_<process id>_<counter>`, and process ids repeat across containers
- a generation's ref: `<number>.lock`, and both builds take the same next number

The first rename moves the file away, and the second finds nothing. Every other file of `.sharp/` already gets a random name.

## Modules

- `sharp/mago`: no change to its Module.md.
  - Capabilities: "A PHP# developer can compile a project".
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

none. The build that failed ends as any build does.

## Precedent

Git, whose object store `.sharp/objects` copies. Git creates each temporary object with `mkstemp` as `tmp_obj_XXXXXX`: a random name, created only when no file has it. No deviation.

## Architecture

```text
sharp/mago/crates/objects
├── Cargo.toml     edit: tempfile moves from the tests' dependencies to the crate's
└── src/lib.rs     edit: Objects::temporary creates tmp_obj_ and a random part, and gives the open file.
                         write_ref takes its temporary file the same way. The WRITES counter goes.
```

- `tempfile` is what `write_by_rename` already uses for every other file of `.sharp/`, with the mode any new file gets, so a server that runs as another user still reads each file.
- Each object's name is the hash of its content, so two builds that write one object write the same bytes.
- Two builds that take one generation number leave the ref of the one that ends last. Its objects are all in the store, so what it names is whole.
- `Batch`'s loop, which skips a name an earlier process left, goes with the counter.

Rejected:

- **A lock that holds across the share.** No file lock does on every shared folder, and a build that waits for a container's would hang when the container stops.
- **The host's name in the file's name.** Two containers of one image can share it.

Left out: `sharp publish`, and a store past Git's `gc.auto`, delete temporary files and objects no generation reaches while they hold the lock. On such a share that could delete a file another build still writes. Nobody has hit it.

## Verification

- `cargo test -p mago-objects`: a test gives two stores of one folder the same process id, and writes 1,000 objects, a pack and a ref from each at once. It fails before the change with today's error.
- On the test host, a build on the Mac and one in a container, on one folder shared into it, started together 20 times after an edit.

## Done when

1. Those 20 pairs of builds all exit 0, on the published release.
2. After each pair, `sharp run --no-build` prints the edited value on both sides.
3. A `fix:` commit with its changelog.

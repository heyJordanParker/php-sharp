# Two builds of one folder don't break each other

The thread is #th_nwhkpyzn3ntf.

## Problem

A developer who builds a project on a Mac while a dev container builds the same folder gets a failed build: `can't rename the file .sharp/objects/tmp_obj_41_2: No such file or directory`. The speed lane hit it on 2 of 2 builds (#th_kpnqzok3juob-2wm3pj).

`sharp build` holds a `flock` on `.sharp/write.lock`, so two builds of one folder take turns. On a folder a Mac shares into a container, the container got that lock while the Mac held it (#th_kpnqzok3juob-2wompj). Both builds then write at once, and two kinds of temporary file have a name the other build can pick too:

- an object or a pack: `tmp_obj_<process id>_<counter>`, and process ids repeat across containers
- a generation's ref: `<number>.lock`, and both builds take the same next number

The first rename moves the file away, and the second finds nothing. Every other file of `.sharp/` already gets a random name.

Names alone don't make two builds safe. The build that ends last would publish, even when it read the project before the last save, and the app would run the older code until the next save. A build also deletes what it didn't write once it has published, which can be a file the other build still needs.

## Modules

- `sharp/mago`: no change to its Module.md.
  - Capabilities: "A PHP# developer can compile a project".
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

none. The build that failed ends as any build does. A build that another one overtook takes as long as the two would in turn.

## Precedent

Git, whose object store and refs `.sharp/` copies:

- **An object** is written to a temporary file `mkstemp` names `tmp_obj_XXXXXX`, a random name created only when no file has it.
- **A ref** moves only from the value its writer read, as `git update-ref <ref> <new> <old>` checks and as `git push` refuses a branch someone else moved. The writer reads again and starts over.

One deviation: Git holds `<ref>.lock` while it checks. A build killed at that moment would leave the file, and Git asks the user to delete it by hand. A generation is a new name and never a changed one, so it is put in place the way Git puts an object in place: `link`, which fails when the name exists.

## Architecture

```text
sharp/mago/crates/objects
├── Cargo.toml                       edit: tempfile moves from the tests' dependencies to the crate's
└── src/lib.rs                       edit: a random part in each temporary name. create_ref is new: link,
                                           or an error when the name exists. The WRITES counter goes.
ext/sharp/src/generation.rs          edit: publish_generation takes the generation its caller started from
sharp/mago/src/commands/compile.rs   edit: a build that was overtaken starts again, and the cleanup leaves a young temporary file
```

- **A build publishes only on the generation it started from.** `Generation::start` already reads it. `publish_generation` numbers the new one after it, and fails when the newest is another one or the new name exists.
- **An overtaken build starts again from its read of the project.** So the last build to publish read the project after the one before it published, and every save up to then is in it. It ends, because each new start means another build published.
- **A build's cleanup leaves a temporary file younger than an hour.** Once it published, a build deletes each file of `.sharp/` that it neither wrote nor keeps. Beside `generations/` and the object stores, which it keeps whole, the only files another running build has there under names of its own are the temporary ones of `write_by_rename`, `.tmp` and a random part. A build that started after the publish needs them, and no newer generation would tell it that it lost one. So their age decides, as `git gc` keeps recent objects, since its manual names the risk of deleting one "that the other process is using but hasn't created a reference to". A build lasts seconds to a few minutes, so an hour is past any of them, and the next build after it takes what a killed one left.
- **What a cleanup deletes besides those** is a file this build has no use for, such as `hosted.json` once the project has no extension host. When the other build wrote it from a newer sharp.toml, that build's record names it, and the next build compiles again.
- Under a lock that holds, no build is ever overtaken, so nothing changes on one machine.
- `replace_generation_file`, with which the engine publishes one file, follows the same rule.
- `tempfile` is what `write_by_rename` already uses in `.sharp/`, with the mode any new file gets, so a server that runs as another user reads each file.

**`link` has one winner across the share.** A Mac and a container linked the same 500 names of one shared folder at once, on the test host: the Mac won 483, the container 17, and no name had two winners. The mount is `virtiofs`, the one where `flock` doesn't hold.

What is left: after it published, a build still writes `classes.php` and its record, a few milliseconds. An overtaken build that starts and ends within them could have its own replaced. The record then doesn't match the newest generation, so the next build compiles again.

Left out, as in revision 1: `sharp publish`, and a store past Git's `gc.auto` of 6,700 loose objects or 50 packs, delete temporary files and objects no generation reaches while they hold the lock. Nobody has hit it there.

Rejected:

- **A lock file in place of `flock`.** A build killed while it holds the file would block every later build, or need a time limit that guesses how long a build takes.
- **The host's name in the temporary file's name.** Two containers of one image can share it, and it says nothing about which build is newer.
- **A `.sharp/` for each machine.** Both would hold the whole compiled project, and `sharp publish` and the runtime would need to know which one to read.

## Verification

- `cargo test -p mago-objects`: a test gives two stores of one folder the same process id, and writes 1,000 objects and a pack from each at once. It fails before the change with today's error.
- `cargo test -p mago --test compile`: a test publishes a generation from another process between a build's start and its publish, with a source saved in between. The build starts again, and its generation holds the saved source.
- `cargo test -p mago --test compile`: a build leaves a new `.tmp` file in `.sharp/`, and deletes one two hours old.
- On the test host, a build on the Mac and one in a container, on one folder shared into it: 20 pairs started together after an edit, and 20 pairs with a second save between the two starts.

## Done when

1. Before the push to `master`, on the `sharp` its CI run built, those 40 pairs of builds all exit 0.
2. After each pair, `sharp run --no-build` prints the last saved value on both sides.
3. A `fix:` commit with its changelog.

# Two first builds at once don't delete each other's folder

The thread is #th_hzomkm3zpwcq.

## Problem

1 of 12 whole test runs on the Mac failed with `WriteFile ... hosts/<hash>/compile.lock ... Invalid argument (os error 22)`. macOS answers that when a file is opened in a folder another process is deleting (#th_hzomkm3zpwcq-30vmpj).

`sharp` keeps a folder for each project with an extension host, and a file `root` in it that names the project. A project's first build makes its own folder, and first deletes each folder whose `root` names a project that is gone. `make_hosts_folder` writes `root` with `fs::write`, which empties the file before it fills it. A build that reads it in between sees an empty name, which is no folder, so it deletes a folder that is in use.

It takes two first builds in one instant, as CI and several agents on one machine run them. The loss is counted (#th_hzomkm3zpwcq-32kvpj): 8 threads that make the folders of 100 projects each, all there, on 5 fresh caches, lose 4 to 10 folders in each of 10 runs. With the change below they lose none in 10.

## sharp/mago

### Capabilities

Its Build group, unchanged. The line this mends:

```diff
  - A PHP# developer can compile a project.
```

### Precedent

Git's object store, which `.sharp/` already copies: a file is written under another name and renamed into place, so a reader sees all of it or none. No deviation.

### API changes

none

### Depends on

no change.

## Overlaps

none

## UX changes

none. A build that failed ends as any build does.

## Architecture

```text
sharp/mago/src/commands/compile.rs   edit: make_hosts_folder writes `root` with write_by_rename
```

`write_by_rename` in `sharp/mago/src/utils/mod.rs` writes every other shared file of a compile. `delete_stores_of_gone_projects` already leaves alone a folder with no `root`, so between the folder's making and the rename nothing deletes it. It is one call in place of another, and no new rule.

Left out: `clean_hosts`, which once a day deletes a folder unused for 30 days and takes no lock. A build that starts between its read and its delete could lose its folder. That is read from the code, and nobody has hit it.

Rejected: opening the lock again after `EINVAL`. The folder would still be deleted under a running build, which then fails on its next file, as 373 of the builder's runs did.

## Verification

- `cargo test -p mago make_hosts_folder`: 8 threads make the folders of 100 projects each on one cache, about 4 s. At the end every folder is there and holds its `root`. Today 9 of 10 runs lose one.

## Done when

1. That test on 5 fresh caches a run, 10 runs in turn with today's code on the test host: today every run loses a folder, and with the change no run does. The load of each is posted.
2. The `mago` test set passes with the change.
3. A `fix:` commit with its changelog.

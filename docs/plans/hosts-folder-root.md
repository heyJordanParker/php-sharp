# Two first builds at once don't delete each other's folder

The thread is #th_hzomkm3zpwcq.

## Problem

1 of 12 whole test runs on the Mac failed with `WriteFile ... hosts/<hash>/compile.lock ... Invalid argument (os error 22)`. macOS answers that when a file is opened in a folder another process is deleting (#th_hzomkm3zpwcq-30vmpj).

`sharp` keeps a folder for each project with an extension host, and a file `root` in it that names the project. A project's first build makes its own folder, and first deletes each folder whose `root` names a project that is gone. `make_hosts_folder` writes `root` with `fs::write`, which empties the file before it fills it. A build that reads it in between sees an empty name, which is no folder, so it deletes a folder that is in use.

It takes two first builds in one instant, as CI and several agents on one machine run them. With an empty `root` in place, another project's build deleted the live folder each time.

## Modules

- `sharp/mago`: no change to its Module.md.
  - Capabilities: "A PHP# developer can compile a project".
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

none. A build that failed ends as any build does.

## Precedent

Git's object store, which `.sharp/` already copies: a file is written under another name and renamed into place, so a reader sees all of it or none. No deviation.

## Architecture

```text
sharp/mago/src/commands/compile.rs   edit: make_hosts_folder writes `root` with write_by_rename
```

`write_by_rename` in `sharp/mago/src/utils/mod.rs` writes every other shared file of a compile. `delete_stores_of_gone_projects` already leaves alone a folder with no `root`, so between the folder's making and the rename nothing deletes it. It is one call in place of another, and no new rule.

Left out: `clean_hosts`, which once a day deletes a folder unused for 30 days and takes no lock. A build that starts between its read and its delete could lose its folder. That is read from the code, and nobody has hit it.

Rejected: opening the lock again after `EINVAL`. The folder would still be deleted under a running build, which then fails on its next file, as 373 of the builder's runs did.

## Verification

- `cargo test -p mago compile::`: one thread makes 2,000 hosts' folders while another reads each `root` as it appears. It never reads an empty one. Today it does.

## Done when

1. That test fails before the change and passes after it.
2. The whole `mago` test set passes 12 times in a row on the test host, with the load of each run.
3. A `fix:` commit with its changelog.

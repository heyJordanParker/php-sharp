# A save does each step once

The thread is #th_bsykcxmoxk4e.

## Problem

A PHP# developer on a large project waits 2.12 s for `sharp build` after changing one line, on every save, on 0.24.117. The same save took 1.21 s on 0.24.60. The analysis of the changed file itself takes 0.02 s. A project's own checker, which must answer a save in under 0.35 s, can't be built on this.

About half of the 2.12 s is work the save repeats or doesn't need. It was measured on the frozen project, with 20,504 folders and 3,486 PHP# files, on a profiling build of 0.24.118 at load 11 to 12 (#th_bsykcxmoxk4e-386m):

- 0.60 s finds which of five optional PHP extensions the app uses. It opens every folder the build didn't list and reads the status of 21,378 files, installed packages included.
- 0.53 s is a second analysis. The project is analyzed once for the extension hosts' folder and again for `.sharp/`, from the same files with the same settings.

Source: https://github.com/heyJordanParker/php-sharp/issues/1712, by the language owner, 2026-12-04: edit to feedback against a goal of 0.3 s.

## sharp

`sharp/mago`.

### Capabilities

none added, changed or removed. This makes two existing lines faster:

```diff
  - A PHP# developer can compile a project.
  - A PHP# developer can have a project checked and compiled again after each save.
```

### Precedent

```diff
+ - What a save works out again: rust-analyzer's salsa. Each answer is worked out once per change and shared, and installed packages are durable inputs, checked again only when the installed set changes.
```

Both changes are parts of salsa. A query runs once for one state of the files, whoever asks. Rust-analyzer gives library sources a high durability, so an edit to the project never checks them again.

No deviation.

### API changes

none. `sharp build` prints the same output and writes the same `extensions.json`.

### Depends on

unchanged.

## Overlaps

`write_hosts_reach` and the project's compile both claim the analysis of the changed file. The project's compile owns it.

The extension list and the build's folder listing both claim what a project folder holds. The listing owns it.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes, salsa, which the orchestrator already names for incremental compilation. It is now written in the Module's Precedent.md.
2. **Does it still hold?** Yes. The stored analysis, the kept lowerings and the kept folder entries already work this way. These two places don't.
3. **From first principles:** a save needs the changed file, the stored analysis, and the set of installed packages. The extensions a package uses follow from that set. The hosts' files follow from the one analysis.
4. **Does today's Architecture support that?** Not for the hosts. They get an analysis of their own, so the change removes it instead of making it faster.

### One analysis for both folders

```text
today   restore
          -> second Server: analyze (0.22), walk the references again (0.31), lower -> hosts start
          -> project Server: analyze, lower the edited file again
after   restore
          -> project Server: analyze
               -> lower the files the hosts load -> hosts start
               -> lower the rest, check the laws
```

`write_hosts_reach` makes its own `Server` from a clone of the database. Both compiles run on the configuration without hosts, so both analyses give the same answers.

The 0.31 s is `Reach::reaching_files` (0.19 s) and `cascade` (0.12 s), two walks over every reference. The store holds both answers, and the second `Server` works them out again. From reading the code, not from a run: `IncrementalAnalysisService::start_from` copies the stored walks but not `stored_references`, the record of which references they answer. With one `Server` there is nothing to copy.

What changes:

- The project's `Server` analyzes first, then lowers the files `hosts_reach` names, and the hosts' folder is published from those lowerings. The later compile takes them and doesn't lower them again.
- This first lowering checks no law and records none, so the compile after it still proves every law it must.
- The second `Server`, `Server::start_from` and `IncrementalAnalysisService::start_from` are deleted. `write_hosts_reach` is their only caller.
- When the hosts' folder is already current, the hosts start during the load, as today.

A first build gains too, since it runs the whole analysis twice today.

### Packages are read once per install

```text
today   every save: open every unlisted folder, read the status of every source file
after   packages    same lock and installed.json -> keep the uses the last build found
        own folders  the build's listing, and any folder outside it kept while its status holds
```

- The stored scan holds one row for all installed packages: the hash of `composer.lock` and of `vendor/composer/installed.json`, and the extensions they use. While the hash is the same, no package folder is opened.
- Every folder of the project itself is still scanned as today, one row per folder. The scan also keeps the names in each folder the listing doesn't cover, with the folder's status, as the listing's own walk does. An unchanged folder is not opened.
- An old scan doesn't match the new build's ID, so the first build after an update scans everything once.

A package file edited by hand no longer changes the extension list until the next install. Compiled files already follow that rule: a file in `vendor/` is no input of theirs, and the lock file stands for it.

### What this doesn't reach

This takes the save to about 1.0 s, not to 0.35 s. The other time is reading the stored analysis whole (0.13 s), starting the extension host (0.08 s), and writing files that grow with the project. Each has its own cause, so they are #th_d7nqt43vtme4, and the 0.35 s bar moves there.

## Verification

- **One analysis:** a test in `sharp/mago/src/commands/compile.rs` edits one file of a project with an extension host and builds. The number of analyses is 1, and the edited file is lowered once. It fails today with 2.
- **Laws still proved:** a test breaks a law in a file the hosts load. The build refuses it, and refuses it again on the next build.
- **Packages:** a test in `extension_list.rs` adds a `new \Redis()` to a package file. The list stays the same until `installed.json` changes, and then holds `redis`.
- **Own code:** a test adds `imagecreate(1, 1)` to a project file outside the listed folders. The next build lists `gd`.
- **Speed:** SPEED's edit scenario in `benchmark/speed.php`, instructions before and after on the same machine.

## Done when

Before the push to `master`, on the `sharp` its CI run built, median of 5 saves of a one-line edit, with the load beside it and 0.24.120 measured in the same session:

1. On a copy of the frozen project that the CI build's own `sharp format` finished, 20 saves alternate between the CI build and a build of the same `master` commit without this change. The CI build's whole save is faster in each of the 4 rounds of 5.
2. On the generated project with 3,404 classes that builds clean, it takes at least 0.15 s less.
3. `sharp build` with no `.sharp/` folder takes no longer than on 0.24.120, on both projects.
4. `.sharp/`'s `extensions.json` is byte for byte the one 0.24.120 writes, on both projects.
5. A rule change in an extension host's file is applied by the next `sharp build`.

## Revisions

1. First version.
2. Every check runs before the push to `master`, in place of on the published release.
3. The frozen project's bar compares the same commit with and without this change, on a fully formatted copy. The 0.9 s came from a copy whose format had stopped partway. On a formatted copy 0.24.120 saves in 1.34 s, and its extension hosts already take 0.03 s.
4. The frozen project's bar counts the whole save and no longer each step. The change writes files and populates at the same time, so the two share cores and each runs about 0.02 s longer, while the save ends 0.15 s sooner. A developer waits for the save, not for a step.

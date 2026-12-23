# How we work

The language owner, the maintainer and a team of builders build PHP#. This file says how the team works. The maintainer owns it, and it changes only through a PR, so git keeps its history.

## Who does what

- **The language owner** decides the language: `docs/spec.md` and the proposals in `docs/decisions/`. The language owner approves or corrects proposals, and doesn't review code or plan work.
- **The maintainer** owns everything else: the plan, the order of work, the architecture, and this file. It starts every agent, reviews each task's architecture and capabilities before it starts, and checks that what lands meets its Verification.
- **A builder** is a long-lived agent that does its lane's tasks one after another. The lanes are `engine` and `laws`, which build features, `speed`, and `bugs`, which fixes every bug. Each builder works in its own worktree, `worktrees/<lane>`, on the branch `<lane>`, so the builder, its folder and its branch share one name.
- **A helper** is an agent that reads, searches or researches for the maintainer, and changes nothing.

## A push's path to master

No agent reviews code. The review happens before the code exists, and the check after it is the task's Verification. A push says a change is finished, and it publishes nothing: [a release](#a-releases-path) is a step of its own. No status waits on a person.

0. Before the maintainer founds the builder, it reviews the task's architecture and capabilities: every file and public API it changes, every capability it must keep, and the Verification that proves it. Verification names each case where the change could give a wrong result, a crash or a cost, as an input and the output it must give, in every mode CI runs. It is the check a code reviewer would have made.
1. The builder builds the task in its lane's worktree, on its lane's branch. CI must pass, and its report shows each Verification condition met, with the command and the output it observed.
2. The builder pushes it, as GitLab Flow finishes a branch on its development branch. `sharp/bin/land <thread id> <title>` rebases the branch onto master's tip, adds one empty commit `release: <version>` whose `Version:` trailer names the version its builds are made at, and pushes it as `land/<thread id>`. `sharp.yml` and `completes.yml` run every check on that exact commit, the Mac's among them. Once `CI_PASSED`, `SPEC_GUARD` and `COMPLETES` pass, the builder pushes it to master with `git push origin land/<thread id>:master`, a fast-forward. `master merge gate` refuses a push to master of a commit with no passed land run, and `master history` refuses any force-push or deletion of master.
3. A land run that fails leaves master where it was, and opens no issue: the builder fixes the branch and runs `sharp/bin/land` again. A builder whose land commit is no longer a fast-forward of master, since another push went first, runs `sharp/bin/land` again, which rebases onto the new tip and counts the version from the trailer that push wrote.
4. Right after the push, the maintainer checks the builder's Evidence against each condition, checks the change's shape against the task, the files and public APIs it changes and no stopgap, and spot checks it on the `sharp` that push's own CI run built. A miss goes back to the same builder, who fixes it in a new push. Then the thread is done.

A commit that finishes spec sections says so in its message, on its own line, exactly as `Completes: §6.1, §9`, so the PR that lands it checks the claim. The `COMPLETES` check fails while `sharp/baseline/spec` still lists an example of a named section.

A feature PR changes the spec, its examples, `sharp/baseline/spec` and the code together. It leaves `sharp/bin/spec`, which measures the examples, as master has it: that changes only in a PR of its own, beside Markdown. A feature PR may add or change harness classes in `sharp/harness/`. Its body lists each harness file, and its Verification proves that no stub makes an example pass falsely. When the builder's work makes listed examples pass, the failing run prints the `git rm` of each fixed example's file in `sharp/baseline/spec/`, and the entries leave through it. A listed example that fails with other errors than before stays on the list unchanged, because the list records which examples fail, not how. An example master already checked never joins the list unchanged.

New example-marker or run-comment syntax lands in `sharp/bin/spec` one PR before the examples use it, because `SPEC_GUARD` reads a PR's spec with the base's checker.

One feature is one PR: the checker in `sharp/mago/`, the engine, the standard library, the spec and their tests change together, and every CI gate runs on it.

A PR is ready to land when its own required checks pass, `CI_PASSED`, `SPEC_GUARD` and `COMPLETES`. One workflow, `sharp.yml`, runs every check of a commit, Mago's among them, under one `CHANGES` job and one gate, `CI_PASSED`. Each Linux suite runs in slices, `LINUX` and `SPEC` in 2 and `MAGO` in 3, and `UPSTREAM_AND_HOSTS` as one job, and GitHub runs 20 of the account's hosted jobs at once, across all its repositories. `sharp.yml`'s `if:` lines decide which jobs a pull request's run skips, and a land run runs every job on the tree that lands. No PR's run builds the release, since a PR's run only has to prove the tree compiles and passes its checks, which its test builds do.

Each platform builds once per run, and the suites of that platform wait for that build and run on it. `sharp.yml`'s `BUILD_MAGO_ENGINE` builds the engine `mago` links on the runner's Ubuntu 24.04, whose glibc is older than the `sharp/docker` image's, for `BUILD_RELEASE`, which builds the release `sharp` and `mago` of each Linux platform that `MAGO_CHECKS`' analyses, `PLAIN_PHP`, `SPEED`, `ARCHIVE` and `IMAGE` run. `BUILD_LINUX` builds its own engine, `mago` and the workspace's test binaries in the image, and each suite, `MAGO`'s slices of Mago's tests among them, takes their files with `sharp/bin/test --no-build`. When a land run's `BUILD_LINUX` publishes a package, `BUILD_LINUX_PACKAGES` builds the same on arm64 and publishes the `linux-aarch64-debian13` package of each, so a build on an arm64 machine pours them. A land run has one Mac job, `MAC_TESTS`, on the Mac's one runner: it builds the debug engine once, and runs every test there. One build per platform costs its minutes once, before the suites, where a build in each job would compile the same code in every one of them and hold their runners.

Every land run runs one job on the Mac's runner: `MAC_TESTS`, which runs the PHP# suite, Mago's workspace tests and `plain-php` there. It runs every test the Linux jobs run, `tests/laws.rs` and the whole-project proof of `mago convert` among them, but two that can't run on macOS: the JIT, since Apple silicon has no thread-safe JIT, and the upstream tests, whose baseline holds Linux's results. Only a land run builds the runtime image, in its `IMAGE` jobs, and a release's `BOOT` jobs serve an app from each platform's image before `PUBLISH` tags it. Each PR's run is in a concurrency group of its own, where a newer push to the PR cancels its run in progress, and a PR's run runs every job to its end, so one run reports every failure. Each land push's run is in a group of its own too. A failed job cancels its land run, which can no longer land, so the Mac takes the next land run. Every run builds and tests everything from source, with no cache and no result of an earlier run, so a run's length is what building and testing PHP# costs: a PR's run runs the Linux jobs above, and a land run every check, the Mac's among them, so each landed tree crosses the Mac once. `ASAN` runs nightly, so a memory error only AddressSanitizer finds lands on master, and the nightly run finds it.

Each change lands alone, because on a shared branch one broken commit turns every later one red. Each issue is its own branch and PR, and its land run tests it rebased onto master's tip, the exact commit master then holds, so master stays green, and a broken change fails its batch, then its own, while the changes behind it go on. A PR starts the required runs because its builder opens it with the language owner's `gh` login, where one that `GITHUB_TOKEN` opened would start no workflow. A change to `sharp/bin/spec` reaches master in a PR of its own.

A landing whose land run counted a rise in `SPEED` or the request bench opens one issue from `landed.yml`, and a push to master that found no passed land run opens the red-master issue. A change fixes it forward, and other changes keep landing. A release publishes only a tree a full run passed, as the release's path explains.

## A release's path

A release is a step of its own, as GitLab Flow deploys to production when a person starts it: finished work collects on master, and users get it when the maintainer releases it. Each release is a thread of its own that lists the threads it ships.

**When a release starts.** Once a day, and at once when a bug stops a project and its fix is on master, or when a builder needs the new `sharp format`, which `sharp/bin/land` takes from the newest release.

**What it holds.** The newest commit of master where every thread between `production` and it is done. A newer commit that isn't verified waits for the next release. When a bug stops a project, its fix is verified first and ships at once, with the changes pushed before it, which must be done too. One that can't be verified quickly is reverted on master, and the fix doesn't wait for it.

**How it starts.** `gh workflow run release.yml --ref master -f land=<run id>`, with the id of the land run that checked that commit. `release.yml` releases that commit, which must be on master, and be the one `production` holds or a later one.

**What is checked before it is public.** `PUBLISH` waits in the environment `production` for its required reviewer, and the release is a draft until then. The maintainer checks the draft's files, on macOS and Linux: the archive unpacks and prints its version, a new web project restores, tests and serves its page, and the frozen project builds with its own analysis rules. No thread's Verification runs again. Approved, the release is public. Rejected, the run fails: its draft is deleted, no tag, image or package tag of the version exists, `production` stays, and the fix is pushed to master for the next release.

No file in the tree names a version: each push's `release: <version>` commit names one in its `Version:` trailer, which `sharp/bin/land` writes with `sharp/bin/next-version`: the newest trailer on master's history plus one patch, or the next minor at patch 0 when the title has `!` before its colon. A release takes its commit's version, so published versions skip the ones between. `sharp.yml`'s land run fails a commit with no `Version:` trailer, and a commit a tag names publishes only what its release still lacks. The tree's root package `mago` stays `0.0.0`. Nobody tags or publishes by hand. The `release` group keeps one release run in progress and one waiting, and a newer run waiting replaces the older one.

1. `release.yml`'s `VERSION` checks out the commit the land run checked, and runs `sharp/bin/check --release`, which finds the version. A commit a tag already names keeps that tag's version, so a later run finishes its release. Any other commit takes its `Version:` trailer's. `sharp/bin/check --release '<title>'` adds a title, which is a dry run of the version a merge of that PR onto the commit takes.
2. The run builds the release's files once: `crate_metadata` writes the release's notes, `source_archive` Mago's source archives, `build` the three `mago` binaries, each with `cargo build --locked --release` on a runner of its own platform, and `sums` their SHA-256s. `build` takes the version from `MAGO_RELEASE`, which `sharp/mago/build.rs` builds into `mago` and `ext/sharp/Makefile.frag` into the engine, while every crate stays `0.0.0`. The release run builds no image: the land run that checked the commit built the runtime images through `image.yml`, which passes the commit's `Version:` trailer to the runtime Dockerfile as `MAGO_RELEASE`, and checked them.
3. The notes are the `## Changelog` section in the body of each commit since `production`, its lines under their `###` headings, with `### Upgrading` first when users rewrite code, and each line names its commit. Each `feat`, `fix` or `perf` commit carries one, and the land run's `COMPLETES` job fails one that has none. The list of releases on GitHub is the changelog.
4. `RELEASE` runs only when every job before it passed, a job past its timeout counted as failed, and checks each asset against its SHA-256. It uploads the assets to an untagged draft GitHub release that targets the run's commit. `PUBLISH`, once approved, downloads the image digests the land run of the commit kept, checks each against the release's tree, and makes the release public, which creates tag `v<version>` on the run's commit in the same call, and tags the images `<version>` and `<major>.<minor>`, each with its `-dev` image. `PUBLISH` then moves the `production` branch to the released commit, so `production` always holds what users run. Last, `COMPOSER` pushes tag `v<version>` of the release commit's split to `heyJordanParker/php-sharp-composer`, with that commit's spec, and to `heyJordanParker/mago-sharp` with the release's SHA-256s and version, so Packagist lists a version only once its release downloads. A run that fails or is rejected before the release is public leaves nothing public, and a published tag never moves. A failed release job opens the red-master issue from `red_master_issue`, and is fixed forward.
5. A release publishes three parts: the GitHub release with `mago`'s files, the runtime images, and the Composer tags. `sharp/bin/check --release` prints which are missing, and a release run publishes only those, so a published part stays as it is.

## Every mistake becomes a check

Agents make mistakes, and a rule written only in prose gets broken again. So when the maintainer or CI finds a mistake, the fix comes in two parts:

1. Fix the mistake.
2. Add the check that would have caught it: a test, a lint, a CI step or a Claude Code hook. The check fails on the mistake and passes on the fix, and the PR shows both runs.

A mistake that no check can catch yet goes in `docs/architecture/guards.md`, with what a check for it would need. Each entry becomes a task, and it runs before any new feature work in the same area. Until `docs/architecture/guards.md` exists, the maintainer writes each such mistake straight into a task file.

## Test runs

- Each change runs each PHP# engine mode in its pull request's `LINUX` jobs and again in its land run's `LINUX` jobs, on the one engine PHP# ships, the thread-safe one php-http runs, in the configurations deployments run. Linux runs plain PHP, opcache shared memory twice per process and the tracing JIT, 3 modes. Every land run also runs the first 2 on macOS, where Apple silicon has no thread-safe JIT. No job runs the suite on arm64 Linux: macOS on Apple silicon runs the arm64 code, and x86_64 Linux the Linux code, and a release's `BOOT` job shows that the arm64 runtime image serves a PHP# app. Every night, master runs the 3 modes on Linux under AddressSanitizer. A change can't land until its land run passes. Every land run runs them, whatever it changed.
- Every build and test runs at most as many jobs as `sharp/bin/jobs` prints, 6 on the build host, which has 20 cores and 128 GiB and runs other builders' work and the runner's jobs beside them. The build host's `~/.cargo/config.toml` sets `[build] jobs = 6`, so a bare `cargo` command there runs the same 6. `CARGO_BUILD_JOBS` sets another number, which `cargo` reads before that file: the Mac's runner sets it to the build host's 20 cores, and `sharp.yml`'s MAC_TESTS test step to 10.
- One `sharp/bin/test` runs per worktree at a time, and each run of it and of `sharp/bin/bench` stands on its own:
  - `sharp/bin/bench` compiles a copy of its rows inside its own container, so it runs beside `sharp/bin/test` in the same worktree. The exception is `sharp/bin/test --linux`: it and `sharp/bin/bench` build `mago` in the same `sharp/build/linux-<arch>/mago/`, where either one's `sharp/bin/build-mago` can delete the `mago` the other runs, so they don't run at once.
  - A run that failed or was stopped leaves nothing that breaks the next one.
  - Every `sharp/bin/test` mode, `--linux` included, works the same in a git worktree as in the main checkout.

## Platforms

PHP# supports macOS on Apple silicon, for development, and glibc 2.39 or later Linux on arm64 and x86_64: the Linux VMs on the Mac and the Hetzner servers. CI and releases build for those only.

## Where things are written

- `docs/spec.md`: the language, as the language owner approved it. CI compiles and runs its examples, and `sharp/baseline/spec` lists the ones that fail today, which is the distance to v1. Git keeps no empty folder, so when none fails the folder is missing, and `sharp/bin/spec` reads a missing folder as an empty list.
- `docs/decisions/`: each approved language proposal, with the options it chose between.
- `docs/architecture/`: how the checker and the engine are built, and why, once the change lands on master.
- `~/Developer/php-sharp/sharp/agents/architecture.md`: the architecture of the change in flight, which the maintainer writes for builders. Git ignores it, and it moves into `docs/architecture/` with the PR.
- `docs/how-we-work.md`: this file.
- `~/Developer/php-sharp/sharp/agents/`: task files. Git ignores them, so they exist only in that checkout.

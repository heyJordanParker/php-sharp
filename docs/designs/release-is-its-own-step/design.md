# A release is a step of its own

The threads are #th_6amwv2tfmufx and #th_hyd6daiovxs4. They are one change, since the approval #th_hyd6daiovxs4 removes is today's only check before users get a change.

## Problem

A PHP# developer who takes the newest release gets changes nobody verified. Every push to `master` publishes a release: `landed.yml` starts `release.yml` on each one. PHP# published 18 releases in the 24 hours before 2026-12-22 12:39 UTC, and the orchestrator checked the changes only after users could download them. A project with its own analysis rules couldn't build on any release from 0.24.88 to 0.24.103 (#th_3rlxyhpa5wgl).

Because a push reaches users, a builder whose checks all passed also waits for the orchestrator to set the status `REVIEW` before it may push. The Pipeline says a builder pushes its own work without waiting for anyone.

Source: the language owner, 2026-12-22, in #th_cy6je744hvai: "why would an individual change/bugfix = release to prod?", "Releases are in batches & have their own process & validation", and "shouldn't agents push their own changes? to main?"

## PHP#'s release process

`.github/workflows`, `sharp/bin` and `docs/how-we-work.md`. It has no Module files yet.

### Capabilities

none added or removed. "A PHP# developer can update to the newest release" now gives a verified one.

### Precedent

GitLab Flow with a production branch, which PHP# already copies for its branches: finished work collects on the development branch, a person starts the deployment, and the production branch moves with it. The wait before publishing is GitHub's own form of GitLab's protected environment: a job that names an environment with a required reviewer stops until that reviewer approves it.

It replaces semantic-release, where every merge publishes. That line leaves the orchestrator's list of Precedents.

### API changes

```diff
  master's required statuses
    CI_PASSED, SPEC_GUARD, COMPLETES
-   REVIEW
```

`sharp/bin/land` keeps its arguments and its output.

### Depends on

GitHub's environments, free for a public repository.

## Overlaps

`REVIEW` and the orchestrator's check of the Proof claim the same fact, that a change does what its design says. The check of the Proof owns it, and `REVIEW` goes.

## UX changes

none. Releases come less often, and a release's notes list every change since the last one.

## Architecture

1. **One Precedent?** Yes, GitLab Flow. Today it is mixed with semantic-release, and this removes the second one.
2. **Does it still hold?** Yes, for the branches, the release and the version.
3. **From first principles:** a push says "this is finished", and a release says "users may have this". Those are two facts, so they are two steps. A release needs the newest finished commit, its built files, and a verdict on those exact files.
4. **Does today's Architecture support that?** Mostly. `release.yml` already ships every push since the last release, already fills a draft before it publishes, and already moves `production`. Only its start and its missing stop are wrong.

```text
today   push to master -> release.yml builds -> published -> orchestrator checks
after   push to master (many)
        orchestrator starts release.yml on master's newest commit
          -> builds -> draft -> BOOT -> PUBLISH waits
             orchestrator checks the draft's files
             approve -> published, production moves
             reject  -> the draft is deleted, nothing is public
```

What changes:

```text
.github/workflows/
├── landed.yml          <- no longer starts release.yml. It still finds the land run and counts its cost
├── release.yml         <- PUBLISH names the environment `production`, so it waits for approval
└── sharp.yml           <- the step that carries REVIEW to a new land run goes
sharp/bin/
├── carry-review        <- deleted
└── release-notes       <- reads the commits since `production`, not since the last version
docs/how-we-work.md     <- a push and a release are two sections, and no status waits on a person
```

**The version** stays as it is. Each push still names one in its `release: <version>` commit, because the images its checks ran are built with that version, and a release publishes exactly those images. A release takes its newest commit's version, so published numbers skip, as they already do when a newer release run replaces a waiting one.

**The notes** must change. They cover the commits since the previous version, which is one push. With many pushes in a release, every change but the last would be missing. `production` holds the last published commit, so the notes start there.

**A rejected release** counts as a failed one: the existing last job deletes its draft. The fix is pushed to `master`, and the next release takes that commit.

**GitHub settings,** changed by the orchestrator: the environment `production` with one required reviewer is made before the push. `REVIEW` leaves master's required statuses after it, once a push has published nothing.

**When a release starts.** Once a day, and at once when a project is stopped by a bug whose fix is on `master`, or when a builder needs the new `sharp format`, which `sharp/bin/land` takes from the newest release. Each release is a thread of its own that lists the threads it ships.

**What the orchestrator checks on the draft:** each shipped thread's Done when, run on the draft's `sharp` on macOS and Linux, and a build of the frozen project, which holds its own analysis rules.

### Rejected

- **Publish as a prerelease first, then promote it.** Users can download a prerelease, so an unverified one is still public.
- **A second workflow that publishes.** It would find the draft, its images and its commit again, which the waiting job already holds.
- **One version for each release instead of each push.** The images would be built again after their checks, so users would get files no check ran on.

## Verification

- `sharp/bin/check workflows` passes on the changed workflows.
- `sharp/bin/release-notes`, on a repository with three pushes since `production`, prints the entries of all three. It prints only the last one's before the change.

## Done when

1. A builder's commit whose checks passed goes to `master` with no `REVIEW` status, and `gh api repos/{owner}/{repo}/commits/<sha>/statuses` shows none.
2. That push starts no run of `release.yml`, and `gh release list` shows no new release.
3. A release started on `master` stops at `PUBLISH`. `gh release view v<version> --json isDraft` prints `true`, and `gh release download` gets its files.
4. Approved, it is public, `production` holds its commit, and its notes hold an entry from each push since the last release.
5. `git grep -nE 'carry-review|\bREVIEW\b' origin/master -- .github sharp/bin docs/how-we-work.md .claude .agents` prints nothing.
6. docs/how-we-work.md and the orchestrator's instructions say when a release starts and what is checked before it is public.

## Revisions

1. First version.

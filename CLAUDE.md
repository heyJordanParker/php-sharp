# PHP#

PHP# runs GitLab Flow with a production branch, as `docs/how-we-work.md` explains.

- **master** is the development branch, and holds finished threads alone. A builder builds a thread on a branch named after it, and once the orchestrator accepted its proof, `sharp/bin/submit <thread id> <title>` squashes it into one commit on master's newest commit and fast-forwards master to it. master's own run checks each push, and a red master is taken back with `git revert` before other work.
- **production** is the production branch. `release.yml`'s `PUBLISH` moves it to the commit of each published release, and nothing else writes it.

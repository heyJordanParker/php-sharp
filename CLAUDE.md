# PHP#

PHP# runs GitLab Flow with a production branch, as `docs/how-we-work.md` explains.

- **master** is the development branch, and holds finished threads alone. A builder builds a thread on a branch named after it, and has it checked with `sharp/bin/land <thread id> <title>`, which pushes `land/<thread id>-<commit>`. Once that run passed and the orchestrator accepted the proof, the `sharp/bin/merge <thread id> <title>` line it prints brings it to master.
- **production** is the production branch. `release.yml`'s `PUBLISH` moves it to the commit of each published release, and nothing else writes it.

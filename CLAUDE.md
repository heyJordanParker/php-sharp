# PHP#

PHP# runs GitLab Flow with a production branch, as `docs/how-we-work.md` explains.

- **master** is the development branch, and holds finished threads alone. A builder builds a thread on a branch named after it and pushes that branch, which runs every check on its commit. Once that run passed and the orchestrator accepted the proof, `git push origin <commit>:master` brings it to master.
- **production** is the production branch. `release.yml`'s `PUBLISH` moves it to the commit of each published release, and nothing else writes it.

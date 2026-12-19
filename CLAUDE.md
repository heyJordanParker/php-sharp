# PHP#

PHP# runs GitLab Flow with a production branch, as `docs/how-we-work.md` explains.

- **master** is the development branch. A builder pushes its branch, rebased onto master, to `review/<thread id>`, and once that head holds REVIEW, lands it with `sharp/bin/land <thread id> <title>`, which puts it on the land train as `land/<thread id>`. CI moves master to each car whose run passed, and no builder pushes master.
- **production** is the production branch. `release.yml`'s `PUBLISH` moves it to the commit of each published release, and nothing else writes it.

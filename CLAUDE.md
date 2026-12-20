# PHP#

PHP# runs GitLab Flow with a production branch, as `docs/how-we-work.md` explains.

- **master** is the development branch. A builder lands a change with `sharp/bin/land <thread id> <title>`, which pushes `land/<thread id>`, and once that run passes, with `git push origin land/<thread id>:master`.
- **production** is the production branch. `release.yml`'s `PUBLISH` moves it to the commit of each published release, and nothing else writes it.

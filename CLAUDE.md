# PHP#

PHP# runs GitLab Flow with a production branch, as `docs/how-we-work.md` explains.

- **master** is the development branch, and holds finished threads alone. A builder builds a thread on a branch named after it, and has it checked with `sharp/bin/land <thread id> <title>`, which pushes `land/<thread id>-<commit>`. Once that run passed and the orchestrator accepted the proof, the merge call it prints brings it to master.
- **production** is the production branch. `release.yml`'s `PUBLISH` moves it to the commit of each published release, and nothing else writes it.

## A release's validation round

Agents are PHP#'s users today, so the round is light: master's own run, then the draft on both platforms. A bug fix goes out as soon as it lands, with this same round.

1. `sharp/bin/release <run id>`, with the id of master's newest passed run of `sharp.yml`. That run already ran every check, so no thread's Verification runs again.
2. Before approving `PUBLISH` in the environment `production`, on macOS and on Linux, with the draft's archive for that platform:
   - `sharp --version` prints the release's version.
   - `sharp new web`, then `sharp restore`, `sharp test` and `sharp run` serve the new project's page.
   - The frozen project, `$SHARP_FROZEN`, builds with `sharp build`.
3. After it is public: its two runtime images, their tags, and `production` at the released commit.

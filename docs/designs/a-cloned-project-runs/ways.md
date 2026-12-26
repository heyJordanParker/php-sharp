# The ways, against what he asked for

- **A, chosen: Encore.** The code names the database, and the command that runs the app supplies it.
- **B: the project lists its servers** in `sharp.toml`, as devenv and Supabase do in files of their own.
- **C: a second program describes the servers,** as .NET Aspire's AppHost does, and starts them in Docker.
- **D: a `setup` command or script.**

| What has to be true | A | B | C | D |
| --- | --- | --- | --- | --- |
| "standartized", one way in every project | yes | yes | yes | no, each script differs |
| "ignore the bin/setup thing" | yes | yes | yes | no |
| Nothing typed that "can easily be taken from the code" | yes | no, the database stands twice | no, twice | no |
| Several worktrees at once, each with its own rows | yes | yes | yes | no |
| "fast" | 0.15 s a start | same | a container each | same as today |
| An address of one's own still works | yes | yes | yes | yes |

B came from one of the two agents who worked alone, A from the other. B's line held the version too, which the code can't state. A keeps that in `sharp.lock`, where the exact packages stand.

## The five questions

1. **One Precedent?** Encore for the servers. Which `sharp` runs is a system of its own, and copies Go.
2. **Does each Module's Precedent hold?** Yes. Bun still names the commands, and none is added.
3. **First principles?** A project runs once it has its tool, its packages, its servers, its tables and its settings. Each stands in one place already, but for the version of a server.
4. **Does today's Architecture support it?** `sharp restore`, the migrations and `requires-sharp` do their part when somebody calls them. The change is that `sharp run` calls them.
5. **One simple call?** `sharp run`.

## Left out of Encore

- **Its daemon,** which stops an idle server after 30 minutes. A start takes 0.15 seconds.
- **A copy of the main checkout's rows in a new worktree.** Those rows can carry a migration that the branch doesn't have.
- **A database for each test.** One takes 44 to 78 milliseconds to make, and thousands of tests would wait for it.

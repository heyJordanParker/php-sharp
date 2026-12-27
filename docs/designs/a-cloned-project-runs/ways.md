# The ways, against what he asked for

- **A, chosen: Encore.** The code names the servers, and the command that runs the app supplies them. `sharp.toml` lists only what the code can't name.
- **B: the project lists all of its servers** in `sharp.toml`, as devenv does in a file of its own.
- **C: a second program describes the servers,** as .NET Aspire's AppHost does, and starts them in Docker.
- **D: a `setup` command or script.**

| What has to be true | A | B | C | D |
| --- | --- | --- | --- | --- |
| "standartized", one way in every project | yes | yes | yes | no |
| "ignore the bin/setup thing" | yes | yes | yes | no |
| Nothing typed that "can easily be taken from the code" | yes | no | no | no |
| Our two web apps fit, with an S3 store, workers and first rows | yes | yes | yes | yes |
| Several worktrees at once, each with its own rows | yes | yes | yes | no |
| "fast" | yes | yes | no | yes |
| An address of one's own still works | yes | yes | yes | yes |

- **B and C, "can easily be taken from the code":** `app/Module.sharp` names the database, and the list names it again.
- **C, "fast":** it needs Docker, and starts a container for each server.
- **D:** both of our web apps have a script today, and the two share no step.

Two agents worked a way out alone. One came to A, the other to B.

## Where the settings are listed

- **A schema file,** as Varlock's `.env.schema`: it lists each name and type, and the code names both again.
- **The code, chosen:** `environment.require<int>("WORKERS")` holds the name and the type once. .NET reads environment variables into a class and checks it with `ValidateOnStart`. Encore types its configuration files, and keeps secrets as plain texts.

Tried on 0.24.227, with two methods of these shapes in a small app: the type came from `<int>`, from a `string` parameter, and from the text after `??`. `nonsense` for a `Url` was refused.

## The five questions

1. **One Precedent?** Encore for what a project runs on. `[services]` and `workers` are the part it lacks. Encore ships its own S3 store and its own queue, so its apps have no server it doesn't know. Our two web apps do. Which `sharp` runs is a system of its own, and copies Go.
2. **Does each Module's Precedent hold?** Yes. Bun still names the commands, Entity Framework Core the migrations and the first rows, and pixi the keys of `sharp.toml`.
3. **First principles?** A project runs once it has its tool, its packages, its servers, its tables, its first rows and its settings. Each stands in one place: the code, `sharp.toml`, `sharp.lock` or `.env`.
4. **Does today's Architecture support it?** `sharp restore`, the migrations and `requires-sharp` do their part when somebody calls them. The change is that `sharp run` calls them.
5. **One simple call?** `sharp run`.

## Left out of Encore

- **Its dashboard, and its app that runs on after the command.** Nobody asked for either.
- **Its own S3 store and queue.** An app would have to give up the client it has.
- **A copy of the main checkout's rows in a new worktree.** Those rows can carry a migration that the branch doesn't have.
- **A database for each test.** A copy takes 0.08 to 0.27 seconds, and thousands of tests would wait for it.

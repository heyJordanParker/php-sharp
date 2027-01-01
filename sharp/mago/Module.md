# sharp

PHP#'s command. It creates, checks, compiles, runs, tests and publishes a PHP# project.

## Public API
- The commands `sharp --help` lists.
  `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  `sharp build|test|format|task -p <name>` runs in one project of a workspace, and `sharp task --watch` runs a task again after each change to its `inputs`.
- sharp.toml, the project's settings.
  - `cores` and `limit` of a task.
  - A workspace root's `[workspace.dependencies]`, `requires-sharp` and `exclude`, a source in `[dependency-overrides]`, a task's `env-file`, `[target.<platform>.tasks]`, and a library's `description`, `license`, `repository` and `readme`.
- .sharp/, the compiled project the runtime reads.

## Depends on
- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.

# sharp

PHP#'s command. It creates, checks, compiles, runs, tests and publishes a PHP# project.

## Public API
- The commands `sharp --help` lists.
  `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
- sharp.toml, the project's settings.
  - `cores` and `limit` of a task.
  - `opt-level` and `strip` of `[profile.dev]`, which `sharp build` reads, and of `[profile.release]`, which `sharp publish` reads.
- .sharp/, the compiled project the runtime reads.
- `Sharp.Analysis`: `Analyzer`, `AnalysisContext`, `TypeSymbol`, `ClassSymbol`, `MethodSymbol`, `Diagnostic`, `CodeFix` (`TextEdit`), which the classes of a project's `checks/` folder use.

## Depends on
- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.

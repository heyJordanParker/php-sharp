# sharp

PHP#'s command. It creates, checks, compiles, runs, tests and publishes a PHP# project.

## Public API
- The commands `sharp --help` lists.
  `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.
- public/build/, the program, the script and the stylesheet of the project's pages.

## Depends on
- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- sharp/runtime, libexec/sharp/native, whose WebAssembly build a page's program links.
- Tailwind's standalone program, which the first build of a stylesheet fetches.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.

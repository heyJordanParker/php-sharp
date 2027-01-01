# sharp

PHP#'s command. It creates, checks, compiles, runs, tests and publishes a PHP# project.

## Public API
- The commands `sharp --help` lists.
  `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
- sharp.toml, the project's settings.
- .sharp/, the compiled project the runtime reads.

## Depends on
- The engine, libexec/sharp/php-http, which runs programs, tests and Composer.
- The standard library, sharp/composer/library, which ships beside sharp.
- Composer, libexec/sharp/composer.phar, which resolves and installs packages.
- sharp/runtime/browser, the library of the pages that run in the browser, which ships beside sharp as bitcode.
- Bun, which sharp downloads to install packages from npm and to pack a page's JavaScript. No app runs it.
- Lean, which PHP#'s build puts into sharp, and which proves a project's laws on every build.

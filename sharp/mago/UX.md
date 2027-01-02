# Terminal

## Install PHP#
Sees: the README's install command prints the release it installs, "Checksum verified", "Installation complete!", and exits 0. A download or checksum that fails prints why, exits 1 and leaves the old install working.
Goes to: `sharp` in the shell.

## Create a project
Sees: `sharp new web shop` or `sharp new console cli` prints "Created shop." or "Created cli.", and exits 0.
Goes to: the new project's folder.

## Print a key
Sees: `sharp new key` prints a new key, and exits 0.
Goes to: stays.

## Move a composer.json project to sharp.toml
Sees: `sharp init` prints "Moved composer.json to sharp.toml: 28 packages, 1 folder.", then each thing it left out
and what to write instead, and exits 0.
Goes to: `sharp restore`.

## Install the packages
Sees: `sharp restore` prints "Locked 2 packages in sharp.lock." when it writes the lock, then "Installed 2 packages.", and exits 0. `--locked` stops when the lock is missing or behind sharp.toml. A project with packages in composer.json prints Composer's progress.
Sees: a package listed for another platform is locked and not installed, so the two numbers differ.
Sees: a table for a platform PHP# has no release for prints the platforms it takes, and exits 1.
Goes to: the project with its packages installed.

## Install the packages of a workspace
Sees: `sharp restore` at the root prints "Locked 14 packages in sharp.lock for 3 projects.", "services/api: installed 9 packages." for each project, and each package held at two versions, as "note: psr/log is 2.0.0 in services/billing and 3.0.2 in services/jobs.", and exits 0. A project copied out of its workspace alone prints that the workspace's sharp.toml is missing, and exits 1.
Goes to: every project with its packages installed.

## Build a workspace
Sees: `sharp build` at the root prints "services/api:" before each project's own lines, builds every project even when one fails, ends with "Built 2 of 3 projects.", and exits 1 if any failed. `sharp test` and `sharp format` do the same. A command that needs one app prints the projects to run it in, and exits 1. A build error in a neighbor's copy names the neighbor's own file.
Goes to: each project's own .sharp/.

## Add a package
Sees: `sharp add package psr/log` prints "Added psr/log ^3.0 to sharp.toml." and "Installed 1 package.", and exits 0. A package no registry has prints `packagist.org has no package "nope/nope".`, and exits 1. A project with packages in composer.json prints Composer's progress.
Goes to: the project with the package in sharp.toml and sharp.lock.

## Remove a package
Sees: `sharp remove package psr/log` prints "Removed psr/log from sharp.toml." and "Installed 0 packages.", and exits 0.
Goes to: the project without the package.

## Update the packages
Sees: `sharp update` prints "Locked 2 packages in sharp.lock." and "Installed 2 packages.", and exits 0.
Goes to: the project with the newest versions sharp.toml takes.

## List the packages
Sees: `sharp list package` prints a table of each package and its locked version. `--outdated` adds the newest version sharp.toml allows and the newest there is. `--vulnerable` prints each known advisory's severity and link. With nothing to show, a sentence says so.
Goes to: the shell.

## See why a package is installed
Sees: `sharp why psr/log` prints each chain from the project to the package, and exits 0.
Goes to: the shell.

## Log in to a registry
Sees: `sharp auth login repo.acme.com` asks "Token:", shows nothing typed, and prints "Saved the login for repo.acme.com.". With no keychain it names the file it wrote.
Goes to: the shell.

## Log out of a registry
Sees: `sharp auth logout repo.acme.com` prints "Removed the login for repo.acme.com.", and exits 0.
Goes to: the shell.

## Build a project
Sees: `sharp build` prints INFO lines ending "Compiled 2 PHP# files into .sharp/.", then a table with `all cores`, `slowest core`, `waits` and `time` of the build on 8 cores, and exits 0. A build that fails ends with the table too. Each mistake it knows of prints the file, the line of code with a mark under each wrong part, and what to write, and exits 1. A wrong argument shows the signature it breaks, also from another file, with its file and line. A method that doesn't exist names the ones the class has. It prints no warning of its own. A call that doesn't show a method's `when` prints the call and what is still to show, and exits 1. A sharp.toml with an unknown table prints an ERROR line naming the tables it takes, and exits 2.
Goes to: the compiled project in .sharp/.

### A check that runs code of the app
Sees: the build stops at the line, and says what to write in its place. Exits 1.
Goes to: stays.

## Format a project
Sees: `sharp format` prints each pass it runs, ending "All files are already formatted.", and exits 0.
Goes to: the formatted project.

## Publish a project
Sees: `sharp publish` prints "Published bin/shop, 4.1 MB.", and exits 0. A file of the project's own at `bin/shop`
prints why it stays, and exits 1.
Goes to: the app in its one file, `bin/shop`.

## Publish a container image
Sees: `sharp publish --container` prints "Built shop on ghcr.io/heyjordanparker/php-sharp:0.24.106, linux/arm64." and "Loaded it into Docker. Run it with: docker run -p 8080:8080 shop", and exits 0. With `--registry ghcr.io/acme --tag 1.4.0` it prints "Pushed ghcr.io/acme/shop:1.4.0 for linux/arm64.". A platform it can't write code for gets two lines saying the app compiles when a container starts. With no Docker or Podman, no login or a login the registry refuses, it prints an error line and exits 1.
Goes to: the image in Docker, Podman, the registry or the file `--archive` names.

## Convert PHP files
Sees: `sharp convert app/Old/Greeter.php` prints "app/Old/Greeter.php -> app/Old/Greeter.sharp" and "Converted 1 file to PHP#, and 0 files stay plain PHP.". A file it can't convert prints why it stays plain PHP.
Goes to: the converted file.

## Move a class
Sees: `sharp move App.Old.Door App.New` prints "moved app/Old/Door.sharp to app/New/Door.sharp", and exits 0. A plain PHP class is refused with exit 2.
Goes to: the class in its new namespace.

## Rename a declaration
Sees: `sharp rename Order.total grandTotal` prints "Renamed App.Shop.Order.total to grandTotal: 23 uses in 9 files.", then each name in a string or in plain PHP of an unknown type it left alone, and exits 0.
Sees: the count takes in the uses in `tests/` and in the workspace's projects that use this one.
Goes to: the changed files.

## Rename while a use may be hidden by an error
Sees: each place that may use it, with its file, line and column, then "Fix the error there first. No file changed.", and exits 1.
Goes to: stays.

## Make an edit that would break the build
Sees: the error the build would give, with its file and line, then "No file changed.", and exits 1.
Goes to: stays.

## Run a project
Sees: `sharp run` prints the build's INFO lines, then the program's output. A web project prints "Now listening on: http://127.0.0.1:8391" for `--urls http://127.0.0.1:8391`. With `--no-build` it prints no build lines.
Goes to: the program, until it ends.

## Run a lone file
Sees: `sharp run Hello.sharp` prints the build's INFO lines, then the program's output, and exits 0.
Goes to: the program, until it ends.

## Watch a project
Sees: `sharp watch` prints the build's INFO lines, then the program's output. A save prints "app/Till.sharp changed.", the build's lines, and the program starts again. A failed save prints the errors, then "error: the build failed. The app keeps running until the next save.".
Goes to: stays, until the developer stops it.

## Build on each save
Sees: `sharp build --watch` prints the build's lines, then "Watching for changes. Press Ctrl+C to stop.". A save prints "app/Till.sharp changed.", then what `sharp build` prints, errors included, then the watching line again.
Goes to: stays, with each save compiled into .sharp/, until the developer stops it.

## Run a task
Sees: `sharp task seed` prints "migrate: sharp database update", that command's output, then "seed: …" and its output, and exits with the last command's code. A task with nothing to do prints "assets: up to date". A name sharp.toml doesn't have prints an error listing the ones it has, and exits 1.
Sees: after the tasks ran, a table on standard error with a line for each, and the columns `all cores`, `slowest core`, `waits` and `time`, which add up to the first line. A line under one second in all prints in ms. A task with a limit shows `of 30.0s` beside its time.
Sees: a task that reaches its limit prints "error: rehearse was ended at its limit of 30.0s.", then the table, with "ended" on its line. No task after it runs, and it exits 1.
Goes to: the shell.

## List the tasks
Sees: `sharp task` prints each task with its arguments and description, without those whose name starts with an underscore, and exits 0.
Goes to: the shell.

## Run the tests
Sees: the last line alone when every test passes, as "✔ 3 tests passed. Skipped 9,998 tests this edit can't reach.", then the table, and exit 0. When the edit reaches none it prints "No test to run. Skipped 10,001 tests this edit can't reach.", and exits 0. A failed test prints a block as it fails, with its class, file, line, both values and what it printed, exits 1, and runs again on the next `sharp test`. After 20 failed tests the run stops. The last line counts the failed, the passed and the tests that didn't run. The block's header says the test's work and waits, as "(20 ms of work, 5.1 s waiting)". The run ends with a table on standard error of `all cores`, `slowest core`, `waits` and `time`, on 8 cores, with a line for `check` and one for `tests`. What a PostgreSQL or MySQL server did counts as the test's work. Where the login may not read it, a line before the table says `by the clock: …` and names what ends it.
Goes to: the shell.

## Have an endless test stopped
Sees: after 60 seconds on an idle computer, or the seconds `--test-timeout` gives, the test's block with "app/Orders.sharp:23: it was ended after 60 s (200.0 ms of work, 59.8 s waiting)." The other tests run on, and the exit code is 1.
Goes to: the shell.

## Run the tests on each save
Sees: `sharp test --watch` prints what `sharp test` prints, then "Watching for changes. Press Ctrl+C to stop.". A save prints "app/Till.sharp changed.", then the run of the tests it reaches. With `--no-run` it prints what `sharp test --no-run` prints and runs none.
Goes to: stays, until the developer stops it.

## Run every test
Sees: `sharp test --all` prints "✔ 10,001 tests passed.", and exits 0.
Goes to: the shell.

## Run a test on a real database or server
Sees: a test whose test module binds a real effect runs among the others, and `sharp test` prints the same lines. A database or server that doesn't answer fails the test, with the error's text, file and line, and exits 1.
Goes to: the shell.

## Take a real effect in a test by mistake
Sees: `sharp test` prints "`CheckoutTests.pays` reaches the real `SystemHttp`, through `Checkout`.", then the line to write and the `module` block it goes in, and exits 1.
Goes to: the shell.

## Add a migration
Sees: `sharp migrations add AddUsers` prints "Created app/Migrations/M20261222000557_AddUsers.sharp.", and exits 0.
Goes to: the new migration file.

## Update the database
Sees: `sharp database update` prints "Applied M20261222000557_AddUsers." for each pending migration, and exits 0. A project that binds no `Migrations` prints an error naming the line to bind, and exits 1.
Goes to: the shell, with the database holding the migrations.

## List the files
Sees: `sharp debug list-files` prints one path per line, and exits 0.
Goes to: the shell.

## See a syntax tree
Sees: `sharp debug cst app/Commands.sharp` prints the tree, and exits 0.
Sees: with `--tokens`, each word with what it is, as `keyword law`, `type Cents` and `string "a"`, and exits 0.
Goes to: the shell.

## See an outline
Sees: `sharp debug outline app/Commands.sharp` prints each class and member with its line, and exits 0.
Goes to: the shell.

## Look up a declaration
Sees: `sharp show Order.total` prints its file and line, its comment and its signature, then each use with its file, line and text, and exits 0. A class also prints its members. A namespace prints its types.
Sees: the `[Test]` methods that call it stand under its signature after "Its tests:", each with its name, file and line, and their calls are not among the uses. More than 10 print the first 10 and their number. With none, the part isn't there.
Sees: for a declaration of the standard library, the library's own tests follow the project's, each with its name, namespace, file and line, as `theFirstAndTheLastOfAnEmptySortedSetThrow   Sharp.Tests.Collections, SortedCollectionTests.sharp:29`.
Goes to: the shell.

## See which methods are like one
Sees: after the uses, `sharp show Order.total` prints "Like it:" and up to 5 methods, each with its share, name, file and line. With none like it, the part isn't there.
Goes to: the shell.

## Look up a declaration with more than 50 uses
Sees: `sharp show List` prints its members, then "5,507 uses in 812 files. List them with `sharp show List --uses`.", and exits 0.
Goes to: the shell.

## Look up a declaration while the project has errors
Sees: after the uses, "1 more place may use it, because its type is unknown:" or "because its file doesn't parse:", and each such place with its file, line and text. It exits 0.
Goes to: the shell.

## Look up a name that is taken twice, or by nothing
Sees: a name two declarations end in prints both full names. An unknown name prints the nearest ones. Both exit 1.
Goes to: the shell.

## Read several files
Sees: `sharp read Order app/Shop/Invoice.sharp` prints each file whole, once, under `=== app/Shop/Order.sharp (10 lines) ===`, with line numbers, and exits 0. A name two declarations end in prints both full names, the other targets print, and it exits 1.
Sees: with `--paths`, each file's path alone, one per line, as `app/Shop/Order.sharp`.
Goes to: the shell.

## Search the project
Sees: `sharp search "charge\(" refund` prints each line that holds a pattern as `app/Shop/Checkout.sharp:9: this.payments.charge(3);`, and exits 0. `--files-only` prints the paths, `--read` each `.sharp` file whole after them, and `--include-tests` searches `tests/` too. With no line it prints "No line matches.", and exits 1.
Goes to: the shell.

## See what surrounds a declaration
Sees: `sharp graph Checkout` prints "# Graph: App.Shop.Checkout (depth=1)", then "Incoming:", "Downstream:", "Events:", "Related tests:" and "Nearest test:", each only when it has something, then the declaration's file whole, and exits 0.
Sees: "Downstream:" names each class with its file, as `Payments (app/Shop/Payments.sharp)`, one step from the declaration's file unless `--depth` says more.
Sees: "Related tests:" names the test files that use the declaration, or an event or a listener under "Events:". "Nearest test:" names the one test file in the folder nearest to the declaration's, with its test modules and the signature of its first `[Test]` method under it.
Goes to: the shell.

## Read the code a call runs
Sees: `sharp trace Checkout.pay` prints "# App.Shop.Checkout.pay, called by Commands.main (app/Commands.sharp:11)", then each file the call reaches under `=== app/Shop/Checkout.sharp ===`, with the methods that run, a `dispose` the container runs among them, the fields and the constructors of their class, and their line numbers, then "Complete: every method of the project the code above calls is printed.", and exits 0.
Sees: in each class, "not run: refund, close" names the methods left out, and "not read: orders, users" the static fields, or "not printed:" when the answer is not complete.
Sees: past 28,000 characters, or the `--limit` given, "Called too, on the next pages:" names the other methods, the nearest first, and the last line is "Page 1 of 3, the nearest calls first. To read on, run `sharp trace Checkout.pay --page 2` to `--page 3` together.". The last page says "Complete:". A method the whole project calls is named after "Called too, and helpers of the whole project:".
Sees: `sharp trace Checkout.pay StripePayments.charge`, where several classes are `Payments`, prints the code of `StripePayments` alone among them.
Sees: `sharp trace Basket.pay`, where no Basket has a `pay`, prints the error with the nearest names, then the code of each `pay` of the project, up to three. With more it prints their names, and exits 1.
Sees: `sharp trace Basket.refund`, where nothing has a `refund`, prints the error with the nearest names and "The project starts at App.Web.main.", and exits 1.
Sees: `sharp trace "/orders/{id}"` prints `# "/orders/{id}" (app/Paths.sharp:12), used in Web.main (app/Web.sharp:20)`, the call that registers the route, then the code of the method it runs and of the guard of its group.
Sees: `sharp trace "the cart is empty"` prints the method that throws that message, after the ones that call it.
Sees: `sharp trace app/Shop/Checkout.sharp:12`, as an error names a place, prints the method that holds the line, as by its name.
Sees: `sharp trace` alone prints the code the project's `main` runs.
Sees: last, the lines of `app/Module.sharp` that build the services the printed code takes, as `singleton Payments = StripePayments;`.
Goes to: the shell.

## Draw a machine
Sees: `sharp debug machine App.New.Door` prints a Mermaid state diagram, and exits 0.
Goes to: the shell.

## Check the effects
Sees: `sharp debug effects` with no report file prints that `<REPORT>` is required, and exits 2.
Goes to: the shell.

## Inspect the extensions
Sees: `sharp debug extension list` prints "No external extensions are configured.", and exits 0.
Goes to: the shell.

## Read the guide
Sees: `sharp guide` prints each topic with one line on it, and exits 0. `sharp guide async` prints that topic, and the names of its parts.
Goes to: the shell.

## Ask for a topic that isn't there
Sees: `sharp guide asinc` prints "No topic `asinc`. The nearest are: async.", and exits 1.
Goes to: the shell.

## Learn from a failed build
Sees: after the errors, one line, as "To read how these work: sharp guide async, sharp guide access-modifiers". It names each topic once, the one with most errors first, and three at most.
Goes to: the shell.

## Get shell completions
Sees: `sharp completions zsh` prints the completion script, and exits 0.
Goes to: the shell.

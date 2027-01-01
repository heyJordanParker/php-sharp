# sharp

- The commands: Bun's command line. A command is a verb, its options, then what it acts on, as `sharp add npm:zod`. An action that Bun has takes Bun's word and option. (not built)
- Several projects under one lock: Cargo's virtual workspace. `members`, one lock at the root, a command at the root acts on every member, and one in a member acts on that member.
- Migrations: Entity Framework Core. `migrations add` and `database update`.
- Laws: Dafny. The verifier runs inside the compiler on every build, asks Z3, takes its proof as final, and stops a proof by the solver's own count of steps.
- How a watch learns of a change: Syncthing. It listens to the file system's events, and compares at intervals for the ones that never come.
- What a save works out again: rust-analyzer's salsa. Each answer is worked out once per change and shared, and installed packages are durable inputs, checked again only when the installed set changes.
- What each word is: the semantic token types of the Language Server Protocol.
- A method's condition: Ada 2012's `Pre`, shown at each call as SPARK does.
- Dependency injection: .NET's. `singleton`, `scoped` and `transient` services, given through constructors.
- A test on the real thing: Blood's `blood test`. The test module names the real effect, since only a module creates one, and the test runs among the others.
- How tests run and report: .NET's test platform, behind `dotnet test`, as it prints for an agent.
- Which tests run again: Bazel's `bazel test`. A test whose inputs are the ones it last passed with is not run. A failed test, and one with an external dependency, always runs. PHP# reads each test's inputs from the code, by rapid type analysis, where Bazel reads them from a BUILD file.
- A project's own checks: Roslyn's analyzers. An analyzer gets the program as the compiler read it, an attribute's arguments included, and never runs the program's code.
- The language's guide: Rust's. The installed version carries its own books, as `rustup doc` opens them, and a failed build names the text that explains its errors, as rustc's `rustc --explain` line does.
- How an error reads: the Rust compiler. The message, the file and line, the line of code with a mark under each part, then the note and the help. An agent gets what a person gets.
- Questions about the code: gopls. A name is written as the code writes it, `go_symbol_references` gives each use with its line, and `go_package_api` gives what a package offers.
- Edits to the code: gopls's Rename. It checks that the code still builds before it changes a file.
- Which mistakes stop a build: the Go compiler. It has errors and no warnings.

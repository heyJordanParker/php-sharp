# Every command, today and after, beside Bun's own

```diff title="Packages"
- sharp add package <name> [--feature <name>]
+ sharp add [<registry>:]<name>[@<version>] [--feature <name>]      bun add
- sharp remove package <name> [--feature <name>]
+ sharp remove [<registry>:]<name> [--feature <name>]               bun remove
- sharp restore [--locked | --frozen]
+ sharp install [--frozen-lockfile | --skip-lockfile-check]         bun install
  sharp update [[<registry>:]<name>]                                bun update
- sharp list package
+ sharp list                                                        bun list
- sharp list package --outdated
+ sharp outdated                                                    bun outdated
- sharp list package --vulnerable
+ sharp audit                                                       bun audit
  sharp why [<registry>:]<name>                                     bun why
  sharp init                                                        bun init
- sharp auth login <host> [--token <token> | --username <name> --password <password>]
+ sharp login <host> [--token <token> | --username <name> --password <password>]
- sharp auth logout <host>
+ sharp logout <host>
```

```diff title="A project"
- sharp new web|console <name>
+ sharp create web|console <name>                                   bun create <template> <folder>
- sharp new key
+ sharp key generate
- sharp build [<path>...] [--staged] [--stdin-input <path>] [--reporting-format <format>]
+ sharp check [<path>...] [--staged] [--stdin-filepath <path>] [--reporting-format <format>]      bun check
- sharp build [--watch] [--reporting-format <format>]
- sharp publish [--container [--registry <host>] [--tag <tag>]... [--platform <list>] [--archive <file>]]
+ sharp build [--watch] [--reporting-format <format>]                                           bun compile
+             [--image [--registry <host>] [--tag <tag>]... [--platform <list>] [--archive <file>]]
- sharp run [--urls <url>] [--no-build] [<file> [<argument>...]]
- sharp watch [--urls <url>] [<file> [<argument>...]]
- sharp task [<name> [<argument>...]]
+ sharp run [--watch] [--port <port>] [--hostname <host>] [--no-build] [<task or file> [<argument>...]]   bun run, without --hostname
- sharp test [--all] [--filter <name>] [--no-run] [--test-timeout <seconds>] [--maximum-failed-tests <n>] [--output <level>]
+ sharp test [--all] [-t | --test-name-pattern <pattern>] [--no-run] [--timeout <milliseconds>] [--bail[=<n>]] [--output <level>]   bun test
- sharp format [<path>...] [--verify-no-changes] [--staged] [--stdin-input <path>]
+ sharp fmt [<path>...] [--check] [--staged] [--stdin-filepath <path>]                            bun fmt
  sharp convert <path>... [--dry-run]
```

```diff title="Code, data, and every command"
  sharp show <name> [--uses]
  sharp rename <name> <new name>
  sharp move <name> <namespace>
- sharp migrations add <name>
+ sharp migrate create <name>
- sharp database update [<migration>]
+ sharp migrate [--to <migration>]
- sharp debug cst <file> [--tokens | --names | --json] and 13 options for errors and fixes
+ sharp debug cst <file> [--tokens | --names | --json]
- sharp debug outline <path>... [--json] [--stdin-input]
+ sharp debug outline [<path>...] [--json] [--stdin-filepath <path>]
  sharp debug machine <name>
  sharp debug effects <report>
- sharp debug list-files [--zero-terminate]
+ sharp debug files [--zero-terminate]
- sharp debug extension list [--json]
- sharp debug extension validate
+ sharp debug extensions [--check] [--json]
  sharp completions <shell>
  sharp help [<command>]

  every command
- --workspace <folder>
+ --cwd <folder>                                                    bun --cwd
  --threads <n>  --colors <when>  --no-extensions  --no-version-check  --help  --version
  --php-version <version>  --allow-unsupported-php-version
```

- **A registry's name is its key in `sharp.toml`:** `npm:`, `crate:`, `go:` and `conda:`. A name without one is Packagist's, as today. `sharp list` prints each package by this name, so what it prints can be typed.
- **An option stands before or after its command,** as in Bun: `sharp --watch run` is `sharp run --watch`.
- **`sharp init`** does what it does today: it writes `sharp.toml` from the `composer.json` in the folder. Where there is none, its error names `sharp create`.
- **`sharp migrate`** applies each pending migration, and `--to` goes to one of them, as `database update <migration>` does today.
- **`sharp debug files` and `sharp debug extensions`** name what they print, as `debug outline` does. `--check` validates the extensions, as `extension validate` does today.
- **`sharp check`** takes the whole project when no path is given.
- **`--frozen-lockfile`** is today's `--locked`: it stops when `sharp.lock` no longer fits `sharp.toml`. **`--skip-lockfile-check`** is today's `--frozen`: it installs the lock as it stands.
- **`--port` and `--hostname`** are the two parts of `--urls`, with the same defaults.
- **`--test-name-pattern`** is a regular expression, as Bun's. A plain name still matches as it does today.
- **`--timeout`** is in milliseconds, 60,000 unless it is given. `--bail` alone stops at the first failure, and without it a run stops at 20, as today.

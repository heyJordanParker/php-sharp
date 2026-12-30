# A command takes several values for its last argument

## Request

None from the language owner directly. Rulebook's PHP# rewrite, which he ordered as "Rulebook rewrite as a 100% deterministic PHP# library and thin CLI", gives `rulebook check` several paths, as Biome's and ESLint's checks take them. The rulebook agent hit this and filed it.

## Related requests

> a ton of agents are waiting on you. What's the blocker?

The language owner, 12-30, on the rulebook rewrite. This is one of the three PHP# parts it waits on.

## Problem

A developer or a pre-commit hook names several files to `rulebook check`, and the command refuses the second one:

```text
$ rulebook check a.ts b.ts
Unrecognized argument 'b.ts'.
Run 'check --help' for its options.
```

So a hook that checks 20 staged files starts the program 20 times, and rulebook's `check` takes one path until this ships.

## Why

A PHP# command line program can take a list of files in one call, as every checker its users know does.

## Goal

none

## Current state

`Commands.invoke` in `sharp/composer/library/Sharp/System/Commands.sharp` keeps one name per `[Argument]` parameter, stores one token under each, and refuses the next token once each name holds one. `Internal.parseAs` then maps the values onto the options' constructor.

## Root cause

1. The rulebook agent ran `rulebook check a.ts b.ts` on its PHP# rewrite and met `Unrecognized argument 'b.ts'`.
2. `Commands.invoke` gives each `[Argument]` parameter one token and never reads the parameter's type.

**Root cause:** `Commands` was modelled on one value per argument, so an argument's type has no say in how tokens are split.
**Also causes:** nothing else; `sharp` parses its own arguments with clap in Rust.
**Proof:** the refusal above, from the line in `Commands.invoke` that refuses a token once every argument holds one.
**Decided by:** php#

## Solution

The last `[Argument]` of a command's options can be a `List<string>`, and it takes every remaining value, as clap's last positional `Vec<String>` does.

## Ways

| What is wanted | CURRENT | List type (picked) | `[Argument(many: true)]` | `Commands.rest` list |
|---|---|---|---|---|
| `check a.ts b.ts` takes both | no | yes | yes | yes |
| One place says it | yes | yes | no | no |
| Options keep their types | yes | yes | yes | no |
| `--help` shows the list | no | yes | yes | no |

- CURRENT refuses `b.ts`, shown above.
- The attribute says "many" twice, once in the attribute and once in the type, so the two can disagree.
- A `rest` list is a second way to reach arguments beside the options class, and `--help` cannot name it.

## User's perspective

A developer writes the list in the options class they already write, and the command takes every path. Nothing they wrote before changes.

## UX

The rulebook agent writes:

```sharp
public class CheckOptions
{
    public CheckOptions(
        [Argument] public List<string> paths,
        public bool staged = false,
    ) {}
}
```

`rulebook check a.ts b.ts --staged` hands `paths` as `["a.ts", "b.ts"]` and `staged` as `true`. Help prints the list with three dots, as clap does, in the style `Commands` already prints:

```text
$ rulebook check --help
Check the files you name.
  <paths>...
  --staged <bool> (default: false)
```

- A list with no default is required, so `rulebook check` alone prints `Required argument missing for command: 'check'.`
- A list with a default, such as `= []`, is optional and prints as `  [<paths>...]`.
- An option may stand before the values as `--staged=true`, or after them.

No UX.md changes.

## Architecture

Before: tokens, then `Commands.invoke`, which gives one token to each argument, then `Internal.parseAs`.
After: the same, and `Commands.invoke` gives every token after the earlier arguments to a list argument.

`Commands.checkArgumentOrder`, called by `add`, already refuses a required argument after an optional one. It also refuses, with these errors:

```text
`CheckOptions.paths` takes every remaining value, so it is the last argument.
`CheckOptions.paths` is a List<int>; an argument list holds strings.
```

The case that needs each: an argument after a list would never get a value, and arguments are strings on the command line.

1. One Precedent, clap, copied for this case. Nothing bespoke.
2. `Commands` already copies clap's shape of positional arguments and `--` options, and still does.
3. The fact is the parameter's type, stored once in the options class; the split of tokens follows from it.
4. Today's Architecture supports it: `Internal.parseAs` maps a list of strings onto `List<string>` already.
5. One call, `Commands.add`, as before.

No data or files added or moved. No Decision.

### Breadboard

none

## The standard library, `sharp/composer/library`

### Capabilities

Sharp.System has no Capabilities.md. The line this work gives it:

```diff
+ A command's last argument can take several values.
```

### Precedent

clap: a positional `Vec<String>` with `num_args(1..)` is the last positional, collects every remaining value, and prints as `<PATHS>...`.

### API

Sharp.System has no Module.md. No call changes: `Commands.add<TOptions>` accepts a last `[Argument] List<string>` parameter.

### Depends on

`Internal.parseAs`

## Related work

Decisions: none
Designs: none
Other projects: rulebook's `check` takes the list once this ships.

## Overlaps

none

## Verification

Commands tests in the library, each failing first:

- `check a.ts b.ts` gives `["a.ts", "b.ts"]`; `check a.ts b.ts --staged` and `check --staged=true a.ts b.ts` give two paths and `true`.
- `check` alone is refused as missing; with `= []` it gives an empty list.
- `--help` prints `  <paths>...`, and `  [<paths>...]` with a default.
- A list before another argument, and a `List<int>` argument, throw the two errors when `add` is called.

## Done when

On a PHP# with this change, `rulebook check a.ts b.ts` checks both files in one call, and `rulebook check --help` prints `  <paths>...`.

## Revisions

1. First revision.

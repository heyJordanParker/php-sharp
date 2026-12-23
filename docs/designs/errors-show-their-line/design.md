# A build error shows an agent the line of code it is about

The thread is #th_kyvl2zr7p2tx.

## Problem

An agent that gets a build error opens the file to see the line before it can fix it. A person sees the line at once, because `sharp build` prints it for them. For an agent it picks a shorter form. How often an agent opens a file for this is unknown.

The same error, on 0.24.148. An agent under Claude Code gets this:

```text
app/Commands.sharp:14:41: error[too-few-arguments]: Too few arguments provided for method `Word.text`.
 = Expected at least 1 argument(s) for non-optional parameters, but received 0.
 = Help: Provide all required arguments.
```

A person gets this:

```text
error[too-few-arguments]: Too few arguments provided for method `Word.text`.
   ┌─ app/Commands.sharp:14:41
14 │         this.console.writeLine(Word.text());
   │                                ---------^^
   │                                │        More arguments expected here
   │                                For this method call
   = Expected at least 1 argument(s) for non-optional parameters, but received 0.
   = Help: Provide all required arguments.
```

Source, the language owner on 12-23, "yes, definitely" to: "Each error shows the line of code it is about. An agent then fixes it without opening the file. It copies the Rust compiler."

## sharp

### Capabilities

```diff
  ## Build
+ - A PHP# developer can see the line of code each error is about.
```

Every other line is unchanged.

### Precedent

```diff
+ - How an error reads: the Rust compiler. The message, the file and line, the line of code with a mark under each part, then the note and the help. An agent gets what a person gets.
```

### API changes

```diff
  default_reporting_format()
    MAGO_REPORTING_FORMAT, when set
    GitHub Actions and GitLab CI: their own formats
-   Claude Code, Codex, Gemini and OpenCode: medium
    everyone else: rich
```

`--reporting-format` keeps every format it has, `medium` among them.

### Depends on

unchanged.

## Overlaps

none. #th_sxwhy5pwly3f, what an agent learns only from errors, is about the text of `AGENTS.md`.

## UX changes

```diff
  ## Build a project
- Sees: `sharp build` prints INFO lines ending "Compiled 2 PHP# files into .sharp/.", and exits 0. A type error prints the file, the line and what was expected, and exits 1.
+ Sees: `sharp build` prints INFO lines ending "Compiled 2 PHP# files into .sharp/.", and exits 0. A type error prints the file, the line of code with a mark under each wrong part, and what was expected, and exits 1.
```

The rest of that line is unchanged. `sharp test`, `sharp run`, `sharp watch` and `sharp build --watch` print the same errors.

## Architecture

1. **One Precedent?** Yes, the Rust compiler, which has one form for everyone.
2. **Does each Precedent still hold?** Yes.
3. **From first principles:** the reader needs the message, the place and the code there. All three are already in every error.
4. **Does today's Architecture support that?** Yes. The form exists, and one branch keeps it from agents. This deletes that branch and `is_slop_environment`.
5. **One call per action?** Yes.

### What it costs

The error above is 579 bytes in place of 258. An agent that opens the file to see the line reads more than that. A build with many errors prints about twice as much. Nobody has asked for a limit, so this adds none.

## Verification

1. With `CLAUDECODE=1`, a build with one error prints the line of code and the mark. The same with `CODEX_SANDBOX`, `GEMINI_CLI` and `OPENCODE_CLIENT`.
2. An error with a second place in another file prints both lines of code.
3. With `GITHUB_ACTIONS=1` and with `--reporting-format json`, the output is byte for byte what it was.

## Done when

1. Under Claude Code, each error of `sharp build`, `sharp test` and `sharp run` shows its line of code with a mark under the wrong part.
2. An error with a second place shows that line too.

## Revisions

1. First version.

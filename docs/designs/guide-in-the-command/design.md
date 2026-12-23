# sharp guide prints how a part of the language works

The thread is #th_ksb24wap25kh.

## Problem

An agent that starts on PHP# writes another language's habits, and corrects them one build error at a time. The language is described in `docs/spec.md`, about 610,000 characters, which no release holds. It is written for whoever builds the language. How many builds this costs is unknown. In the sessions of 12-09 to 12-23, `too-wide-member` stands in 54, `php-function` in 23 and `async-needs-await` in 11.

Source: the language owner, 12-23, on "sharp guide teaches the language. An installed PHP# holds no text about PHP# today, so an agent learns it from errors. The pages come from the spec. It copies rustup doc, from Rust.": "sure, love it".

## sharp

### Capabilities

```diff
  ## Inspect
+ - A PHP# developer can read how a part of the language works, with no network.
+ - A PHP# developer can see which part of the guide explains a build error.
```

Every other line is unchanged.

### Precedent

```diff
+ - The language's guide: Rust's. The installed version carries its own books, as `rustup doc` opens them, and an error names the text that explains it, as rustc's "For more information about this error, try `rustc --explain E0308`" does.
```

One deviation: `rustup doc` opens a browser. `sharp guide` prints Markdown, because its reader is an agent in a shell.

### API changes

```diff
+ sharp guide [<topic>]
```

### Depends on

`docs/spec.md`, which the build of `sharp` puts into the binary.

## Overlaps

- **`docs/spec.md`** owns every word. The command adds none.
- **#th_sxwhy5pwly3f** writes the AGENTS.md of a new project. It will name `sharp guide`, and hold no language rule itself.

## UX changes

```diff
+ ## Read the guide
+ Sees: `sharp guide` prints each topic with one line on it, and exits 0. `sharp guide async` prints what to write, an example that builds, then the rules, and the names of its parts.
+ Goes to: the shell.
+
+ ## Ask for a topic that isn't there
+ Sees: "No topic `effect`. The nearest are: effects, events.", and exits 1.
+ Goes to: the shell.
+
+ ## Learn from a failed build
+ Sees: after the errors, one line: "To read how these work: sharp guide async, sharp guide access-modifiers". It names each topic once, the one with most errors first, and three at most.
+ Goes to: the shell.
```

```text
error[async-needs-await]: ...
error: found 3 issues: 3 error(s)
To read how this works: sharp guide async
```

## Architecture

1. **One Precedent?** Yes, Rust's books and the line its errors end with.
2. **Does each Precedent still hold?** Yes. The spec's examples stay checked as Rust's doctests are.
3. **From first principles:** one text, the piece of it a reader needs, and a pointer to it at the moment the reader is wrong.
4. **Does today's Architecture support that?** Not yet. The spec has 35 sections, and few have parts. "Effects" alone is 61,000 characters, about 15,000 tokens. Most sections open with a rule and not with what to write.
5. **One call per action?** Yes.

**An agent finds the guide by its first error.** That reaches every project on the day it updates PHP#, with no file added to it. Each error code of a language rule names its topic, beside its text in the code. A check in `sharp/bin/spec` fails when such a code names no topic, or one that isn't there. `sharp --help` lists the command too.

**A topic opens with what to write.** Its first paragraph says it in one to three sentences, and its first example builds. The rules follow. What only a builder of PHP# or a project with plain PHP needs, such as which `extern` line wins, moves under a heading of its own, so it is a topic of its own. No rule changes. The openings are new sentences in the spec, and its readers get them too.

**The order of the work** is the order in which agents meet the errors. The topics of the 20 codes that stand in most sessions are written first. All are written before the push.

**A page has 6,000 characters at most.** A longer part is split by headings. A check in `sharp/bin/spec` fails when a part grows past that, or when two headings give one topic name. A topic's name is its heading in lowercase with hyphens. Its line in the list is its first sentence, up to 80 characters.

**What a page leaves out:** the example markers, which only our checks read. A link to a section prints as its topic's name.

The text adds about 0.6 MB to a binary of 259 MB.

## Verification

1. **The core:** for each error code of a language rule, a test builds the spec's refused example, reads the topic the build names, and finds there an example that builds and holds what the error asks for.
2. Every line of the spec but the markers is in exactly one topic, and every rule of the spec before the change is in it after.
3. In a container with no network and no project, `sharp guide async` prints its page.
4. **Whether it teaches** shows in the sessions of agents who write PHP# apps. Before the release, count for each of the 20 codes the builds that failed with it again after a first failure. Count the same two weeks after. A topic whose code did not drop is rewritten.

## Done when

1. `sharp guide` lists its topics, and `sharp guide` with a topic prints that part, opening with what to write and an example that builds.
2. A failed build names the topics of its errors.
3. It prints the version that is installed.
4. An unknown topic names the nearest ones.
5. No page is longer than 6,000 characters.

## Revisions

1. First version.
2. A failed build names the topic. Each topic opens with what to write, in the order agents meet the errors, and the repeated failures are counted before and after.

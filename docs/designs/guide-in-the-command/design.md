# sharp guide prints how a part of the language works

The thread is #th_ksb24wap25kh.

## Problem

An agent that starts on PHP# writes another language's habits, and corrects them one build error at a time. The language is described in `docs/spec.md`, about 610,000 characters, which no release holds. How many builds this costs is unknown.

Source: the language owner, 12-23, on "sharp guide teaches the language. An installed PHP# holds no text about PHP# today, so an agent learns it from errors. The pages come from the spec. It copies rustup doc, from Rust.": "sure, love it".

## sharp

### Capabilities

```diff
  ## Inspect
+ - A PHP# developer can read how a part of the language works, with no network.
```

Every other line is unchanged.

### Precedent

```diff
+ - The language's guide: `rustup doc`. The installed version carries its own reference, and a topic opens its page.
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
+ Sees: `sharp guide` prints each topic with one line on it, and exits 0. `sharp guide effects` prints that part of the spec with its examples. A topic with parts prints its opening and the names of its parts.
+ Goes to: the shell.
+
+ ## Ask for a topic that isn't there
+ Sees: "No topic `effect`. The nearest are: effects, events.", and exits 1.
+ Goes to: the shell.
```

```text
$ sharp guide effects
# Effects
An effect is anything a method does beyond computing its result: database, network, files, ...

Parts: effects-of-plain-php, effects-in-tests, ...
```

## Architecture

1. **One Precedent?** Yes, `rustup doc`.
2. **Does each Precedent still hold?** Yes. The spec's examples stay checked as Rust's doctests are.
3. **From first principles:** one text, and the piece of it a reader asked for.
4. **Does today's Architecture support that?** Not yet. The spec has 35 sections, and few have parts. "Effects" alone is 61,000 characters, about 15,000 tokens, which is too much for one answer. So the spec gets headings before the command is built.
5. **One call per action?** Yes.

**The spec's headings.** Every part of more than 6,000 characters is split by headings at the topics it already has. No rule, sentence or example changes. A sentence only moves when its topic is elsewhere in the same section. A check in `sharp/bin/spec` fails when a part grows past 6,000 characters, or when two headings give one topic name.

**A topic's name** is its heading in lowercase with hyphens. Its line in the list is the first sentence under the heading, up to 80 characters.

**What a page leaves out:** the example markers, which only our checks read. A link to a section prints as its topic's name.

The text adds about 0.6 MB to a binary of 259 MB.

## Verification

1. **The core:** every heading of the spec is printed by exactly one topic, and the topics together hold every line of the spec but the markers.
2. The words of the spec before and after the split are the same.
3. In a container with no network and no project, `sharp guide effects` prints its page.

## Done when

1. `sharp guide` lists its topics, and `sharp guide` with a topic prints that part with an example that builds.
2. It prints the version that is installed.
3. An unknown topic names the nearest ones.
4. No page is longer than 6,000 characters.

## Revisions

1. First version.

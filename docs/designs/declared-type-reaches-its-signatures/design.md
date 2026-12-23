# A type that is declared reaches every signature that names it

## Problem

A PHP# developer writes a class whose method takes a type that doesn't parse yet, and builds. The build says the type is missing, which is right. They mend the type and build again, and it still says "Cannot find type", in a file that is correct. Every later build says the same until they delete `.sharp` or edit the file that names the type. The same happens when they write the class first, build, and then create the file of the type. An agent that meets it searches its correct code for a fault that isn't there. How often it happens is unknown. I hit it twice in a row while writing one small program.

**Source:** my own run on the released 0.24.125, and again on the released 0.24.136.

**What I ran on 0.24.136**, in a new console project. `Row` names `UserId`, the first build has a parse error in `UserId`, and the second has it mended. The numbers count "Cannot find type".

| `Row` names the type in | Broken | Mended | Built again | Built with no `.sharp` |
| --- | --- | --- | --- | --- |
| a method's parameter | 1 | 1 | 1 | 0 |
| a method's parameter, the type imported from another namespace | 1 | 1 | 1 | 0 |
| a property | 1 | 1 | 1 | 0 |

A type created after the first build gives the same counts for a parameter and a property. A type named only inside a method's body clears.

**A class that extends or implements the late type gets worse errors.** `Order : Item` is correct, and is told "Class `Order` cannot implement non-interface type `Item`". `Order : Priced` without the method `price` is told "Nothing uses `Priced`", and nothing about `price`.

**A plain PHP class of the same name keeps the wrong errors too.** When a PHP# type is written beside it, only a build with no `.sharp` reports the plain class as `duplicate-definition`.

**Root cause:** the compiler keys a type that no file declares by its lowercase name, `app\userid`, because a plain PHP class is found in any case. It keys a declared PHP# type by its exact name, `App\UserId`. When the type is declared, the build looks for what names it under the exact key alone, and `Row` is recorded under the lowercase one. A second step loses the lowercase key even when it gets it: `get_invalid_symbols`, which finds the children of a changed parent, first drops every name that no class holds.

I checked that cause with a control. The same three programs with every name in lowercase, `app.userid`, have one key for both states, and each clears on the build that mends the type.

**Why it exists:** a fix of 12-12 met the same two keys. It added the lowercase key in `recheck`, in the step that picks which files to analyze again, and not in the step before it that picks which signatures to read again. So `Row` is analyzed again, against the signature read while the type was missing.

## sharp

### Capabilities

unchanged. "A PHP# developer can check a project." is lost in this case, and comes back.

### Precedent

unchanged: rust-analyzer's salsa, from the line "What a save works out again". A name that was looked up and not found is an input too, so declaring it reaches every answer that read its absence.

### API changes

none.

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes. No part is added.
2. **Does it still hold?** Yes.
3. **From first principles:** one set says what an edit changed, and every later step works from it. A type that appears or disappears changes two keys: its own, and the one its name had while no file declared it.
4. **Does today's Architecture support that?** Yes. `recheck` in `crates/orchestrator/src/service/incremental_analysis.rs` builds that set once, as `diff`, and every later step reads it: which children a changed parent has, which signatures are read again, which answers changed, and which files are analyzed again. Today only the last one adds the second key, on its own.

### The set of changes holds both keys

`recheck` will add the lowercase key of each type the edit declared or removed to `diff`, where the set is built. No case is left out: when a plain PHP class holds that key, the class changes too, because its name now has two declarations or one again.

Two exceptions go, so that every step works from the same set:

- `get_invalid_symbols` in `crates/codex/src/reference.rs` will no longer drop a changed name that no class holds.
- The lowercase lookup in `readers_of_changed` is deleted. A changed class is itself read again there, which is how the plain class gets its `duplicate-definition`.

A type that was declared before and after the edit adds nothing, so a save inside a type costs what it costs today.

**Rejected:**

- **Add the lowercase key to the signature step as well.** The next step that reads the set would miss it again, as this one did.
- **Leave the lowercase key out while a plain PHP class holds it,** as revision 1 did. `Row` is recorded under that key, so it would keep the errors of the plain class.
- **Key a missing type by its exact name.** A plain PHP class named in another case would then never reach what names it.
- **Analyze every file again when a type is declared.** A new file on a large project would cost a whole build.

**Tried before this revision.** I built the change on master's 0.24.140 in a throwaway copy, with a test that compares each rebuild with a full analysis of the same files. It covers every mix of these:

- `Row` uses the type as a parameter, a return type, a `List<UserId>`, a property, inside a body, as its parent, and as its parent's parent.
- The type is an open class, an abstract class or an interface.
- It starts with a parse error, missing, as a plain PHP class of the same name, or as one whose name differs in case.
- It is then declared, another file is edited, and the declaration is undone.

| | Rebuilds that differ from a full analysis |
| --- | --- |
| Today | 120 of 252 |
| With the change | 0 of 252 |

The other 272 tests of the orchestrator and all 1494 of the codex pass with it.

## Verification

In `crates/orchestrator/tests/incremental_analysis.rs`, each compared with a full analysis of the same files:

- Fails today: the mix above, every case of it.
- Fails today: a parameter whose type is imported from another namespace, mended and created late.
- Passes today, and must stay: `test_watch_a_removed_class_analyzes_again_only_the_files_that_name_it`, which holds the exact files analyzed again.
- A save inside a type that was declared before and after analyzes again the same files as today.

## Done when

Each line passes before the push to master, on the `sharp` its CI run built, in a new console project, with `.sharp` kept.

1. A method's parameter names a struct with a parse error, and `sharp build` reports it missing. The struct is mended, and `sharp build` no longer prints "Cannot find type".
2. The same with the struct in another namespace, named through `import`.
3. The same with a property of that type.
4. The same with the struct's file created after the first build.
5. `Order : Item` is built, then `Item` is created as an abstract class, and `sharp build` exits 0. `Order : Priced` without `price` is built, then the interface `Priced` is created, and `sharp build` says `Order` does not implement `price`.
6. `Row` uses a plain PHP class `UserId`, then a PHP# `UserId` is created beside it, and `sharp build` prints what a build with no `.sharp` prints.
7. `benchmark/speed.php` counts no more instructions for a build after an edit than the commit before the fix.

## Revisions

1. First version.
2. No exception to the set of changes, so a child class and a plain PHP class of the same name are covered. Tried in code first.

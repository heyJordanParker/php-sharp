# One command renames a declaration and every use of it

The thread is #th_wkp3ogfk2qku.

## Problem

An agent that renames a method searches for each use, edits each file, builds, and repeats on every error. PHP# can move a class to another namespace with `sharp move`, and has no command for any other such edit. How often agents make each kind of edit is unknown.

Source: the language owner, 12-23, "I want to have an edit function that allows for typical agentic work that would be slow – stuff like renames & whatnot that would take .1 seconds with a LSP server but agents would need dozens of operations for".

## sharp

### Capabilities

```diff
+ - A PHP# developer can rename a declaration and every use of it.
+ - A PHP# developer can reorder a method's parameters, or drop an unused one, at every call.
+ - A PHP# developer can replace every call of a method by its body, and delete the method.
  - A PHP# developer can move a class into another namespace.
  - A PHP# developer can move every class of a namespace into another namespace.
```

Every other line is unchanged.

### Precedent

```diff
+ - Edits to the code: gopls's Rename, Remove unused parameter, Move parameter and Inline call. Each checks that the code still builds before it changes a file.
```

Three kinds of gopls's edits are left out, because an agent writes them in one edit of one file: extracting a function, filling a struct or a switch, and adding a test.

### API changes

```diff
  sharp move <class or namespace> <namespace>
+ sharp rename <name> <new name>
+ sharp parameters <method> <name>...
+ sharp inline <method>
```

`<name>` is written as in `sharp show`. `sharp rename "Order.total(currency)" code` renames a parameter. `sharp parameters` lists the parameters that stay, in their new order.

### Depends on

unchanged.

## Overlaps

- **#th_blsgs6u6yt24, `sharp show`,** owns the function that finds a declaration and every use with its place. It is built first.
- **`sharp move`** keeps its command. It moves onto the same function and the same check, so the four edits are one system. #th_bemoc7ra4hyt, its crash on views, is fixed by that.

## UX changes

```diff
+ ## Rename a declaration
+ Sees: `sharp rename Order.total grandTotal` prints "Renamed App.Shop.Order.total to grandTotal: 23 uses in 9 files.", then each name in a string it left alone, and exits 0.
+ Goes to: the changed files.
+
+ ## Change a method's parameters
+ Sees: `sharp parameters Order.total digits currency` prints "Changed App.Shop.Order.total(digits, currency): 23 calls in 9 files.", and exits 0. A parameter that is left out and still used is refused.
+ Goes to: the changed files.
+
+ ## Inline a method
+ Sees: `sharp inline Order.sum` prints "Inlined App.Shop.Order.sum: 4 calls in 2 files.", and exits 0. A body that can't stand at a call is refused, with the call and the reason.
+ Goes to: the changed files, without the method.
+
+ ## Make an edit that would break the build
+ Sees: the error the build would give, with its file and line, then "No file changed.", and exits 1.
+ Goes to: stays.
```

```text
$ sharp rename Order.total sum
app/Shop/Order.sharp:31:19: error: `Order` already declares `sum`.
No file changed.
```

## Architecture

1. **One Precedent?** Yes, gopls.
2. **Does each Precedent still hold?** Yes.
3. **From first principles:** an edit is a set of text changes at places the compiler knows. It is right when the build accepts the result and each name still means what it meant.
4. **Does today's Architecture support that?** `sharp move` finds names by reading the text of every file again, so it is rebuilt on the stored analysis.
5. **One call per action?** Yes, one command for each edit.

One edit runs in five steps:

1. Load the stored analysis and bring changed files up to date in memory.
2. Find the declaration and every use. Errors in a file it would change refuse the edit, because a use there may be missed.
3. Make the text changes in memory.
4. Analyze the changed files and everything that uses them. A new error, or a name that now means another declaration, refuses the edit.
5. Write each file by renaming a finished copy over it, and print the result.

What it does in each special case:

- **A method that implements an interface** is refused, and the message names the interface's method. Renaming that one renames every implementation, as gopls does.
- **A declaration of a package or of the library** is refused.
- **A struct's field names a key of its JSON, and a table's property names its column.** The edit succeeds and prints one line for it: "`total` is also a key of the JSON of `Order`. Add `[Key("total")]` to keep it."
- **A name in a string** is printed with its place and never changed, as `sharp move` does.
- **Two edits at once** wait for each other on the build's lock.

**Cost.** In a new project a save takes 0.08 s, so an edit is about that. On the frozen project, loading alone takes about 0.25 s today, so 0.1 s is out of reach there until #th_d7nqt43vtme4 makes loading faster. No process stays running between edits.

## Verification

1. **The core:** rename one of two methods with the same name in different classes. Only its uses change, and the build passes.
2. Each refusal leaves every file's bytes as they were: a taken name, an implementation, a library's method, a used parameter, a name that would hide another.
3. In a copy of the frozen project, rename 50 methods, one after another. The build reports the same errors after each as before it, with the new names.
4. Every test of `sharp move` passes unchanged, and a namespace with a view moves.

## Done when

1. One command renames a method used in many files, and `sharp build` passes after it.
2. A rename to a name that is taken changes nothing and says why.
3. A rename takes about 0.1 s in a new web project, and less than 1 s on the frozen project.

## Revisions

1. First version.

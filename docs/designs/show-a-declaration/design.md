# sharp show answers what a declaration is and who uses it

The thread is #th_blsgs6u6yt24.

## Problem

An agent that changes a method first needs its types and every caller. PHP# has only `sharp debug outline`, which lists one file and no callers. So the agent searches the text, reads whole files, and also finds other methods of the same name. How many searches an agent makes is unknown.

Source: the language owner, 12-23, on "sharp show answers questions about the code. An agent asks for a method and gets its types and every caller, in place of searching the text. It copies gopls, from Go.": "yes, I was already thinking about that, I want to have that".

## sharp

### Capabilities

```diff
  ## Inspect
+ - A PHP# developer can see what a declaration is, by its name, and every use of it.
```

Every other line is unchanged.

### Precedent

```diff
+ - Questions about the code: gopls. A name is written as the code writes it, `go_symbol_references` gives each use with its line, and `go_package_api` gives what a package offers.
```

One deviation: gopls answers with one command for the declaration, one for its uses and one for a package. `sharp show` gives them in one answer while the uses fit in 50 lines, because an agent that changes a method asks for both. Past that it gives their number, and `--uses` lists them, as gopls's second command does.

### API changes

```diff
+ sharp show <name> [--uses]
```

`<name>` is `App.Shop.Order.total`, or any ending of it that names one thing, such as `Order.total`. It can be a class, a member, a function, a case or a namespace, of the project, a package or the standard library.

### Depends on

unchanged.

## Overlaps

- **`sharp debug outline`** keeps its output, which tracer reads. It answers for a file, and `sharp show` for a name.
- **#th_wkp3ogfk2qku, the edits,** needs every use of a declaration too. Both call the one function this design adds.
- **#th_ksb24wap25kh, the guide,** explains the language. `sharp show` explains one declaration.

## UX changes

```diff
+ ## Look up a declaration
+ Sees: `sharp show Order.total` prints its signature, its comment, its file and line, then each use with its file, line and text, and exits 0. A class also prints its members. A namespace prints its types.
+ Goes to: the shell.
+
+ ## Look up a declaration with more than 50 uses
+ Sees: `sharp show List` prints its members, then "5,507 uses in 812 files. List them with `sharp show List --uses`.", and exits 0.
+ Goes to: the shell.
+
+ ## Look up a declaration while the project has errors
+ Sees: after the uses, "1 more place may use it, because its type is unknown:" and each such place with its file, line and text. It exits 0.
+ Goes to: the shell.
+
+ ## Look up a name that is taken twice, or by nothing
+ Sees: a name two declarations end in prints both full names. An unknown name prints the nearest ones. Both exit 1.
+ Goes to: the shell.
```

```text
$ sharp show Order.total
app/Shop/Order.sharp:14
// The price of every line, with tax.
public Decimal total(string currency)

3 uses
app/Shop/Invoice.sharp:22       in Invoice.print        const sum = order.total("EUR");
app/Web/CartRoute.sharp:31      in CartRoute.get        order.total(visitor.currency),
tests/Shop/OrderTests.sharp:18  in OrderTests.addsTax   Expect.that(order.total("EUR") == expected);
```

```text
3 uses
...
1 more place may use it, because its type is unknown:
app/Shop/Refund.sharp:12        in Refund.print         const sum = ordr.total("EUR");
```

```text
$ sharp show total
error: 2 declarations end in `total`: App.Shop.Order.total and App.Shop.Refund.total.
```

## Architecture

1. **One Precedent?** Yes, gopls, with the one deviation above.
2. **Does each Precedent still hold?** Yes. rust-analyzer's rule for what a save works out again stays, and this reads what it stored.
3. **From first principles:** the build already resolves every name. An answer needs the declaration, and the places the resolver met it.
4. **Does today's Architecture support that?** Partly. The stored analysis holds who uses what, for each member, and the place of each call. It does not hold the place of a use that is no call, such as a property read or a type, nor a member read on a type the analyzer doesn't know. The analyzer will record both beside the call's, in the same table.
5. **One call per action?** Yes, one command with one argument.

How it runs: it loads the stored analysis, brings files that changed up to date in memory, finds the declaration, takes its users from the stored references, and reads their places. It writes nothing.

**A use the compiler can't know is never left out in silence.** On 0.24.148, a class that calls `order.total` on a misspelled type gives an error on the type and none on the call, and so does a call in a file that doesn't parse. So the answer has a second list. It holds each place that writes the member's name on a type the analyzer doesn't know, and each place that writes it as a word in a file that doesn't parse. A place in plain PHP whose type is unknown stands there too. When that list is empty, the first one is complete, and nothing is printed about it.

- A method that overrides or implements another lists the uses of both, each with the type it was called through.
- A use from plain PHP in the project is listed when the analyzer resolved it.
- A package's or the library's declaration lists the project's uses only.

**Cost.** On the frozen project, a build loads its files and its stored analysis in about 0.25 s, measured in #th_bsykcxmoxk4e. That is most of an answer there, and #th_d7nqt43vtme4 cuts it. Recording more places makes a build write more. The builder measures a first build and a one-line save before and after, and neither may be slower by more than 2%.

## Verification

1. **The core:** in a project of two classes with a method of the same name each, `sharp show` on one lists its uses and none of the other's.
2. Each kind of declaration prints its answer: class, method, property, constructor, function, enum case, event, namespace, and a library's method.
3. After an edit with no build, the answer has the edited file's new lines.
4. On the frozen project, the uses of 20 methods equal the errors a build reports when each is removed.
5. One caller names a misspelled type, and one stands in a file that doesn't parse. Both are in the second list, and the good caller is in the first.
6. `sharp show List` on the frozen project prints its members and one line on its uses. With `--uses` it lists them all.

## Done when

1. `sharp show` with a method's name prints its signature, its file and line, and every use with its file and line.
2. It does the same for a class, a property and a function of the standard library.
3. A use on a type the compiler doesn't know is listed apart, with the reason.
4. It answers in less than 0.1 s in a new web project, and in less than 0.5 s on the frozen project.

## Revisions

1. First version.
2. A place that may be a use is listed apart. More than 50 uses print as their number, and `--uses` lists them.

# A class of a library gets its services from the app

The thread is #th_nymvatfw4quj.

## Problem

A developer's first migration can't be applied. Run on 0.24.114, in a new console project whose app/Module.sharp binds both:

```sharp
singleton Database = new SystemSqliteDatabase("app.sqlite");
transient Migrations = Migrations;
```

```text
error[missing-service]: `Migrations` needs a `Database`, and no module binds one
   = Help: Bind `Database` in a module of `Migrations`'s namespace or one above it
```

`Database` is bound one line above. `Migrations` is a class of `Sharp.Data`, so its folders are the standard library's, and the developer can't add a module there.

## Modules

- `sharp/mago`: no change to its Module.md. Its Precedent.md gains:

```diff
+ - Modules: Uber's Needle. The modules are a tree, and a class asks the nearest one, then each one above it.
```

  - Capabilities: "A PHP# developer can apply a project's pending migrations", "A PHP# developer can compile a project".
  - Depends on: no change.
- `ext/sharp`: the container, the same rule at run time. It has no Module files yet (#th_jif5tcvfqq43).

Overlaps: none.

## Capability changes

none. Applying a migration is a Capability a new project never had working.

## UX changes

- The two lines above build, once app/Module.sharp also binds the `List<Migration>`.
- An app that binds its own `Console`, `Http` or any other default gives it to the library's classes too. Today they keep the library's own, with no message.
- The error for a library's class names a file the developer has:

```text
   = Help: Bind `Database` in app/Module.sharp, as in `singleton Database = …;`.
```

## Precedent

Uber's Needle, whole: dependency injection for Swift, checked when it compiles, with its scopes in a tree. Its API.md: "for each item that this scope requires, we walk up the chain of parents. The nearest parent that is able to provide an item […] is the one we fetch that property from." A scope builds its own objects, and its parent gives what it lacks. PHP#'s folders already work so.

One deviation: Needle writes each scope's parent in code, and in PHP# the folder says it.

What it replaces: the checker's comments name Dagger. Dagger refuses a nested module that binds a service again, and PHP# has allowed it since decision 56, so it never decided this case. One container for the whole app, as .NET has, would take away a folder's own services.

## Architecture

**The tree today, and the one missing branch:**

```diff
  Sharp                     the standard library's defaults, asked last
  └── App                   app/Module.sharp
      ├── App.Orders        app/Orders/Module.sharp
      ├── App.Shop          app/Shop/Module.sharp
+     └── Sharp.Data, and every other library's folders
```

A class asks its own folder's module, then each one above, up to `Sharp`. For an app's class nothing changes. A library's top folder gets the app's root module as its parent, so its classes ask the app before the defaults.

```text
sharp/mago/crates/analyzer/src/statement/module.rs   edit: binding_for's walk, and the error's help
ext/sharp/sharp.c                                    edit: the same walk where the container reads modules
docs/spec.md                                         edit: the sentence below, and the migrations example
docs/decisions/056-modules.md                        edit: Needle, and the tree
```

- `binding_for` walks the namespaces of a class. For one outside the project's namespace, the project's follows its own, and `Sharp` stays last.
- The class alone still decides its services, so the container's record of a class's constructor stays keyed by class.
- `get(id)` walks the same way, so asking by name and by constructor give the same.

The spec:

```diff
- Every parameter of their constructors, and every binding parameter, needs a binding in the module of its
- namespace or of a namespace above it.
+ Every parameter of their constructors, and every binding parameter, needs a binding in the module of its
+ namespace or of one above it. The app's root namespace is above every library's, and the standard
+ library's module, which holds the defaults, is above the app's.
```

**A module never supplies another folder's class.** When App.Shop binds App.Orders' `Checkout`, `Checkout` keeps App.Orders' services. App.Shop gives it others by saying so: `transient Checkout(Gateway gateway) = new Checkout(gateway);`.

**One new error can appear:** an app's own `Logger` that takes the `Console`, beside an app's `Console` that takes the `Logger`, is a cycle once the library's classes use both. The cycle error names it.

Rejected:

- **The module that binds a class supplies it** (Dagger). 17 classes of our large test project stop compiling, and a folder's internal services become public.
- **Both, with an error when they differ.** Two places to look, and a rule no system has.

## Verification

- `cargo test -p mago-analyzer module`: `Migrations` gets app/Module.sharp's `Database`; a library's class gets the app's `Console` before the default; an app's class gets what it gets today, over every shape the tests hold.
- A `.phpt` runs the same three in the container.
- Each lookup of the frozen project, both templates and every spec example, logged before and after: only a library's class may answer from another module, and each such line is posted.

## Done when

On the published release:

1. In a new console project, `sharp migrations add AddUsers`, the two lines above and the `List<Migration>` line, then `sharp database update` prints `Applied`, and exits 0.
2. With `Database` left out, the help says `Bind Database in app/Module.sharp`, and doing so works.
3. A folder's own binding still wins over the app's, for that folder alone.
4. A `fix:` commit with its changelog.

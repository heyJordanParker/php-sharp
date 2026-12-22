# A class of a library gets its services from the app

The thread is #th_nymvatfw4quj.

## Problem

A developer's first migration can't be applied. On 0.24.114, in a new console project after `sharp migrations add AddUsers`, this is the whole of app/Module.sharp beside its imports:

```sharp
module
{
    singleton Database = new SystemSqliteDatabase("app.sqlite");
    transient Migrations = Migrations;
}
```

```text
error[missing-service]: `Migrations` needs a `Database`, and no module binds one
   = Help: Bind `Database` in a module of `Migrations`'s namespace or one above it
```

`Database` is bound one line above. `Migrations` is a class of `Sharp.Data`, so its folders are the standard library's, and the developer can't add a module there. The second service it needs, `List<Migration>`, the compiler already binds in the app's module from app/Migrations/, and `Migrations` doesn't find that one either.

## sharp/mago

### Capabilities

Its Data group, unchanged. The line this mends:

```diff
  - A PHP# developer can apply a project's pending migrations.
```

### Precedent

```diff
+ - Modules: Uber's Needle. The modules are a tree, and a class asks the nearest one, then each one above it.
```

Needle is dependency injection for Swift, checked when it compiles. Its API.md: "for each item that this scope requires, we walk up the chain of parents. The nearest parent that is able to provide an item […] is the one we fetch that property from."

**Who is whose parent.** In Needle the parent is the scope that builds the child: "You specify these relationships by simply writing a constructor for a child component in the parent." An app builds a library's classes, by listing them in its module, as `transient Migrations = Migrations;` does. So the app is the library's parent. No library builds an app's class, so it is never the other way round.

Two deviations, and PHP# has both today:

- **A folder's parent is the folder above it.** Needle writes each parent in code.
- **There are defaults.** PHP# asks the standard library's module when no module in the tree has the service. Needle has none, and a missing item is an error.

The checker's comments name Dagger. Dagger refuses a nested module that binds a service again, and PHP# has allowed it since decision 56. One container for the whole app, as .NET has, would take away a folder's own services.

### API changes

none

### Depends on

no change.

## ext/sharp

The container, which follows the same walk at run time. Its Module files are #th_jif5tcvfqq43's, and none of its Capabilities, Public API or dependencies change.

## Overlaps

none. The checker and the container each walk the tree, as today, and one `.phpt` holds them to the same answers.

## UX changes

- The module above builds.
- An app that binds its own `Console`, `Http` or any other default gives it to the library's classes too. Today they keep the library's own, with no message.
- The error for a library's class names a file the developer has:

```text
   = Help: Bind `Database` in app/Module.sharp, as in `singleton Database = …;`.
```

## Architecture

**The tree, and the branch it gains:**

```diff
  App                   app/Module.sharp
  ├── App.Orders        app/Orders/Module.sharp
  ├── App.Shop          app/Shop/Module.sharp
+ └── Sharp.Data, and every other library's folders

  no module has it: the defaults, Sharp/Module.sharp
```

```text
sharp/mago/crates/analyzer/src/statement/module.rs   edit: binding_for's walk, and the error's help
ext/sharp/sharp.c                                    edit: the same walk where the container reads modules
docs/spec.md                                         edit: the sentence below, and the migrations example
docs/decisions/056-modules.md                        edit: Needle, and the tree
```

- `binding_for` walks the namespaces of a class. For a class outside the project's namespace, the project's follows its own, and `Sharp`, the defaults, stays last. A binding in a library's module asks the same way.
- The class alone still decides its services, so the container's record of a class's constructor stays keyed by class.
- `get(id)` walks the same way, so asking by name and by constructor give the same.

The spec:

```diff
- Every parameter of their constructors, and every binding parameter, needs a binding in the module of its
- namespace or of a namespace above it.
+ Every parameter of their constructors, and every binding parameter, needs a binding in the module of its
+ namespace or of one above it. The app builds a library's classes, so its root namespace is above every
+ library's. A service none of them binds comes from the standard library's module, which holds the defaults.
```

**A module never supplies another folder's class.** When App.Shop binds App.Orders' `Checkout`, `Checkout` keeps App.Orders' services. App.Shop gives it others by saying so: `transient Checkout(Gateway gateway) = new Checkout(gateway);`.

**One program can stop building:** an app whose own `Environment` takes the `Logger`. The library's `Logger` takes an `Environment`, and will get the app's, so the two need each other. The cycle error names both. No project counted below does it.

**The count** (#th_nymvatfw4quj-33v4pj), with the checker's rule changed in scratch: over our large test project, both templates and 485 spec examples, no lookup answers from another module, and no error appears or goes. The module above goes from two errors to none.

Rejected:

- **The module that binds a class supplies it** (Dagger). 17 classes of our large test project stop compiling, and a folder's internal services become public.
- **Both, with an error when they differ.** Two places to look, and a rule no system has.

## Verification

- `cargo test -p mago-analyzer module`: `Migrations` gets app/Module.sharp's `Database`; a library's class gets the app's `Console` before the default; an app's class gets what it gets today.
- A `.phpt` runs the same three in the container.
- The count again, on the commit that lands.

## Done when

On the published release:

1. In a new console project, `sharp migrations add AddUsers`, the module above, then `sharp database update` prints `Applied`, and exits 0.
2. With `Database` left out, the help says `Bind Database in app/Module.sharp`, and doing so works.
3. A folder's own binding still wins over the app's, for that folder alone.
4. A `fix:` commit with its changelog, once the language owner approved the rule.

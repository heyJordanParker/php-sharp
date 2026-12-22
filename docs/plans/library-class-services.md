# A class of a library gets its services from the app

The thread is #th_nymvatfw4quj.

## Problem

**Who:** a PHP# developer who starts a project and adds a database. **When:** at the first `sharp database update`, in every new project. **Cost:** they can't create their tables, so nothing that uses the database runs.

Each error tells them the next step, and the steps end at a dead end. Run on 0.24.115, in a new console project after `sharp migrations add AddUsers`:

```text
1. app/Module.sharp is empty, as `sharp new` writes it
   error: `SharpDatabaseUpdate` needs a `Migrations`
   Help:  Bind `Migrations` ..., as in `transient Migrations = Migrations;`

2. They add that line, beside `singleton Database = new SystemSqliteDatabase("app.sqlite");`
   error: `Migrations` needs a `Database`, and no module binds one
   error: `Migrations` needs a `List<Migration>`, and no module binds one
   Help:  Bind `Database` ...; Bind `List<Migration>` ...
```

`Database` is already bound. Binding `List<Migration>` is itself a compile error, since the compiler binds it from app/Migrations/. `Migrations` is a class of `Sharp.Data`, so the checker looks only in the standard library's folders, where the developer can't add a module.

One line works, and prints `Applied`. No error, template or page of the spec shows it:

```sharp
transient Migrations(Database database, Console console, List<Migration> all) = new Migrations(database, console, all);
```

Named locks stop the same way. docs/spec.md tells a developer to write `singleton Locks = SystemLocks;`, and on 0.24.115 that gives "`SystemLocks` needs a `Database`, and no module binds one".

## sharp/mago

### Capabilities

No line is added, removed or reworded. This mends one line of the Data group:

> A PHP# developer can apply a project's pending migrations.

### Precedent

```diff
+ - Modules: Uber's Needle. The modules are a tree, and a class asks the nearest one, then each one above it.
```

Needle is dependency injection for Swift, checked when it compiles. Its API.md: "for each item that this scope requires, we walk up the chain of parents. The nearest parent that is able to provide an item […] is the one we fetch that property from."

**Who is whose parent.** In Needle the parent is the scope that builds the child: "You specify these relationships by simply writing a constructor for a child component in the parent." An app builds a library's classes, by listing them in its module, as `transient Migrations = Migrations;` does. So the app is the library's parent. No library builds an app's class, so it is never the other way round.

Two deviations, and PHP# has both today:

- **Inside one project, a folder's parent is the folder above it.** Needle writes each parent in code. A library's folders are in no project's tree, so there the parent is the app, which builds the class, as in Needle.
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

**What `Migrations` needs, and which module answers:**

```text
                    today                 with the branch
  Database          none, an error        app/Module.sharp, the developer's line
  List<Migration>   none, an error        app/Module.sharp, where the compiler puts it from app/Migrations/
  Console           Sharp/Module.sharp    Sharp/Module.sharp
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
2. In a new console project, `singleton Locks = SystemLocks;` beside a `Database` builds.
3. With `Database` left out, the help says `Bind Database in app/Module.sharp`, and doing so works.
4. A folder's own binding still wins over the app's, for that folder alone.
5. A `fix:` commit with its changelog, once the language owner approved the rule.

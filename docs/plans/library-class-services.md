# A library's class gets its services from the module that lists it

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

## PHP#'s dependency injection

The compiler, sharp/mago, reports a class whose service is missing. The runtime, ext/sharp, builds each class by the same rule. A `.phpt` holds the two to the same answers.

**The rule.** A class asks one module for each service, then each module above it, then the standard library's defaults. Where it starts:

| The class | Starts at |
| --- | --- |
| A class of the project | the module of its own folder, as today |
| A class of a library | the module that lists it |

A library's class is in no folder of the project, so the line that lists it is its only place there.

```diff
  app/Module.sharp:  transient Migrations = Migrations;

  Migrations needs a Database:
- 1. Sharp/Data/, Migrations' own folder, which has no module
+ 1. app/Module.sharp, which lists Migrations
  2. Sharp/Module.sharp, the defaults
```

A library class that Sharp/Module.sharp lists, such as the `Logger`, starts there, as today. So an app's own `Environment` or `Console` does not reach the defaults, and no program gains a cycle.

### Capabilities

No line is added, removed or reworded. This mends one line of the Data group:

> A PHP# developer can apply a project's pending migrations.

### Precedent

Uber's Needle, dependency injection for Swift, checked when it compiles. It is recorded nowhere today, so this change adds it to sharp/mago/Precedent.md and to decision 56:

```diff
+ - Dependency injection: Uber's Needle. A tree of modules, and a class asks the nearest one, then each one above it.
```

```text
PHP#'s dependency injection                  <- Precedent: Needle
├── Component                  -> Module.sharp
├── shared { }                 -> singleton
├── a computed property        -> transient
├── the parent component       -> the module above
├── "the nearest parent"       -> the same walk
└── its generator's check      -> the missing-service error
```

Its API.md: "You specify these relationships by simply writing a constructor for a child component in the parent", and "for each item that this scope requires, we walk up the chain of parents. The nearest parent that is able to provide an item […] is the one we fetch that property from." The component that constructs a class passes it its own items and its parents'. That is the new row of the table.

Deviations, each in PHP# today:

- The outer folder's module is above the inner one's. <- a folder states its services beside its classes.
- A project's class starts at its own folder, wherever it is listed. <- a folder keeps its services from the folders above it.
- The standard library's defaults come last. <- `Console` and `Clock` work with no line.
- `scoped`. <- one object for each request or job.
- A module for one environment or test replaces services. <- a test gets a fake.

The checker's and the container's comments that name Dagger go.

### API changes

The spec's section 32:

```diff
- Every parameter of their constructors, and every binding parameter, needs a binding in the module of its
- namespace or of a namespace above it.
+ Every parameter of their constructors, and every binding parameter, needs a binding in the module of its
+ namespace or of a namespace above it. A library's class has no folder in the project, so its parameters
+ start at the module that binds it.
```

## UX changes

- Step 2's file builds, and so does `singleton Locks = SystemLocks;` in the module of any folder that has a `Database` in it or above it.
- The error for a library's class names the file that lists it:

```text
   = Help: Bind `Database` in app/Module.sharp, as in `singleton Database = …;`.
```

## Architecture

```text
sharp/mago/crates/analyzer/src/statement/module.rs   edit: check_class_services and built_by start a library's class at the binding's module, and the error's help
ext/sharp/sharp.c                                    edit: sharp_container_build and sharp_reach_class take the row's module for a library's class
docs/spec.md                                         edit: the sentence above, and the migrations example
docs/decisions/056-modules.md                        edit: Needle, its deviations, and the rule
sharp/mago/Precedent.md                              edit: the line above
```

- `binding_for`'s walk is unchanged. Only the namespace it starts from changes, for one kind of class.
- A library's class is one outside the project's own namespaces.
- `container_activations` caches a class's constructor by class alone. Two modules may list one library class with different services, so a library class's key holds the module too.
- A listener, a program and a test class are listed by no module, and start at their own namespace, as today. `SharpDatabaseUpdate` is `App`'s, so `Migrations` is listed in app/Module.sharp.
- `Container.get` is unchanged.

**The count** is #th_nymvatfw4quj-2tytpj, which started every listed class at the module that lists it, the library's included. Over the standard library, both templates and 485 spec examples nothing changed. In our large test project 17 classes stopped compiling, all of them the project's own, which this rule leaves as they are. No library class got another service.

Rejected:

- **Every class starts at the module that lists it,** Needle with one deviation fewer. Those 17 classes stop compiling, and a folder's internal services move to the folder above.
- **app/Module.sharp is above every library** (revisions 1 to 4). `SystemLocks` listed in app/Data/Module.sharp, beside its `Database`, still fails, and an app's `Environment` that takes the `Logger` stops building.

## Verification

- `cargo test -p mago-analyzer module`: `Migrations` gets app/Module.sharp's `Database`; `SystemLocks` in a folder's module gets that folder's; one library class listed in two folders gets each folder's; a default's class and a project's class get what they get today.
- A `.phpt` runs the same in the container.
- The count again, on the commit that lands.

## Done when

On the published release:

1. In a new console project, `sharp migrations add AddUsers`, step 2's file, then `sharp database update` prints `Applied`, and exits 0.
2. `singleton Locks = SystemLocks;` beside a `Database` builds, in app/Module.sharp and in app/Data/Module.sharp.
3. With `Database` left out, the help says ``Bind `Database` in app/Module.sharp``, and doing so works.
4. A folder's own binding still wins over the one above it, for that folder alone.
5. A `fix:` commit with its changelog, once the language owner approved the rule.

# Slice: `mago convert`, plain PHP into PHP#

Dated design record of this slice. `docs/spec.md` holds the current rules.

A design for a command that raises a project's plain PHP class files into PHP#, file by file, and proves each one before it writes it. This note is the design only. The maintainer approves it before any work starts. The spike behind it is `spike/converter` at `ed784cfd2c801c1e70bba42c82f213b9c2428a98`. Line numbers refer to `docs/spec.md`.

## The answer first

`mago convert <paths>` converts a file whole or leaves it plain PHP, and it writes a type the analysis inferred only as the return of a method no subclass replaces (decision 2). The spike does this end to end on a Composer fixture project with an extension host and a plain PHP library: seven of its ten class files convert, three stay plain PHP with their reason, `mago compile` accepts every file, a plain PHP subclass of a converted class included, and `run.php` prints the same fourteen lines on the engine before and after.

Three findings shape the work more than the code does:

- **Bare PHP function calls still block most files that make one.** Of 1,058 class files of a Laravel codebase that the converter takes by shape, 523 call a bare function, and 128 of those call only functions with a form. A library's root functions all have one, through the namespace an `extern namespace` line gives their folder, which the converter writes into `Externs.sharp` when the project has none, and 350 files call one. PHP's built-ins are the blocker: 198 called in 389 files have no standard library member that runs them with PHP's meaning, as `array_map` (125 files), `in_array` (119), `array_values` (107), `array_filter` (106) and `trim` (94). The converter refuses those calls by rule and never adds a form of its own (decision 4).
- **Git's rename detection loses almost every converted file unless the rename is its own commit.** The conversion rewrites most lines, so a staged deletion and addition showed one rename of five, and none for `Order` and `Shelf` even at `-M20%`. With `git mv` first, the index holds `R100` renames and `git log --follow` follows each file (decision 8).
- **Analysis can't prove a conversion keeps behaviour.** A PHPDoc type becomes a check and a conversion where a value enters PHP#: a `TypeError` at entry (line 1076), an `int`-keyed array renumbered as a `List` (line 1514), and an `int` that becomes a `float` in a `List<float>` (decision 074). So the project's own tests, compared test by test, are a gate the user runs after converting, and the command's summary says so (decision 9).

Every difference between plain PHP and PHP#, by spec section, is in [every construct](#every-construct-by-spec-section). Every construct the language refuses names its spec line in [refused by the language](#refused-by-the-language).

## How a file converts

### Which files

The command takes a file when it is under a PSR-4 folder of `composer.json`'s `autoload`, and declares exactly one class-like, named like the file, as section 27 requires of a `.sharp` file. Every other file stays plain PHP with its reason:

- a file under no `autoload` folder is a script or a test
- a file that declares no class-like is a script
- a file that declares two types, or one named unlike the file, breaks section 27

`autoload-dev` folders are refused, as line 5380 keeps a test runner's files apart (decision 10). On the Laravel codebase, 1,058 of 1,144 files under `autoload` pass the shape check: 24 declare no class-like, and 62 declare one named unlike the file. Of those 24, 4 are scripts, and 20 are the `.php` files `mago compile` writes beside the codebase's 20 `.sharp` files, which declare their class only inside `if (false)` and which `mago convert` never loads. So the command sees 1,124 plain PHP files there, and each file a run converts moves from the 1,058 to the 24.

### Where the types come from

The command runs the project's analysis as `mago analyze` runs it, with the project's `composer.json` and its extension hosts, and reads each declaration's type from the codebase after `analyze()`. Each `TypeMetadata` carries one of five origins, and the converter writes four:

- a native declaration: `from_docblock: false, inferred: false`
- a PHPDoc tag, as `@var list<T>`: `from_docblock: true`
- an extension host's refinement, which `apply_refinements` stores as `from_docblock: true`
- a type inherited from the parent, which the populator stores as `inferred: true`, for a parameter, a return and a property alike. It is declared, in the parent, and PHP#'s override rules need it
- a return the analysis takes from the method's body, which `resolve_body_returns` stores as `from_docblock: true`

The last one is inferred, and it looks like the second and third. `FunctionLikeMetadata::return_from_body` tells it apart: it holds the issue that explains the body-taken return, and is `None` for every other origin. A method with `return_from_body.is_some()` refuses its file:

```text
src/Factory.php:15:21: `make`'s return is taken from its body, which the analysis infers, and the converter writes no inferred type
```

A declaration with no type anywhere is `mixed`, which PHP# writes `Any?`. A type `get_sharp_type` returns `None` for refuses the file with the type in its reason, as `scalar`, `numeric`, an array shape `array{…}`, and a literal type such as the `true` of `true|ActionError` or the `false` of `int|false`. PHP# has none of them, and its nearest type, as `bool` for `true`, is wider: it changes the type PHP code reads by reflection and what a subclass may declare, and drops what the narrower type proved. `array-key` is `int|string`, and so a bare `array`, `array<array-key, mixed>`, is `Map<int|string, Any?>` (section 12). `never` is `never`, as a return and as a type argument, as `List<never>`.

### How a `new` gets its type arguments

Generics are reified (line 1073), so a type argument the analysis inferred becomes a runtime `TypeError` when it is wrong. `new Box($x)` of a generic class takes the type arguments of the declared type its value goes into: a property's, a method's return, or a parameter's. Without one, it takes the class's bounds, which plain PHP's `new Box($x)` already has (line 1127). The spike's `Crate` shows both:

```diff
-        $this->box = new Box($spec);
+        this.box = new Box<Spec>(spec);
⋯
-    /** @return Box<Special> */
-    public function special(): Box
+    public Box<Special> special()
     {
-        return new Box(new Special('crated'));
+        return new Box<Special>(new Special('crated'));
```

### How the text changes

The output is edits on the file's own text, through `mago-text-edit`, so every comment and blank line stays. A rewrite edits only the tokens its node owns, never its children's, so nested rewrites never overlap: `$this->spec->label()` is three edits, two `->` to `.` and one `$this` to `this`.

A rewrite that moves its children renders each child first, with the edits inside it, and replaces its whole span. `count($this->items)` becomes `this.items.count()`, and `'x' . $this->quantity` becomes `` `x${this.quantity}` ``. `Edits::render(source, start, end)` returns the child's text and takes its edits out of the list, so no edit is applied twice. Two edits that still overlap are a defect, and refuse the file.

PHPDoc tags whose type the declaration now writes leave the docblock: `@var`, `@param`, `@return` and the `@template` tags. Prose and every other tag stay, and a docblock left empty goes. A deleted statement, as the `parent::__construct(…)` that becomes `: super(…)`, takes its whole lines with it.

### How a name prints

`types::type_text` prints an analysis type in PHP#'s spelling, as the bridge's `type_text` prints one in PHP's. A class prints by the name the file reaches it by:

- its bare name, when it is a root class of `Builtins.sharp`, as `Throwable`, the standard exceptions, `Attribute`, `Countable` and `JsonSerializable`, or a class declared directly in `Sharp` (line 4409)
- its short name, when it is in the file's own namespace
- its alias, when a `use` line names it
- a new `import` line otherwise, under its short name, or `import … as …` with the namespace's last part before it when another import takes the short name (line 4452), or when PHP# reserves it: `Any` and `Equatable` for a type (section 11), and `Error` for its interface of every failure (line 6148), as `import Lib.Payments.Error as PaymentsError;`, or when a root class of `Builtins.sharp` takes it, which every file names bare, so a file's own `use App\Errors\OutOfRangeException;` → `import App.Errors.OutOfRangeException as ErrorsOutOfRangeException;` and the `OutOfRangeException` a `Map` read throws stays the root one

A `use` line of a root class of `Builtins.sharp` goes, since the file names the class bare. A PHP built-in class outside `Builtins.sharp` refuses the file, since section 23 names it only in the standard library. A plain PHP library's class of PHP's root namespace is imported through the namespace of its folder's `extern namespace` line, as a root function is, so `\Legacy_Order` becomes `Legacy_Order` after `import Acme.Legacy.Legacy_Order;`, and its `use` line goes.

### How a bare function call converts

A call's function is the one its resolved name names, `names.get(identifier)`, or PHP's own of the written name when that is unqualified, as PHP falls back to the root namespace. Then one of three forms applies:

- **A library's function** is called through its namespace (line 4253): `Vendor\Pdf\render($html)` becomes `Pdf.render(html)` after `import Vendor.Pdf;`, and a `use function` line goes, since each call imports the namespace. A function or constant a library declares in PHP's root namespace takes the namespace an `extern namespace` line gives its folder (section 23, decision 97), which `codebase.extern_namespace_of(name)` answers. When no line of the project names the folder, the converter writes one, `extern namespace <namespace> for <name>;`, naming the first root name it meets there. The namespace is the first, in alphabetical order, of the folder's classes' namespaces, or, in a library with no namespaced class, the one the nearest `composer.json`'s package name gives, `acme/string-helpers` giving `Acme\StringHelpers`. So the fixture's `shout($this->reference)` becomes `Format.shout(this.reference)` after `import Acme.Format;`, beside the line `extern namespace Acme.Format for shout;`. A folder with no namespaced class and no Composer package above it has no namespace, and refuses the call.

  `convert()` returns each line a file needs beside its text, with each plain PHP class and function the file reaches that no `extern` line declares, and the command owns one declarations file for them, `Stubs/Externs.sharp` in the first PSR-4 folder, in that folder's `Stubs` namespace. It creates the file or adds to it, one `extern namespace` line for each folder and one `uses any` line, with its import, for each undeclared class and function (spec section 29), except a class the same run converts, which becomes PHP#, so a line an earlier run wrote for it goes with its import, never a line twice, each before the first line of its kind that sorts after it. Each proof holds the file with the lines its converted files need, and a run writes it before the converted files, so no converted file is on disk without its lines. The command leaves the file out of git's index, as it leaves each converted file's new text out: the index holds only the renames.
- **A built-in type test** of the prelude, `@return ($value is T ? true : false)`, gives `value is T`, or `value == null` for `null`, and `!is_string($x)` gives `x is not string` (line 3652). A `T` PHP# can't write refuses, as `is_array` and `is_numeric` do.
- **Any other built-in** maps only to a standard library member that runs exactly that function with PHP's meaning. The form comes from the bridge's `inline_forms`, so the library's forms have one owner: `InlineForm::php_call()` gives the PHP function a form's body calls and what it passes it, each argument a slot, a literal or a constant, and `InlineForm::in_order()` how many slots it reads in order. A member fits a call when:
  - every literal and constant it passes is the call's own, so `in_array` without `true` never becomes a strict `contains`
  - every argument its form fixes, `InlineForm::fixed()`, is the call's literal that decides the body so: the bridge folds a body's comparison of a parameter with a literal as it holds, or else as it fails, and the form runs for such a literal only, so `str_replace(' ', '-', $title)` is `title.replace(' ', '-')`, whose `old != ""` holds, and `str_replace($from, …)` refuses, since `replace` puts the new text before each character for an empty one, where PHP leaves the text as it is
  - an extension member's receiver takes the call's argument
  - its return holds the prelude's return of the function, a conditional return counted by each branch its parameters leave open, so a `false` failure value is no form, and `str_replace`'s `($subject is string ? string : …)` is `string` for a member that passes it a `string`
  - it feeds no by-reference parameter of the function, but a `ref` receiver (line 5289)
  - when its slots reorder the arguments, each argument is a variable, a literal, a constant or a property read, as the bridge's `in_order` rule requires

  Any other built-in refuses the call, naming the function and the difference, as `` `trim` has no PHP# form: no standard library member runs `trim` with PHP's meaning (decision 083) ``. A member that fits the call but for the literal its body needs runs the function with the call's own values, so its difference alone is named, and not the members that pass other values. No forwarder with PHP's meaning is added beside the spec's members, as line 2981 and decision 083 rule out.

### How a file is proven before it is written

The command builds each database through `project_database`, the function `mago compile` builds its own with, so the standard library's and each package's PHP# files are the project's, and the proof's compile inlines the library's forms as `mago compile` does. It analyzes the plain project once, with fresh extension hosts. It then puts every converted text in a fresh database in place of its plain file, under the `.sharp` name, marked by `mark_sharp_file` as the loader marks a `.sharp` file it reads, and analyzes that project with fresh hosts. It compares every issue with the plain project's, warnings and errors alike, keyed by file, level, code, message and line, with duplicates counted. It then lowers every file through `Server::compile`, in memory. A file stays plain PHP when:

- the converted file has any error or warning, since nothing hides a language error in a `.sharp` file (lines 5360 and 5384)
- any other file gains an error, or a warning decision 9 doesn't expect
- the compile refuses a file it accepted before, a plain PHP subclass included, and a refusal of a lowering that panicked holds the panic's text, so the panic never passes as another reason

A lowering that panics is a defect of the checker, which never passes unseen. One in the plain project's proof, of a file each proof refuses alike, is an error of the run, and one in a standard library file fails the forms the conversion reads, so the run stops with its text.

A file with issues of its own stays plain PHP, and the rest are proven again. An issue in another file sends the files to be proven in two parts, each on top of the files already proven, until one file is left to keep plain PHP. Such an issue comes from the converted files it points into, as an override's issue points at the method it overrides. When it points into none, it comes from a converted file whose edit makes the analysis's warm path re-analyze a file it points into, as a callee's edit does for its caller, and `Server::files_reaching` gives those files from the proof's own analysis. The second part is the second half of the fewest files one issue can come from, and the first part is the rest. Only when no converted file can bring an issue are the parts the files' halves. A file stays plain PHP for another file's issue only when a proof of it alone, on top of the files already proven, brings that issue. When the first part is proven whole and the second is one file, the proof that split them was that proof, so none runs again. Each proof is a whole analysis with fresh hosts, and each split costs one, so a file found this way costs a proof per halving of the files that can bring its issue, not of all the files. A proof stops its hosts and frees its analysis before its parts are proven, so a run holds one proof's analysis and hosts however deep its splits go. A proof that can't finish, as when a host's hook makes no progress within its `request-timeout-ms`, logs its error once and keeps the files it proves plain PHP, each naming the proof, and the run reports what every other proof found. A folder whose files all convert costs two analyses. The project's `ignore` entries and baseline apply to the codes of an extension host's rules only, never to a language error, as line 5360 says.

Every proof is a fresh analysis because a per-file proof cost too much and was wrong. With extension hosts, an incremental analysis of one changed file costs a whole analysis, 20 s a file on a 1,200-file application. It also reports issues a fresh analysis doesn't, from a host rule's state left from the first pass.

An extension host loads the project's own classes (line 5385), and during the proof the hosts load the plain ones. So after a run writes its files, the command compiles the project for the hosts again. That compile analyzes without the hosts and lowers every file whatever its errors, so a lowering may panic on a file whose types only a host gives, as a spread of a plain PHP method's bare `array`. That file is refused in the hosts' report with the panic's text. When the compile changes what the hosts load, fresh hosts that load the converted classes prove the project once more, and each issue they add is an error, with the plain PHP in git. A write that fails stops the writes, and a compile for the hosts or a proof that can't finish proves nothing more. Each logs its error, the run fails, and it still names every file it wrote.

`--dry-run` prints each diff and changes nothing.

A run exits 0 when it completes, whatever files stay plain PHP, in a dry run or a real one. A file that stays plain PHP is an outcome, never a failure: on a real project files always stay plain, the report names why each one does, and the summary line counts both, "Converted 329 files to PHP#, and 795 files stay plain PHP." So a CI step can run the command. A run exits 1 only when it fails itself: a path it names reaches no plain PHP file, a proof can't finish, the written files' proof with the extension hosts doesn't hold or can't run, a write fails, or a lowering panics. Each logs its error.

### What git sees

The command needs git, since it converts only files git holds, where `mago compile` and `mago analyze` need none. A linked worktree's `.git` file names a folder of the main repository's `.git`, which a container that mounts the worktree alone doesn't hold. There the run stops with exit code 2, names the `.git` file and its target, and says to mount the main repository's `.git` folder at the path it has where the worktree was made, or to run in a plain clone.

A file converts only as the last commit holds it, and one that is untracked or changed since stays plain PHP: "git holds no commit of it as it is, so git, which undoes a conversion, can't give back its plain PHP". The converted text is written at the `.sharp` name first. Then `git::stage_rename` records the rename in the index with the plain file's contents, as `git mv` does, and only then does the plain file leave, so a write that fails leaves it where it was. The index holds the rename alone, `R100`, and the conversion is an unstaged change on top:

```text
$ git status --short
RM src/Shop/Shelf.php -> src/Shop/Shelf.sharp
```

The next `mago compile` writes `src/Shop/Shelf.php` again, as decision 081's discovery file, and the `src/Shop/.gitignore` it writes beside it hides it, so `git status --ignored` shows it as `!!`, never as the tracked file come back.

### What a converted file loses

`mago lint` and `mago guard` skip `.sharp` files through `skip_sharp_files`, and `mago fmt` writes them in the one PHP# style. A converted file leaves each project lint rule and each guard rule, as a layer boundary, until those tools read PHP#. The command's summary names this, and the proof lists the lint and guard issues the converted files had before.

## Every construct, by spec section

Each line gives the plain PHP form, the PHP# form or "refuses" with its reason, and what finds it. "Tree" is the syntax tree, "type" is the analyzer's type of an expression or declaration, and "both" needs both. Every refusal's message names its spec line.

### Section 1. Attributes

- `#[Name(args)]` → `[Name(args)]`, each kept with its arguments. Tree.
- An attribute on an enum case whose class doesn't target class constants → refuses. PHP refuses it only when reflection creates the attribute, and the PHP# checker where it is written. Both.

### Section 2. Variables

- `$name` → `name`, and `$let` → `@let` for a PHP# keyword. Tree.
- A local's first assignment → `const name = …`, `let name = …`, or `T name = …` when the value's type is not the one PHP# infers, as an empty literal. Both.
- A local first named outside an assignment of its own → refuses, since a PHP# local is declared by a statement that assigns it (line 121). PHP assigns such a local inside an expression, as `match ($count = count($items))` in a property hook, through a reference, as `preg_match`'s `$matches`, or never, where PHP warns and reads `null`. A statement before the expression would run the assignment at another time or every time, and PHP# passes every argument by value (line 2262). An `if` that assigns its local first is the exception, which section 21 writes. Tree.
- `$$name`, `global`, `compact()` and `extract()` → removed (line 199). Tree. Refuses. 10 files hold `global`, 3 `compact` or `extract`.
- Superglobals → removed (section 29). Tree. Refuses. 18 files.
- A class constant → `public const int LIMIT = 3;`, with the type PHP declares, its PHPDoc's, or its value's. The lowering writes that type into the constant's PHP, and PHP then makes a subclass's constant of the name take a compatible one: `Type of Child::LIMIT must be compatible with Base::LIMIT of type int`, which the engine gives. So a constant with no PHP type converts only in a `final` class, in an enum, or as `private`, which no subclass declares again, and refuses otherwise. Both.
- A `static` local → a private static field before its method, `private static int count = 0;`, and each place the method names the local → `Ticker.count`. PHP keeps one value of the local for the method, from one call to the next, as the field does for the class (line 496). Its type joins the values written to it by the rule of [section 3](#section-3-scope), its `@var` tag's where one types it, and `List<V>` or `Map<K, V>` for one that starts as `[]`. Its initial value, `null` where PHP writes none, is one computed from constants, since PHP runs it on the method's first call and PHP# on the first use of the class's statics (line 498). The field takes the local's name in camel case, or its method's name before it, as `lastNext`, where a member of the class takes that. An initial value that runs code, a `static` local in a lambda, which PHP keeps for each closure, in a generic class, whose statics PHP# keeps for each type argument, and in an enum, which declares no storage, refuse. Both. 2 files.

### Section 3. Scope

- A local that starts as `null` → `T? name = null;`, and one that starts as `[]` → `List<V> name = [];` when the body only appends to it, or `Map<K, V> name = [:];` when it only writes it by key. `T`, `K` and `V` join the declared types of the values written to it, by the rule below. One first assigned in the body itself keeps its declaration there, and one first assigned in a block is declared first in the body, as below. A `[]` both appended to and written by key, one assigned another value, and any value no declaration gives the type of, refuse. Both.
- A local first assigned in a block and read after it → declared first in the body of its method or lambda, as `T? name = null;`, and each assignment of it writes it. A PHP variable lives for the whole function, so a loop's pass keeps the value an earlier pass gave it, and a declaration inside the loop would reset it on every pass. `T` joins the types of the values assigned to it, and each must come from a declaration (decision 2): a literal, a parameter, a property with a declared type, the declared return of a call that names no type parameter, as `@return T|null` does, a call of a function that declares no return, which PHP# types `Any?`, so `$size = $this->guess()` of `private function guess()` makes `Any? size`, `new` of a class with no type parameters, an operator whose operands each do, as `$count * 2` of an `int` parameter, a comparison, a logical operator, `.` or a cast, which give their own type, or another local whose values do. A `@var` tag on any of its assignments declares `T` instead. Any other value refuses, as a read of a list's element does, "no declaration gives the type of `$items[0]`, which it is assigned, where the converter writes only a type a declaration gives". A lambda that captures such a local by value refuses, since each assignment writes it after its declaration (section 14). Both.

### Section 4. Member access

- `->` and `::` → `.`, and `?->` → `?.`. Tree.
- A static and an instance member of one name → refuses (line 323).
- A member reached on a value the analysis gives `mixed` or `object` → refuses, since PHP# reaches a member only from a known class. Type.

### Section 5. Access modifiers

- A class, an interface or an enum → in a project, `internal` where nothing outside its namespace uses it, as `too-wide-member` reads its uses (decision 9), and `public` otherwise. In a library → `public`, since PHP reaches every class. Tree.
- A member PHP makes public, with `public`, no visibility or `var` → in a project, the narrowest access level its uses need, as `too-wide-member` reads them (decision 9): `private` where only its class uses it, `protected` where a subclass does too, `internal` where only its namespace does, or nothing the analysis reads, and `public` otherwise. In a library, an interface, a member that replaces or implements another, a constructor, and a member a marked attribute says a framework reaches → `public`. Both.

### Section 6. Fields and properties

- A `private` or `protected` property → a field, `private int count = 0;`. Both.
- A `public` property → `public T name { get; set; }`, and `public virtual T name { get; set; }` where a subclass may replace it, since a PHP# property is closed otherwise (line 586). One a project narrows to `internal` keeps its accessors, and one it narrows to `private` or `protected` is a field. Both.
- PHP's `private(set)` → `private set`. `protected(set)`, `public(set)` and no `set` modifier → a `set` that reaches the namespace, or `private set` where the class alone sets the property, since `public set` and `protected set` are compile errors (line 596). A write from another namespace refuses. Both.
- An untyped property, which PHP fills with `null` → `Any? name = null`. Both.
- A typed property with no initial value that the constructor doesn't set → refuses. PHP leaves it uninitialized and throws only when code reads it before a write, and a PHP# property is set before the object is used (section 6), so no PHP# declaration keeps both the type and the unset state. Giving it a default changes what `isset` and a read before the write see. Both.
- Two names in one declaration → one declaration per name, each on its own line (line 383). Tree.
- A value the analysis gives `mixed`, written to a property of a known type → refuses. Type.
- A property read that lands where only the type PHP narrowed it to fits, as `$this->owner` returned after `$this->owner instanceof Page` → refuses, since PHP# reads a property by its declared type (line 3606). So the return a closed method takes from its body, as decision 2 says, joins such a read's declared type: `return $this->visits;` after `if ($this->visits)`, of a `?int` property, keeps a `?int` return `int?`. Both.
- A `get` hook that writes `$this` → refuses, since a `get` body never writes `this`. Tree.
- Property hooks → accessors, where `$this->name` is `field`, `$value` is `value` and a short `set => expr` is `set => field = expr`. A property with storage gains the accessor it declares no hook for, and its initial value follows the accessors. A `set` hook whose parameter is other than `$value` of the property's type, a `set` hook with no `get` on a property with no storage, and `&get` refuse. Tree.

### Section 7. Methods

- `public function name(int $a): string` → `public virtual string name(int a)`. Both.
- A static method a subclass may replace → `static virtual` (lines 1390 and 1396). Tree.
- A method no subclass replaces, `final`, `private` or in a `final` class, that declares `?T` and whose every `return` gives a `T` the analysis types → `T`, since PHP# refuses the `?` there (decision 2). Type.
- A public method of a project, whose `composer.json` does not say `"type": "library"`, that declares `mixed` or no return type, or a method whose return an extension host takes from its body, and that no subclass replaces → the join of the values its body returns, `null` among them where the body runs on past its end, as `public string label()` and `public int? counted(bool any)` (decision 2). A value of a type PHP# doesn't name, a `yield`, and an open method, which a subclass may replace with one that returns the wider value, refuse. Type.
- A method with `yield` → a method that returns an `Iterable` of what it yields, read from a `Generator`'s second type argument, an `iterable`'s values or a `Traversable`'s last one, and `yield from $items` → `yield ...items` (line 2117). A keyed `yield`, a bare `yield`, and a `yield` whose value the code reads refuse, since a PHP# `Iterable` gives values alone and a PHP# `yield` is a statement. Both.
- A method whose name starts with `__`, but `__construct` and `__toString` → refuses, since a PHP# method's name never does, which PHP keeps for its magic methods. Tree.
- A PHPDoc type that narrows the type PHP# writes, as `@return non-empty-string` narrows `string`, `@param positive-int` narrows `int`, or `@var non-empty-list<T>` narrows `List<T>` → refuses, naming the tag. The analysis of a `.sharp` file reads no PHPDoc, as a probe shows: a `.sharp` method with `/** @return non-empty-string */` returns `string` to its plain PHP caller. Type.
- Named arguments `f(name: $v)` → `f(name: v)`. Tree.
- Argument spread `f(...$items)` → `f(...items)`, of a `List` into a `...` parameter. Any other spread into a call refuses (line 701). Both.
- A spread in a literal `[...$a]` → `[...a]`, of a `List`. A `Map` spread keeps each key, where PHP renumbers an `int` key and reads a numeric string key as one, so it refuses (line 1618). Both.

### Section 8. Functions

- A file-level function or statement → refuses, since a `.sharp` file declares one type (line 5306). Tree.
- `echo`, `print`, `exit` and `die` → refuses. PHP# writes output through `Console` and exits through `Process`, which a class receives through its constructor (line 830), and adding a constructor parameter changes every caller. Tree. 29 files.
- A bare function call → [how a bare function call converts](#how-a-bare-function-call-converts). Both.
- `include`, `require` and `eval` → refuses (lines 827 and 5306). 7 files.

### Section 9. Constructors

- `__construct` → the class's name. Tree.
- A promoted parameter → `private Spec spec` for a field, `public string reference { get; set; }` for a property. Both.
- A subclass constructor → `: super(…)` on every one (line 926): the arguments of the `parent::__construct(…)` its body starts with, which leaves the body, or `: super()` when no ancestor declares a constructor. Tree. 162 files have a parent with none.
- A parent constructor call after other statements, or none where an ancestor declares one → refuses, since `: super(…)` runs it first. Tree. 6 files.
- The arguments of `new Name(…)` → passed to the constructor's parameters as a method's are: `[:]` for a `Map`, and a value of another type than the parameter's refuses. Both.
- A promoted parameter whose name an inherited method takes → refuses, as a property does (line 2346). Type.
- A promoted parameter with hooks → a parameter property whose accessors are its hooks, by the rules of a property's hooks in [section 6](#section-6-fields-and-properties), and its default after them, as `public string label { get; private set => field = value + '!'; } = 'guest'` (line 983). PHP writes the argument and the default through the `set` hook, as a PHP# parameter's `set` runs on them. A static field of a hook's `static` local goes before the constructor. Tree.

### Section 10. Structs and `with`

- `clone $x` with no property set → `x with { }` (line 1020). Tree. 13 files. `with` lowers to PHP's `clone`, so a class's `__clone` runs on the copy as it does in PHP, which `run.php` shows on the engine with `Tally::stamped`.

### Section 11. Generics

- `@template T of Spec` → `class Shelf<T : Spec>`, and `@template-covariant` → `out T`. Type.
- `new Box($x)` of a generic class → `new Box<Spec>(x)`, with the declared type's arguments or the class's bounds, [never the analysis's](#how-a-new-gets-its-type-arguments). Type.
- `@extends Base<T>` → `: Base<T>`, and the same for `@implements` and a trait's `@use`. The tags leave the docblock. Type.
- A generic class named without type arguments, as a native `Box` with no PHPDoc → refuses, since PHP# names them (line 1106). Type.
- A PHP# generic class with a type argument other than its bound, as `Page<Order>` under `Page<TItem : Item>`, in a parameter's or a property's type, or in the result of a plain PHP call → refuses. Plain PHP creates such an object without type arguments, so it holds its bounds, a `Page<Item>`, and PHP# checks it against `Page<Order>` where it enters and throws, where PHP went on (line 1127). A converted file never fails where PHP succeeded, and the static analysis can't tell such an object from one PHP# made. Its bounds, as `Page<Item>`, convert. Type.

### Section 12. Collections

- `list<T>` → `List<T>`, `array<K, V>` → `Map<K, V>`. Type.
- `[]` where a `Map` is declared → `[:]`, and where a `List|Map` union is declared → refuses rather than pick one. Type.
- `['a', 'b']` where a `Map` is declared → `[0: 'a', 1: 'b']`, the keys PHP numbers the elements with, since `[a, b]` is a `List` literal (line 1586). Each element of a literal lands in the value type of its place, so `['x' => ['a']]` in a `Map<string, Map<int, string>>` is `['x': [0: 'a']]`, and `['x' => []]` is `['x': [:]]`. A literal of keys and of elements without one, where a `Map` is declared, refuses, since PHP numbers those after the greatest `int` key. Type.
- `$list[] = $value` → `list.add(value)`. Tree.
- `empty($items)` → `items.isEmpty()`, and `unset($map[$key])` → `map.remove(key)`. Both.
- `=` at an index of an object whose class implements `ArrayAccess`, as a framework's collection or model, stays, and `unset` at one → `bag.offsetUnset(key)`. PHP's index write and `unset` call the object's `offsetSet` and `offsetUnset`, as the bridge's index write and the call do. Both.
- A write at a `List` index, and `unset` at one → refuses. PHP adds a key past a list's end where a PHP# `List` throws, and PHP leaves the keys after an `unset` as they are where a PHP# `List` renumbers its elements, so the value at an index after it differs with no failure. A write at an index of anything else but a `Map`, as an `array{…}` shape, refuses too. Both.
- `isset($map[$key])` → `map.get(key) != null`, since a `Map` read gives null for a missing key (line 1625) and `isset` is false for a null value. Both.
- `isset($list[$i])` and `$list[$i] ?? $x` of an `int` index → `list.getOrNull(i) != null` and `list.getOrNull(i) ?? x`, since a `List` read past its end throws, and `getOrNull` gives null there and below 0 (line 1624). Both.
- `isset` and `empty` of a property → the property's null check or truthiness test, only when the property always holds a value, as one with a default or a promoted one does, and no class its object may be declares `__isset` or `__get`. PHP gives a typed property that holds no value as unset, and asks those methods, where PHP# reads the property. `isset` and `empty` at a `List` index refuse, since PHP reads past the end without an error. Both.
- **A converted file never succeeds where PHP warned or failed, and never gives a different value without failing.** Where PHP warns, PHP# may throw instead: a warning is PHP's own signal of a bug, and a louder failure at the same spot loses no correct behavior. The reads below follow it.
- `$row['id']`, a read of a `Map` at a key it may lack, and `['id' => $id] = $row;`, which reads each key so → refuses. PHP warns on a missing key, and a PHP# `Map` read gives `null` and goes on (line 1625), which succeeds where PHP warned. A key read converts behind `??` or `isset`, which PHP reads without a warning. Both. Destructuring by position refuses too, since a plain PHP array is no tuple (line 1664), and so does destructuring inside another expression. Tree.
- `$jobs[0]`, a read of a `list` at an index → `jobs[0]`. Past the end PHP warns and gives `null`, and PHP#'s `List` read throws, which fails where PHP warned. It converts only on a `list` type, whose keys are 0 to n-1. An `array<int, X>` is a `Map<int, X>`, and a read of it refuses as a key read does: such an array may hold keys with gaps, as `array_filter` leaves one, where PHP's `$people[3]` reads key 3 and a `List` read would give the fourth element, a different value with no failure (line 1514). Type.
- `array-key` → `int|string`, and so `array` with no PHPDoc type, PHP's `array<array-key, mixed>`, → `Map<int|string, Any?>` (line 1514). A PHP array crosses into a `Map` keyed by `int|string` with each key as PHP holds it, so a keyed loop over one gives PHP's keys: on the engine, `['email' => 'a', 5 => 'x', '42' => 'y']` gives `'email'`, `5` and `42` both ways. A key the body reads, writes, tests or removes by is an `int`, or a string literal PHP keeps a string, as `'email'`. Any other key refuses, as a `string` local and `'42'`: PHP turns a string of an integer's digits into the `int`, and the `Map` keeps it a string, so the two reach different entries. Both.
- An array shape → refuses with the type. Type.
- A union of two collections, as `list<string>|array<string, int>`, and an `iterable<K, V>` whose key is other than `array-key` or `mixed` → refuses, since a PHP# type holds one collection and `Iterable<V>` reads values only. `iterable<V>` → `Iterable<V>`. A PHP# `Iterable<V>` parameter takes a new sequence of the values it is given, numbered from 0, as `Sharp\Internal\Sequence` on the engine, so an `iterable` parameter of a method or a lambda converts only where the body loops over its values alone. A keyed loop over it, a return of it, a call that passes it on, `instanceof` and a method call on it refuse, and so does a constructor's promoted `iterable` parameter, which every other method may read. Both.
- A keyed loop over a `Map` converts where the keys are `int`, or where the body reads the key only as text or as a key: a part of `.`, `.=` or an interpolated string, an index, or an array element's key. PHP turns a numeric string key into an `int`, and a PHP# `Map<string, V>` keeps a string: a PHP array that crosses into one gives its `int` key back as the string of its digits, which the engine's crossing plan names `string`, and the bridge lowers a loop over a `Map` that may be a PHP array through that crossing. So on the engine, a PHP loop over `['42' => 'a']` gives the key `int 42`, and a PHP# `Map<string, string>` gives `string 42`. The two show as the same text and find the same entry, so those reads keep PHP's meaning, and any other read, as `$key === $sku`, refuses. A spread of a `Map` converts only where the keys are `int`. Type.

### Section 13. `readonly`

- A `readonly` property or promoted parameter → `{ get; }` (line 2095). Tree.
- A `readonly` class → each property `{ get; }`. Tree.

### Section 14. Functions as values

- `fn($x) => …` and `function ($x) use ($y) { … }` → `(T x) => …`. Both.
- `static fn` and `static function` → the same lambda, without `static`. A static closure can't use `$this` and can't be bound to an object, so its body names no `this`, and each call of the lambda gives the result PHP's gives. The PHP# lambda is no static closure: in an instance method it holds the object, so plain PHP that binds it with `bindTo` or `Closure::bind`, or serializes it with what it holds, sees the object PHP's static closure never held. Both. 464 lines in 153 files, and 119 in 60.
- A by-reference capture `use (&$total)` → a plain capture, since a lambda captures the variable itself (line 2200). Tree. 26 files.
- A by-value capture `use ($total)`, and each variable an arrow function reads → the same plain capture, only when nothing writes `total` after its declaration, in the lambda or around it. Both.
- A call of a function value `$f($x)` → `f(x)`, and a call of a string or an array that names a function refuses (line 2165). Both.
- A closure type `\Closure(int): int` → `Function<int(int)>`, and one with a parameter by reference, a variadic or an optional one refuses. Type.
- A lambda that takes fewer parameters than every function type it may be passed as → the same lambda with each parameter it lacks of the function type that passes fewest, after its own, as `fn ($line) => …` that a collection's `map` calls with a value and a key → `(string line, int unused) => …`. PHP drops the extra arguments, and a PHP# lambda takes each one (section 14.1), which its body never reads. Each takes the type the function type gives it, or `Any?`, and the name the function type gives it when that name is camel case, or `unused`, with a number where the file already names a variable so. It asks the checker's own rule, `TCallableSignature::takes_more_parameters_than`, of each function type, so a plain `callable`, which takes `mixed ...`, takes any lambda. One whose next parameter the function type passes by reference refuses, since a PHP# parameter is never taken by reference. Both.
- `[$this, 'name']`, `'Class::name'` and `name(...)` → `this.name`. Both. An array or a string converts where a function type is declared, and refuses when the analysis finds no such method. A partial application with placeholders refuses.
- A built-in function's value, as `mb_trim(...)` → the lambda that calls the standard library member that runs it, `(string value) => value.trim()`, which takes as many parameters as the one function type it lands in passes, since PHP calls the built-in with each, each of the type and the name the built-in gives its parameter there, or `value` where the name is no PHP# one, as `string` is a keyword. The member fits the call the lambda makes by the rules of [a bare function call](#how-a-bare-function-call-converts). A value that lands in no function type, or in one with an optional or a variadic parameter, and one that a function type passes more arguments than the built-in takes, which PHP refuses with an `ArgumentCountError`, refuse. Both.
- A method and a property of one name → refuses (line 2346), as a Laravel model's `$casts` property beside its `casts()` method. A `.sharp` class declares one member of a name, so that `this.discount(…)` has one meaning, and renaming either member changes the name PHP code and the framework reach it by. Tree. 51 files.
- `??` stays. `$title ?: 'Dear'` → `(title != null && title != "" && title != "0") ? title : 'Dear'`, the truthiness test section 21's rule gives and the value, for a value that a second read gives again, as below. `?:` of any other value, as a call or an index read, reads it once: `match (this.find()) { string value when value != "" && value != "0" => value, default => 'untitled' }`, the `when` test section 21's rule gives, and `this.parent() ?? this` for an object that may be `null`, which is truthy where it is one. One of a scalar that is never `null` refuses, since its arm tests a type the value already has, which the checker warns on as `redundant-type-comparison`. Both.

### Section 17. Loops

- `foreach ($items as $item)` → `for (const item of items)`, and `foreach ($map as $key => $value)` → `for (const [key, value] of map)`. Both.
- A loop over the values of an object whose class implements `Traversable`, as a framework's collection or a generator → `for (const item of items)`, which the bridge lowers to PHP's own `foreach` over the object. A keyed loop over one refuses, since a PHP# loop gives a key only from a `List` or a `Map`. Both.
- A loop over any other value, as a `mixed`, a value that may be `null`, or a keyed loop over a `Traversable` object → refuses. A PHP# loop takes a collection its type names, and gives a key only from a `List` or a `Map` (section 17), where PHP's loop over `null` warns and runs no pass. Both.
- A loop into a pattern by position, `foreach ($pairs as [$key, $value])` → refuses, since a plain PHP array is no tuple, as destructuring by position refuses (section 12). A loop into a pattern of keys refuses as a keyed read does (section 12), since each row may lack a key. Tree.
- A body without braces → braces added (line 2903), and a body between `:` and `endif`, `endforeach`, `endfor` or `endwhile` → the body in braces, `elseif` → `} else if` and `else:` → `} else {`. Tree.
- `break 2` and `continue 2` → `break outer;` and `continue outer;`, and the loop they leave takes the name, `outer: for (…)` (line 3079), `break 1` → `break`. A count that leaves a `switch` refuses, since PHP counts it as a loop and PHP# writes it as a `match`, which no `break` names. Tree.
- A `for` with several initializations, conditions or increments → the same commas, where its initializations assign locals declared before it. Where one declares a local, each initialization → a statement of its own before the loop, in its order, as `let last = count - 1;`, and the loop → `for (; index < last; index++, last--)`, under the name a `break` of its body gives it, since a PHP# `let` declares one local and ends at a comma. The locals belong to the block around the loop, where PHP's live on after it too. Tree.

### Section 18. Strings

- `.` between two strings → `+`, and `.=` of a string → `+=`, a `.` and an interpolated string among them, which give a string whatever the analysis keeps of them. Type.
- `.` with an `int` or a `float` → a template, `` `x${count}` ``, which prints a number through PHP's own conversion. Type.
- `.=` of an `int`, a `float` or a `string` that may be null onto a string → `` text += `${count}` `` and `` text += `${note ?? ""}` ``, the template part `.` writes for the value. Type.
- `.` with a `bool`, which PHP prints as `1` or nothing, and a template as `true` or `false` (line 2940) → refuses. Type.
- `"Hi $name"` → `` `Hi ${name}` ``, each value an `int`, a `float` or a `string`, which a template shows as PHP does. A `bool` refuses (line 2940). Both.
- A `string` that may be null, in `.` or interpolated → `` `${title ?? ""}` ``, since PHP shows `null` as nothing. An `int` or a `float` that may be null refuses, since `?? ""` would give a union, which a template doesn't show. Both.
- Heredoc and nowdoc → a template (line 2927), without the closing label's indentation and the line break before it. Text takes a template's escapes for `\`, a backtick, `$` and control characters. A heredoc indented with both spaces and tabs, and text that is no UTF-8, refuse. Tree. 7 files.
- `__toString()` → `string toString()` (line 2977). Tree.

### Section 19. Equality, comparison and operators

- `===` and `!==` → `==` and `!=` when both sides hold only scalars and enums and share a type, as `string|bool` and `false`, or `array-key`, which is `int|string`, and `'id'`, or one side is `null`. The bridge lowers PHP#'s `==` between such types to PHP's `===`, so `'' !== false` holds both ways. Two sides that share no type, as `bool` and `int`, refuse: PHP's `===` is always false there, and PHP# has no `==` between them (line 3055). Type.
- `===` between two class values, `class-string` to PHP → `==`. A class value is the class's name, and the engine compares two without type arguments by their names, as PHP's `===` compares two strings, and a class value PHP gives has none (line 5006). `$value::class` is `Class.of(value)`, which carries the type arguments of an object of a PHP# generic class, so `Class.of(value) == typeof(Box)` is false for a `Box<int>` where PHP's `===` is true. So `===` refuses where a side may be the class of such an object, as `$value::class` of an `object` may, unless the other is `Order::class` of a class that takes no type arguments, which equals a class value just when that names it. A string and a class value refuse, since a PHP# class value equals only a class value. Type.
- `===` where a side may hold a type PHP# has none of, as a `resource` or an `array{…}` shape → refuses with that type. Type.
- `===` where either side may hold an object → stays `===` (line 3029). Type.
- `===` between a `mixed` and a string, a `bool`, an enum or `null` → `==`, since an `Any?` compared with `==` against those is equal only when it holds the same type and value (line 3028). Against a number it refuses, since an `Any?` compares an `int` with a `float` by value, where PHP's `1 === 1.0` is false. Type.
- `===` and `!==` between a `string` and `''` → `x.isEmpty()` and `x.isNotEmpty()`, since an application compares no string with a string fixed at compile time, and `""` names `isEmpty()` (spec section 24). Type.
- In an application, any other comparison these rules write with a string fixed at compile time, as `answer == 'yes'`, `name == "Shop\\Order"` or the `x != "0"` of a string's truthiness (section 21), and a `Map` read or write at one, as `sizes['small']`, is a compile error (spec section 24), so the proof keeps the file plain PHP and the report names the comparison. The converter writes no backed enum and no struct, since it knows neither the closed set of values nor the fields, and either would change the signature plain PHP calls. `Reply.php` of the whole-project fixture checks the report. Both.
- `===` between a string and `Order::class` or `self::class` → `==` with the text of the class's name, `name == "Shop\\Order"`, which PHP compiles in for `::class` and compares as two strings. `static::class` names the class PHP called, which only the running code knows, so it keeps the `===` rule above. Type.
- `===` where the sides may hold an `int` and a `float` → refuses, since `1 === 1.0` is false and PHP# compares them by value (line 1705). Type.
- `===` on a collection → refuses, since PHP compares keys and order and PHP# compares elements (lines 3023 and 3032). Type.
- Loose `==` → `==` when both sides have one scalar type, and refuses otherwise. Type.
- `/` with a `float` side → `/`. `/` of two `int`s, as `$total * $rate / 100`, whose value lands in a `float` → `(float) (total * rate) / 100`. PHP's `/` of two `int`s gives an `int` where the quotient is whole and a `float` where it isn't, and PHP#'s truncates (line 5138). A `float` place turns PHP's whole quotient into a `float` too, so there both divide as floats and give PHP's value. A place that takes both an `int` and a `float`, as an `int|float` return or a local, or a property of no type → `total == 0 || count % total == 0 ? count / total : (float) count / total`, which gives PHP's value and type: the `int` where `%` finds the quotient whole, the `float` where it doesn't, and `/`'s own `DivisionByZeroError` for a divisor of 0, which `%` would name `Modulo by zero`. A divisor written as a nonzero number drops the `== 0` test. One pair differs: PHP's `PHP_INT_MIN / -1` is the `float` `9.2233720368547758E+18`, and PHP's `PHP_INT_MIN % -1` is 0, so the converted form takes the `int` branch, whose `intdiv` throws `ArithmeticError`. Each side is read twice, so a side that runs code refuses, and so does a place that takes only one of the two types, naming the division. `intdiv($a, $b)` of two `int`s → `a / b`, in parentheses inside another expression, which the bridge lowers to PHP's `intdiv`. `/=` divides into a `float` local only. Type.
- `instanceof` → `is`, and `!$x instanceof A` → `x is not A` (line 3652). `instanceof self` → `is` the class's name, as `self` converts. Tree.
- `instanceof` of a class value, as `$item instanceof $class`, and `instanceof static` → refuses. `is` tests a type the code names (line 3691), which a class value is not, and `Self` names the class PHP called only as a return type. Tree.

### Section 20. Enums

- A PHP enum → a PHP# enum. Tree.

### Section 21. Pattern matching

- A condition that is no `bool` → the comparison its type gives: `x != null` for `T?` of an object or a class value, which are always truthy, `!list.isEmpty()` for a collection, `x != "" && x != "0"` for a string (line 3752). Type. A comparison of several parts reads the value more than once, so it converts for a variable, which a second read gives again. A property never narrows, so a test of one reads it once, and the code the test guards reads a binding of it: an `if` or a `while` whose body reads a property it tests by truthiness, `!== null` or `instanceof` binds it, `this.pages is int pages && pages != 0`, and an `if` that always leaves where `=== null` or `!… instanceof` holds binds it with `is not` for the statements after it, `if (this.logger is not Logger logger) { return; }`. The name is the property's, or `pages2` where the method has a `$pages`. Where a call or a write may change the property before a read, the read stays the property's, as PHP reads it. Any other `int`, `float` or string, as a call's, is read once by a `match` on the values PHP reads as false, `match (this.name()) { "" or "0" => false, default => true }`, with `null` among them where it may be null. A union of such types, an empty list's `[]` and an always-truthy object among them, as `int|string`, is read the same way, as `match (value) { 0 or "" or "0" => true, default => false }` for `!$value`. A union that holds a `Map` refuses, since no pattern matches an empty one beside the union's other types. Both.
- A condition of an object, an enum case or a class value that is never null → `true`, since PHP reads every such value as true, and `match (this.other()) { default => true }` for one a second read may not give again, which still runs it once. `$order ?: $fallback` of one → `order`, since PHP never reads the fallback. Both.
- A condition of a value of no known type, a `mixed` → one read through a `match` on every value PHP reads as false, `match (value) { null or false or 0 or 0.0 or "" or "0" or [] => false, default => true }`. A condition of a type parameter that may hold a scalar refuses, since a pattern compares with `==`, which a type parameter has only through a bound. Both.
- A condition, `(bool)` or `!` of an `int`, a `float` or a string → the test of that type only where the value holds the type at runtime: a literal, an expression whose operator gives it, a parameter, a local each value written to which holds it, or a property or call whose native declaration gives it. A type only PHPDoc gives, as a framework model's `@property int $count`, may hold `"0"`, which PHP# reads by the type where PHP reads its truthiness, so it refuses, as a `(string)` of one keeps its template. Both.
- A condition, `!`, `&&`, `||` and `?:` of a value only PHPDoc types `bool`, as a framework model's `@property bool $active` → the value as it is, with no proof of its type, since the bridge lowers each to PHP's own operator on the value, which reads any value it holds, as `1` or `"abc"`, as PHP does. `Label::flagged` in the whole-project fixture checks it on the engine. `(bool)` of such a value, a `match (true)` arm and `xor` still refuse, since they read it by its type. Both.
- `if ($order = $this->find($id))`, an `if` whose condition assigns a local → the assignment on its own line before the `if`, and the test of the local its type gives, `const order = this.find(id);` and `if (order != null)`, since a PHP# assignment is a statement. PHP runs the assignment and then tests the value, as the two lines do, and the local is in scope after the `if`, as PHP's is. An `else if` whose condition assigns refuses, since a line before the `if` would run the assignment where PHP runs it only when the conditions before it fail. Both.
- `if (($count = $this->count($id)) !== 0 && $count > 1)`, an `if` whose condition first assigns a local that a comparison reads → the assignment on its own line before the `if`, `const count = this.count(id);`, and `if ((count) != 0 && count > 1)`. PHP runs the left side of each operator first, so the assignment runs before every other part of the condition, as the line before the `if` runs it. Both.
- `return ($found = $text) !== null ? $found : '';`, a `return` whose value first assigns a local, in parentheses on the left side of each operator or in the condition of `?:` → the assignment on its own line before the `return`, `const found = text;`, and `return (found) != null ? found : '';`, since PHP runs that assignment before any other part of the value. Both.
- `match` → `match`, when each arm's comparison passes the `===` rule of section 19, since PHP's `match` compares with `===` (line 3426). Both.
- A `match` on an `int` with no `default` arm → the same `match` with `default => throw new UnhandledMatchError(`Unhandled match case ${code}`)`, PHP's own message for an `int`, where the value runs nothing when read again. One on any other value with no `default` refuses, since PHP's message quotes such a value as its `zend.exception_string_param_max_len` setting cuts it, which no conversion can know. Both.
- A `match` on a value that runs nothing when read again, with an arm on a value that is no constant → the chain `match (true)` writes below, of `==` tests, as `code == limit ? 'at the limit' : 'under'`, each passing the `===` rule of section 19, and ending in `UnhandledMatchError` for an `int` with no `default`. A value that runs code when read refuses, since each test reads it again. Both.
- `match (true)` with conditions that are no constants, and a `default` arm → a chain of ternaries, `weight > 30 ? 'freight' : express || abroad ? 'priority' : 'standard'` (line 3767), or `if … else if … else` where it stands as a statement. The chain takes parentheses inside another expression, as `match (true) { … } + $extra` is `(express ? 5 : 0) + extra`, and none as a value a `return` gives or an assignment writes. PHP runs the arm of the first condition that `===` finds `true`, which for a `bool` condition is the first one that holds, and `a, b =>` is `a || b`. A condition of another type refuses, since PHP's `true === 5` is false where a PHP# condition takes a `bool`. A PHP# `match (true)` with `true when …` arms is no form, since the checker warns on its pattern `true` as always equal to its value. Both.
- `switch` → `match` with block arms, when no arm falls through (line 3426). Tree. 6 files. Cases with no statements of their own join the next with `or`, those that join `default` go, since `default` covers them, a `switch` without `default` gains `default => {},`, `switch … endswitch` is the cases in braces, and each case passes the `===` rule above, since `==` and `===` agree there. A case that runs on into the next, a `break` or `continue` that leaves before its case ends, a `case` of a numeric string or `null`, and one that joins `default` with a value that runs code refuse. A constant's value counts as a literal's does. On a value that may be `null`, a `case` of a value PHP reads as `false` refuses too, `false`, `0`, `0.0` and `''`, since PHP's `null == ''` holds and the pattern doesn't match `null`, as does a `case` whose value the analysis doesn't know.
- A `switch` with a `case` on a value that is no constant, which no pattern takes → an `if … else if` chain of PHP's loose `==` tests, `if (code == limit) { … } else if (code == 0 || code == (limit + 1)) { … } else { … }`, each passing the loose `==` rule of section 19, where the value runs nothing when read again. PHP tests the cases in order and runs the first that holds, and `default` where none does, as the chain does: cases with no statements of their own join the next with `||`, a `default` last is the `else`, and a `default` before other cases is the branch where none of them holds, `!(code == low || code == high)`, after which the last branch is the `else`. Each branch keeps its statements in place, one level of indentation in, and the `break` that ends one leaves. The rules of the `match` above for a case that runs on and a `break` that leaves early hold too. A value that runs code when read, a case that fails the loose `==` rule, a `default` before a case whose value runs code, which its branch reads again, and a case with a value that runs code that joins a last `default` refuse. Both.
- `and`, `or` and `xor` → `&&` and `||`, and `xor` refuses. Tree.

### Section 22. Inheritance

- `extends A implements B` → `: A, B`. Tree.
- An open method → `virtual`, one that replaces a parent class's → `override`, and a `final` or `private` one → nothing (line 3782). Both.
- A static method of an interface → refuses, since a PHP# interface declares instance members. Tree.
- An override whose parameter, as PHP# writes its type into PHP, takes less than the PHP declaration of the method it replaces → refuses, since PHP links an override only when it takes at least that. An untyped PHP parameter typed by the parent's PHPDoc does. Type.
- An override of a plain PHP method declared `array` that returns a `Map` → `public override Map<string, int> totals()`. A member that overrides plain PHP's keeps plain PHP's PHP form (spec line 1711), so the method declares `array` in the PHP it compiles to and PHP links it. Type.
- A plain PHP trait a class or an enum uses → listed in the header, after the base class, the backing type and the interfaces (line 4525). Tree. A `use` block with `insteadof` or `as` refuses.
- An interface's constant → the constant with no access modifier, as the interface's methods take none (line 4393), by a class constant's rules. Tree.
- An interface's property with a `get` hook alone → `T name { get; }`, and one with a `set` hook refuses, since an interface property states `get` or `init` (line 4285). Tree.
- A trait declaration → refuses, since PHP# declares no traits. Tree. 16 files.

### Section 23. Namespaces and imports

- `namespace A\B;` → `namespace A.B;`, and `use A\B;` → `import A.B;`. Tree.
- A class in code → its name as [how a name prints](#how-a-name-prints) says. Both.
- A root function of a library whose name is a class of its folder's namespace in another case, as `str()` beside `Str` → refuses, since `Text.str` names the class. Type.
- A namespace part, a type, an enum case, a constant, a method, a property, a field or a parameter whose name breaks the case section 24 gives it → refuses, naming the PHP# name. The checker warns on it, and renaming it changes the name PHP code reaches it by. A method that overrides one keeps its parent's name. Tree.
- A local or a `catch` variable whose name breaks section 24's camel case → its camel case name, wherever the method names it, its lambdas included: `$line_total` → `lineTotal`. No code outside the method reaches a local by its name, since `compact`, `extract` and a variable named by a variable refuse. One whose camel case name is another variable's or parameter's of the method refuses. A static property keeps the name its class declares, as `Settings::$page_size` is `Settings.page_size` beside a renamed local `$page_size`. Tree.
- A class named `Module` → refuses, since `Module.sharp` holds only its folder's module (section 32). Tree.
- `use function` → no line, since each call imports the namespace. `use const Vendor\Pdf\SIZE` → `import Vendor.Pdf;` and `Pdf.SIZE` (line 4345). Tree.
- PHP's own constant → the standard library constant whose value it is, `PHP_INT_MAX` → `Int.MAX` (line 4347). The codex records the constant a standard library constant's value is, as `global.PHP_INT_MAX` is `Int.MAX`'s, so the converter reads it from declarations, as decision 4 asks. Any other, as `PHP_EOL` or `JSON_HEX_TAG`, refuses, since PHP# code reads PHP's constants only through the standard library (decision 083). Both.
- `new $class(…)` of a class value → `new (type)(…)`, when the class's constructor is `required` (line 4968), which the checker checks. `new` of a string refuses. Both.
- `new static(…)` → `new Self(…)`, which makes an object of the class PHP called (line 5100). In a `final` class it calls the class's own constructor. In any other class that declares a constructor, the constructor becomes `public required Coupon(…)`, which `new Self(…)` calls on the class and on every subclass. `required` asks a PHP# subclass to keep a constructor `new Self(…)` can call, which PHP leaves to the call at runtime, and the proof finds a subclass that doesn't, as a plain PHP one whose constructor takes more. A class that declares no constructor refuses, since declaring one changes the constructor PHP's reflection gives. Both.

### Section 24. Built-in types and `Any`

- `mixed` → `Any?`, `?T` → `T?`, `object` → `Object`. Type.
- An intersection, `Item&Shareable` → `Item & Shareable`, in parentheses inside a union or a nullable type, as `(Item & Shareable)?` (line 3730). Type.
- `class-string` → `Class<Object>`, the class value of any class (line 3736). A string that names no class is none, which the engine checks where the value enters PHP#, as decision 9's `TypeError` at entry says of every PHPDoc type. `class-string<T>` → `Class<T>`. `enum-string`, `interface-string` and `trait-string` refuse: an enum's class value is a `Class<UnitEnum>`, which PHP# names only in the standard library (line 4347), and no type holds every interface or every trait. Type.
- `(int)` and `(float)` of a number, and `(string)` of a number, stay, and the aliases `(integer)`, `(double)`, `(real)` and `(binary)` become them. `(int)` and `(float)` stay even on a value of their own type, since PHP#'s run PHP's conversion at runtime and a type only PHPDoc gives, as a framework's `@property int` that holds `"5"`, is no proof of the value. `(string)` of a string leaves only where a native declaration or a literal makes the value one at runtime: a literal, a text expression, a parameter of the method, or a property or a call declared `string` natively or by the converted class. `(string)` of any other value the analysis types `string` → `` `${label}` ``, and of a `string` that may be null → `` `${note ?? ""}` ``: the bridge lowers a template's `string` value into PHP's interpolation, which converts the value it holds at runtime as `(string)` does, a `5` a `@property string` holds included, and `(string)` of `null` is `""`. `(string)` of an object whose every class is a plain PHP class or interface that declares or inherits `__toString` → `email.toString()`, and `.` and interpolation of one → `` `${email}` ``. PHP# reads a plain PHP class's `__toString()` as its `toString()` (spec section 18), so both run the `__toString` PHP's `(string)` calls. Any other cast refuses, since a PHP# cast converts a number and a template shows one type. Both.
- `(bool)` → the comparison a condition of the value's type gives (section 21), as `(count != 0)` and `!items.isEmpty()`, since PHP# has no `(bool)` and a comparison replaces it (line 4719). A `bool` a declaration makes one at runtime, as a parameter or a native property, is its own `(bool)`, so the cast leaves. Any other value the analysis types `bool` refuses, since a type only PHPDoc gives is no proof of the value, and so does a value of no test, as a `mixed`. Both.
- `(array)` and `(object)` → refuses (line 4719). Tree.
- An `int` literal where a `float` goes, which PHP turns into a `float` → the `float` of the value it writes, so `1` is `1.0`, the octal `017` is `15.0` and the hex `0x1F` is `31.0`. An integer literal past `PHP_INT_MAX`, which PHP reads as a `float` → that `float`: a decimal one's digits with `.0`, and a hex, octal or binary one folded digit by digit as PHP's `zend_hex_strtod` does, so `0x1_0000_0000_0000_0000` is `1.8446744073709552e19`. Type.
- `try`, `catch` and `finally` stay, and `catch (Exception $e)` → `catch (Exception e)` (line 6151), `catch (Timeout|Refused $e)` → `catch (Timeout|Refused e)`, which the bridge lowers to PHP's own multi-catch. Both.

### Section 25. Referring to classes

- `X::class` → `typeof(X)`, `static` → `Self`, `self` → the class's name (line 4870). Tree.
- `$x::class` of an object → `Class.of(x)`, and of a value that may be `null` refuses, since PHP's throws there. Type.
- A static call through `self`, `self::m()`, → `Name.m()` in a `final` class or an enum, and in any class where `m` is a static method the file declares whose return type and body, and those of each method it calls through `self` in turn, name neither `static` nor `parent`. PHP's `self::m()` forwards the class PHP called, which only late static binding in `m` reads, and a call through the class's name doesn't. Any other `self::m()` refuses, as a method a parent declares, whose body is in another file. `self` in a constant, a static property and `new self` keeps the class's name, which means the declaring class (line 5015). Tree.
- A static of a class value, `$kind::find(7)`, `$kind::find(...)`, `$kind::$count` and `$kind::MAX`, where `$kind` is a `class-string<T>` of a type parameter `T` of the class or the method and its read runs nothing → `T.find(7)`, `T.find`, `T.count` and `T.MAX`, which reach the statics of the type argument the code runs with (line 1507). PHP# reaches a static only through its class's name or a type parameter, so `kind.find(7)` is a compile error. Both.
- A static call through a class held at run time, whose method the analysis knows → the call through reflection's invoker, `kind.methods().first(method => method.name == nameof(Order.label)).createInvoker<Function<string(List<Any?>) uses Database>>()([7])`, by the method's `nameof`, a `keyof Order`, which an application compares where it refuses a string fixed at compile time (sections 6.3 and 24), and which runs the class's own `label` before one it inherits, as PHP's call does (line 5527). The invoker lists the effects the engine holds the method to (section 29): those the analysis solves for a PHP# method, and those its `extern` line declares for a plain PHP one. It gives the result the method declares where PHP checks the type the analysis gives the call. Where only PHPDoc gives that type, it gives `Any?`, which `as` checks into the type where the code reads it, as a wider value is checked (section 21): `… as string ?? throw new TypeError("Return value must be of type string")`. A call whose method the analysis can't find, a named argument, which the invoker's `List` has no name for, a result of a type no PHP# test gives, and a method that may have every effect refuse. Plain PHP no `extern` declares may have every effect, so the refusal names the line that declares it, as `extern App.Order.label uses any;`. Both.
- A static property through a class held at run time, `$kind::$count` → `kind.properties().first(property => property.name == nameof(Order.count)).get(null)`, which `as` checks into the type the analysis gives the read, in parentheses, as a static call's result is. `$kind::$count = 0;` as a statement → `….set(null, 0)`, which checks the value against the property's type, as PHP's write does. A compound write, `++` and `--`, and a write whose value the code reads refuse, since `set` is a statement of its own and gives no value back. Both.
- A constant through a class held at run time, `$kind::MAX` → `kind.constants().first(constant => constant.name == "MAX").value()`, which reads the constant of the class the value holds, as PHP's read does, and which `as` checks into the type the constant declares, in parentheses, as `$kind::$count` is. A subclass's constant keeps a declared type, and the analysis gives the read the value of the class it names, which a subclass may replace. A constant that declares no type takes the type of its value where it or its class is `final`, and refuses elsewhere, since a subclass may give it a value of another type. A constant the analysis finds no declaration of refuses. `nameof` names no constant, so the name is a string fixed at compile time, and in an application the proof keeps the file plain PHP (section 24). Both.
- A static method value through a class held at run time, `$kind::find(...)` → the lambda that calls it through reflection's invoker, `(int id) => kind.methods().first(method => method.name == nameof(Order.find)).createInvoker<Function<Order?(List<Any?>)>>()([id])`, with the method's parameters. The invoker lists the method's effects and gives its result as a static call's does. Where only PHPDoc gives the result's type, `as` takes the invoker's `Any?` into it, which PHP checks where the method returns, and a return that can't be `null` adds `?? throw new TypeError(…)`. A method with an optional, a variadic or a by-reference parameter refuses, since a PHP# lambda takes none of them, and so do a return of a type no PHP# test gives and a method that may have every effect. Both.
- A property or a method named by a variable, `$x->$name` and `$x->$name()` → refuses (line 4973, decision 030). Tree. 23 and 10 files.

### Section 27. PHP# files

- `<?php` and `declare(strict_types=1);` → removed, since PHP# is always strict (line 5295). Tree.
- A file's one namespace in braces, `namespace App { … }` → `namespace App;` and its body out of the braces, one indentation level out, since a PHP# file's first line names its one namespace. A file of several namespaces, and PHP's root namespace in braces, refuse. Tree.
- A class-like named unlike its file, as `Legacy_Order_Line` in `Line.php` → refuses, since a `.sharp` file declares one type named like the file (line 5308). Renaming the file changes the path Composer's class map and a framework's file scan find it by, and renaming the class changes the name every caller, every string that names it and every plugin registry uses. Neither keeps what the PHP meant. Tree. 62 files.
- A file without `strict_types` → the same removal, which makes its calls strict. The proof's analysis and the project's tests catch a call that relied on coercion. Tree.
- `__DIR__` and `__FILE__` → `Position.current().directory` and `.file` (line 5319). Tree. 66 files with `__DIR__`, `__FILE__` or `__LINE__`. `__LINE__` refuses, since the conversion moves lines and `Position.current().line` gives the `.sharp` file's.
- `__CLASS__` → `typeof(Order)`, as `self::class` converts. `__METHOD__`, `__FUNCTION__`, `__NAMESPACE__` and `__TRAIT__` → the text PHP compiles in their place, as `"Shop\\Order::total"`, `"total"`, `"Shop"` and `""`: the class file's own declarations fix it, and the conversion keeps the class, the method and the namespace PHP names. In a property's accessor they are the accessor's name, as `"$label::get"`, and outside a method, as in a property's default, `""`. In a lambda, `__FUNCTION__` and `__METHOD__` refuse, since PHP's name of a lambda holds the line it starts on, which the conversion moves. Tree.

### Section 29. Effects

- `getenv()`, `echo` and `exit` → refuses. PHP# reaches them through `Environment`, `Console` and `Process`, which a class receives through its constructor, and adding a constructor parameter changes every caller.
- A call in an enum's method with an effect the checker names → refuses, since an enum has no effects (line 6511): a call of plain PHP whose `extern` declares one, by the member's, then the class's, for the class the call names and each parent, nearest first, or a call on an object of an effect class. A plain PHP call no `extern` covers, and creating or throwing an exception, have no such effect, so an enum that makes one converts. PHP has no `emit`, and the proof's analysis reads the effects of a PHP# method the enum calls. Type.

### Section 30. Tuples

- `[$a, $b] = $this->pair()` of a tuple type → refuses. Only a PHP# hint makes a tuple type (`scanner/ttype.rs`), so a plain PHP file meets one only from a hand-written `.sharp` method, which the fixture cases can't hold.

### Refused by the language

Each of these refuses its file, and the message names the line:

- the `@` silence operator, since `@` marks a keyword used as a name (line 154): 5 files
- an anonymous class, since no type nests (line 2514): 2 files
- a by-reference parameter, return, `foreach` or assignment `=&`, since PHP# passes every argument by value (line 2262) and a lambda captures the variable itself (line 2200): 29, 2 and 2 files
- a method named by a variable (line 4973, decision 030): 10 files
- `include`, `require` and `eval` (lines 827 and 5306): 7 files
- a keyed `yield` (decision 042): 2 files
- `goto`: 1 file

`__invoke` (2 files) and `__destruct` (1 file) refuse too, since a PHP# method's name never starts with `__`, which the checker refuses as no PHP# syntax.

## The modules

```text
sharp/mago/
├── crates/converter/                     new crate mago-converter, beside crates/sharp-bridge, which lowers PHP#
│   │                                     into PHP the other way
│   ├── src/lib.rs                        pub fn convert(input: &Input) -> Result<Vec<u8>, Vec<Refusal>>
│   │                                     pub struct Input { file, program, names, codebase, artifacts, library }
│   │                                     pub struct Refusal { span, reason }
│   ├── src/edits.rs                      pub struct Edits: replace(span, text), replace_range(start, end, text),
│   │                                     insert(offset, text), delete(start, end), render(source, start, end),
│   │                                     finish(source) -> Option<Vec<u8>>
│   ├── src/types.rs                      pub fn type_text(union, codebase, imports) -> Result<String, String>
│   │                                     pub struct Imports: new(namespace), add_use(alias, name),
│   │                                     is_default(class), name_of(class) -> Result<String, String>,
│   │                                     import(name) -> String, added()
│   ├── src/library.rs                    pub struct Library: new(forms, codebase), members(function) -> &[Member]
│   │                                     pub struct Member { class, name, shape, call, in_order }
│   │                                     pub enum Shape { Static, Method, Property }
│   │                                     pub fn type_test(function) -> Option<&TUnion>
│   │                                     pub fn differs(member, function, codebase) -> Option<String>
│   │                                     pub fn short(name) -> &str
│   ├── src/declaration/                  crate-private: mod.rs holds attributes, docblocks and visibility
│   │   ├── class.rs                      the class header
│   │   ├── members.rs                    properties and methods
│   │   └── constructor.rs                parameters, promoted ones included, and what a constructor sets
│   ├── src/body/                         crate-private: mod.rs walks statements and expressions
│   │   ├── locals.rs                     variables, locals and assignment
│   │   ├── conditions.rs                 conditions from PHP's truthiness, `isset` and `empty`
│   │   ├── loops.rs                      loops, `break`, `continue` and `unset`
│   │   ├── matching.rs                   `match`, and `switch` as a `match` statement
│   │   ├── access.rs                     member and constant access
│   │   ├── calls.rs                      calls, their arguments, calls of a function value, type tests and `new`
│   │   ├── lambdas.rs                    lambdas and what they capture
│   │   ├── builtins.rs                   a built-in's call as the library member that runs it
│   │   ├── operators.rs                  operators and casts
│   │   ├── strings.rs                    literals and concatenation
│   │   └── collections.rs                array literals
│   └── tests/                            cases/<construct>/{input.php, output.sharp}, and project/, the
│                                         whole-project fixture, with project.sh
├── crates/sharp-bridge/src/lower/inline.rs   InlineForm::php_call() -> Option<&PhpCall>, InlineForm::in_order()
│                                         pub struct PhpCall { function, arguments }
│                                         pub enum PhpCallArgument { Slot(usize), Literal(bytes), Constant(bytes) }
│                                         PhpCallArgument::literal(literal), which both sides compare by
│                                         InlineForms::iter() -> (class, member, form)
├── crates/orchestrator/src/service/incremental_analysis/compile.rs
│                                         IncrementalAnalysisService::standard_library_forms(refusing) -> InlineForms,
│                                         and lower_library, sharp_files and errors, which compile now shares
├── crates/server/src/server.rs           pub fn codebase(&self) -> &CodebaseMetadata
│                                         pub fn analyze_file_with_artifacts(&self, file_id)
│                                         pub fn standard_library_forms(&mut self, refusing)
│                                             -> Result<InlineForms, ServerError>
│                                         pub fn files_reaching(&self, files: &[FileId]) -> Vec<HashSet<FileId>>
├── crates/database/src/loader.rs         pub fn mark_sharp_file(file: &mut File, workspace: &Path)
├── src/commands/convert.rs               new: ConvertCommand { paths, dry_run }, execute(configuration, color_choice)
├── src/commands/compile.rs               standard_library(root, database) and project_database(orchestrator,
│                                         workspace), now pub(crate) for convert
└── src/utils/git.rs                      pub fn committed_files(workspace) -> Result<HashSet<PathBuf>, Error>
                                          pub fn stage_rename(workspace, from, to) -> Result<(), Error>
```

Each module of `declaration/` and `body/` holds one `impl Converter` for one construct family, the state of one file's conversion, so a family grows in its own file. The command alone talks to the server, the file system and git, so the crate reads nothing but its `Input`.

## Order of work

The converter lands in one pull request, family by family, in this order. Each family ends in a fixture pair per construct and a run of the whole-project proof. The first is the smallest set that converts a real class file.

1. **Declarations.** Files, namespaces, imports and names, classes with their header, properties and fields, methods, constructors of classes with no parent class, attributes, `$` and member access, `+` and templates, `===`, `is` and `is not`, `X::class`, `new` with its type arguments, casts, `try`, named arguments, locals, type tests, and library functions. Proves a real class file converts, compiles, links to its plain PHP subclasses, and keeps git's history. The whole-project proof lands here, so every later family runs it.
2. **Conditions and loops.** Conditions from their type, loose `==`, `match`, `empty()`, `isset()` and `unset()`, `foreach`, bodies without braces, and locals across blocks. Proves PHP's truthiness and loops convert with their meaning kept.
3. **Built-in calls.** Every member `inline_forms` gives with PHP's meaning, and each refusal that names the difference. Proves the forms grow with the standard library and nothing else.
4. **Types and inheritance.** Subclass constructors with `: super(…)`, interfaces, abstract classes, enums, class constants, statics and `static virtual`, `@extends`, header traits, property hooks, `readonly` classes, `clone` as `with { }` and `__toString()`. Proves a whole class hierarchy converts in either order.
5. **Functions as values.** Lambdas, captures, method values, calls of a function value, spreads and `new` of a class value. Destructuring refuses: by key as a keyed read does (section 12), and by position since no plain PHP type is a tuple. Proves capture keeps its meaning.
6. **Text and branches.** Interpolation, heredoc, magic constants and `switch`. Proves the last syntax-only constructs.

## Tests

- **A fixture pair per construct:** `crates/converter/tests/cases/<construct>/input.php` and `output.sharp`, with a `refusal.txt` instead for a refusing construct. One test runs each through the converter against a small project of the case's own files, and compares the text exactly. Each case is an application, as `tests/cases/composer.json` says, since users convert their applications, unless its own `composer.json` says otherwise, as `visibility` and `library-fixed-strings` say `"type": "library"`. As `mago convert` does, the test analyzes the converted text as its package's, and an issue the proof keeps a file plain PHP for refuses it. So `refusal.txt` holds the converter's refusals, each `line:column: reason`, or else the analysis's, each as the command reports it, `at line <n> of its PHP#: <level> <code>: <message>`. A case that converts analyzes clean. The first pair is `new-generic`, the spike's `Crate`: a `new` whose arguments come from a property's declared type, and one whose come from a method's declared return. A float in a template keeps a pair too.
- **The whole-project proof:** `crates/converter/tests/project/`, a Composer project with the PHP# Composer plugin, one PSR-4 folder, a plain PHP library with a root function, and the neutral refinement worker as its extension host. `crates/converter/tests/project.sh` checks, after `mago convert`: `mago compile` accepts every file, plain PHP subclasses included; `mago analyze` has no new error and only the warnings decision 9 lists; and `run.php` prints the same output on the engine. `sharp/bin/test` runs it after the PHP# suite, so every pull request runs it. The fixture has no test suite: a project's own tests are its user's gate, as decision 9 says.

## Decisions the maintainer approves

Decisions 1, 3, 5, 8, 10, 11 and 12 are approved as they stand. Decisions 2, 4, 6, 7 and 9 change as the maintainer's verdict on this PR asks, and 13 is new.

1. **Approved: the crate is `crates/converter`, `mago-converter`, and the command `mago convert <paths> [--dry-run]`.** Paths are required.
2. **The converter writes declared, PHPDoc, refined and inherited types, and an inferred one only as a closed method's return.** A method no subclass replaces, `final`, `private` or in a `final` class, whose PHP return is `mixed`, none, or `?T` that never gives `null`, returns the join of the values its body returns, where each has a type PHP# names, as the maintainer's goal asks: its declaration holds each such value, so PHP returns each as the narrower type does, and no subclass can return the wider one. An open method keeps PHP's return, and refuses where PHP# can't write it. A type the codex marks `inferred: true` on a parameter, a return or a property is inherited, and it writes it. `new` takes its type arguments from the declared type its value goes into, or the class's bounds, never from the analysis. A local declared first in the body takes the types of the values assigned to it only when a declaration gives each, or its `@var` tag's, and refuses otherwise, as [section 3](#section-3-scope) says.
3. **Approved: visibility keeps PHP's reach, but where a project's type or member is too wide.** An open method `virtual`, and a method that replaces a parent class's `override`. A type and a member PHP makes public are `public` in a library, and in a project take the access level decision 9 gives them.
4. **A bare function call's form comes only from declarations,** as [how a bare function call converts](#how-a-bare-function-call-converts) says: a library's function through its namespace or its folder's, a type test as `is`, and a built-in only as a standard library member whose inline form runs exactly that function with PHP's meaning. Any other built-in refuses the call, naming the function and the difference, and nothing is added to the library for the converter.
5. **Approved: nested rewrites are edits on owned tokens, and a reordering rewrite renders its children.**
6. **A name prints by the file's own names,** a root class of `Builtins.sharp` bare, and a missing one gets an `import`, `import … as …` where the short name is taken, a root class takes it, or PHP# reserves it, as `Any`, `Equatable` and `Error`.
7. **Each file is proven in memory before it is written:** analysis and lowering through `Server::compile`, against the whole project with the earlier conversions in place, with fresh extension hosts once they load a converted file. The project's `ignore` entries and baseline apply to host rules' codes only.
8. **Approved: a file converts only as the last commit holds it, its converted text is written at its `.sharp` name, then the index records the rename as `git mv` does, and then the plain file leaves.** Review 301 found that an untracked file lost its plain PHP, which nothing held, so a file git holds no commit of as it is refuses, and a write that fails leaves the plain file where it was.
9. **The proof compares warnings and errors, keyed by file, level, code, message and line, with duplicates counted.** A conversion may add `redundant-docblock-type` in a plain PHP caller whose PHPDoc the converted class now declares. The summary lists it, and any other new issue refuses the file. `too-wide-member` is an error in a project, a package whose `composer.json` does not say `"type": "library"` (spec section 5), so the converter writes no type or member too wide there. A class, an interface or an enum that nothing outside its namespace uses is `internal`, and any other is `public`: one function of the analyzer, `types_only_their_namespace_uses`, gives the types that are `internal` both to the converter and to the check, so the two never disagree. A use of a type is a use of it or of a member of it, an `extends`, an `implements` and an override included, and a type plain PHP reaches through an `[Export]` method or a framework through a marked attribute stays `public`. Each member PHP makes public takes the narrowest access level its uses need, by the rule the check reads them with. A use is a reference the project's analysis records, through the class or a subclass's object, and a subclass that replaces the member. The class's own code alone needs `private`, a subclass's code too `protected`, other code of the class's namespace or one below it `internal`, and any other code, a subclass outside the namespace beside other code of the namespace, or code outside every class and function `public`. A member nothing the analysis reads uses is `internal`, as one only a view template uses is (spec section 5), since a template, a string callable or a route the analysis never reads may reach it. A member that replaces or implements another keeps that one's access, a constructor and a magic method stay `public`, as PHP calls them itself, and so does a member a framework reaches through reflection, which an attribute marked `[DynamicallyAccessed]` on the member or its class says. A library's members stay as PHP declares them, since the projects that install it use them. A property a subclass replaces stays a property, `internal` or `public`, since a field replaces nothing, and an abstract method is at least `protected`. A member PHP declares `protected` or `private` keeps its level. The summary also says the project's tests, compared test by test, are the gate for what analysis can't see: a `TypeError` at entry (line 1076), a renumbered `int`-keyed array (line 1514), an `int` that becomes a `float` in a `List<float>` (decision 074), `(int)` of a `float` no `int` holds, where PHP warns and gives `7766279631452241920` for `1.0E+20` and `0` for `NAN` and PHP# throws `ArithmeticError: The float 1.0E+20 is not representable as an int`, and an `int` that overflows, where PHP's `PHP_INT_MAX + 1` gives the `float` `9.223372036854776E+18` and PHP#'s throws `ArithmeticError: Integer overflow`. The converter can't refuse every cast and every sum, so it refuses none of them.
10. **Approved: `autoload-dev` files stay out** (line 5380).
11. **Approved: the command names what a converted file leaves:** lint, guard and format rules.
12. **Approved: three public functions join existing modules:** `Server::codebase`, `Server::analyze_file_with_artifacts` and `loader::mark_sharp_file`.
13. **New public API for the standard library's forms,** which decision 4 reads from the bridge as the maintainer asked: `InlineForm::php_call` and `InlineForm::in_order`, the `PhpCall` and `PhpCallArgument` types, `InlineForms::iter`, `IncrementalAnalysisService::standard_library_forms` and `Server::standard_library_forms`. `compile` and `standard_library_forms` share one private `lower_library`, so the library is lowered by one path. They also share one selection of its files, `sharp_files`, the workspace's own PHP# files, and `errors`, which applies the `refusing` each is given, so no form comes from a library file `compile` refuses, or from one it doesn't lower.

## Found, not fixed

1. **A function the census finds neither among PHP's built-ins nor in Composer's `files` autoload:** 88 functions in 28 files. They are namespaced functions or functions loaded another way, and the converter itself measures them.

## Evidence

### The census

`census.php`, outside the repository, reads a Laravel codebase's `composer.json`, every file under its `autoload` PSR-4 folders with PHP's tokenizer, and Composer's `vendor/composer/autoload_files.php`, and changes nothing. A function is a built-in when PHP's reflection says it is internal. It has a form when it is a writable type test or one of the 42 built-ins whose standard library member the converter's `Library` keeps, as `mago convert` listed them on the fixture. A library root function has a folder namespace when a class of a namespace sits in its file's folder. It counts a class-like only outside every `{ }`, so a `.php` file `mago compile` writes counts as "no class-like", and a rerun on a copy with more converted files prints that many fewer convertible files. On the codebase's copy, with its 20 `.sharp` files, it printed:

```text
files under autoload psr-4: 1144
convertible by shape (one class-like named like the file, in its folder's namespace): 1058
  refused by shape, no class-like: 24
  refused by shape, class-like named unlike the file: 62
bare function calls: 523 convertible files call one, and 128 of them call only functions with a form
  a built-in with a form: 261 files call one, 38 distinct functions
  a built-in without one: 389 files call one, 198 distinct functions
  a library root function with a folder namespace: 350 files call one, 29 distinct functions
  a library root function without one: 0 files call one, 0 distinct functions
  no function this census finds: 28 files call one, 88 distinct functions
the 15 built-ins without a form called in the most convertible files:
    125  array_map
    119  in_array
    107  array_values
    106  array_filter
     94  trim
     93  is_array
     62  array_keys
     50  array_key_exists
     44  json_encode
     42  substr
     41  array_unique
     35  strlen
     34  strtolower
     29  explode
     29  array_merge
```

A built-in "with a form" is an upper bound for a call: its constants and receiver must still fit. The construct counts above are the same census.

### The spike

The spike is `spike/converter` at `ed784cfd2c801c1e70bba42c82f213b9c2428a98`. Its fixture is `sharp/mago/crates/converter/tests/project/`:

- `Spec`, a class with a promoted `readonly` property
- `Special`, a plain PHP subclass of `Spec`, which stays plain PHP
- `Box`, untyped, whose type parameter, property and return the refinement worker gives
- `Shelf`, typed only in PHPDoc, with `@template`, `list<T>`, `array<int, T>` and `count()`
- `Order`, typed natively, with an import, `===` on strings and on objects, and a library's root function
- `Note`, with an untyped parameter and `is_string`
- `Crate`, with two `new Box`, one into a declared property and one into a declared return
- `Tagged`, a subclass whose constructor starts with its parent's
- `Factory`, whose return the analysis takes from its body, which the converter must refuse
- `Counter`, with a by-reference parameter, which it must refuse
- `Pair`, with two classes, which it must refuse
- `packages/format`, a plain PHP library with `shout()` in PHP's root namespace beside `Acme\Format\Formatter`
- `run.php`, plain PHP in another namespace, which calls each class

`sharp/bin/build` built the engine, PHP 8.5.12 NTS DEBUG, and `sharp/bin/build-mago` built mago in the `test-run` profile. `sharp/mago/crates/converter/tests/spike.sh <empty folder>` copies the fixture, installs it with Composer, commits it to a new git repository, and runs every step below. Its output, in order:

```text
$ php -n run.php
spec alpha
special beta
alpha
special beta
2 2 7,9
spec alpha
special beta
R-1: spec alpha x5 R-1
for R-1 not of beta R-1!
spec gamma special crated
new spec delta new delta
text hi / other
spec made
left+right

$ mago analyze --reporting-format emacs
src/Factory.php:15:21:error - declaration-refinement-proof/unsupported-type: The type this method returns cannot be resolved from its body.
run.php:55:31:error - mixed-method-access: Attempting to access a method on a non-object type (`mixed`).
run.php:55:38:error - mixed-method-access: Attempting to access a method on a non-object type (`mixed`).
run.php:55:6:error - mixed-argument: The first value for `echo` is too general.

$ mago convert src/Spec.php src/Box.php src/Factory.php src/Shop
 INFO The extension hosts load src/Box.sharp, so the analysis starts again.
 INFO The extension hosts load src/Shop/Crate.sharp, so the analysis starts again.
 INFO The extension hosts load src/Shop/Note.sharp, so the analysis starts again.
 INFO The extension hosts load src/Shop/Order.sharp, so the analysis starts again.
 INFO The extension hosts load src/Shop/Shelf.sharp, so the analysis starts again.
 INFO The extension hosts load src/Shop/Tagged.sharp, so the analysis starts again.
 INFO The extension hosts load src/Spec.sharp, so the analysis starts again.
 WARN src/Factory.php stays plain PHP:
 WARN   src/Factory.php:15:21: `make`'s return is taken from its body, which the analysis infers, and the converter writes no inferred type
 WARN src/Shop/Counter.php stays plain PHP:
 WARN   src/Shop/Counter.php:9:26: a PHP# parameter is never taken by reference, so `$count` can't be: return the new value instead
 WARN src/Shop/Pair.php stays plain PHP:
 WARN   src/Shop/Pair.php: it declares 2 types, and a .sharp file declares one (spec section 27)
 INFO Expected after converting, decision 9: run.php:27: warning redundant-docblock-type: Redundant docblock type for variable `$box`.
 INFO Expected after converting, decision 9: src/Box.sharp:7: warning too-wide-member: `Box.item` is public, and nothing outside `Proof` uses it.
 INFO Converted 7 files to PHP#, and 3 files stay plain PHP.
 INFO PHPDoc types are now checked while the code runs, so run the project's tests on the PHP# engine and compare them test by test.

$ git diff --cached -M --stat
 src/{Box.php => Box.sharp}            | 0
 src/Shop/{Crate.php => Crate.sharp}   | 0
 src/Shop/{Note.php => Note.sharp}     | 0
 src/Shop/{Order.php => Order.sharp}   | 0
 src/Shop/{Shelf.php => Shelf.sharp}   | 0
 src/Shop/{Tagged.php => Tagged.sharp} | 0
 src/{Spec.php => Spec.sharp}          | 0
 7 files changed, 0 insertions(+), 0 deletions(-)

$ mago compile
 INFO Compiled 66 PHP# files into .sharp/.

$ git status --short --ignored src
RM for each of the 7 renames, and !! for each .php file mago compile wrote at an old path

$ git log --follow --name-status --format=%s -- src/Shop/Shelf.sharp
convert to PHP#
M	src/Shop/Shelf.sharp
rename to PHP#
R100	src/Shop/Shelf.php	src/Shop/Shelf.sharp
plain PHP
A	src/Shop/Shelf.php

$ mago analyze --reporting-format emacs
src/Factory.php:15:21:error - declaration-refinement-proof/unsupported-type: The type this method returns cannot be resolved from its body.
src/Box.sharp:7:25:warning - too-wide-member: `Box.item` is public, and nothing outside `Proof` uses it.
run.php:27:10:warning - redundant-docblock-type: Redundant docblock type for variable `$box`.
run.php:55:31:error - mixed-method-access: Attempting to access a method on a non-object type (`mixed`).
run.php:55:38:error - mixed-method-access: Attempting to access a method on a non-object type (`mixed`).
run.php:55:6:error - mixed-argument: The first value for `echo` is too general.

$ php -n run.php
(the same fourteen lines)

$ diff before after
(no difference, exit 0)
```

The four errors exist before and after: they are `Factory`'s, which stays plain PHP. The two warnings are decision 9's. The 66 compiled files are the seven converted ones and the standard library's.

### Converted files

`src/Shop/Order.php`, from the spike's `--dry-run`, shows `===` both ways and the library's root function:

```diff
-namespace Proof\Shop;
+namespace Proof.Shop;
 
-use Proof\Spec;
+import Proof.Spec;
+import Acme.Format;
⋯
-        return $this->reference === $reference;
+        return this.reference == reference;
⋯
-        return $this->spec === $spec;
+        return this.spec === spec;
⋯
-        return shout($this->reference);
+        return Format.shout(this.reference);
```

`src/Shop/Tagged.php` shows `: super(…)`:

```diff
-class Tagged extends Spec
+public class Tagged : Spec
 {
-    public function __construct(string $name, public string $tag)
+    public Tagged(string name, public string tag { get; set; }) : super(name)
     {
-        parent::__construct($name);
     }
 
-    public function label(): string
+    public override string label()
     {
-        return $this->tag . ' ' . parent::label();
+        return this.tag + ' ' + super.label();
     }
 }
```

`src/Shop/Shelf.php`, typed only in PHPDoc, became:

```csharp
namespace Proof.Shop;

import Proof.Spec;

/**
 * Every type is in PHPDoc.
 */
public class Shelf<T : Spec>
{
    private List<T> items = [];

    private Map<int, T> byNumber = [:];

    public virtual void add(T item, int number)
    {
        this.items.add(item);
        this.byNumber[number] = item;
    }

    public virtual List<T> all()
    {
        return this.items;
    }

    public virtual Map<int, T> numbered()
    {
        return this.byNumber;
    }

    public virtual int size()
    {
        return this.items.count();
    }
}
```

### Rename detection without `git mv`

An earlier spike run staged the deletion and the new file with `git add` instead. `git diff --cached -M --stat` found `src/{Box.php => Box.sharp}` alone, and `-M20%` added only `Note` and `Spec`. `Order` and `Shelf` stayed a deletion and an addition.

### The changed crates' tests

`cargo test -p mago-orchestrator --lib compile`: 41 passed. `cargo test -p mago-sharp-bridge`: 19, 512, 28, 1 and 1 passed, the doctests included.

# Slice: the rest of section 11

Dated design record of this slice. `docs/spec.md` holds the current rules.

Spec section 11 and 11.1, every rule line, with the generic statics that properties (#132) left refused. #102 built generics R1 to R5, and `11-generics.md` is its note. This note holds the design team-lead approved, each rule's state on master `55769621b5`, and what this Slice built for it.

## The answer first

Most of section 11 held on master `55769621b5`, in the checker, the bridge and the engine. Every probe below ran on it. What did not hold fell in five groups, and this Slice builds each:

- **The three listed examples failed for their setup, not for a rule.** `generic-method-inference` collided with the harness folder `app/Cache/`, `type-parameter-bounds` needed a generic `Query<T>` the harness lacked, and `raw-generic-objects` ran `count`'s elided body after the entry check accepted the page. Decisions 1 to 3 fix the setups, and all three pass.
- **Generic statics were refused in two forms.** A static with accessors and a static whose initial value runs as code, in a generic class, were "not supported yet". Both are built: "Generic statics" below.
- **A value of a type parameter whose bound has type arguments entered from plain PHP unchecked.** `boxedId<TBox : Loose<T>>` on a `Bounds<Order>` took a raw `Loose` that held `1`. It is now checked against its bound where it enters: "A type parameter's bound at entry" below.
- **A default body whose bound names its interface's type parameter was refused falsely.** `class OrderShelf : Shelved<Order>` got "`OrderShelf.kind<TBox>` must keep the bound `Loose<Order>` of `Shelved.kind<TBox>`". It now compiles, and the body reads the type argument the class gives: "A default body's bound" below.
- **The declared type did not reach a generic call through a `match` arm or a lambda's result.** It now does, and through an outer generic call's parameter (question 1).

Building the statics found one more gap of the same kind. A generic class's property initial value and accessor bodies could not name the class's type parameter in a type: `Holder<T>.total` in an accessor was "Cannot find type `T`." It is fixed: "Generic statics" below.

## The three questions, settled

team-lead settled each from its spec line, and each spec line now states the rule.

1. **Line 750, a generic call inside a generic call: it compiles.** `List<Order> f = this.keep(this.get("kk"));` fixes `keep`'s `TValue` from the declared type, and `get`'s result goes into that parameter, so its `T` is `List<Order>` too.
2. **Line 809, a bound that is a bare type parameter: allowed.** `public void add<TSub : T>(TSub item)` compiles. A type parameter is a bound alone, never joined with `&`, and a bound that leads back to its own type parameter is an error.
3. **Lines 749 and 751, a plain PHP `@template` class without type arguments: a compile error.** `Shelf shelf` is "`Shelf` needs its type argument.", with the help "Write a type for its type parameter: `Shelf<TItem>`." A type parameter with a default needs none. A type test reads no type arguments of a plain PHP class, so `value is Shelf` tests the class alone, and `Class<Shelf>` names the class itself.

## Decisions team-lead approved

1. **`generic-method-inference` declares `Cache` in a namespace of its own.** The example's `App.Cache` class met the harness folder `app/Cache/`, which section 32's `module-services` imports as `App.Cache.RedisStore`. The marker's hidden setup gains `namespace App.Inference;` and `import App.Order;`. No rendered line changes.
2. **The harness `Query` becomes `Query<T>`.** `type-parameter-bounds` writes `Query<TItem>`. Section 6.3's `property-references` creates one, so its hidden setup becomes `Query<Order> query = new Query<Order>();`.
3. **`raw-generic-objects`'s `accepted:` line passes on an `App\Elided` throw.** `sharp/bin/spec` runs a plain PHP line annotated `accepted:` or `compiles` inside a `try`, and an `App\Elided` it throws holds the claim. It landed first, in its own pull request, #140.
4. **Every generic static access calls `\Sharp\Internal\statics` directly.** See "Generic statics" below. It adds the hidden method `#init`, which `\Sharp\Internal\statics` runs when it adds an entry, and the third parameter `?string $field = null`, which `ext/sharp/sharp.stub.php` declares. This replaced the first approved shape, a hidden static method `#entry` that every access called, because the direct call costs 0.90 to 1.04 times the access of master before #142, and `#entry` cost 1.78 to 2.44 times it.
5. **The entry check reads a method's bounds for a value of its type parameter.** A plain PHP caller that passes a raw object into such a method throws `TypeError` where it passed before. That is line 766's rule.
6. **The names:** `#init` for the hidden method, and `$field` for the parameter.
7. **Order:** this PR lands after collections (#135), hosts (#136) and built-in types. It merged master once, after #135 and #140 landed.

## How the states were observed

`mago` was built in release from `55769621b5` with `CARGO_PROFILE_RELEASE_LTO=off` into `sharp/build/darwin-arm64/mago/release/mago`, and the engine with `sharp/bin/build`, a debug build, from the same commit.

```sh
TEST_MAGO_EXECUTABLE=sharp/build/darwin-arm64/mago/release/mago sharp/build/darwin-arm64/sapi/cli/php sharp/bin/spec
```

On master it printed "Checked 200 examples, ignored 1, and 32 fail", the three section 11 entries among them. On this branch, merged with master `24bd9909cf`, it prints "Checked 202 examples, ignored 1, and 22 fail", none of them in section 11, and each of the 22 has its entry in `sharp/baseline/spec/`.

Each probe is one file in a copy of the project `sharp/bin/spec` writes for `raw-generic-objects`, with its classes in `app/Probe/`. A plain PHP `entry.php` calls them on the engine. `illuminate/container` 12 was installed beside it with Composer for the container rows.

The states are **works**, **refused** (with the message), **wrong** (it compiles or runs differently from the spec), and **fails** for a listed example. Each row gives the state on master, and what this Slice built where it was not "works".

# Every rule of section 11, its state and its mechanism

Paths under `crates/` are in `sharp/mago/crates/`. "Semantics" is `crates/semantics/src/internal/checker/sharp.rs`. "The bridge" is `crates/sharp-bridge/src/lower.rs`.

## Reified generics

| Line | Rule | On master | Built |
|---|---|---|---|
| 724, 726 | `page is PaginatedList<Order>` is checked while the code runs | Works: a raw page gives `false` (`Run.isOrders`) | |
| 727 | A wrong value throws `TypeError` where it enters from plain PHP | Works: `Run.sum([1, 'two'])` throws "must be of type List<int>, array given: [1] expected int, got string 'two'", and `['a' => 1]` throws for `List<int>` | |
| 727 | An `int` where PHP# expects a `float` becomes a `float` | Works: `Run.half(3)` gives `1.5`. A string `'3'` gives `1.5` too, under the plain caller's weak mode, as line 823 checks every parameter under the caller's `strict_types` | |

## Each type argument's own statics

| Line | Rule | On master | Built |
|---|---|---|---|
| 729, 731 to 742 | `generic-statics`: `Counter<Order>.count` and `Counter<User>.count` are two values, and `List<T> seen` compiles | Works: the example passes | |
| 729 | A static may use `T`, with an initial value that runs as code | Refused: "A static member of a generic class with an initial value that runs as code is not supported yet in PHP#." | Each type argument runs it once, on its first use, in `#init`. A throw there leaves it unset, and a read, a compound assignment, `++` or `--` then throws PHP's "must not be accessed before initialization", as a class that isn't generic does, where it had read as `OutOfRangeException` and a compound assignment had warned and written. Engine: `type_arguments_call_statics.phpt`, `type_arguments_preload.phpt` |
| 729 | A static may use `T`, with accessors: a computed static, `get` and `set` bodies, observers, `static lazy` | Refused: "A static property with accessors in a generic class is not supported yet in PHP#." | `name#get` and `name#set` take the class's type arguments, and each type argument has its own storage and `static lazy` value. Engine: `type_arguments_call_statics.phpt` |
| 744 | A bare `Counter.count` is a compile error | Works: "`Tally` needs its type argument." Inside the class, `Inside<T>.count += 1` compiles | |

## Writing type arguments

| Line | Rule | On master | Built |
|---|---|---|---|
| 748 | `new` names them | Works: `new PaginatedList(rows)` is "`PaginatedList` needs its type argument.", also where a declared type could fix it | |
| 748 | `new (pages)()` takes a class value's | Works: section 25's examples pass | |
| 748 | `new Self(…)` names none | Works: `new Self<T>()` is "`Self` already carries its class's type parameters." | |
| 749 | A type names them, `Class<PaginatedList>` aside | Works for a PHP# class: `PaginatedList page` and `class Mine : PaginatedList` are errors, `Class<PaginatedList>` compiles | |
| 750 | A call's arguments fix them | Works: `inferred-type-arguments` passes | |
| 750 | The declared type fixes them: a typed local, a field write, `return`, an expression body, an argument to a typed parameter, `Any`, `List<Order>?`, a reassignment, `?:` and `??` | Works, and the engine carries the fixed type | |
| 750 | ... through a `match` arm: `List<Order> d = match (flag) { true => this.get("m"), default => [] };` | Wrong: "Nothing fixes the type argument `T` of the call to `InferMore.get`." | `takes_declared_type` takes a `match`, and `MatchAnalyzer` gives each arm the declared type, as `?:` gives each side |
| 750 | ... into a lambda's declared result: `Function<List<Order>()> c = () => this.get("l");` | Wrong: the same error, and "Invalid assignment to `c`" | An arrow function and a closure give the result type of the function type they go into to their body expression and to each `return` (`closure_result_type`) |
| 750 | ... through a generic call's parameter: `this.keep(this.get("kk"))` | Refused | Question 1: the outer call reads its declared type before its arguments, and gives each argument the parameter type that type fixed (`declared_type_arguments`) |
| 750 | Nothing fixes them: `const c = this.get("c");` | Works: an error, with the help "Write the type argument on the call, or give the result a declared type." | |
| 751 | An argument fixes a type PHP# writes: `Box<int> b = Factory.of(5);`, and `Collection.make([new Order()])` into `Collection<int, Order>` | Wrong: "`Box<int>` cannot be used as `Box<int>`.": the type argument is the literal `5`, or a list's `non-negative-int` key, which PHP# shows as `int` | Inference's lower bound in PHP# is `written_type_argument` of the value: each scalar general, each enum case its enum, each array its `List`, `Map` or `Set`. The engine's recorded type arguments take the same function |
| 751 | A `@template` class takes type arguments, and the checker checks them | Works: `Shelf<Order, int>` "Too many type arguments for `Shelf`: expected 1, but found 2.", `Shelf<string>` "Type argument `string` does not satisfy `Shelf`'s `TItem`." | |
| 751 | Its object carries none while the code runs | Works: `getTypeArguments()` of a PHP# `new Shelf<Order>()` is `[]` | |
| 751 | `x is Shelf<Order>` is a compile error that says why | Works: "`Shelf<Order>` can't be tested: `Shelf` is a plain PHP class, so its objects carry no type arguments while the code runs.", for `as` too | |
| 749, 751 | A bare `@template` class in a PHP# type, or after `new` | Compiles, and `new Shelf()` infers from the constructor's arguments | Question 3: "`Shelf` needs its type argument.", with the type parameters to write. `new` and a type call one check, `report_missing_type_arguments`, and only a type test (`HintPlace::TypeTest`) and a static member leave a plain PHP class alone. Swept: `Zend/tests/sharp/IndexRead.sharp` writes `SplFixedArray<int>` and `new SplFixedArray<int>(3)` |
| 753 to 764 | `generic-method-inference` | Fails for its setup | Decision 1. Passes, and its rows include `cache.keep(cache.get("orders"))` |

## Generic objects that plain PHP creates

| Line | Rule | On master | Built |
|---|---|---|---|
| 766 | A raw object has its bounds as its type arguments | Works: `new App\PaginatedList([])` reports `['App.DatabaseEntity']`, and an unbounded `new Loose(5)` reports `['Any?']` | |
| 766 | ... created by Laravel's container | Works: `Container::make(PaginatedList::class)` reports `['App.DatabaseEntity']`, and autowiring `Needs(PaginatedList<Order> page)` throws "App\Probe\Needs::__construct(): Argument #1 ($page) must be of type App.PaginatedList<App.Order>, App.PaginatedList<App.DatabaseEntity> given" | |
| 766 | A parameter that needs `PaginatedList<Order>` throws | Works: `Container::call([$report, 'show'])` throws | |
| 766 | A generic method takes any page, and its `TItem` is the bound | Works: `count` gives `App\DatabaseEntity` for a raw page | |
| 766 | Checked where it enters: a value of a type parameter whose bound has type arguments | Wrong: `boxedId<TBox : Loose<T>>` and `fixedId<TBox : Loose<Order>>` took a raw `Loose` holding `1` from plain PHP | A value whose type is a method's own type parameter is checked against its bound. Engine: `type_arguments_entry_unresolved.phpt` |
| 766 | PHP# never creates a raw object | Works: the `new` rows above | |
| 768 to 786 | `raw-generic-objects` | Fails for its setup | Decision 3. Passes |

## Inferred type arguments at runtime

| Line | Rule | On master | Built |
|---|---|---|---|
| 788 to 802 | `inferred-type-arguments` | Works: the example passes | |
| 804 | A collection's elements are checked where it enters | Works: the 727 rows | |

## Declaring type parameters

| Line | Rule | On master | Built |
|---|---|---|---|
| 808 | Names start with `T` | Works: `<Item>` is "A type parameter's name is `T`, or `T` and a capital letter, as in `TItem`." | |
| 809 | The bound is written inline | Works | |
| 809 | A bound that names the class's type parameter inside a type, `<TBox : Loose<T>>` | Works in a class, and in a class's own implementation of an interface method. Wrong for a body the class takes from an interface default body: `OrderShelf : Shelved<Order>` got "`OrderShelf.kind<TBox>` must keep the bound `Loose<Order>` of `Shelved.kind<TBox>`." | "A default body's bound" below. Engine: `inheritance_defaults.phpt` |
| 809 | A bare type parameter as a bound, `<TSub : T>` | Refused | Question 2: allowed alone (`is_type_parameter_bound`), refused beside `&`, and refused where it leads back to itself (`bounds_itself`). A value of `TSub` goes where a `T` goes. Engine: `type_arguments_entry_unresolved.phpt` (`Rack.add<TSub : TItem>`) |
| 810 | Several bounds use `&` | Works: `Both<TItem : DatabaseEntity & Shareable>` | |
| 811 | `Object` bounds a type parameter to any object | Works: `keep(5)` is "`5` does not satisfy the bound `Object` of type parameter `TValue`." | |
| 811 | "It is a bound alone" | Works, read as: `Object` joins no other bound. `<TValue : Object & Shareable>` is "Type `Object` cannot be part of an intersection." | |
| 812 | A type parameter with no bound may hold `null` | Works: `Holder<Order?>` and `Holder<int?>` compile, and a raw `Loose` has `Any?` | |
| 813 | A generic class can't implement `Serializable`, and the error points to `__serialize` and `__unserialize` | Works | |
| 814 | A class value with type arguments keys no `Map` | Works | |
| 816 to 821 | `type-parameter-bounds` | Fails for its setup | Decision 2. Passes |

## Implementing a generic type, and `Self`

| Line | Rule | On master | Built |
|---|---|---|---|
| 823 to 847 | `generic-implementation` | Works: the example passes | |
| 849 to 860 | `self-on-type-parameters` | Works: the example passes | |

## Section 11.1: variance

| Line | Rule | On master | Built |
|---|---|---|---|
| 864 | Classes and interfaces declare `out` and `in` | Works | |
| 866 | `out`: `Feed<Order>` is a `Feed<DatabaseEntity>` | Works in the checker, and at the engine's entry | |
| 867 | `in`: `Validator<DatabaseEntity>` is a `Validator<Order>` | Works in the checker and at entry | |
| 868 | No marker is invariant | Works: the checker refuses, and the engine throws "must be of type App.Probe.Same<App.DatabaseEntity>, App.Probe.Same<App.Order> given" | |
| 870 | The checker enforces the marker on every member, on that member's line | Works | |
| 871 | A private member may break it, and is reachable only through `this` | Works | |
| 873 to 878 | The error names the marker to add | Works | |
| 880 | No variance at the point of use | Works: `Members<out Order>` is a parse error | |

## A generic struct, from section 10

Section 10's line 640 makes a struct generic with this section's type parameters, and the structs Slice refused it whole until generics landed (`10-structs.md`, question 4).

| Line | Rule | On master | Built |
|---|---|---|---|
| 640 | `struct Pair<TFirst, TSecond>` declares type parameters, with bounds and markers, under section 11's naming rule | Refused: "A generic struct is not supported yet in PHP#." | The parser keeps the list, and the names walker and the checker take it as a class's |
| 640 | `==` compares a property of a type parameter as its type argument does | Refused with the struct | `struct_property_refusal` reads each property with the operand's type arguments: `Pair<int, string>` compares, and `Pair<Plan, int>` is "`first` is a `Plan`, which declares no `operator ==`." |
| 640 | `Map<Pair<int, string>, int>` keys by value | Refused with the struct | The key check takes a generic struct's name, and the engine's struct hash skips the hidden slot of its type arguments |
| 640 | `Pair<int, string>.parse` and `tryParse` give `Pair<int, string>` and check each field against its type argument, also for a field of a generic struct | Refused with the struct | `parse` takes the type's type arguments as a static method does and gives them to its `new`. A field of `Pair<int, string>` passes them to the inner `parse` |
| 640 | Each type argument has its own statics | Refused with the struct | A struct's statics are reached through `\Sharp\Internal\statics`, as a generic class's are |
| 640 | `parse` reads a field of a type parameter as its type argument | | Decision of this Slice: a type argument that `parse` builds, a struct, a class, a tagged family, a `Map`, a `Set` or an enum case, also inside a `List`, reads as itself. `sharp_read_struct` reads each field with `sharp_struct_field_types(table, ce, arguments)`, which resolves `List<$0>` to `List<Repro.Node>`, and a class's own `parse` runs with the type arguments of the type read. A type argument `parse` can't read at all, as a function, is refused as a field of that type is |

# Mechanisms

## Generic statics

#102 keeps each type argument's statics in one hidden static of the class, `"\0<sharp>\0statics"`, an array keyed by the type argument text. Its `""` entry holds the constant initial values, which `\Sharp\Internal\statics` copies when a key is new.

A static lives as long as the app, and its initial value runs once, when the app first uses `Counter<Order>`'s statics. The store is a PHP static, so it already lives as long as the app does: one request under php-fpm, the worker under a long-running host, and every request again for a preloaded class.

**Every access calls `\Sharp\Internal\statics` with the class and the text of its type arguments,** which returns their entry by reference, so every write is PHP's own array write:

```php
\Sharp\Internal\statics(\App\Counter::class, /* the text of App.Order */)['count'] += 1;
```

- **The text is the engine's own spelling,** `ZEND_SHARP_TYPE_OF` with `ZEND_SHARP_TYPE_OF_LIST` over the access's type arguments, so a key spelled from `#0` inside the class and one spelled from `App.Order` outside it are the same key. `Lowering::static_property` keeps one path. A write through a class value and a subclass's header reach it the same way, since they already give the access its type arguments.
- **The call that adds an entry runs the class's hidden `#init`,** which a class with an initial value that runs as code declares. `\Sharp\Internal\statics` copies the defaults under `""`, then calls `#init` with the type arguments the key spells, from `sharp_type_list`, in the hidden local a method keeps its own in. `#init` sets each initial value that runs as code, with `T` known:

  ```php
  private static function '#init'($"\0<sharp>\0types")
  {
      \Sharp\Internal\statics(\App\Counter::class, /* the text of #0 */)['made'] = \App\Counter::fresh(/* type args #0 */);
  }
  ```

- **A throw in an initial value leaves the entry's other fields as they are** and runs nothing again, as a class's `#statics` does after `zend_class_init_sharp_statics` returns `FAILURE`. The throw reaches the code that first used the statics. The static it left unset, and each after it whose initial value runs as code, throws PHP's own error on a later read, compound assignment, `++` or `--`, "Typed static property App\Counter::$made must not be accessed before initialization", as in a class that isn't generic, and a write sets it. Such a use names the static, `\Sharp\Internal\statics(\App\Counter::class, /* … */, 'made')['made']`, and the engine throws when the entry does not hold it. The codex marks such a static with `MetadataFlags::RUNTIME_INITIAL_VALUE`, so an access in any file knows it.
- **A static with accessors** keeps decision 3's hidden `name#get` and `name#set`. In a generic class they take the class's type arguments as their own, the access passes them, and `field` is `\Sharp\Internal\statics(\App\Counter::class, /* the text of #0 */)['name']`.
- **`static lazy`** keeps its value with `\Sharp\Internal\keep`, under a key that adds the type arguments: `'App\Counter<' . /* the text of #0 */ . '>::once'`. A body that reads `T` is a closure that captures the type arguments.
- **`zend_compile_params` emits `ZEND_SHARP_RECV_TYPE_ARGS` for a function with neither parameters nor a return type.** It returned early on that path, before it emitted the receive, so such a function read type arguments its frame never got.
- **A property's initial value and accessor bodies name the class's type parameters,** as a method's body does. The analyzer analyzes a PHP# class's properties with the class's type parameters in scope (`analyze_class_like`), where it had none.
- **Plain PHP** reaches the store only through `\Sharp\Internal\statics`.

### Cost of an access

Instructions retired per access, from `/usr/bin/time -l`, release builds of each head configured `--disable-all --disable-cgi --disable-phpdbg --without-pear`, the interpreter, 10,000,000 passes, median of 3 runs, every head measured the same hour. Per access is the loop's instructions less the same loop without the static, divided by the passes. Before #142 is `24bd9909cf`, which refused a static whose initial value runs as code, so `made` is compared with its `count`. `#entry` is master `830d4aac13` with #142. Each head runs with its own `mago`.

```text
                                       before #142    #entry   this shape   ratio to before #142
count, every initial value constant
  read                                       462.2     867.6        455.3   0.99
  =                                          460.2     865.5        453.3   0.99
  +=                                         519.3     923.0        512.5   0.99
count, beside a code initial value
  read                                       462.2    1076.0        455.4   0.99
  =                                          460.2    1074.1        454.5   0.99
  +=                                         519.3    1134.2        514.3   0.99
made, whose initial value runs as code
  read                                       462.2    1083.3        478.5   1.04
  =                                          460.2    1036.1        415.7   0.90
  +=                                         519.3    1268.1        536.0   1.03
```

Naming `made` costs 23 instructions a read and 22 a compound assignment.

## A type parameter's bound at entry

A call from plain PHP gives a method's own type parameters no type arguments, so `#0` matched any value, and the PHP type of `TBox box` is the bound's class, `Loose`, which takes any `Loose`.

**A parameter whose type is a method's own type parameter is checked against its bound.** The bridge writes the check text of such a parameter as its bound, in `Types::checked_text`, which already did so for a bound that names a trait. `TBox box` then refuses a raw `Loose<Any?>` where the bound is `Loose<Order>`. A type parameter nested in a type still matches any type argument, so `PaginatedList<TItem>` takes a `PaginatedList<Order>` from plain PHP and line 776 holds. The approved design put this in the engine's unresolved `#i`. The bridge's check text reaches the same values with the precedent the trait bound set, and leaves the engine unchanged.

## A default body's bound

A method a class takes from an interface's `Defaults` trait was compared with the interface's own, unsubstituted bound, `Query<T>`, so it could never match. The codex's `reparent_types` already gives a default body's parameters the header's type arguments. It now gives its own type parameters' bounds them too, and `inferred_type_replacer` replaces inside a reference the populator has not yet resolved, as `Query<T>` is while a file is scanned. The approved design put this in `report_signature_compatibility_issue`. The codex fix gives the method the right bound once, for every reader.

The engine then runs that body. `ZEND_SHARP_RECV_TYPE_ARGS` spelled the bounds in `EX(func)->common.scope`, which for a method a class took from a trait is the class, so `$0` read the class's first type parameter. It now spells them in `sharp_type_scope(scope, func)`, inheritance decision 8's map from a trait's code to the interface its header names. `Ranked<TRank, TName>` is the row that tells the two apart.

# Existing work, and what the Slice takes from it

- **#102, `feat/slice-generics` (merged), with `11-generics.md`.** R1 to R5. Every "works" row above is its work. The Slice reuses the store, part 1, the entry check and `type_arguments_call_statics.phpt`.
- **#132, properties (merged), with `06-properties.md`.** Rows 127, 137 and 138 built static code initial values, static accessors and `static lazy` for a class that is not generic. The Slice builds on `Lowering::static_accessors`, `static_lazy_value` and the `keep` store, and updates those rows.
- **#133, inheritance (merged), with `22-inheritance.md`.** Decision 8 maps a trait's code to its interface. The Slice extends it to a default body's own type parameters.
- **#138 and #140.** #138 makes a body that ends in `…` throw `Elided`. #140 makes an `accepted:` line hold on that throw, decision 3.
- **#135 collections (merged).** Merged into this branch once, with no conflict but the generated `sharp_arginfo.h`.

# Files

```text
docs/
├── architecture/slices/
│   ├── 11-generics-rest.md          <- this note
│   ├── 11-generics.md               <- "Left as they are": a static's code initial value is built
│   └── 06-properties.md             <- rows 127, 137, 138: a generic class's statics are built
└── spec.md                          <- lines 749, 750, 751 and 809 state questions 1 to 3; the hidden
                                        setups of decisions 1 and 2; plain-php-generic-types
sharp/
├── baseline/spec/§11/               <- the three entries go
├── harness/app/Query.sharp          <- Query<T>
└── mago/crates/
    ├── syntax/src/                  <- a struct keeps its type parameter list
    ├── names/src/                   <- a struct's type parameters are in scope in its body
    ├── semantics/src/internal/checker/sharp.rs
    │                                <- report_generic_static goes; a bound may be a type parameter,
    │                                   alone, and never leads back to itself; a struct's type
    │                                   parameters and a generic struct key
    ├── codex/src/
    │   ├── metadata/flags.rs        <- RUNTIME_INITIAL_VALUE
    │   ├── scanner/property.rs      <- a static whose initial value runs as code gets it
    │   ├── scanner/class_like.rs    <- a struct registers its type parameters; parse returns them
    │   ├── scanner/mod.rs           <- reparent_types gives a default body's bounds the header's types
    │   ├── ttype/template/inferred_type_replacer.rs
    │   │                            <- replaces inside an unresolved reference
    │   └── ttype/comparator/atomic_comparator.rs
    │                                <- a type parameter holds one whose bound names it
    ├── analyzer/src/
    │   ├── statement/function_like/mod.rs   <- takes_declared_type takes a match; a lambda's result
    │   ├── expression/match.rs, mod.rs      <- each arm gets the declared type
    │   ├── statement/return.rs              <- a lambda's return gets its result type
    │   ├── invocation/analyzer.rs           <- an outer call's declared type reaches its arguments
    │   ├── artifacts.rs                     <- the result type a lambda's function type gives it
    │   ├── expression/instantiation.rs      <- question 3's error and help
    │   ├── statement/mod.rs, try.rs, invocation/template_result.rs
    │   │                                    <- a type test or catch names a plain PHP class alone
    │   ├── statement/class_like/mod.rs      <- a property names its class's type parameters
    │   ├── statement/class_like/struct.rs   <- parse reads fields with the call's type arguments
    │   ├── expression/binary/comparison.rs  <- == reads properties with the operand's
    │   └── utils/template.rs                <- class_type_arguments
    └── sharp-bridge/src/
        ├── lower.rs                 <- #init; statics_field calls \Sharp\Internal\statics and
        │                               names a static a throw can leave unset; static_accessors and
        │                               static_lazy_value of a generic class; statics_store keeps
        │                               constant defaults only; a generic struct's statics and parse
        └── lower/types.rs           <- a method type parameter's bound at entry
ext/sharp/
├── sharp_table.c                    <- a struct's hash skips its hidden type arguments slot
├── sharp.c                          <- statics runs #init and checks $field; sharp_type_scope is shared
├── php_sharp.h                      <- declares sharp_type_scope
├── sharp.stub.php                   <- statics(string $class, string $key, ?string $field = null)
└── sharp_arginfo.h                  <- regenerated from the stub
Zend/
├── zend_compile.c                   <- a function without parameters or a return type gets its receive
├── zend_vm_def.h                    <- ZEND_SHARP_RECV_TYPE_ARGS spells bounds in its function's scope
└── zend_vm_execute.h                <- regenerated
```

# The tests

One test per rule, forms as rows, each seen failing before its code:

- **`crates/semantics/tests/sharp.rs`:** `a_static_member_takes_any_initial_value_and_is_get_only_or_settable` and `a_static_property_takes_accessors` lose their generic refusals. `a_bound_that_is_not_object_a_class_an_interface_a_generic_class_type_or_a_type_parameter_is_an_error` and `a_type_parameter_whose_bound_leads_back_to_it_is_an_error` hold question 2's forms.
- **`crates/analyzer/tests/sharp.rs`:** `the_declared_type_a_call_goes_into_fixes_its_type_arguments`, with rows for `match`, a lambda's expression body, a closure's `return` and question 1's nested call. `a_type_names_the_type_arguments_of_a_plain_php_generic_class` with its PHP twin, `a_bound_that_names_another_type_parameter_holds_values_of_that_type_parameter`, `a_default_body_keeps_a_bound_that_names_the_interfaces_type_parameter`, and `a_property_names_its_class_type_parameters_in_its_initial_value_and_accessors`.
- **`crates/sharp-bridge/tests/lower.rs`:** `a_generic_class_runs_its_statics_initial_values_and_accessors_with_its_type_arguments` (`#init`, and none for a class whose initial values are all constant, `name#get`, `static lazy`, the access), `a_generic_class_keeps_the_initial_values_of_its_static_fields_in_one_hidden_static`, and `a_parameter_of_a_methods_own_type_parameter_checks_its_bound_from_plain_php`.
- **`Zend/tests/sharp/type_arguments_call_statics.phpt`,** each row twice for the tracing JIT: an initial value that runs as code runs once per type argument, at its first use, as the log shows; through a class value and a subclass's header; a plain PHP `Tally::bump()` runs the bounds' entry; a throw runs nothing again, and the statics it left unset throw PHP's error on a read, `+=` and `++`, of a field and through accessors, until a write sets them; accessors, observers, a get-only static and `static lazy` keep one value per type argument.
- **`crates/sharp-bridge/tests/lower.rs` `a_read_of_a_generic_static_whose_initial_value_runs_as_code_names_it_for_the_engine_to_check`:** a write, an update and a read of such a static, and a read of a constant one.
- **`Zend/tests/sharp/type_arguments_preload.phpt`:** a preloaded generic class's initial value runs once per type argument, and a preloaded generic struct keeps its type arguments, statics, `==`, `Map` key and `parse`.
- **A generic struct:** `crates/syntax/tests/sharp.rs` `a_generic_struct_takes_type_parameters`, `crates/semantics/tests/sharp.rs` `a_map_key_is_refused_once` and the naming rule's struct row, `crates/analyzer/tests/sharp.rs` `a_generic_struct_takes_its_type_arguments_for_equality_keys_and_parse`, and `Zend/tests/sharp/structs.phpt`: a swap, `with`, `==`, `is`, `parse` and `tryParse`, a nested generic field, a `Map` key and each type argument's statics.
- **`Zend/tests/sharp/type_arguments_entry_unresolved.phpt`:** `Pages.boxed<TBox : Box<T>>` takes a `Box<Order>` and throws for a raw `Box` and a `Box<Customer>`, nullable too, and `Rack<Order>.add<TSub : TItem>` throws for a `Customer`.
- **`Zend/tests/sharp/inheritance_defaults.phpt`:** a default body's bound reads the type argument the class gives.
- **The spec run:** the three examples pass, and `sharp/bin/spec --completes` passes on `Completes: §11`.

Every engine test runs without opcache, with the file cache primed and used, twice per process with shared memory, with each of the 16 optimizer passes alone, and under the tracing and function JITs. The statics, preload, entry, defaults and class value tests run 50 times each with `USE_ZEND_ALLOC=0 MallocScribble=1`, without opcache and with it. A plain PHP project's analysis is unchanged: master's `mago` and this branch's report the same 1,417 issues over `illuminate/container` and its dependencies.

# What fuzzing the checker found

Fuzzers built and ran random PHP# programs against the checker at commit `ad8b1e39471`. This page lists each bug they found, by kind, with the worst kind first. Nothing here is fixed.

Each test named below is in `sharp/mago/tests/checker_fuzz.rs`. It holds the smallest program that shows the bug, and it fails until the checker does what the spec asks. Run one test, or all of them in about ten seconds:

```sh
sharp/bin/build-mago --test mago
cd sharp/mago && ../build/<platform>/mago/debug/deps/mago-<hash> checker_fuzz --test-threads 4
```

For each program under "Wrong types accepted", the checker accepted the program, and the engine then ran it and threw or held a value of the wrong type.

## Wrong types accepted

### Null and narrowing

**An `if` with `||` and an assigning `else` hides null.** This is the bug most likely to sit in real code.

```csharp
let name = given;                     // string?
if (name != null || anonymous) { } else { name = "guest"; }
return name;                          // accepted as string, and null when anonymous is true
```

The same happens when the `else` leaves, with `!(… && …)`, with an `else if`, and for any union.

- `a_value_may_still_be_null_after_an_if_whose_or_condition_held_without_it`
- `a_value_may_still_be_null_after_an_or_condition_whose_else_returns`

**An assignment inside a loop or a `try` in `finally` is lost after it.** `analyzer/src/statement/try.rs` copies only `assigned_variable_ids` out of the `finally` block, and an assignment in a nested block isn't among them.

- `an_assignment_in_a_loop_of_a_finally_block_holds_after_the_try`
- `an_assignment_in_a_try_of_a_finally_block_holds_after_the_outer_try`

**`catch` and `finally` miss what the `try` assigned, after an early exit narrowed the local.**

- `a_catch_block_sees_what_the_try_assigned_before_it_threw`
- `a_finally_block_sees_what_the_try_assigned_before_it_returned`

**What an early exit proved about two locals outlives an assignment in a loop.** After `if (id != null && name == null) { return; }`, a loop that sets `name = null` still reads `name` as `string` under `id != null`.

- `an_assignment_in_a_loop_ends_what_an_early_exit_proved_of_two_values`

**A lambda with a block body may reach its end without a result.** Given to `map`, it puts null into a `List<int>`, and nothing throws.

- `a_lambda_of_a_function_type_with_a_result_returns_on_every_path`
- `a_lambda_given_to_map_returns_on_every_path`

### Generics

**An `in` type argument widens.** `Speaker<string>` passes as `Speaker<string|int>` and as `Speaker<string?>`. In `codex/src/ttype/comparator/generic_comparator.rs`, a contravariant argument is compared in the covariant direction first, and the right direction runs only when that fails.

- `an_in_type_argument_does_not_widen_to_a_union`
- `an_in_type_argument_does_not_widen_to_a_nullable_type`

**A generic parent's type argument loses its `?` or its other union types.** With `class Maybe<TValue> : Holder<TValue?>`, a member inherited by `Maybe<int>` reads as `int`, and gives null.

- `a_member_of_a_generic_parent_keeps_the_question_mark_of_its_type_argument`
- `a_member_of_a_generic_parent_keeps_each_type_of_its_union_type_argument`

**A bound that names its own parameter isn't checked against the type argument.** `order<T : Ranked<T>>` takes a `Pear : Ranked<Apple>`.

- `a_bound_that_names_its_own_type_parameter_holds_for_the_type_argument`

**An intersection accepts a class when only a subclass has the other interface.** It depends on the order: `Labelled & Sized` accepts what `Sized & Labelled` refuses.

- `a_value_goes_to_an_intersection_only_when_it_is_of_each_type`

**`Self` accepts an object of the declaring class.** `public Self self() => new Base();` throws on a subclass. The same body in a `virtual` method is refused.

- `a_method_that_returns_self_returns_no_plain_object_of_its_class`
- `a_static_method_that_returns_self_returns_no_plain_object_of_its_class`

### Tuples

**A tuple keeps its type while its elements change.** After an index write, or `add`, `insert`, `set`, `removeAt`, `removeFirst` or `clear`, an `[int, string]` still passes as one.

- `an_index_write_to_a_tuple_keeps_the_element_s_type`
- `a_method_that_moves_a_tuple_s_elements_is_refused`
- `a_method_that_replaces_a_tuple_s_element_is_refused`

### `readonly`

**A value built around a `readonly` one is writable.** `List<Order> wrap(readonly Order order) => [order]` hands out the order for writing. So do a tuple, a `Map`, `Result.Ok`, a list's `map` and `yield`. `List.add`, `filter`, and an argument of a constructor or an enum case are refused.

- `a_readonly_value_in_a_returned_list_stays_readonly`
- `a_readonly_value_in_any_value_built_around_it_stays_readonly`
- `a_readonly_value_a_generator_yields_stays_readonly`

### Machines

**A move runs twice from one binding, even out of a `final` case.** After `this.status = draft.cancel()`, the checker accepts `this.status = draft.ship()`. The second move may also stand in another method the first one calls.

- `a_move_of_a_case_the_property_no_longer_holds_is_refused`

### Constructors

**A constructor may read a member it hasn't set yet,** through its own method, through a function it hands `this` to, or through a `virtual` method the parent's constructor calls. It throws at run time, and holds no wrong value. The `virtual` case throws the engine's own "Cannot access uninitialized non-nullable property".

The spec gives this error to `late` members alone, and doesn't say that the checker refuses it here. The test assumes that it does, so this one needs a decision first.

- `a_constructor_reads_no_member_it_has_not_set_through_its_own_method`

## Laws proven that are false

**An enum proves none of the laws of the interface it implements.** A class, a struct and a machine do.

- `an_enum_proves_the_laws_of_the_interface_it_implements`

**An interface's law over two values is proven false.** Each class proves `agree(Step a, Step b, int n)` with both values its own, so the law holds for no mix of two classes. Other laws then build on it: the checker proves that a method gives 0, and it gives -1.

- `an_interface_s_law_over_two_values_holds_across_its_classes`

## Errors a build after an edit misses

After each of these edits, `sharp build` gives another result than a first build of the same files.

**The build passes, and a first build refuses the program:**

- A sealed interface gains an implementer, and a `match` in another file misses it: `a_new_implementer_of_a_sealed_interface_reaches_each_match_of_it`. Its list patterns and `is` tests go stale too.
- An event is removed or moves to another namespace, and a method still emits it: `an_event_that_is_gone_reaches_the_methods_that_emit_it`
- A struct's backing type changes: `a_struct_s_new_backing_type_reaches_the_files_that_read_it`
- A struct's field stops being comparable: `a_struct_that_loses_its_equality_reaches_the_files_that_compare_it`

**The build repeats an error that is gone, until somebody edits the file that holds it:**

- An interface's method gains a default body: `a_new_default_body_reaches_the_classes_that_lack_the_method`
- An event is declared after its listener: `an_event_declared_after_its_listener_reaches_it`
- A class is declared after its module binding: `a_class_declared_after_its_module_binding_reaches_it`

## Crashes

**On a correct program:**

- `do { … } while (found is int|string);` panics at `names/src/lib.rs:436`: `a_do_while_condition_tests_a_type`

**On a program with an error,** which an editor builds while a person types:

- `string name = new;` as a member, at `names/src/lib.rs:436`: `a_member_whose_initial_value_stops_at_new_is_reported`
- A property declared in the constructor and the body, at `sharp-bridge/src/lower/types.rs:939`: `a_property_declared_in_the_constructor_and_the_body_is_reported`
- Accessors on a parameter of an ordinary method, which reach the engine's compile: `accessors_on_a_method_s_parameter_are_reported`
- `{ get; override set; }` on an `internal` constructor parameter, at `sharp-bridge/src/lower.rs:11815`: `a_wrong_modifier_on_an_internal_parameter_s_accessor_is_reported`
- `toString(;`, at `analyzer/src/statement/class_like/method.rs:119`: `a_member_with_an_unclosed_parameter_list_is_reported`
- `const;=`, at `syntax/src/cst/cst/class_like/constant.rs:45`: `a_constant_with_no_name_is_reported`
- An unclosed type argument in a type test, at `codex/src/condition.rs:295`: `a_type_test_with_an_unclosed_type_argument_is_reported`
- An unclosed type argument in a call, at `analyzer/src/utils/mod.rs:490`: `a_call_with_an_unclosed_type_argument_is_reported`

## Wrong syntax accepted

- `List<int>> counts = [1];` builds, because the parser takes `>>` as one closing bracket: `a_type_with_one_closing_bracket_too_many_is_refused`. The programs of the last two crashes hold such a `>>` too.

## Correct programs refused

- A generic parent's type argument inside another, as in `Crate<TThing> : Shelf<List<TThing>>`. `resolve_template_parameter` in `analyzer/src/resolver/class_template_type_collector.rs` replaces only a type argument that is the parameter itself: `a_member_of_a_generic_parent_takes_the_type_argument_inside_another`
- The last case of a plain enum or a sealed interface in two arms, the first with `when`: `a_match_s_last_case_has_an_arm_with_when`
- A `match` on a local that a loop assigned: `a_match_reads_a_local_a_loop_assigned_by_its_declared_type`
- A method that returns its argument, given a literal: `a_method_that_returns_its_argument_gives_no_literal`
- A case of an enum with no data, as a type: `a_case_of_an_enum_with_no_data_is_a_type`
- A case as the type argument of a call, and as the result in a `Function<…>`: `a_case_is_a_type_argument_of_a_call_and_the_result_of_a_function_type`
- A lambda returned as `Function<List<T>(T)>` from a generic method: `a_lambda_s_parameter_takes_the_type_parameter_of_its_method`
- `names.isEmpty()` in a lambda inside `if (names.isEmpty())`: `a_lambda_reads_a_list_that_is_tested_empty_around_it`

**Laws refused with "This is a bug in the PHP# checker":**

- A method named `mk`, `ofNat` or `ctorIdx`, which Lean names itself: `a_law_reaches_a_method_named_as_lean_names_its_own`
- A pattern that names its value `some` or `none`: `a_law_reaches_a_pattern_that_names_its_value_some`
- A law that calls an interface's law on a class that implements it: `a_law_calls_an_interface_s_law_on_a_class_that_implements_it`
- An event that implements an interface with laws: `an_event_proves_the_laws_of_the_interface_it_implements`

## Behavior the spec doesn't settle

These have no test.

- `() => [1.5]` passes as a `Function<List<float>()>`, and `is Function<List<float>()>` says that it isn't one. `Cov<[int, string]>` passes as `Cov<List<int|string>>`, and fails its `is` test the same way. At run time, a tuple doesn't count as a `List`.
- A `Function<int()>` value passes as `Function<void()>`, and a lambda that gives a value is refused there.
- `[int b, int a] q = p` swaps the names of an `[int a, int b]`, so `q.a` reads what `p.b` held.
- Two statics whose initial values read each other throw the engine's own "must not be accessed before initialization".
- A `final class` tested with `is` for an interface it doesn't implement is never true, and the checker says nothing.

## What was fuzzed

- **Narrowing:** about 5,700 random methods with branches, loops, `try` and patterns. Each local's type was compared with its value while the program ran.
- **Subtyping:** about 14,400 random pairs of types, compared with a second implementation of the spec's rules and with `is` at run time.
- **Inherited members:** about 1,750 random families of generic classes.
- **Laws:** about 1,500 random laws. The proven ones ran on 30 samples each, and none of them was false. The two false laws above came from programs written by hand.
- **Edits:** about 650 random edits and 130 chosen ones, each compared with a first build.
- **Crashes:** about 115,000 programs, made by changing tokens in the spec's examples and the `.phpt` tests.

Overrides, variance in declarations, definite assignment and the scope of pattern variables gave no bug.

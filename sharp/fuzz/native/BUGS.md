# Bugs the native fuzzer found

`sharp/bin/fuzz-native` compares native programs with PHP and with PHP#'s engine. Each bug below has a minimal program in `repros/<category>/`, with the right output in the `.out` file beside it. All 50 were open at ad8b1e39471.

Run them all, or one:

```
sharp/bin/fuzz-native --work <folder> --repros
sharp/bin/fuzz-native --work <folder> '--repros=crash/map*'
```

A `.sharp` repro is a PHP# program. A `.php` repro is a class of a package, compiled ahead of time. A `.text.php` repro is a file that a native program runs as text.

## Fix first

1. `miscompilation/closure-of-a-method-called-later.php`: a closure runs the code of another method's closure, and nothing says so.
2. `miscompilation/spread-append-keeps-*.sharp`, `inlined-text-choice-*`, `substring-comparison-*`, `range-of-an-operand-*` and `character-list-read-*`: plain PHP# code gives a wrong value.
3. `crash/*-chosen-by-a-condition.sharp`: a `?:` between two literals ends the program.
4. macOS: no native program starts, as the last section says.

## Crashes

- `map-chosen-by-a-condition.sharp`, `set-chosen-by-a-condition.sharp`, `list-of-cases-chosen-by-a-condition.sharp`
  - `many ? [10: 2] : [11: 7, 8: 9]` ends the program with a trap, for maps of the same size too. A literal beside a variable, `many ? [...] : held`, does the same. One pair of maps with one entry each was right. The list needs enum cases. Lists of `int`, `float`, `bool` and lists are right.
- `library-function-that-throws-a-value-error.php`
  - `array_combine`, `array_fill`, `str_repeat`, `explode`, `max`, `sprintf` and `strpos` abort on an argument that PHP answers with a `ValueError` or an `ArgumentCountError`. `runtime/src/functions.rs` panics there, inside a `try` too.
- `sprintf-of-an-array.php`
  - `sprintf('%s', [1])` panics in `sharp_sprintf`. PHP writes `Array`.
- `isset-of-an-array-offset-in-an-array.php`
  - `isset($list[[1]])` panics in `runtime/src/compiled.rs:42`. PHP throws a `TypeError`.
- `type-error-in-a-program-that-names-none.php`, `text-error-in-a-program-whose-code-runs-no-text.text.php`
  - A runtime error inside `try { } catch (\Throwable)` aborts when the program's own code names no error class, because the program holds no class to throw.
- `text-unset-of-an-offset-of-a-number.text.php`
  - `unset($value[1])` on an int ends the run text, and no `catch` takes the error.

## Wrong results

### PHP#

- `spread-append-keeps-inner-change.sharp`, `spread-append-keeps-captured-change.sharp`
  - `items = [...items, change()]` keeps what `change` adds to the old list: `1 99 5`, not `1 5`. Cause: `extend.rs` appends in place.
- `inlined-text-choice-reads-argument-late.sharp`
  - `pick(i, i++)` passes the changed `i` as the first argument. Cause: `chosen.rs`.
- `substring-comparison-reads-field-late.sharp`
  - `this.word == text.substring(0, this.change())` reads the field after the call. Cause: `views.rs`.
- `character-list-read-runs-its-object-twice.sharp`
  - `this.self().letters[1]` calls `self()` twice. Cause: `letters.rs`.
- `range-of-an-operand-that-changes.sharp`
  - `i + ++i < j` gives `j` a range from the wrong `i`, so a later division prints 9223372036854775807. Cause: `ranges.rs`.

### Plain PHP, compiled

- `closure-of-a-method-called-later.php`
  - `php/closures.rs:206` names a closure by `self.closures.len()`. `program` in `php.rs` removes each closure it has written, so the count falls and the next closure takes an old name. Its call then reaches the old closure.
- `compound-write-reads-its-variable-early.php`
  - `$number += ++$number` uses the value from before the right side. PHP gives 4 and native 3.
- `argument-checked-before-the-next-one-runs.php`
  - A wrong first argument throws before the second one is evaluated.
- `reference-of-a-wrong-type-enters-the-function.php`
  - An int passed to `iterable &$values` enters the function and is overwritten. PHP throws a `TypeError`.
- `append-of-the-list-by-its-reference.php`
  - `$same =& $list; $list[] = $same;` appends null.
- `append-after-the-greatest-key.php`, `text-append-after-the-greatest-key.text.php`
  - An append after the key `PHP_INT_MAX` overwrites that element. PHP throws an `Error`.
- `int-of-a-float-past-its-range.php`
  - `(int) 1e100` gives `PHP_INT_MAX`, and PHP gives 0. Rust's `as i64` in `runtime/src/compiled.rs` saturates, and PHP wraps around.
- `int-of-a-text-past-its-range.php`
  - `(int) '9999999999999999999'` gives 0, and PHP gives `PHP_INT_MAX`. The `parse().ok()` at `runtime/src/compiled.rs:241` drops the overflow.
- `increment-of-a-value-that-is-no-number.php`, `increment-of-a-text.php`
  - `++` and `--` are written as `+ 1` and `- 1` (`php.rs:4987`), so `true` becomes 2, null becomes -1, and `'Az'` throws.
- `float-with-a-fraction-passed-as-an-int.php`, `bool-passed-as-a-float-or-a-text.php`
  - Native throws a `TypeError` where PHP converts the argument, as a file without `strict_types` does.
- `element-of-a-number.php`, `element-of-false.php`, `unset-of-an-element-of-false.php`, `list-of-a-value-that-is-no-array.php`
  - `$number[1]` and `[$a, $b] = $number` throw. PHP gives null.
- `write-at-an-offset-of-a-text.php`, `numeric-text-as-an-offset-of-a-text.php`
  - A text offset such as `'1'` or `'1x'` is refused or finds nothing.
- `comparison-of-a-text-with-nan.php`, `comparison-of-numeric-texts-past-a-float.php`
  - `'<' <= NAN` and `'1e1000' == '1e1001'` are true. Both are false in PHP.
- `intval-of-a-text-with-a-base.php`
  - `intval('0x1A', 16)` gives 0. Bases 0, 16 and 36 were tried.
- `ucwords-with-its-delimiters.php`
  - The second argument is ignored: `runtime/src/library.rs:195` passes `None`.

### Plain PHP, run as text

- `text-arithmetic-checks-the-divisor-before-the-types.text.php`
  - `'z' / null` throws a `DivisionByZeroError`, and PHP throws a `TypeError`.
- `text-isset-of-an-array-offset.text.php`
  - `isset('abc'[[1]])` through variables throws. PHP gives false.

## Compiler failures

- `closure-of-a-method-called-later-that-takes-more.php`
  - The closure name bug above with another number of captures: invalid LLVM, "Incorrect number of arguments passed to called function!".
- `catch-of-a-class-and-one-below-it.php`
  - `catch (\DivisionByZeroError | \ArithmeticError $error)` gives invalid LLVM, "Duplicate integer as switch case".
- `finally-in-a-finally.sharp`
  - Each `finally` inside another one takes about four times as long to compile: 2 s at 8 levels, 8 s at 10, 30 s at 11, over 60 s at 12. PHP# and plain PHP both do it. A random method with few levels took over a minute.
- `text-write-at-an-offset-of-a-text-in-a-method.text.php`
  - `$text[0] = 'x'` on a `string` parameter of a method refuses the whole file, also when nothing calls the method. In a function it works.

## Differences from the spec or from PHP's grammar

- `compound-write-of-an-element-reads-the-old-list.sharp`
  - In `this.items[2] += this.swap()`, `swap` replaces the list. Native gives `70 80 8 95` and the engine `70 80 95 95`.
- `text-class-that-is-static`, `text-group-of-one-type`, `text-interface-named-by-a-keyword`, `text-match-as-a-constant`, `text-property-without-a-modifier`
  - The parser takes each, and PHP refuses each with a parse error.

Two places of `docs/spec.md` disagree with the code. They were read, not run. `removeLast()` on an empty list throws `InvalidOperationException`, and the spec says `ArgumentOutOfRangeException`. A shift by a negative count is an `ArithmeticError` in section 19 and an `OverflowException` in section 24.

## macOS

These two have no repro file, because every program shows them.

- **No native program starts.** Each overflows its stack at the first allocation. The locks of `runtime/src/heap.rs`, `heap/chunks.rs` and `heap/pages.rs` are `std::sync::Mutex`, which on macOS allocates on its first lock, through the allocator it guards. Linux locks without allocating.
- **`sharp/bin/native-program --build` stops at its own lint on arm64**, at `runtime/src/whole.rs:493` and `runtime/src/heap.rs:363`.

To run anything here, the runtime was built by hand with a spin lock in `heap.rs` and `heap/chunks.rs`. That change is not in the branch, so the repros need Linux, or the lock fixed first.

## What was run

All on macOS arm64. The counts are of scenarios.

- PHP#: 3,965 right and 45 wrong in four campaigns. The last two, with the known bugs left out, gave 2,440 right and none wrong. Of the 9 wrong in the second, 2 are the chosen list above, and 7 came from the float precision of the model, which is fixed. All 36 in the first were cut down: 34 are bugs above, and 2 are that same float precision.
- Plain PHP, compiled: the last campaign gave 625 right and 4 wrong, all known crashes.
- Plain PHP, run as text: the last campaign gave 2,728 right and 6 wrong. Five are known bugs. The sixth is `min(true, 'a')`, where PHP's own two ways to call `min` disagree.
- Broken PHP sources: 1,800. None crashed the parser, and 15 are taken by one side alone.
- Broken PHP# sources: 270, none of which ended the compiler.

What the generator leaves out, because it is a known bug, is named in a comment where it is left out. Take the comment's guard out once its bug is fixed.

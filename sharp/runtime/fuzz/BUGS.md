# What the fuzzers found in the native runtime

The fuzzers of [this folder](README.md) ran on macOS arm64 on 2027-01-01, against the runtime at `2887d5b2340`. The PHP it is compared with is this repository's engine, 8.5.14, and the PostgreSQL is version 17.

They found 77 faults that have a failing test each: 64 programs in `bugs/`, and 13 Rust tests in `tests/`. A line that starts with a name in code is such a test. The sections stand in the order of what a fault costs.

A cause is named where it was read in the code. It is marked as tried where a changed line made the test pass. No such change is in this branch.

## Memory that is corrupted

- **The heap gives one piece of memory to two holders.** `tests/heap.rs: no_memory_is_given_twice`
  A program that holds many values of 9 to 20 KB reads the bytes of another value, or crashes later in a place that has nothing to do with it. `look_at` in `src/heap/chunks.rs` counts the free pieces of each chunk in its head. One piece that is left over goes back to the thread's own list, and the count of its chunk stays. The next look adds to it, takes the chunk for empty, and gives it out while pieces of it are in use. Tried: setting `free` of that chunk to 0 ends it, over 50 000 rounds of `values`.
- **The runtime reads an object's number from what the object holds.** `object-number`
  `spl_object_id(new ArrayObject)` is 29897600 and changes with each run. `Numbered<T>` in `src/value.rs` has no `#[repr(C)]`, so Rust puts the number behind what the object holds. `Number`'s readers expect it right after the header. A `WeakMap` or a `WeakReference` of such an object sets a flag in that place, which writes into what the object holds. Tried: `#[repr(C)]` ends it.
- **A `WeakReference` gives an object that is gone.** `weak-reference-of-built-in`
  This holds for each built-in class, such as `ArrayObject` and `DateTime`. Reading the object crashes the program. `Numbered<T>` gives its number back as it is dropped, and never calls `Number::forget`, which tells the weak references. The fault stays with `#[repr(C)]` alone.

## A request that one client sends harms the server

- **A chunk size near the largest integer panics the thread of the connection.** `tests/http.rs: a_chunk_larger_than_memory_is_refused`
  Two chunks are enough, the second of size `FFFFFFFFFFFFFFFE`. The sizes wrap in `decode` of `server/src/lib.rs`, also in a build with no overflow checks. The client gets no answer. The server went on answering after 200 of them.
- **A chunked body past `max-request-body-size` is kept until it ends.** `tests/http.rs: a_chunked_body_past_the_limit_is_refused_as_it_arrives`
  The server held 148 MB for one connection that had sent 78 MB, with a limit of 100 KB. Only the end of the body is answered with 413. The trailer after the last chunk has no limit either.
- **A length with a plus sign is taken.** `tests/http.rs: a_length_with_a_sign_is_refused`
  `Content-Length: +5` and a chunk size of `+5` are read as 5, since Rust's number parser takes a sign. RFC 9110 and RFC 9112 give digits alone. A proxy that reads it differently sees other requests than the server does.

## The program ends

- `error-while-raising`, `serialize-two-generators`: an error that is raised while another is on its way raises the next one, until the stack is full. `names::made` makes the exception, `place` writes its file and line, and `set_property` raises again since an exception is already pending. The same happens with `serialize()` or `var_dump()` of an exception inside an output buffer and an error handler.
- `date-parse-from-format-empty`: `date_parse_from_format()` of an empty text reads address 1. An empty `Vec` has such a pointer, and timelib reads the byte there.
- `array-object-offset-type`: an array or an object as the offset of an `ArrayObject`, `ArrayIterator`, `RecursiveArrayIterator` or `CachingIterator` aborts.
- `heap-compares-object-with-int`: an object beside an int in an `SplMinHeap` or `SplMaxHeap` aborts.
- `object-as-number-in-try`: `2 * ("a" . new stdClass)` aborts inside a `try`.
- `bcpow-endless`: `bcpow()` with a large exponent runs for ever. PHP refuses it at once. `bcpow("2", "100000000")` does the same.
- `uncaught-from-generator`, `reference-into-int`: the `try` around the statement doesn't catch its `Error`, so the program ends.

## Memory that is never given back

- `exception-leaks`: each exception of a compiled class leaves 72 bytes or more behind, and an `ErrorException` about 150. It is the same for an error that the runtime raises. A program's own class that extends `Exception` leaves nothing. The cause isn't known.
- `cycle-through-array-object`, `cycle-through-spl-containers`: an `ArrayObject`, `SplObjectStorage`, `SplQueue`, `SplFixedArray` or `SplPriorityQueue` that holds itself is never freed. `Table::built_in` gives the collector no way to visit what such an object holds.
- `tests/threads.rs: a_thread_that_ends_leaves_no_memory_behind`: 300 runs of `parallel()` on 4 threads leave 20 to 55 MB. A thread that ends hands on its free pieces. It leaves what it hasn't cut of its runs, and a piece that is the only one of its size.

## PostgreSQL values that differ from PDO's

The driver asks for each value in PostgreSQL's binary format, and `decoded` in `src/database.rs` turns only some types into text. All tests are in `tests/database.rs`.

- `a_question_mark_in_a_text_is_no_placeholder`: `select $$a?$$` gives `a$1`, and so does a `?` in `E'\'a?'`. The data changes and nothing says so. `numbered` doesn't know these two forms of a text. This test needs a server, so `cargo test -- --ignored` runs it.
- `an_interval_is_its_text`, `an_array_is_its_text`, `an_address_is_its_text`, `a_time_with_its_zone_is_its_text`: these columns are the raw binary bytes. So are `cidr`, `macaddr`, `money`, `bit`, `varbit`, `point`, `int4range` and `tsvector`.
- `a_numeric_is_infinite`: `Infinity` and `-Infinity` are `0.000…`.
- `a_float4_is_the_float_its_shortest_text_names`: 9.8 is 9.800000190734863.
- `a_date_before_the_first_year_is_bc`: `0044-03-15 BC` is `-043-03-15`, also in a `timestamp`.

## A panic that PHP code sees as "stopped"

- `implode-object-stops`, `array-diff-object-stops`: a function that reads an object as text says `implode() stopped`. It should say that the object could not be converted to string. It is the same in `join`, `array_intersect`, `array_unique`, `str_replace`, `natsort`, `array_fill_keys` and `preg_grep`.
- `sort-object-with-int`: `sort()` and the others of its kind stop on an object beside a number.
- `checkdate-least-int`: `checkdate(PHP_INT_MIN, 9, 2)` stops, since a sum overflows.

## Arrays and operators that differ

- `append-after-last-int-key`: an entry after the key `PHP_INT_MAX` takes the place of another, in `[]`, `array_push()` and `array_fill()`.
- `array-walk-by-reference`: `array_walk()` with a named function never changes the array.
- `count-countable`: `count()` refuses every `Countable` object.
- `variadic-arrow-callback`: a library function gives a variadic arrow function its first value alone, and not as an array.
- `callback-optional-parameter`: a PHP function that is a callback gets only its required arguments.
- `undefined-array-key`, `offset-on-null`, `array-to-string`, `null-array-offset`: PHP's warning or deprecation is missing.
- `dynamic-property`: a property that a class doesn't declare is an `Error`.
- `list-of-scalar`, `increment-text`, `increment-array`: another error than PHP's, or one where PHP has none.
- `array-column-null`, `array-unique-flags`, `min-max-equal-values`, `array-key-exists-array`: another answer.
- `pow-null-bool`, `pow-array`: `pow()` gives a float for `null` and `true`, and a number for an array.

## Texts and numbers that differ

- `float-shortest-tie`: `serialize()` writes 188616558658035.125 with another last digit than PHP. `echo` writes it right.
- `fractional-float-to-int`, `bool-to-float`: a `TypeError` where PHP converts the value.
- `intval-base`: `intval("12", 2)` is 12, and PHP gives 1.
- `invalid-characters-deprecated`, `ctype-int`, `mb-check-encoding-none`: another level than PHP's, or no message.
- `mb-substr-utf16le`: a negative start in UTF-16 counts bytes, and cuts a character in half.
- `metaphone-high-bytes`, `strnatcasecmp-high-bytes`, `escapeshellcmd-multibyte`: another answer for bytes past ASCII.
- `message-bytes`: an error message holds the byte `FF` as `C3 BF`.
- `str-replace-array-replace`: an array that replaces one text isn't refused.
- `ini-quoted-value`: `k = 'v' ; c` has the value `v` and a space.
- `strtotime-no-break-space`: a no-break space is the current time.
- `parse-url-component`: PHP takes the component -2, and the runtime refuses it.

## Built-in classes that differ

- `var-dump-array-iterator`, `var-dump-queue`, `object-storage-to-array`: what the object holds is missing.
- `serialize-exception`, `clone-heap`, `offset-of-plain-object`: refused, or refused with another error.
- `class-exists-std`: `stdClass` is no class to `class_exists()` and its kind.
- `multiple-iterator`, `regex-iterator`, `array-iterator-methods`, `limit-iterator-seek`: the class or the method isn't there.

## Seen, with no test of its own

- `iconv()` to `UTF-16` and `UTF-32` writes the other byte order on macOS. PHP there uses the system's library, so this may be right on Linux.
- `mktime()` with an argument near the least 32-bit int gives another time.
- `preg_match()` with a pattern that doesn't compile writes its matches, and `preg_last_error()` differs after it.
- `htmlspecialchars()` in Windows-1252 and ISO-8859-15 refuses bytes that are not UTF-8.
- An absolute target, `GET http://b/x`, keeps the `Host` field. RFC 9112 section 3.2.2 has the target's host take its place.
- 228 functions of PHP's own extensions don't exist to `function_exists()`, such as `php_sapi_name`, `header`, `rand` and `compact`.

## What held

- 400 000 calls of about 400 functions ran, and 18 720 of them several thousand times each. None of these leaks.
- `string`, `List`, `Map` and PHP's array agree with the model in every step once the heap's fault is out, on 1 to 9 threads, and under AddressSanitizer.
- `synchronized` and statics lost no change in 28 million entries on 2 to 12 threads. Each deadlock was refused, and no thread stood still.
- 43 740 HTTP connections gave each well-formed request back as it was sent. No answer depended on how the bytes arrived. 24 000 requests left the server's memory at 8 MB.
- 251 PostgreSQL connections with changed bytes ended in a failure at worst.

## What no fuzzer reached

- HTTP/2, TLS, and the forms and files that the `web` library reads from a request.
- Programs compiled from PHP#. The PHP fuzzers run PHP files in a native program.
- Linux. Its heap also moves and grows mappings, which macOS doesn't.

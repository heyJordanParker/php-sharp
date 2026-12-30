# sharp-runtime

The library every native PHP# executable links. No released sharp links one yet.

## Public API
- PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
- A program in a terminal of its own, in `terminal`: a `TerminalProcess` starts one, or attaches to one a keeper holds at a path, reads and types bytes, resizes, signals, kills and waits. The keeper is the program's own executable, which the library turns into one before `main`.
- The terminal the person is at, in `tty`: it reads standard input, holds the terminal raw, names each key, gives the window's size and opens the full screen, and gives the terminal back however the program ends.
- The programs a native program runs, in `child_process`: the body of its `Process`, which runs one to its end, starts one and talks to it, waits for a signal and exits.
- PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
- What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
- The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- What a `parallel()` of compiled code runs on every core, in `parallel`: `sharp_parallel` runs a function for each index on a thread of a run, and counts and object numbers are atomic on those threads.
- The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `spread` puts the arguments of a call that spreads an array in the order of the parameters. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- What compiled code asks while a task waits: `waits` for a time, `signal` for `Process.waitForSignal`, and `runs` for `Process.run`, which runs a program on a thread of its own.
- The database driver, in `database`, for PostgreSQL: a connection is opened, queried and closed on the thread that asks, and each keeps the 100 statements it used last prepared. A request of a web program waits for its query on its worker's loop, as for a time.
- What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
- A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. Its `main` takes an `HttpContext`, which the program builds from the request, and whose response sets the status, the headers and the body. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.

## Depends on
- `mago-native`'s interpreter, which `web` holds.
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
- tokio, h2 and rustls, which the server runs on.
- corosensei, which gives each request that waits its own stack.
- tokio-postgres, which speaks PostgreSQL's protocol.
- bionic's and StringZilla's memory functions on x86-64, and Arm Optimized Routines on arm64, which a program on musl links as `memcpy`, `memmove`, `memset` and `memcmp`.
- unicode-normalization, the crate that answers `normalizer_normalize`.
- libmbfl and php_unicode.c, the copies PHP's engine compiles in ext/mbstring.

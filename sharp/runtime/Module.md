# sharp-runtime

The library every native PHP# executable links. No released sharp links one yet.

## Public API
- PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`. Beside them, `document` reads YAML and TOML into the tree `json` reads, with each value's line and column, and writes a stored form as either.
- PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, whose count is atomic, so any thread may hold a value, and `shared` the value that variables hold together, as PHP's reference.
- What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name, and `names::Run` gives a run of a text on one thread names of its own.
- The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, outside an app's statics and singletons, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- What a `parallel()` of compiled code runs on every core, in `parallel`: `sharp_parallel` runs a function for each index on a thread of a run, and counts and object numbers are atomic on those threads.
- The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, outside an app's statics and singletons, and answers PHP's `gc_` functions. `spread` puts the arguments of a call that spreads an array in the order of the parameters. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
- What the threads of an app share, in `owners`: one chain of calls runs a class's first values, computes a `lazy` property or holds a `synchronized` object, one thread at a time changes a static, and a wait that would never end is a `DeadlockError`.
- What compiled code asks while a task waits: `waits` for a time, `signal` for `Process.waitForSignal`, and `runs` for `Process.run`, which runs a program on a thread of its own.
- The database driver, in `database`, for PostgreSQL: a connection is opened, queried and closed on the thread that asks, so a `DriverConnection` takes one for each thread, and each keeps the 100 statements it used last prepared. A request of a web program waits for its query on its worker's loop, as for a time.
- The images of `Sharp.Media.Image`, in `image`: each is one text that holds its size and its pixels, and a function decodes, scales, crops, turns or encodes one, or writes or paints its BlurHash.
- What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
- The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
- A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. Its command line takes `--listen <address>` or `--urls <url>`, and it serves the `public/` folder of the project it stands in. Its `main` takes an `HttpContext`, which the program builds from the request, and whose response sets the status, the headers and the body. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. The superglobals of package code hold each request's own values there: `$_GET`, `$_POST`, `$_COOKIE`, `$_FILES`, `$_REQUEST` and `$_SERVER`. One app per process and compile holds the statics and singletons, which the requests of every thread share. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.

## Depends on
- `mago-native`'s interpreter, which `web` holds.
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
- tokio, h2 and rustls, which the server runs on.
- corosensei, which gives each request that waits its own stack.
- tokio-postgres, which speaks PostgreSQL's protocol.
- bionic's and StringZilla's memory functions on x86-64, and Arm Optimized Routines on arm64, which a program on musl links as `memcpy`, `memmove`, `memset` and `memcmp`.
- unicode-normalization, the crate that answers `normalizer_normalize`.
- `sharp-yaml`, PHP#'s YAML 1.2 reader on saphyr-parser, which `sharp.lock` shares.
- serde-saphyr's serializer, which writes `Yaml.encode`.
- toml, the crate `sharp` builds with, which reads and writes `Toml`.
- image, which reads and writes PNG and JPEG, reads WebP and writes AVIF, with moxcms for color profiles.
- heifer, which reads AVIF, and heifer-webp-enc, which writes WebP.
- fast_image_resize and blurhash, for `Image.resize` and `Image.blurhash`.
- libmbfl and php_unicode.c, the copies PHP's engine compiles in ext/mbstring.

# 12-13 #2451 php-http builds the request's `HttpHeaders` from its own header table

Base master 674ece861c1, Studio arm64 Linux image, the release engine (`sharp/bin/build-mago --engine`), `php-http` built `--release` against it, `benchmark/runtime/Plaintext.sharp`, callgrind on one CPU with oha on another, one connection, a request's count is 3,200 requests less 200 over 3,000, 3 counts each side.

| | counts | median |
|---|---|---|
| master | 42,183 / 42,234 / 42,541 | 42,234 |
| the change | 37,326 / 37,882 / 38,724 | 37,882 |

The median falls 4,352 instructions a request, 10.3%, and the slowest count of the change is under the fastest of master.

The profile this came from, callgrind of 2,000 requests less 200 on the v0.13.443 and v0.13.433 release images (42,312 and 43,104 instructions a request): the request's own work by area was the server's Rust code 7,879, the interpreter 6,148, the allocator 5,408, string work 3,930, object creation and destruction 3,853, typed property writes 3,298 (5,688 on v0.13.433, cut 8 took 2,390), hash tables 2,274, calls into PHP 1,426, Map and Set 1,251. `zif_Sharp_Internal_headers`, the native `HttpHeaders` calls, cost 2,636 inclusive a request, of it `zend_string_tolower_ex` 1,389, to rebuild a table the server had already built lowercase.

The change: `request_of` builds the `HttpHeaders` object itself and writes the table it holds, in place of a `Map`, the `HttpRequest` constructor, `new HttpHeaders` and `Internal.headers`. `HttpRequest`'s constructor takes `HttpHeaders|Map<string, string>`.

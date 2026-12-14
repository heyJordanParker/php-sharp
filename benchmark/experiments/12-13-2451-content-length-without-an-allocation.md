# 12-13 #2451 `php_http::head` writes `content-length` with `itoa`

Base master ac9b020044c (the engine and `php-http --release` built there), Studio arm64, the count of `benchmark/runtime.sh --built` as 12-13-2451-request-count-inside-the-request.md describes, 3 counts a side, alternating, one install each.

`head` wrote the length with `length.to_string()`, an allocation and a free of a `String` for each response. It now writes `itoa::Buffer::new().format(length)`, the formatter hyper writes `content-length` with, which `http` and `serde_json` already pull into `sapi/http/Cargo.lock`.

| | counts (instructions per request) | median | range | each count's own spread |
|---|---|---|---|---|
| master | 38,724 / 38,710 / 38,745 | 38,724 | 35 | 0.40%, 0.07%, 0.21% |
| the change | 38,472 / 38,535 / 38,499 | 38,499 | 63 | 0.30%, 0.44%, 0.38% |

The median falls by 225 instructions (0.58%), more than both sides' range (35 and 63) and the largest count's own spread (0.44%, 169 instructions). The change counts and stays. A hand-written stack-buffer writer measured 182 less (0.49%) on the same method's earlier form, so `itoa` is also the larger cut.

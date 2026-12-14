# 12-13 #2451 `php_http::head` writes `content-length` with no allocation

Base master ac9b020044c (the engine and `php-http --release` built there), Studio arm64, the count of `benchmark/runtime.sh --built` as 12-13-2451-request-count-inside-the-request.md describes, 3 counts a side, alternating, one install each.

`head` wrote the length with `length.to_string()`, an allocation and a free of a `String` for each response. `decimal` writes the digits from a 20-byte stack buffer into the response's buffer.

| | counts (instructions per request) | median | range | each count's own spread |
|---|---|---|---|---|
| master | 37,181 / 37,197 / 37,219 | 37,197 | 38 | 0.09%, 0.21%, 0.33% |
| the change | 37,015 / 37,038 / 37,008 | 37,015 | 30 | 0.10%, 0.05%, 0.25% |

The median falls by 182 instructions (0.49%), more than both sides' range (38 and 30) and the largest spread of any count (0.33%, 123 instructions). The change counts and stays.

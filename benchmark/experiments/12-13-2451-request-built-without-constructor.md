# 12-13 #2451 `request_of` builds the request with no constructor call

Base master c1e97592f70, Studio arm64, release engine, `benchmark/runtime.sh --built`, 3 counts a side, the same install and session.

`request_of` built the request's `HttpHeaders` from the table php-http already holds, created the `HttpRequest` with `object_init_to_build`, and wrote each of its 8 properties by the `zend_property_info` offset php-http keeps once per process, with no constructor call. `HttpRequest.sharp` was unchanged from master. The pull request, #2606, closed unmerged.

| | counts | median | spread of each |
|---|---|---|---|
| master | 40,145 / 39,624 / 42,250 | 40,145 | 1.42%, 7.85%, 5.35% |
| the change, f25ccf2b084 | 39,957 / 39,604 / 42,149 | 39,957 | 1.87%, 2.39%, 0.26% |

The medians differ by 188 instructions (0.5%), inside the counts' own spread, so the method showed no gain. The count's spread came from php-http's idle work, not from the request, as #2451's `runtime.sh` change explains.

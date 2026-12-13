# 12-13 #2451 php-http checks a request's bytes as UTF-8 when it parses them, and builds the request unchecked

Base master dfaf76e05be, Studio arm64, the release engine (`sharp/bin/build-mago --engine`) with `php-http` built `--release` against it, callgrind on one CPU, one oha connection, one run of about 2,001 requests, the run's whole instruction total:

| | run 1 | run 2 | run 3 | median |
|---|---|---|---|---|
| master | 157,228,335 | 158,504,716 | 159,036,385 | 158,504,716 |
| this change | 153,519,604 | 154,224,125 | 151,919,274 | 153,519,604 |

The median fell 4,985,112 instructions, 2,491 a request, and the slowest run of this change is under the fastest of master. `sharp_type_check_arguments` returning at its first line, the upper bound, fell 3,346 a request. The rest of that bound is what the `Bytes` wrap of the body and the marks of valid UTF-8 now cost.

# sharp-runtime

The library every native PHP# executable links. No PHP# program links it yet.

## Public API
- PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `hash`, `url`, `clock`, `file`, `network` and `random`.

## Depends on
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.

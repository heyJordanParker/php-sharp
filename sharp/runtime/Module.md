# sharp-runtime

The library every native PHP# executable links. No released sharp links one yet.

## Public API
- PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `pcre`, `filter`, `format` and `pack`.
- The functions compiled code calls: `console` writes a line to standard output.

## Depends on
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.

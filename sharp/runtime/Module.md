# sharp-runtime

The library every native PHP# executable links. No released sharp links one yet.

## Public API
- PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `hash`, `url`, `clock`, `file`, `network` and `random`.
- The values compiled code and these functions pass each other: `value` holds a `string`, a `List` and a closure, each one pointer to a counted object.
- The functions compiled code calls: `console` writes a line to standard output, and `throw` ends the program with an exception.

## Depends on
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.

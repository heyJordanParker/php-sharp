# sharp-runtime

The library every native PHP# executable links. No released sharp links one yet.

## Public API
- PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `hash`, `html`, `ctype`, `mbstring`, `url`, `clock`, `file`, `network`, `ini`, `memory`, `random`, `mt`, `var`, `version`, `array` and `sort`.
- PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
- The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object.
- The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other.

## Depends on
- PCRE2, the copy PHP's engine compiles in ext/pcre/pcre2lib.
- libmbfl and php_unicode.c, the copies PHP's engine compiles in ext/mbstring.

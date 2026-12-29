# Shaping: Sharp.Encoding reads and writes YAML and TOML

## Frame
Source: rulebook builder (ag_77t7skwg26i4), th_tbxelz6sswlo; Jordan 12-29: "I want this unblocked fast."; "we also seem to use toml files but not have a toml parser. that's also odd"
Problem: a PHP# program reading .yml config (rulebook: 22 pattern rules) hand-rolls a key reader.
User: an agent writing a PHP# program that reads or writes YAML files.

## Requirements
- R0 Yaml.parse<T>(string) returns Result<T, ParseError>, the same typed parse as Json.parse<T>.
- R1 Yaml.encode(value) writes YAML that Yaml.parse reads back to the same value.
- R2 YAML 1.2 core schema: `no` stays a string, no implicit types beyond it.
- R3 Runs in the native build (Rust extern beside jsonEncode/jsonDecode), no PHP extension.
- R4 One way: no untyped Yaml.read returning Any in the public API (Json keeps read private).
- R5 Errors name line and column.
- R6 Toml.parse<T>/Toml.encode the same way (TOML 1.0): every project's sharp.toml is TOML, and
  `sharp` reads it in Rust with the `toml` crate while a PHP# program cannot read it.

## Shapes
- A: Rust crate (saphyr, YAML 1.2) behind Internal.yamlDecode/yamlEncode externs; parse goes
  through the same Internal.parseAs as Json. Precedent: System.Text.Json/serde shape, which Json copies.
- A also gives Toml: the `toml` crate `sharp` already builds with, behind Internal.tomlDecode/tomlEncode.
- B: YAML written in PHP# itself in the library.
- C: PHP's yaml extension (libyaml, YAML 1.1). Refused: PHP is no precedent, and it is 1.1.

## Fit check (open)
A meets R0-R5 if saphyr reports marks (spike). B misses R3 speed and costs a parser to own.

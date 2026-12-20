# #531 slice 2: working notes (engine lane builder)

Brief: Board 6649fe37-54h, update 6649fe37-54u. Branch issue/531 (slice 1 + master merged). Due 2026-12-18T16:00Z.

## Decided (brief update 54u)
- `getX()` -> property `x`; SDK enum cases PascalCase. One derived rule: an analyzer fix applied by `sharp format`
  (as async-needs-await's), plus a refusal naming the new member. Tests: call, implemented getDefinition/getRequirements,
  enum case, in .php and .sharp.
- `Mago\Sdk\Analyzer\Type` class stays `Sharp\Analysis\Analyzer\Type`; folder `Type/` -> namespace `Sharp.Analysis.Analyzer.Types`.
- Cycles: move shared declarations. Narrowing PHPDoc -> PHP# types. `ord`/`pack` with no PHP# form: report with line.
- Compiled SDK: folder `analysis-code` beside `library-code`, written by sharp/bin/build-mago, shipped by releases,
  preloaded only into hosts. `SDK_FILES` goes.

## Found
- Source lives in `sharp/mago/analysis/Sharp/Analysis/` (started: Span, SourceLocation, Reporting/{Level,AnnotationKind,Safety,Annotation,TextEdit}).
- `Sharp.*` is reserved: `reserved-name-outside-library` refuses `Sharp.Analysis` outside the standard library package.
  `is_standard_library` is set by package name (`crates/database/src/loader.rs` STANDARD_LIBRARY_PACKAGE). The SDK's
  compile needs to count as a standard-library package (a second package name), and its code is tree-only like the
  library's, read by the engine from a code folder (`sharp_read_library_code` reads only `sharp.library_code`), so the
  engine needs `analysis-code` as a second folder for hosts.
- Scratch compile check: `/tmp/l531/check.sh` (on host `~/lanes/engine/check531.sh`), sync `/tmp/l531/sync.sh`.
- Enum syntax: `case Note = 1;`.

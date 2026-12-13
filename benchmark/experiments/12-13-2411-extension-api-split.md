# 12-13 #2411 split the extension host trait from the engine

PR #2546, base master a9e3870a9c9. Studio, `sharp/bin/build-mago` from an empty `sharp/build/darwin-arm64/mago` folder, `taskpolicy -c utility`.

| | master | branch |
|---|---|---|
| test executables embedding `_icudt` (33.6 MB of ICU data each) | 17 of 42 | 7 of 43 |
| folder, KiB, runs 1 to 3 | 4168264, 4171404, 4174480 | 3745080, 3740388, 3745152 |
| build wall seconds, runs 1 to 3 | 166, 224, 228 | 294, 185, 241 |
| build user seconds, runs 1 to 3 | 739, 934, 937 | 1062, 820, 1013 |

The folder shrinks 10.3%. Build seconds moved up to 25% between runs of one tree, because other lanes share the Studio, so they show no gain and no loss.

The 7 executables that still carry ICU link the engine on purpose: engine, laws, mago (three), mago_extension, publish.

Tests passing on the branch: engine 29, mago_extension_api 8, process_group 1, mago_extension 10, mago_sharp_lean 48, linter 1326, analyzer external 2, mago external 78.

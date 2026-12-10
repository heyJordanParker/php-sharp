# 12-10 #1801: the -dev image ships only the Lean modules the law checker's imports reach

Studio (Colima arm64 VM, 8 CPUs), image.yml's arguments, linux/arm64, a fresh builder per case, the job's default-target build first, then `--target dev` exported as OCI with zstd, `rewrite-timestamp`, provenance and SBOM. Base tree c4d23bf9e2f, so the only change between the cases is the `lean` stage.

| | before | after |
|---|---|---|
| Lean layer, uncompressed | 3,137,035,264 B | 1,484,736,000 B |
| Lean layer, compressed | 770,768,992 B | 403,510,551 B |
| `-dev` image, uncompressed | 4,103,881,216 B | 2,451,581,952 B |
| `-dev` export step | 31.9 s, 63 CPU-s | 17.6 s, 38 CPU-s |
| `-dev` build, whole | 53 s, 89 CPU-s | 33 s, 59 CPU-s |

In the `-dev` image as user 1000, with the 0.13.281 release's `mago`:

- the project whose law holds prints `INFO Compiled 1 PHP# file into .sharp/.`, exit 0.
- the project whose law is unproven prints `error[law-unproven]: law addKeepsCurrency is not proven` and `ERROR Compiled 0 PHP# files into .sharp/. 1 PHP# file was refused`, exit 1.

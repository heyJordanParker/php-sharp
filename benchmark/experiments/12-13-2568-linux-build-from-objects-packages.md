# 12-13 #2568 sharp/bin/build --linux installs the engine's objects from build-mago's packages

Base master 4b10537496e, Studio arm64, `taskpolicy -c utility sharp/bin/build --linux` in an empty build folder (only `mago` kept), the Colima VM's 8 vCPUs shared with the other lanes' builds (load 9 to 13 at each start), 2 runs each.

| | wall s | CPU-s | C objects compiled |
|---|---|---|---|
| before: its own configure, `make -j6` | 284.9 (run 2; run 1's build record has no whole-build line) | 722.2 | 813 |
| after: `sharp/bin/build-mago --engine --debug`, objects installed from their `deps-objects` packages | 113.3, 100.4 | 97.1, 85.6 | 5, all ext/sharp's |

The cause: `make -j6` was parallel, with 813 compiles started from second 0 to 222 and ext/sharp's cargo build 6.7 s of it. The build cost its CPU because it compiled every object on each fresh tree, and it kept 2.5 to 2.8 cores busy on a VM whose 8 vCPUs every lane shares. `sharp/bin/build-mago --engine --debug`, which CI's BUILD_LINUX runs, installs each folder's objects from its package.

The libphp of the build that installed packages and of one that compiled all 813 objects from source (`objects_format` raised in a copy so no package matched, 272 s, 599 CPU-s) differ in 26 bytes by `cmp -l`: 20 of the build id and 6 of `__TIME__` in an object's build date. The libphp of two package builds is identical by `cmp`.

The configure lines differ from the old script's in: `--disable-cgi` (CGI now builds), `--without-pear` (now `--with-pear`), `--enable-zend-test` (now `=shared`), `--with-pgsql` (only `--with-pdo-pgsql` remains), `--enable-debug` (now `--enable-debug-assertions` with `CFLAGS=-O2`), and every option of `sharp/docker/runtime/configure-options` the old one lacked, such as `--with-openssl`, `--with-pdo-sqlite`, `--enable-mysqlnd` and `--enable-phpdbg`. The engine is CI's.

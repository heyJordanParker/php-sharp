#!/usr/bin/env bash
# Builds the native program the PHP fuzzers run, sharp/build/fuzz/bin/php, with every check a debug build of the runtime
# has. Run `. env.sh` first.
set -euo pipefail
mkdir -p "$CARGO_TARGET_DIR/bin"
cargo build --quiet --features llvm --bin host
cargo build --quiet --features interpret --lib
if [[ "$(uname -s)" == Darwin ]]; then libraries="$(xcrun --show-sdk-path)"; else libraries="$(rustc --print sysroot)"; fi
"$CARGO_TARGET_DIR/debug/host" "$CARGO_TARGET_DIR/bin/php" "$CARGO_TARGET_DIR/debug/libsharp_runtime_fuzz.a" "$libraries"

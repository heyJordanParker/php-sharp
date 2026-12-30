#!/usr/bin/env bash
# Runs one package's test suite compiled into a native program and on the PHP engine, on the same TestCase.
# Run it inside sharp/docker's build image, in the checkout.
#
#   benchmark/package-suites/run.sh <package folder> <work folder>   builds the project and the native program
#
# The package folder holds `src`, `tests` and the `vendor` composer installed. The work folder is a new one.
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"
root="$(git -c safe.directory='*' -C "$scripts" rev-parse --show-toplevel)"
package="$(cd "$1" && pwd)"
work=$2
sharp="$root/sharp/build/linux-x86_64/mago-native/debug/sharp"
triple=x86_64-unknown-linux-musl
runtime="$root/sharp/build/linux-x86_64/pkg5-lib/$triple/release/libmago_native.a"

mkdir -p "$work"
cd "$work"
"$sharp" new console suite > /dev/null
cd suite
cp "$scripts/Commands.sharp" app/Commands.sharp
mkdir -p app/Harness "vendor/under/test"
cp "$scripts/TestCase.php" app/Harness/
cp -R "$package/src" "$package/tests" vendor/under/test/
python3 -I "$scripts/suite.py" vendor/under/test/tests app/Harness/Suite.php
system="$(RUSTUP_HOME="$root/sharp/build/rustup" rustc --print sysroot)/lib/rustlib/$triple/lib/self-contained"
"$sharp" debug native "$work/native" --runtime "$runtime" --system "$system"

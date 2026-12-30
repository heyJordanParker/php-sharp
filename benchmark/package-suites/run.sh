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
mocks="$scripts/mocks/$(basename "$package").php"
if [[ ! -f $mocks ]]; then
  mocks="$scripts/mocks/none.php"
fi
cp "$mocks" app/Harness/Mocks.php
cp -R "$package/src" "$package/tests" vendor/under/test/
# What the package requires to run, and nothing its tests alone require.
python3 -I - "$package/vendor" <<'PYTHON'
import json, os, shutil, sys

installed = sys.argv[1] + "/composer/installed.json"
if os.path.exists(installed):
    held = json.load(open(installed))
    for package in held["packages"]:
        if package["name"] not in held.get("dev-package-names", []):
            shutil.copytree(os.path.join(sys.argv[1], "composer", package["install-path"]), "vendor/" + package["name"])
PYTHON
python3 -I "$scripts/suite.py" vendor/under/test/tests app/Harness/Suite.php
system="$(RUSTUP_HOME="$root/sharp/build/rustup" rustc --print sysroot)/lib/rustlib/$triple/lib/self-contained"
"$sharp" debug native "$work/native" --runtime "$runtime" --system "$system"

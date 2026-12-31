#!/usr/bin/env bash
# Runs one package's test suite compiled into a native program and on the PHP engine, on the same TestCase.
# Run it inside sharp/docker's build image, in the checkout.
#
#   benchmark/package-suites/run.sh <package folder> <work folder>   builds the project and the native program
#
# The package folder holds `composer.json`, `src`, `tests` and the `vendor` composer installed. The work folder is a new
# one, and the program runs from its `suite` folder.
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"
root="$(git -c safe.directory='*' -C "$scripts" rev-parse --show-toplevel)"
package="$(cd "$1" && pwd)"
work=$2
sharp="$root/sharp/build/linux-x86_64/mago-native/release/sharp"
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
# The folders the package and its tests load classes from, and what it requires to run, which leaves out what its tests
# alone require.
python3 -I - "$package" <<'PYTHON'
import json, os, shutil, sys

package = sys.argv[1]
declared = json.load(open(package + "/composer.json"))
folders = {"src", "tests"}
for part in ("autoload", "autoload-dev"):
    for named in declared.get(part, {}).get("psr-4", {}).values():
        folders.update(folder.rstrip("/") for folder in ([named] if isinstance(named, str) else named))
# A test may read a file that stands beside them.
for name in os.listdir(package):
    if os.path.isfile(os.path.join(package, name)):
        shutil.copy(os.path.join(package, name), "vendor/under/test/" + name)
for folder in folders:
    if os.path.isdir(os.path.join(package, folder)):
        shutil.copytree(os.path.join(package, folder), "vendor/under/test/" + folder, dirs_exist_ok=True)

installed = package + "/vendor/composer/installed.json"
if os.path.exists(installed):
    held = json.load(open(installed))
    for required in held["packages"]:
        if required["name"] not in held.get("dev-package-names", []):
            source = os.path.join(package, "vendor/composer", required["install-path"])
            shutil.copytree(source, "vendor/" + required["name"])
PYTHON
python3 -I "$scripts/suite.py" vendor/under/test/tests app/Harness/Suite.php
system="$(RUSTUP_HOME="$root/sharp/build/rustup" rustc --print sysroot)/lib/rustlib/$triple/lib/self-contained"
TIMEFORMAT='compiled in %R s, with %U user and %S system processor seconds'
time "$sharp" debug native "$work/native" --runtime "$runtime" --system "$system"
# A test reads its data by a path from the package's folder, where its suite runs on the engine. Copied once the program
# is built, so the build reads none of it.
python3 -I - "$package" <<'PYTHON'
import os, shutil, sys

for name in os.listdir(sys.argv[1]):
    source = os.path.join(sys.argv[1], name)
    if name != "vendor" and not os.path.exists(name):
        (shutil.copytree if os.path.isdir(source) else shutil.copy)(source, name)
PYTHON

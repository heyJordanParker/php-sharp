#!/usr/bin/env bash
# Counts the methods a native build compiles in Packagist's 71 most installed packages, phpunit/phpunit among them.
# Run it on a Linux host in the checkout to count, with docker.
#
#   benchmark/native-count/run.sh packages      downloads the packages and lists their files and methods, once
#   benchmark/native-count/run.sh count <name>  counts this tree into sharp/build/native-count/<name>.txt
#
# `count` stops after 3 minutes with "stopped"; run it again with the same name until it prints "all done". The total
# is the report's `ALL` line, and PHPUnit's is its `phpunit/phpunit` line.
set -euo pipefail
cd "$(dirname "$0")/../.."
scripts=benchmark/native-count
data=sharp/build/native-count

case ${1:-} in
  packages)
    mkdir -p "$data/packages" "$data/lists"
    timeout 280 python3 -I "$scripts/fetch.py" "$data/packages"
    python3 -I "$scripts/lists.py" "$data/packages" "$data/lists" "/src/$data/packages" | tail -5
    cp "$scripts"/methods*.php "$data/"
    timeout 200 sharp/docker/run timeout 180 php "$data/methods_of.php" "$data/lists"
    ;;
  count)
    name=${2:?usage: $0 count <name>}
    mkdir -p "$data/$name" sharp/mago/crates/native/examples
    for kind in own sources methods name; do
      cp -n "$data/lists"/*."$kind" "$data/$name/" || true
    done
    cp "$scripts/census.rs" sharp/mago/crates/native/examples/census.rs
    trap 'rm sharp/mago/crates/native/examples/census.rs' EXIT
    timeout 295 sharp/docker/run timeout 280 sh -c \
      "cd sharp/mago && CARGO_TARGET_DIR=/src/sharp/build/linux-x86_64/mago cargo run -q --release -p mago-native --example census -- /src/$data/$name" \
      2>&1 | grep -v ' ready ' | tail -20
    timeout 60 python3 -I "$scripts/report.py" "$data/$name" sharp/mago/crates/native/src > "$data/$name.txt"
    grep -E '^(ALL|phpunit/phpunit )' "$data/$name.txt"
    ;;
  *)
    echo "usage: $0 packages | count <name>" >&2
    exit 2
    ;;
esac

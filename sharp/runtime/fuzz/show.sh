#!/usr/bin/env bash
# Prints each kind of difference a fuzzer found, one short line for each part: `show.sh <fuzzer> [<names>] [<width>]`.
for file in "$CARGO_TARGET_DIR/found/$1/"${2:-}*.txt; do
  LC_ALL=C cat -v "$file" | LC_ALL=C cut -c "1-${3:-300}"
  echo ---
done

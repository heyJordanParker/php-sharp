#!/usr/bin/env bash
set -euo pipefail

# Builds the suite's three apps and its SQLite database into a folder, for suite.py:
#
#   benchmark/full-stack/build.sh <folder> <sharp> <libsharp_web.a> <musl libraries>
#
# <sharp> is one with the native compiler, and the two after it are what it links a web program with.
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$1"
folder="$(cd "$1" && pwd)"
sharp=$2 library=$3 system=$4

link() {
  local app="$folder/app-$1"
  rm -rf "$app"
  cp -r "$here/sharp" "$app"
  if [[ $1 == sqlite ]]; then
    sed -i -e 's/SystemPostgresDatabase;/SystemSqliteDatabase;/' \
      -e 's/new SystemPostgresDatabase(.*);/new SystemSqliteDatabase("suite.db");/' "$app/app/Module.sharp"
  fi
  (cd "$app" && "$sharp" debug native "$folder/sharp-$1" --runtime "$library" --system "$system")
}

link postgres
link sqlite
cargo build --release --manifest-path "$here/rust/Cargo.toml" --target-dir "$folder/target"
cp "$folder/target/release/full-stack" "$folder/rust"
(cd "$here/go" && go build -o "$folder/go" .)
if [[ ! -e $folder/suite.db ]]; then
  sqlite3 "$folder/suite.db" < <(echo "PRAGMA journal_mode = WAL;" && cat "$here/schema.sql" "$here/sqlite.sql" "$here/rows.sql")
fi

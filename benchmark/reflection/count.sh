#!/usr/bin/env bash
# Counts the instructions the reflection benchmark retires on a released image, so each release's count is comparable
# (#2517).
#
# Usage: benchmark/reflection/count.sh <image> [<profile folder>], as
# `benchmark/reflection/count.sh ghcr.io/heyjordanparker/php-sharp:0.13.395 /tmp/profile`.
#
# benchmark/reflection/generate.php writes 500 classes, each with 10 methods and 5 properties that carry 2 attributes
# each, and a program that reads every class's methods and properties, their attributes and each method's result type.
# The project requires the image's own release of heyjordanparker/php-sharp-composer and heyjordanparker/mago-sharp,
# installed and compiled with that release's `mago compile` inside <image>-dev, which carries the same engine. A
# container of <image> with Debian's valgrind runs the program under cachegrind on one CPU, once with the program's
# `main` returning at once, once loading every class and once reading every class's members, and prints the start-up,
# the loading's difference from it, and the reading's difference from the loading, which is what the benchmark counts:
#
#   reflection <image> start-up=<n> loading=<n> instructions=<n>
#
# With a profile folder, callgrind runs the reading too, and `callgrind_annotate` writes its functions by self cost to
# <folder>/self.txt and by inclusive cost to <folder>/inclusive.txt, and keeps the compiled project in <folder>/project.
set -euo pipefail

image=${1:?usage: benchmark/reflection/count.sh <image> [<profile folder>]}
profile=${2:-}
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
name=reflection-$$
trap 'docker rm -f "$name-compile" "$name-run" >/dev/null 2>&1 || true; docker rmi "$name-valgrind" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

mkdir "$work/source"
php "$here/generate.php" "$work/source"
cp "$here/composer.json" "$work/source/composer.json"
docker create --name "$name-compile" -w /app "$image-dev" sh -c "
    php -r 'copy(\"https://getcomposer.org/download/latest-stable/composer.phar\", \"/tmp/composer.phar\");' &&
    php /tmp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version heyjordanparker/mago-sharp:$version &&
    vendor/bin/mago compile" >/dev/null
docker cp -q "$work/source/." "$name-compile:/app"
docker start -a "$name-compile" >&2
docker cp -q "$name-compile:/app/." "$work/project"
docker rm "$name-compile" >/dev/null

printf 'FROM %s\nRUN apt-get update -qq && apt-get install -y -qq --no-install-recommends valgrind >/dev/null\n' "$image" |
    docker build -q -t "$name-valgrind" - >/dev/null

# The instructions the program retires under cachegrind, with the reader $1 as the program's main.
instructions() {
    docker create --name "$name-run" --cpuset-cpus 0 -w /app "$name-valgrind" \
        valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/tmp/cachegrind.out php "$1" >/dev/null
    docker cp -q "$work/project/." "$name-run:/app"
    docker start -a "$name-run" >&2
    docker cp "$name-run:/tmp/cachegrind.out" - | tar -xO | awk '/^summary:/ { print $2 }'
    docker rm "$name-run" >/dev/null
}

started=$(instructions Nothing.sharp)
loaded=$(instructions Loaded.sharp)
read=$(instructions Reader.sharp)
awk -v image="$image" -v started="$started" -v loaded="$loaded" -v read="$read" \
    'BEGIN { printf("reflection %s start-up=%d loading=%d instructions=%d\n", image, started, loaded - started, read - loaded) }'

if [ -n "$profile" ]; then
    mkdir -p "$profile"
    cp -R "$work/project" "$profile/project"
    docker create --name "$name-run" --cpuset-cpus 0 -w /app "$name-valgrind" \
        valgrind --tool=callgrind --callgrind-out-file=/tmp/callgrind.out php Reader.sharp >/dev/null
    docker cp -q "$work/project/." "$name-run:/app"
    docker start -a "$name-run" >&2
    docker cp "$name-run:/tmp/callgrind.out" - | tar -xO >"$work/callgrind.out"
    docker rm "$name-run" >/dev/null
    docker create --name "$name-run" "$name-valgrind" callgrind_annotate --threshold=99 --inclusive=no /tmp/callgrind.out >/dev/null
    docker cp -q "$work/callgrind.out" "$name-run:/tmp/callgrind.out"
    docker start -a "$name-run" >"$profile/self.txt"
    docker rm "$name-run" >/dev/null
    docker create --name "$name-run" "$name-valgrind" callgrind_annotate --threshold=99 --inclusive=yes /tmp/callgrind.out >/dev/null
    docker cp -q "$work/callgrind.out" "$name-run:/tmp/callgrind.out"
    docker start -a "$name-run" >"$profile/inclusive.txt"
    docker rm "$name-run" >/dev/null
fi

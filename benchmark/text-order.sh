#!/usr/bin/env bash
# Writes sapi/http/text-order-<architecture>.txt, the order php-http's code is laid out in (#2851), from a profile of benchmark/runtime.sh's scenario
# run on php-http of <image>'s architecture, as Chromium keeps one orderfile for each.
#
# Usage: benchmark/text-order.sh <image>, as `benchmark/text-order.sh ghcr.io/heyjordanparker/php-sharp:0.16.116`.
#
# php-http in <image> runs under callgrind, with its children traced since its first process starts the worker that serves,
# with the project benchmark/runtime.sh serves, twice: one run answers 200 requests
# and its profile holds start-up, and one answers 700, so the difference of the two holds what 500 requests cost, as many as
# valgrind's emulation of x86_64 serves inside the 290 seconds a run is bound to. The linker places the functions that
# difference ran first, hottest first, then the functions only start-up ran, so the pages a request touches sit together and the
# pages only start-up touches leave the resident set (the kernel maps the 16 pages around each page it faults in). The list
# only places code: every instruction still runs, and a name in the list the binary lacks fails the link. Run it again
# when benchmark/runtime.sh's instructions_per_request or peak_rss_bytes drift from what the last run of it left.
set -euo pipefail

image=${1:?usage: benchmark/text-order.sh <image>}
version=${image##*:}
platform=$(docker image inspect --format '{{.Architecture}}' "$image")
case $platform in
    amd64) architecture=x86_64 ;;
    arm64) architecture=aarch64 ;;
    *) echo "$image is built for neither amd64 nor arm64." >&2; exit 1 ;;
esac
export DOCKER_DEFAULT_PLATFORM=linux/$platform
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
server=text-order-$$
trap 'docker rm -f "$server" "$server-compile" "$server-prep" >/dev/null 2>&1 || true; docker rmi "$server-oha" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

cpus=$(docker info --format '{{.NCPU}}')
if [ "$cpus" -lt 4 ]; then
    echo "The docker host has $cpus CPUs. benchmark/text-order.sh needs 4 or more." >&2
    exit 1
fi
oha_cpus=$((cpus / 2))-$((cpus - 1))

oha_asset=oha-linux-$platform
mkdir "$work/oha" "$work/profile"
curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
chmod +x "$work/oha/oha"
printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$server-oha" -f - "$work/oha" >/dev/null

docker create --name "$server-compile" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" sh -c "
    /usr/local/libexec/sharp/php-http run /tmp/composer.php /usr/local/libexec/sharp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version &&
    sharp build" >/dev/null
docker cp -q "$here/../sharp/mago/src/commands/composer.php" "$server-compile:/tmp/composer.php"
docker cp -q "$here/runtime/." "$server-compile:/app"
docker start -a "$server-compile" >&2
docker cp -q "$server-compile:/app/." "$work/project"
docker rm "$server-compile" >/dev/null

valgrind_image=text-order-valgrind:$platform-$(docker image inspect --format '{{.Id}}' "$image" | cut -d: -f2 | cut -c1-12)
if ! docker image inspect "$valgrind_image" >/dev/null 2>&1; then
    docker run --name "$server-prep" --entrypoint sh "$image" -c \
        'apt-get update -qq && apt-get install -y -qq --no-install-recommends valgrind binutils >/dev/null 2>&1' >/dev/null
    docker commit "$server-prep" "$valgrind_image" >/dev/null
    docker rm "$server-prep" >/dev/null
fi
oha() {
    docker run --rm --cpuset-cpus "$oha_cpus" --network "container:$server" "$server-oha" /oha --no-tui "$@" http://127.0.0.1:8080/
}
profile() {
    local requests=$1 output=$2 try
    docker create --name "$server" --cpuset-cpus 0 -w /app --entrypoint sh "$valgrind_image" -c 'mkdir /tmp/cg && exec "$@"' sh \
        valgrind --tool=callgrind --trace-children=yes --fair-sched=yes --demangle=no --callgrind-out-file=/tmp/cg/cg.out.%p \
        /usr/local/libexec/sharp/php-http /app/app/Web.sharp --listen 0.0.0.0:8080 >/dev/null
    docker cp -q "$work/project/." "$server:/app"
    docker start "$server" >/dev/null
    for try in $(seq 1 300); do
        if oha -n 1 2>/dev/null | grep -q '\[200\]'; then
            break
        fi
        if [ "$try" = 300 ]; then
            echo "php-http under valgrind never answered 200:" >&2
            docker logs "$server" >&2
            exit 1
        fi
        sleep 1
    done
    oha -n $((requests - 1)) -c 1 >/dev/null
    docker kill --signal TERM "$server" >/dev/null
    docker wait "$server" >/dev/null
    docker cp "$server:/tmp/cg" "$output"
    docker rm "$server" >/dev/null
}
profile 200 "$work/profile/startup"
profile 700 "$work/profile/whole"

docker run --rm --entrypoint sh "$valgrind_image" -c '
    php_http=/usr/local/libexec/sharp/php-http
    nm --defined-only $php_http | awk "NF >= 3 { print \$NF }" | sort -u >/tmp/defined
    ldd $php_http | awk "/=>/ { print \$3 }" | xargs nm -D --defined-only | awk "NF >= 3 { sub(/@.*/, \"\", \$NF); print \$NF }" | sort -u >/tmp/shared
    # LLVM renumbers each OUTLINED_FUNCTION_<n> as the code changes, so no list can hold one.
    comm -23 /tmp/defined /tmp/shared | grep -v "^OUTLINED_FUNCTION_"' >"$work/symbols"
php "$here/text-order.php" "$work/profile/startup" "$work/profile/whole" "$work/symbols" \
    >"$here/../sapi/http/text-order-$architecture.txt"

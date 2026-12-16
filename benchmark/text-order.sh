#!/usr/bin/env bash
# Writes sapi/http/text-order.txt, the order php-http's code is laid out in (#2851), from a profile of benchmark/runtime.sh's scenario.
#
# Usage: benchmark/text-order.sh <image>, as `benchmark/text-order.sh ghcr.io/heyjordanparker/php-sharp:0.16.116`.
#
# php-http in <image> runs under callgrind with the project benchmark/runtime.sh serves: 200 requests start it, a dump holds
# start-up, 3,000 more requests follow, and a second dump holds what those cost. The linker places the functions the second
# dump ran first, hottest first, then the functions only start-up ran, so the pages a request touches sit together and the
# pages only start-up touches leave the resident set (the kernel maps the 16 pages around each page it faults in). The list
# only places code: every instruction still runs, and a name in the list the binary no longer has is skipped. Run it again
# when benchmark/runtime.sh's instructions_per_request or peak_rss_bytes drift from what the last run of it left.
set -euo pipefail

image=${1:?usage: benchmark/text-order.sh <image>}
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
server=text-order-$$
trap 'docker rm -f "$server" "$server-compile" >/dev/null 2>&1 || true; docker rmi "$server-oha" "$server-valgrind" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

cpus=$(docker info --format '{{.NCPU}}')
if [ "$cpus" -lt 4 ]; then
    echo "The docker host has $cpus CPUs. benchmark/text-order.sh needs 4 or more." >&2
    exit 1
fi
oha_cpus=$((cpus / 2))-$((cpus - 1))

case $(docker info --format '{{.Architecture}}') in
    x86_64) oha_asset=oha-linux-amd64 ;;
    *) oha_asset=oha-linux-arm64 ;;
esac
mkdir "$work/oha" "$work/profile"
curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
chmod +x "$work/oha/oha"
printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$server-oha" -f - "$work/oha" >/dev/null

docker create --name "$server-compile" -w /app "$image-dev" sh -c "
    php -r 'copy(\"https://getcomposer.org/download/latest-stable/composer.phar\", \"/tmp/composer.phar\");' &&
    php /tmp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version &&
    sharp build" >/dev/null
docker cp -q "$here/runtime/." "$server-compile:/app"
docker start -a "$server-compile" >&2
docker cp -q "$server-compile:/app/." "$work/project"
docker rm "$server-compile" >/dev/null

printf 'FROM %s\nRUN apt-get update -qq && apt-get install -y -qq --no-install-recommends valgrind binutils >/dev/null\n' "$image" |
    docker build -q -t "$server-valgrind" - >/dev/null
oha() {
    docker run --rm --cpuset-cpus "$oha_cpus" --network "container:$server" "$server-oha" /oha --no-tui "$@" http://127.0.0.1:8080/
}
docker create --name "$server" --cpuset-cpus 0 -w /app "$server-valgrind" valgrind --tool=callgrind --fair-sched=yes \
    --demangle=no --callgrind-out-file=/tmp/cg.out /usr/local/libexec/sharp/php-http /app/app/Web.sharp \
    --listen 0.0.0.0:8080 >/dev/null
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
done
oha -n 199 -c 1 >/dev/null
docker exec "$server" callgrind_control --dump >/dev/null
oha -n 3000 -c 1 >/dev/null
docker exec "$server" callgrind_control --dump >/dev/null
docker kill --signal TERM "$server" >/dev/null
docker wait "$server" >/dev/null
docker cp "$server:/tmp/." "$work/profile"

docker run --rm --entrypoint nm "$server-valgrind" --defined-only /usr/local/libexec/sharp/php-http |
    awk 'NF >= 3 { print $NF }' >"$work/symbols"
php "$here/text-order.php" "$work/profile/cg.out.1" "$work/profile/cg.out.2" "$work/profile/cg.out" "$work/symbols" \
    >"$here/../sapi/http/text-order.txt"

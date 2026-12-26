#!/usr/bin/env bash
# Prints what a plaintext request costs on a PHP# release's image beside Rust's axum, each server loaded the same way
# on the same machine.
#
# Usage: benchmark/web.sh <image>, as `benchmark/web.sh ghcr.io/heyjordanparker/php-sharp:0.24.194`.
#
# php-http, in <image>, serves benchmark/runtime/app/Web.sharp, and axum serves benchmark/runtime/axum, both on the
# first half of the docker host's CPUs, with oha on the second. Each server is warmed with 1,000 requests, then sent
# 200,000 on 64 connections in each of 3 rounds. CPU a request is the server container's cgroup `usage_usec` after a
# round minus before, over the requests served. Memory is the proportional set size of the server's processes, the
# largest seen while a further 10 seconds of load runs, so memory that processes share counts once. It prints the
# medians of the 3 rounds, as one Markdown table. CPU time moves little with what else the machine runs. Requests a
# second and p99 do, so compare them only between runs on a CI server.
set -euo pipefail

image=${1:?usage: benchmark/web.sh <image>}
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
name=web-$$
trap 'docker rm -f "$name-compile" "$name-server" >/dev/null 2>&1 || true; docker rmi "$name-oha" "$name-axum" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

cpus=$(docker run --rm "$image" timeout 60 nproc)
if ((cpus < 4)); then
    echo "The docker host has $cpus CPUs. benchmark/web.sh needs 4 or more, to give the server and oha 2 each." >&2
    exit 1
fi
server_cpus=0-$((cpus / 2 - 1))
oha_cpus=$((cpus / 2))-$((cpus - 1))

case $(docker run --rm "$image" timeout 60 uname -m) in
    x86_64) oha_asset=oha-linux-amd64 ;;
    *) oha_asset=oha-linux-arm64 ;;
esac
mkdir "$work/oha"
curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
chmod +x "$work/oha/oha"
printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$name-oha" -f - "$work/oha" >/dev/null
docker build -q -t "$name-axum" "$here/runtime/axum" >/dev/null

docker create --name "$name-compile" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" timeout 240 sh -c "
    /usr/local/libexec/sharp/php-http run /tmp/composer.php /usr/local/libexec/sharp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version &&
    sharp build" >/dev/null
docker cp "$here/../sharp/mago/src/commands/composer.php" "$name-compile:/tmp/composer.php" >/dev/null
docker cp "$here/runtime/." "$name-compile:/app" >/dev/null
docker start -a "$name-compile" >&2
docker cp "$name-compile:/app/." "$work/project" >/dev/null
docker rm "$name-compile" >/dev/null

oha() {
    docker run --rm --network "container:$name-server" "$name-oha" timeout 120 taskset -c "$oha_cpus" /oha --no-tui \
        "$@" http://127.0.0.1:8080/
}
cpu() {
    docker exec "$name-server" timeout 10 cat /sys/fs/cgroup/cpu.stat | awk '/usage_usec/ { print $2 }'
}
# The proportional set size, in kB, of the server's processes: those named $1.
pss() {
    # shellcheck disable=SC2016 # The container's shell expands them.
    docker exec "$name-server" timeout 10 sh -c '
        for process in /proc/[0-9]*; do
            if [ "$(cat "$process/comm" 2>/dev/null)" = "$1" ]; then cat "$process/smaps_rollup"; fi
        done' sh "$1" | awk '/^Pss:/ { total += $2 } END { print total + 0 }'
}
median() {
    printf '%s\n' "$@" | sort -g | sed -n 2p
}
# Loads the started server, whose processes are named $2, and prints its row, named $1.
measure() {
    local try before after served round used memory=0 load
    local cpu_us=() per_second=() p99=()
    for try in $(seq 1 100); do
        if oha -n 1 2>/dev/null | grep -q '\[200\]'; then
            break
        fi
        if ((try == 100)); then
            echo "$1 never answered 200:" >&2
            docker logs "$name-server" >&2
            exit 1
        fi
    done
    for round in 1 2 3; do
        oha -n 1000 -c 1 >/dev/null
        before=$(cpu)
        oha -n 200000 -c 64 --output-format json >"$work/round.json"
        after=$(cpu)
        served=$(jq '[.statusCodeDistribution[]] | add' "$work/round.json")
        if [[ $(jq '.statusCodeDistribution["200"] // 0' "$work/round.json") != "$served" ]]; then
            echo "$1 answered other than 200 in round $round:" >&2
            jq -c .statusCodeDistribution "$work/round.json" >&2
            exit 1
        fi
        cpu_us+=("$(awk -v used="$((after - before))" -v served="$served" 'BEGIN { printf "%.2f", used / served }')")
        per_second+=("$(jq '.summary.requestsPerSec | round' "$work/round.json")")
        p99+=("$(jq '.latencyPercentiles.p99 * 1000' "$work/round.json" | awk '{ printf "%.2f", $1 }')")
    done
    oha -z 10s -c 64 >/dev/null &
    load=$!
    while kill -0 "$load" 2>/dev/null; do
        used=$(pss "$2")
        if ((used > memory)); then
            memory=$used
        fi
    done
    wait "$load"
    docker rm -f "$name-server" >/dev/null
    printf '| %s | %s | %s | %s | %s |\n' "$1" "$(median "${cpu_us[@]}")" "$(median "${per_second[@]}")" \
        "$(median "${p99[@]}")" "$(awk -v kb="$memory" 'BEGIN { printf "%.1f", kb / 1024 }')"
}

printf '\nPlaintext on %s, %s CPUs for the server.\n\n' "$image" "$((cpus / 2))"
printf '| Server | CPU µs a request | Requests a second | p99 ms | Memory MB |\n| --- | --- | --- | --- | --- |\n'

docker create --name "$name-server" -w /app "$image" timeout 280 taskset -c "$server_cpus" \
    /usr/local/libexec/sharp/php-http /app/app/Web.sharp --listen 0.0.0.0:8080 >/dev/null
docker cp "$work/project/." "$name-server:/app" >/dev/null
docker start "$name-server" >/dev/null
measure 'PHP#, php-http' php-http

docker create --name "$name-server" "$name-axum" timeout 280 taskset -c "$server_cpus" axum-plaintext >/dev/null
docker start "$name-server" >/dev/null
measure 'Rust, axum' axum-plaintext

printf '| PHP#, native build | | | | |\n'

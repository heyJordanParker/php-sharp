#!/usr/bin/env bash
# Counts the instructions a request of Rust's axum retires, by benchmark/runtime.sh's method, so a PHP# request is judged
# against what the same plaintext test costs in Rust (#2451).
#
# Usage: benchmark/runtime/axum/count.sh
#
# The plaintext test: axum 0.8 answers `Hello, World!` as text/plain on one tokio worker thread, built --release in a
# Debian container (benchmark/runtime/axum/Dockerfile). Debian's valgrind runs it under cachegrind on one of the docker
# host's first-half CPUs, once answering 200 requests and once 10,200, each sent by oha on one connection from the
# second half. A request's count is the 10,200 run's total less the 200 run's, over 10,000, so start-up cancels out.
# The count is the median of 3 such pairs, and its spread is their range over the median, in percent. It prints:
#
#   axum instructions_per_request=<n> spread=<percent>%
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
name=axum-count-$$
trap 'docker rm -f "$name-run" >/dev/null 2>&1 || true; docker rmi "$name" "$name-oha" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

cpus=$(docker info --format '{{.NCPU}}')
if [ "$cpus" -lt 4 ]; then
    echo "The docker host has $cpus CPUs. count.sh needs 4 or more, to give the server and oha 2 each." >&2
    exit 1
fi
server_cpu=0
oha_cpus=$((cpus / 2))-$((cpus - 1))

case $(docker info --format '{{.Architecture}}') in
    x86_64) oha_asset=oha-linux-amd64 ;;
    *) oha_asset=oha-linux-arm64 ;;
esac
mkdir "$work/oha"
curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
chmod +x "$work/oha/oha"
printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$name-oha" -f - "$work/oha" >/dev/null
docker build -q -t "$name" "$here" >/dev/null

oha_on() {
    docker run --rm --cpuset-cpus "$oha_cpus" --network "container:$1" "$name-oha" /oha --no-tui "${@:2}" http://127.0.0.1:8080/
}
# The instructions axum retires under cachegrind on one CPU, answering $1 requests on one connection.
instructions() {
    local try
    docker create --name "$name-run" --cpuset-cpus "$server_cpu" "$name" \
        valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/tmp/cachegrind.out \
        axum-plaintext >/dev/null
    docker start "$name-run" >/dev/null
    for try in $(seq 1 300); do
        if oha_on "$name-run" -n 1 2>/dev/null | grep -q '\[200\]'; then
            break
        fi
        if [ "$try" = 300 ]; then
            echo "axum under valgrind never answered 200:" >&2
            docker logs "$name-run" >&2
            exit 1
        fi
    done
    oha_on "$name-run" -n "$(($1 - 1))" -c 1 --output-format json >"$work/run.json"
    docker kill --signal TERM "$name-run" >/dev/null
    docker wait "$name-run" >/dev/null
    docker cp "$name-run:/tmp/cachegrind.out" - | tar -xO | awk '/^summary:/ { print $2 }'
    docker rm "$name-run" >/dev/null
}

counts=()
for _ in 1 2 3; do
    started=$(instructions 200)
    served=$(instructions 10200)
    counts+=("$(((served - started) / 10000))")
done
printf '%s\n' "${counts[@]}" | sort -n |
    awk '{ v[NR] = $1 } END { printf "axum instructions_per_request=%d spread=%.2f%%\n", v[2], (v[3] - v[1]) * 100 / v[2] }'

#!/usr/bin/env bash
# Counts the CPU a PHP# request costs on a released image, so each release's count is comparable (#1515).
#
# Usage: benchmark/runtime.sh <image>, as `benchmark/runtime.sh ghcr.io/heyjordanparker/php-sharp:0.13.21`.
#
# The plaintext test: php-http, in <image>, serves benchmark/runtime/app/Web.sharp, which answers `Hello, World!`.
# The project requires the image's own release of heyjordanparker/php-sharp-composer, installed and built with that
# release's `sharp build` inside <image>-dev, which carries the same engine. One oha
# container on the server's network namespace warms it with 1,000 requests on one connection, then sends 100,000 on 64,
# in each of 3 rounds. A round's CPU a request is the server container's cgroup `usage_usec` after the 100,000 minus
# before, over the requests it served. The server takes the docker host's first half of CPUs and oha the second, so the
# load generator never takes CPU from the server it measures.
#
# CPU time moves with the docker host's state, about 10% between two runs of one image, more than a release changes it.
# So the compared count is the instructions a request retires, which no load moves (#2025). A container of <image> with
# Debian's valgrind runs php-http under cachegrind on one of the server's CPUs, once answering 200 requests and once
# 1,200, each sent by oha on one connection. A request's count is the 1,200 run's total less the 200 run's, over 1,000,
# so start-up cancels out. valgrind runs with --fair-sched=yes, which gives php-http's threads their turns in a fixed
# order: with its default scheduler, the timer wheel's and the worker threads' idle polling, the functions whose counts
# differed most between two runs of one build, followed the timing of the load generator and moved a count by up to 2%.
# The count is the median of 3 such pairs, each of 3,200 requests less 200, over 3,000, and
# its spread is the 3 counts' range over their median: a change counts only when it moves the median by more than that
# spread, as rustc-perf's significance threshold does (#2451). It prints that count and spread, then the medians of the
# 3 rounds:
#
#   runtime <image> instructions_per_request=<n> spread=<percent>% cpu_us_per_request=<median> requests_per_second=<median> peak_rss_bytes=<n>
#
# peak_rss_bytes is the server's memory: each php-http process's VmHWM, from /proc/<pid>/status after the 3 rounds' load, summed.
#
# A commit's own build is counted by `sharp-perf collect request`, which counts it inside the server.
set -euo pipefail

# The median of the counts it gets, then their range over that median in percent, on one line.
median_and_spread() {
    printf '%s\n' "$@" | sort -n | awk '{ v[NR] = $1 } END { printf "%d %.2f\n", v[2], (v[3] - v[1]) * 100 / v[2] }'
}

image=${1:?usage: benchmark/runtime.sh <image>}
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
server=runtime-$$
trap 'docker rm -f "$server" "$server-compile" "$server-valgrind" >/dev/null 2>&1 || true; docker rmi "$server-oha" "$server-valgrind" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

cpus=$(docker info --format '{{.NCPU}}')
if [ "$cpus" -lt 4 ]; then
    echo "The docker host has $cpus CPUs. benchmark/runtime.sh needs 4 or more, to give the server and oha 2 each." >&2
    exit 1
fi
server_cpus=0-$((cpus / 2 - 1))
oha_cpus=$((cpus / 2))-$((cpus - 1))

case $(docker info --format '{{.Architecture}}') in
    x86_64) oha_asset=oha-linux-amd64 ;;
    *) oha_asset=oha-linux-arm64 ;;
esac
mkdir "$work/oha"
curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
chmod +x "$work/oha/oha"
printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$server-oha" -f - "$work/oha" >/dev/null

# The project is copied into each container and never mounted, since a docker host in a VM may not share the folder.
docker create --name "$server-compile" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" sh -c "
    /usr/local/libexec/sharp/php-http run /tmp/composer.php /usr/local/libexec/sharp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version &&
    sharp build" >/dev/null
docker cp -q "$here/../sharp/mago/src/commands/composer.php" "$server-compile:/tmp/composer.php"
docker cp -q "$here/runtime/." "$server-compile:/app"
docker start -a "$server-compile" >&2
docker cp -q "$server-compile:/app/." "$work/project"
docker rm "$server-compile" >/dev/null

docker create --name "$server" --cpuset-cpus "$server_cpus" -w /app "$image" /usr/local/libexec/sharp/php-http /app/app/Web.sharp --listen 0.0.0.0:8080 >/dev/null
docker cp -q "$work/project/." "$server:/app"
docker start "$server" >/dev/null

oha_on() {
    docker run --rm --cpuset-cpus "$oha_cpus" --network "container:$1" "$server-oha" /oha --no-tui "${@:2}" http://127.0.0.1:8080/
}
oha() {
    oha_on "$server" "$@"
}
all_200() {
    # shellcheck disable=SC2016 # The program is PHP's, whose $run and $argv the shell must not expand.
    php -r '
        $run = json_decode(file_get_contents($argv[1]), true);
        $served = array_sum($run["statusCodeDistribution"]);
        if (($run["statusCodeDistribution"]["200"] ?? 0) !== $served) {
            fwrite(STDERR, "a request answered other than 200: " . json_encode($run["statusCodeDistribution"]) . "\n");
            exit(1);
        }
    ' "$1"
}
# The instructions php-http retires under cachegrind on one CPU, answering $1 requests on one connection.
instructions() {
    local try
    docker create --name "$server-valgrind" --cpuset-cpus "${server_cpus%%-*}" -w /app "$server-valgrind" \
        valgrind --tool=cachegrind --cache-sim=no --fair-sched=yes --cachegrind-out-file=/tmp/cachegrind.out \
        /usr/local/libexec/sharp/php-http /app/app/Web.sharp --listen 0.0.0.0:8080 >/dev/null
    docker cp -q "$work/project/." "$server-valgrind:/app"
    docker start "$server-valgrind" >/dev/null
    for try in $(seq 1 300); do
        if oha_on "$server-valgrind" -n 1 2>/dev/null | grep -q '\[200\]'; then
            break
        fi
        if [ "$try" = 300 ]; then
            echo "php-http under valgrind never answered 200:" >&2
            docker logs "$server-valgrind" >&2
            exit 1
        fi
    done
    oha_on "$server-valgrind" -n "$(($1 - 1))" -c 1 --output-format json >"$work/valgrind.json"
    all_200 "$work/valgrind.json"
    docker kill --signal TERM "$server-valgrind" >/dev/null
    docker wait "$server-valgrind" >/dev/null
    docker cp "$server-valgrind:/tmp/cachegrind.out" - | tar -xO | awk '/^summary:/ { print $2 }'
    docker rm "$server-valgrind" >/dev/null
}
cpu() {
    docker exec "$server" cat /sys/fs/cgroup/cpu.stat | awk '/usage_usec/ { print $2 }'
}
# The peak resident memory of the server's processes, in bytes: each php-http process's VmHWM, the high-water mark of its resident
# set since it started, summed.
peak_rss() {
    # shellcheck disable=SC2016 # The container's shell expands them.
    docker exec "$server" sh -c 'for process in /proc/[0-9]*; do if [ "$(cat "$process/comm")" = php-http ]; then cat "$process/status"; fi; done' |
        awk '/^VmHWM:/ { total += $2 * 1024 } END { printf "%d\n", total }'
}

for try in $(seq 1 100); do
    if oha -n 1 2>/dev/null | grep -q '\[200\]'; then
        break
    fi
    if [ "$try" = 100 ]; then
        echo "php-http never answered 200:" >&2
        docker logs "$server" >&2
        exit 1
    fi
done

rounds=()
for _ in 1 2 3; do
    oha -n 1000 -c 1 >/dev/null
    before=$(cpu)
    oha -n 100000 -c 64 --output-format json >"$work/round.json"
    after=$(cpu)
    all_200 "$work/round.json"
    # shellcheck disable=SC2016 # The program is PHP's, whose $run and $argv the shell must not expand.
    rounds+=("$(php -r '
        $run = json_decode(file_get_contents($argv[1]), true);
        printf("%.1f %.0f\n", ($argv[3] - $argv[2]) / array_sum($run["statusCodeDistribution"]), $run["summary"]["requestsPerSec"]);
    ' "$work/round.json" "$before" "$after")")
done
peak_rss_bytes=$(peak_rss)
docker rm -f "$server" >/dev/null

printf 'FROM %s\nRUN apt-get update -qq && apt-get install -y -qq --no-install-recommends valgrind >/dev/null\n' "$image" |
    docker build -q -t "$server-valgrind" - >/dev/null
counts=()
for _ in 1 2 3; do
    started=$(instructions 200)
    served=$(instructions 3200)
    counts+=("$(((served - started) / 3000))")
done
read -r count spread <<< "$(median_and_spread "${counts[@]}")"

# shellcheck disable=SC2016 # The program is PHP's, whose $rounds and $argv the shell must not expand.
printf '%s\n' "${rounds[@]}" | php -r '
    $rounds = array_map(fn ($line) => explode(" ", trim($line)), file("php://stdin", FILE_SKIP_EMPTY_LINES));
    $median = function (array $values) { sort($values); return $values[1]; };
    printf("runtime %s instructions_per_request=%d spread=%s%% cpu_us_per_request=%s requests_per_second=%s peak_rss_bytes=%d\n", $argv[1], $argv[2], $argv[3], $median(array_column($rounds, 0)), $median(array_column($rounds, 1)), $argv[4]);
' "$image" "$count" "$spread" "$peak_rss_bytes"

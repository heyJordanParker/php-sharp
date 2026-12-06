#!/usr/bin/env bash
# Counts the CPU a PHP# request costs on a released image, so each release's count is comparable (#1515).
#
# Usage: benchmark/runtime.sh <image>, as `benchmark/runtime.sh ghcr.io/heyjordanparker/php-sharp:0.13.21`.
#
# The plaintext test: php-http, in <image>, serves benchmark/runtime/Plaintext.sharp, which answers `Hello, World!`.
# The project requires the image's own release of heyjordanparker/php-sharp-composer and heyjordanparker/mago-sharp,
# installed and compiled with that release's `mago compile` inside <image>-dev, which carries the same engine. One oha
# container on the server's network namespace warms it with 1,000 requests on one connection, then sends 100,000 on 64,
# in each of 3 rounds. A round's CPU a request is the server container's cgroup `usage_usec` after the 100,000 minus
# before, over the requests it served. The server takes the docker host's first half of CPUs and oha the second, so the
# load generator never takes CPU from the server it measures. It prints the medians of the 3 rounds:
#
#   runtime <image> cpu_us_per_request=<median> requests_per_second=<median>
set -euo pipefail

image=${1:?usage: benchmark/runtime.sh <image>}
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
server=runtime-$$
trap 'docker rm -f "$server" "$server-compile" >/dev/null 2>&1 || true; docker rmi "$server-oha" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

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
docker create --name "$server-compile" -w /app "$image-dev" sh -c "
    php -r 'copy(\"https://getcomposer.org/download/latest-stable/composer.phar\", \"/tmp/composer.phar\");' &&
    php /tmp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version heyjordanparker/mago-sharp:$version &&
    vendor/bin/mago compile" >/dev/null
docker cp -q "$here/runtime/." "$server-compile:/app"
docker start -a "$server-compile" >&2
docker cp -q "$server-compile:/app/." "$work/project"
docker rm "$server-compile" >/dev/null

docker create --name "$server" --cpuset-cpus "$server_cpus" -w /app "$image" php-http /app/Plaintext.sharp --listen 0.0.0.0:8080 >/dev/null
docker cp -q "$work/project/." "$server:/app"
docker start "$server" >/dev/null

oha() {
    docker run --rm --cpuset-cpus "$oha_cpus" --network "container:$server" "$server-oha" /oha --no-tui "$@" http://127.0.0.1:8080/
}
cpu() {
    docker exec "$server" cat /sys/fs/cgroup/cpu.stat | awk '/usage_usec/ { print $2 }'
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
    # shellcheck disable=SC2016 # The program is PHP's, whose $run and $argv the shell must not expand.
    rounds+=("$(php -r '
        $run = json_decode(file_get_contents($argv[1]), true);
        $served = array_sum($run["statusCodeDistribution"]);
        if (($run["statusCodeDistribution"]["200"] ?? 0) !== $served) {
            fwrite(STDERR, "a request answered other than 200: " . json_encode($run["statusCodeDistribution"]) . "\n");
            exit(1);
        }
        printf("%.1f %.0f\n", ($argv[3] - $argv[2]) / $served, $run["summary"]["requestsPerSec"]);
    ' "$work/round.json" "$before" "$after")")
done

# shellcheck disable=SC2016 # The program is PHP's, whose $rounds and $argv the shell must not expand.
printf '%s\n' "${rounds[@]}" | php -r '
    $rounds = array_map(fn ($line) => explode(" ", trim($line)), file("php://stdin", FILE_SKIP_EMPTY_LINES));
    $median = function (array $values) { sort($values); return $values[1]; };
    printf("runtime %s cpu_us_per_request=%s requests_per_second=%s\n", $argv[1], $median(array_column($rounds, 0)), $median(array_column($rounds, 1)));
' "$image"

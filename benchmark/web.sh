#!/usr/bin/env bash
# Prints what a web request costs on a PHP# release's image beside the servers it is judged against, each loaded the
# same way on the same machine, then what benchmark/cli.sh's command-line programs cost beside their Rust twins.
#
# Usage: benchmark/web.sh <image>, as `benchmark/web.sh ghcr.io/heyjordanparker/php-sharp:0.24.194`.
#
# The plaintext app is benchmark/runtime/app/Web.sharp, served by <image>'s php-http, and benchmark/runtime/axum, served
# by Rust's axum, whose /db reads the Laravel app's SQLite rows with rusqlite. The Laravel app is Laravel 13.49.0 with Octane 2.28.0 and the files in benchmark/laravel/:
# /plaintext, /json, and /db, which reads one of 10,000 SQLite rows through Eloquent, with no middleware group. It is
# installed inside <image>-dev with the image's own release of heyjordanparker/php-sharp-composer and
# heyjordanparker/mago-sharp, compiled with that release's `sharp build`, then given Composer's authoritative class map
# and `artisan optimize`, into the local image php-sharp-laravel:<version>-<hash of this script and benchmark/laravel>,
# which a call builds only when docker lacks it. Every setup runs that one copy with opcache on and no preload:
#
#   php-fpm     PHP's official fpm image at <image>'s PHP version, pm static, one child a CPU, behind nginx:stable
#   FrankenPHP  FrankenPHP's official image at <image>'s PHP minor, with pcntl, as `artisan octane:frankenphp`
#   php-http    <image>'s php-http on benchmark/laravel/app/Front.sharp, which hands each request to Octane's worker
#
# Each server runs on the first half of the docker host's CPUs, and oha on the second. A page is warmed with
# `oha -z 1s -c 1`, then loaded with `oha -z 2s -c 64` in each of 3 rounds. CPU a request is the cgroup `usage_usec` of
# the server's containers after a round minus before, over the requests served. Memory is the proportional set size of
# every process in those containers, the largest seen while a further 2 seconds of load runs, so memory that processes
# share counts once. It prints the medians of the 3 rounds, as one Markdown table. CPU time moves little with what else
# the machine runs. Requests a second and p99 do, so compare them only between runs on a CI server. A command-line
# program's row holds benchmark/cli.sh's CPU time, its best of 5 runs, and its peak resident memory.
set -euo pipefail

image=${1:?usage: benchmark/web.sh <image>}
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
name=web-$$
containers=()
# Removes the started server's containers, the last started first, since it may join the first one's network.
stop() {
    local i
    for ((i = ${#containers[@]} - 1; i >= 0; i--)); do
        docker rm -f "${containers[i]}" >/dev/null
    done
    containers=()
}
cleanup() {
    stop 2>/dev/null || true
    docker rm -f "$name-compile" "$name-laravel" "$name-app" >/dev/null 2>&1 || true
    docker rmi "$name-oha" "$name-axum" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT

missing() {
    ! docker image inspect "$1" >/dev/null 2>&1
}

cpus=$(docker run --rm "$image" timeout 60 nproc)
if ((cpus < 4)); then
    echo "The docker host has $cpus CPUs. benchmark/web.sh needs 4 or more, to give the server and oha 2 each." >&2
    exit 1
fi
workers=$((cpus / 2))
server_cpus=0-$((workers - 1))
oha_cpus=$workers-$((cpus - 1))

case $(docker run --rm "$image" timeout 60 uname -m) in
    x86_64) oha_asset=oha-linux-amd64 ;;
    *) oha_asset=oha-linux-arm64 ;;
esac
mkdir "$work/oha"
curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
chmod +x "$work/oha/oha"
printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$name-oha" -f - "$work/oha" >/dev/null
docker build -q -t "$name-axum" "$here/runtime/axum" >/dev/null

composer="/usr/local/libexec/sharp/php-http run /tmp/composer.php /usr/local/libexec/sharp/composer.phar"

# The plaintext app, built by the image's own release.
docker create --name "$name-compile" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" timeout 240 sh -c "
    $composer require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version &&
    sharp build" >/dev/null
docker cp "$here/../sharp/mago/src/commands/composer.php" "$name-compile:/tmp/composer.php" >/dev/null
docker cp "$here/runtime/." "$name-compile:/app" >/dev/null
docker start -a "$name-compile" >&2
docker cp "$name-compile:/app/." "$work/plaintext" >/dev/null

# The Laravel app.
php_version=$(docker run --rm "$image" timeout 60 printenv PHP_VERSION)
files_hash=$(cd "$here" && { cat web.sh; find laravel -type f | LC_ALL=C sort | xargs cat; } | git hash-object --stdin)
app_image=php-sharp-laravel:$version-$files_hash
if missing "$app_image"; then
    docker create --name "$name-laravel" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" timeout 240 sh -c "
        $composer create-project --quiet --no-interaction --no-scripts laravel/laravel /tmp/app &&
        cp -R /tmp/laravel/. /tmp/app/ && cp -R /tmp/app/. /app/ && cp .env.example .env &&
        $composer config platform-check false &&
        $composer config allow-plugins.heyjordanparker/php-sharp-composer true &&
        $composer config allow-plugins.heyjordanparker/mago-sharp true &&
        $composer require --quiet --no-interaction --no-scripts laravel/framework:13.49.0 laravel/octane:2.28.0 \
            heyjordanparker/php-sharp-composer:$version heyjordanparker/mago-sharp:$version &&
        sed -i -e 's/^APP_ENV=.*/APP_ENV=production/' -e 's/^APP_DEBUG=.*/APP_DEBUG=false/' .env &&
        sharp run artisan package:discover --quiet &&
        sharp run artisan key:generate --quiet && touch database/database.sqlite && sharp run artisan migrate --quiet --force &&
        vendor/bin/sharp --threads 4 build && test -f .sharp/autoload.php &&
        $composer dump-autoload --quiet --classmap-authoritative --no-scripts &&
        sharp run artisan optimize --quiet &&
        chmod -R a+rwX storage bootstrap/cache database" >/dev/null
    docker cp "$here/../sharp/mago/src/commands/composer.php" "$name-laravel:/tmp/composer.php" >/dev/null
    docker cp "$here/laravel/." "$name-laravel:/tmp/laravel" >/dev/null
    docker start -a "$name-laravel" >&2
    docker commit "$name-laravel" "$app_image" >/dev/null
fi
# The app is copied into each container and never mounted, since a docker host in a VM may not share the folder.
docker create --name "$name-app" "$app_image" >/dev/null
docker cp "$name-app:/app/." "$work/laravel" >/dev/null

oha() {
    local path=$1
    shift
    docker run --rm --network "container:${containers[0]}" "$name-oha" timeout 60 taskset -c "$oha_cpus" /oha --no-tui \
        "$@" "http://127.0.0.1:8080$path"
}
cpu() {
    local container total=0
    for container in "${containers[@]}"; do
        total=$((total + $(docker exec "$container" timeout 10 cat /sys/fs/cgroup/cpu.stat |
            awk '/usage_usec/ { print $2 }')))
    done
    echo "$total"
}
# The proportional set size, in kB, of every process in the server's containers, the one that counts it left out.
pss() {
    local container
    for container in "${containers[@]}"; do
        # shellcheck disable=SC2016 # The container's shell expands them.
        docker exec "$container" timeout 10 sh -c '
            for process in /proc/[0-9]*; do
                if [ "${process#/proc/}" != $$ ] && [ "$(cat "$process/comm" 2>/dev/null)" != timeout ]; then
                    cat "$process/smaps_rollup"
                fi
            done'
    done | awk '/^Pss:/ { total += $2 } END { print total + 0 }'
}
median() {
    printf '%s\n' "$@" | sort -g | sed -n 2p
}
# Waits until the server named $1 answers 200 on $2.
ready() {
    local try container
    for try in $(seq 1 100); do
        if oha "$2" -n 1 2>/dev/null | grep -q '\[200\]'; then
            return
        fi
    done
    echo "$1 never answered 200:" >&2
    for container in "${containers[@]}"; do
        docker logs "$container" >&2
    done
    exit 1
}
# Loads the page named $2, at the path $3, of the started server named $1, and prints its row.
measure() {
    local before after served round used memory=0 load
    local cpu_us=() per_second=() p99=()
    oha "$3" -z 1s -c 1 >/dev/null
    for round in 1 2 3; do
        before=$(cpu)
        oha "$3" -z 2s -c 64 --output-format json >"$work/round.json"
        after=$(cpu)
        served=$(jq '[.statusCodeDistribution[]] | add' "$work/round.json")
        if [[ $(jq '.statusCodeDistribution["200"] // 0' "$work/round.json") != "$served" ]]; then
            echo "$1 answered other than 200 on $3 in round $round:" >&2
            jq -c .statusCodeDistribution "$work/round.json" >&2
            exit 1
        fi
        cpu_us+=("$(awk -v used="$((after - before))" -v served="$served" 'BEGIN { printf "%.2f", used / served }')")
        per_second+=("$(jq '.summary.requestsPerSec | round' "$work/round.json")")
        p99+=("$(jq '.latencyPercentiles.p99 * 1000' "$work/round.json" | awk '{ printf "%.2f", $1 }')")
    done
    oha "$3" -z 2s -c 64 >/dev/null &
    load=$!
    while kill -0 "$load" 2>/dev/null; do
        used=$(pss)
        if ((used > memory)); then
            memory=$used
        fi
    done
    wait "$load"
    printf '| %s | %s | %s µs a request | %s | %s | %s |\n' "$1" "$2" "$(median "${cpu_us[@]}")" "$(median "${per_second[@]}")" \
        "$(median "${p99[@]}")" "$(awk -v kb="$memory" 'BEGIN { printf "%.1f", kb / 1024 }')"
}
printf '\nA web request on %s, %s CPUs for each server.\n\n' "$image" "$workers"
printf '| Server | Page or program | CPU time | Requests a second | p99 ms | Memory MB |\n'
printf '| --- | --- | --- | --- | --- | --- |\n'

containers=("$name-axum")
docker create --name "$name-axum" "$name-axum" timeout 280 taskset -c "$server_cpus" axum-plaintext >/dev/null
docker cp "$work/laravel/database/database.sqlite" "$name-axum:/database.sqlite" >/dev/null
docker start "$name-axum" >/dev/null
ready 'Rust, axum' /
measure 'Rust, axum' 'plain text' /
measure 'Rust, axum' 'database' /db
stop

containers=("$name-plaintext")
docker create --name "$name-plaintext" -w /app "$image" timeout 280 taskset -c "$server_cpus" \
    /usr/local/libexec/sharp/php-http /app/app/Web.sharp --listen 0.0.0.0:8080 >/dev/null
docker cp "$work/plaintext/." "$name-plaintext:/app" >/dev/null
docker start "$name-plaintext" >/dev/null
ready 'PHP#, php-http' /
measure 'PHP#, php-http' 'plain text' /
stop

for setup in php-fpm FrankenPHP php-http; do
    case $setup in
        php-fpm)
            server=php-fpm
            printf '[www]\npm = static\npm.max_children = %s\n' "$workers" >"$work/fpm.conf"
            containers=("$name-fpm" "$name-nginx")
            docker create --name "$name-fpm" --cap-add SYS_PTRACE "docker.io/library/php:$php_version-fpm" timeout 280 taskset -c "$server_cpus" php-fpm >/dev/null
            docker cp "$work/fpm.conf" "$name-fpm:/usr/local/etc/php-fpm.d/zz-bench.conf" >/dev/null
            docker cp "$here/laravel/opcache.ini" "$name-fpm:/usr/local/etc/php/conf.d/opcache.ini" >/dev/null
            docker cp "$work/laravel/." "$name-fpm:/app" >/dev/null
            docker start "$name-fpm" >/dev/null
            docker create --name "$name-nginx" --cap-add SYS_PTRACE --network "container:$name-fpm" docker.io/library/nginx:stable \
                timeout 280 taskset -c "$server_cpus" nginx -g 'daemon off;' >/dev/null
            docker cp "$here/laravel/nginx.conf" "$name-nginx:/etc/nginx/conf.d/default.conf" >/dev/null
            docker cp "$work/laravel/." "$name-nginx:/app" >/dev/null
            docker start "$name-nginx" >/dev/null
            ;;
        FrankenPHP)
            server=FrankenPHP
            frankenphp_image=php-sharp-laravel-frankenphp:php${php_version%.*}
            if missing "$frankenphp_image"; then
                printf 'FROM docker.io/dunglas/frankenphp:php%s\nRUN install-php-extensions pcntl\n' "${php_version%.*}" |
                    docker build -q -t "$frankenphp_image" - >/dev/null
            fi
            containers=("$name-frankenphp")
            docker create --name "$name-frankenphp" -w /app "$frankenphp_image" timeout 280 taskset -c "$server_cpus" \
                php artisan octane:frankenphp --host=0.0.0.0 --port=8080 --workers="$workers" >/dev/null
            docker cp "$here/laravel/opcache.ini" "$name-frankenphp:/usr/local/etc/php/conf.d/opcache.ini" >/dev/null
            docker cp "$work/laravel/." "$name-frankenphp:/app" >/dev/null
            docker start "$name-frankenphp" >/dev/null
            ;;
        php-http)
            server='PHP#, php-http'
            containers=("$name-http")
            docker create --name "$name-http" -w /app "$image" timeout 280 taskset -c "$server_cpus" \
                /usr/local/libexec/sharp/php-http /app/app/Front.sharp --listen 0.0.0.0:8080 >/dev/null
            docker cp "$work/laravel/." "$name-http:/app" >/dev/null
            docker start "$name-http" >/dev/null
            ;;
    esac
    ready "$server" /plaintext
    measure "$server" 'Laravel, plain text' /plaintext
    measure "$server" 'Laravel, JSON' /json
    measure "$server" 'Laravel, database' /db
    stop
done

printf '| PHP#, native build | | | | | |\n'

"$here/cli.sh" "$image" >"$work/cli.txt"
awk '{
    for (field = 4; field <= NF; field++) {
        split($field, pair, "=")
        value[pair[1]] = pair[2]
    }
    row = "| %s | command line: %s | %s ms a run | | | %.1f |\n"
    printf row, "PHP#, php-http", $3, value["cpu_ms"], value["peak_rss_bytes"] / 1048576
    printf row, "Rust", $3, value["rust_cpu_ms"], value["rust_peak_rss_bytes"] / 1048576
}' "$work/cli.txt"

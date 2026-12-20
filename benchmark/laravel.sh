#!/usr/bin/env bash
# Counts the CPU a Laravel request costs on one of three servers: tuned php-fpm behind nginx, Laravel Octane on
# FrankenPHP, or Laravel Octane on php-http in a PHP# release's image (#1839).
#
# Usage: benchmark/laravel.sh <image> <setup>, as `benchmark/laravel.sh ghcr.io/heyjordanparker/php-sharp:0.13.36 fpm`.
#
# The app is Laravel 13.45.0 with Octane 2.26.0 and the files in benchmark/laravel/: /plaintext, /json, and /db, which
# reads one of 10,000 SQLite rows through Eloquent, with no middleware group. It is installed inside <image>-dev with
# the image's own release of heyjordanparker/php-sharp-composer and heyjordanparker/mago-sharp, compiled with that
# release's `sharp build`, then given Composer's authoritative class map and `artisan optimize`, into the local image
# php-sharp-laravel:<version>-<hash of benchmark/laravel's files>, which a call builds only when docker lacks it. The
# FrankenPHP and oha images are tagged by their pinned versions the same way. Every setup runs that one copy with
# opcache on and no preload, on one worker per CPU of its CPU set:
#
#   fpm         PHP's official fpm image at <image>'s PHP version, pm static, behind nginx:stable
#   frankenphp  FrankenPHP's official image at <image>'s PHP minor, with pcntl, as `artisan octane:frankenphp`
#   php-http    <image>'s php-http on benchmark/laravel/public/Front.sharp, which hands each request to Octane's worker
#
# The setup's containers take the docker host's first half of CPUs and oha the second, as benchmark/runtime.sh splits
# them. Each round warms with `oha -z 3s -c 1`, then runs `oha -z 10s -c 64`, and its CPU a request is the setup's
# containers' cgroup `usage_usec` after the timed run minus before, over the requests served. It prints the medians of
# 3 rounds, one line per route:
#
#   laravel <setup> <route> cpu_us_per_request=<median> requests_per_second=<median> p99_ms=<median>
set -euo pipefail

usage='usage: benchmark/laravel.sh <image> fpm|frankenphp|php-http'
image=${1:?$usage}
setup=${2:?$usage}
case $setup in
    fpm | frankenphp | php-http) ;;
    *) echo "$usage" >&2; exit 2 ;;
esac
version=${image##*:}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
name=laravel-$$
trap 'docker rm -f "$name-build" "$name-app" "$name-fpm" "$name-nginx" "$name-frankenphp" "$name-php-http" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

cpus=$(docker info --format '{{.NCPU}}')
if [ "$cpus" -lt 4 ]; then
    echo "The docker host has $cpus CPUs. benchmark/laravel.sh needs 4 or more, to give the server and oha 2 each." >&2
    exit 1
fi
workers=$((cpus / 2))
server_cpus=0-$((workers - 1))
oha_cpus=$workers-$((cpus - 1))

missing() {
    ! docker image inspect "$1" >/dev/null 2>&1
}

oha_image=php-sharp-laravel-oha:1.17.0
if missing "$oha_image"; then
    case $(docker info --format '{{.Architecture}}') in
        x86_64) oha_asset=oha-linux-amd64 ;;
        *) oha_asset=oha-linux-arm64 ;;
    esac
    mkdir "$work/oha"
    curl -sSfL -o "$work/oha/oha" "https://github.com/hatoo/oha/releases/download/v1.17.0/$oha_asset"
    chmod +x "$work/oha/oha"
    printf 'FROM debian:stable-slim\nCOPY oha /oha\n' | docker build -q -t "$oha_image" -f - "$work/oha" >/dev/null
fi

php_version=$(docker run --rm "$image" printenv PHP_VERSION)
composer="/usr/local/libexec/sharp/php-http run /tmp/composer.php /usr/local/libexec/sharp/composer.phar"

files_hash=$(cd "$here/laravel" && find . -type f | LC_ALL=C sort | xargs cat | git hash-object --stdin)
app_image=php-sharp-laravel:$version-$files_hash
if missing "$app_image"; then
    docker create --name "$name-build" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" sh -c "
        $composer create-project --quiet --no-interaction --no-scripts laravel/laravel /tmp/app &&
        cp -R /tmp/laravel/. /tmp/app/ && cp -R /tmp/app/. /app/ && cp .env.example .env &&
        $composer config platform-check false &&
        $composer config allow-plugins.heyjordanparker/php-sharp-composer true &&
        $composer config allow-plugins.heyjordanparker/mago-sharp true &&
        $composer require --quiet --no-interaction laravel/framework:13.45.0 laravel/octane:2.26.0 \
            heyjordanparker/php-sharp-composer:$version heyjordanparker/mago-sharp:$version &&
        sed -i -e 's/^APP_ENV=.*/APP_ENV=production/' -e 's/^APP_DEBUG=.*/APP_DEBUG=false/' .env &&
        sharp run artisan key:generate --quiet && touch database/database.sqlite && sharp run artisan migrate --quiet --force &&
        vendor/bin/sharp --threads 4 build &&
        $composer dump-autoload --quiet --classmap-authoritative &&
        sharp run artisan optimize --quiet &&
        chmod -R a+rwX storage bootstrap/cache database" >/dev/null
    docker cp -q "$here/../sharp/mago/src/commands/composer.php" "$name-build:/tmp/composer.php"
    docker cp -q "$here/laravel/." "$name-build:/tmp/laravel"
    docker start -a "$name-build" >&2
    docker commit "$name-build" "$app_image" >/dev/null
fi
# The app is copied into each container and never mounted, since a docker host in a VM may not share the folder.
docker create --name "$name-app" "$app_image" >/dev/null
docker cp -q "$name-app:/app/." "$work/app"

case $setup in
    fpm)
        printf '[www]\npm = static\npm.max_children = %s\n' "$workers" >"$work/fpm.conf"
        docker create --name "$name-fpm" --cpuset-cpus "$server_cpus" "php:$php_version-fpm" >/dev/null
        docker cp -q "$work/fpm.conf" "$name-fpm:/usr/local/etc/php-fpm.d/zz-bench.conf"
        docker cp -q "$here/laravel/opcache.ini" "$name-fpm:/usr/local/etc/php/conf.d/opcache.ini"
        docker cp -q "$work/app/." "$name-fpm:/app"
        docker start "$name-fpm" >/dev/null
        docker create --name "$name-nginx" --cpuset-cpus "$server_cpus" --network "container:$name-fpm" nginx:stable >/dev/null
        docker cp -q "$here/laravel/nginx.conf" "$name-nginx:/etc/nginx/conf.d/default.conf"
        docker cp -q "$work/app/." "$name-nginx:/app"
        docker start "$name-nginx" >/dev/null
        containers=("$name-fpm" "$name-nginx")
        ;;
    frankenphp)
        frankenphp_image=php-sharp-laravel-frankenphp:php${php_version%.*}
        if missing "$frankenphp_image"; then
            printf 'FROM dunglas/frankenphp:php%s\nRUN install-php-extensions pcntl\n' "${php_version%.*}" |
                docker build -q -t "$frankenphp_image" - >/dev/null
        fi
        docker create --name "$name-frankenphp" --cpuset-cpus "$server_cpus" -w /app "$frankenphp_image" \
            php artisan octane:frankenphp --host=0.0.0.0 --port=8080 --workers="$workers" >/dev/null
        docker cp -q "$here/laravel/opcache.ini" "$name-frankenphp:/usr/local/etc/php/conf.d/opcache.ini"
        docker cp -q "$work/app/." "$name-frankenphp:/app"
        docker start "$name-frankenphp" >/dev/null
        containers=("$name-frankenphp")
        ;;
    php-http)
        docker create --name "$name-php-http" --cpuset-cpus "$server_cpus" -w /app "$image" \
            /usr/local/libexec/sharp/php-http /app/public/Front.sharp --listen 0.0.0.0:8080 >/dev/null
        docker cp -q "$work/app/." "$name-php-http:/app"
        docker start "$name-php-http" >/dev/null
        containers=("$name-php-http")
        ;;
esac

oha() {
    local path=$1
    shift
    docker run --rm --cpuset-cpus "$oha_cpus" --network "container:${containers[0]}" "$oha_image" /oha --no-tui "$@" "http://127.0.0.1:8080$path"
}
cpu() {
    local total=0 container
    for container in "${containers[@]}"; do
        total=$((total + $(docker exec "$container" cat /sys/fs/cgroup/cpu.stat | awk '/usage_usec/ { print $2 }')))
    done
    echo "$total"
}

for try in $(seq 1 100); do
    if oha /plaintext -n 1 2>/dev/null | grep -q '\[200\]'; then
        break
    fi
    if [ "$try" = 100 ]; then
        echo "$setup never answered 200:" >&2
        for container in "${containers[@]}"; do
            docker logs "$container" >&2
        done
        exit 1
    fi
done

for route in plaintext json db; do
    rounds=()
    for _ in 1 2 3; do
        oha "/$route" -z 3s -c 1 >/dev/null
        before=$(cpu)
        oha "/$route" -z 10s -c 64 --output-format json >"$work/round.json"
        after=$(cpu)
        # shellcheck disable=SC2016 # The program is PHP's, whose $run and $argv the shell must not expand.
        rounds+=("$(php -r '
            $run = json_decode(file_get_contents($argv[1]), true);
            $served = array_sum($run["statusCodeDistribution"]);
            if (($run["statusCodeDistribution"]["200"] ?? 0) !== $served) {
                fwrite(STDERR, "a request answered other than 200: " . json_encode($run["statusCodeDistribution"]) . "\n");
                exit(1);
            }
            printf("%.1f %.0f %.2f\n", ($argv[3] - $argv[2]) / $served, $run["summary"]["requestsPerSec"], $run["latencyPercentiles"]["p99"] * 1000);
        ' "$work/round.json" "$before" "$after")")
    done
    # shellcheck disable=SC2016 # The program is PHP's, whose $rounds and $argv the shell must not expand.
    printf '%s\n' "${rounds[@]}" | php -r '
        $rounds = array_map(fn ($line) => explode(" ", trim($line)), file("php://stdin", FILE_SKIP_EMPTY_LINES));
        $median = function (array $values) { sort($values); return $values[1]; };
        printf("laravel %s %s cpu_us_per_request=%s requests_per_second=%s p99_ms=%s\n", $argv[1], $argv[2],
            $median(array_column($rounds, 0)), $median(array_column($rounds, 1)), $median(array_column($rounds, 2)));
    ' "$setup" "$route"
done

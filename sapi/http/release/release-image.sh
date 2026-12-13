#!/bin/sh
# Starts php-http of the release image it runs in, STARTS times on the CPUs its second argument names, as the images'
# users start it, over an app of SERVICES services, and serves REQUESTS requests from each start. The app installs the
# release's Composer package, so mago compiles it with the library code of that release's engine. The starts run with
# the opcache settings of a production host that keeps opcache's file cache.
set -eu

version=$1
cpus=${2:-0-2}
services=${SERVICES:-1000}
starts=${STARTS:-10}
requests=${REQUESTS:-10}
port=8099

work=$(mktemp -d)
cp "$(dirname "$0")/linked-app.php" "$work/"
cd "$work"
for package in php-sharp-composer mago-sharp; do
    curl -fsSL "https://codeload.github.com/heyJordanParker/$package/zip/refs/tags/v$version" -o "$package.zip"
    # shellcheck disable=SC2016 # PHP reads its own variables.
    php -r '$zip = new ZipArchive(); $zip->open($argv[1] . ".zip"); $zip->extractTo("."); $zip->close();' "$package"
    mv "$package"-* "packages-$package"
done
cat > composer.json <<JSON
{
    "repositories": [
        {
            "type": "path",
            "url": "packages-php-sharp-composer",
            "options": {"symlink": false, "versions": {"heyjordanparker/php-sharp-composer": "$version"}}
        },
        {
            "type": "path",
            "url": "packages-mago-sharp",
            "options": {"symlink": false, "versions": {"heyjordanparker/mago-sharp": "$version"}}
        }
    ],
    "require": {"heyjordanparker/php-sharp-composer": "$version", "heyjordanparker/mago-sharp": "$version"},
    "autoload": {"psr-4": {"App\\\\": "app/"}},
    "config": {"allow-plugins": {"heyjordanparker/php-sharp-composer": true}}
}
JSON
printf '[source]\npaths = ["app"]\nincludes = ["vendor"]\n' > mago.toml
composer install --no-interaction --no-progress
php linked-app.php app "$services"
vendor/bin/mago --no-version-check --colors never compile | tail -2

mkdir -p "$work/ini" "$work/opcache"
cat > "$work/ini/opcache.ini" <<INI
opcache.enable_cli=1
opcache.file_cache=$work/opcache
opcache.file_cache_only=0
opcache.jit=disable
opcache.optimization_level=0x7FFEBFFF
INI
export PHP_INI_SCAN_DIR="$(php -r 'echo PHP_CONFIG_FILE_SCAN_DIR;'):$work/ini"

php --ini
php -r 'echo "opcache.file_cache=", var_export(ini_get("opcache.file_cache"), true), "\n";'

echo "php $(php -r 'echo PHP_VERSION;') $(php -r 'echo PHP_ZTS ? "ZTS" : "NTS";') $(uname -m), $(taskset -c "$cpus" nproc) CPUs"
status=0
start=1
while [ "$start" -le "$starts" ]; do
    taskset -c "$cpus" php-http app/Index.sharp --listen "127.0.0.1:$port" > out 2>&1 &
    pid=$!
    waited=0
    until grep -q 'Now listening' out || ! kill -0 "$pid" 2> /dev/null || [ "$waited" -ge 240 ]; do
        waited=$((waited + 1))
        php -r 'usleep(500000);'
    done
    request=1
    served=0
    while [ "$request" -le "$requests" ] && kill -0 "$pid" 2> /dev/null; do
        if [ "$(curl -s "http://127.0.0.1:$port/")" = "$services" ]; then
            served=$((served + 1))
        fi
        request=$((request + 1))
    done
    if kill -0 "$pid" 2> /dev/null; then
        kill "$pid"
        wait "$pid" || true
        echo "start $start: served $served/$requests, $(find "$work/opcache-$start" -type f | wc -l) files in the file cache"
    else
        code=0
        wait "$pid" || code=$?
        echo "start $start: php-http exited $code after $served/$requests requests: $(head -c 300 out)"
    fi
    if [ "$served" -ne "$requests" ]; then
        status=1
    fi
    start=$((start + 1))
done
exit "$status"

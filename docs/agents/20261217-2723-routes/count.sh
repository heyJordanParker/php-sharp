#!/usr/bin/env bash
# One callgrind count of a request to benchmark/runtime/routes.php's front controller of <routes> routes, in the
# sharp/docker image: <warm> requests, a dump, <n> requests, a dump, and the second dump's instructions over <n>, as
# benchmark/runtime.sh --built counts, in one run of few requests so it ends within 5 minutes. Keeps the second dump at
# <out>. Usage: count.sh <install> <mago> <oha> <routes> <warm> <n> <out>
set -euo pipefail
install=$1 mago=$2 oha=$3 routes=$4 warm=$5 n=$6 out=$7
here=/src/benchmark
work=$(mktemp -d)
mkdir "$work/app"
cp "$here/runtime/composer.json" "$work"
cp "$here/runtime/app/Module.sharp" "$work/app"
php "${GENERATOR:-$here/runtime/routes.php}" "$work/app" "$routes"
url=http://127.0.0.1:8080/r$((routes - 1))/7
(
    cd "$work"
    composer config --json repositories.library "{\"type\":\"path\",\"url\":\"$here/../sharp/composer\",\"options\":{\"symlink\":false}}"
    composer require --quiet --no-interaction heyjordanparker/php-sharp-composer:@dev
    "$mago" --no-version-check --threads 2 compile >/dev/null 2>&1
)
taskset -c 0 valgrind --tool=callgrind --fair-sched=yes --separate-callers=12 --callgrind-out-file="$work/callgrind.out" \
    "$install/bin/php-http" "$work/app/Web.sharp" --listen 127.0.0.1:8080 >"$work/php-http.log" 2>&1 &
server=$!
until taskset -c 1 "$oha" --no-tui -n 1 "$url" 2>/dev/null | grep -q '\[200\]'; do
    kill -0 "$server" 2>/dev/null || { cat "$work/php-http.log" >&2; exit 1; }
done
taskset -c 1 "$oha" --no-tui -n "$warm" -c 1 "$url" >/dev/null
callgrind_control --dump "$server" >/dev/null
taskset -c 1 "$oha" --no-tui -n "$n" -c 1 "$url" | grep -E '\[[0-9]+\]'
callgrind_control --dump "$server" >/dev/null
kill -TERM "$server"
wait "$server" || true
cp "$work/callgrind.out.2" "$out"
awk -v n="$n" '
    /^c?fn=/ { id = $0; sub(/^c?fn=/, "", id); name = id; sub(/ .*/, "", id); sub(/^[^ ]* ?/, "", name)
        if (name != "") names[id] = name; if ($0 ~ /^fn=/) current = id; next }
    /^calls=/ { callee = 1; next }
    /^[0-9+*-]/ { if (callee) { callee = 0 } else { cost[current] += $2 }; next }
    END { for (id in cost) if (names[id] !~ /Context>::park_internal/) sum += cost[id]; printf "routes='"$routes"' instructions_per_request=%d\n", sum / n }
' "$out"

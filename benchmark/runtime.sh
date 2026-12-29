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
# With --built, the same count comes from the engine a run just built, in place of a release's image, so a commit's
# change to what a request costs is counted when it merges (#2505): `benchmark/runtime.sh --built <install> <sharp> <oha>
# [--baseline <file>] [--write <file>]`, inside the sharp/docker image, which carries valgrind, Composer and PHP. <install>
# is the engine's install folder, whose bin/php-http it serves with, <sharp> the sharp that compiles the project,
# which requires this checkout's sharp/composer as a path repository, and <oha> the load generator's binary. php-http
# runs under callgrind on the first CPU and oha on the second, at full speed on one connection. A run answers 200
# requests, dumps callgrind's counts, answers 3,000 more and dumps again, and a count is the second dump's instructions
# over 3,000, so start-up and compile are in the first dump and cancel exactly, where a run's total less another run's
# left their run-to-run difference in the count. The count adds every process php-http runs, since its first process
# starts the worker that serves, and valgrind follows a child only when told to. It is valid only when those processes
# served exactly 3,000 requests, and else the run exits 1 with the request-count error. The second dump leaves out the functions a worker runs inside tokio's
# `park_internal`, its wait for the next request, which happens only when the request has not yet arrived: with the wait
# a build's counts ranged 1.14% (#2451). The count is the median of 3 such runs. The
# engine is the debug one the suites run on, so the count is that engine's own and no release image's. It prints
#
#   runtime built instructions_per_request=<n> spread=<percent>% platform=<cpu model>
#
# and, with --write, writes `commit`, `instructions_per_request`, `platform` and `rises` as JSON, as benchmark/speed.php
# does. With --baseline it prints the count the baseline file holds and the commit that counted it, and prints a rise to
# standard error and into `rises` when the count passes REQUEST_GROWTH times it, on whatever processor the baseline
# counted: 36 runs on 7 processors counted within 0.5% of each other. Eleven counts of one engine on one machine ranged from
# 834,864 to 840,897, 0.72% of their mean, and the bar is twice that move, as benchmark/speed.php's are.
#
# With --routes <n>, it serves benchmark/runtime/routes.php's front controller of <n> routes in place of Web.sharp,
# and each request reaches the last route, so `--routes 1040` against `--routes 1` counts what a large route table
# costs a request (#2723).
set -euo pipefail

REQUEST_GROWTH=1.015

# The median of the counts it gets, then their range over that median in percent, on one line.
median_and_spread() {
    printf '%s\n' "$@" | sort -n | awk '{ v[NR] = $1 } END { printf "%d %.2f\n", v[2], (v[3] - v[1]) * 100 / v[2] }'
}

if [ "${1:-}" = --built ]; then
    shift
    usage='usage: benchmark/runtime.sh --built <install> <sharp> <oha> [--routes <n>] [--baseline <file>] [--write <file>]'
    install=${1:?$usage}
    sharp=${2:?$usage}
    oha=${3:?$usage}
    shift 3
    baseline=
    write=
    routes=
    while [ $# -gt 0 ]; do
        case $1 in
            --routes) routes=${2:?$usage}; shift 2 ;;
            --baseline) baseline=${2:?$usage}; shift 2 ;;
            --write) write=${2:?$usage}; shift 2 ;;
            *) echo "$usage" >&2; exit 2 ;;
        esac
    done
    here=$(cd "$(dirname "$0")" && pwd)
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    platform=$(awk -F': ' '/^model name/ { print $2; exit }' /proc/cpuinfo)
    platform=${platform:-$(uname -m)}
    commit=${GITHUB_SHA:-$(git -C "$here" rev-parse HEAD)}

    mkdir "$work/app"
    cp "$here/runtime/composer.json" "$work"
    cp "$here/runtime/app/Module.sharp" "$work/app"
    front=app/Web.sharp
    url=http://127.0.0.1:8080/
    if [ -n "$routes" ]; then
        php "$here/runtime/routes.php" "$work/app" "$routes"
        url=http://127.0.0.1:8080/r$((routes - 1))/7
    else
        cp "$here/runtime/app/Web.sharp" "$work/app"
    fi
    (
        cd "$work"
        composer config --json repositories.library "{\"type\":\"path\",\"url\":\"$here/../sharp/composer\",\"options\":{\"symlink\":false}}"
        composer require --quiet --no-interaction heyjordanparker/php-sharp-composer:@dev
        "$sharp" --no-version-check build >&2
    )
    # The instructions a request retires, from every process php-http runs under callgrind on the first CPU: 200 requests
    # on one connection start it, callgrind_control dumps the counts of every callgrind run, 3,000 more requests follow,
    # and a second dump holds only what those 3,000 cost, so start-up and compile, which differ between runs, are in the
    # first dump. --trace-children=yes follows php-http's first process into the worker that serves, and %p gives each
    # process its own file, which each run keeps in a folder of its own. The second dump counts every function but those
    # a worker runs inside `park_internal`, tokio's wait for the next request, which --separate-callers names by their
    # callers: whether the next request has arrived when a worker finishes one decides whether it waits, and the wait costs
    # about 3,400 instructions where a request costs 37,000. callgrind numbers a function within one file, so the program
    # keys each by its file. The count is valid only when the processes served the requests: their second dumps call
    # `sapi_activate`, which libphp exports and the engine runs once for each request, 3,000 times, as the calls into the
    # function itself, and never into its recursion levels, which --separate-callers names `sapi_activate'2'...`, where a
    # caller with no name, as in the debug engine's stripped php-http, is an address, which has no digits alone. A count of a supervisor's idle wakes, which
    # the first process counts when the worker is not followed, is 0 or 1 instructions a request and fails here.
    instructions() {
        local server run="$work/callgrind.$1" dumps
        mkdir "$run"
        taskset -c 0 valgrind --tool=callgrind --trace-children=yes --fair-sched=yes --separate-callers=12 \
            --callgrind-out-file="$run/callgrind.out.%p" \
            "$install/bin/php-http" "$work/$front" --listen 127.0.0.1:8080 >"$work/php-http.log" 2>&1 &
        server=$!
        # Waits only while nothing listens. A server that answers anything but 200, as one whose sharp was built for
        # another engine answers 500, never will, so it ends the count with the server's own words.
        until answer=$(taskset -c 1 "$oha" --no-tui -n 1 "$url" 2>"$work/oha.err") && grep -q '\[200\]' <<< "$answer"; do
            if grep -qE '\[[0-9]{3}\]' <<< "$answer" || ! kill -0 "$server" 2>/dev/null; then
                echo "php-http under valgrind didn't answer 200:" >&2
                grep -v '^==' "$work/php-http.log" >&2 || true
                printf '%s\n' "$answer" >&2
                cat "$work/oha.err" >&2
                kill -KILL "$server" 2>/dev/null || true
                exit 1
            fi
        done
        taskset -c 1 "$oha" --no-tui -n 199 -c 1 "$url" >/dev/null
        callgrind_control --dump >/dev/null
        taskset -c 1 "$oha" --no-tui -n 3000 -c 1 --output-format json "$url" >"$work/oha.json"
        callgrind_control --dump >/dev/null
        # shellcheck disable=SC2016 # The program is PHP's, whose variables the shell must not expand.
        php -r '
            $run = json_decode(file_get_contents($argv[1]), true);
            $served = array_sum($run["statusCodeDistribution"]);
            if (($run["statusCodeDistribution"]["200"] ?? 0) !== $served) {
                fwrite(STDERR, "a request answered other than 200: " . json_encode($run["statusCodeDistribution"]) . "\n");
                exit(1);
            }
        ' "$work/oha.json"
        kill -TERM "$server"
        wait "$server" || true
        shopt -s nullglob
        dumps=("$run"/callgrind.out.*.2)
        shopt -u nullglob
        awk '
            FNR == 1 { current = "" }
            /^c?fn=/ {
                id = $0; sub(/^c?fn=/, "", id); name = id; sub(/ .*/, "", id); sub(/^[^ ]* ?/, "", name)
                if (name != "") names[FILENAME, id] = name
                if ($0 ~ /^fn=/) current = id
                else callee = FILENAME SUBSEP id
                next
            }
            /^calls=/ {
                inside = 1
                if (names[callee] ~ /^sapi_activate($|\047)/ && names[callee] !~ /^sapi_activate\047[0-9]+($|\047)/) { served += substr($1, 7); started[FILENAME] += substr($1, 7) }
                next
            }
            /^[0-9+*-]/ { if (inside) { inside = 0 } else { cost[FILENAME, current] += $2 }; next }
            END {
                for (key in cost) {
                    split(key, parts, SUBSEP)
                    if (names[key] !~ /Context>::park_internal/) { sum += cost[key]; of[parts[1]] += cost[key] }
                }
                for (file in of) printf "%s: %d instructions, %d requests\n", file, of[file], started[file] > "/dev/stderr"
                if (served != 3000) {
                    printf "valgrind counted %d of 3,000 requests: it follows none of the processes that serve them.\n", served > "/dev/stderr"
                    exit 1
                }
                printf "%d\n", sum / 3000
            }
        ' /dev/null "${dumps[@]}"
    }
    counts=()
    for round in 1 2 3; do
        counts+=("$(instructions "$round")")
    done
    read -r count spread <<< "$(median_and_spread "${counts[@]}")"

    # shellcheck disable=SC2016 # The program is PHP's, whose variables the shell must not expand.
    php -r '
        [, $count, $spread, $platform, $commit, $baseline, $write, $growth] = $argv;
        $count = (int) $count;
        $rises = [];
        if ($baseline !== "") {
            $before = json_decode(file_get_contents($baseline), true, flags: JSON_THROW_ON_ERROR);
            printf("The commit before, %s, counted %s instructions a request on %s.\n", $before["commit"],
                number_format($before["instructions_per_request"]), $before["platform"]);
            if ($count > (float) $growth * $before["instructions_per_request"]) {
                $rises[] = sprintf("A request retires %s instructions, %.3f times the %s of %s.", number_format($count),
                    $count / $before["instructions_per_request"], number_format($before["instructions_per_request"]),
                    $before["commit"]);
            }
        }
        printf("runtime built instructions_per_request=%d spread=%s%% platform=%s\n", $count, $spread, $platform);
        foreach ($rises as $rise) {
            fwrite(STDERR, $rise . "\n");
        }
        if ($write !== "") {
            file_put_contents($write, json_encode(["commit" => $commit, "instructions_per_request" => $count,
                "platform" => $platform, "rises" => $rises], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
        }
    ' "$count" "$spread" "$platform" "$commit" "$baseline" "$write" "$REQUEST_GROWTH"
    exit 0
fi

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
        sh -c 'mkdir /tmp/cachegrind && exec "$@"' sh \
        valgrind --tool=cachegrind --cache-sim=no --trace-children=yes --fair-sched=yes \
        --cachegrind-out-file=/tmp/cachegrind/cachegrind.out.%p \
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
    docker cp "$server-valgrind:/tmp/cachegrind" - | tar -xO | awk '/^summary:/ { sum += $2 } END { print sum }'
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

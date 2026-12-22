#!/usr/bin/env bash
# Counts what a PHP# command-line program costs beside the same program in Rust, so every command-line speed change has
# one number to chase (#th_jkri5mz6emj5).
#
# Usage: benchmark/cli.sh <image>, as `benchmark/cli.sh ghcr.io/heyjordanparker/php-sharp:0.24.108`.
#
# The programs are benchmark/cli/<name>: `hello` is startup, `fib` is fib(30), calls and arithmetic, and `words` counts
# the 2.4M words of a file the script generates from a fixed seed, files, strings, lists and maps. Each is a PHP# console
# project beside its Rust twin in rust/. The PHP# project is built once, with the image's own release of
# heyjordanparker/php-sharp-composer and `sharp build`, then run with php-http, so a count holds startup and the work and
# no compile. The twin is built with `cargo build --release`. A program whose output differs from its twin's stops the
# run.
#
# The compared count is the instructions a run retires, which no load moves, as benchmark/runtime.sh counts a request: the
# median of 3 cachegrind runs, whose spread is their range over that median. CPU time is the best of 5 runs, peak memory
# is GNU time's maximum resident set, install_bytes is php-http plus the built project, and rust_binary_bytes is the
# twin's binary. None of those is compared. It prints one line a program:
#
#   cli <image> <program> instructions=<n> spread=<percent>% cpu_ms=<best> peak_rss_bytes=<n> install_bytes=<n> rust_instructions=<n> rust_cpu_ms=<best> rust_peak_rss_bytes=<n> rust_binary_bytes=<n>
#
# With --built, the same counts come from the engine a run just built: `benchmark/cli.sh --built <install> <sharp> <twins>
# [--baseline <file>] [--write <file>]`, inside the sharp/docker image. <install> is the engine's install folder, <sharp>
# the sharp that compiles the projects against this checkout's sharp/composer, and <twins> the folder that holds the
# twins' release binaries. The image column reads `built`. With --write it writes `commit`, `platform`, `programs` and
# `rises` as JSON. With --baseline it prints a rise to standard error and into `rises` for each program whose PHP# count
# passes the baseline's by more than the larger of the two spreads, both in percent to 2 decimals, counted on the same
# CPU model: two runs of one build differ by a few thousand instructions in 4 billion.
set -euo pipefail

programs=(hello fib words)

# The words file, the same bytes on every machine: 200,000 lines of 12 words from 20,000, drawn by the Park-Miller
# generator, whose products a double holds exactly.
words_file() {
    awk 'BEGIN {
        x = 1
        for (line = 0; line < 200000; line++) {
            for (word = 0; word < 12; word++) {
                x = (x * 16807) % 2147483647
                printf "%sw%d", word ? " " : "", x % 20000
            }
            printf "\n"
        }
    }'
}

# The instructions "$@" retires: the median of 3 cachegrind runs, then their spread in percent.
instructions() {
    local counts=() out
    out=$(mktemp)
    for _ in 1 2 3; do
        valgrind -q --tool=cachegrind --cache-sim=no --fair-sched=yes --cachegrind-out-file="$out" "$@" >/dev/null
        counts+=("$(awk '/^summary:/ { print $2 }' "$out")")
    done
    rm "$out"
    printf '%s\n' "${counts[@]}" | sort -n | awk '{ v[NR] = $1 } END { printf "%d %.2f\n", v[2], (v[3] - v[1]) * 100 / v[2] }'
}

# The CPU time "$@" takes in milliseconds, user and system, the best of 5 runs, from bash's own count of its children.
cpu_ms() {
    for _ in 1 2 3 4 5; do
        (
            "$@" >/dev/null
            times
        ) | tail -1
    done | awk '{ split($1, u, /[ms]/); split($2, s, /[ms]/); print (u[1] + s[1]) * 60000 + (u[2] + s[2]) * 1000 }' |
        sort -n | head -1
}

peak_rss_bytes() {
    local out
    out=$(mktemp)
    /usr/bin/time -o "$out" -f %M "$@" >/dev/null
    awk '{ printf "%d\n", $1 * 1024 }' "$out"
    rm "$out"
}

# Prints a program's line but its `cli <image> <program>`: measure <php-http> <project> <twin> [<argument>...]
measure() {
    local engine=$1 project=$2 twin=$3
    shift 3
    local php_run=("$engine" run "$project/app/Commands.sharp" "$@") twin_run=("$twin" "$@") output expected
    cd "$project"
    output=$("${php_run[@]}")
    expected=$("${twin_run[@]}")
    if [ "$output" != "$expected" ]; then
        printf 'The PHP# program printed:\n%s\nIts Rust twin printed:\n%s\n' "$output" "$expected" >&2
        return 1
    fi
    local count spread rust_count
    read -r count spread <<< "$(instructions "${php_run[@]}")"
    read -r rust_count _ <<< "$(instructions "${twin_run[@]}")"
    echo "instructions=$count spread=$spread% cpu_ms=$(cpu_ms "${php_run[@]}") peak_rss_bytes=$(peak_rss_bytes "${php_run[@]}")" \
        "install_bytes=$(($(du -sbL "$project" | cut -f1) + $(stat -Lc %s "$engine")))" \
        "rust_instructions=$rust_count rust_cpu_ms=$(cpu_ms "${twin_run[@]}") rust_peak_rss_bytes=$(peak_rss_bytes "${twin_run[@]}")" \
        "rust_binary_bytes=$(stat -Lc %s "$twin")"
}

if [ "${1:-}" = measure ]; then
    shift
    measure "$@"
    exit
fi

here=$(cd "$(dirname "$0")" && pwd)

if [ "${1:-}" = --built ]; then
    shift
    usage='usage: benchmark/cli.sh --built <install> <sharp> <twins> [--baseline <file>] [--write <file>]'
    install=${1:?$usage}
    sharp=${2:?$usage}
    twins=${3:?$usage}
    shift 3
    baseline=
    write=
    while [ $# -gt 0 ]; do
        case $1 in
            --baseline) baseline=${2:?$usage}; shift 2 ;;
            --write) write=${2:?$usage}; shift 2 ;;
            *) echo "$usage" >&2; exit 2 ;;
        esac
    done
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    platform=$(awk -F': ' '/^model name/ { print $2; exit }' /proc/cpuinfo)
    platform=${platform:-$(uname -m)}
    commit=${GITHUB_SHA:-$(git -C "$here" rev-parse HEAD)}
    words_file >"$work/words.txt"

    lines=()
    for program in "${programs[@]}"; do
        cp -R "$here/cli/$program" "$work/$program"
        (
            cd "$work/$program"
            composer config --json repositories.library "{\"type\":\"path\",\"url\":\"$here/../sharp/composer\",\"options\":{\"symlink\":false}}"
            composer require --quiet --no-interaction heyjordanparker/php-sharp-composer:@dev
            "$sharp" --no-version-check build >&2
            rm -r rust
        )
        arguments=()
        if [ "$program" = words ]; then
            arguments=("$work/words.txt")
        fi
        line=$(measure "$install/bin/php-http" "$work/$program" "$twins/$program" "${arguments[@]}")
        echo "cli built $program $line platform=$platform"
        lines+=("$program $line")
    done

    # shellcheck disable=SC2016 # The program is PHP's, whose variables the shell must not expand.
    printf '%s\n' "${lines[@]}" | php -r '
        [, $platform, $commit, $baseline, $write] = $argv;
        $programs = [];
        foreach (file("php://stdin", FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES) as $line) {
            $fields = explode(" ", $line);
            $program = array_shift($fields);
            foreach ($fields as $field) {
                [$name, $value] = explode("=", $field);
                $programs[$program][$name] = (float) $value;
            }
        }
        $rises = [];
        if ($baseline !== "") {
            $before = json_decode(file_get_contents($baseline), true, flags: JSON_THROW_ON_ERROR);
            printf("The baseline is commit %s on %s.\n", $before["commit"], $before["platform"]);
            if ($before["platform"] !== $platform) {
                printf("This run on %s compares none.\n", $platform);
            } else {
                foreach ($programs as $program => $now) {
                    $then = $before["programs"][$program];
                    if (round(($now["instructions"] / $then["instructions"] - 1) * 100, 2) > max($now["spread"], $then["spread"])) {
                        $rises[] = sprintf("The command-line program %s retires %s instructions, %.4f times the %s of %s.",
                            $program, number_format($now["instructions"]), $now["instructions"] / $then["instructions"],
                            number_format($then["instructions"]), $before["commit"]);
                    }
                }
            }
        }
        foreach ($rises as $rise) {
            fwrite(STDERR, $rise . "\n");
        }
        if ($write !== "") {
            file_put_contents($write, json_encode(["commit" => $commit, "platform" => $platform, "programs" => $programs,
                "rises" => $rises], JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n");
        }
    ' "$platform" "$commit" "$baseline" "$write"
    exit 0
fi

image=${1:?usage: benchmark/cli.sh <image>}
version=${image##*:}
work=$(mktemp -d)
run=cli-$$
trap 'docker rm -f "$run" >/dev/null 2>&1 || true; docker rmi "$run-measure" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

rust=$(awk -F'"' '/^channel/ { print $2 }' "$here/../rust-toolchain.toml")
printf 'FROM %s\nRUN apt-get update -qq && apt-get install -y -qq --no-install-recommends valgrind time >/dev/null\n' "$image" |
    docker build -q -t "$run-measure" - >/dev/null
words_file >"$work/words.txt"

for program in "${programs[@]}"; do
    # The project is copied into each container and never mounted, since a docker host in a VM may not share the folder.
    docker create --name "$run" -w /app "rust:$rust-slim-trixie" cargo build --quiet --release --locked --target-dir /target >/dev/null
    docker cp -q "$here/cli/$program/rust/." "$run:/app"
    docker start -a "$run" >&2
    docker cp -q "$run:/target/release/$program" "$work/$program-twin"
    docker rm "$run" >/dev/null

    docker create --name "$run" -w /app --env COMPOSER_ALLOW_SUPERUSER=1 "$image-dev" sh -c "
        /usr/local/libexec/sharp/php-http run /tmp/composer.php /usr/local/libexec/sharp/composer.phar require --quiet --no-interaction heyjordanparker/php-sharp-composer:$version &&
        sharp build" >/dev/null
    docker cp -q "$here/../sharp/mago/src/commands/composer.php" "$run:/tmp/composer.php"
    docker cp -q "$here/cli/$program/composer.json" "$run:/app"
    docker cp -q "$here/cli/$program/app" "$run:/app"
    docker start -a "$run" >&2
    docker cp -q "$run:/app/." "$work/$program"
    docker rm "$run" >/dev/null

    arguments=()
    if [ "$program" = words ]; then
        arguments=(/words.txt)
    fi
    docker create --name "$run" "$run-measure" bash /cli.sh measure /usr/local/libexec/sharp/php-http /app /twin "${arguments[@]}" >/dev/null
    docker cp -q "$here/cli.sh" "$run:/cli.sh"
    docker cp -q "$work/words.txt" "$run:/words.txt"
    docker cp -q "$work/$program-twin" "$run:/twin"
    docker cp -q "$work/$program/." "$run:/app"
    line=$(timeout 280 docker start -a "$run")
    docker rm "$run" >/dev/null
    echo "cli $image $program $line"
done

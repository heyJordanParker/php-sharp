#!/bin/bash
# Measures how many Z3 steps one thread spends in a processor second of its checks, on the machine it runs on: every
# small law project forms.py writes is built by the sharp $1, with the standard library's declarations in $2, in the
# folder $3, once on any core and once on the efficiency cores alone. Its output is the machine, then each run's rate.
set -u
sharp=$1 declarations=$2 work=$3
python3 "$(dirname "$0")/forms.py" "$work/forms" > /dev/null
echo "runner ${RUNNER_NAME:-none}, started $(date -u +%H:%M:%S)"
echo "chip $(sysctl -n machdep.cpu.brand_string)"
echo "cpus $(sysctl -n hw.ncpu) performance $(sysctl -n hw.perflevel0.logicalcpu 2> /dev/null) efficiency $(sysctl -n hw.perflevel1.logicalcpu 2> /dev/null)"
echo "load $(uptime | sed 's/.*load averages*: //')"
for policy in plain efficiency; do
  steps=0 seconds=0 forms=0
  for name in $(cat "$work/forms/names.txt"); do
    folder=$work/forms/$name
    rm -rf "$folder/.sharp"
    prefix=
    [ "$policy" = efficiency ] && prefix="taskpolicy -b"
    (cd "$folder" && SHARP_Z3_PROBE=1 SHARP_Z3_LIBRARY=$declarations XDG_CACHE_HOME=$folder/cache \
      perl -e 'alarm shift; exec @ARGV' 100 $prefix "$sharp" --no-version-check --threads 1 build \
      > "$folder/out.log" 2>&1) || true
    # Each check's own line: its steps and its seconds, which the build's other work is not part of.
    line=$(grep -a '^Z3K ' "$folder/out.log" | sed -E 's/.* steps=([0-9]+) secs=([0-9.]+).*/\1 \2/' |
      awk '{s += $1; t += $2} END {printf "%d %.4f", s, t}')
    set -- $line
    steps=$((steps + ${1:-0}))
    seconds=$(awk -v a="$seconds" -v b="${2:-0}" 'BEGIN {printf "%.4f", a + b}')
    forms=$((forms + 1))
  done
  echo "policy $policy: $forms forms, $steps steps, $seconds check seconds, $(awk -v s="$steps" -v t="$seconds" 'BEGIN {printf "%.0f", s / t}') steps per check second"
done

#!/bin/zsh
# Measures the check on a Mac over eleven copies of the standard library as it stood at one commit:
# processor seconds, peak megabytes and billions of instructions, five runs.
#
#   measure.sh <tables-gate built in release> <empty or earlier folder for the copies>
set -e
gate=${1:A}
corpus=${2:A}
repository=${0:A:h:h:h:h:h}
for copy in 01 02 03 04 05 06 07 08 09 10 11; do
    [[ -d $corpus/$copy ]] && continue
    mkdir -p $corpus/$copy
    git -C $repository archive 41a9b08c083 sharp/composer/library | tar -x -C $corpus/$copy
done
for run in 1 2 3 4 5; do
    /usr/bin/time -l $gate $corpus 2>$corpus.time >$corpus.out
    awk '$2 == "real" { user = $3; sys = $5 }
        /maximum resident/ { peak = $1 / 1e6 }
        /instructions retired/ { instructions = $1 / 1e9 }
        END { printf "user %.2f sys %.2f total %.2f MB %.1f billion %.2f\n",
            user, sys, user + sys, peak, instructions }' $corpus.time
done
head -2 $corpus.out

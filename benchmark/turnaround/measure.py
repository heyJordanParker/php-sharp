#!/usr/bin/env python3
"""Times a first build, a rebuild and the tests after one changed line, for PHP#, Go and Bun, on the app generate.py writes.

Usage: measure.py <folder> [sharp|go|bun|all] [rounds] [sharp command...]

Prints one line for each step: the least and the median wall time, and the least processor time, in milliseconds. The
least is the time the work takes, since another program on the machine only ever adds to it.
"""
import os
import pathlib
import re
import resource
import shutil
import statistics
import subprocess
import sys
import time

root = pathlib.Path(sys.argv[1]).resolve()
which = sys.argv[2] if len(sys.argv) > 2 else "all"
rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 5
sharp = sys.argv[4:] or ["sharp"]
EDITED = {"sharp": "sharp/app/M25/Pricing.sharp", "go": "go/m25/pricing.go", "bun": "bun/app/M25/Pricing.ts"}


def run(command, folder, environment=None):
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    started = time.perf_counter()
    done = subprocess.run(command, cwd=folder, env={**os.environ, **(environment or {})}, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True)
    wall = time.perf_counter() - started
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    if done.returncode != 0:
        sys.exit(f"{command} failed in {folder}:\n{done.stdout[-3000:]}")
    return wall * 1000, (after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime) * 1000, done.stdout


def edit(language, number):
    path = root / EDITED[language]
    text = path.read_text()
    path.write_text(re.sub(r"cents > 50\d+", f"cents > 50{number:02}", text))


def report(name, step, command, folder, prepare, environment=None):
    runs = []
    for number in range(rounds):
        prepare(number)
        runs.append(run(command, folder, environment))
    walls, cpu = [one[0] for one in runs], [one[1] for one in runs]
    last = runs[-1][2].strip().splitlines()
    print(f"{name:6} {step:22} least {min(walls):8.1f}  median {statistics.median(walls):8.1f}  processor {min(cpu):8.1f}"
          f"   {last[-1][:70] if last else ''}", flush=True)


def nothing(_):
    pass


if which in ("go", "all"):
    folder, seed, cache = root / "go", root / "go-seed", root / "go-cache"
    if not seed.exists():
        # What a Go install has compiled once: the packages of the standard library this app names.
        other = root / "go-other"
        other.mkdir(exist_ok=True)
        (other / "go.mod").write_text("module other\n\ngo 1.27\n")
        (other / "main.go").write_text('package main\n\nimport (\n\t"fmt"\n\t"strconv"\n\t"strings"\n)\n\n'
                                       'func main() { fmt.Println(strings.ToUpper("a"), strconv.Itoa(1)) }\n')
        (other / "main_test.go").write_text('package main\n\nimport "testing"\n\nfunc TestIt(t *testing.T) {}\n')
        run(["go", "build", "-o", "other", "."], other, {"GOCACHE": str(seed)})
        run(["go", "test", "./..."], other, {"GOCACHE": str(seed)})
    environment = {"GOCACHE": str(cache)}

    def cold(_):
        shutil.rmtree(cache, ignore_errors=True)
        shutil.copytree(seed, cache)
        (folder / "shop").unlink(missing_ok=True)

    build, test = ["go", "build", "-o", "shop", "."], ["go", "test", "./..."]
    report("go", "first build", build, folder, cold, environment)
    report("go", "build, one line", build, folder, lambda n: edit("go", n), environment)
    report("go", "build, no change", build, folder, nothing, environment)
    report("go", "vet, one line", ["go", "vet", "./..."], folder, lambda n: edit("go", n + 20), environment)
    run(test, folder, environment)
    report("go", "test, one line", test, folder, lambda n: edit("go", n + 40), environment)
    report("go", "test, no change", test, folder, nothing, environment)

if which in ("bun", "all"):
    folder = root / "bun"
    report("bun", "bundle", ["bun", "build", "app/main.ts", "--outfile", "shop.js", "--target", "bun"], folder,
           lambda n: edit("bun", n))
    report("bun", "test, one line", ["bun", "test"], folder, lambda n: edit("bun", n + 40))

if which in ("sharp", "all"):
    folder = root / "sharp"

    def cold(_):
        for made in (".sharp", "bin"):
            shutil.rmtree(folder / made, ignore_errors=True)

    build, test = [*sharp, "build"], [*sharp, "test"]
    report("sharp", "first build", build, folder, cold)
    report("sharp", "build, one line", build, folder, lambda n: edit("sharp", n))
    report("sharp", "build, no change", build, folder, nothing)
    run(test, folder)
    report("sharp", "test, one line", test, folder, lambda n: edit("sharp", n + 40))
    report("sharp", "test, no change", test, folder, nothing)

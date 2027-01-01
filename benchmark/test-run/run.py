#!/usr/bin/env python3
"""Times what a developer waits for to see whether the tests pass, in PHP#, Jest, Vitest, pytest and PHPUnit.

Usage: run.py <folder> <tools> [--sharp <sharp>] [--only sharp,jest,vitest,pytest,phpunit] [--steps first,all,edit,none]
              [--rounds 5]

`folder` is what generate.py wrote. `tools` holds `js/node_modules`, `py/bin/pytest` and `php/vendor/bin/phpunit`.

  first  every test, with nothing kept from an earlier run
  all    every test again, with what the runner keeps between runs
  edit   the command a developer runs after the body of one method changed
  none   the same command with nothing changed since the last run

Each runner is called as its own documentation calls it, with its defaults. Every run has to exit with 0 and name its
number of passed tests, so a run that did nothing counts as a failure. Rounds of the runners alternate, so a busy
machine slows each alike, and each row gives the least and the median wall time and the least processor time.
"""
import argparse
import os
import pathlib
import re
import resource
import shutil
import statistics
import subprocess
import sys
import time

options = argparse.ArgumentParser()
options.add_argument("folder", type=lambda path: pathlib.Path(path).resolve())
options.add_argument("tools", type=lambda path: pathlib.Path(path).resolve())
options.add_argument("--sharp", default="sharp")
options.add_argument("--only", default="sharp,jest,vitest,pytest,phpunit")
options.add_argument("--steps", default="first,all,edit,none")
options.add_argument("--rounds", type=int, default=5)
options = options.parse_args()
folder, tools = options.folder, options.tools
total = 20 * sum(1 for _ in (folder / "sharp/tests").glob("M*"))

modules = folder / "js/node_modules"
if not modules.exists():
    modules.symlink_to(tools / "js/node_modules")
sharp = [options.sharp, "test"]
jest = [str(tools / "js/node_modules/.bin/jest")]
vitest = [str(tools / "js/node_modules/.bin/vitest"), "run"]
pytest = [str(tools / "py/bin/pytest"), "-q"]
phpunit = ["php", str(tools / "php/vendor/bin/phpunit"), "--no-progress"]
PASSED = {
    "sharp": r"Test run with ([\d,]+) tests? passed|No test to run\. Skipped ([\d,]+) tests?",
    "jest": r"Tests:\s+(\d+) passed",
    "vitest": r"Tests\s+(\d+) passed",
    "pytest": r"(\d+) passed",
    "phpunit": r"OK \((\d+) tests",
}
RUNNERS = {
    "sharp": ("sharp", sharp + ["--all"], sharp, [".sharp"], "app/M7/Pricing.sharp"),
    "jest": ("js", jest, jest, ["jest-cache"], "app/M7/Pricing.ts"),
    "vitest": ("js", vitest, vitest, ["node_modules/.vite", "node_modules/.vitest"], "app/M7/Pricing.ts"),
    "pytest": ("py", pytest, pytest, [".pytest_cache"], "app/m7/pricing.py"),
    "phpunit": ("php", phpunit, phpunit, [".phpunit.cache"], "app/M7/Pricing.php"),
}


def edit(path, number):
    """Changes the body of `shipping` to one it never had that answers the same for every test."""
    text, count = re.subn(r"cents > \d+", f"cents > {4001 + number % 999}", path.read_text(), count=1)
    if count != 1:
        sys.exit(f"{path} has nothing to edit.")
    path.write_text(text)


def run(name, command, where):
    environment = {**os.environ, "NO_COLOR": "1", "JEST_CACHE_DIRECTORY": str(where / "jest-cache")}
    if name == "jest":
        command = command + ["--cacheDirectory", str(where / "jest-cache")]
    before = resource.getrusage(resource.RUSAGE_CHILDREN)
    started = time.perf_counter()
    done = subprocess.run(command, cwd=where, env=environment, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    wall = time.perf_counter() - started
    after = resource.getrusage(resource.RUSAGE_CHILDREN)
    passed = re.search(PASSED[name], re.sub(r"\x1b\[[\d;]*m", "", done.stdout))
    if done.returncode != 0 or not passed:
        sys.exit(f"{command} failed in {where}:\n{done.stdout[-3000:]}")
    counts = [int(count.replace(",", "")) for count in re.findall(r"([\d,]+) tests?\b", done.stdout)] if name == "sharp" \
        else [int(passed[1])]
    if sum(counts) != total:
        sys.exit(f"{command} accounts for {counts} tests of {total}:\n{done.stdout[-3000:]}")
    cpu = after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime

    return wall * 1000, cpu * 1000


only, steps = options.only.split(","), options.steps.split(",")
taken = {}
for name in only:
    where, every, _, _, _ = RUNNERS[name]
    run(name, every, folder / where)
number = int(time.time())
for _ in range(options.rounds):
    for step in steps:
        for name in only:
            where, every, changed, kept, edited = RUNNERS[name]
            where = folder / where
            number += 1
            if step == "first":
                for one in kept:
                    shutil.rmtree(where / one, ignore_errors=True)
                for one in where.glob("**/__pycache__") if name == "pytest" else []:
                    shutil.rmtree(one, ignore_errors=True)
            if step == "edit":
                edit(where / edited, number)
            command = every if step in ("first", "all") else changed
            taken.setdefault((step, name), []).append(run(name, command, where))
print(f"{total} tests, {options.rounds} rounds, in milliseconds")
for step in steps:
    for name in only:
        runs = taken[step, name]
        walls, cpu = [wall for wall, _ in runs], min(cpu for _, cpu in runs)
        print(f"{step:6} {name:8} least {min(walls):9.1f}  median {statistics.median(walls):9.1f}  processor {cpu:9.1f}")

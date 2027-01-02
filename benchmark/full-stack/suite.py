#!/usr/bin/env python3
"""Loads the full-stack suite's app in PHP#, Rust and Go the same way on one machine, and prints what each page costs.

Usage: suite.py <folder> postgres|sqlite [--pages a,b] [--apps sharp,rust,go] [--rounds 3] [--seconds 1]
                [--connections 64] [--workers 4]

<folder> holds the apps, as build.sh makes them: `sharp-postgres` and `sharp-sqlite`, `rust`, `go` and the database
`suite.db`. SUITE_POSTGRES names a PostgreSQL server that holds the suite's tables, `postgres://suite:suite@127.0.0.1:54329/suite`
unless it is set. WRK is the command that runs wrk.

The app runs on the processors from 0, as many as `--workers`, PostgreSQL wherever its server was started, and wrk on
the last 4 cores. In each round the apps take turns on each page, so what else the machine runs falls on all of them.
A page is warmed for a tenth of a round first. It prints, of each page and app, the medians over the rounds of the
requests a second, the 99th percentile of their latency, and the processor time of the app for each request, then the
most memory its processes held, as the sum of their resident sets with what they share counted once. Any answer that is
no 2xx, and any socket error, counts as an error and ends the run with exit code 1.

What a machine with other work on it shows of one round says little, so it then sets each round of PHP# beside the same
round of each other app: the middle of those ratios for the requests a second and the 99th percentile, between what 95 %
of the samples drawn again from the rounds give, and in how many rounds PHP# was ahead.
"""

import argparse
import os
import random
import re
import shlex
import shutil
import signal
import socket
import statistics
import subprocess
import sys
import tempfile
import time

PAGES = {
    "pipelined": "/plaintext",
    "plaintext": "/plaintext",
    "json": "/json",
    "db": "/db",
    "queries": "/queries/20",
    "product": "/products/",
    "order": "/orders/",
    "add": "/orders",
    "fortunes": "/fortunes",
    "catalog": "/catalog/",
}
# How many rows the last part of the path picks from.
ROWS = {"product": 1000, "order": 10000, "catalog": 20}
SCRIPT = """
local rows = %(rows)d
local adds = %(adds)s
local depth = %(depth)d
local count = 0
local threads = 0
local together
setup = function(thread)
    threads = threads + 1
    thread:set("first", threads * 7013)
end
init = function()
    count = first
    if depth > 1 then
        together = string.rep(wrk.format(), depth)
    end
end
local function pick(most)
    count = (count * 7919 + 104729) %% 1000003
    return 1 + count %% most
end
local line = '{"productId":%%d,"quantity":%%d}'
request = function()
    if together then
        return together
    end
    if adds then
        local lines = {}
        for index = 1, 3 do
            lines[index] = line:format(pick(%(products)d), index)
        end
        local body = '{"customerId":' .. pick(%(customers)d) .. ',"lines":[' .. table.concat(lines, ",") .. "]}"
        return wrk.format("POST", wrk.path, {["Content-Type"] = "application/json"}, body)
    end
    return wrk.format(nil, rows > 0 and wrk.path .. pick(rows) or wrk.path)
end
done = function(summary, latency, requests)
    io.write(string.format("RESULT %%d %%d %%d %%d\\n", summary.requests, summary.duration, latency:percentile(99),
        summary.errors.connect + summary.errors.read + summary.errors.write + summary.errors.status + summary.errors.timeout))
end
"""
CUSTOMERS = 1000
DRAWN = 2000
# How many requests a client sends before it reads their answers, as TechEmpower's plaintext test does.
DEPTH = {"pipelined": 16}


def family(process):
    """The process and every one below it."""
    found = [process]
    for each in found:
        try:
            for task in os.listdir(f"/proc/{each}/task"):
                with open(f"/proc/{each}/task/{task}/children") as children:
                    found.extend(int(child) for child in children.read().split())
        except OSError:
            pass
    return found


def ticks(process):
    total = 0
    for each in family(process):
        with open(f"/proc/{each}/stat") as stat:
            fields = stat.read().rsplit(")", 1)[1].split()
            total += int(fields[11]) + int(fields[12])
    return total


def memory(process):
    """The kB the processes hold, a page they share counted once, and one the kernel swapped out counted too."""
    total = 0
    for each in family(process):
        with open(f"/proc/{each}/smaps_rollup") as rollup:
            total += sum(int(held) for held in re.findall(r"^(?:Pss|SwapPss):\s+(\d+)", rollup.read(), re.M))
    return total


def started(command, folder, quiet):
    """The app, with what it writes left out."""
    return subprocess.Popen(command, cwd=folder, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL if quiet else None)


def beside(ours, theirs, more_is_better):
    """The middle of the rounds' ratios, where 95 % of the samples drawn again have it, and the rounds that were won."""
    ratios = [our / their for our, their in zip(ours, theirs) if our and their]
    if not ratios:
        return "-"
    draw = random.Random(1)
    middles = sorted(statistics.median(draw.choices(ratios, k=len(ratios))) for _ in range(DRAWN))
    low, high = middles[DRAWN // 40], middles[-DRAWN // 40]
    won = sum((ratio > 1) == more_is_better for ratio in ratios)
    return f"{statistics.median(ratios):5.2f} ({low:.2f} to {high:.2f}), {won} of {len(ratios)}"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("folder")
    parser.add_argument("database", choices=["postgres", "sqlite"])
    parser.add_argument("--pages", default=",".join(PAGES))
    parser.add_argument("--apps", default="sharp,rust,go")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--seconds", type=float, default=1)
    parser.add_argument("--connections", type=int, default=64)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--pool", type=int, default=32)
    parser.add_argument("--verbose", action="store_true", help="shows what the apps write to standard error")
    asked = parser.parse_args()
    quiet = not asked.verbose
    folder = os.path.abspath(asked.folder)
    kind = asked.database
    pages, names = asked.pages.split(","), asked.apps.split(",")
    url = os.environ.get("SUITE_POSTGRES", "postgres://suite:suite@127.0.0.1:54329/suite")
    # In memory, so no app waits for a disk. Each of them has SQLite make a commit last as SQLite's own default does.
    data = tempfile.mkdtemp(prefix="suite-", dir="/dev/shm")
    wrk = shlex.split(os.environ.get("WRK", "wrk"))
    cores = os.cpu_count() // 2
    near = f"0-{asked.workers - 1}"
    far = f"{cores - 4}-{cores - 1}"
    scripts = tempfile.mkdtemp(prefix="suite-", dir=os.environ.get("SUITE_SCRIPTS"))
    failed = False
    running = {}
    clock = os.sysconf("SC_CLK_TCK")
    try:
        for page in pages:
            with open(f"{scripts}/{page}.lua", "w") as script:
                script.write(SCRIPT % {
                    "rows": ROWS.get(page, 0),
                    "adds": "true" if page == "add" else "false",
                    "depth": DEPTH.get(page, 1),
                    "products": ROWS["product"],
                    "customers": CUSTOMERS,
                })
        os.chmod(scripts, 0o755)
        for number, name in enumerate(names):
            port = str(8600 + number)
            # A database of its own, since SQLite has one app's writes wait for another's.
            own = f"{data}/{name}"
            os.mkdir(own)
            if kind == "sqlite":
                shutil.copy(f"{folder}/suite.db", own)
            source = url if kind == "postgres" else f"{own}/suite.db"
            command = {
                "sharp": [f"{folder}/sharp-{kind}", "--listen", f"127.0.0.1:{port}"],
                "rust": [f"{folder}/rust", kind, source, port, str(asked.pool)],
                "go": [f"{folder}/go", kind, source, port, str(asked.pool)],
            }[name.split("-")[0]]
            if "-" in name:
                command[0] = f"{folder}/{name}"
            # Started on its processors, so a runtime makes a thread for each of them and no more.
            running[name] = (started(["taskset", "-c", near, *command], own, quiet), port)
            while running[name][0].poll() is None:
                try:
                    socket.create_connection(("127.0.0.1", int(port)), 1).close()
                    break
                except OSError:
                    continue

        def load(name, page, seconds):
            path = f"http://127.0.0.1:{running[name][1]}{PAGES[page]}"
            command = ["taskset", "-c", far, *wrk, "-t4", f"-c{asked.connections}", f"-d{seconds}s", "-s", f"{scripts}/{page}.lua", path]
            written = subprocess.run(command, capture_output=True, text=True)
            found = re.search(r"RESULT (\d+) (\d+) (\d+) (\d+)", written.stdout)
            if not found:
                sys.exit(f"wrk failed on {name} {page}: {written.stdout}{written.stderr}")
            return [int(part) for part in found.groups()]

        idle = {name: memory(process.pid) for name, (process, _) in running.items()}
        print(f"{kind}, {asked.workers} processors for the app, {asked.connections} connections\n")
        print(f"{'page':10} {'app':12} {'req/s':>9} {'p99 ms':>8} {'cpu us':>8} {'MB':>7} {'errors':>7}")
        won, rounds = {}, {}
        for page in pages:
            seen = {name: [] for name in names}
            for turn in range(asked.rounds):
                for name in names[turn % len(names):] + names[: turn % len(names)]:
                    process = running[name][0].pid
                    if turn == 0:
                        load(name, page, 1)
                    before = ticks(process)
                    requests, duration, tail, errors = load(name, page, int(asked.seconds))
                    used = (ticks(process) - before) / clock * 1e6 / max(requests, 1)
                    seen[name].append((requests / duration * 1e6, tail / 1000, used, memory(process) / 1024, errors))
            rounds.update(((page, name), list(zip(*seen[name]))) for name in names)
            for name in names:
                rate, tail, used, held, _ = (statistics.median(column) for column in zip(*seen[name]))
                errors = sum(each[4] for each in seen[name])
                failed |= errors > 0
                won[page, name] = (rate, tail, used, held)
                print(f"{page:10} {name:12} {rate:9.0f} {tail:8.3f} {used:8.2f} {held:7.1f} {errors:7}", flush=True)
        print("\nmemory before the first request, MB: " + ", ".join(f"{name} {held / 1024:.1f}" for name, held in idle.items()))
        if "sharp" in names:
            print("\nPHP# beside each, above 1 is better for req/s and below 1 for the others")
            for other in names:
                if other == "sharp":
                    continue
                for page in pages:
                    ours, theirs = won[page, "sharp"], won[page, other]
                    # wrk gives no time where one read brings the answers to all it sent.
                    print(f"{page:10} {other:6} " + " ".join(
                        f"{label} {ours[at] / theirs[at]:5.2f}{' ' if (ours[at] >= theirs[at]) == (at == 0) else '!'}"
                        if ours[at] and theirs[at] else f"{label}     - "
                        for at, label in enumerate(("req/s", "p99", "cpu", "memory"))))
            print("\nPHP# beside each, round by round")
            for other in names:
                for page in pages if other != "sharp" else []:
                    ours, theirs = rounds[page, "sharp"], rounds[page, other]
                    rate, tail = beside(ours[0], theirs[0], True), beside(ours[1], theirs[1], False)
                    print(f"{page:10} {other:6} req/s {rate}   p99 {tail}")
    finally:
        for process, _ in running.values():
            for each in reversed(family(process.pid)):
                try:
                    os.kill(each, signal.SIGTERM)
                except OSError:
                    pass
            process.wait()
        for page in pages:
            os.unlink(f"{scripts}/{page}.lua")
        os.rmdir(scripts)
        shutil.rmtree(data)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

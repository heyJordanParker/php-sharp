#!/usr/bin/env python3
"""Runs each program of benchmark/cli, built natively, beside its Rust twin, and prints what each costs.

Usage, in the image sharp/docker/run starts:
  benchmark/beside_rust.py <sharp> <libraries> [--rounds N] [--json <file>] [<program>...]

<sharp> is a `sharp` with the native compiler, and <libraries> the folder sharp/bin/native-release fills. A
libsharp_runtime.a from elsewhere has no libsharp_runtime.bc beside it, so a program calls what it would inline. The twin
is built with `cargo build --release`. The two take turns, so a load on the machine reaches both. A program whose output differs from
its twin's stops the run. CPU time is user and system time, the least of the rounds. Instructions are those perf counts in
user mode, and memory is the largest resident set, the least of the rounds. The last line is the geometric mean of the
ratios, where below 1 is less than Rust.
"""

import argparse
import concurrent.futures
import json
import math
import os
import pathlib
import re
import shutil
import subprocess
import sys

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent
WORK = ROOT / "sharp/build/beside-rust"


def words_file():
    """The words file of benchmark/cli.sh, the same bytes on every machine."""
    path = WORK / "words.txt"
    if not path.exists():
        x = 1
        with path.open("w") as out:
            for _ in range(200000):
                line = []
                for _ in range(12):
                    x = (x * 16807) % 2147483647
                    line.append(f"w{x % 20000}")
                out.write(" ".join(line) + "\n")
    return str(path)


def run(command, **options):
    return subprocess.run(command, check=True, timeout=290, **options)


def build(sharp, libraries, name):
    """The native program and its twin, each built when it is older than what it is built from."""
    source, project = HERE / "cli" / name, WORK / name
    twins = WORK / "twins"
    run(["cargo", "build", "--quiet", "--release", "--target-dir", str(twins)], cwd=source / "rust")
    shutil.rmtree(project, ignore_errors=True)
    project.mkdir(parents=True)
    run([sharp, "new", "console", "app"], cwd=project, stdout=subprocess.DEVNULL)
    shutil.rmtree(project / "app/app")
    shutil.copytree(source / "app", project / "app/app")
    system = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip()
    triple = f"{os.uname().machine}-unknown-linux-musl"
    built = WORK / "bin" / name
    built.parent.mkdir(exist_ok=True)
    run(
        [sharp, "debug", "native", str(built), "--runtime", f"{libraries}/libsharp_runtime.a", "--system",
         os.environ.get("SHARP_SYSTEM_LIBRARIES", f"{system}/lib/rustlib/{triple}/lib/self-contained")],
        cwd=project / "app",
        stdout=subprocess.DEVNULL,
    )
    return str(built), str(twins / "release" / name)


# Starts a program and prints its CPU microseconds and its largest resident set in kB to file descriptor 3. Linux counts
# the memory of the process that starts a program into that program's own peak, so this one holds next to none.
LAUNCHER = """
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>
int main(int count, char **arguments) {
    pid_t child = vfork();
    if (child == 0) { close(3); execv(arguments[1], arguments + 1); _exit(127); }
    int status;
    struct rusage used;
    wait4(child, &status, 0, &used);
    char line[96];
    int length = snprintf(line, sizeof line, "%d %ld %ld", status,
        (used.ru_utime.tv_sec + used.ru_stime.tv_sec) * 1000000 + used.ru_utime.tv_usec + used.ru_stime.tv_usec,
        used.ru_maxrss);
    return write(3, line, length) != length;
}
"""


# These print the microseconds of each of their parts last on its line.
TIMED = {"idioms", "language", "library"}


def result(name, output):
    return re.sub(rb" \d+$", b"", output, flags=re.M) if name in TIMED else output


def once(command):
    """The output, CPU milliseconds and peak bytes of one run."""
    told, tell = os.pipe()
    read, write = os.pipe()
    launcher = str(WORK / "launch")
    actions = [(os.POSIX_SPAWN_DUP2, write, 1), (os.POSIX_SPAWN_DUP2, tell, 3)]
    actions += [(os.POSIX_SPAWN_CLOSE, one) for one in (told, tell, read, write) if one != 3]
    child = os.posix_spawn(launcher, [launcher, *command], os.environ, file_actions=actions)
    os.close(write)
    os.close(tell)
    with os.fdopen(read, "rb") as out, os.fdopen(told) as line:
        output = out.read()
        status, cpu, peak = map(int, line.read().split())
    os.waitpid(child, 0)
    if status != 0:
        sys.exit(f"{' '.join(command)} ended with {status}:\n{output.decode()}")
    return output, cpu / 1000, peak * 1024


def instructions(command):
    told = subprocess.run(["perf", "stat", "-x,", "-e", "instructions:u", *command], capture_output=True, text=True,
                          check=True).stderr
    return int(re.search(r"^(\d+),", told, re.M).group(1))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("sharp")
    parser.add_argument("libraries")
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--json")
    parser.add_argument("programs", nargs="*")
    given = parser.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)
    names = given.programs or sorted(path.name for path in (HERE / "cli").iterdir())
    (WORK / "launch.c").write_text(LAUNCHER)
    run(["cc", "-O2", "-static", "-o", str(WORK / "launch"), str(WORK / "launch.c")])
    rows, failed = {}, []
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        built = {name: pool.submit(build, os.path.abspath(given.sharp), os.path.abspath(given.libraries), name)
                 for name in names}
        concurrent.futures.wait(built.values())
    print(f"{'program':<12}{'CPU ms':>20}{'':>7}{'Minstructions':>20}{'':>7}{'peak MB':>16}{'':>7}{'file KB':>14}")
    for name in names:
        try:
            ours, theirs = built[name].result()
        except subprocess.CalledProcessError as error:
            failed.append(name)
            print(f"{name:<12}does not build: {error}")
            continue
        arguments = [words_file()] if name == "words" else []
        sides = {"sharp": [ours, *arguments], "rust": [theirs, *arguments]}
        runs = {side: [] for side in sides}
        for _ in range(given.rounds if name != "hello" else given.rounds * 10):
            for side, command in sides.items():
                runs[side].append(once(command))
        if result(name, runs["sharp"][0][0]) != result(name, runs["rust"][0][0]):
            failed.append(name)
            print(f"{name:<12}prints\n{runs['sharp'][0][0].decode()}and its twin\n{runs['rust'][0][0].decode()}")
            continue
        row = {side: {
            "cpu_ms": min(one[1] for one in runs[side]),
            "peak_bytes": min(one[2] for one in runs[side]),
            "instructions": min(instructions(sides[side]) for _ in range(3)),
            "file_bytes": os.path.getsize(sides[side][0]),
        } for side in sides}
        rows[name] = row
        text = f"{name:<12}"
        for key, scale, form, width in (("cpu_ms", 1, "{:.2f}", 20), ("instructions", 1e6, "{:.2f}", 20),
                                        ("peak_bytes", 1e6, "{:.1f}", 16), ("file_bytes", 1e3, "{:.0f}", 14)):
            pair = " / ".join(form.format(row[side][key] / scale) for side in ("sharp", "rust"))
            text += f"{pair:>{width}}"
            if key != "file_bytes":
                text += f"{row['sharp'][key] / max(row['rust'][key], 1e-9):>6.2f}x"
        print(text, flush=True)
    if rows:
        def mean(key):
            ratios = [row["sharp"][key] / row["rust"][key] for row in rows.values() if row["rust"][key] > 0]
            return math.exp(sum(map(math.log, ratios)) / len(ratios))

        print("mean of ratios: "
              + ", ".join(f"{label} {mean(key):.2f}x" for key, label in (
                  ("cpu_ms", "CPU"), ("instructions", "instructions"), ("peak_bytes", "peak memory"))))
    if given.json:
        pathlib.Path(given.json).write_text(json.dumps(rows, indent=1))
    if failed:
        sys.exit(f"failed: {', '.join(failed)}")


if __name__ == "__main__":
    main()

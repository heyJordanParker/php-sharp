#!/usr/bin/env python3
"""Finds the functions that the suite's PHP# apps run, for the compiler to lay them side by side.

Usage: served.py <app>... > sharp/mago/crates/native/src/llvm/served.txt

Each <app> is one built with its names, as `sharp debug native <app> --ir <file>` builds it, for PostgreSQL and for SQLite.
It runs under valgrind, in its own folder, and is asked for each page, so a function counts whether it takes long or not.
A name leaves out what differs from one build to the next, as `steady` of bitcode.cpp does.
"""

import os
import re
import subprocess
import sys
import tempfile
import urllib.request

ORDER = b'{"customerId":17,"lines":[{"productId":3,"quantity":2},{"productId":57,"quantity":1}]}'
PAGES = ["/plaintext", "/json", "/db", "/queries/5", "/products/17", "/orders/42", "/fortunes", "/catalog/3", "/orders"]
PORT = 8790


def asked(page):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{page}")
    if page == "/orders":
        request = urllib.request.Request(request.full_url, ORDER, {"content-type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        answer.read()


def steady(name):
    name = re.sub(r"'\d+$", "", name).removeprefix("sharp.rt.")

    return re.sub(r"[$.]\d+", "", re.sub(r"Cs[0-9A-Za-z]*_", "C", name))


def served(app):
    with tempfile.TemporaryDirectory() as folder:
        command = ["valgrind", "--tool=callgrind", "--trace-children=yes", f"--callgrind-out-file={folder}/%p"]
        command += [os.path.abspath(app), "--listen", f"127.0.0.1:{PORT}"]
        running = subprocess.Popen(
            command, cwd=os.path.dirname(os.path.abspath(app)), stderr=subprocess.DEVNULL, stdout=subprocess.PIPE
        )
        running.stdout.readline()
        for page in PAGES * 3:
            asked(page)
        running.terminate()
        running.wait(timeout=60)
        names = set()
        for count in os.listdir(folder):
            with open(f"{folder}/{count}") as lines:
                names.update(re.findall(r"^c?fn=\(\d+\) (\S+)", lines.read(), re.MULTILINE))

    # Code that valgrind knows no name of is the system's, or a part of a function written in assembly.
    return {steady(name) for name in names if not name.startswith("0x")}


print("\n".join(sorted(set().union(*map(served, sys.argv[1:])))))

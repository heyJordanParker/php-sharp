#!/usr/bin/env python3
"""Finds the functions that the suite's PHP# app runs, for the compiler to lay them side by side.

Usage: served.py <app> > sharp/mago/crates/native/src/llvm/served.txt

<app> is the app built with its names, as `sharp debug native <app> --ir <file>` builds it. It runs under valgrind and is
asked for each page, so a function counts whether it takes long or not. A name leaves out what differs from one build to
the next, as `steady` of bitcode.cpp does.
"""

import os
import re
import subprocess
import sys
import tempfile
import time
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


def main():
    with tempfile.TemporaryDirectory() as folder:
        command = ["valgrind", "--tool=callgrind", "--trace-children=yes", f"--callgrind-out-file={folder}/%p"]
        app = subprocess.Popen([*command, sys.argv[1], "--listen", f"127.0.0.1:{PORT}"], stderr=subprocess.DEVNULL, stdout=subprocess.PIPE)
        app.stdout.readline()
        for page in PAGES * 3:
            asked(page)
        app.terminate()
        app.wait(timeout=60)
        names = set()
        for count in os.listdir(folder):
            with open(f"{folder}/{count}") as lines:
                names.update(re.findall(r"^c?fn=\(\d+\) (\S+)", lines.read(), re.MULTILINE))
    # Code that valgrind knows no name of is the system's, or a part of a function written in assembly.
    print("\n".join(sorted({steady(name) for name in names if not name.startswith("0x")})))


main()

#!/usr/bin/env python3
"""Loads the full-stack suite's servers and prints requests a second, latency, memory and CPU time of each.

Usage: benchmark/fullstack/run.py [--database postgres|sqlite] [--servers sharp,axum,go] [--tests json,product,...]
       [--rounds 3] [--seconds 3] [--connections 64] [--pools 16,32]

Each server answers the same requests on the same database: a PHP# app on `DbContext`, `Routes` and a view, axum on SQLx
and askama, and net/http on pgx and html/template. Before any load, each server's answer to one request of each test is
compared with the others', so none is fast because it does less. The servers take turns in each round, so what else the
machine runs falls on all of them alike, and the medians are printed.

The server, PostgreSQL and wrk each run on processors of their own. PostgreSQL writes nothing to a disk, so the servers
are measured and not the disk. One that already listens on port 55432 is used as it is. SHARP, AXUM and GO name the three
executables.
"""

import argparse
import atexit
import json
import os
import pathlib
import re
import shutil
import signal
import socket
import sqlite3
import statistics
import subprocess
import sys
import urllib.error
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BUILD = pathlib.Path(os.environ.get("FULLSTACK_BUILD", ROOT / "sharp/build/fullstack"))
TESTS = ["json", "product", "queries", "updates", "order", "buy", "catalog"]
ONE = {
    "json": ("GET", "/json", None),
    "product": ("GET", "/products/7", None),
    "queries": ("GET", "/queries?queries=20", None),
    "updates": ("POST", "/updates?queries=20", b""),
    "order": ("GET", "/orders/42", None),
    "buy": ("POST", "/orders", b'{"customerId":5,"lines":[{"productId":9,"quantity":2},{"productId":3,"quantity":1}]}'),
    "catalog": ("GET", "/catalog?after=900", None),
}
PORTS = {"sharp": 8191, "axum": 8192, "go": 8193}
POSTGRES_PORT = 55432


def processors(name, default):
    return os.environ.get(name, default)


SERVER = processors("SERVER_CPUS", "0-3,16-19")
DATABASE = processors("DATABASE_CPUS", "4-11,20-27")
LOAD = processors("LOAD_CPUS", "12-15,28-31")


def postgres():
    """Gives PostgreSQL the suite's rows anew, and starts one in memory where none listens. Gives its container's name."""
    name = None
    try:
        socket.create_connection(("127.0.0.1", POSTGRES_PORT), 1).close()
    except OSError:
        name = f"fullstack-postgres-{os.getpid()}"
        settings = dict(fsync="off", synchronous_commit="off", full_page_writes="off", shared_buffers="512MB",
                        max_connections="1000", max_wal_size="4GB", autovacuum="off", jit="off", wal_level="minimal",
                        max_wal_senders="0")
        options = [part for key, value in settings.items() for part in ("-c", f"{key}={value}")]
        subprocess.run(["docker", "run", "-d", "--rm", "--name", name, "--network", "host", "--cpuset-cpus", DATABASE,
                        "--shm-size", "1g", "--tmpfs", "/var/lib/postgresql:size=8g", "-e", "POSTGRES_USER=bench",
                        "-e", "POSTGRES_PASSWORD=bench", "-e", "POSTGRES_DB=shop", "-e", f"PGPORT={POSTGRES_PORT}",
                        "-e", "POSTGRES_HOST_AUTH_METHOD=trust", "postgres:18.6", *options],
                       check=True, stdout=subprocess.DEVNULL)
        with subprocess.Popen(["docker", "logs", "--follow", name], stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                              text=True) as log:
            # The image's first start, which makes the database, listens on no address.
            for line in log.stdout:
                if "listening on IPv4" in line:
                    break
            for line in log.stdout:
                if "ready to accept connections" in line:
                    break
            log.kill()
    rows = b"SET client_min_messages = warning; DROP SCHEMA public CASCADE; CREATE SCHEMA public;"
    subprocess.run(["psql", f"postgres://bench:bench@127.0.0.1:{POSTGRES_PORT}/shop", "-v", "ON_ERROR_STOP=1", "-q"],
                   check=True, input=rows + (HERE / "schema.postgres.sql").read_bytes())
    return name


def sqlite_file(name):
    """A SQLite file of its own for one server, with the rows PostgreSQL has."""
    path = pathlib.Path(f"/dev/shm/fullstack-{os.getpid()}-{name}.sqlite")
    database = sqlite3.connect(path)
    database.execute("PRAGMA journal_mode=WAL")
    database.executescript((HERE / "schema.sqlite.sql").read_text())
    database.commit()
    database.close()
    return path


def tree(process):
    """The process and every process under it."""
    found = [process]
    for task in pathlib.Path(f"/proc/{process}/task").iterdir():
        for child in (task / "children").read_text().split():
            found += tree(int(child))
    return found


def memory(process):
    """The resident memory of a server's processes in MB, and how much of it is their own, no page of a file."""
    resident = own = 0
    for each in tree(process):
        text = pathlib.Path(f"/proc/{each}/smaps_rollup").read_text()
        resident += int(re.search(r"^Rss:\s+(\d+)", text, re.M)[1])
        own += int(re.search(r"^Anonymous:\s+(\d+)", text, re.M)[1])
    return resident / 1024, own / 1024


def busy(process):
    """The CPU seconds a server's processes have used."""
    ticks = 0
    for each in tree(process):
        fields = pathlib.Path(f"/proc/{each}/stat").read_text().rsplit(")", 1)[1].split()
        ticks += int(fields[11]) + int(fields[12])
    return ticks / os.sysconf("SC_CLK_TCK")


class Server:
    def __init__(self, kind, database, pool):
        self.kind, self.pool, self.port = kind, pool, PORTS[kind]
        self.file = None
        environment = {**os.environ, "POOL": str(pool), "LISTEN": f"127.0.0.1:{self.port}"}
        if database == "postgres":
            environment["DATABASE_URL"] = f"postgres://bench:bench@127.0.0.1:{POSTGRES_PORT}/shop?sslmode=disable"
            environment["DATABASE"] = f"host=127.0.0.1;port={POSTGRES_PORT};dbname=shop"
            environment["DATABASE_USER"] = environment["DATABASE_PASSWORD"] = "bench"
        else:
            self.file = sqlite_file(kind)
            environment["DATABASE_URL"] = f"sqlite:{self.file}"
            environment["DATABASE"] = str(self.file)
        # The PHP# app names its database in a module, so it is a program of its own for each.
        built = "sharp-sqlite" if kind == "sharp" and self.file else kind
        program = os.environ.get(kind.upper(), str(BUILD / built))
        arguments = ["--listen", f"127.0.0.1:{self.port}"] if kind == "sharp" else []
        self.log = open(f"/tmp/fullstack-{kind}.log", "w+b")
        self.process = subprocess.Popen(["taskset", "-c", SERVER, program, *arguments], env=environment,
                                        stdout=subprocess.PIPE, stderr=self.log)
        # A run that fails leaves no server on the port.
        atexit.register(self.process.kill)
        # Each server writes one line to its standard output once it listens.
        if not self.process.stdout.readline():
            self.log.seek(0)
            sys.exit(f"{kind} never listened:\n{self.log.read().decode()}")

    def ask(self, test):
        method, path, body = ONE[test]
        request = urllib.request.Request(f"http://127.0.0.1:{self.port}{path}", body,
                                         {"content-type": "application/json"} if body else {}, method=method)
        try:
            with urllib.request.urlopen(request, timeout=10) as response:
                return response.status, response.headers["content-type"], response.read().decode()
        except urllib.error.HTTPError as error:
            return error.code, error.headers["content-type"], error.read().decode()

    def load(self, test, seconds, connections, pause):
        before = busy(self.process.pid)
        command = ["taskset", "-c", LOAD, os.environ.get("WRK", "wrk"), "--latency", "-t", "8", "-c", str(connections),
                   "-d", f"{seconds}s", "-s", str(HERE / "load.lua"), f"http://127.0.0.1:{self.port}", test]
        run = subprocess.Popen(command, env={**os.environ, "PAUSE": str(pause)}, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True)
        peak = (0, 0)
        while True:
            peak = max(peak, memory(self.process.pid))
            try:
                output, error = run.communicate(timeout=0.2)
                break
            except subprocess.TimeoutExpired:
                pass
        used = busy(self.process.pid) - before
        if run.returncode != 0:
            sys.exit(f"wrk failed on {self.kind} {test}:\n{output}{error}")
        result = json.loads(output.strip().splitlines()[-1])
        result["rate"] = result["requests"] / (result["microseconds"] / 1e6)
        result["cpu"] = used / max(result["requests"], 1) * 1e6
        result["rss"], result["own"] = peak
        return result

    def stop(self):
        self.process.send_signal(signal.SIGTERM)
        try:
            self.process.wait(10)
        except subprocess.TimeoutExpired:
            self.process.kill()
        self.log.close()
        if self.file:
            for end in ("", "-wal", "-shm"):
                pathlib.Path(f"{self.file}{end}").unlink(missing_ok=True)


def shape(test, answer):
    """What an answer says, without what each request picks at random."""
    status, kind, body = answer
    if test == "catalog":
        entities = {"&#34;": '"', "&quot;": '"', "&#39;": "'", "&#039;": "'", "&#60;": "<", "&lt;": "<", "&#62;": ">",
                    "&gt;": ">", "&#38;": "&", "&amp;": "&"}
        text = re.sub(r"&#?\w+;", lambda found: {"<": "&lt;", ">": "&gt;", "&": "&amp;"}.get(
            entities.get(found[0], found[0]), entities.get(found[0], found[0])), body)
        return status, kind, re.sub(r">\s+<", "><", text).strip()
    value = json.loads(body) if body else None
    if test in ("queries", "updates"):
        value = [sorted(row) for row in value]
    if test == "buy":
        value = {**value, "id": 0}
    return status, kind, value


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--database", default="postgres", choices=["postgres", "sqlite"])
    parser.add_argument("--servers", default="sharp,axum,go")
    parser.add_argument("--tests", default=",".join(TESTS))
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--seconds", type=int, default=3)
    parser.add_argument("--connections", type=int, default=64)
    parser.add_argument("--pause", type=float, default=0, help="milliseconds each connection waits between requests")
    parser.add_argument("--pools", default="32")
    parser.add_argument("--json", help="writes every round to this file")
    asked = parser.parse_args()
    tests = asked.tests.split(",")
    container = postgres() if asked.database == "postgres" else None
    servers, rounds = {}, {}
    try:
        for kind in asked.servers.split(","):
            for pool in asked.pools.split(",") if kind != "sharp" else ["0"]:
                name = kind if "," not in asked.pools or kind == "sharp" else f"{kind}/{pool}"
                servers[name] = (kind, pool)
        answers = {}
        for name, (kind, pool) in servers.items():
            server = Server(kind, asked.database, pool)
            for test in tests:
                answers.setdefault(test, {})[name] = shape(test, server.ask(test))
            server.stop()
        for test, given in answers.items():
            first = next(iter(given.values()))
            for name, answer in given.items():
                if answer != first or answer[0] not in (200, 201):
                    sys.exit(f"{name} answers {test} differently:\n{str(answer)[:1500]}\n{str(first)[:1500]}")
        for turn in range(asked.rounds):
            for name, (kind, pool) in servers.items():
                # One server runs at a time, and starts anew each round, so its memory is the round's own.
                server = Server(kind, asked.database, pool)
                for test in tests:
                    server.load(test, 1, asked.connections, asked.pause)
                    rounds.setdefault((test, name), []).append(server.load(test, asked.seconds, asked.connections, asked.pause))
                server.stop()
    finally:
        if container:
            subprocess.run(["docker", "rm", "-f", container], stdout=subprocess.DEVNULL)
    if asked.json:
        pathlib.Path(asked.json).write_text(json.dumps([{"test": key[0], "server": key[1], "rounds": value}
                                                        for key, value in rounds.items()]))
    print(f"{'test':8} {'server':9} {'req/s':>9} {'p50 ms':>7} {'p99 ms':>7} {'p99.9':>7} {'CPU us':>7} {'RSS MB':>7} {'own MB':>7} {'errors':>6}")
    for test in tests:
        for name in servers:
            held = rounds[test, name]
            middle = lambda key: statistics.median(one[key] for one in held)
            errors = sum(one["errors"] + one["timeouts"] for one in held)
            print(f"{test:8} {name:9} {middle('rate'):9.0f} {middle('p50') / 1e3:7.2f} {middle('p99') / 1e3:7.2f} "
                  f"{middle('p999') / 1e3:7.2f} {middle('cpu'):7.1f} {middle('rss'):7.1f} {middle('own'):7.1f} {errors:6}")


if __name__ == "__main__":
    shutil.which(os.environ.get("WRK", "wrk")) or sys.exit("run.py needs wrk, which WRK names")
    main()

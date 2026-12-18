#!/usr/bin/env python3
"""Every number the maintainer's status report states, each measured now. The report copies them and counts nothing.

Shipped means published in a release, so each shipping time ends at the release's publish time, never at a landing
or an issue's close. PHP#'s architecture and vision come first, and no number measures them."""
import datetime as dt
import json
import os
import re
import statistics as st
import subprocess
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

R = "heyJordanParker/php-sharp"
REPO = Path(__file__).resolve().parents[2]
SPEED = Path(os.path.expanduser(os.environ["SHARP_LOOP"])) / "speed.json"
# The loop's records, each a log that only gains lines, named for the event it records, in the folder
# sharp/bin/record keeps builds.jsonl in: runs.jsonl holds each finished CI run with its jobs and steps, and
# targets.jsonl each reading of the targets.
RECORDS = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state") / "php-sharp"
RUNS = RECORDS / "runs.jsonl"
HISTORY = RECORDS / "targets.jsonl"
# GitHub's issues, kept locally and brought up to date with only the issues updated since the last sync, and the
# creation time of the oldest run still open at the last sync, so the next sync lists only runs created since: every
# run that can still change, while each finished run is already in runs.jsonl. The status hook must finish inside its
# 30 s limit: when it overran on 11-23 its LANES and TARGETS never reached the ticks and three lanes idled 2 to 4 hours
# (log.md, 11-23 14:38). Reading every issue live cost 4.6 s of that limit, and listing the newest 200 runs 4.5 s at a
# load of 140 on 11-24, when the tick neared the limit.
GITHUB = RECORDS / "github.json"
LOOP = Path(os.path.expanduser(os.environ["SHARP_LOOP"]))
STATE = LOOP / "state.md"
START = dt.datetime(2026, 11, 6, 1, 17).astimezone()
CLOSING = r"(?i)\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?) #(\d+)"
NAMING = r"(?i)\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?|refs?) #(\d+)"
now = dt.datetime.now(dt.timezone.utc)
since = now - dt.timedelta(hours=24)
p = lambda s: dt.datetime.fromisoformat(s.replace("Z", "+00:00"))
version = lambda tag: tuple(int(n) for n in re.findall(r"\d+", tag))


def gh(*args):
    out = subprocess.run(["gh", *args], capture_output=True, text=True, timeout=30)
    return json.loads(out.stdout) if out.returncode == 0 and out.stdout.strip() else []


def newest_releases():
    """The 40 newest `v*` tags' releases, in `gh release list`'s field names, read in one GraphQL query by tag. `gh
    release list --exclude-pre-releases --limit 40` pages through every prerelease (the deps-* packages, 96 of the newest
    100 on 12-09) and took 17.5 s of the report's 24 s; the REST list returns 100 releases and none newer than v0.13.210."""
    tags = subprocess.run(["git", "-C", str(REPO), "ls-remote", "--tags", "--refs", "origin", "v*"], capture_output=True,
                          text=True, timeout=30).stdout.split()[1::2]
    tags = sorted((tag.removeprefix("refs/tags/") for tag in tags), key=version)[-40:]
    query = "".join(f'r{i}:release(tagName:"{tag}"){{tagName publishedAt isDraft}} ' for i, tag in enumerate(tags))
    found = gh("api", "graphql", "-f", f'query=query{{repository(owner:"heyJordanParker",name:"php-sharp"){{{query}}}}}')
    return [release for release in (found or {}).get("data", {}).get("repository", {}).values() if release]


def git(*args):
    # The checkout is a partial clone, so a commit it lacks is fetched from GitHub inside whatever command names it: on
    # 11-26 a `rev-list` to a staging run's head hung past 30 s. No command here fetches; the one fetch below does.
    # Each report's fetch opens SSH to GitHub, about 1.5 s at load 60 on 11-26, so the fetches share one connection that
    # stays open between reports: the fetch took 2.6 s on it against 3.6 to 4.2 s without. A shared connection whose link
    # died stalled every fetch on it until the 30 s timeout, twice on 12-01 23:xxZ, so the report failed with TICK INPUT
    # MISSING; OpenSSH's keepalive ends such a connection after 2 unanswered probes 5 s apart, and the next fetch opens one.
    ssh = (f"ssh -o ControlMaster=auto -o ControlPath={RECORDS}/ssh-%C -o ControlPersist=15m"
           " -o ServerAliveInterval=5 -o ServerAliveCountMax=2")
    return subprocess.run(["git", "-C", str(REPO), *args], capture_output=True, text=True, timeout=30,
                          env={**os.environ, "GIT_NO_LAZY_FETCH": "1", "GIT_SSH_COMMAND": ssh}).stdout


measured = {}


def line(name, value, target, unit):
    measured[name] = None if value is None else round(value, 2)
    if value is None:
        return f"  {name}: unmeasured / {target}{unit}"
    if target is None:
        return f"  {name}: {value:.1f}{unit} / unset"
    met = "MET" if value <= target else "x" + format(value / target, ".1f")
    return f"  {name}: {value:.1f}{unit} / {target}{unit} {met}"


def bar(share):
    filled = round(50 * share)
    return "[" + "█" * filled + "░" * (50 - filled) + "]"


pool = ThreadPoolExecutor(16)


def kept_runs():
    """runs.jsonl's runs of the last 2 days, every target reading 24 h of runs and its trend the day before. Older rows
    move to runs-archive.jsonl the report they age out in: parsing every run since 11-23, 117 MB on 12-11, cost the
    report 8 s at load 101, and 7 days of runs, 50 MB on 12-13, cost it 4.9 s at load 236, before it ran a command."""
    if not RUNS.is_file():
        return {}
    week = (dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=2)).strftime("%Y-%m-%dT%H:%M:%SZ")
    texts = RUNS.read_text().splitlines()
    rows = list(map(json.loads, texts))
    old = [text for text, row in zip(texts, rows) if row["createdAt"] < week]
    if old:
        with (RECORDS / "runs-archive.jsonl").open("a") as archive:
            archive.write("\n".join(old) + "\n")
        RUNS.write_text("".join(text + "\n" for text, row in zip(texts, rows) if row["createdAt"] >= week))
    return {str(r["databaseId"]): r for r in rows if r["createdAt"] >= week}


recorded = kept_runs()
appending = threading.Lock()
ISSUE = "number,createdAt,updatedAt,state,closedAt,labels"
RUN = "databaseId,headSha,headBranch,event,workflowName,status,conclusion,createdAt,updatedAt"
# A prerelease is a package CI publishes for its own builds, as the Mac engine's library packages (deps-*), never a
# PHP# release, so the list leaves them out.
releases_f = pool.submit(newest_releases)
kept = json.loads(GITHUB.read_text()) if GITHUB.is_file() else {"synced": None, "issues": {}, "runs_from": None}
# GitHub's search index trails an update by minutes, so each sync reaches an hour back past the last one: on 11-25 a
# comment on #359 at 06:55:40Z, indexed after the next sync ran, never refreshed its updatedAt.
since_sync = (p(kept["synced"]) - dt.timedelta(hours=1)).astimezone(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S") if kept["synced"] else None
issues_f = pool.submit(gh, "issue", "list", "--repo", R, "--state", "all", "--json", ISSUE,
                       *(("--limit", "200", "--search", f"updated:>={since_sync}Z") if since_sync else ("--limit", "2000")))
newest_f = pool.submit(gh, "run", "list", "--repo", R, "--json", RUN,
                       *(("--limit", "1000", "--created", f">={kept['runs_from'][:19]}Z") if kept.get("runs_from") else ("--limit", "200")))
# Only master and the release tags: `--tags` also asks for php-src's 160 historical tags, and the fetch took up to 9.5 s
# at load 84 on 11-26, against 3.8 to 5.2 s for these refs and 3.5 s for a bare round trip.
fetch_f = pool.submit(git, "fetch", "-q", "--no-tags", "origin", "master", "staging", "refs/tags/v*:refs/tags/v*")
# The fork's php tags stop at php-8.5.11, the day it was forked, so the engine's own tag comes from php-src once, the
# first report after the merge that moved main/php_version.h. The origin fetch names no php tag: with fetch.prune on,
# naming `refs/tags/php-*` there deleted each php tag the fork lacks, so on 12-18 php-8.5.14 was gone again and commit
# to shipped read 33,329 min for v0.23.10.
engine = re.search(r'PHP_VERSION "([^"]+)"', git("show", "origin/master:main/php_version.h") or "")
if engine and not git("tag", "-l", f"php-{engine.group(1)}").strip():
    pool.submit(git, "fetch", "-q", "--no-tags", "upstream", f"refs/tags/php-{engine.group(1)}:refs/tags/php-{engine.group(1)}").result()
# Every GitHub call the report needs starts in this first wave, so its time is one round trip, never several in turn.
# An open issue whose newest comment is a builder's question waits on the maintainer, whose comments all open with the
# triage marker: on 11-25 #493's 02:59 question sat unanswered for 3 h 48 min while its builder built on a guess.
QUESTIONS = "query{repository(owner:\"heyJordanParker\",name:\"php-sharp\"){issues(states:OPEN,first:100,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number comments(last:1){nodes{body createdAt}}}}}}"
questions_f = pool.submit(gh, "api", "graphql", "-f", f"query={QUESTIONS}")
# Each release ships what the release published before it lacked, so releases pair in publish order: v0.13.444 was
# published at 16:50Z on 12-13, after v0.13.447 at 16:25Z, and in version order the range v0.13.444..v0.13.447 held
# 11,329 commits back to 2024, putting commit to shipped at 91,759 min.
releases = sorted((r for r in releases_f.result() if not r["isDraft"] and r["publishedAt"]), key=lambda r: r["publishedAt"])
kept["issues"].update({str(i["number"]): i for i in issues_f.result()})
listed = newest_f.result()
kept["synced"] = now.isoformat()
# Every target reads 24 h, so a run unfinished for longer holds the list back no further: on 12-08 Spec guard run
# 47899666525 sat queued from 12-07 19:13Z, refused both cancels as "completed" and "not queued yet", and each report
# listed 17 h of runs, 29 s of a 30 s budget.
kept["runs_from"] = min([p(r["createdAt"]) for r in listed if r["status"] != "completed"
                         and now - p(r["createdAt"]) < dt.timedelta(hours=24)] + [now]).astimezone(dt.timezone.utc).isoformat()
GITHUB.write_text(json.dumps(kept))
everything = {int(n): i for n, i in kept["issues"].items()}
all_runs = list({**{str(r["databaseId"]): r for r in listed}, **recorded}.values())
# A run still going changes, so its jobs are asked for once per report, all at once as soon as the run list is in:
# asked for later one release-estimate step at a time, two of them added 6.3 s in turn on 11-26.
live = {str(r["databaseId"]): pool.submit(gh, "run", "view", str(r["databaseId"]), "--repo", R, "--json", "jobs")
        for r in all_runs if r["status"] != "completed"}


def on_mac(job):
    """The job on the self-hosted Mac: `MACOS` until #718, then the release matrix's
    `MACOS / aarch64-apple-darwin (macos-arm64-local)`, which tests and builds the release in one job, and since #952
    `MAC_TESTS` and that release build apart. Matching only `MACOS` left the Mac target on a 12.8 h old pull request
    sample on 11-25 while every release's Mac job ran 55 to 65 min."""
    return job["name"] in ("MACOS", "MAC_TESTS") or job["name"].endswith("(macos-arm64-local)")


def jobs(run):
    """A run's jobs. A finished run is recorded once in runs.jsonl with its jobs and their steps, since it never changes."""
    key = str(run["databaseId"])
    if key in recorded:
        return recorded[key]["jobs"]
    # gh answers a dict when the call worked, so a finished run with no jobs, such as a skipped workflow's, is recorded
    # too: left out, 490 of them were fetched again on every run, past the tick's 30 s.
    answer = live[key].result() if key in live else gh("run", "view", key, "--repo", R, "--json", "jobs")
    fetched = answer.get("jobs", []) if isinstance(answer, dict) else []
    if run["status"] == "completed" and isinstance(answer, dict):
        with appending, RUNS.open("a") as runs_file:
            runs_file.write(json.dumps({**run, "jobs": fetched}) + "\n")
            recorded[key] = {**run, "jobs": fetched}
    return fetched


# Every finished run of every workflow and branch keeps its jobs and their steps, so the CI history is whole.
list(pool.map(jobs, [r for r in all_runs if r["status"] == "completed"]))
fetch_f.result()

# Each commit a release published, and each issue a commit of it closes, waited from its commit, or the issue's
# filing, until the release's publish time.
# Each of the last five releases also keeps its own mean, so a release that shipped slower than the one before shows.
commit_waits, issue_shipped, shipped, recent, per_release = [], {}, set(), 0, []
pairs = list(zip(releases, releases[1:]))[-12:]
# One git log per release, run at once on the pool: run one after another they took 16 s at load 159 on 11-25.
# php-src's own commits count for nothing: v0.8.8 merged php 8.5.13, whose 261 upstream commits dated from October put
# commit->shipped at 33,946 min on 11-26. `--not --tags=php-*` drops them, so an engine merge first fetches its php tag.
# Each release's one log holds its merges too, which `released_in` maps a pull request's merge commit through, so no
# second git call per release lists them: 24 spawns took 3.6 s at load 61 on 11-26.
entries = list(pool.map(lambda pair: [e.strip().split("\t", 3) for e in git("log", "--format=%H%x09%P%x09%cI%x09%B%x00", f"{pair[0]['tagName']}..{pair[1]['tagName']}", "--not", "--tags=php-*").split("\0") if e.strip()], pairs))
released_in = {entry[0]: release["tagName"] for (_, release), listed in zip(pairs, entries) for entry in listed}
logs = ["\0".join(f"{sha}\t{committed}\t{body}" for sha, parents, committed, body in listed if " " not in parents) for listed in entries]
for (before, release), log in zip(pairs, logs):
    published = p(release["publishedAt"])
    waits = [(published - p(entry.strip().split("\t", 2)[1])).total_seconds() / 60 for entry in filter(str.strip, log.split("\0"))]
    if waits:
        per_release.append((release["tagName"], published, st.mean(waits), len(waits)))
    if published < since:
        continue
    recent += 1
    for entry in filter(str.strip, log.split("\0")):
        _, committed, message = entry.strip().split("\t", 2)
        commit_waits.append((published - p(committed)).total_seconds() / 60)
        # A closed issue ships with the newest release a commit naming it reached. `/implement` writes `Refs #n`, never
        # `Closes`, so counting only closing words found no commit after 12-01 10:44Z (retro, 12-02 02:3xZ).
        for n in map(int, re.findall(NAMING, message)):
            if n in everything and everything[n]["state"] == "CLOSED":
                shipped.add(n)
                issue_shipped[n] = (published - p(everything[n]["createdAt"])).total_seconds() / 3600
issue_waits = list(issue_shipped.values())

runs_by_sha = {}
for r in all_runs:
    runs_by_sha.setdefault(r["headSha"], []).append(r)
# CI, the language owner's target of 11-26: a run ends, in total, within 2 minutes of its creation, and its CPU and
# memory are targets beside its time. Each kind is the newest green PHP# run of that kind: a pull request's run, which a
# builder waits on, and a staging run, which lands and releases every change. A job's steps are no target: they show a
# lane which block to run alone, so no round of its work reruns the whole run (the owner, 11-26: "the breakdown in
# measurements is for easier development, not to move the goal posts").
USAGE = RECORDS / "usage.jsonl"
usage = {u["job"]: u for u in map(json.loads, USAGE.read_text().splitlines())} if USAGE.is_file() else {}


def job_usage(job):
    """A finished job's CPU-seconds and peak memory, from the notice titled usage its last step writes. A finished job's
    notice never changes, so each is read once and kept in usage.jsonl."""
    key = str(job["databaseId"])
    if key not in usage:
        notes = gh("api", f"repos/{R}/check-runs/{key}/annotations")
        message = next((n["message"] for n in notes if n.get("title") == "usage"), "") if isinstance(notes, list) else ""
        cpu, peak = (re.search(rf"{field}=([\d.]+)", message) for field in ("cpu_seconds", "peak_mib"))
        found = {"job": key, "cpu_s": float(cpu.group(1)) if cpu else None, "peak_mib": float(peak.group(1)) if peak else None}
        with appending, USAGE.open("a") as usage_file:
            usage_file.write(json.dumps(found) + "\n")
            usage[key] = found
    return usage[key]


# The typical run, never one run: the language owner, 11-28, "make sure we're testing the typical path not some edge
# case". The newest run read 18.5 min for staging while its day's runs ran 18 to 53, so each figure is the median of
# every green run of its kind created in the last 24 h, as an SLO reads a percentile over a window, not one request.
def run_cost(run):
    costs = list(pool.map(job_usage, [j for j in jobs(run) if j.get("conclusion") == "success" and j.get("databaseId")]))
    return ((p(run["updatedAt"]) - p(run["createdAt"])).total_seconds() / 60, sum(c["cpu_s"] or 0 for c in costs) / 60,
            max((c["peak_mib"] or 0 for c in costs), default=0) / 1024)


ci_runs = {}
# Since 12-18 (#3080) a change lands through one run, its push to `land/<thread id>`, which every check runs on, so
# the land run is the one kind: pull request and staging runs no longer happen.
for kind in ("land",):
    green = [r for r in all_runs if r["workflowName"] == "PHP#" and r["event"] == "push" and r.get("conclusion") == "success"
             and r["headBranch"].startswith("land/") and p(r["createdAt"]) >= since]
    # A finished run's jobs and their usage are recorded once, so only the newest run fetches: fetching every run's
    # job notices on 11-28 took 1,800 calls and held the report past 30 s for 25 min. A run whose usage isn't kept yet
    # joins the median on a later report.
    newest = max(green, key=lambda r: r["createdAt"], default=None)
    green = [r for r in green if r is newest or (str(r["databaseId"]) in recorded and all(
        str(j.get("databaseId")) in usage for j in recorded[str(r["databaseId"])]["jobs"] if j.get("conclusion") == "success"))]
    if green:
        # run_cost maps its jobs on the pool itself, so the runs are taken one at a time: mapping both on one pool
        # deadlocked on 11-28 once the green runs outnumbered its workers.
        costs = [run_cost(run) for run in green]
        ci_runs[kind] = (len(green), *(st.median(c[i] for c in costs) for i in range(3)))

# ALL counts every issue closed since the start, over those plus every open one, and its ETA is the open count at the
# last 24 hours' closing rate. The release in flight is the next patch version. Its done share is the issues landed
# on master since the last release over those plus every open blocking issue.
closed = [i for i in everything.values() if i["state"] == "CLOSED" and p(i["closedAt"]) >= START]
open_ = [i for i in everything.values() if i["state"] == "OPEN"]
rate = sum(1 for i in closed if p(i["closedAt"]) >= since) / 24
eta_all = (now + dt.timedelta(hours=len(open_) / rate)).strftime("%m-%d") if rate else "none"
last = releases[-1]["tagName"] if releases else "v0.0.0"
landed_since = set(map(int, re.findall(CLOSING, git("log", "--no-merges", "--format=%B", f"{last}..origin/master"))))
blocking = [i for i in open_ if any(label["name"] == "blocking" for label in i["labels"])]
# The release in flight carries every issue a commit names since the last release, on the checkout's local master,
# where lanes commit, on origin/master, or on origin/staging, where the queue's batch waits for its run to land it:
# left out, 0.8.27's run read "carrying 0 of the 0 landed issues" on 11-26 while it held #961 and #979. Each counts by
# the stage its newest commit reached: committed, green (PHP# and Mago passed), landed on master, released.
carried = {}
for entry in git("log", "--no-merges", "--format=%H%x09%B%x00", f"{last}..master", f"{last}..origin/master", f"{last}..origin/staging").split("\x00"):
    sha, _, body = entry.strip().partition("\t")
    for n in map(int, re.findall(NAMING, body)):
        carried.setdefault(n, sha)
STAGES = ("committed", "green", "landed", "released")


# Every carried commit comes after the last release, so it landed when origin/master's commits since that release hold it:
# one git call, as each of a dozen spawns cost about a second at load 200 on 11-25.
landed_since = set(git("rev-list", f"{last}..origin/master").split())


def green_at(sha):
    # #853 folded the Mago workflow into PHP# on 11-26, so a newer commit runs PHP# alone, and an older one ran both.
    runs = [r for r in runs_by_sha.get(sha, []) if r["workflowName"] in ("PHP#", "Mago")]
    passed = {r["workflowName"] for r in runs if r["conclusion"] == "success"}
    return "PHP#" in passed and passed == {r["workflowName"] for r in runs}


def stage_index(sha):
    if sha in landed_since:
        return 2
    return 1 if green_at(sha) else 0


reached = {n: stage_index(sha) for n, sha in carried.items()}
share = sum(s + 1 for s in reached.values()) / (len(STAGES) * len(reached)) if reached else 0
staged = ", ".join(f"{sum(1 for s in reached.values() if s >= k)} {STAGES[k]}" for k in range(1, 3))

# The next version as `sharp/bin/check --release` computes it: one patch past the newest tag, a tag whose release never
# published included (v0.7.0 on 11-24), or one minor when a pull request merged since that tag's commit has `!` before
# its title's colon. The status box and the release ETA both name it.
def next_version():
    # fetch_f already fetched every tag, so the local tags are origin's: an ls-remote and a second fetch here cost
    # 6.6 s at load 169 on 11-25.
    fetch_f.result()
    tagged = re.findall(r"^v\d+\.\d+\.\d+$", git("tag", "--list", "v*"), re.M)
    newest = max(tagged, key=version)
    major, minor, patch = version(newest)
    # Each merge since the tag is a first-parent commit of master whose body holds its pull request's title.
    merged = git("log", "--first-parent", "--format=%B", f"{newest}..origin/master")
    # A release is tagged before it is published, since RELEASE tags it and PUBLISH makes it public last (#789): a tag
    # nothing merged after and no published release names is the release in flight.
    if not merged.strip() and newest not in {r["tagName"] for r in releases}:
        return newest[1:]
    breaking = re.search(r"^[a-z]+(\([^)]*\))?!:", merged, re.M) is not None
    return f"{major}.{minor + 1}.0" if breaking else f"{major}.{minor}.{patch + 1}"


# next_version asks GitHub for the tags, so it runs beside the critical path's git calls, not before them.
flight_f = pool.submit(next_version)
since_last = (now - p(releases[-1]["publishedAt"])).total_seconds() / 3600 if releases else 0

# Each open blocking issue's, and each goal item's, place on its way to users: its newest commit that names it, on the
# checkout's local master, origin/master or its own issue/<n> branch, and whether that commit passed, landed on
# master and shipped in a release. The first stage it hasn't reached is what blocks it.
# origin/issue/<n> is the remote-tracking ref every lane's `git fetch` already updates, so no fetch runs here.
tags = [r["tagName"] for r in releases]
def stage(issue):
    n = issue["number"]
    own = f"origin/issue/{n}"
    refs = ["master", "origin/master"] + ([own] if git("rev-parse", "--verify", "--quiet", own).strip() else [])
    # A loop change that only names an issue builds none of it: on 12-15 03:0xZ the board called #2699, #2724 and #2726
    # shipped in v0.16.44 because ad9ae4e7296, the server design, named them, and on 12-16 08:0xZ it called #2703 landed
    # because 41fa9510ff9, a retro's `chore:` commit, named it.
    named = git("log", "--format=%H %s", f"--since={issue['createdAt']}", "-E", f"--grep=#{n}([^0-9]|$)", *refs).splitlines()
    loop_change = re.compile(r"^chore[(:]|^Merge pull request #\d+ from [^/]+/chore/")
    sha = next((line.split(" ", 1)[0] for line in named if not loop_change.match(line.split(" ", 1)[1])), "")
    if not sha:
        return "", "no commit"
    green = green_at(sha)
    landed = subprocess.run(["git", "-C", str(REPO), "merge-base", "--is-ancestor", sha, "origin/master"]).returncode == 0
    released = subprocess.run(["git", "-C", str(REPO), "merge-base", "--is-ancestor", sha, tags[-1]]).returncode == 0 if tags else False
    release_tag = git("tag", "--contains", sha, "--sort=v:refname", "--list", "v*").split()[0] if released else None
    where = f"shipped in {release_tag}" if release_tag else "landed, not released" if landed else "green, NOT LANDED" if green else "committed, not green"
    # An issue whose newest commit shipped and that is still open is either fixed, so it closes, or not, so its next
    # cost needs a commit: on 11-25 #373, #516 and #685 sat open as "shipped" for days (session review), and on 12-14
    # goal item #2590 shipped in v0.16.9 at 17:56Z while the goal board called it past due in no lane until 18:54Z.
    # An issue updated after that release was verified and briefed on it, as #373 was on 0.7.5 at 11-25 02:34.
    shipped = next((r["publishedAt"] for r in releases if r["tagName"] == release_tag), None)
    act = ", ACT FIRST: verify it on that release, then close it or brief what is left" if release_tag and (
        not shipped or p(issue["updatedAt"]) <= p(shipped)) else ""
    return sha, where + act


def stage_of(issue):
    n = issue["number"]
    sha, where = stage(issue)
    if not sha:
        # SKILL.md section 1 step 6: a blocking issue with no commit leads its lane's batch; #375 sat in none from 11-17.
        queued = re.search(rf"#{n}\b", STATE.read_text()) if STATE.is_file() else None
        return f"  #{n}: no commit" + ("" if queued else ", ACT FIRST: no lane in state.md holds it; it leads a lane's batch")
    return f"  #{n} {sha[:11]}: {where}"


critical = list(pool.map(stage_of, sorted(blocking, key=lambda i: i["number"])))
flight = flight_f.result()
# A staging run lands its tree on master and publishes its release (#843), so master holding commits past the last
# release with no staging run going means a staging run landed and its release failed: that run is the critical path.
unreleased = int(git("rev-list", "--count", "--no-merges", f"{last}..origin/master").strip() or 0)
# Since 12-18 (#3080) each push to master starts its release run, so commits past the last release with no release
# run going mean that release run failed.
in_flight = any(r["workflowName"] == "Release" and r["status"] != "completed" for r in listed)
tip = git("rev-parse", "origin/master").strip()
landed_red = any(r["workflowName"] == "Release" and r["headSha"] == tip and r.get("conclusion") == "failure" for r in listed)
if unreleased and not in_flight:
    critical.append(f"  master holds {unreleased} commit{'s' * (unreleased != 1)} no release holds, " + (
        "and their release run failed: fix it forward at its root" if landed_red
        else "and the next land push's release carries them"))

speed = json.loads(SPEED.read_text()) if SPEED.is_file() else {}
print("STATUS, from GitHub and git now:")
print(f"  box: {flight}: {share * 100:.0f}% done, {(now - START).total_seconds() / 3600:.1f} h in")
print(f"  ALL {bar(len(closed) / (len(closed) + len(open_)))}  {len(closed)} of {len(closed) + len(open_)} issues "
      f"closed, ETA {eta_all}")
print(f"  {flight} {bar(share)}  carries {len(reached)} issues: {staged}, 0 released; {last} published {since_last:.1f} h ago")
# Server counts the capabilities a Laravel app needs, from proposals/laravel-parity.md: each `- ` line under
# "Shipped:" is one shipped on a release, and each numbered line under "Missing" one not yet shipped. It counted
# closed `server` issues until 12-10, and read 41 of 41 while 19 capabilities had no library (the language owner,
# 12-10: "our server is complete when it can replace LARAVEL, not when it can do a simple request"; retro 12-10
# 21:59Z, finding 3). A numbered line whose issue closed is shipped too, since an issue closes only on the release
# that carries it, its repro rerun there: on 12-14 #2725 and #2729 closed on v0.16.18 at 19:2xZ and 19:4xZ, their
# lines stayed under "Missing", and the bar read 35 of 54 through the language owner's 21:50Z question.
parity = (LOOP / "proposals/laravel-parity.md").read_text().split("\n")
shipped_at = parity.index("Shipped:")
missing_at = next(i for i, text in enumerate(parity) if text.startswith("Missing"))
numbered = [re.search(r"\(#(\d+)\)", text) for text in parity[missing_at:] if re.match(r"\d+\. ", text)]
closed_lines = sum(1 for found in numbered if found and everything.get(int(found[1]), {}).get("state") == "CLOSED")
capabilities_shipped = sum(1 for text in parity[shipped_at:missing_at] if text.startswith("- ")) + closed_lines
capabilities_missing = len(numbered) - closed_lines
capabilities = capabilities_shipped + capabilities_missing
print(f"  Server {bar(capabilities_shipped / capabilities)}  {capabilities_shipped} of {capabilities} Laravel "
      f"capabilities shipped, {capabilities_missing} missing")
# Concurrency is the Goal's second item (state.md), so its slices get a bar of their own, each shipped once its issue
# closed on a release: on 12-14 21:50Z the language owner asked "what's the progress of multithereaded fucking work",
# which no bar showed.
slices = re.findall(r"(?m)^## (S\d+): .*? \(#(\d+)\), due (\d\d-\d\d \d\d:\d\dZ)",
                    (LOOP / "proposals/concurrency-slices.md").read_text())
slices_shipped = [s for s in slices if everything.get(int(s[1]), {}).get("state") == "CLOSED"]
slice_next = next((f"; {s[0]} due {s[2]}" for s in slices if s not in slices_shipped), "")
if slices:
    print(f"  Concurrency {bar(len(slices_shipped) / len(slices))}  {len(slices_shipped)} of {len(slices)} slices "
          f"shipped{slice_next}")
# The server is complete only when the migrating app holds no Laravel, as the migrator counts it under "## Laravel
# left in the app": a library PHP# ships that the app doesn't use yet replaces nothing (the language owner, 12-13).
left_at = parity.index("## Laravel left in the app")
left = [text[2:] for text in parity[left_at:] if text.startswith("- ")]
print(f"  Laravel left in the app: {'; '.join(left) or 'none'}")


# The goal board: each goal item, a missing capability in laravel-parity.md or a slice in concurrency-slices.md, with
# its design, lane, pull request and due date, and one GOAL line for each item past due, without a design, in no lane's
# `now` or stamped first `next`, or with nothing new on its issue or pull request for 2 h. Only these two files list
# goal items: on 12-14 the eight missing capabilities sat in lanes' `open:` fields, which unowned() counted as held,
# and concurrency slice 1 passed its due time with no alarm (process review 12-14, P2, approved by jarvis).
def goal_items():
    slices = (LOOP / "proposals/concurrency-slices.md").read_text().split("\n")
    items, unread = [], []
    for text in parity[missing_at:left_at]:
        if not re.match(r"\d+\. ", text):
            continue
        # A numbered line the pattern can't read is named on the board, never dropped or raised: on 12-14 a parity line
        # without its issue number raised a TypeError here, and the whole tick report printed nothing.
        found = re.match(r"\d+\. (?:\(#(\d+)\) )?(.*?)(?: \(#(\d+)\))?\.$", text)
        if not found or not (found[1] or found[3]):
            unread.append(text[:70])
        else:
            # A design small enough to decide in its brief is that brief, as #2725's forwarded headers were on 12-14.
            design = re.search(r"design: (proposals/\S+\.md|the Agent Brief on #\d+)", text)
            items.append({"number": int(found[1] or found[3]), "name": found[2][:60], "due": None,
                          "design": design[1] if design else None})
    for text in slices:
        found = re.match(r"## (S\d): (.*?) \(#(\d+)\), due (\d\d)-(\d\d) (\d\d):(\d\d)Z", text)
        if found:
            due = now.replace(month=int(found[4]), day=int(found[5]), hour=int(found[6]), minute=int(found[7]),
                              second=0, microsecond=0)
            items.append({"number": int(found[3]), "name": f"concurrency {found[1]}: {found[2]}"[:60], "due": due,
                          "design": "proposals/concurrency-slices.md"})
    return items, unread


def goal_board():
    items, unread = goal_items()
    lanes = {}
    for text in STATE.read_text().splitlines():
        lane = re.match(r"- (engine|laws|speed):", text)
        if lane:
            fields = {f.split(":", 1)[0].strip(): f.split(":", 1)[1] for f in text.split("|") if ":" in f}
            now_held = re.findall(r"#(\d+)", fields.get("now", ""))
            # A lane builds whole features, each one brief that holds several goal items (the language owner, 12-15:
            # "an agent can fully implement a FULL feature"), so every item its column names is held, the members a
            # feature lists in its parentheses included.
            next_held = re.findall(r"#(\d+)", fields.get("next", ""))
            for number in now_held:
                lanes[int(number)] = f"{lane[1]} now"
            for number in next_held:
                lanes.setdefault(int(number), f"{lane[1]} next")
    issues = {i["number"]: i for i in gh("issue", "list", "--repo", "heyJordanParker/php-sharp", "--state", "all",
                                         "--limit", "300", "--search", " ".join(f"#{i['number']}" for i in items) or "#0",
                                         "--json", "number,state,createdAt,updatedAt")}
    pulls = {int(m[1]): pr for pr in gh("pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open", "--json",
                                         "number,headRefName,updatedAt")
             for m in [re.match(r"issue/(\d+)", pr["headRefName"])] if m}
    rows, alarms, undesigned = [], [], []
    # Each item's stage runs its git commands at once with the others': run one after another, nine items' stages took
    # 12.9 s of a 24.5 s report at load 200 on 12-14 21:0xZ, each process start slow under that load (TICK INPUT MISSING).
    staged = dict(zip((n for n in issues if issues[n].get("state") != "CLOSED"),
                      pool.map(stage, (i for i in issues.values() if i.get("state") != "CLOSED"))))
    # A server item builds on master, since no server issue waits on concurrency (loop.md section 6): on 12-15 #2699's
    # store was built on S2's issue/2703 from 06:09Z, took five Brief updates on S2's async rules, and waited on S2 until
    # the language owner asked at 10:36Z why the async work blocked the server (retro 10:51Z, finding 1).
    slice_refs = [f"origin/issue/{item['number']}" for item in items if item["due"]]

    def stacked_on(n):
        for ref in slice_refs:
            base = git("merge-base", f"origin/issue/{n}", ref).strip()
            if base and subprocess.run(["git", "-C", str(REPO), "merge-base", "--is-ancestor", base, "origin/master"]).returncode:
                return ref.removeprefix("origin/")
        return None
    server = [item["number"] for item in items if not item["due"] and issues.get(item["number"], {}).get("state") == "OPEN"]
    stacked = dict(zip(server, pool.map(stacked_on, server)))
    for item in items:
        n = item["number"]
        issue, pull = issues.get(n, {}), pulls.get(n)
        if issue.get("state") == "CLOSED":
            continue
        why = []
        if item["due"] and now > item["due"]:
            why.append(f"past due {item['due']:%m-%d %H:%M}Z")
        if not item["design"]:
            why.append("no design")
        # A held item's progress is its builder's, whose idle minutes the tick reports, as a Kanban board ages no card a
        # worker holds: on 12-15 "nothing new since" named the six items PRs #2811 and #2815 built in every tick report
        # (retro 06:47Z, finding 2).
        if n not in lanes:
            why.append("in no lane's column")
        if stacked.get(n):
            why.append(f"built on concurrency's {stacked[n]}: rebuild it on master")
        # An item with no design, no lane and no pull request is one of many waiting on a design, so it is counted on one
        # line: on 12-14 19 such rows pushed the report past the 9,000 characters a hook shows (TICK INPUT MISSING).
        if why == ["no design", "in no lane's column"] and not pull and not item["due"]:
            undesigned.append(f"#{n}")
            continue
        where = staged[n][1] if issue else "no issue"
        # The board row below says what to do, so the alarm names the stage alone: on 12-15 five shipped items said it
        # twice each and the report passed 9,000 characters.
        if "ACT FIRST" in where:
            why.append(where.split(", ACT FIRST")[0])
        if why:
            alarms.append(f"#{n} {', '.join(why)}")
        rows.append(f"    #{n} {item['name']} | due {item['due']:%m-%d %H:%M}Z" if item["due"] else f"    #{n} {item['name']} | no due date")
        rows[-1] += (f" | design {item['design'] or 'none'} | {lanes.get(n, 'no lane')}"
                     f" | {f'PR #{pull['number']}' if pull else 'no PR'} | {where}")
    alarms[:0] = [f"laravel-parity.md has a numbered line with no issue number, so the board can't read it: {text}"
                  for text in unread]
    if undesigned:
        alarms.insert(0, f"{len(undesigned)} items with no design, no lane and no PR: design them together in proposals/server.md, each slice one brief: {' '.join(undesigned)}")
    # maintain_tick.py's unowned() reads the goal items from here, so these two files have one reader.
    (RECORDS / "goal.json").write_text(json.dumps([item["number"] for item in items]))
    print("GOAL, ACT FIRST: " + "; ".join(alarms) if alarms else "GOAL: every goal item is designed and held")
    print("  board:\n" + "\n".join(rows))


goal_board()
print("CRITICAL PATH, each open blocking issue's newest commit:")
print("\n".join(critical) or "  no blocking issue open")
print(f"TARGETS, beneath architecture and vision, last 24 h: {recent} releases shipped {len(shipped)} issues "
      f"and {len(commit_waits)} commits")
# Goal 3 h since 12-03, the language owner: "let's aim for 3 hours now"; it was 6 h, met at 5.4 h.
print(line("issue filed->shipped, median", st.median(issue_waits) if issue_waits else None, 3, " h"))
print(line("commit->shipped, median", st.median(commit_waits) if commit_waits else None, 20, " min"))
print("  by release: " + ", ".join(f"{tag} {mean:.0f} min" for tag, _, mean, _ in per_release[-5:]))
unanchored = speed.get("unanchored")
# The language owner, 11-28: the wait from editing one file to `mago compile`'s whole result, analysis, laws and hosts,
# on the frozen project, under 300 ms. speed.php --project writes it as wall_s; the 11-23 reading has no wall_s, since it
# measured CPU without the hosts (12.3 s wall on 0.6.52).
for name, key, target, unit in (("edit to feedback", "wall_s", 0.3, " s"), ("edit peak memory", "peak_mib", 700, " MiB")):
    # Each reading names the release it measured, so a number older than the newest release shows as such: on 11-29 the
    # 11-23 reading of edit peak memory showed as today's for six days (census.py now measures each release).
    source = speed.get("release") or "11-23's 0.6.52, no release since measured"
    # A reading of an older release than the newest is STALE, named with every release since: on 12-07 the report showed
    # v0.13.149's reading as current while v0.13.150 to v0.13.154 shipped unmeasured, since speed.php's reset failed on
    # every run (#2119), and nothing said so (retro 12-05 14:2xZ, finding 5).
    unmeasured = tags[tags.index(source) + 1:] if source in tags else []
    stale = f", STALE: {len(unmeasured)} releases since, {unmeasured[0]} to {unmeasured[-1]}, unmeasured" if unmeasured else ""
    if unanchored or speed.get(key) is None:
        print(f"  {name}: NOT MEASURED / {target}{unit}, {unanchored or source}")
    else:
        print(line(name, speed.get(key), target, unit) + f", measured on {source}{stale}")
# A STALE reading is a red check, not a note: from v0.13.456 to v0.16.68 every release measurement stopped at a 404,
# since the release archive was renamed, and the report showed STALE for three weeks while no tick acted (12-15, the
# language owner: "our speed targets are not nice to have"). So two or more unmeasured releases put an ACT FIRST line.
if len(unmeasured) >= 2:
    print(f"  MEASUREMENT STALE, ACT FIRST: {len(unmeasured)} releases since {source} are unmeasured: read the test host's "
          f"~/measure-{unmeasured[-1]}.log and fix its first error this tick")
# Edit to feedback trends by its own seconds, the time a user waits: the language owner, 12-08, "I care about SPEED.
# That's measured in TIME. Not instructions." Instructions retired stay the count SPEED gates a pull request on, which
# load can't move, and never appear in a report.
UNTRENDED = set()
# A run's wall time, its jobs' CPU summed, and its largest job's peak memory. The owner set the 2 minutes, and on 11-28
# 10 CPU-minutes (2 minutes on 5 cores) and 5 GiB.
for kind, (count, wall, cpu_min, peak_gib) in ci_runs.items():
    age = f", median of {count} green runs in 24 h"
    print(line(f"CI run, {kind}", wall, 2, " min") + age)
    print(line(f"CI CPU, {kind}", cpu_min, 10, " CPU-min") + age)
    print(line(f"CI peak memory, {kind}", peak_gib, 5, " GiB") + age)
# The language owner's standing rule of 11-24: every verification loop an agent runs ends within 5 minutes, since an
# agent can't debug a loop of 20 or 40 minutes. sharp/bin/record logs each local build, test and measurement in
# builds.jsonl; a top-level run (no parent) of the last 24 hours outside CI is one loop, and the longest one is the target.
# The lanes build on the test host, so census.py copies its log beside this one as builds-host.jsonl.
day = (now - dt.timedelta(hours=24)).isoformat()


def lines_from_end(log, block=1 << 20):
    """The lines of `log`, last first, read 1 MiB at a time from its end: builds-host.jsonl reached 212 MB on 12-11,
    and reading it whole each report at load 101 took the report past its 30 s limit."""
    with log.open("rb") as f:
        end = f.seek(0, 2)
        rest = b""
        while end > 0:
            start = max(0, end - block)
            f.seek(start)
            parts = (f.read(end - start) + rest).split(b"\n")
            rest, end = parts[0], start
            yield from (line.decode() for line in reversed(parts[1:]) if line)
        if rest:
            yield rest.decode()


CHILD = re.compile(r'^\{"id":"[^"]*","parent":"([^"]+)"')


def recent_rows(log, since, children):
    """The top-level rows of `log` written since `since`, read from its end: each log only grows, one row a finished run
    in the order runs end, so a top-level row that started 6 hours before `since` ends the read. Parsing all 46,398
    rows of builds-host.jsonl cost 7.7 of the report's 18.9 s on 12-03, and the 77,172 rows of a day's lane builds
    cost 9.4 of its 29.9 s on 12-18, while the report reads only the top-level rows and the slowest one's children.
    So a child row, which sharp/bin/record writes with `id` then `parent` first, is kept unparsed in `children` under
    its parent's id."""
    rows = []
    for text in lines_from_end(log):
        child = CHILD.match(text)
        if child:
            children.setdefault(child.group(1), []).append(text)
            continue
        # A row cut short, as the test host's log held at line 114,341 on 12-11 22:13Z, is printed and left out, as
        # Fluent Bit counts a line its parser refuses and reads on, so one bad row never stops the report.
        try:
            row = json.loads(text)
        except json.JSONDecodeError:
            print(f"  {log.name}: a row that isn't JSON, left out: {text[:60]}")
            continue
        if row.get("start", "") < since:
            if row.get("start", "") < (dt.datetime.fromisoformat(since) - dt.timedelta(hours=6)).isoformat():
                break
            continue
        rows.append(row)
    return rows


CHILDREN = {}
ROWS = [row for log in (RECORDS / "builds.jsonl", RECORDS / "builds-host.jsonl") if log.is_file()
        for row in recent_rows(log, day, CHILDREN)]
loops = [row for row in ROWS if not row.get("parent") and not row.get("ci") and row.get("start", "") >= day
         and row.get("wall_s")]
slowest = max(loops, key=lambda row: row["wall_s"], default=None)
# 3 minutes since 12-04 08:1xZ, 5 before: the language owner, "3 is the acceptable zone for long running stuff". The
# slowest loop that day, sharp/bin/build-mago at 05:13Z, took 5.0 min: met under 5, 1.7x off under 3.
print(line("longest local loop, last 24 h", slowest["wall_s"] / 60 if slowest else None, 3, " min")
      + (f", {slowest['name']} at {slowest['start'][11:16]}Z" if slowest else ""))
# Each block of that loop, its direct children in builds.jsonl, with the CPU it used, so the block that cost the loop
# shows by name.
if slowest:
    children = [row for row in map(json.loads, CHILDREN.get(slowest["id"], ())) if row.get("wall_s")]
    shown = {}
    for row in sorted(children, key=lambda r: (-r["wall_s"], -(r.get("cpu_s") or 0))):
        shown.setdefault((row["name"], round(row["wall_s"])), row)
    for row in list(shown.values())[:6]:
        cpu = f", {row['cpu_s'] / 60:.1f} CPU-min" if row.get("cpu_s") is not None else ""
        print(f"    block {row['name']}: {row['wall_s'] / 60:.1f} min wall{cpu}")
# How much of the machine the loops used: a loop that kept under one core busy spent its time waiting on the builds
# and the Mac runner beside it, so its cause is the machine's load, never its own work (11-25: build-mago 310 min wall,
# 0.29 of 12 cores busy at load 194). Over 5 minutes, the share of wall time that was waiting.
over = [row for row in loops if row["wall_s"] > 300 and row.get("cpu_s") is not None]
if over:
    # A loop's CPU counts every core, so its cores busy is CPU over wall, never a share of the wall that waited.
    busy = sum(row["cpu_s"] for row in over) / sum(row["wall_s"] for row in over)
    worst = slowest if slowest.get("cpu_s") is not None else over[0]
    print(f"  local loops over 5 min, last 24 h: {len(over)} of {len(loops)}, {busy:.2f} cores busy on average; "
          f"the longest kept {worst['cpu_s'] / worst['wall_s']:.2f} of {worst.get('cores', '?')} cores busy at load {worst.get('load') or 0:.0f}")
# Mac minutes a superseded run cancelled after its Mac job had started: the one Mac runner's time thrown away.
cancelled = sum((p(j["completedAt"]) - p(j["startedAt"])).total_seconds() / 60
                for r in all_runs if r.get("createdAt", "") >= day and r["status"] == "completed"
                for j in jobs(r) if on_mac(j) and j.get("conclusion") == "cancelled" and j.get("startedAt") and j.get("completedAt")
                and p(j["completedAt"]) > p(j["startedAt"]))
print(f"  Mac minutes cancelled, last 24 h: {cancelled:.0f} min")
HOST_BUILDS = LOOP / "host-builds.json"
host = json.loads(HOST_BUILDS.read_text()) if HOST_BUILDS.is_file() else {}
print(line("build folders on the test host", host.get("gib"), 10, " GiB")
      + (f", counted {(now.timestamp() - host["at"]) / 60:.0f} min ago" if host.get("gib") is not None else ""))
# Merge speed, the language owner's target of 11-25: how fast finished work lands and ships, so merge hell (stacked
# reruns, superseded and failed runs) shows as a number that must fall. Since #3080 (12-18) a change reaches master by
# sharp/bin/land, never by a pull request: its land head is pushed to master as it is, and landed.yml runs once for each
# push. So a change merged in the last 24 hours is a Landed run on master, merged at that run's creation, and its land
# branch is the one whose PHP# run checked the same commit. It is finished when its final head was pushed, read as the
# first PHP# run on that head; released when the first published release holds that commit. Its runs are every PHP#
# run on its land branch since that branch last landed, and each one past the first is a rerun of finished work. The
# pull request count read only the merged pull requests of 12-18 before 06:56Z, the last, and 2.6 for a day after.
checked_on = {r["headSha"]: r["headBranch"] for r in all_runs
              if r.get("workflowName") == "PHP#" and str(r.get("headBranch", "")).startswith("land/")}
landings = sorted((r for r in all_runs if r.get("workflowName") == "Landed" and r.get("headBranch") == "master"
                   and r.get("headSha") in checked_on and now - p(r["createdAt"]) < dt.timedelta(hours=24)),
                  key=lambda r: r["createdAt"])
merged_prs, landed_before = [], {}
for r in landings:
    branch = checked_on[r["headSha"]]
    merged_prs.append({"headRefOid": r["headSha"], "headRefName": branch, "mergedAt": r["createdAt"],
                       "createdAt": landed_before.get(branch, ""), "mergeCommit": {"oid": r["headSha"]}})
    landed_before[branch] = r["createdAt"]
finished_at = {}
for r in all_runs:
    if r.get("workflowName") == "PHP#" and str(r.get("headBranch", "")).startswith("land/") and r.get("createdAt"):
        finished_at[r["headSha"]] = min(finished_at.get(r["headSha"], r["createdAt"]), r["createdAt"])
published = {r["tagName"]: r["publishedAt"] for r in releases}
to_merged, to_released, runs_each = [], [], []
pr_runs = {}
for r in all_runs:
    if r.get("workflowName") == "PHP#" and str(r.get("headBranch", "")).startswith("land/"):
        pr_runs.setdefault(r.get("headBranch"), []).append(r.get("createdAt", ""))
for pr in merged_prs:
    done = finished_at.get(pr["headRefOid"])
    if not done:
        continue
    to_merged.append((p(pr["mergedAt"]) - p(done)).total_seconds() / 60)
    # The release logs above already name each release's commits, so no `git tag --contains` runs per pull request:
    # 40 of them, one after another, took the report past its 30 s limit at load 169 on 11-25.
    tag = released_in.get((pr.get("mergeCommit") or {}).get("oid"))
    shipped_at = published.get(tag) if tag else None
    if shipped_at:
        to_released.append((p(shipped_at) - p(done)).total_seconds() / 60)
    # Only the change's own runs: a thread can land twice from one `land/<thread>` branch (6649fe37-6l7 did on 12-18),
    # as a lane once reused its `issue/<n>` branch, and counting the earlier change's runs read #1288's one run as 11 on
    # 11-30.
    runs_each.append(sum(1 for created in pr_runs.get(pr["headRefName"], ()) if pr["createdAt"] <= created <= pr["mergedAt"]))
print(line("finished->merged, median", st.median(to_merged) if to_merged else None, 10, " min")
      + f", {len(to_merged)} changes landed in 24 h")
# Where finished work waits: each merged pull request's head was REVIEWed when its first REVIEW status was posted, so
# finished->merged splits into waiting for review and review->merged (the queue and its staging run). A merged head's
# statuses never change, so each is read once and kept in reviewed.json. On 12-02 finished->released rose 99.8 ->
# 140.5 min while finished->merged fell, and no number said which stage held it.
REVIEWED = RECORDS / "reviewed.json"
reviewed = json.loads(REVIEWED.read_text()) if REVIEWED.is_file() else {}


def review_at(sha):
    if sha not in reviewed:
        statuses = gh("api", f"repos/{R}/commits/{sha}/statuses")
        times = [s["created_at"] for s in statuses if s.get("context") == "REVIEW"] if isinstance(statuses, list) else []
        reviewed[sha] = min(times) if times else None
    return reviewed[sha]


heads = [pr for pr in merged_prs if finished_at.get(pr["headRefOid"])]
reviews = dict(zip((pr["headRefOid"] for pr in heads), pool.map(lambda pr: review_at(pr["headRefOid"]), heads)))
REVIEWED.write_text(json.dumps(reviewed))
to_review = [(p(reviews[pr["headRefOid"]]) - p(finished_at[pr["headRefOid"]])).total_seconds() / 60 for pr in heads if reviews[pr["headRefOid"]]]
review_to_merged = [(p(pr["mergedAt"]) - p(reviews[pr["headRefOid"]])).total_seconds() / 60 for pr in heads if reviews[pr["headRefOid"]]]
if to_review:
    print(f"    stages of finished->merged: finished to REVIEW {st.median(to_review):.1f} min, REVIEW to merged"
          f" {st.median(review_to_merged):.1f} min, medians of {len(to_review)} reviewed of {len(heads)}")
print(line("finished->released, median", st.median(to_released) if to_released else None, 20, " min")
      + f", {len(to_released)} of them released")
print(line("CI runs per merged pull request, mean", st.mean(runs_each) if runs_each else None, 1, ""))

# Every run appends its numbers here, so how a target moved is read from this file, never recalled.
# Each target against its value 24 hours ago: a target that rose is a red check, worked before anything else.
day_ago = (now - dt.timedelta(hours=24)).isoformat()
earlier = [json.loads(row) for row in HISTORY.read_text().splitlines()] if HISTORY.is_file() else []

# Each target's own value nearest 24 h ago, among the rows that measured it. One shared row left a target added after
# that row, or unmeasured in it, at "none" for a day (longest local loop, 11-24 to 11-25).
def day_old(name):
    rows = [(abs((p(row["at"]) - (now - dt.timedelta(hours=24))).total_seconds()), row["targets"][name])
            for row in earlier if row["targets"].get(name) is not None and row["at"] <= now.isoformat()]
    near = min(rows, default=None)
    return near[1] if near and near[0] <= 6 * 3600 else None


print("TREND, each target against 24 h ago:")
for name, value in measured.items():
    if name in UNTRENDED:
        continue
    before = day_old(name)
    if value is not None and before is None:
        first = next((row["at"] for row in earlier if row["targets"].get(name) is not None), None)
        print(f"  {name}: first measured {first[5:10]} {first[11:16]}Z" if first else f"  {name}: first measured now")
    # ROSE means at or above every value of the 6 days before the last 24 h, and fell at or below every one: a rise of 2% over one
    # point 24 h ago marked 9 of 15 targets ROSE on 12-14 while 2 of them sat inside their week's range (process review
    # 12-14, P6).
    week = [row["targets"][name] for row in earlier if row["targets"].get(name) is not None
            and now - dt.timedelta(days=7) <= p(row["at"]) <= now - dt.timedelta(days=1)]
    if value is not None and before is not None:
        print(f"  {name}: {before} -> {value} {'ROSE' if week and value >= max(week) else 'fell' if week and value <= min(week) else 'held'}")
with HISTORY.open("a") as history:
    history.write(json.dumps({"at": now.isoformat(), "targets": measured}) + "\n")


# A release's ETA. Every push to master publishes from its own run (#718): that run's MACOS job tests, then builds the
# Mac release binary, and RELEASE tags the commit once every check passes. master's push runs run one at a time, so
# the oldest unfinished one publishes next, after any other run's Mac job holding the one Mac runner. Each Mac step
# left counts at its median in the last five green MACOS jobs, a run before #718 adding its separate Mac asset job.
# The status report copies this line, and no reply works a clock time out by hand.
def release_eta():
    green = sorted((j for r in recorded.values() for j in r["jobs"] if j.get("conclusion") == "success" and j.get("steps")
                    and (j["name"] == "MAC_TESTS" or "apple-darwin" in j["name"])), key=lambda j: j["completedAt"])
    took = lambda j: (p(j["completedAt"]) - p(j["startedAt"])).total_seconds() / 60
    kind = lambda j: "MAC_TESTS" if j["name"] == "MAC_TESTS" else "asset"
    # A release build from before #952 also ran the tests, 55 to 65 min against 29 after, so only one since the first
    # MAC_TESTS job counts.
    split = min((j["startedAt"] for j in green if kind(j) == "MAC_TESTS"), default=None)
    green = [j for j in green if kind(j) == "MAC_TESTS" or (split and j["startedAt"] >= split)]
    whole ={k: st.median([took(j) for j in green if kind(j) == k][-5:] or [0]) for k in ("MAC_TESTS", "asset")}
    steps = {}
    for k in ("MAC_TESTS", "asset"):
        for job in [j for j in green if kind(j) == k][-5:]:
            for step in job["steps"]:
                # A pull request's run skips the release build, which then records 0 minutes, so only a step that
                # ran counts toward its median.
                if step.get("conclusion") == "success" and step.get("startedAt") and step.get("completedAt"):
                    steps.setdefault((k, step["name"]), []).append(took(step))

    # A running job has each step not yet finished left at that step's median, and the running step its median less
    # the time it has run. A step past its median has no estimate, so it counts as the minutes it is overdue, which the
    # ETA line names: the whole job's median less its elapsed time read "5 min left" for an hour on 11-24, and a floor of
    # 1 min read "1 min left" for 20 minutes on 11-24 while the Mac release build ran 20 minutes past its median.
    def left_of(job):
        if job is None or job.get("status") == "completed":
            return 0.0, 0.0
        if job.get("status") != "in_progress" or not job.get("startedAt"):
            return whole[kind(job)], 0.0
        rest = over = 0.0
        for step in job.get("steps", []):
            median = st.median(steps.get((kind(job), step["name"]), [0]))
            if step["status"] == "in_progress" and step.get("startedAt"):
                ran = (now - p(step["startedAt"])).total_seconds() / 60
                rest += max(median - ran, 0)
                over += max(ran - median, 0)
            elif step["status"] != "completed":
                rest += median
        return rest, over

    # A run whose head the newest release tags has published already and only finishes its last jobs: on 11-26 the line
    # named 0.8.24's and 0.8.25's estimate from runs that had each just published the release before.
    published = git("rev-list", "-n", "1", releases[-1]["tagName"]).strip() if releases else ""
    # Since #1023 only the Release workflow, which queue.yml starts on master, publishes: on 11-28 the line read "no
    # staging run is open" while run 46144351603 built 0.8.63.
    # Only a run on master publishes: on 12-14 this line timed 0.15.0 from run 49301015247, a builder's dispatch on the
    # scratch branch issue/2686-scratch-fix that proves a workflow change and stops after the engine.
    pushes = sorted((r for r in listed if r["workflowName"] == "Release" and r["status"] != "completed"
                     and r["headSha"] != published and r.get("headBranch") == "master"), key=lambda r: r["createdAt"])
    ended = [r for r in all_runs if r.get("headBranch") == "master"]
    # A failed release run means the next one fails the same way until its fix lands: on 12-14 this line timed 0.15.0
    # from a run on c7009b50dc9 that lacked #2686's fix, after four runs had failed on it (process review 12-14, P3).
    ended = sorted((r for r in ended if r["workflowName"] == "Release" and r["status"] == "completed"
                    and (not releases or r["createdAt"] > releases[-1].get("publishedAt", ""))), key=lambda r: r["createdAt"])
    if ended and ended[-1].get("conclusion") == "failure" and not any(r["createdAt"] > ended[-1]["createdAt"] for r in pushes):
        return f"  release ETA: none: the last release run failed, and no release publishes {flight} until its fix lands"
    if not pushes:
        # queue.yml starts a release only once a pull request merged since the newest release has a `## Changelog`
        # section, so a line that only names queue.yml hid a held 0.9.6 for 80 minutes on 12-01 (#1414 and #1416 merged
        # with none). The line says when the queue holds it, as the queue's own log does.
        since = releases[-1].get("publishedAt") if releases else None
        merged = json.loads(subprocess.run(
            ["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "merged", "--limit", "100",
             "--search", f"merged:>={since}", "--json", "body"], capture_output=True, text=True, timeout=30).stdout or "[]") if since else []
        if merged and not any(re.search(r"^## Changelog", pr["body"] or "", re.M) for pr in merged):
            return (f"  release ETA: held: none of the {len(merged)} pull requests merged since {releases[-1]['tagName']} has a "
                    f"## Changelog section, so queue.yml starts no release of {flight}")
        return f"  release ETA: no release run is open; queue.yml starts the one that publishes {flight}"
    # A push run with a failed job publishes nothing, so the release comes from the next one: on 11-25 run 45554410438
    # failed IMAGE (linux/arm64) on a GitHub outage, and the line still timed 0.8.1 from it.
    publishing = [(r, j) for r, j in zip(pushes, pool.map(jobs, pushes)) if not any(x.get("conclusion") == "failure" for x in j)]
    if not publishing:
        return f"  release ETA: every open release run has a failed job; queue.yml starts the one that publishes {flight}"
    run, run_jobs = publishing[0]
    mac = next((j for j in run_jobs if j["name"] == "MAC_TESTS"), None)
    separate = next((j for j in run_jobs if j["name"].endswith("aarch64-apple-darwin (macos-arm64-local)")), None)
    (mac_left, mac_over), (asset_left, asset_over) = left_of(mac), left_of(separate)
    left, over = mac_left + asset_left, mac_over + asset_over
    # The release build starts once every check passes (#952), so a run whose MAC_TESTS runs has the whole release
    # build still to come: on 11-27 the line read "51 min of Mac work left" for an hour, finding no `MACOS` job.
    if separate is None:
        left += whole["asset"]
    # A run still waiting in master's group has no Mac job yet, so its whole Mac work is left: on 11-25 the pending run
    # after a failed one read "0 min of Mac work left".
    unstarted = mac is None and separate is None
    # The one Mac runner takes queued jobs in no set order, so another run's MACOS job that holds it now runs first.
    # Each open run's jobs is one GitHub call, so they run at once on the pool.
    others = [o for o in listed if o is not run and o["status"] != "completed" and o["workflowName"] == "PHP#"]
    ahead = max((left_of(held)[0] for other_jobs in pool.map(jobs, others)
                 for held in other_jobs if on_mac(held) and held.get("status") == "in_progress"), default=0)
    # A run whose Mac jobs are running, or have all ended, waits for no other run's Mac job: on 11-25 the 0.7.5 run's
    # RELEASE was publishing while the line read "64 min ahead".
    if any(j and j.get("status") == "in_progress" for j in (mac, separate)) or (not unstarted and all(
            j is None or j.get("status") == "completed" for j in (mac, separate))):
        ahead = 0
    eta = now + dt.timedelta(minutes=left + ahead)
    late = f", its running Mac step {over:.0f} min past its median, so this is the earliest it can publish" if over >= 1 else ""
    # The run publishes the tree of its own commit, so it carries only the landed issues that commit holds: on 11-25 the
    # 01:08 push run carried one of ten landed issues while the report said it carried all ten.
    holds = set(git("rev-list", f"{last}..{run['headSha']}").split())
    carried_here = sum(1 for sha in carried.values() if sha in holds)
    landed_count = sum(1 for sha in carried.values() if sha in landed_since)
    # The run's batch waits on staging, so it carries issues before they land: the count is of every issue since the
    # last release, as the release's progress bar counts them.
    return (f"  release ETA: {flight} {eta:%m-%d %H:%M}Z, its release run carrying {carried_here} of the "
            f"{len(carried)} issues since {last}, {landed_count} landed ({left:.0f} min of Mac work left, another run's Mac job {ahead:.0f} min ahead{late})")


print(release_eta())
asked = [f"#{i['number']} since {c['createdAt'][11:16]}Z" for i in ((questions_f.result() or {}).get("data", {}).get("repository", {}).get("issues", {}).get("nodes", []))
         for c in i["comments"]["nodes"] if not c["body"].lstrip().startswith("> *This was generated by AI during triage.*")
         and re.search(r"(?im)^\W*question", c["body"])]
if asked:
    print(f"  ACT FIRST, a builder's question unanswered: {', '.join(asked)}")

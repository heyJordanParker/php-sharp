#!/usr/bin/env python3
import concurrent.futures
import datetime
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import time



def private(key):
    """One of the loop's private settings, which `.claude/settings.local.json`'s env holds outside the repository, so
    the repository names no machine, path or person (proposals/test-host.md, accepted by jarvis 12-14)."""
    value = os.environ.get(key)
    if not value:
        sys.exit(f"{key} is not set. Add it to .claude/settings.local.json's env, and in a worktree link that file "
                 "from the main checkout's .claude/.")
    return os.path.expanduser(value)


LOOP = private("SHARP_LOOP")
sys.path.append(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "loop"))
import records
HOST = private("SHARP_HOST")
FROZEN = private("SHARP_FROZEN")
STATE = os.path.join(LOOP, "state.md")
HOST_DOWN = os.path.join(LOOP, "host.down")
# What only the test host runs: the frozen project and a command sent to it. CI's SPEED job runs benchmark/speed.php
# under cachegrind and uploads its callgrind profile, so a brief that counts or profiles from staging runs nothing on
# the test host: on 12-14 #2648's brief was refused for `speed.php`, then `callgrind`, and took three posts (retro
# 06:47Z, finding 3).
HOST_ONLY = re.escape(FROZEN) + r"|ssh \"\$SHARP_HOST\" '|ssh " + re.escape(HOST) + " '"
# Claude Code names a project's transcript folder after the project's path, each `/` a `-`.
PROJECT = os.environ.get("CLAUDE_PROJECT_DIR") or os.path.dirname(os.path.dirname(os.path.dirname(os.path.realpath(__file__))))
SUBAGENTS = os.path.expanduser("~/.claude/projects/" + PROJECT.replace("/", "-"))
IDLE = 10
# A research run ends within 5 minutes and a full build within 15, so a lane waiting longer on its run waits on a hung
# process: on 12-01 a heap run and an fs_usage trace each held a lane about an hour under the old 30 (retro, 06:2xZ).
RUN_LIMIT = 15


# A piece of work is named by its GitHub issue, `#3093`, or by its Board thread, `th_6djjyv7ynofg` or `6649fe37-71y`,
# since the Board is the tracker and board_sync copies a new thread to GitHub only after it reaches it: on 12-18 every
# lane's next named threads board_sync hadn't copied, and the tick and the Stop hook called all three lanes unbriefed.
REF = r"(?:#\d+|th_[0-9a-z]+|[0-9a-f]{8}-[0-9a-z]+)"


def comments_of(ref: str) -> list:
    """The comments of `ref`, an issue number or a Board thread, oldest first, each as `createdAt` and `body`."""
    ref = ref.lstrip("#")
    if not ref.isdigit():
        thread = subprocess.run(["cmod", "board", "read", ref, "--json"], capture_output=True, text=True, timeout=60)
        return [{"createdAt": reply["createdAt"], "body": reply["text"] or ""}
                for reply in json.loads(thread.stdout or "{}").get("replies", []) if not reply.get("deleted")]
    # REST, whose limit no Monitor spends: on 12-09 at 14:19Z the builders' watches spent the GraphQL limit.
    pages = subprocess.run(["gh", "api", "--paginate", "--slurp",
                            f"repos/heyJordanParker/php-sharp/issues/{ref}/comments?per_page=100"],
                           capture_output=True, text=True, timeout=60)
    return [{"createdAt": comment["created_at"], "body": comment["body"] or ""}
            for page in json.loads(pages.stdout or "[]") for comment in page]


def needs_host(line: str) -> bool:
    """Whether a lane's next brief, its issue's newest comment, holds work only the test host runs, which the gate's
    `require_work` refuses to dispatch while host.down stands."""
    issue = re.search(rf"next: ({REF})@", line)
    newest = comments_of(issue.group(1))[-1:] if issue else []
    return bool(newest and re.search(HOST_ONLY, newest[0]["body"]))


def waits_on_its_run(log):
    """Whether a builder started a background run its transcript has no end notice for. A builder waiting on its own
    suite writes nothing to its transcript, so its idle minutes grow: on 11-25 the laws and engine lanes were flagged
    idle 20 minutes and re-sent their batch while their test suites ran."""
    # The transcript's last 32 MB, about four hours of the busiest builder's, holds every run still going: a builder's
    # transcript reached 227 MB on 11-26, and reading all of it on every report cost seconds per lane.
    with open(log, "rb") as fh:
        fh.seek(max(0, os.path.getsize(log) - (32 << 20)))
        text = fh.read().decode("utf-8", errors="replace")
    started = set(re.findall(r'backgroundTaskId":"(\w+)"', text))
    ended = set(re.findall(r"task-id>(\w+)</task-id>(?:(?!task-id>).){0,600}?<status>(?:completed|failed|killed|stopped)",
                           text, re.S)) | set(re.findall(r"Successfully stopped task: (\w+)", text))
    # A run whose process died without its notice holds no output file open, so only an open one counts.
    # Each unended task's path, found from its own `/tasks/<id>.output` anchor: a pattern that starts at every `/` of a
    # 55 MB transcript backtracked for 13 s per lane on 11-26, and the report took over 2 minutes.
    outputs = set()
    for task in started - ended:
        found = re.search(rf"/tasks/{task}\.output", text)
        if found:
            outputs.add(re.search(r"[^\s\"'\\]*$", text[max(0, found.start() - 400):found.start()]).group(0) + found.group(0))
    # A Monitor is never the builder's run: a builder watches its pull request's checks with one, and a lane whose next
    # issue never waits on a pull request (loop.md section 6) is idle while it only watches. From 02:21Z to 04:26Z on
    # 12-03 the speed lane read "working, its run is going" through four 30-minute watches of #1511 and #1520, with no
    # issue to build, and got its batch only at 04:25Z (retro 12-03 06:2xZ, finding 1).
    return bool(outputs) and bool(subprocess.run(["lsof", "-t", *outputs], capture_output=True, text=True).stdout.strip())


def mods_off(session):
    """A line when this session's cmod mods are off. Claude Code turns off every hooks-worker mod for the rest of the
    process after its hooks worker freezes three times with no mod to blame, so rulebook's rules and tracer stop
    checking this session and every builder in it: on 11-25 they were off from 00:43 to the restart, and nothing said so.
    cmod answers that no plugin of the session reaches it."""
    if not session:
        return ""
    # A cmod that answers nothing in 10 s leaves the mods' state unknown, and says so: on 12-17 at 19:37Z the timeout
    # raised out of state() and took the whole tick down while the MacBook ran at load 200.
    try:
        answer = subprocess.run(["cmod", "ui", "list", "widgets", session], capture_output=True, text=True, timeout=10)
    except subprocess.TimeoutExpired:
        return "FACT: cmod answered no `cmod ui list widgets` in 10 s, so whether this session's mods run is unknown.\n\n"
    if "reaches cmod serve" not in answer.stdout + answer.stderr:
        return ""
    # The language owner, 11-25: a session's mods being off is cmod's to hear, never his.
    # The language owner, 11-25 13:5x: the session is never restarted for this, and the cmod session already holds it.
    return (f"FACT: this session's cmod mods are off for the rest of its process, so no rulebook rule or tracer check runs "
            f"on it or its builders. The cmod session owns the fix; never report it to the language owner, and never ask "
            f"him to restart.\n\n")


def issue_names(run: str) -> bool:
    """Whether an open `blocking` issue names release run `run`, the one issue queue.yml restarts a failed release for:
    on 12-16 the bot's #2910 named run 49715835694 and was closed as a duplicate of #2825, which had no `blocking` label,
    so this check called the run named while the queue held the release from 05:47Z to 06:12Z (retro 06:47Z)."""
    found = subprocess.run(["gh", "issue", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open", "--label",
                            "blocking", "--search", f"{run} in:body,comments", "--json", "number", "--jq", "length"],
                           capture_output=True, text=True, timeout=60)
    return found.returncode != 0 or found.stdout.strip() not in ("", "0")


def free_gb():
    """The startup disk's free space in decimal GB, purgeable space left out, as `df -H /` counts it. It is the lower
    bound of what Finder shows, so an alarm on it fires early and never late: on 12-14 asking Finder through osascript
    took 0.6 to 3.4 s of each tick for 71.3 GB where this takes 0.04 s for 67.4 GB (retro 14:47Z, finding 7, accepted
    by jarvis)."""
    disk = os.statvfs("/")
    return int(disk.f_bavail * disk.f_frsize / 1e9)


def host_gb():
    """The test host's free space in decimal GB, which census.py writes every 5 minutes, or None when older than 15."""
    try:
        with open(os.path.join(LOOP, "host-disk.json"), encoding="utf-8") as fh:
            read = json.load(fh)
    except (OSError, ValueError):
        return None
    return read["gb"] if time.time() - read["at"] < 900 else None


def unrunnable_steps():
    """Each `sharp/bin/` script a maintain or implement SOP names that does not exist: loop.md section 8 named sharp/bin/ship
    from 11-24 10:53 while no such script existed, so its blocking-fix and red-stack steps could not run."""
    project = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    missing = []
    for sop in sorted(glob.glob(os.path.join(project, ".claude", "skills", "*", "*.md"))):
        with open(sop, encoding="utf-8") as fh:
            named = set(re.findall(r"`(sharp/bin/[\w-]+)", fh.read()))
        missing += [f"{os.path.relpath(sop, project)} names {script}, which does not exist"
                    for script in sorted(named) if not os.path.exists(os.path.join(project, script))]
    return missing


def unreviewed():
    """Each open pull request that waits on the maintainer's REVIEW alone, which the queue waits for (#1328): every check
    passed, its head has no REVIEW, and it holds no other open pull request's head, as intake_gate.py refuses REVIEW of a
    stacked one until its base lands. The tick, the stop hook and monitor.sh all read this one list: on 12-14 the stop
    hook asked REVIEW of stacked PR #2619, which the gate refused, and the tick asked it of red PR #2621."""
    prs = json.loads(subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open",
                                     "--json", "number,headRefOid,statusCheckRollup,commits"],
                                    capture_output=True, text=True, timeout=60).stdout or "[]")
    heads = {pr["headRefOid"]: pr["number"] for pr in prs}
    return [f"#{pr['number']} at {pr['headRefOid'][:11]}" for pr in prs
            if not any(heads.get(commit.get("oid"), pr["number"]) != pr["number"] for commit in pr["commits"])
            and pr["statusCheckRollup"]
            and not any(check.get("context") == "REVIEW" and not stale_pending(check) for check in pr["statusCheckRollup"])
            and all((check.get("conclusion") or check.get("state")) in ("SUCCESS", "SKIPPED", "NEUTRAL")
                    for check in pr["statusCheckRollup"] if check.get("context") != "REVIEW")]


def stale_pending(check):
    """Whether a REVIEW status has sat pending over 30 minutes: PR #2681 sat green with REVIEW pending from 09:28Z on
    12-14 while this list skipped any pull request with a REVIEW status at all (process review 12-14, R7)."""
    started = datetime.datetime.fromisoformat(check.get("startedAt", "").replace("Z", "+00:00") or "9999-01-01T00:00:00+00:00")
    return check.get("state") == "PENDING" and datetime.datetime.now(datetime.timezone.utc) - started > datetime.timedelta(minutes=30)


def reviews():
    try:
        waiting = unreviewed()
    except (subprocess.TimeoutExpired, json.JSONDecodeError) as error:
        return f"REVIEW, ACT FIRST: the open pull requests couldn't be read: {error}.\n\n"
    return f"REVIEW, ACT FIRST: read each diff against its brief, then post REVIEW: {', '.join(waiting)}\n\n" if waiting else ""


def shipped_open():
    """Each open issue whose pull request merged and that no lane holds as `#<issue>@<HH:MM>`, the stamp loop.md section
    6 names a queued or dispatched brief by: one titled build, test, ci or docs closes at its merge, since no user runs
    it, and any other once a published release carries it. On 12-08 #2093 sat open 1.6 h after v0.13.200 shipped it (retro 23:0xZ, finding 8, the 17:3xZ retro's finding 7 again). A release carries a
    merge only when its tag holds the merge commit: on 12-14 #2758 merged before v0.16.18 published, from a commit
    before the merge, and the tick called #2732 shipped in a release without it."""
    try:
        merged = json.loads(subprocess.run(
            ["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "merged", "--limit", "60", "--json",
             "number,title,headRefName,mergedAt,mergeCommit"], capture_output=True, text=True, timeout=20).stdout or "[]")
        published = subprocess.run(["gh", "release", "view", "--repo", "heyJordanParker/php-sharp", "--json",
                                    "publishedAt,tagName", "--jq", ".publishedAt + \" \" + .tagName"],
                                   capture_output=True, text=True, timeout=20).stdout.split()
        still = set(subprocess.run(["gh", "issue", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open",
                                    "--limit", "400", "--json", "number", "--jq", ".[].number"],
                                   capture_output=True, text=True, timeout=20).stdout.split())
    except (subprocess.TimeoutExpired, json.JSONDecodeError) as error:
        return f"SHIPPED, ACT FIRST: the merged pull requests couldn't be read: {error}.\n\n"
    # A bare number held nothing: from 12-14 to 12-16 #2636, #2637 and #2718 sat open up to 43 h after their ci pull
    # requests landed, named only in the speed line's parked list, and #2805 in a note of its merged PR #2809, until a
    # builder pulled each and found it done (retro 02:47Z, finding 3).
    lanes_text = "\n".join(line for line in open(STATE, encoding="utf-8") if line.startswith("- ")) if os.path.exists(STATE) else ""
    held = set(re.findall(r"#(\d+)@\d\d:\d\d", lanes_text))
    landed, shipped = [], []
    for pr in merged:
        found = re.fullmatch(r"(?:issue|blocking)/(\d+)", pr["headRefName"])
        if not found or found[1] not in still or found[1] in held:
            continue
        if re.match(r"(build|test|ci|docs)\b", pr["title"]):
            landed.append(f"#{found[1]}")
        elif published and subprocess.run(["git", "-C", PROJECT, "merge-base", "--is-ancestor", pr["mergeCommit"]["oid"],
                                           published[1]], capture_output=True, timeout=20).returncode == 0:
            shipped.append(f"#{found[1]}")
    # The report must stay under 9000 characters, so each issue is its number alone: on 12-15 a list of 15 with each
    # pull request, title and time took the report to 9584 and Claude Code showed only its preview.
    groups = ([f"shipped in {published[1]}: {', '.join(dict.fromkeys(shipped))}"] if shipped else []) + (
        [f"merged CI, test or docs changes: {', '.join(dict.fromkeys(landed))}"] if landed else [])
    return (f"SHIPPED, ACT FIRST: rerun each one's repro or count and close it naming the version, or put its next cut "
            f"on a lane line: {'; '.join(groups)}\n\n"
            if groups else "")


def empty_trash():
    """Empties this MacBook's Trash each tick, every entry no process names or works inside, as census.py empties the
    test host's. census.py runs as a launchd agent, which macOS's privacy protection refuses `~/.Trash` ("Operation not
    permitted", 12-19), while the orchestrator's session may read it. On 12-19 the Trash held 35 GB while the loop asked
    the language owner each tick whether to empty it, though loop.md section 1 step 5 empties it ("YES EMPTY THE ...
    TRASH ... AS FUCKING APPROVED 3000 FUCKING TIMES", 12-19 02:0xZ)."""
    trash = os.path.expanduser("~/.Trash")
    try:
        entries = [os.path.join(trash, name) for name in os.listdir(trash) if name != ".DS_Store"]
    except OSError as error:
        return f"TRASH, ACT FIRST: this MacBook's Trash couldn't be read: {error}.\n\n"
    running = subprocess.run(["ps", "-axo", "command="], capture_output=True, text=True, timeout=10).stdout
    left = []
    for entry in entries:
        if entry in running:
            continue
        try:
            shutil.rmtree(entry) if os.path.isdir(entry) and not os.path.islink(entry) else os.unlink(entry)
        except OSError as error:
            left.append(f"{os.path.basename(entry)} ({error.strerror})")
    return f"TRASH, ACT FIRST: these entries couldn't be deleted: {', '.join(left)}\n\n" if left else ""


def finished_worktrees():
    """Each worktree under worktrees/ whose branch has no open pull request, and each loose file there: a hosted runner
    deletes a job's workspace when the job ends, and on 12-14 eleven finished trees held 5.2 GB of the checkout's 9.2."""
    root = os.path.join(PROJECT, "worktrees")
    try:
        # A builder's tree exists before its pull request does, so a branch counts as finished only once a pull request
        # of it merged or closed and none of it is open.
        prs = json.loads(subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "all",
                                         "--limit", "300", "--json", "headRefName,state"],
                                        capture_output=True, text=True, timeout=20).stdout or "[]")
        open_heads = {pr["headRefName"] for pr in prs if pr["state"] == "OPEN"}
        ended = {pr["headRefName"] for pr in prs if pr["state"] != "OPEN"} - open_heads
        listed = subprocess.run(["git", "-C", PROJECT, "worktree", "list", "--porcelain"], capture_output=True,
                                text=True, timeout=20).stdout
    except subprocess.TimeoutExpired as error:
        return f"WORKTREES, ACT FIRST: the worktrees couldn't be read: {error}.\n\n"
    branches = {}
    for block in listed.split("\n\n"):
        path = re.search(r"^worktree (.+)$", block, re.M)
        branch = re.search(r"^branch refs/heads/(.+)$", block, re.M)
        if path:
            branches[os.path.realpath(path[1])] = branch[1] if branch else ""
    # A tree a running session sits in can't go until that session moves: on 12-14 the engine and laws builders' own
    # sessions had their working folders in finished trees, and removing one breaks every command the session runs.
    try:
        cwds = [line[1:] for line in subprocess.run(["lsof", "-d", "cwd", "-Fn"], capture_output=True, text=True,
                                                   timeout=20).stdout.splitlines() if line.startswith("n")]
    except subprocess.TimeoutExpired:
        cwds = []
    # Each lane's tree and builder are fixed and never removed (the language owner, 12-16 23:2xZ: "our worktrees and
    # agents are fixed. They don't change or get deleted. Ever."): at 22:38Z the 12-16 tick removed the speed lane's
    # worktrees/2851, and its builder's next git ran in the main checkout. Only a process change's own tree,
    # worktrees/chore-<name>, goes once its pull request has ended.
    finished, held = [], []
    for name in sorted(os.listdir(root)) if os.path.isdir(root) else []:
        if not name.startswith("chore-"):
            continue
        path = os.path.realpath(os.path.join(root, name))
        branch = branches.get(path)
        if branch is None or branch in ("", "master") or branch in ended:
            if any(cwd == path or cwd.startswith(path + "/") for cwd in cwds):
                held.append(name)
            else:
                finished.append(name)
    return (f"WORKTREES, ACT FIRST: remove each finished process-change tree with `git worktree remove` once `git status "
            f"--porcelain` is empty and nothing is unpushed: {', '.join(finished)}\n\n" if finished else "") + (
        f"WORKTREES HELD: finished, but a running session works in each, so each goes once it moves: "
        f"{', '.join(held)}\n\n" if held else "")


def unlogged_failures():
    """Each run of the last 6 hours, of any workflow but a pull request's, that failed and that no log.md line names by
    its run id. A pull request's run is its builder's. The 12-04 10:5xZ retro found queue run 47290794291 in no log
    line; on 12-06 a list of workflow names left out Release, and its runs failed unseen from 10:57Z to 12:09Z."""
    try:
        runs = json.loads(subprocess.run(
            ["gh", "run", "list", "--repo", "heyJordanParker/php-sharp", "--limit", "200", "--json",
             "databaseId,workflowName,event,conclusion,createdAt"], capture_output=True, text=True, timeout=20).stdout or "[]")
    except (subprocess.TimeoutExpired, json.JSONDecodeError) as error:
        return f"FAILED RUNS, ACT FIRST: the runs couldn't be read: {error}.\n\n"
    since = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=6)).isoformat()
    try:
        with open(os.path.join(LOOP, "log.md"), encoding="utf-8") as fh:
            log = fh.read()
    except OSError:
        log = ""
    missing = [f"{run['workflowName']} {run['databaseId']}" for run in runs
               if run.get("conclusion") == "failure" and run.get("event") != "pull_request"
               and run["createdAt"].replace("Z", "+00:00") >= since and str(run["databaseId"]) not in log]
    return (f"FAILED RUNS, ACT FIRST: read each failed run's failed step, then log it by its run id: {', '.join(missing)}\n\n"
            if missing else "")


# Each open issue's newest comment, by GraphQL's `comments(last: 1)`: `gh issue list --json comments` gives an issue's first
# 100 comments only, so on 12-10 #2126's 100th, a builder's from 03:30Z, read as its newest while its 106th was my brief,
# and the gate refused every new brief.
LAST_COMMENTS = ("query { repository(owner: \"heyJordanParker\", name: \"php-sharp\") { issues(states: OPEN, first: 100, "
                 "orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number comments(last: 1) { nodes { body createdAt } } } } } }")
LAST_COMMENTS_SHAPE = "[.data.repository.issues.nodes[] | {number, comments: .comments.nodes}]"


# The lines an agent's issue comment opens with: the maintainer's triage line, and a builder's, which implement/SKILL.md
# section 6 sets. Every agent and the language owner post as one GitHub login, so a comment without either is a
# person's, and stays unread until answered (retro 12-14 14:47Z, finding 8, accepted by jarvis).
AGENT_MARKERS = ("> *This was generated by AI during triage.*", "> *Built by the ")


def unread():
    """Each open issue whose newest comment no agent wrote: the language owner's, an outside author's or a bot's, which
    the maintainer hasn't answered. Builders report by cmod mail. On 11-29 #1322's research sat 2 h and #713's 3 h
    unread."""
    try:
        issues = json.loads(subprocess.run(
            ["gh", "api", "graphql", "-f", f"query={LAST_COMMENTS}", "--jq", LAST_COMMENTS_SHAPE],
            capture_output=True, text=True, timeout=30).stdout or "[]")
    except (subprocess.TimeoutExpired, json.JSONDecodeError) as error:
        return f"UNREAD, ACT FIRST: the open issues couldn't be read: {error}.\n\n"
    now = datetime.datetime.now(datetime.timezone.utc)
    waiting = sorted(
        ((now - datetime.datetime.fromisoformat(issue["comments"][-1]["createdAt"].replace("Z", "+00:00"))).total_seconds()
         / 3600, issue["number"]) for issue in issues
        if issue.get("comments")
        and not issue["comments"][-1]["body"].startswith(AGENT_MARKERS)
        # A comment `.claude/loop/board_sync.py` copied from a Board thread was read on the Board, which is the tracker.
        and "<!-- board: " not in issue["comments"][-1]["body"])[::-1]
    # A brief no lane holds waits forever, since no builder reads an issue it isn't sent: #1705's research part 3, posted
    # 12-04 13:24, was in no batch and found unanswered 18 h later (12-05 07:2xZ).
    with open(os.path.join(LOOP, "state.md"), encoding="utf-8") as fh:
        held = set(re.findall(r"#(\d+)", fh.read()))
    briefs = ("## Agent Brief", "## Research brief", "Brief update:")
    orphans = [f"#{issue['number']}" for issue in issues
               if issue.get("comments") and str(issue["number"]) not in held
               and any(mark in issue["comments"][-1]["body"] for mark in briefs)
               and (now - datetime.datetime.fromisoformat(issue["comments"][-1]["createdAt"].replace("Z", "+00:00"))).total_seconds() > 7200]
    orphaned = (f"UNDISPATCHED, ACT FIRST: a brief over 2 h old is the newest comment, and no lane's line in state.md names "
                f"its issue: {', '.join(orphans)}\n") if orphans else ""
    if not waiting:
        return orphaned + ("\n" if orphaned else "")
    # The 11-30 retro: #713's research sat 6 h behind smaller arrivals while this line named it every tick, so an item
    # older than 2 h is OVERDUE and comes before any new brief or research.
    overdue = [f"#{number} {hours:.1f} h" for hours, number in waiting if hours > 2]
    rest = [f"#{number} {hours:.1f} h" for hours, number in waiting if hours <= 2]
    lines = f"OVERDUE, ACT BEFORE ANY NEW BRIEF: a comment no agent wrote has waited over 2 h on {', '.join(overdue)}\n" if overdue else ""
    return orphaned + lines + (f"UNREAD, ACT FIRST: a comment no agent wrote is the newest on {', '.join(rest)}\n" if rest else "") + "\n"


def unowned():
    """Each open `blocking`, `server` or `bug` issue that no lane line in state.md names. The Server goal's last three
    issues sat a day with no builder while every lane did speed work, since nothing listed them (the language owner,
    12-06: "feature lanes & blocking work for other agents being delayed by stupid shit is absurd")."""
    try:
        issues = json.loads(subprocess.run(
            ["gh", "issue", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open", "--limit", "200",
             "--search", "label:blocking,server,bug", "--json", "number,labels,comments"],
            capture_output=True, text=True, timeout=30).stdout or "[]")
    except (subprocess.TimeoutExpired, json.JSONDecodeError) as error:
        return f"UNOWNED, ACT FIRST: the open issues couldn't be read: {error}.\n\n"
    # An issue is held only by a lane line's `now:` field or the stamped first issue of its `next:` column, the work a
    # builder is on or pulls next: any other mention, as `open:`, `done:` or a waiting line, masked #1731's unwritten
    # proposal and #1926's unrerun repro (retro 10:3xZ), and on 12-14 the eight missing capabilities parked in `open:`
    # (process review 12-14, R1).
    with open(os.path.join(LOOP, "state.md"), encoding="utf-8") as fh:
        fields = [" ".join(re.findall(rf"{REF}@\d\d:\d\d", field)) if re.match(r"\s*next:", field) else field
                  for line in fh.read().splitlines() if re.match(r"- (engine|laws|CI|speed):", line)
                  for field in line.split("|") if re.match(r"\s*(now|next):", field)]
    held = set(re.findall(r"#(\d+)", "\n".join(fields)))
    # A pull request from `issue/<n>`, open or merged in the last week, holds its issue: the lane that pushed it owns it
    # until it lands, and a landed fix waits on the release, not on a lane.
    pulls = subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "all", "--limit", "200",
                            "--search", "updated:>=" + (datetime.datetime.now(datetime.timezone.utc)
                                                         - datetime.timedelta(days=7)).strftime("%Y-%m-%d"),
                            "--json", "headRefName,state", "--jq", '.[]|select(.state!="CLOSED")|.headRefName'],
                           capture_output=True, text=True, timeout=30).stdout.split()
    held |= {branch.split("/", 1)[1] for branch in pulls if re.fullmatch(r"(issue|blocking)/\d+", branch)}
    repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    landed = subprocess.run(["git", "-C", repo, "log", "origin/master", "--since=7.days", "--format=%s"],
                            capture_output=True, text=True, timeout=30).stdout
    held |= set(re.findall(r"#(\d+)", landed)) | set(re.findall(r"(?:issue|blocking)/(\d+)", landed))
    # targets.py's goal board owns every goal item and names each one no lane holds, so this check leaves them to it.
    goal = os.path.join(os.environ.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state"), "php-sharp", "goal.json")
    if os.path.exists(goal):
        with open(goal, encoding="utf-8") as fh:
            held |= {str(number) for number in json.load(fh)}
    # One issue has one lane: on 12-07 #2005's cut 3 research went to laws while the engine line still held its cuts
    # (retro 02:3xZ, finding 8).
    with open(os.path.join(LOOP, "state.md"), encoding="utf-8") as fh:
        by_lane = {}
        for line in fh.read().splitlines():
            lane = re.match(r"- (engine|laws|CI|speed):", line)
            if lane:
                by_lane[lane.group(1)] = set(re.findall(r"#(\d+)", "\n".join(
                    re.sub(r"\([^()]*\)", "", re.sub(r"\([^()]*\)", "", field))
                    for field in line.split("|") if re.match(r"\s*(now|open|next):", field))))
    shared = sorted({number for a in by_lane for b in by_lane if a < b for number in by_lane[a] & by_lane[b]}, key=int)
    split = (f"SPLIT, ACT FIRST: #{', #'.join(shared)} sits on two lane lines' now, open or next fields; give each one "
             "the lane whose builder last reported it, read in each builder's `cmod sessions read messages <agent> "
             "--last 5`\n\n") if shared else ""
    # A `ready-for-human` issue whose newest comment is this session's waits on the language owner's answer, which only
    # he can give, so it is held too (retro 10:3xZ, finding 2).
    asked = {str(issue["number"]) for issue in issues
             if any(label["name"] == "ready-for-human" for label in issue["labels"]) and issue["comments"]
             and issue["comments"][-1]["body"].startswith("> *This was generated by AI during triage.*")}
    missing = sorted(issue["number"] for issue in issues if str(issue["number"]) not in held | asked)
    return split + ((f"UNOWNED, ACT BEFORE ANY SPEED WORK: no lane line in state.md holds "
                     f"{', '.join(f'#{number}' for number in missing)}: brief, run or propose each this tick, engine and "
                     "laws first\n\n") if missing else "")


def stray():
    """Each process census.py found outliving its work on either machine, with the machine's load: a lane's process
    under its folders past 30 minutes, or a helper orphaned to launchd past an hour (the language owner, 12-06: "triage
    a check for stray processes; my mac is lsow again")."""
    try:
        with open(os.path.join(LOOP, "stray.json"), encoding="utf-8") as fh:
            read = json.load(fh)
    except (OSError, ValueError):
        return "STRAY, ACT FIRST: stray.json is missing: census.py's stray check didn't run.\n\n"
    lines = []
    for where, machine in read["machines"].items():
        for found in machine["stray"]:
            lines.append(f"  {where} pid {found['pid']}, {found['age_min']} min, {found['cpu']}% CPU: {found['command'][:110]}")
    # Every Mac job runs on the test host's runner image, as GitHub's hosted runners serve each job from one image
    # (#1681). On 12-06 the MacBook's runner, stopped on 11-25 with its registration kept, started again at a reboot,
    # took release run 47653246415's Mac job and failed it on the language owner's MacBook.
    launchd = subprocess.run(["launchctl", "list"], capture_output=True, text=True).stdout
    lines += [f"  MacBook runs CI runner {line.split()[-1]}: launchctl bootout it, move its plist to the Trash, "
              "and delete its registration" for line in launchd.splitlines() if "actions.runner." in line]
    # gh prints a failed call's error body on standard output, so only a call that succeeded lists runners: on 12-10 a
    # rate-limited read listed each word of the 403 body as a runner and pushed the report past 9,000 characters.
    registered = subprocess.run(["gh", "api", "repos/heyJordanParker/php-sharp/actions/runners", "--jq", ".runners[].name"],
                                capture_output=True, text=True, timeout=30)
    if registered.returncode != 0:
        lines.append(f"  the runner list couldn't be read: gh api exited {registered.returncode}")
    else:
        # The test host's image holds one registration, which every clone carries, so a second one is a stray.
        names = registered.stdout.split()
        if len(names) > 1:
            lines.append(f"  {len(names)} runners are registered, {', '.join(names)}, where the test host's image holds "
                         "one: delete each the image doesn't carry")
    if not lines:
        return ""
    loads = ", ".join(f"{where} load {machine['load']}" for where, machine in read["machines"].items())
    return (f"STRAY, ACT FIRST ({loads}): stop each of the loop's own by pid, and send another tool's to that "
            "tool's session:\n" + "\n".join(lines) + "\n\n")


def unworked(measured):
    """The worst ROSE target, the one furthest off its goal, when the speed lane's `now` issue names neither it nor a
    `blocking` fix: on 12-14 speed's target, build folders on the test host, rose from 37.8 to 40.5 GiB while its `now` was
    #2679, which doesn't move it, and log lines naming an issue per target passed the old check (process review 12-14,
    P6 and R8)."""
    rose = re.findall(r"^\s+(.+?): [\d.]+ -> [\d.]+ ROSE$", measured, re.MULTILINE)
    # A CI line goes on past its ratio, ", median of 48 green runs in 24 h", so a ratio anchored at the line's end read
    # every CI target as 0x: on 12-15 the first ROSE line, CI run, pull request at 7.1x, passed as the worst while CI
    # CPU, staging rose at 16.6x (retro 22:47Z).
    off = {m.group(1): float(m.group(2)) for m in re.finditer(r"^\s+(.+?): .*? x([\d.]+)\b", measured, re.MULTILINE)}
    if not rose:
        return ""
    worst = max(rose, key=lambda name: off.get(name, 0))
    with open(STATE, encoding="utf-8") as fh:
        line = next((text for text in fh.read().splitlines() if text.startswith("- speed:")), "")
    now = re.search(r"\|\s*now:\s*#(\d+)", line)
    if not now:
        return f"UNWORKED, ACT FIRST: the speed lane holds no `now` issue, and {worst} is the worst ROSE target.\n\n"
    issue = json.loads(subprocess.run(["gh", "issue", "view", now.group(1), "--repo", "heyJordanParker/php-sharp", "--json",
                                       "labels,comments"], capture_output=True, text=True, timeout=30).stdout or "{}")
    if any(label["name"] == "blocking" for label in issue.get("labels", [])):
        return ""
    if worst in "\n".join(comment["body"] for comment in issue.get("comments", [])):
        return ""
    return (f"UNWORKED, ACT FIRST: {worst} is the worst ROSE target, and the speed lane's `now` #{now.group(1)} names "
            "neither it nor a `blocking` fix: brief its scenario and bar, first in the speed column.\n\n")


def unpulled(event):
    session, transcript = event.get("session_id", ""), event.get("transcript_path", "")
    if event.get("stop_hook_active") or not session or not os.path.isfile(transcript):
        return ""
    with open(STATE, encoding="utf-8") as fh:
        lane = re.search(rf"^- (\w+): agent {re.escape(session[:8])} php-sharp-builder\b[^\n]*?\| next: ({REF}@\d\d:\d\d)",
                         fh.read(), re.MULTILINE)
    if not lane:
        return ""
    brief = lane.group(2)
    with open(transcript, encoding="utf-8", errors="replace") as fh:
        if any('"type":"assistant"' in row and brief in row for row in fh):
            return ""
    return (f"The {lane.group(1)} lane's next brief is {brief}. Run `/implement {brief}` before this turn ends, and report "
            "it blocked if it is (implement/SKILL.md's report, loop.md section 6).")


def minutes_since_reply(transcript):
    """Minutes since the builder's last reply, its transcript's newest assistant entry. A command run in the builder's
    session writes its transcript too: on 12-15 a local command at 14:01Z kept the engine lane "working" through 35
    idle minutes, counted from the file's last write (retro 12-15 14:51Z, finding 6)."""
    with open(transcript, "rb") as fh:
        fh.seek(max(0, os.path.getsize(transcript) - (256 << 10)))
        rows = [row for row in fh.read().decode("utf-8", errors="replace").splitlines() if '"type":"assistant"' in row]
    for row in reversed(rows):
        try:
            stamp = json.loads(row).get("timestamp")
        except ValueError:
            continue
        if stamp:
            replied = datetime.datetime.fromisoformat(stamp.replace("Z", "+00:00")).timestamp()
            return int((time.time() - replied) // 60)
    return int((time.time() - os.path.getmtime(transcript)) // 60)


def lanes():
    """Each lane state.md names, with its builder's type and minutes since its transcript last changed."""
    try:
        lines = [line for line in open(STATE, encoding="utf-8") if line.startswith("- ") and ": " in line]
    except OSError as error:
        return f"LANES: {STATE} could not be read: {error}."
    rows, stalled, owners = [], [], {}
    for line in lines:
        lane = line[2:].split(":", 1)[0]
        listed = re.search(r"files: ([^|]+)", line)
        for path in (listed.group(1).split(",") if listed else []):
            owners.setdefault(path.strip(), []).append(lane)
        # A lane with a builder and nothing to build is idle: on 12-06 the speed lane sat at `now: none` from 14:09Z to
        # 14:29Z and the engine lane from 14:23Z to 14:30Z, and nothing held the maintainer's turn (retros 12-06 13:5xZ
        # finding 8 and 14:3xZ finding 3).
        if re.search(r"\| now: none", line):
            stalled.append(f"{lane} has no work, now: none")
        match = re.search(r"agent (\w+) (\S+)", line)
        if not match:
            if line.split(":", 1)[1].strip().startswith("no builder"):
                rows.append(f"  {lane:<9} no builder")
                stalled.append(f"{lane} has no builder")
            continue
        agent, kind = match.group(1), match.group(2).rstrip(",|")
        # A builder is this session's subagent (agent-<id>.jsonl) or, when cmod runs a background agent as a
        # session of its own, that session (<session id>.jsonl beside the project's other sessions).
        # A builder resumed by a message runs as a fork whose cwd is its worktree, so its transcript sits in that
        # worktree's project folder: on 12-01 the engine and CI forks showed "no transcript found" (06:5xZ).
        logs = glob.glob(os.path.join(SUBAGENTS, "*", "subagents", f"agent-{agent}.jsonl")) + glob.glob(
            os.path.join(SUBAGENTS + "*", f"{agent}*.jsonl")
        )
        if not logs:
            rows.append(f"  {lane:<9} {agent} {kind}: no transcript found")
            stalled.append(f"{lane}'s builder has no transcript")
            continue
        idle = minutes_since_reply(logs[0])
        # A lane whose batch landed and waits only for its release is marked `| done:` in state.md, so its idle
        # builder holds no batch to send again: on 11-25 the tracer lane was flagged idle after #817 merged.
        done = "| done:" in line
        # Only a background task the builder started counts as its run: every build runs on the test host, and each
        # builder's own claude process names its lane's worktree, so a process search here marked every lane as
        # working, and the CI and speed lanes sat idle 157 and 57 minutes unflagged (retro, 11-29).
        running = waits_on_its_run(logs[0])
        # A builder whose turn ended on an API error has stopped, whatever background run its transcript still holds
        # open: from 05:18Z to 06:29Z on 12-02 three lanes read "working, its run is going" through the outage, and the
        # engine and speed lanes got no batch until 06:43Z (retro 12-02 06:3xZ, finding 1).
        with open(logs[0], "rb") as fh:
            fh.seek(max(0, os.path.getsize(logs[0]) - (64 << 10)))
            tail = [row for row in fh.read().decode("utf-8", errors="replace").splitlines() if '"type":"assistant"' in row]
        if tail and '"isApiErrorMessage":true' in tail[-1]:
            running = False
            stalled.append(f"{lane} stopped on an API error {idle} min ago")
        # Every build runs on the test host, so while it refuses ssh no batch moves a lane, and an idle lane is the
        # outage's, which HOST in the ACT FIRST list names: from 23:46Z on 12-08 the gate refused every loop fix for
        # lanes idle on the outage (retro 23:0xZ's findings held). monitor.sh writes host.down when ssh first fails.
        # Only a lane whose next brief needs the test host waits on it: excusing every lane let three idle about 700
        # lane-minutes from 06:30Z to 13:30Z on 12-09 while CI could build #2154's approved design (retro 13:2xZ, finding
        # 1), and the gate refuses exactly those dispatches, so the two hooks never demand and refuse one dispatch
        # (finding 2).
        waits = os.path.exists(HOST_DOWN) and not done and not running and needs_host(line)
        rows.append(f"  {lane:<9} {agent} {kind:<17} idle {idle} min" + (", done" if done else ", its run is going" if running
                                                                         else ", waits on the test host" if waits else ""))
        if idle >= IDLE and not done and not running and not waits:
            stalled.append(f"{lane} idle {idle} min")
        # Every loop ends within 5 minutes and a full build within 15, so a lane whose run is "going" past RUN_LIMIT
        # waits on a hung process: a trace that ignored SIGINT held the CI lane 128 minutes and the speed lane 49,
        # both shown as working (retro, 11-29 22:3xZ).
        elif idle >= RUN_LIMIT and not done:
            stalled.append(f"{lane} idle {idle} min, its run going past {RUN_LIMIT} min")
        # A lane's next batch is briefed before its report returns, so the report gets a dispatch that turn: from 10:20Z
        # to 14:25Z on 12-03 lanes sat 141 minutes between a report and the next dispatch (retro 14:2xZ, finding 2).
        # A `next:` that names an issue with no brief stamp passed this check while the brief was unwritten: the engine
        # lane waited 25 minutes for one at 18:50Z on 12-03 (retro 22:2xZ, finding 1), so each issue carries the stamp of
        # its posted brief, as a dispatch does.
        # A lane on research writes `next: from #<issue>'s results`, which the Stop hook checks against the issue.
        if not done and not re.search(rf"next: ({REF}@\d\d:\d\d|from #\d+'s results)", line):
            stalled.append(f"{lane} has no next batch briefed: brief it and write `next: #<issue>@<HH:MM>, …` on its state.md line")
        # The speed lane owns every speed target (loop.md section 6), so only its line names one. Requiring a target of
        # every lane gave laws "the consumer's compile and analyze speed", and from 18:59Z to 22:05Z on 12-15 the edit's
        # rise (#2852) went to laws three times while its goal item, concurrency S2, was past due (retro 22:47Z).
        if lane == "speed" and not re.search(r"\| target: [^|]+\|", line):
            stalled.append(f"{lane} has no next batch briefed for a target: write `target: <a TARGETS name>` on its state.md line")
        # Builders run as the php-sharp-builder agent, whose definition declares ssh: enabled (loop.md section 6).
        if kind != "php-sharp-builder":
            stalled.append(f"{lane} runs {kind}, not php-sharp-builder")
    stalled += [f"{' and '.join(held)} both hold {path}" for path, held in owners.items() if len(held) > 1]
    # state.md holds three lane lines, each `open:` naming only open pull requests: on 12-07 four slips fired SPLIT and
    # the laws line's `open:` still named PR #2088 after it merged (retro 18:4xZ, finding 9).
    builders = [line for line in lines if re.search(r"\bagent \w+ php-sharp-builder\b", line)]
    if len(builders) < 3:
        stalled.append(f"state.md holds {len(builders)} lane lines, not 3: write each lane's line back")
    named = {number for line in builders for field in re.findall(r"\| open: ([^|]*)", line)
             for number in re.findall(r"PR #(\d+)", field)}
    if named:
        still = subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open", "--limit",
                                "100", "--json", "number", "--jq", ".[].number"],
                               capture_output=True, text=True, timeout=30).stdout.split()
        if still:
            stalled += [f"state.md's open: names PR #{number}, which is no longer open: move it to log.md"
                        for number in sorted(named - set(still))]
    # Each tick updates state.md (loop.md 1.8), and a tick comes every 30 minutes: on 11-30 it went unwritten from
    # 15:41Z to 18:4xZ through six ticks while four issues were filed and briefed (retro, 18:3xZ).
    unchanged = int((time.time() - os.path.getmtime(STATE)) // 60)
    if unchanged > 45:
        stalled.append(f"state.md unchanged {unchanged} min: write each lane's batch and the backlog plan")
    # The disk check lives here as well as in loop.md section 1 step 3: that step was deleted on 11-23 00:48, and on 11-24 the
    # disk sat at 0.5 to 4 GB from 06:56 to 10:14 with the lanes stopped (log.md 11-24 10:14). Since builds moved to the
    # test host, this MacBook holds the checkout, one worktree per open pull request and the consumer's OrbStack data. On
    # 11-30 OrbStack filled it to 0 GB and stopped every session for 48 minutes, so both machines share the language
    # owner's 60 GB line, in the GB Finder shows him.
    free = free_gb()
    if free < 60:
        stalled.append(f"disk {free} GB free on this MacBook: loop.md section 1 step 5")
    host = host_gb()
    if host is not None and host < 60:
        stalled.append(f"disk {host} GB free on the test host, no build starts: loop.md section 1 step 5")
    stalled += unrunnable_steps()
    if os.path.exists(HOST_DOWN):
        with open(HOST_DOWN, encoding="utf-8") as fh:
            stalled.append(f"the test host refuses ssh since {fh.read().strip()}, so no lane can build: restore it (loop.md "
                           "section 3: a machine that is down is the maintainer's to clear)")
    head = "LANES:"
    act = ("ACT FIRST: " + "; ".join(stalled) + ".") if stalled else "Every builder worked in the last 30 minutes."
    return "\n".join([head, *rows, act])


def targets():
    """The orchestration and speed targets, each measured now, from targets.py. A run that passes 20 s keeps running and
    writes the next snapshot, and the tick shows the last finished one with its time, as a dashboard shows its newest
    sample: at load 200 to 350 on 12-14 from 21:00Z, another project's 220 browser processes on this MacBook, every
    tick lost its targets and goal board to TICK INPUT MISSING, and the language owner saw the goals disappear."""
    script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "targets.py")
    snapshot = os.path.join(LOOP, "targets.out")
    part = snapshot + ".part"
    # Under `taskpolicy -c utility` its GitHub and git reads ran 30 to 50 s against 8 to 11 s at normal priority, four
    # runs each on 12-07 21:3xZ, so the report runs at normal priority: it reads, and builds nothing.
    running = os.path.exists(part) and time.time() - os.path.getmtime(part) < 300
    if not running:
        run = subprocess.Popen(["/bin/sh", "-c", f'"$0" "$1" > "$2" 2> "$2.err" && mv "$2" "$3"',
                                sys.executable, script, part, snapshot], start_new_session=True)
        try:
            # 20 s, not 30: the tick's other reads take 12 to 18 s at load 100 to 170, and on 12-16 17:07Z a 30 s wait
            # pushed tick.py past hook.py's 50 s, so the tick lost its whole report instead of showing older targets.
            run.wait(timeout=20)
        except subprocess.TimeoutExpired:
            pass
        if run.returncode not in (None, 0):
            with open(part + ".err", encoding="utf-8", errors="replace") as fh:
                return f"TICK INPUT MISSING: {script} exited {run.returncode}: {fh.read().strip()[-400:]}. Fix that first."
    if not os.path.exists(snapshot):
        return f"TICK INPUT MISSING: {script} has no finished run yet. Run it at normal priority and fix what slows it."
    with open(snapshot, encoding="utf-8") as fh:
        out = fh.read().strip()
    age = (time.time() - os.path.getmtime(snapshot)) / 60
    if age > 1:
        stamp = datetime.datetime.fromtimestamp(os.path.getmtime(snapshot), datetime.timezone.utc)
        out = (f"TARGETS AS OF {stamp:%H:%M}Z, {age:.0f} min old: this tick's run passed 20 s and writes the next one. "
               f"Find what slows it.\n" + out)
    return out


# The speed targets, by the name targets.py prints. The language owner set speed as a standing priority on 11-24,
# triaged like any other problem: each one off its goal is an intake entry headed `## Speed: <name>` (loop.md section 2).
SPEED_TARGETS = ("edit to feedback", "edit peak memory", "CI run, land",
                 "longest local loop, last 24 h", "build folders on the test host")


def speed_entries(measured):
    """Each speed target that `measured`, targets.py's output, shows off its goal with no intake entry for it."""
    entries = records.open_entries().split("\n## ")
    speed =[entry for entry in entries if entry.startswith("Speed: ")]
    headings = ["## " + entry.split("\n", 1)[0] for entry in speed]
    # A speed design is checked against the ledger of experiments first, so none is tried twice (loop.md section 2). A
    # record past the Board's message limit keeps its older boxes in intake-archive.md under the same heading, so the
    # search is read there too.
    searched = {section.split("\n", 1)[0] for section in records.entries().split("\n## ")
                if "benchmark/experiments" in section}
    unsearched = [entry.split("\n", 1)[0] for entry in speed
                  if "- [x] design:" in entry and entry.split("\n", 1)[0] not in searched]
    missing = [
        name for name in SPEED_TARGETS
        if re.search(rf"^  {re.escape(name)}: .* x\d", measured, re.M)
        and not any(heading.startswith(f"## Speed: {name}") for heading in headings)
    ]
    # A target with no number is off its goal until measured: edit to feedback printed NOT MEASURED from 11-28 to 11-29
    # 21:5xZ, and this check, which looked only for an `x<n>` off-goal mark, never named it (it was 28.5 s, x94.9).
    unmeasured = [name for name in SPEED_TARGETS if re.search(rf"^  {re.escape(name)}: NOT MEASURED", measured, re.M)]
    lines = [f"SPEED, ACT FIRST: {name} is not measured: measure it this tick." for name in unmeasured]
    # The server's time per request is a target too: on 12-15 seven reports from 19:38Z to 22:41Z printed it NOT MEASURED
    # with no ACT FIRST, and the census bug behind it was fixed in one minute at 22:44Z, once the language owner asked
    # whether the server was done (retro 22:47Z).
    lines += [f"SPEED, ACT FIRST: the server's time per request is not measured, {line.split('NOT MEASURED: ', 1)[1]}: "
              "measure the newest release this tick." for line in runtime() if line.startswith("Runtime  NOT MEASURED")]
    if missing:
        lines.append("SPEED, ACT FIRST: " + "; ".join(missing) + " off its goal with no intake entry. Enter each as "
                     "`## Speed: <target>` at a consumer defect's rank (loop.md section 2).")
    if unsearched:
        lines.append("SPEED, ACT FIRST: " + "; ".join(unsearched) + " checks its design box without searching "
                     "benchmark/experiments/: name the lines it searched there (loop.md section 2).")
    return "\n".join(lines) or "SPEED: every speed target off its goal has its intake entry."


def upstream_engine():
    """The engine's php version against upstream's newest patch release of the same minor version.

    The engine takes upstream by merging each patch release's tag, for its security fixes (proposals/engine-8-5-13.md),
    so a newer tag is a problem the tick names until an intake entry merges it."""
    # origin/master's header, since this checkout's own branch falls behind what has landed.
    header = subprocess.run(["git", "show", "origin/master:main/php_version.h"], capture_output=True, text=True).stdout
    ours = re.search(r'#define PHP_VERSION "(\d+)\.(\d+)\.(\d+)"', header)
    minor = f"{ours.group(1)}.{ours.group(2)}"
    # GitHub's matching-refs returns only this minor version's tags, about 50, in under a second: `git ls-remote` reads
    # all of php-src's thousands of refs, and on 12-13 at 03:3xZ it ran past its 30 s and stopped the tick.
    listed = subprocess.run(["gh", "api", f"repos/php/php-src/git/matching-refs/tags/php-{minor}.", "--jq", ".[].ref"],
                            capture_output=True, text=True, timeout=30).stdout
    patches = [int(m.group(1)) for m in re.finditer(rf"refs/tags/php-{re.escape(minor)}\.(\d+)$", listed, re.M)]
    if not patches:
        return f"UPSTREAM ENGINE: no php-{minor} release tag read from php/php-src."
    newest = max(patches)
    if newest <= int(ours.group(3)):
        return f"UPSTREAM ENGINE: the engine is php {minor}.{ours.group(3)}, upstream's newest patch release."
    entered = re.search(rf"^## .*\b{re.escape(minor)}\.{newest}\b", records.open_entries(), re.M)
    if entered:
        return f"UPSTREAM ENGINE: php {minor}.{newest} is released and in intake; the engine is {minor}.{ours.group(3)}."
    return (f"UPSTREAM ENGINE, ACT FIRST: upstream released php {minor}.{newest}; the engine is {minor}.{ours.group(3)}. "
            f"Enter an intake entry that merges its tag, as #785 merges 8.5.13.")


def threaded_issues():
    return {str(entry["issue"]) for entry in records.synced().values()}


def archive_finished():
    """Moves each intake entry that left intake to intake-archive.md, so intake holds only the queue: on 11-24 it held
    150 entries, 89 of them finished (loop.md section 2: an entry leaves intake when every box that applies is checked). An
    entry has left when its heading says `(left intake`, or it names no issue, every box it carries is checked and its
    heading marks no entry still being worked. An entry that names an issue leaves only once its issues close, as
    backlog() moves it: a brief needs every box checked, so on 12-11 03:5xZ this moved #2323, #2325, #2326, #2329 and
    #2333 out while their pull requests waited for REVIEW, and the gate checks only intake's edits, so their diff boxes and
    Brief update rulings would have been written into the archive unchecked. An entry whose issue has a Board thread
    is that thread's record, which board_sync archives when the thread completes."""
    intake = os.path.join(LOOP, "intake.md")
    with open(intake, encoding="utf-8") as fh:
        head, *entries = re.split(r"(?m)^(?=## )", fh.read())
    threaded = threaded_issues()
    # Any state word anywhere in the heading, as "(in progress, waiting on …)": on 12-01 that heading matched none and
    # #1407 was archived, and on 12-04 "(red check: …, waiting on the CI lane's fix)" took #1681 out of intake.
    working = ("in progress", "waiting", "paused", "red check")

    def finished(entry):
        heading, boxes = entry.split("\n", 1)[0], re.findall(r"(?m)^\s*- \[([ x])\]", entry)
        names_issue = re.search(r"(?m)^\s*- \[[ x]\] issue: [^\n]*#\d", entry)
        if records.issue_of(entry) in threaded:
            return False
        return "(left intake" in heading or (not names_issue and bool(boxes) and " " not in boxes
                                             and not any(w in heading for w in working))

    done = [entry for entry in entries if finished(entry)]
    if not done:
        return
    with open(os.path.join(LOOP, "intake-archive.md"), "a", encoding="utf-8") as fh:
        fh.write("".join(done))
    with open(intake, "w", encoding="utf-8") as fh:
        fh.write(head + "".join(entry for entry in entries if not finished(entry)))


def backlog():
    """The queue's rot, printed every tick so the maintainer cleans it that tick: an intake entry whose issues are all
    closed, an issue two entries name, and an open issue no triage reached. The language owner, 11-29: "review your
    backlog regularly & make sure there's no duplication, redundancy, bullshit", when intake held 112 entries, two of them
    for #1026, and 22 open issues sat at needs-triage."""
    intake = os.path.join(LOOP, "intake.md")
    try:
        entries = re.split(r"(?m)^(?=## )", records.open_entries())[1:]
        written = set(records.split(records.INTAKE.read_text() if records.INTAKE.is_file() else "")[1])
        threaded = threaded_issues()
        listed = subprocess.run(["gh", "issue", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open",
                                 "--limit", "500", "--json", "number,labels"], capture_output=True, text=True, timeout=30)
        issues = {item["number"]: [label["name"] for label in item["labels"]] for item in json.loads(listed.stdout)}
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        return f"BACKLOG: could not be read: {error}."
    named, lines, closed = {}, [], []
    for entry in entries:
        heading = entry.split("\n", 1)[0][3:]
        # An entry's issues are the ones its `issue:` box names, never every number its heading mentions in passing,
        # and a target's entry stays while its target is off its goal, whatever issue it last named (11-29: the first
        # run archived the longest local loop's entry because its old issue had closed).
        box = re.search(r"(?m)^\s*- \[[ x]\] issue: ([^\n]*)", entry)
        numbers = {int(n) for n in re.findall(r"#(\d+)", box.group(1))} if box else set()
        # Only intake.md's own entries move from here: a thread's record stays in its thread, which board_sync archives
        # once when the thread closes, so archiving it here wrote it again every tick (12-19: th_gstcgbkggcz2's record,
        # whose first issue box names its closed duplicate #3138, sat in intake-archive.md once per tick).
        if (entry in written and numbers and not numbers & issues.keys() and not heading.startswith(("Speed:", "Wait:"))
                and records.issue_of(entry) not in threaded):
            closed.append(entry)
            continue
        # Each target keeps its own entry, as the speed check reads them by target, so two targets one issue moves are
        # not duplicates: #1242 moves both edit to feedback and edit peak memory (11-29).
        if heading.startswith(("Speed:", "Wait:")):
            continue
        for number in numbers:
            named.setdefault(number, []).append(heading[:70])
    # An entry whose every issue is closed is done, so it moves to the archive as archive_finished moves a checked one.
    if closed:
        with open(os.path.join(LOOP, "intake-archive.md"), "a", encoding="utf-8") as fh:
            fh.write("".join(closed))
        with open(intake, encoding="utf-8") as fh:
            head, *current = re.split(r"(?m)^(?=## )", fh.read())
        with open(intake, "w", encoding="utf-8") as fh:
            fh.write(head + "".join(entry for entry in current if entry not in closed))
        lines.append(f"  archived {len(closed)} entries whose issues are all closed")
    lines += [f"  #{n} named by {len(h)} entries: " + " | ".join(h) for n, h in sorted(named.items()) if len(h) > 1]
    # A thread triaged into the backlog, /board's outcome for work held until a lane has room, has its outcome too.
    outcomes = {"ready-for-agent", "ready-for-human", "needs-info", "stage:backlog"}
    untriaged = [n for n, labels in sorted(issues.items()) if not outcomes & set(labels)]
    if untriaged:
        lines.append("  open with no triage outcome: " + " ".join(f"#{n}" for n in untriaged))
    if not lines:
        return "BACKLOG: clean."
    return ("BACKLOG, ACT FIRST: archive each closed entry, merge each duplicate into one entry, and triage each open issue "
            "to an outcome or close it, this tick:\n" + "\n".join(lines))


def retro_starts():
    """When each retro started, from the maintainer session's own Agent calls, as tool_record.py appends them. A start
    the maintainer had to log by hand went unlogged or unmatched twice on 12-07 (retro 12-07 10:3xZ, finding 1), and a
    log.md line about a retro's findings read as a start on 12-08 (retro 23:0xZ, finding 5). cmod's index of the session
    hung past 90 s on 12-10, as it hung the gate on 12-09, so the record is read instead."""
    with open(STATE, encoding="utf-8") as fh:
        maintainer = re.search(r"^- orchestrator: session ([0-9a-f]{8})", fh.read(), re.M)
    starts = []
    for record in glob.glob(os.path.expanduser(f"~/.local/state/php-sharp/tool-calls/{maintainer.group(1)}*.jsonl")):
        with open(record, encoding="utf-8") as fh:
            lines = fh.read().splitlines()
        for line in lines:
            call = json.loads(line)
            if call.get("name") == "Agent" and re.search(r"\bretro\b", (call.get("input") or {}).get("description", ""),
                                                         re.IGNORECASE):
                starts.append(datetime.datetime.fromisoformat(call["at"].replace("Z", "+00:00")))
    # A retro started as a session of its own makes no Agent call here, so the 21:58Z and 22:46Z retros on 12-10 and the
    # 00:50Z one on 12-11 left "RETRO LATE 12.8 h" (retro 12-10 22:00Z, finding 1). Each retro's intake entry is headed
    # `## Retro <from> to <to>`, and its `to` is when it ran.
    now = datetime.datetime.now(datetime.timezone.utc)
    headers = re.findall(r"(?m)^## Retro (\d\d)-(\d\d) (\d\d:\d\d)Z to (?:(\d\d)-(\d\d) )?(\d\d):(\d\d)Z", records.entries())
    for month, day, begin, to_month, to_day, hour, minute in headers:
        at = now.replace(month=int(to_month or month), day=int(to_day or day), hour=int(hour), minute=int(minute),
                         second=0, microsecond=0)
        if not to_month and f"{hour}:{minute}" < begin:
            at += datetime.timedelta(days=1)
        starts.append(at if at <= now else at.replace(year=now.year - 1))
    return starts


def retro_window(starts):
    """Where the next retro's window starts: where the last retro began, over 30 minutes ago, so a retro run now skips
    its own start. Each retro took the 4 hours before its dispatch, and on 12-09 the 23:23Z retro's window began at 19:20Z
    while the last one had read up to 18:48Z, so 32 minutes went unreviewed (retro 12-09 23:2xZ, finding 6)."""
    now = datetime.datetime.now(datetime.timezone.utc)
    earlier = [at for at in starts if (now - at).total_seconds() > 1800]
    return max(earlier) if earlier else now - datetime.timedelta(hours=4)


def revisions_owed():
    """Each design a reviewer refused whose file hasn't changed since: verdicts.md holds one line per verdict,
    `- <slug>: NOT ACCEPTED MM-DD HH:MMZ` or `- <slug>: ACCEPTED MM-DD HH:MMZ`. On 12-15 jarvis's 10:20Z NOT ACCEPTED
    of await-emit.md sat 2 h 54 min, each side reading the other as holding it, and concurrency slice 2 went past its
    12:00Z due time (retro 14:51Z, finding 1)."""
    path = os.path.join(LOOP, "verdicts.md")
    if not os.path.isfile(path):
        return []
    year = datetime.datetime.now(datetime.timezone.utc).year
    owed = {}
    for found in re.finditer(r"(?m)^- ([\w.-]+): (NOT ACCEPTED|ACCEPTED) (\d\d)-(\d\d) (\d\d):(\d\d)Z", open(path).read()):
        slug, verdict, month, day, hour, minute = found.groups()
        at = datetime.datetime(year, int(month), int(day), int(hour), int(minute), tzinfo=datetime.timezone.utc)
        owed[slug] = at if verdict == "NOT ACCEPTED" else None
    lines = []
    for slug, at in owed.items():
        design = os.path.join(LOOP, "proposals", f"{slug}.md")
        if at and (not os.path.isfile(design) or os.path.getmtime(design) <= at.timestamp()):
            waited = int((time.time() - at.timestamp()) // 60)
            lines.append(f"REVISION OWED, ACT FIRST: proposals/{slug}.md was NOT ACCEPTED {waited} min ago and hasn't "
                         "changed since: revise it and send it back this tick.")
    return lines


def retro():
    """The loop's own checks between ticks: revisions owed, the Monitor's beat, and a retro entry left unworked. The
    project manager runs one retro for every project every 4 hours (the language owner, 12-16 23:30Z: "we also have a
    few agents running their own retros (php# & dent) - call those off; you will run a centralized one"), so the loop
    runs and checks none of its own."""
    lines = revisions_owed()
    # monitor.sh touches its beat every loop of 3 minutes, so a beat older than 5 minutes is a Monitor that stopped:
    # the 12-01 10:2xZ retro found it restarted only after it had died, at 08:07Z and 09:08Z.
    beat = os.path.join(LOOP, "monitor.beat")
    stale = time.time() - os.path.getmtime(beat) if os.path.exists(beat) else None
    if stale is None or stale > 300:
        lines.append("MONITOR, ACT FIRST: monitor.sh's beat is " + ("missing" if stale is None else f"{stale / 60:.0f} min old")
                     + ". Start the Monitor of $SHARP_LOOP/monitor.sh now (loop.md section 1 step 4).")
    for entry in re.split(r"(?m)^(?=## )", records.open_entries()):
        heading = entry.split("\n", 1)[0]
        open_boxes = len(re.findall(r"(?m)^\s*- \[ \]", entry))
        if heading.startswith("## Retro") and open_boxes:
            lines.append(f"RETRO, ACT FIRST: {heading[3:60]} has {open_boxes} unworked box(es): verify and fix each "
                         "finding at its SOP step this tick (loop.md section 6).")
    return "\n".join(lines) + "\n\n" if lines else ""


def runtime():
    """The runtime table: each server's CPU per HTTP request against the goal server's, from runtime.json, which the
    maintainer writes from each runtime measurement it rules on. The language owner, 12-01: "your reports should
    include the runtime speed metrics we're trakcing too", after reports had shown only compile and CI targets."""
    try:
        with open(os.path.join(LOOP, "runtime.json"), encoding="utf-8") as fh:
            read = json.load(fh)
    except (OSError, ValueError) as error:
        return ["", f"Runtime  NOT MEASURED: runtime.json unreadable ({error})"]
    goal_row = next(row for row in read["rows"] if row["server"] == read["goal"]["server"])
    goal = goal_row["us"]
    # The goal's RAM: each of its processes' own peak RSS (`VmHWM`) summed under the same load. The language owner,
    # 12-01: "add to our speed metrics not just CPU time but total RAM - compared vs the same targets too".
    goal_ram = goal_row.get("ram_bytes")
    ram_goal = f"{goal_ram / 1e6:,.1f} MB" if goal_ram else "not measured yet"
    # Only what users get: the server PHP# ships, php-http, on the newest release measure-release.sh counted with
    # benchmark/runtime.sh (#1515), so a release that raises it shows here, as #1934 raised it from 12 to 30 µs in
    # v0.13.79. Every other server, an older release's count and an unshipped prototype are left out: the language owner,
    # 12-08, "I don't give a shit about made up fucking numbers. I care about what USERS fucking get." No release counts
    # its RAM yet, so the RAM line says so.
    try:
        with open(os.path.join(LOOP, "speed.json"), encoding="utf-8") as fh:
            measured = json.load(fh)
    except (OSError, ValueError):
        measured = {}
    if not measured.get("request_us"):
        return ["", f"Runtime  NOT MEASURED: no release's php-http request counted (newest measured {measured.get('release', 'none')})"]
    return ["", f"Runtime of PHP#'s server on {measured['release']}, goal {read['goal']['server']}'s {goal} µs and {ram_goal}",
            f"  time per request  {measured['request_us']:.1f} µs  {measured['request_us'] / goal:.1f}x the goal",
            f"  RAM               {measured['ram_bytes'] / 1e6:,.1f} MB  {measured['ram_bytes'] / goal_ram:.1f}x the goal" if measured.get("ram_bytes") and goal_ram
            else f"  RAM               NOT MEASURED on {measured['release']}: benchmark/runtime.sh prints no peak_rss_bytes"]


def report(measured=None, lane_rows=None):
    """The status box and block every reply opens with, whole: disk, both bars, each target and each lane, from
    `measured`, the tick's own targets() output, so a tick counts its targets once: counting them twice took the
    tick's hook to 24 s and wrote two history rows a tick (11-30)."""
    # The disk is managed by the MacBook's launchd agent php-sharp.census, which runs census.py every 5 minutes, since
    # on 12-01 the lanes moved about 20 GB to the test host's Trash every 10 minutes, faster than a report's run emptied it.
    began = time.time()
    archive_finished()
    # targets.py waits on GitHub and git, and lanes() on the disk, so they run at once; a tick passes both in.
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        lanes_f = pool.submit(lanes) if lane_rows is None else None
        out = measured if measured is not None else targets()
        lane_rows = lanes_f.result() if lanes_f else lane_rows
    if out.startswith("TICK INPUT MISSING"):
        return out
    lines = out.splitlines()
    # The box headlines the next release's estimate, the one date the language owner asks for first.
    eta = next((re.match(r"\s*release ETA: (\S+) (\d\d-\d\d \d\d:\d\d)", line) for line in lines
                if line.strip().startswith("release ETA: ")), None)
    box = f"{eta.group(1)} ships {eta.group(2)}Z" if eta else "No release in flight"
    # A failed release run leaves its version a draft, and nothing publishes after it: on 12-06 0.13.88 and 0.13.89
    # sat as drafts for 1.5 hours behind BOOT's failure (#1984) while this box said "No release in flight".
    drafts = subprocess.run(["gh", "release", "list", "--repo", "heyJordanParker/php-sharp", "--limit", "5", "--json",
                             "tagName,isDraft", "--jq", ".[]|select(.isDraft)|.tagName"],
                            capture_output=True, text=True, timeout=60).stdout.split()
    failed = subprocess.run(["gh", "run", "list", "--repo", "heyJordanParker/php-sharp", "--workflow", "release.yml",
                             "--branch", "master", "--limit", "1", "--json", "databaseId,conclusion", "--jq",
                             ".[]|select(.conclusion==\"failure\")|.databaseId"],
                            capture_output=True, text=True, timeout=60).stdout.split()
    if drafts and failed:
        box = f"RELEASE BLOCKED: {', '.join(drafts)} drafts, release run {failed[0]} failed"
    host = host_gb()
    block = [f"Disk  {free_gb()} GB free here, {host if host is not None else 'unknown'} GB on the test host"]
    # The bars print as the reply's own lines, each a `<progress>` the reply draws, never inside the code block, where
    # they showed as text (the language owner, 12-08: "why the fuck is are the bars aren't printed normally in a
    # MESSAGE?").
    progress = []
    for line in lines:
        found = re.match(r"\s+(ALL|\S+) \[([█░]+)\]\s+(.*)", line)
        if found and not line.strip().startswith("#"):
            label = "All issues" if found.group(1) == "ALL" else found.group(1)
            note = re.sub(r"(\d+) of (\d+) issues closed", r"\1 of \2 closed", found.group(3))
            note = re.sub(r"\b1 issues", "1 issue", note.replace(", ETA ", ", done by "))
            share = found.group(2).count("█") * 2
            progress.append(f"**{label}** <progress value=\"{share}\" max=\"100\"></progress> {share}%: {note}")
    start = next(i for i, line in enumerate(lines) if line.startswith("TARGETS"))
    # Each target's value 24 hours ago, from the TREND lines, so a target that rose shows beside its number.
    trend = {m.group(1): (m.group(2), m.group(3)) for m in
             (re.match(r"\s+(.+?): ([\d.]+) -> [\d.]+ (ROSE|fell|held)$", line) for line in lines) if m}
    # A target with no value a day ago shows when it was first measured, never a bare "none".
    first = {m.group(1): m.group(2) for m in
             (re.match(r"\s+(.+?): first measured (\d\d-\d\d \d\d:\d\dZ|now)$", line) for line in lines) if m}
    goals = []
    for line in lines[start + 1:]:
        # A target the owner has set no goal for shows `/ unset`, and sorts after every target with a goal.
        found = re.match(r"\s+(.+?): ([\d.]+)( ?[A-Za-z-]*) / (?:([\d.]+)( ?[A-Za-z-]*) (MET|x([\d.]+))|(unset))(?:, (?:run \d+ )?(.+))?$", line)
        if found:
            name = re.sub(r",? (mean|last green)$", "", found.group(1)).replace("->", " to ")
            unset = found.group(8) is not None
            off = -1.0 if unset else 0.0 if found.group(6) == "MET" else float(found.group(7))
            when = f"  ({found.group(9)})" if found.group(9) else ""
            before, moved = trend.get(found.group(1), ("", ""))
            since = first.get(found.group(1))
            day = f"{float(before):.1f}{found.group(3)}" if before else f"new {since[6:]}" if since else "none"
            mark = "  ROSE" if moved == "ROSE" else ""
            goal = "unset" if unset else found.group(4) + found.group(5)
            verdict = "no goal" if unset else "met" if off == 0 else f"{off:.1f}x off"
            goals.append((off, f"  {name:<36} {found.group(2) + found.group(3):>12}  {day:>12}  {goal:>8}  {verdict:>9}{mark}{when}"))
        # A target with a goal and no reading leads the table, since nothing shows how far off it is.
        unmeasured = re.match(r"\s+(.+?): NOT MEASURED / (\S+ ?\S*), (.+)$", line)
        if unmeasured:
            goals.append((float("inf"), f"  {unmeasured.group(1):<36} {'none':>12}  {'none':>12}  {unmeasured.group(2):>8}  "
                                        f"{'unmeasured':>9}  ({unmeasured.group(3)})"))
    block +=["", f"  {'Targets, worst first':<36} {'now':>12}  {'24 h ago':>12}  {'goal':>8}  {'':>9}", *[row for _, row in sorted(goals, reverse=True)]]
    # A target 3 times or more off its goal is reached by a design of its end state, never by cuts of a few percent:
    # on 12-05 the language owner found targets 8 to 25 times off that had moved under 10% in a day ("I don't expect
    # metrics that are 30 times off to get 1% faster"). Each such target names its design, proposals/target-<slug>.md.
    designs = os.path.join(LOOP, "proposals")
    design = {row.split("  ")[1].strip(): "target-" + re.sub(r"[^a-z0-9]+", "-", row.split("  ")[1].strip().lower()).strip("-") + ".md"
              for _, row in goals}
    missing = [name for off, row in goals for name in [row.split("  ")[1].strip()] if off >= 3
               and not os.path.isfile(os.path.join(designs, design[name]))]
    if missing:
        block.append(f"  NO TARGET DESIGN, 3x or more off: {'; '.join(missing)}")
    # One design file per target, named by its slug: on 12-06 a second CI CPU design went to target-ci-cpu.md beside
    # target-ci-cpu-staging.md, and the CI run's to target-ci-run.md, so the report flagged both targets as undesigned.
    stray = sorted({f for f in os.listdir(designs) if f.startswith("target-") and f.endswith(".md")} - set(design.values()))
    if stray:
        block.append(f"  TARGET DESIGN NAMED FOR NO TARGET, rename it to its target's slug: {'; '.join(stray)}")
    block += [f"  commit to shipped {line.split('by release: ', 1)[1]}" for line in lines if line.strip().startswith("by release: ")]
    block += [f"  finished to merged, by stage: {line.split(': ', 1)[1]}" for line in lines if line.strip().startswith("stages of finished->merged: ")]
    block += [f"  {line.strip()}" for line in lines if line.strip().startswith("release ETA: ")]
    block += runtime()
    block += ["", "Lanes"]
    for row in lane_rows.splitlines()[1:-1]:
        parts = row.split()
        lane = parts[0]
        if "no builder" in row:
            state = "no builder"
        elif row.endswith(", done"):
            state = "done, waits for its release"
        elif row.endswith(", its run is going"):
            state = "working, its run is going"
        elif "idle" in parts:
            minutes = int(parts[parts.index("idle") + 1])
            state = "working" if minutes < IDLE else f"idle {minutes} min"
        else:
            state = " ".join(parts[2:])
        target = re.search(rf"^- {re.escape(lane)}:.*\| target: ([^|\n]+)", open(STATE, encoding="utf-8").read(), re.M)
        off = target and next((m.group(0) for _, r in goals if target.group(1).strip() in r
                               for m in [re.search(r"\d+\.\dx off|met", r)] if m), "not measured")
        block.append(f"  {lane:<8} {state}" + (f"; moves {target.group(1).strip()}, {off}" if target else ""))
    # The report times itself against 5 s, so its own cost shows on every reply: it grew to over 2 minutes on 11-26
    # with nothing measuring it.
    took = time.time() - began
    block += ["", f"Report  {took:.1f} s / 5 s" + ("" if took <= 5 else f"  {took / 5:.1f}x off")]
    # The language owner reads the report in a review and can't follow issue numbers, comment ids or research parts
    # (12-01), so a line that prints one heads the report until the script that wrote it is fixed.
    references = [line.strip() for line in block if re.search(r"#\d|\bcomment \d|\bpart \d|\b\d{7,}\b", line)]
    block = [f"REPORT PRINTS A REFERENCE, FIX maintain_tick.py: {line}" for line in references] + block
    # A discussion the language owner asked to be reminded of heads every report until he replies (12-05): each
    # `- waiting: <what>` line of state.md, which the maintainer deletes once he has answered.
    # Each waiting item is the reply's own first lines, outside every code block, so it reads first in every reply.
    waiting = re.findall(r"^- waiting: (.+)$", open(STATE, encoding="utf-8").read(), re.M)
    asks = [f"**Waiting on you:** {item}" for item in waiting]
    # The language owner reads replies and Board posts in a web UI, where box characters read badly (12-18, 6649fe37-6l3).
    return "\n\n".join([*asks, f"**{box}**",
                        *progress, "\n".join(["```text", *block, "", "Now   ", "Next  ", "```"])])


def state(session):
    """The tick's state, which .claude/loop/tick.py prints and .claude/loop/hook.py puts into each tick: the report, then
    the lanes, the targets and every ACT FIRST line. How a lane measures speed lives in /implement step 2, so the state
    holds none of it: its 1,952 characters put the state past hook.py's 9,000 on 12-10 06:3xZ."""
    # Each part waits on GitHub, git, cmod or the disk on its own, so they run at once: one after another they took
    # 44 to 49 s at 16:3xZ on 12-03, past Claude Code's 60 s hook limit under load, and ticks ran with no status (the
    # language owner: "your maintain ticks are timing out. not acceptable."). backlog() and archive_finished() rewrite
    # intake.md, so they run before anything that reads it.
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        measured_f = pool.submit(targets)
        reviews_f, unread_f, lanes_f = pool.submit(reviews), pool.submit(unread), pool.submit(lanes)
        unowned_f = pool.submit(unowned)
        failures_f = pool.submit(unlogged_failures)
        worktrees_f = pool.submit(finished_worktrees)
        trash_f = pool.submit(empty_trash)
        shipped_f = pool.submit(shipped_open)
        mods_f = pool.submit(mods_off, session)
        archive_finished()
        kept = backlog()
        upstream_f = pool.submit(upstream_engine)
        measured, lane_rows = measured_f.result(), lanes_f.result()
        shown = report(measured, lane_rows)
        # While an issue sits unowned, the tick says nothing that asks for speed work, so no speed line outranks it
        # (retro 10:3xZ, finding 3: two lanes spent 6.7 lane-hours on speed while ready bugs sat).
        held = unowned_f.result()
        speed = "" if held else f"{unworked(measured)}"
        entries = "" if held else speed_entries(measured)
        # The report's table already shows every TARGETS and TREND line, so only the status and critical path above them
        # follow it: with both copies the context passed 9,000 characters on 12-13 and showed as a preview only.
        status, _, measures = measured.partition("\nTARGETS")
        alarms = "".join(f"{line.strip()}\n" for line in measures.split("\n") if "ACT FIRST" in line)
        # The goal board ranks above every other line (process review 12-14, P2).
        goal = re.search(r"^GOAL.*?(?=^CRITICAL PATH)", status, re.S | re.M)
        status = status.replace(goal.group(0), "") if goal else status
        # The report draws each bar and the box above, so their raw lines leave the status: on 12-15 both copies took the
        # tick to 9,632 characters.
        status = "\n".join(line for line in status.split("\n")
                            if not re.match(r"\s+(box: |(ALL|\S+) \[[█░]+\])", line))
        context = f"{goal.group(0) if goal else 'GOAL: the goal board did not print'}\n{shown}\n\n{held}{stray()}{mods_f.result()}{reviews_f.result()}{failures_f.result()}{worktrees_f.result()}{trash_f.result()}{shipped_f.result()}{unread_f.result()}{alarms}{retro()}{speed}{lane_rows}\n\n{status}\n\n{entries}\n{kept}\n{upstream_f.result()}"
    return context


def main():
    # `lanes` prints the lane lines alone, for the maintainer's watcher between ticks, and `report` the status block.
    if sys.argv[1:] == ["lanes"]:
        print(lanes())
        return 0
    if sys.argv[1:] == ["unowned"]:
        print(unowned(), end="")
        return 0
    if sys.argv[1:] == ["unreviewed"]:
        print("\n".join(unreviewed()))
        return 0
    # The maintainer's turn doesn't end while a lane idles: on 12-03 the engine and CI lanes sat idle on the maintainer's
    # designs while turns ended on status replies, and the language owner asked "why are you idling if lanes are blocked
    # then?" (16:0xZ). It blocks the maintainer's session alone, named in state.md, and blocks every stop while a lane is
    # stalled, the second included: letting the second stop through left the speed lane idle from 18:13Z to 18:52Z, and a
    # dispatch stuck in cmod's queue showed only as the same lane still idle at the next stop (retro 12-03 18:5xZ,
    # findings 2 and 5).
    if sys.argv[1:] == ["stop"]:
        event = json.load(sys.stdin)
        with open(STATE, encoding="utf-8") as fh:
            maintainer = re.search(r"^- orchestrator: session ([0-9a-f]{8})", fh.read(), re.M)
        if not maintainer or not event.get("session_id", "").startswith(maintainer.group(1)):
            pull = unpulled(event)
            if pull:
                print(json.dumps({"decision": "block", "reason": pull}))
            return 0
        # Only the ACT FIRST list names stalled lanes: with none stalled, the table's rows, as "php-sharp-builder idle 0
        # min", blocked every turn end as four idle lanes named "builder" (12-03 19:2xZ).
        _, _, stalled = lanes().partition("ACT FIRST:")
        # A lane only watching its own run past RUN_LIMIT holds the turn too, since its next issue never waits on its run
        # (loop.md section 6): excused here, the CI lane watched from 20:25Z to 23:23Z on 12-06 with no batch while every
        # turn ended (retro 12-06 23:5xZ, finding 1).
        idle = re.findall(r"(\w+) idle (\d+) min", stalled)
        # A lane with no builder or no work holds the turn as an idle one does (retro 12-06 13:5xZ, findings 1 and 8), and so
        # does a lane with no next batch briefed: printed and never held, it let lanes idle about 140 minutes between a
        # report and the next brief from 14:28Z to 18:30Z on 12-07 (retro 18:4xZ, finding 2).
        idle = [f"{lane} idle {minutes} min" for lane, minutes in idle] + [
            f"{lane} has no {what}"
            for lane, what in re.findall(r"(\w+) has no (builder|work|next batch briefed)", stalled)]
        # A turn doesn't end while a blocking, server or bug issue has no builder (retro 10:3xZ, finding 1).
        held = unowned()
        # Nor while the process files in this checkout differ from origin/master's and from every open chore/ pull
        # request: every builder's session runs in this checkout and reads them as saved, so each change is committed the
        # same tick and goes through queue.yml as a chore(loop) pull request, since a push straight to master moved it
        # under four green staging runs on 12-14 (retro 14:47Z, finding 2, accepted by jarvis).
        # The hooks run from the main checkout, the project folder settings.json's `$CLAUDE_PROJECT_DIR` names. A process
        # file drifts when it is changed or new and uncommitted, or committed and not on origin/master.
        repo = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        subprocess.run(["git", "-C", repo, "fetch", "-q", "origin", "master"], capture_output=True, timeout=60)
        paths = ["--", ".claude", "rulebook.config.ts"]
        uncommitted = subprocess.run(["git", "-C", repo, "status", "--porcelain", "--untracked-files=all", *paths],
                                     capture_output=True, text=True, timeout=30).stdout.splitlines()
        unpushed = subprocess.run(["git", "-C", repo, "diff", "--name-only", "origin/master", "HEAD", *paths],
                                  capture_output=True, text=True, timeout=30).stdout.split()
        heads = subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open", "--search",
                                "head:chore/", "--json", "headRefOid", "--jq", ".[].headRefOid"],
                               capture_output=True, text=True, timeout=30).stdout.split()
        for head in heads:
            unpushed = [path for path in unpushed if subprocess.run(
                ["git", "-C", repo, "diff", "--quiet", head, "HEAD", "--", path], capture_output=True, timeout=30).returncode]
        drift = sorted({line[3:] for line in uncommitted} | set(unpushed))
        if drift:
            held = (f"PROCESS NOT PUSHED: {len(drift)} process files differ from origin/master and every open chore/ pull "
                    f"request ({', '.join(drift[:4])}). Commit them on master in this checkout, push them to a `chore/` "
                    "branch and open its chore(loop) pull request with auto-merge.\n" + held)
        # Nor while a retro's finding sits open past two ticks: printed as ACT FIRST lines and never held, 180 boxes sat
        # unworked across 30 retros from 12-02 to 12-07 (retro 18:4xZ, finding 1).
        entries = re.split(r"(?m)^(?=## )", records.open_entries())
        # Nor while a consumer's report sits unfiled: the migrator's request of 07:24Z on 12-07 sat with every box open for
        # 3.2 h while two lanes built speed work (retro 10:3xZ, finding 9).
        for entry in entries:
            source = re.search(r"(?m)^source: (.*)$", entry)
            if (source and re.search(r"\bmigrator|\bconsumer", source.group(1), re.I)
                    and re.search(r"(?m)^- \[ \] issue:", entry) and not re.search(r"(?m)^- \[x\] outcome:", entry)):
                held = (f"CONSUMER, ACT FIRST: `{entry.split(chr(10), 1)[0][3:70]}` is a consumer's report with no issue: "
                        "file and triage it before speed work.\n" + held)
        # Nor while a pull request whose checks all passed waits on its REVIEW: on 12-08 REVIEW took 52 to 74 minutes on
        # #2173, #2161 and #2175, and sop/ pull request #2164 sat 4 h 46 min, so the retro's fixes reached no builder
        # (retro 12-08 17:3xZ, findings 1 and 2).
        waiting = unreviewed()
        if waiting:
            held = (f"REVIEW PENDING: read each diff against its brief, then post REVIEW: {', '.join(waiting)}\n" + held)
        # Nor while a lane's next item names a brief that isn't posted: on 12-08 the laws lane's next held "#2126's whole
        # Agent Brief, my design owed" from 15:55 to 17:27 and passed as briefed, and the lane sat 154 minutes idle on
        # the maintainer (retro 12-08 17:3xZ, finding 2).
        with open(os.path.join(LOOP, "state.md"), encoding="utf-8") as fh:
            nexts = re.findall(r"^- (\w+): [^\n]*?\| now: ([^|\n]*)\|[^\n]*?\| next: ([^|\n]*)", fh.read(), re.MULTILINE)

        unposted = []
        # A lane's first next item is a brief still waiting for it: the issue's newest comment, posted at its stamp. A lane
        # whose current item is research needs none, since its results decide the next brief, which goes out the turn they
        # arrive, and the idle hold covers the wait: on 12-08 three lanes ran research parts whose next steps no brief
        # could name before they returned (#1935 part 6, #2093 part 15, #2095 part 11).
        today = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT")
        for lane, current, upcoming in nexts:
            researching = False
            for issue, stamp in re.findall(rf"({REF})@(\d\d:\d\d)", current)[:1]:
                briefs = [comment["body"] for comment in comments_of(issue)
                          if comment["createdAt"][:16] <= today + stamp
                          and any(mark in comment["body"] for mark in ("## Agent Brief", "## Research brief"))]
                researching = bool(briefs) and "## Research brief" in briefs[-1]
            if researching:
                continue
            if not re.search(rf"{REF}@\d\d:\d\d", upcoming):
                unposted.append(f"{lane}: builds an Agent Brief, so its next must be a posted brief, not `{upcoming.strip()[:60]}`")
            for issue, stamp in re.findall(rf"({REF})@(\d\d:\d\d)", upcoming)[:1]:
                comments = comments_of(issue)
                newest = comments[-1] if comments else {"createdAt": "", "body": ""}
                if not (newest["createdAt"][11:16] == stamp
                        and any(mark in newest["body"] for mark in ("## Agent Brief", "## Research brief", "Brief update:"))):
                    unposted.append(f"{lane}: {issue}@{stamp} is not the issue's newest comment and a brief")
        if unposted:
            held = ("NEXT NOT BRIEFED: post each brief, then write its issue and stamp as the lane's next: "
                    + "; ".join(unposted) + "\n" + held)
        now = datetime.datetime.now(datetime.timezone.utc)
        for entry in entries:
            stamp = re.match(r"## Retro (\d\d)-(\d\d) (\d\d):(\d)", entry)
            if not stamp or not re.search(r"(?m)^\s*- \[ \]", entry):
                continue
            month, day, hour, tens = map(int, stamp.groups())
            at = now.replace(month=month, day=day, hour=hour, minute=tens * 10, second=0, microsecond=0)
            if (now - at).total_seconds() > 3600:
                held = (f"RETRO UNWORKED: `{entry.split(chr(10), 1)[0][3:70]}` has open boxes past two ticks. Fix each "
                        "finding at its root, as a program check where one can catch it, and check its box with the "
                        "commit and the run that shows it.\n" + held)
        # Nor while the last retro started over 4.5 h ago: on 12-09 the 10:3xZ retro never ran, 6 h 50 min between starts,
        # while retro() printed it as a line of the status only (retro 12-09 13:2xZ, finding 3).
        late = [line for line in retro().splitlines()
                if line.startswith(("RETRO, ACT FIRST: the last retro started", "RETRO, ACT FIRST: no retro has run"))]
        if late:
            held = late[0].replace("RETRO, ACT FIRST", "RETRO LATE", 1) + "\n" + held
        # Nor while the main checkout sits behind origin/master: on 12-10 it was 34 commits behind, so the retro read the
        # skill #2264 had deleted and `retro-window` printed nothing (retro 12-10 05:1xZ, last retro's finding 6).
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        behind = subprocess.run(["git", "-C", root, "rev-list", "--count", "HEAD..origin/master"],
                                capture_output=True, text=True, timeout=10).stdout.strip()
        if behind.isdigit() and int(behind):
            held = (f"MAIN BEHIND: the checkout at {root} is {behind} commits behind origin/master. Run "
                    f"`git -C {root} merge --ff-only origin/master`.\n" + held)
        # Nor while an issue that left the language owner's queue sits in triage past 30 minutes: on 12-08 #2154 waited
        # 11.8 h from his ruling to its brief, and #590 waited in needs-triage from 11-27, when it left his queue, to 12-10
        # (proposals/target-issue-filed-to-shipped-median.md).
        left = subprocess.run(
            ["gh", "api", "graphql", "-f", "query=query { repository(owner: \"heyJordanParker\", name: \"php-sharp\") { "
             "issues(states: OPEN, first: 100, labels: [\"needs-triage\"]) { nodes { number timelineItems(itemTypes: "
             "[UNLABELED_EVENT], last: 10) { nodes { ... on UnlabeledEvent { createdAt label { name } } } } } } } }",
             "--jq", ".data.repository.issues.nodes[] | select([.timelineItems.nodes[] | select(.label.name == "
             "\"ready-for-human\") | .createdAt | fromdate] | max // now | now - . > 1800) | .number"],
            capture_output=True, text=True, timeout=30).stdout.split()
        if left:
            held = (f"RULED, NOT BRIEFED: #{', #'.join(left)} left the language owner's queue over 30 minutes ago and has "
                    "no triage outcome. Post its brief or its close this turn.\n" + held)
        # A turn doesn't end while no Monitor runs or a release is stuck as a draft: on 12-06 the Monitor expired at
        # 11:0xZ, its stale beat was only a line in the status, and 0.13.88 and 0.13.89 sat as drafts behind two failed
        # release runs from 10:20Z until 12:09Z, found by a builder (#1984).
        beat = os.path.join(LOOP, "monitor.beat")
        if not os.path.exists(beat) or time.time() - os.path.getmtime(beat) > 300:
            held = ("MONITOR STOPPED: start the Monitor of $SHARP_LOOP/monitor.sh before this turn "
                    "ends (loop.md section 1 step 4).\n" + held)
        drafts = subprocess.run(["gh", "release", "list", "--repo", "heyJordanParker/php-sharp", "--limit", "5", "--json",
                                 "tagName,isDraft", "--jq", ".[]|select(.isDraft)|.tagName"],
                                capture_output=True, text=True, timeout=60).stdout.split()
        newest_run = subprocess.run(["gh", "run", "list", "--repo", "heyJordanParker/php-sharp", "--workflow", "release.yml",
                                     "--branch", "master", "--limit", "1", "--json", "databaseId,status,conclusion", "--jq",
                                     ".[]|\"\\(.databaseId) \\(.status) \\(.conclusion)\""],
                                    capture_output=True, text=True, timeout=60).stdout.split()
        failed = newest_run[:1] if newest_run[2:3] == ["failure"] else []
        # A release run still going is the release, not a stale one: at 22:09Z on 12-15 RELEASE STALE held the turn on
        # v0.16.92's draft while run 49654682589 published it, from 21:42Z to 22:14Z (retro 22:47Z).
        releasing = len(newest_run) > 1 and newest_run[1] != "completed"
        # Only a run on master is a release: on 12-14 a builder's scratch release run on issue/2767-fix-release, which
        # reproduced its bug on purpose, held the turn as a blocked release.
        # A failed release run blocks with no draft too: on 12-09 the 22:24Z run failed on HTTP 403 before it made one,
        # v0.13.249 never shipped, and no entry was opened (retro 23:2xZ, finding 5).
        # A run named only in state.md left the release blocked with no issue: on 12-11 release runs failed on Sigstore
        # from 08:07Z, and #2364 was filed at 11:35Z (retro 14:52Z, finding 3). So the run's id must be in an issue.
        # The block holds until a release publishes, an issue naming the run or not: on 12-14 it went quiet once #2686
        # named the failed run, and seven runs failed over six hours with no hold (process review 12-14, P3).
        # GitHub's latest-release endpoint answers in under a second; `gh release list --exclude-pre-releases` pages
        # through every deps-* prerelease and passed 60 s at 12:5xZ on 12-14.
        newest = [json.loads(subprocess.run(["gh", "api", "repos/heyJordanParker/php-sharp/releases/latest", "--jq",
                                             "{tagName: .tag_name, publishedAt: .published_at}"],
                                            capture_output=True, text=True, timeout=60).stdout or "null")]
        newest = [release for release in newest if release]
        age = (datetime.datetime.now(datetime.timezone.utc) - datetime.datetime.fromisoformat(
            newest[0]["publishedAt"].replace("Z", "+00:00"))).total_seconds() / 3600 if newest else 0
        unreleased = int(subprocess.run(["git", "-C", repo, "rev-list", "--count", "--no-merges",
                                         f"{newest[0]['tagName']}..origin/master"], capture_output=True, text=True,
                                        timeout=30).stdout.strip() or 0) if newest else 0
        if failed or (age > 2 and unreleased and not releasing):
            named = bool(failed) and issue_names(failed[0])
            held = ((f"RELEASE BLOCKED: release run {failed[0]} failed" if failed else
                     f"RELEASE STALE: {newest[0]['tagName']} published {age:.1f} h ago, {unreleased} commits since")
                    + (f", {', '.join(drafts)} drafts behind it" if drafts else "")
                    + (": move its `blocking` issue's fix to its next stage this turn, on the speed lane.\n" if named or not failed
                       else ": read its failed step, file a `blocking` issue whose body names the run's id, and give its "
                       "fix to the speed lane, first in its column.\n") + held)
        # The hook holds a turn on the loop's own cadence, once each 30 minutes, as the tick does: on 12-11 it held every turn
        # end, about 50 in an hour, each with the same list while every item waited on one pull request's CI, and each held
        # turn filled the context with nothing. The block it gives still names every open item.
        held_at = os.path.expanduser("~/.local/state/php-sharp/stop-held")
        if (held or idle) and os.path.exists(held_at) and time.time() - os.path.getmtime(held_at) < 30 * 60:
            return 0
        if held or idle:
            os.makedirs(os.path.dirname(held_at), exist_ok=True)
            with open(held_at, "w", encoding="utf-8"):
                pass
        if held:
            print(json.dumps({"decision": "block", "reason": held.strip()}))
        elif idle:
            print(json.dumps({"decision": "block", "reason": ", ".join(idle)
                              + ": brief each idle lane's next batch, a research brief where its design lacks a fact, and "
                              "dispatch it before this turn ends (loop.md section 6)."}))
        return 0
    if sys.argv[1:] == ["retro-window"]:
        print(f"{retro_window(retro_starts()):%m-%d %H:%M}Z")
        return 0
    if sys.argv[1:] == ["report"]:
        print(report())
        return 0
    try:
        event = json.load(sys.stdin)
    except ValueError:
        return 0
    hook = event.get("hook_event_name", "UserPromptSubmit")
    if sys.argv[1:] == ["dispatched"]:
        # A builder's Skill call answers "already loaded" when the skill is in its context, and on 12-09 11:18Z the laws
        # builder took that as the whole answer and never read #2126's brief (retro 13:2xZ, finding 5). So each call of
        # `implement` is followed by the read its step 1 asks for: the Board thread the `/implement` post came in.
        given = event.get("tool_input", {})
        if given.get("skill") == "implement" and given.get("args", "").strip() != "handoff":
            print(json.dumps({"hookSpecificOutput": {"hookEventName": hook, "additionalContext":
                  "This hand-off is new work, whatever the Skill call answered. Run /implement step 1 now: "
                  "`cmod board read <the thread id the /implement post came in>`, whole."}}))
        return 0
    return 0


if __name__ == "__main__":
    sys.exit(main())

"""Refuses a brief or a ready-for-agent label for an issue whose intake entry has a box left unchecked."""

import datetime
import json
import os
import re
import shlex
import subprocess
import sys
import traceback
from pathlib import Path

# The checkout a session works in. The hooks run from `worktrees/live`, a worktree the tick keeps at origin/master, so
# a hook fix runs the moment it merges, while the main checkout's master lags origin by thousands of commits and no
# agent may reset it (retro 12-08 22:30Z finding 2). Claude Code sets CLAUDE_PROJECT_DIR to that main checkout.
PROJECT = Path(os.environ.get("CLAUDE_PROJECT_DIR") or Path(__file__).resolve().parents[2]).resolve()
INTAKE = Path.home() / ".claude/orchestrate/php-sharp/intake.md"
STATE = INTAKE.parent / "state.md"
# Reruns the `## Facts` a design rests on: two landing designs failed on facts nobody ran on 11-23 (GitHub's merge
# queue on a user-owned repository, and next and master holding one tree).
FACTS = INTAKE.parent / "facts.py"
# A precedent box names its system as precedents.md does, `- [x] precedent: <system>: …`: on 11-29 #842's design copied
# Go's lib/pq, one driver's listener, where the standard library's precedent is .NET's base class library, and
# the design that followed added a type for one consumer's request with no home in the system it belongs to.
PRECEDENTS = INTAKE.parent / "precedents.md"
# precedent and consistent (11-25, the language owner): every planned change names its system's one precedent from
# precedents.md and the same-kind names, commands, flags or outputs it matches, so no new API acts or reads unlike its
# neighbors; the first outline command took one client's JSON shape for want of both.
# `api`: the language owner, 11-30, on three parse members proposed to him: "this is inconsistent implementation & 100%
# architectural ... review the entire API & make sure it's consistent & follows a system precedent ... both before &
# after should result in congruent & good APIs".
# `built on`: each PHP extension, library or engine mechanism the design uses or keeps, against the Rust, C or C++
# library that does the same job, and why the one chosen serves PHP# better. The language owner, 12-04, after a reply
# took php-http's 23.7 MB of loaded extensions as given: "we do not need to use php's extension system at all IF we don't
# benefit from it - we can use native rust or C or Cpp libraries if those work better/solve more problems for us".
REQUIRED =("issue", "verified", "root cause", "outcome", "design", "precedent", "consistent", "api", "built on")
# A contract a builder reads as a history: on 11-24 the tracker held 626 Brief updates on 154 issues, 53 on #359 and 52
# on #516, so the third update since an issue's last Agent Brief is refused and a whole new brief replaces them: on
# 12-04 about 14 updates answered a fact the brief never read, #1744 taking 4 after its 19:05 brief (retro 22:2xZ).
UPDATES = 2
RESEARCH = 3
# monitor.sh writes it when `ssh mac-studio` first fails and deletes it once ssh answers.
STUDIO_DOWN = INTAKE.parent / "studio.down"
# The Stop hook excuses a lane waiting on the Studio for the same briefs this gate holds, from one pattern.
sys.path.insert(0, str(Path(__file__).parent))
STUDIO_ONLY = __import__("maintain_tick").STUDIO_ONLY


class Refused(Exception):
    pass


REFUSALS: list[str] = []


def deny(reason: str) -> None:
    REFUSALS.append(reason)
    raise Refused


def issue_of(issue: str) -> dict:
    """An issue's title, body, labels and every comment, read over GitHub's REST API, whose own hourly limit no Monitor
    spends: on 12-09 at 14:19Z the builders' pull request watches spent the GraphQL limit, `gh issue view` printed
    nothing, and this gate refused #2172's research part 8 as no brief of the maintainer's. A failed read refuses with
    GitHub's own error, never as a fact about the issue."""
    path = f"repos/heyJordanParker/php-sharp/issues/{issue}"
    found = subprocess.run(["gh", "api", path], capture_output=True, text=True, timeout=30)
    pages = subprocess.run(["gh", "api", "--paginate", "--slurp", f"{path}/comments?per_page=100"], capture_output=True,
                           text=True, timeout=60)
    if found.returncode or pages.returncode:
        deny(f"Reading #{issue} from GitHub failed: {(found.stderr or pages.stderr).strip()[:200]}")
    viewed = json.loads(found.stdout)
    return {"title": viewed["title"], "body": viewed.get("body") or "", "labels": viewed["labels"],
            "comments": [{"createdAt": comment["created_at"], "body": comment["body"] or ""}
                         for page in json.loads(pages.stdout) for comment in page]}


def each(*checks) -> None:
    """Runs every check and keeps each refusal, as a compiler reports every error of a file in one pass: on 12-08 the
    gate refused 130 calls in 4.75 h, each for its first failing check alone (retro 23:0xZ, finding 4)."""
    for check in checks:
        try:
            check()
        except Refused:
            pass
    if REFUSALS:
        raise Refused


def refuse() -> None:
    print(json.dumps({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": "\n\n".join(REFUSALS),
        }
    }))
    sys.exit(0)


def body_of(command: str) -> str:
    text = command
    try:
        words = shlex.split(command, posix=True)
    except ValueError:
        return text
    for flag, path in zip(words, words[1:]):
        if flag in ("--body-file", "-F") and Path(path).expanduser().is_file():
            text += "\n" + Path(path).expanduser().read_text(errors="replace")
    return text


def entries() -> str:
    """Intake, then the archive an entry leaves for once every box is checked, which is when its brief is posted: on
    12-06 #1982's dispatch found no ruling, and its pull request's REVIEW no diff box, both archived."""
    return "\n".join(path.read_text() for path in (INTAKE, INTAKE.with_name("intake-archive.md")) if path.is_file())


def entry_for(issue: str) -> str | None:
    # An issue's later cut gets an entry of its own, so its rulings are read from every entry that holds it: on 12-07
    # #2057's 21:5x ruling sat in its cut 2 entry while the gate read cut 1's and refused the dispatch.
    found = [section for section in entries().split("\n## ")[1:]
             if re.search(rf"^\s*- \[[ x]\] issue: #{issue}\b", section, re.MULTILINE)]
    return "\n## ".join(found) or None


RULING = r"ruling (?:(\d\d)-(\d\d) )?(\d\d):(\d)x\b"


def ruling_age(stamp: tuple, now: datetime.datetime) -> int:
    """Minutes since a ruling's stamp, `ruling MM-DD HH:Mx`. A stamp carries its date, since a time of day alone read a
    ruling from the day before as the newest: on 12-09 #2172's 12-08 `ruling 16:0x` outranked its 15:5x ruling at 16:01Z,
    and three posts were refused (retro 17:1xZ, finding 3). An undated stamp, written before 12-09 17:xxZ, counts as a day
    old or more."""
    month, day, hour, tens = stamp
    if not month:
        return 1440 + (now.hour * 60 + now.minute - (int(hour) * 60 + int(tens) * 10)) % 1440
    at = now.replace(month=int(month), day=int(day), hour=int(hour), minute=int(tens) * 10, second=0, microsecond=0)
    if at > now + datetime.timedelta(minutes=10):
        at = at.replace(year=at.year - 1)
    return int((now - at).total_seconds() // 60)


def require_fresh_ruling(issue: str, within: int = 70) -> None:
    """A dispatch follows its issue's ruling in intake (loop.md section 2): twice on 12-02 the ruling's Edit and the
    dispatch went out in one batch of calls, the gate refused the Edit, and the lane got the dispatch with no ruling.
    A brief follows its ruling too, within 20 minutes: on 12-05 #1843's whole new brief was posted while the Edit that
    held its ruling failed, so the brief went out on no record."""
    entry = entry_for(issue) or ""
    now = datetime.datetime.now(datetime.timezone.utc)
    ages = [ruling_age(stamp, now) for stamp in re.findall(rf"\b{RULING}", entry)]
    if not any(age < within for age in ages):
        deny(f"#{issue} has no ruling box stamped in the last {within - 10} minutes in its intake entry. Write the "
             "ruling first, in a call of its own, then post or dispatch.")


def require_ruling_after_last_post(issue: str) -> None:
    """Each post rests on a ruling written after the post before it, a builder's question or report included: on 12-05
    #1859's 12:26 Brief update went out on the 12:1x ruling of its research brief, and #1841's 13:52 answer to the
    builder's 13:25 question on the 13:1x ruling of its brief. Each is compared by its age from now: on 12-07 #2011's 00:5x
    ruling read as older than its 23:04 post of the day before."""
    entry = entry_for(issue) or ""
    now = datetime.datetime.now(datetime.timezone.utc)
    ages = [ruling_age(stamp, now) for stamp in re.findall(rf"\b{RULING}", entry)]
    posts = [comment["createdAt"] for comment in issue_of(issue)["comments"]]
    if not posts or not ages:
        return
    at = datetime.datetime.fromisoformat(posts[-1].replace("Z", "+00:00"))
    if min(ages) > (now - at.replace(minute=at.minute // 10 * 10, second=0)).total_seconds() // 60:
        deny(f"#{issue}'s newest ruling is older than its last post at {at:%H:%M}Z. Write this post's own ruling first, "
             "in a call of its own (loop.md section 2).")


def in_progress(text: str) -> int:
    return len(re.findall(r"^## .*\(in progress\)", text, re.MULTILINE))


def require_one_in_progress(event: dict) -> None:
    """Refuses an intake edit that leaves several entries in progress without lowering their count: on 11-24 three
    were in progress at once, and the language owner's correction that morning was one entry at a time (loop.md section 2)."""
    tool, given = event.get("tool_name"), event.get("tool_input", {})
    before = INTAKE.read_text() if INTAKE.is_file() else ""
    if tool == "Write":
        after = given.get("content", "")
    elif tool == "Edit":
        count = -1 if given.get("replace_all") else 1
        after = before.replace(given.get("old_string", ""), given.get("new_string", ""), count)
    else:
        return
    if in_progress(after) > 1 and in_progress(after) >= in_progress(before):
        deny(f"This edit leaves {in_progress(after)} intake entries marked (in progress). One entry is worked at a time: "
             "mark the others (waiting on …) or (paused at …) with where each stopped (loop.md section 2).")
    # A time typed by hand drifted 4 to 5 hours ahead of `date -u` for a whole evening (retro, 11-29 22:3xZ), so each
    # `MM-DD HH:MxZ` stamp an edit adds, the form that marks when the maintainer read or decided something, is within
    # 30 minutes of now, in UTC. A time with its exact minutes cites a record, as a run, a comment or a log line.
    now = datetime.datetime.now(datetime.timezone.utc)
    stamp_pattern = r"\b(\d\d-\d\d) (\d\d):(\d)xZ"
    kept = set(re.findall(stamp_pattern, given.get("old_string", "") if tool == "Edit" else before))
    for day, hour, tens in set(re.findall(stamp_pattern, given.get("new_string", "") if tool == "Edit" else after)) - kept:
        stamp = now.replace(month=int(day[:2]), day=int(day[3:]), hour=int(hour), minute=int(tens) * 10, second=0)
        if abs((stamp - now).total_seconds()) > 20 * 60 + 600:
            deny(f"The stamp {day} {hour}:{tens}xZ is not now: `date -u` is {now:%m-%d %H:%M}Z. Read the time from "
                 "`date -u` before you write it.")
    # A ruling box's `HH:Mx` is the same clock, and names the ten minutes it was written in or the ten before: on 11-29
    # four boxes carried 00:1x and 00:2x at 23:2xZ (local time), and on 12-02 boxes ran up to 50 minutes ahead of
    # `date -u`, written `ruling HH:Mx (part N):`, which a pattern ending in `x:` never read.
    ruling_pattern = rf"^- \[x\] {RULING}"
    kept = set(re.findall(ruling_pattern, given.get("old_string", "") if tool == "Edit" else before, re.MULTILINE))
    for stamp in set(re.findall(ruling_pattern, given.get("new_string", "") if tool == "Edit" else after,
                                re.MULTILINE)) - kept:
        if ruling_age(stamp, now) >= 20:
            deny(f"The ruling stamp is not now: `date -u` is {now:%m-%d %H:%M}Z. Read the time from `date -u` before "
                 "you write it.")
    # A ruling stamped with its exact minutes passed the check above unread, and the dispatch gate, which reads only
    # `HH:Mx`, then found no ruling: 12-07 10:1xZ, #2057's and #2074's. A new one carries its date (ruling_age).
    unread = r"^- \[x\] ruling (?!\d\d-\d\d \d\d:\dx\b).*$"
    if set(re.findall(unread, given.get("new_string", "") if tool == "Edit" else after, re.MULTILINE)) - set(
            re.findall(unread, given.get("old_string", "") if tool == "Edit" else before, re.MULTILINE)):
        deny("Stamp a ruling box `ruling MM-DD HH:Mx`, the day and the ten minutes it was written in, as "
             "`ruling 12-09 10:1x`.")
    for clause in misnamed_precedents(given.get("new_string", "") if tool == "Edit" else after):
        if clause not in (given.get("old_string", "") if tool == "Edit" else before):
            deny(precedent_refusal(clause))
    # An issue's rulings copy its one system's precedent: on 12-08 #2095 part 9 and #2136 cited the speed measurement's
    # line for test suites and the release pipeline (retro 06:2xZ, finding 5).
    ruling_line = r"^- \[x\] ruling .*$"
    for ruling in set(re.findall(ruling_line, given.get("new_string", "") if tool == "Edit" else after, re.MULTILINE)) - set(
            re.findall(ruling_line, given.get("old_string", "") if tool == "Edit" else before, re.MULTILINE)):
        section = next((part for part in after.split("\n## ") if ruling in part), "")
        earlier = [system for line in re.findall(ruling_line, section, re.MULTILINE) if line != ruling
                   for system in re.findall(r"\bprecedent: ([^:;]+):", line)]
        mine = re.findall(r"\bprecedent: ([^:;]+):", ruling)
        # `system changed: none` beside another system's line let #2153's 12-09 18:2x ruling cite the speed measurement's
        # line for routing (retro 18:4xZ, finding 3), so only a reason passes.
        if mine and earlier and mine[0] != earlier[0] and not re.search(r"system changed: (?!none\b)", ruling):
            deny(f"This ruling cites the precedent of `{mine[0]}`, and the issue's newest ruling cites `{earlier[0]}`. Write "
                 "`system changed: <why the issue's system is now another>` in it, never `none`, or cite the issue's "
                 "system's line.")
    # A red check's cause is the failed test its job's log prints: on 12-03 08:4x staging run 47067282589 was blamed on
    # the batch's one pull request, from the run's CI_PASSED alone, and the log showed a setpgid race no pull request
    # made (retro 06:2x-10:2x).
    for ruling in re.findall(r"^- \[x\] ruling [^(\n]*\([^)\n]*red check[^\n]*", given.get("new_string", "") if tool == "Edit" else after, re.M):
        if ruling not in (given.get("old_string", "") if tool == "Edit" else before) and " log" not in ruling.split("options:")[0]:
            deny("A red check's ruling reads the failed job's log first: name it in `read:` (`gh run view <run> --log-failed`, "
                 "or the job's log saved in docs/agents/) with the failed test's own line, before naming a cause.")
    require_whole_repository(given.get("new_string", "") if tool == "Edit" else after,
                             given.get("old_string", "") if tool == "Edit" else before)
    require_ran_reads(event, given.get("new_string", "") if tool == "Edit" else after,
                      given.get("old_string", "") if tool == "Edit" else before)
    require_boxes_in_order(event, given.get("new_string", "") if tool == "Edit" else after,
                           given.get("old_string", "") if tool == "Edit" else before)
    if proposed_red_checks(after) > proposed_red_checks(before):
        deny("A red check is PHP#'s own build, CI or process, which the maintainer decides: it takes no proposal box. "
             "Only a change to what a PHP# program says or means goes to the language owner (loop.md section 2).")


def require_whole_repository(added: str, kept: str) -> None:
    """Refuses a new `consistent:` box whose search names a folder or file: loop.md section 2's box is a search of the whole
    repository, and on 12-04 #1732's brief searched ext/sharp and sharp/composer alone, so it missed the checker's copy
    of the engine's functions in sharp/mago, and the builder stopped on it (retro 15:2xZ, finding 2)."""
    box = r"^- \[x\] consistent:[^`\n]*`((?:trace|git) grep [^`]+)`"
    for command in set(re.findall(box, added, re.MULTILINE)) - set(re.findall(box, kept, re.MULTILINE)):
        try:
            words = shlex.split(command)[2:]
        except ValueError:
            continue
        valued = {"--revision", "-e", "-A", "-B", "-C", "-m", "--max-count", "--glob", "--type"}
        rest, skip = [], False
        for word in words:
            if skip:
                skip = False
            elif word in valued:
                skip = True
            elif not word.startswith("-"):
                rest.append(word)
        paths = [word for word in rest[1:] if word not in (".", "origin/master") and not re.fullmatch(r"v\d+\.\d+\.\d+|[0-9a-f]{7,40}", word)]
        if paths:
            deny(f"The consistent box's search `{command}` names {', '.join(paths)}. Search the whole repository, with no "
                 "path, so every same-kind name is listed (loop.md section 2).")


def require_ran_reads(event: dict, added: str, kept: str) -> None:
    """Refuses a new ruling, verified or root cause box whose first backtick command this session never ran in the last
    hour. The retro of 12-01 06:2xZ found rulings on #1042, #1391 and #1404 posted from turns that ran no command, and
    boxes written 7 to 40 seconds after the gate refused a brief, only to pass it. A command matches when one of its
    arguments of 8 characters or more, as a path, a comment id or a SHA, appears in a Bash call of the session."""
    box = r"^- \[x\] (?:ruling [^:]+|verified|root cause)[^`\n]*?`([^`]+)`"
    ran = r"^- \[x\] ruling .*?\bran: `([^`]+)`"
    new = (set(re.findall(box, added, re.MULTILINE)) | set(re.findall(ran, added, re.MULTILINE))) - (
        set(re.findall(box, kept, re.MULTILINE)) | set(re.findall(ran, kept, re.MULTILINE)))
    if not new:
        return
    since = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=1)).strftime("%Y-%m-%dT%H:%M:%S")
    # A command whose output goes to /dev/null was run to pass this check, never read: the retro of 12-02 02:3xZ found
    # `| head >/dev/null` reads, and on 12-07 23:0x the maintainer ran `gh api … | tail -3 >/dev/null` before a post.
    calls = "\n".join(command for result in session_results(event)
                      if result.get("name") == "Bash" and result.get("at", "") >= since
                      for command in [(result.get("input") or {}).get("command", "")]
                      if not re.search(r"(?<![2&])>\s*/dev/null", command))
    for command in new:
        tokens = [word.strip("'\"") for word in command.split()[1:] if len(word.strip("'\"")) >= 8]
        if tokens and not any(token in calls for token in tokens):
            deny(f"The box's command `{command}` ran nowhere in this session in the last hour. Run it, read its output, "
                 "then write the box from what it showed (loop.md section 2: each box holds the maintainer's own command "
                 "from that turn).")


def session_results(event: dict, last: int = 600) -> list:
    """This session's last Bash, Edit and Write calls, oldest first, each with its time, tool name, input and error flag,
    from the record tool_record.py appends after each call. cmod's index of the transcript hung past 30 s on 12-09, and
    the rules forbid reading ~/.claude/projects transcripts directly."""
    session = event.get("session_id", "")
    if not session:
        return []
    try:
        with open(Path.home() / ".local/state/php-sharp/tool-calls" / f"{session}.jsonl", encoding="utf-8") as fh:
            lines = fh.readlines()[-last:]
    except OSError:
        return []
    return [json.loads(line) for line in lines if line.strip()]


def require_briefs_dispatched(event: dict) -> None:
    """Refuses a shell command while a brief this session posted over 2 minutes ago waits for its `/implement`: on 12-09
    about 135 lane-minutes went idle between a brief's post and its dispatch, the longest while the language owner's
    messages held the turn (retro 23:2xZ, finding 2). A brief state.md queues as a lane's `next:` waits there, since a
    working lane gets its next batch only when it reports the last finished or blocked: the language owner, 12-11, "an
    agent that already got work, shouldn't be interrupted unless that specific work got changed"."""
    command = event.get("tool_input", {}).get("command", "")
    if re.search(r"\bcmod sessions send \S+ [\"']?/implement|>>\s*\S*orchestrate/php-sharp/log\.md\b", command):
        return
    results = session_results(event)
    queued = " ".join(re.findall(r"\bnext: ([^|\n]*)", STATE.read_text())) if STATE.is_file() else ""
    now = datetime.datetime.now(datetime.timezone.utc)
    for at, result in enumerate(results):
        posted = re.search(r"\bgh issue comment (\d+)\b.*--body-file (\S+)", (result.get("input") or {}).get("command", ""))
        if result.get("name") != "Bash" or result.get("isError") or not posted:
            continue
        age = (now - datetime.datetime.fromisoformat(result["at"].replace("Z", "+00:00"))).total_seconds()
        body = Path(posted.group(2).strip("'\""))
        body = body if body.is_absolute() else PROJECT / body
        if not 120 < age < 3600 or not body.is_file():
            continue
        text = body.read_text(encoding="utf-8")
        if not text.startswith("> *This was generated by AI during triage.*") or not any(
                mark in text for mark in ("## Agent Brief", "## Research brief", "Brief update:")):
            continue
        sent = "\n".join((later.get("input") or {}).get("command", "") for later in results[at + 1:]
                         if later.get("name") == "Bash" and not later.get("isError"))
        sent = "\n".join(re.findall(r"\bcmod sessions send \S+ [\"']?(/implement[^\"'\n]*)", sent))
        if f"#{posted.group(1)}@" in sent or f"#{posted.group(1)}@" in queued:
            continue
        # A builder's report posted after the brief shows the brief reached its lane.
        newest = ("query { repository(owner: \"heyJordanParker\", name: \"php-sharp\") { issue(number: %s) "
                  "{ comments(last: 1) { nodes { body } } } } }" % posted.group(1))
        read = subprocess.run(["gh", "api", "graphql", "-f", f"query={newest}", "--jq",
                               ".data.repository.issue.comments.nodes[0].body"], capture_output=True, text=True, timeout=30)
        if read.returncode == 0 and read.stdout.strip() not in ("", text.strip()):
            continue
        deny(f"#{posted.group(1)}'s brief was posted {age / 60:.0f} min ago and no `/implement #{posted.group(1)}@<HH:MM>` "
             "has gone to its lane. Send that dispatch now (loop.md section 6).")


def commands_since_intake_edit(event: dict) -> list:
    """The Bash commands this session ran after its newest intake edit the tools accepted."""
    results = session_results(event)
    edits = [at for at, result in enumerate(results) if result.get("name") in ("Edit", "Write")
             and (result.get("input") or {}).get("file_path") == str(INTAKE) and not result.get("isError")]
    start = edits[-1] + 1 if edits else 0
    return [(result.get("input") or {}).get("command", "") for result in results[start:] if result.get("name") == "Bash"]


def require_boxes_in_order(event: dict, added: str, kept: str) -> None:
    """An entry is the record of triage as it happens, never a form filled to pass this gate. On 12-05 five entries were
    written after their issues were filed, each with every box checked in one write, and one design box named a
    mimalloc row no run had printed: the builder stopped on it twice (the language owner: "did you just add a FILLED item
    to your intake? is that the correct process?"). So a new entry arrives with every box open, an edit checks one box,
    and a box that cites a command cites one run since the previous intake edit."""
    new_boxes = [line for line in added.splitlines() if line.startswith("- [x] ")]
    new_boxes = [line for line in new_boxes if line not in kept]
    if len(re.findall(r"^## ", added, re.MULTILINE)) > len(re.findall(r"^## ", kept, re.MULTILINE)) and new_boxes:
        deny("A new intake entry starts with every box open, `- [ ]`, before its issue is filed: check each box in its "
             "own edit once its command has run (loop.md section 2, Write it into intake first).")
    if len(new_boxes) > 1:
        deny(f"This edit checks {len(new_boxes)} boxes. Check one box per edit, each right after the command it records.")
    if not new_boxes:
        return
    box = new_boxes[0]
    if not re.match(r"- \[x\] (?:verified|root cause|consistent|design|cheaper|diff )", box):
        return
    # A verified or root cause box records what a run showed: on 12-07 #2057's `verified:` held a lane's claim and
    # #2058's `root cause:` an inference, and each design built on them was redone (retros 06:24Z finding 7, 09:25Z
    # finding 3).
    if re.match(r"- \[x\] (?:verified|root cause):", box) and re.search(
            r"\b(?:claims?|claimed|probabl[ey]|likely|presumably|unmeasured|not measured)\b", box, re.IGNORECASE):
        deny("A `verified:` or `root cause:` box records what your own run showed, never a claim, a likelihood or a "
             "number still unmeasured. Run the repro or the profile, then write what it printed.")
    command = re.search(r"`([^`]+)`", box)
    if not command:
        deny("This box records a run: write the command you ran, in backticks, and what it printed.")
    ran = commands_since_intake_edit(event)
    tokens = [word.strip("'\"") for word in command.group(1).split()[1:] if len(word.strip("'\"")) >= 8]
    if tokens and not any(token in "\n".join(ran) for token in tokens):
        deny(f"The box's command `{command.group(1)}` hasn't run since your last intake edit. Run it now, then check "
             "the box from what it printed.")


def proposed_red_checks(text: str) -> int:
    """Red-check entries that carry a proposal box. On 11-24 the maintainer filed the Mac runner's cost and the lanes'
    split as proposals for the language owner, who owns the specimen, while CI and the process are the maintainer's."""
    entries = re.split(r"^(?=## )", text, flags=re.MULTILINE)
    return sum(1 for entry in entries if "(red check)" in entry.split("\n", 1)[0] and re.search(r"^- \[.\] proposal:", entry, re.MULTILINE))


def has_counts(box: str) -> bool:
    """Whether a speed change's diff box holds its counts: a before and an after measured at the head, or a before and
    the first staging run, for a job only a staging run runs, as loop.md section 5 takes its count from that run: on 12-09
    #1802's BUILD_LINUX_PACKAGES cut could show no after count before it landed."""
    return bool(re.search(r"\bcounts: [^;]*?\d[\d,.]*[^;]*?(?:->|→)\s*(?:\d|the first staging run\b)", box))


def main(event: dict) -> None:
    # loop.md's dispatch rule: a builder gets `/implement #<issue>@<HH:MM>` and nothing else, so it reloads its skill and
    # reads the ruling from the issue. The language owner, 11-28: "just submit your requests with implement".
    # Builders are addressed by name, "PHP# <lane> lane builder": on 12-04 every dispatch went to a name, which the agent
    # ids this check matched never equal, so no dispatch was checked and lanes got one-issue batches and rulings over an
    # hour old (retro 06:2xZ).
    # A builder is also addressed by its socket, `uds:/tmp/cc-socks/<pid>.sock`, which no name check matches: on 12-08 every
    # dispatch went that way and none was checked (retro 02:3xZ, finding 5). So every `/implement` message is a dispatch.
    # Builders are dispatched by cmod mail, `cmod sessions send <builder> "/implement …"`, the channel they report back on:
    # on 12-11 cmod's SendMessage route returned a string, every SendMessage failed, and a gate that counted only
    # SendMessage refused every shell command for 30 minutes.
    if event.get("tool_name") == "SendMessage":
        given = event.get("tool_input", {})
        if re.search(r"\blane builder$", given.get("to", "")) or given.get("message", "").strip().startswith("/implement"):
            deny("Dispatch a builder by cmod mail: `cmod sessions send <its session id> \"/implement #<issue>@<HH:MM>\"` "
                 "(loop.md section 6).")
        return
    if event.get("tool_name") == "Bash":
        require_briefs_dispatched(event)
    path = event.get("tool_input", {}).get("file_path", "")
    # The language owner, 11-28: "Your SOPs are the ONLY source of truth." A memory file is gone or stale after the
    # next compactions, so a rule written there is lost; every rule goes into the SOP files.
    if "/memory/" in path and "/.claude/projects/" in path:
        deny("Nothing goes in memory. Write the rule into the SOP file that governs it (.claude/loop/loop.md), "
             "or the record into intake.md, state.md, log.md or the rulings record, and commit it this turn.")
        return
    # A file goes in the repository, its ignored `docs/agents/<YYYYMMDD>-<slug>/` holding a task's probes and
    # downloads, or the loop's own folder: the language owner, 12-07, "please stop using random garbage folders on my
    # machine", after 2.5 GB of briefs, probes and downloads piled up in ~/maint-scratch.
    places = (PROJECT, INTAKE.parent)
    if path and not any(Path(path).resolve().is_relative_to(place) for place in places):
        deny(f"{path} is outside the repository and ~/.claude/orchestrate/php-sharp. Post a brief or comment from "
             "stdin (`gh issue comment <n> --body-file -`), write a design in proposals/, and put a probe or download "
             "in docs/agents/<YYYYMMDD>-<slug>/.")
        return
    if path == str(INTAKE):
        require_one_in_progress(event)
        return
    # A target's budget line is read from CI's own records the tick it is written: each job's usage notice and each
    # step's time in the run's jobs API. On 12-07 the CI CPU budget carried "Unmeasured" on 8 of 11 lines for two days
    # while those records held every number (the language owner: "why the fuck do we still have unmeasured shit?").
    if re.search(r"/proposals/(?!target-)[^/]+\.md$", path):
        require_proposal_system(event, path)
    if re.search(r"/proposals/target-[^/]+\.md$", path):
        given = event.get("tool_input", {})
        written = given.get("content", "") + given.get("new_string", "")
        if re.search(r"\bunmeasured\b|\bnot measured\b", written, re.IGNORECASE):
            deny("A target's budget line holds its number, never `unmeasured`. Read it from CI's records now: each job's "
                 "`cpu_seconds` with `gh api repos/heyJordanParker/php-sharp/check-runs/<job>/annotations` and each "
                 "step's seconds from `gh api repos/heyJordanParker/php-sharp/actions/runs/<run>/jobs`, or from a "
                 "profile you run; a count CI keeps nowhere goes to a research brief the same tick, named on the line.")
        return
    # An idle lane never blocks filing an issue or an SOP edit, since those are how an idle lane gets its next batch:
    # on 12-11 a block on them held engine, laws and speed idle over 30 minutes while their next work waited on new
    # issues and on the fix to this block. tick.py's ACT FIRST and the stop hook report an idle lane.
    command = event.get("tool_input", {}).get("command", "")
    # An answer to another session's message is triage's outcome, so its message enters intake first (loop.md section 2): on
    # 11-29 tracer's request to resolve `global.f()` in any namespace was answered with no entry, and the language owner
    # asked that all work go through triage. A release notice, sent with no --reply-to, says only what shipped.
    # The rule is the maintainer's: a lane builder's report back to it is an arrival, never an answer (11-29: the speed
    # builder's #1242 report was refused).
    builders = re.findall(r"agent ([0-9a-f]{8})", STATE.read_text()) if STATE.is_file() else []
    replying = [] if any(event.get("session_id", "").startswith(b) for b in builders) else re.findall(
        r"\bcmod sessions send \S+ .*?--reply-to (\d+)", command)
    for mail in replying:
        if not re.search(rf"\bmail {mail}\b", entries()):
            deny(f"Mail {mail} has no intake entry. Enter it in ~/.claude/orchestrate/php-sharp/intake.md with "
                 f"`source: <session>, mail {mail}` and its triage boxes (loop.md section 2), then send the answer.")
    # A REVIEW status admits a pull request's head to the queue (#1328, bors-ng's r+), so it follows my reading of that
    # head's diff against its brief, each call the brief didn't make ruled: #1297 shipped three unruled calls (11-29).
    # The queue reads REVIEW only as a commit status: on 12-10 three REVIEWs posted as pull request comments left PR #2263,
    # #2266 and #2267 out of the queue for 20 minutes.
    if re.search(r"\bgh pr comment\b", command) and re.search(r"\bREVIEW\b", body_of(command)):
        deny("REVIEW is a commit status, which the queue reads, never a comment: `gh api repos/heyJordanParker/php-sharp/"
             "statuses/<full head sha> -f state=success -f context=REVIEW` (loop.md section 7).")
    heads = re.findall(r"\bstatuses/([0-9a-f]{7,40})\b(?=[^\n]*\bcontext=REVIEW\b)", command)
    if re.search(r"\bcontext=REVIEW\b", command) and len(heads) != len(re.findall(r"\bcontext=REVIEW\b", command)):
        deny("Post each REVIEW on a head written out in full in the command, so this gate can match it to its diff box: "
             "a head in a variable or a loop goes unchecked (11-29, #1330 and #1331).")
    for head in heads:
        if not re.search(rf"^- \[x\] diff {head[:11]}\b", entries(), re.MULTILINE):
            deny(f"Head {head[:11]} has no `- [x] diff {head[:11]} (#<pr>): read: <what the diff does against each "
                 "criterion>, outside the brief: <each call it made, and my ruling, or none>` box in intake. Read the "
                 "diff first (loop.md section 7).")
        # A speed change lands only on its counts at the head it ships (loop.md section 7, step 3): on 12-07 #2033 got its
        # REVIEW with "this head's counts owed", and #2011's PR #2017 shipped a fix its upgrade never showed (retro 02:3xZ,
        # finding 2).
        box = re.search(rf"^- \[x\] diff {head[:11]}\b.*$", entries(), re.MULTILINE).group(0)
        section = next((part for part in entries().split("\n## ") if box in part), "")
        if section.startswith("Speed:") and not has_counts(box):
            deny(f"Head {head[:11]} is a speed change, and its diff box holds no `counts: <before> -> <after>` of the "
                 "count its brief names, measured at this head. Read them from the builder's report on this head, or send "
                 "the pull request back for them, then REVIEW (loop.md section 7, step 3).")
        # SPEED compares the head with origin/master's tip, so counts measured on an older master prove nothing: on 12-10
        # #2266's REVIEW took counts of an older master, and staging failed SPEED twice at 1.002x (retro 05:1xZ,
        # finding 2).
        master = subprocess.run(["git", "rev-parse", "origin/master"], capture_output=True, text=True,
                                timeout=30).stdout.strip()
        if section.startswith("Speed:") and re.search(r"\bcounts: [^;]*?(?:->|→)\s*\d", box) and master[:11] not in box:
            deny(f"Head {head[:11]}'s counts name no master commit, or an older one: SPEED compares them with origin/master "
                 f"at {master[:11]}. Read counts the builder measured against {master[:11]} and name it in the box as "
                 f"`master {master[:11]}`, or send the pull request back for them (loop.md section 7, step 3).")
        require_shippable(head)
        require_rules_run(event, head)
    # A builder gets `/implement #<issue>@<HH:MM>` and nothing else, so it reloads its skill and reads the ruling from the
    # issue (the language owner, 11-28: "just submit your requests with implement"). A lane closes as a worker hands over
    # its card: 12-07 the language owner cut four lanes to three, "be graceful, get them to hand off".
    for match in re.finditer(r"\bcmod sessions send (\S+) ([\"']?)(.*?)\2(?:\s|$)", command):
        message = match.group(3).strip()
        if match.group(1)[:8] not in builders or message == "/implement handoff":
            continue
        if not re.fullmatch(r"/implement( #\d+@\d\d:\d\d)+", message):
            deny("A builder gets `/implement #<issue>@<HH:MM>` and nothing else. Post the ruling or correction on the "
                 "issue as a `Brief update:`, or change .claude/skills/implement/SKILL.md, then send the dispatch.")
        require_dispatch(message)
    # An issue is filed from an entry already in intake, its `issue:` box still open (loop.md section 2, Write it into intake
    # first): on 12-05 five issues were filed first and their entries written afterwards, filled.
    for title in re.findall(r"\bgh issue create\b[^\n]*?--title (?:\"([^\"]+)\"|'([^']+)')", command):
        title = title[0] or title[1]
        sections = entries().split("\n## ")
        if not any(entry.startswith(title) and re.search(r"^- \[ \] issue:", entry, re.MULTILINE) for entry in sections):
            deny("File an issue only from its intake entry: write `## <this title>` with every box open, `- [ ] issue:` "
                 "among them, then file it and check the issue box (loop.md section 2, Write it into intake first).")
    for match in re.finditer(r"\bgh issue (create|comment|edit)\b(?:\s+(\d+))?", command):
        invocation = re.split(r"\s(?:&&|\|\||;)\s|\n(?!\s)", command[match.start():], maxsplit=1)[0]
        check(event, match.group(1), match.group(2), body_of(invocation))
    # A comment posted through the REST API is a `gh issue comment` too: on 12-04 every brief and Brief update went
    # through `gh api …/issues/<n>/comments -f body=…`, which the line above never matched, so no brief met its intake
    # entry, its ruling or its research count (retro 06:2xZ, findings 1, 3 and 5 recurring).
    for match in re.finditer(r"\bgh api\b[^\n]*?\brepos/[^/\s]+/[^/\s]+/issues/(\d+)/comments\b", command):
        check(event, "comment", match.group(1), api_body(command[match.start():]))
    # An edited comment is a post too, checked as its issue's: on 12-07 22:43Z #2034's Brief update was rewritten through
    # `gh api -X PATCH …/issues/comments/<id>`, which no check above read.
    for match in re.finditer(r"\bgh api\b[^\n]*?\brepos/[^/\s]+/[^/\s]+/issues/comments/(\d+)\b", command):
        url = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/issues/comments/{match.group(1)}", "--jq",
                              ".issue_url"], capture_output=True, text=True, timeout=30).stdout.strip()
        check(event, "comment", url.rsplit("/", 1)[-1] or None, api_body(command[match.start():]))
    # An issue closes as shipped only on the release that shipped it, its repro rerun there (loop.md section 8): #2025
    # closed at 05:46Z on 12-07 with no rerun noted, and #1920 closed on v0.13.70 unrerun while the consumer still hit it
    # (retro 12-07 06:24Z, finding 10).
    for match in re.finditer(r"\bgh issue close\b[^\n]*", command):
        invocation = match.group(0)
        if re.search(r"not.planned|duplicate", invocation):
            continue
        if not re.search(r"v\d+\.\d+\.\d+", body_of(invocation)) or "`" not in body_of(invocation):
            deny("Close an issue as shipped with `--comment` naming the release that shipped it, `v<version>`, and the "
                 "repro or count you reran on it, in backticks, with what it printed (loop.md section 8). Close one that "
                 "never shipped with `--reason \"not planned\"` and why.")


def require_nothing_unowned(issue: str) -> None:
    """Refuses a brief or dispatch on a `Speed:` issue while the tick's UNOWNED line lists a blocking, server or bug
    issue no builder holds: on 12-06 the server's last issues and two shipped fixes sat up to 4 h while 40 of 72 log
    lines were speed work (retro 10:3xZ, finding 1; the language owner: "feature lanes & blocking work for other agents
    being delayed by stupid shit is absurd")."""
    # A `Speed:` issue labelled `server`, `bug` or `blocking` is itself work the check protects, as the server's own
    # request cost (#1515), so it goes through.
    found = issue_of(issue)
    labels = {label["name"] for label in found["labels"]}
    if not found["title"].startswith("Speed:") or labels & {"server", "bug", "blocking"}:
        return
    held = subprocess.run([sys.executable, str(Path(__file__).with_name("maintain_tick.py")), "unowned"],
                          capture_output=True, text=True, timeout=60).stdout.strip()
    if held:
        deny(f"#{issue} is speed work, and {held.split(': ', 1)[1]}. Speed waits until each has a builder.")


def require_fresh_log() -> None:
    """Refuses a dispatch while log.md's newest line is over 30 minutes old: from 15:17Z to 16:22Z on 12-09 the lanes
    were dispatched with no log line, inside one turn the Stop hook's 45-minute check never saw end (retro 17:1xZ,
    finding 6)."""
    with open(os.path.expanduser("~/.claude/orchestrate/php-sharp/log.md"), "rb") as fh:
        fh.seek(max(0, os.path.getsize(fh.name) - 4096))
        stamps = re.findall(rb"(?m)^- (\d\d)-(\d\d) (\d\d):(\d\d)Z", fh.read())
    if not stamps:
        return
    month, day, hour, minute = map(int, stamps[-1])
    now = datetime.datetime.now(datetime.timezone.utc)
    logged = now.replace(month=month, day=day, hour=hour, minute=minute, second=0, microsecond=0)
    if (now - logged).total_seconds() > 30 * 60:
        deny(f"log.md's newest line is from {logged:%H:%M}Z. Log each issue whose state changed since, with its time "
             "from `date -u` in the same command, then dispatch (loop.md section 1 step 8).")


def require_dispatch(batch: str) -> None:
    """Refuses a dispatch that breaks loop.md section 6's batch rules. A batch of one issue goes out: on 12-05 the
    rule of two held a ready brief from an idle lane for an hour and made a red check filler (retro 14:2xZ, findings 1
    and 4), and the next batch is briefed before this one returns instead."""
    if not re.findall(r"#\d+@", batch):
        deny("A dispatch names at least one issue as `/implement #<issue>@<HH:MM>`.")
    for issue in re.findall(r"#(\d+)@", batch):
        require_nothing_unowned(issue)
    # A dispatch names each newest comment's time written out, never a shell variable: twice on 12-02 a brief's post
    # and its dispatch shared one command, the gate refused it whole, and the next command's `$t` read no new comment,
    # so a lane got `#1472@` and `#1476@` with no brief behind them.
    if re.search(r"#\d+@(?!\d\d:\d\d\b)", batch):
        deny("Write each issue's time out as `#<issue>@<HH:MM>`, read from its newest comment in a command before this "
             "one: post a brief in a command of its own, then dispatch.")
    require_fresh_log()
    for issue, stamp in re.findall(r"#(\d+)@(\d\d:\d\d)", batch):
        require_fresh_ruling(issue)
        require_research_ends(issue)
        require_work(issue, stamp)


def api_body(command: str) -> str:
    """The `body` field of the first `gh api` call in `command`, read from its file when given as `body=@<path>`."""
    try:
        words = shlex.split(command, posix=True)
    except ValueError:
        return command
    for flag, value in zip(words, words[1:]):
        if flag in ("-f", "--raw-field", "-F", "--field") and value.startswith("body="):
            body = value[len("body="):]
            if flag in ("-F", "--field") and body.startswith("@") and Path(body[1:]).is_file():
                return Path(body[1:]).read_text(errors="replace")
            return body
    return command


def require_shippable(head: str) -> None:
    """Refuses REVIEW on a pull request that would land and then fail to ship: a `feat`, `fix` or `perf` change users run
    with no `## Changelog` section, which queue.yml releases nothing for (0.9.6 held 94 minutes on 12-01, #1414 and
    #1416), or a closing keyword, which closes its issue on merge however far off its target still is (#903 closed by
    #1408 and #1414 on 12-01). The retro of 12-01 14:2xZ found both read past in review."""
    out = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/commits/{head}/pulls", "--jq",
                          ".[0].number"], capture_output=True, text=True, timeout=30).stdout.strip()
    if not out.isdigit():
        return
    pr = json.loads(subprocess.run(["gh", "pr", "view", out, "--repo", "heyJordanParker/php-sharp", "--json",
                                    "title,body,commits,files"], capture_output=True, text=True, timeout=30).stdout or "{}")
    # A dropped experiment's line rides in its lane's next change (loop.md section 7), since a pull request of its own
    # costs a whole CI run for one Markdown line: #1463 ran alone three minutes after that rule (retro 12-02 06:3xZ).
    # A stacked pull request lands after its base: on 12-09 PR #2236 was REVIEWed while PR #2231, whose head it holds,
    # was open, and staging failed it twice (retro 18:4xZ, finding 1).
    holds = {c.get("oid") for c in pr.get("commits", [])}
    for other in json.loads(subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open",
                                            "--json", "number,headRefOid"], capture_output=True, text=True,
                                           timeout=30).stdout or "[]"):
        if str(other["number"]) != out and other["headRefOid"] in holds:
            deny(f"#{out} holds the head of open PR #{other['number']}. REVIEW it once #{other['number']} lands, so the "
                 "queue never tests it without its base (loop.md section 8).")
    paths = [f.get("path", "") for f in pr.get("files", [])]
    if paths and all(p.startswith("benchmark/experiments/") for p in paths):
        deny(f"#{out} changes only benchmark/experiments/, so it runs CI for a log line. Close it and have the line ride in "
             "its lane's next change (loop.md section 7).")
    # The spec is the language owner's: on 12-07 PR #2088 merged a section 27 sentence with no record of whose words it
    # carried (retros 14:28Z finding 7, 18:30Z finding 3). So a head that changes it lands only on a `specimen:` box.
    if any(p in ("docs/spec.md", "sharp/bin/spec") for p in paths):
        section = next((part for part in entries().split("\n## ") if f"- [x] diff {head[:11]}" in part), "")
        if not re.search(r"^- \[x\] specimen: \S", section, re.MULTILINE):
            deny(f"#{out} changes docs/spec.md or sharp/bin/spec, and its intake entry holds no `- [x] specimen: <the "
                 "language owner's approved program from the rulings record, or the spec sentence the change applies, "
                 "quoted>` box. Write it from the record, then REVIEW (loop.md section 5, new syntax reaches the spec only as "
                 "he approved it).")
    texts = [pr.get("body") or ""] + [f"{c.get('messageHeadline', '')}\n{c.get('messageBody', '')}" for c in pr.get("commits", [])]
    if any(re.search(r"\b(close[sd]?|fix(e[sd])?|resolve[sd]?) #\d+", text, re.IGNORECASE) for text in texts):
        deny(f"#{out} closes its issue on merge: its description or a commit says `Closes #N`. A lane writes `Refs #N` "
             "(/implement section 5); send it back with a Brief update before REVIEW.")
    if re.match(r"(feat|fix|perf)\b", pr.get("title", "")) and not re.search(r"^## Changelog", pr.get("body") or "", re.M):
        deny(f"#{out} is a change users run ({pr.get('title', '').split(':')[0]}) with no `## Changelog` section, so "
             "its merge releases nothing. Send it back with a Brief update before REVIEW (loop.md section 5's criterion).")


def is_update(comment: dict) -> bool:
    """A maintainer's Brief update: its triage header, then `Brief update:` opening its first paragraph. A builder's
    comment that quotes the words, as #1303's question did on 11-29, is no update."""
    body = comment["body"].lstrip()
    return body.startswith("> *This was generated by AI during triage.*") and "\n\nBrief update:" in body[:120]


def research_parts(issue: str, seen: frozenset) -> int:
    """The research parts since the last Agent Brief on `issue`, and, when it holds none, on each issue its body names
    with `Refs #N`, the one it continues: on 12-04 the maintainer closed issues at the limit and filed each next cost as a
    new number, which reset the count, so #1675's cost ran through #1715, #1718, #1723 and #1734 with no change built
    (retro 15:3xZ)."""
    viewed = issue_of(issue)
    comments = viewed["comments"]
    last = max((at for at, comment in enumerate(comments) if "## Agent Brief" in comment["body"]), default=-1)
    parts = sum("## Research brief" in comment["body"] for comment in comments[last + 1:])
    if last == -1:
        for earlier in re.findall(r"Refs #(\d+)", viewed.get("body", "")):
            if earlier not in seen:
                parts += research_parts(earlier, seen | {earlier})
    return parts


def require_research_ends(issue: str) -> None:
    """Refuses a dispatch once the issue holds RESEARCH research parts since its last Agent Brief, counted across the
    issues it continues: a speed entry, once its cost is located, gets a change (loop.md section 2). From 22:30Z to 02:30Z on
    12-01 16 of 27 batch reports committed nothing, #1394 alone running parts 30 to 43 (retro 12-02 02:3xZ)."""
    # The part the post check lets through past the limit, one that measures a design's unmeasured fact, is dispatched:
    # on 12-09 #1935's part 11 was posted at 19:21 and its dispatch refused, idling the speed lane.
    parts = research_parts(issue, frozenset({issue}))
    if parts > RESEARCH + 1 or (parts == RESEARCH + 1 and not failing_facts(entry_for(issue) or "")):
        deny(f"#{issue} holds {parts} research briefs since its last Agent Brief, counting the issues it continues. Brief "
             "the change its parts located as a whole `## Agent Brief` (loop.md section 2).")


def require_work(issue: str, stamp: str) -> None:
  """Refuses a dispatch of an issue whose newest comment is no brief of mine, as a builder's report or a watch: such an
  issue counts toward a batch's two issues while the lane has nothing to build. From 22:25Z to 02:27Z on 12-03 the lanes
  sat idle 253 of 960 lane-minutes, each batch one buildable issue beside an unbriefed one (#938, #1038, #1469), the
  same failure retro 12-02 10:2xZ found (retro 12-03 02:2xZ). The dispatch's time is that newest comment's: on 12-07
  #2034 went to the laws lane three times in 2 minutes, two of them before the Brief update it needed (retro 12-08
  02:3xZ, finding 5)."""
  newest = issue_of(issue)["comments"][-1:] or [{"createdAt": "", "body": ""}]
  created, body = newest[0]["createdAt"], newest[0]["body"]
  # Briefs posted before 12-08 03:1xZ opened with their heading and the triage line after it; `check` now refuses that.
  if not ("> *This was generated by AI during triage.*" in body[:400]
          and re.search(r"## Agent Brief|## Research brief|Brief update:", body)):
    deny(f"#{issue}'s newest comment is no Agent Brief, Research brief or Brief update of mine, so the lane has nothing "
         "of it to build. Brief it, or put a buildable issue in its place (loop.md section 6).")
  if created[11:16] != stamp:
    deny(f"#{issue}@{stamp} is not its newest comment's time, {created[11:16]}Z. Dispatch the brief the lane will read: "
         f"`#{issue}@{created[11:16]}`.")
  # A count only the Studio gives waits while it refuses ssh: on 12-09 #2138 cut 6 went to the engine lane at 03:04Z
  # during the outage monitor.sh logged at 23:45Z, and the lane sat idle to 06:30Z (retro 06:30Z, finding 3). A build
  # alone goes to CI (implement's studio.md).
  if STUDIO_DOWN.is_file() and re.search(STUDIO_ONLY, body):
    deny(f"#{issue}'s brief needs the Studio ({re.search(STUDIO_ONLY, body).group(0)}), which refuses ssh since "
         f"{STUDIO_DOWN.read_text().strip()[:40]}. Dispatch the lane's work CI can build and test, a brief with no count "
         "of the frozen project or the Studio's profiler, and send this one once monitor.sh clears studio.down.")


def require_few_updates(issue: str) -> list:
    """Refuses a Brief update once the issue holds UPDATES of them since its last Agent Brief (loop.md section 5: a changed
    goal gets a whole new brief)."""
    comments = issue_of(issue)["comments"]
    last = max((at for at, comment in enumerate(comments) if "## Agent Brief" in comment["body"]), default=-1)
    updates = sum(is_update(comment) for comment in comments[last + 1:])
    if updates >= UPDATES:
        deny(f"#{issue} holds {updates} Brief updates since its last Agent Brief. Post a whole new `## Agent Brief` that "
             "states the contract as it is now, instead of another update (loop.md section 5).")
    return comments


def require_ruling(issue: str, comments: list) -> None:
    """Refuses a Brief update until the issue's intake entry holds one `ruling` box per update since its last Agent Brief,
    this one included, each with the code read, the options compared and the precedent system. The language owner, 11-29:
    "make sure you're traiging everything & NOT accepting requests blindly. YOU own this", after rulings on #1242, #838
    and #1302 took a builder's offered option without reading the code it reached: two were withdrawn within the hour."""
    entry = entry_for(issue)
    if entry is None:
        deny(f"#{issue} has no entry in ~/.claude/orchestrate/php-sharp/intake.md. A Brief update is a ruling: triage it there first (loop.md section 2).")
    last = max((at for at, comment in enumerate(comments) if "## Agent Brief" in comment["body"]), default=-1)
    # A research brief since the Agent Brief took its own ruling too, so an update counts past it: on 12-05 #1859's
    # 12:26 update went out on the ruling of its 12:14 research brief.
    needed = sum(is_update(comment) or (comment["body"].startswith("> *This was generated by AI during triage.*")
                                         and "## Research brief" in comment["body"])
                 for comment in comments[last + 1:]) + 1
    # An issue's rulings are every section that holds its `issue:` box, intake's and the archive's, since an entry moved back
    # for a next cut leaves its earlier rulings in the archive: on 12-07 #2005's cut 3 update counted cut 2's update as
    # needed and found none of its rulings.
    sections = [section for section in entries().split("\n## ")[1:]
                if re.search(rf"^\s*- \[[ x]\] issue: #{issue}\b", section, re.MULTILINE)]
    rulings = [line.strip() for section in sections for line in section.splitlines()
               if line.strip().startswith("- [x] ruling ")]
    # A ruling also names its search for what already does the same job: #1300's 18:44 ruling added a launcher test to
    # sharp/bin/check while sharp/composer/tests/LauncherTest.php already tested that launcher (11-29). A research brief's
    # ruling leads with `ran:`, the run it read, and counts as one too.
    whole = [line for line in rulings if ("read: `" in line or "ran: `" in line) and "options:" in line
             and "precedent: " in line and not misnamed_precedents(line)]
    # The ruling is the maintainer's own reading of the code or a run, never a builder's report read back: the language
    # owner, 12-01, "the agent makes ZERO decisions - you make ALL decisions ... YOU come up with all decisions from first
    # principles & YOUR read, not whatever the agent said". So its `read:` names a command on the code, a diff, a run or
    # the Studio, beside any comment it read.
    # The newest ruling is the one its stamp places last, wherever the entry holds it: on 12-05 #1809's 05:1x ruling sat
    # at the top of its entry, as every entry orders its boxes, and the line at the bottom, from 04:1x, was read instead.
    now = datetime.datetime.now(datetime.timezone.utc)

    def age(line: str) -> int:
        stamp = re.search(rf"^- \[x\] {RULING}", line)
        return ruling_age(stamp.groups(), now) if stamp else 1 << 30

    newest = min(whole, key=age) if whole else ""
    reads_code = newest and re.search(
        r"`(?:timeout \d+ )?(trace |gh pr (diff|checks) |gh run |gh api repos/\S+/(commits|actions|compare)|ssh |git )",
        newest.split("consistent: ", 1)[0])
    if len(whole) < needed or "consistent: `" not in newest or not reads_code:
        deny(f"#{issue}'s Brief update is ruling number {needed} since its last Agent Brief, and its intake entry holds "
             f"{len(whole)} whole `- [x] ruling <comment id or HH:MM>:` boxes. Add one for this update with `read: \\`<the "
             "command you ran on the code it reaches>\\` <what it showed>` (a `trace`, `gh pr diff`, `gh run`, `git` or "
             "`ssh` command, or the commits, actions or compare API; a builder's comment alone is its claim, not your read), `consistent: \\`<the search for every existing "
             "file, test, name or command doing the same job>\\` <each match>`, `options: <each option and the failure it "
             "causes>` and `precedent: <a system of precedents.md>: <how the ruling copies it>`, decided from your own "
             "reading, never the option a builder offered because it offered it (loop.md section 2 step 4).")


def require_request(issue: str, entry: str, lines: list) -> None:
    """Refuses a brief for a problem another agent sent until its design names, for each item the agent asked for, the
    precedent that keeps it or why it is dropped: on 11-25 the first `mago outline` brief carried every field the
    tracer agent asked for, 33 s after filing (session review)."""
    source = next((line for line in lines if line.startswith("source:")), "")
    if not re.search(r"\b(agent|session)\b", source):
        return
    if not any(line.startswith("- [x] request:") for line in lines):
        deny(f"#{issue} came from another agent, so its entry needs a checked `request:` box: the design's `## Request` "
             "with each item it asked for as `kept: <precedent or neighbor>` or `dropped: <why>` (loop.md section 2).")
    for design in re.findall(r"- \[x\] (?:design|proposal): `(proposals/[^`]+\.md)`", entry):
        text = (INTAKE.parent / design).read_text() if (INTAKE.parent / design).is_file() else ""
        section = text.split("## Request", 1)[1].split("\n## ", 1)[0] if "## Request" in text else ""
        items = [line for line in section.splitlines() if line.startswith("- ")]
        if not items or any(not re.match(r"- .*?: (kept|dropped): \S", item) for item in items):
            deny(f"#{issue}'s design {design} needs a `## Request` section of `- <item>: kept: <precedent or neighbor>` "
                 "or `- <item>: dropped: <why>` lines, one per item the agent asked for (loop.md section 2).")


def precedents() -> dict:
    """Each system of precedents.md and its one precedent: `- <system>: <precedent>: <how it works>`."""
    pairs = (line[2:].split(": ", 2) for line in PRECEDENTS.read_text().splitlines() if line.startswith("- "))
    return {pair[0]: pair[1] for pair in pairs if len(pair) == 3}


def misnamed_precedents(text: str) -> list:
    """Each `precedent:` clause of a box or ruling in text that doesn't name a system of precedents.md followed by that
    system's own precedent. The language owner, 12-03, after a ruling filed the php-http test's port under the app host
    system but copied Go's httptest: "use a singular SYSTEM precedent"; that day's rulings had also cited rustc's
    SmallVec under the type checker, Rust's process API under the engine, and make and rust-lang's CI under Cargo and
    GitHub's merge queue."""
    # The clause is the system's whole line, verbatim, since a clause free after the precedent's name credited it with
    # rules it lacks: #1615's rulings gave rustc-perf "a change that makes a measured cost worse goes back" (retro
    # 22:3xZ, finding 3). The design's own copy and departures follow as `; copied:` and `; departure:`.
    lines = [line[2:] for line in PRECEDENTS.read_text().splitlines() if line.startswith("- ")]
    clauses = re.findall(r"precedent: ([^\n]*)", text)
    return [clause for clause in clauses
            if not any(clause.startswith(line) and not re.match(r"\w", clause[len(line):]) for line in lines)]


def precedent_refusal(clause: str) -> str:
    return (f"The precedent `{clause[:120]}` isn't a whole line of precedents.md. Write `precedent: <the system's whole "
            "line, verbatim>; copied: <how the design copies it>; departure: <each mechanism it lacks, and why>`, from: "
            + "; ".join(f"{system}: {precedent}" for system, precedent in precedents().items())
            + ". Copy mechanisms from that one precedent: one it lacks is a departure with its reason, never a second "
            "system's. A better precedent replaces the system's line in precedents.md first.")


def brief_files(text: str) -> set:
    """The paths an Agent Brief's files paragraph names, headed `**Files it changes:**`, `**Files:**` or `**Files.**`: on
    12-12 every brief headed `**Files.**` passed the overlap check with no files read (retro 12-12 00:10Z, finding 3)."""
    heading = re.search(r"\*\*Files(?: it changes)?[:.]\*\*", text)
    section = text[heading.end():].split("\n**", 1)[0] if heading else ""
    return set(re.findall(r"`([\w.\-]+(?:/[\w.\-]+)+)`", section))


def require_code_change(issue: str, text: str) -> None:
    """Refuses an Agent Brief whose every file is an experiments record: such a pull request runs a whole CI for log
    lines, and require_shippable refuses its REVIEW. On 12-11 #2388's records brief opened PR #2398, closed 13 minutes
    later, about 30 lane-minutes and a CI run (retro 12-12 00:10Z, finding 3). A record rides in the pull request of the
    change it measured."""
    files = brief_files(text) if "## Agent Brief" in text else set()
    if files and all(path.startswith("benchmark/experiments/") for path in files):
        deny(f"#{issue}'s brief changes only benchmark/experiments/, so its pull request runs CI for a log line. Put the "
             "record in the brief of the change it measured, as a criterion of that pull request.")


def require_ci_repro(issue: str, text: str) -> None:
    """Refuses an Agent Brief that changes a workflow unless a criterion runs the failing job on a scratch pull request,
    since a workflow's fix is proven only by the run it changes: on 12-12 #2403's PR #2406 passed every local check and
    merged, SPEED still failed the next pull request, and PR #2409 needed scratch pull requests to show its fix (retro
    03:05Z, finding 1)."""
    files = brief_files(text) if "## Agent Brief" in text else set()
    criteria = text[text.find("**Acceptance criteria"):] if "**Acceptance criteria" in text else ""
    if any(path.startswith(".github/workflows/") for path in files) and "scratch pull request" not in criteria:
        deny(f"#{issue}'s brief changes a workflow, and no criterion runs the job it fixes. Add one: a scratch pull "
             "request that hits the failure, its job failing on master's workflow and passing on the branch's.")


def require_class_list(issue: str, text: str) -> None:
    """Refuses an Agent Brief that adds a file to the standard library unless its files name
    `sharp/mago/crates/names/src/sharp_classes.rs`, which `just regen-sharp-classes` writes from the library and a test
    checks: on 12-12 #2408's and #2422's briefs added a library class each without it, and each pull request failed CI
    once on the class list and the analyzer messages it qualifies (#2427 part 1, 7 runs on a check the brief's files
    didn't reach)."""
    if "## Agent Brief" not in text:
        return
    added = re.findall(r"`(sharp/composer/library/Sharp/[^`]+\.sharp)` \(new\)", text)
    if added and "sharp/mago/crates/names/src/sharp_classes.rs" not in brief_files(text):
        deny(f"#{issue}'s brief adds {added[0]} to the standard library, and its files leave out "
             "sharp/mago/crates/names/src/sharp_classes.rs. List it with `just regen-sharp-classes ../composer/library` in "
             "the design, and sharp/mago/crates/analyzer/tests/sharp.rs for any message that names a fixture's class of "
             "the same short name.")


def require_named_overlap(issue: str, text: str) -> None:
    """Refuses an Agent Brief whose `**Files it changes:**` share a file with an open pull request of another issue,
    unless its `**Overlap:**` paragraph names that pull request with the plan for it: which lane builds on whose branch,
    or which one merges `origin/master` after the other lands. A merge queue tests stacked changes together, so an
    overlap is merge work planned at the brief, never a conflict found in the queue: on 12-05 #1880's 14:45 brief went to
    the CI lane on the five files the speed lane's open #1874 held, which waited on it, and #1874 conflicted when #1882
    landed (retro 18:2xZ, finding 1). A lane lock was tried and dropped: #1891's files sat in both the engine's and the
    laws' open pull requests, so no lane could take it."""
    if "## Agent Brief" not in text:
        return
    files = brief_files(text)
    heading = re.search(r"\*\*Overlap[:.]\*\*", text)
    overlap = text[heading.end():].split("\n**", 1)[0] if heading else ""
    out = subprocess.run(["gh", "pr", "list", "--repo", "heyJordanParker/php-sharp", "--state", "open", "--limit", "100",
                          "--json", "number,headRefName,files"], capture_output=True, text=True, timeout=30)
    for pr in json.loads(out.stdout or "[]"):
        held = sorted(files & {file["path"] for file in pr["files"]})
        if held and pr["headRefName"] not in (f"issue/{issue}", f"blocking/{issue}") and f"#{pr['number']}" not in overlap:
            deny(f"#{issue}'s brief changes {', '.join(held)}, which open #{pr['number']} ({pr['headRefName']}) holds. Read "
                 f"`gh pr diff {pr['number']}` against the change, and name #{pr['number']} in an `**Overlap:**` paragraph "
                 "with the plan: which lane builds on whose branch, or which merges origin/master after the other lands.")


def require_listed_precedent(issue: str, lines: list) -> None:
    """The precedent box and the newest ruling, which the brief rests on, name the system's own precedent. Every clause
    written since 12-03 is checked as it is written, in require_one_in_progress."""
    box = next(line for line in lines if line.startswith("- [x] precedent:"))
    # The newest ruling by its stamp, as require_ran_brief reads it: an entry lists its rulings newest first or last, and
    # on 12-08 #2095's list-order last was its 18:3x ruling, older than the whole-line rule, so its 23:0x brief was refused.
    now = datetime.datetime.now(datetime.timezone.utc)
    stamped = [(line, re.match(rf"- \[x\] {RULING}", line)) for line in lines if line.startswith("- [x] ruling ")]
    newest = [min(((line, found) for line, found in stamped if found),
                  key=lambda pair: ruling_age(pair[1].groups(), now), default=("", None))[0]]
    for clause in misnamed_precedents("\n".join([box] + newest)):
        deny(f"#{issue}: " + precedent_refusal(clause))


def require_experiments_searched(issue: str, entry: str) -> None:
    """Refuses a speed entry's brief whose boxes never searched benchmark/experiments/ (loop.md section 2 step 2): on 12-01 #1377's
    brief repeated `[profile.dev] opt-level = 1`, dropped on 11-27 and 12-01, and its pull request was reviewed before the
    tick's report flagged the entry.
    The search sits in the newest ruling, since the name anywhere in the entry let 5 research parts through on 12-09:
    #1935's parts 12 to 16 repeated 12-04-1615-one-cargo-profile.md, which cuts 6 and 7's boxes had searched for other
    terms (retro 23:2xZ, finding 1)."""
    if not entry.startswith("Speed:"):
        return
    now = datetime.datetime.now(datetime.timezone.utc)
    stamped = [(line, re.match(rf"- \[x\] {RULING}", line)) for line in entry.splitlines() if line.startswith("- [x] ruling ")]
    newest = min(((line, found) for line, found in stamped if found),
                 key=lambda pair: ruling_age(pair[1].groups(), now), default=("", None))[0]
    if not re.search(r"`(?:timeout \d+ )?trace grep [^`]*benchmark/experiments", newest):
        deny(f"#{issue} is a speed entry whose newest ruling never searched benchmark/experiments/. Run `trace grep` over "
             "benchmark/experiments for this design's own terms, and write that command and the lines it found as the "
             "ruling's `ran:`, with the new reason for any dropped experiment it repeats (loop.md section 2 step 2).")


def require_tested_paths(issue: str, text: str) -> None:
    """Refuses a brief whose `sharp/bin/test` criterion names a path that holds no test on origin/master: on 12-04 the
    briefs of #1751 and #1744 named Zend/tests/sharp/HttpServer, which holds no .phpt, and both builders stopped on it.
    A test file the brief's files list as `(new)` is the change's own, so on 12-12 #2362's brief, whose criteria run the
    two tests it adds, was refused."""
    added = set(re.findall(r"`([\w.\-]+(?:/[\w.\-]+)+\.(?:phpt|rs))`[^\n]*\(new\)", text))
    for command in re.findall(r"`(sharp/bin/test [^`]*)`", text):
        for path in re.findall(r"(?:^|\s)((?:Zend|ext|sapi|sharp|tests)/[^\s`]+)", command[len("sharp/bin/test"):]):
            if path in added:
                continue
            listed = subprocess.run(["git", "ls-tree", "-r", "--name-only", "origin/master", "--", path],
                                    capture_output=True, text=True, timeout=30).stdout.split()
            if not any(name.endswith((".phpt", ".rs")) for name in listed):
                deny(f"#{issue}'s brief runs `{command}`, and {path} holds no test on origin/master. Name the test "
                     "files the criterion runs, read with `git ls-tree origin/master` (loop.md section 5).")


def require_newest_release(issue: str, lines: list) -> None:
    """Refuses a brief whose verified box ran on a mago older than the newest release (loop.md section 2 step 3): on 11-25 the
    #817 entry was verified on 0.6.52 while 0.7.3 was out (session review)."""
    verified = next((line for line in lines if line.startswith("- [x] verified:")), "")
    versions = set(re.findall(r"\b0\.\d+\.\d+\b", verified))
    if not versions:
        return
    out = subprocess.run(["gh", "release", "view", "--repo", "heyJordanParker/php-sharp", "--json", "tagName"],
                         capture_output=True, text=True, timeout=30)
    newest = json.loads(out.stdout or "{}").get("tagName", "").lstrip("v")
    if newest and newest not in versions:
        deny(f"#{issue}'s verified box ran on {', '.join(sorted(versions))}, and the newest release is {newest}. "
             "Rerun the repro on it, then brief (loop.md section 2 step 3).")


# Each open issue's newest comment, by GraphQL's `comments(last: 1)`: `gh issue list --json comments` gives an issue's first
# 100 comments only, so on 12-10 #2126's 100th, a builder's from 03:30Z, read as its newest while its 106th was my brief,
# and every new brief was refused.
LAST_COMMENTS = ("query { repository(owner: \"heyJordanParker\", name: \"php-sharp\") { issues(states: OPEN, first: 100, "
                 "orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number comments(last: 1) { nodes { body createdAt } } } } } }")
LAST_COMMENTS_SHAPE = "[.data.repository.issues.nodes[] | {number, comments: .comments.nodes}]"


def require_backlog_read(issue: str) -> None:
    """Refuses a new Agent Brief or Research brief while another open issue's newest comment is a builder's, unanswered
    over 2 h: on 12-05 20:5xZ ten such results waited 2 to 6.5 h while new briefs went out, and #1915 was filed as a
    duplicate of #1899, whose research no one had read (the language owner: "make sure you're triaging everything")."""
    out = subprocess.run(["gh", "api", "graphql", "-f", f"query={LAST_COMMENTS}", "--jq", LAST_COMMENTS_SHAPE],
                         capture_output=True, text=True, timeout=30)
    now = datetime.datetime.now(datetime.timezone.utc)
    waiting = [f"#{each['number']}" for each in json.loads(out.stdout or "[]")
               if str(each["number"]) != issue and each.get("comments")
               and not each["comments"][-1]["body"].startswith("> *This was generated by AI during triage.*")
               and (now - datetime.datetime.fromisoformat(each["comments"][-1]["createdAt"].replace("Z", "+00:00")))
               .total_seconds() > 7200]
    if waiting:
        deny(f"A builder's result has waited over 2 h on {', '.join(waiting)}. Read each and answer it with its ruling, a "
             "Brief update, a close or a whole brief, before a new brief goes out (loop.md section 2).")


def require_linux_criterion(issue: str, text: str) -> None:
    """Refuses an Agent Brief that changes a CI build script with no criterion in the Linux image, where staging runs it:
    on 12-10 #1800's cut 7 passed two Mac clones, and staging failed it on Linux (retro 05:1xZ, finding 3)."""
    if "## Agent Brief" not in text:
        return
    files = text.split("**Files it changes:**", 1)[-1].split("**Acceptance criteria:**", 1)[0]
    criteria = text.split("**Acceptance criteria:**", 1)[-1].split("**Out of scope:**", 1)[0]
    if re.search(r"sharp/bin/(?:build-mago|relocate)\b|sharp/docker/", files) and not re.search(
            r"sharp/docker/run\b|php-sharp-linux", criteria):
        deny(f"#{issue}'s brief changes a CI build script, and no criterion runs in the Linux image. Add one that runs "
             "through `sharp/docker/run` or in the `php-sharp-linux` image, as staging runs it.")


def names(text: str, tool: str) -> bool:
    """Whether a post names a tool as a whole word or path: on 12-10 #1801's brief was refused twice for asking a run of
    `sharp/docker/run`, since `sharp/docker/runtime/runtime.Dockerfile` holds it."""
    return re.search(re.escape(tool) + r"(?![\w/-]|\.\w)", text) is not None


def require_ran_brief(issue: str, text: str) -> None:
    """Refuses a brief or Brief update holding code or a command, a backticked span with a space, `(` or `;`, until the
    newest ruling of its entry holds `ran: \\`<command>\\`` that compiled that code or ran that command, which
    require_ran_reads checks ran this session. On 12-06 #1731's 13:58 update designed a settable `status` that spec 6.1
    refuses, and #1903's 14:29 brief named a build-mago step that can't build in a folder of its own: each builder found
    it by running it, a round each (retro 14:3xZ, findings 2 and 4)."""
    # Spans are paired in order, so the prose between one span's close and the next one's open is never read as a
    # command: on 12-07 #2005's update of plain paths was refused for "as its library, as part 1 did".
    if not any(re.search(r"[ (;]", span) for span in re.findall(r"`([^`\n]*)`", text)):
        return
    rulings = re.findall(rf"^- \[x\] ({RULING}.*)$", entry_for(issue) or "", re.MULTILINE)
    now = datetime.datetime.now(datetime.timezone.utc)
    newest = min(rulings, key=lambda ruling: ruling_age(ruling[1:], now), default=("",))[0]
    if "ran: `" not in newest:
        deny(f"#{issue}'s post holds code or commands, and its newest ruling holds no `ran: \\`<command>\\` <what it "
             "printed>`. Compile its PHP# lines with the released mago in a scratch project, stubbing each member the "
             "change adds, and run each command it names, or its `--help` or a dry run, then add the run to the ruling.")
    # A count the brief asks for runs first where the brief names it: on 12-07 five dispatches asked for counts no run had
    # made, callgrind with no Valgrind on the Studio twice, dhat, a noisy speed.php, and speed.php in an image with no
    # rsync, and each builder came back blocked (retro 22:3xZ, finding 1).
    # Every command the ruling ran counts, a search excepted: on 12-08 #1802's and #2162's rulings ran the image after a
    # `trace grep`, and only the first command was read.
    ran = " ".join(span for span in re.findall(r"`([^`\n]+)`", newest[newest.index("ran: `"):])
                   if not span.startswith("trace "))
    # A profiler is a tool the image may lack: on 12-08 #1935 part 6 asked for `perf record` in the php-sharp-linux image,
    # which has no perf, and its steps 2 and 3 came back blocked.
    # An Agent Brief's repro runs before its mechanism is stated: on 12-09 #2234's brief went out three times in 24
    # minutes, each stating a mechanism its fixture never ran (retro 17:1xZ, finding 4).
    verified = re.search(r"(?m)^\*\*Verified:\*\*[^`\n]*`([^`\n]+)`", text) if "## Agent Brief" in text else None
    if verified and " ".join(verified[1].split()[:2]) not in ran:
        deny(f"#{issue}'s brief is verified by `{verified[1]}`, and its newest ruling's `ran:` never ran it. Run the "
             "repro as **Verified:** names it, then write that run and what it printed as `ran:`.")
    # strace too: on 12-09 #2126 part 29 named it in the dev image, which has none (retro 23:2xZ, finding 3).
    # The spec harness too: on 12-12 #2448's 09:50 brief said `sharp/bin/spec` would drop two codes after a compile
    # that refuses the whole file, and the laws lane found it 40 minutes in (retro 11:03Z, finding 2).
    for tool in ("speed.php", "cachegrind", "callgrind", "dhat", "sharp/docker/run", "perf record", "perf stat", "samply",
                 "strace", "sharp/bin/spec"):
        if names(text, tool) and tool not in ran:
            deny(f"#{issue}'s post asks for a run of `{tool}`, and its newest ruling's `ran:` never ran it. Run the "
                 "count the brief asks for, on the machine and in the image it names, then write that run as `ran:`.")
    # A type the post decides compiles before it goes out: on 12-12 #2408's brief made `HttpResponseFeature` a pure
    # `public interface`, which the compiler refuses for an implementation with effects, and the engine lane blocked 32
    # minutes in (retro 03:05Z, finding 2).
    declared = re.search(r"`[^`\n]*\b(?:interface|class|struct|enum) [A-Z][^`\n]*`|`public (?:effect |final |abstract )*"
                         r"(?:interface|class|struct|enum)`", text)
    if declared and not re.search(r"\bmago\b[^`]*\bcompile\b", ran):
        deny(f"#{issue}'s post decides the type {declared[0]}, and its newest ruling's `ran:` compiled nothing. Compile "
             "the type, with a stub of each member, in a scratch project with the released mago, then write that "
             "`mago --threads 4 compile` run and what it printed as `ran:`.")
    # An application's rules run only where composer.json says `"type": "project"`: on 12-12 #2434's 06:01 update
    # rested on two compiles in scratch projects of type `library`, where `invalid-array-index` never fires, and the laws
    # lane spent about 45 minutes and a closed pull request on it (retro 06:54Z, finding 1).
    if re.search(r"\bmago\b[^`]*\bcompile\b", ran) and not re.search(r"""type[`"' :]*project\b""", newest):
        deny(f"#{issue}'s newest ruling compiles with mago and doesn't say the scratch project's composer type. Compile "
             "in a scratch project whose composer.json says `\"type\": \"project\"`, so the application rules run, and "
             "write that type in the ruling.")
    # A count is the Linux image's, never macOS's, whose instructions include the kernel's work and spread 3.3 to 5.8%
    # between rounds of one build: on 12-08 #2093 cut 3's brief asked for macOS counts and went out again 27 minutes
    # later (retro 12-08 02:3xZ, finding 2).
    # An Agent Brief's own criteria run before it goes out, and a count runs on the project it counts: on 12-08 #2139's
    # briefed `--chmod=Du+w` failed its first criterion, a speed.php round the ruling had started only for its usage
    # line, and five more briefs came back from a builder in 4 hours (retro 06:2xZ, finding 1). A test or a build is the
    # builder's to run, since the maintainer never runs cargo.
    for command in re.findall(r"(?m)^- \[ \] `([^`\n]+)` (?:prints|gives|exits|finds|shows)\b", text):
        if not re.search(r"\bcargo\b|CARGO_|sharp/bin/(?:test|build-mago)", command) and \
                " ".join(command.split()[:2]) not in ran:
            deny(f"#{issue}'s brief has the criterion `{command}`, and its newest ruling's `ran:` never ran it. Run it "
                 "on origin/master as the criterion names it, then write that run and what it printed as `ran:`.")
    # A speed.php run with no `--project` counts c2ks, as the SPEED job runs it, so only a run that printed its usage line
    # counted nothing: on 12-09 #2126 part 27's ruling ran it as SPEED does, printed c2ks's edit, and was refused.
    if "speed.php" in text and "speed.php" in ran and "Usage: php benchmark/speed.php" in newest:
        deny(f"#{issue}'s post asks for a speed.php count, and its ruling's speed.php run printed only its usage. Run it "
             "as the brief names it: with no `--project` for c2ks, as SPEED does, or with `--project "
             "/Volumes/PHPSharpScratch/frozen` and its `--scenarios`.")


def require_count_image(issue: str, text: str) -> None:
    """Refuses a post asking for a count that names no Linux image to count in, as bench.md's counts name theirs.
    benchmark/runtime.sh counts a request in the released image its argument names, what users run: on 12-12 #2451's
    runtime research was refused for naming neither `sharp/docker/run` nor `php-sharp-linux`."""
    if any(names(text, tool) for tool in ("speed.php", "cachegrind", "callgrind", "dhat")) and not any(
            names(text, image) for image in ("sharp/docker/run", "php-sharp-linux", "benchmark/runtime.sh")):
        deny(f"#{issue}'s post asks for a count and names neither `sharp/docker/run`, the `php-sharp-linux` image nor "
             "`benchmark/runtime.sh`. Name the Linux image the count runs in, as bench.md's counts do.")


NUMBER = r"(?<![\d.,])(?:\d+(?:,\d{3})*\.\d+|\d{1,3}(?:,\d{3})+)(?![\d.,]?\d)"
TRACKER_READ = r"\bgh (?:issue|pr) view\b|\bgh api\b[^\n]*(?:issues|comments)"


def require_own_numbers(event: dict, issue: str, text: str) -> None:
    """Refuses a research brief that restates a number from a builder's report on the issue that no command of this
    session's last three hours printed, a read of the tracker aside: on 12-11 #2324's part 3 rested on part 2's "14.3 s
    of imports", which part 3 measured at 0.56 s, about 140 lane-minutes (retro 00:50Z, finding 2)."""
    reported = "\n".join(comment["body"] for comment in issue_of(issue)["comments"]
                         if not comment["body"].startswith("> *This was generated by AI during triage.*"))
    since = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=3)).strftime("%Y-%m-%dT%H:%M:%S")
    printed = "\n".join(result.get("output", "") for result in session_results(event)
                        if result.get("name") == "Bash" and result.get("at", "") >= since
                        and not re.search(TRACKER_READ, (result.get("input") or {}).get("command", "")))
    borrowed = sorted({number for number in re.findall(NUMBER, text)
                       if re.search(rf"(?<![\d.,]){re.escape(number)}(?![\d.,]?\d)", reported) and number not in printed})
    if borrowed:
        deny(f"#{issue}'s research brief states {', '.join(borrowed[:8])} from a builder's report, which no command of "
             "yours printed. Rerun the measurement and write the brief from its output, or leave the number out.")


def require_searched_symbols(event: dict, issue: str, text: str) -> None:
    """Refuses a brief naming a code symbol no command of this session searched or ran: on 12-07 #2084, #2087 part 1,
    #1809 cut 2 and #2093 part 2 were redone on symbols, crates or binaries the maintainer never searched that turn, and
    #2057's design took the builders' code facts as its own (retros 18:4xZ findings 5 and 6, 10:3xZ finding 3). A research
    brief also names what intake and its archive already hold on it: #2076 spent four parts on a fact the record held
    (retro 15:2xZ, finding 5)."""
    spans = re.findall(r"`([A-Za-z_][A-Za-z0-9_]*(?:::[A-Za-z_][A-Za-z0-9_]*)*)(?:\(\))?`", text)
    symbols = {span for span in spans if "_" in span.strip("_") or "::" in span or re.search(r"[a-z][A-Z]", span)
               or re.fullmatch(r"[A-Z][a-z]{2,}", span)}
    # A type's member is a name too, as `Class<T>.parse` and a one-word type such as `Declaration` are: on 12-11 #2337's
    # brief named a `Declaration` field and #2362's Brief update 2 a `Class<T>.parse` no command read or ran (retros
    # 11:06Z finding 3 and 14:52Z finding 2).
    symbols |= {member for member in re.findall(r"`[A-Z][A-Za-z0-9_]*(?:<[^`<>]*>)?\.([a-z][A-Za-z0-9_]*)\(?", text)}
    ran = "\n".join((result.get("input") or {}).get("command", "") for result in session_results(event)
                    if result.get("name") == "Bash")
    missing = sorted(symbol for symbol in symbols if symbol.split("::")[-1] not in ran)
    if missing:
        deny(f"#{issue}'s post names {', '.join(missing[:8])}, which no command of this session searched or ran. Run "
             "`trace grep --revision origin/master` for each and check the brief against what it prints.")
    if "## Research brief" in text:
        require_own_numbers(event, issue, text)
    if "## Research brief" in text and not re.search(r"trace grep[^\n]*intake-archive\.md", ran):
        deny(f"#{issue}'s research brief goes out before a search of the record: run `trace grep` of its key terms over "
             "~/.claude/orchestrate/php-sharp/intake.md and intake-archive.md, so no part measures a fact already held.")


def check(event: dict, verb: str, issue: str | None, text: str) -> None:
    """Refuses one call that posts a brief or a ready-for-agent label before its intake entry is ready. An update is
    written `Brief update:` and nothing else: on 12-07 #2023's "Brief update 2:" passed every check below unread."""
    if verb == "comment" and re.search(r"(?m)^Brief update\b(?!:)", text):
        deny("Open the update with exactly `Brief update:`, which the builder's dispatch and these checks read.")
    # A triage post opens with its triage line (loop.md section 2), which the tick's unread check and `is_update` read first: on
    # 12-08 #2093's and #1896's updates opened `Brief update:`, so neither counted toward its brief's updates, and the
    # tick listed them with #2128's and #2095's briefs as builders' comments waiting to be read.
    # The text is the command, then each body file, so a brief's heading or `Brief update:` before the line marks it.
    line = text.find("> *This was generated by AI during triage.*")
    if verb == "comment" and line >= 0 and re.search(r"Brief update:|## Agent Brief|## Research brief", text[:line]):
        deny("Open the post with `> *This was generated by AI during triage.*`, then a blank line, then `Brief update:` "
             "or the brief's heading.")
    if verb == "comment" and issue and "This was generated by AI during triage." in text and re.search(
            r"## Agent Brief|## Research brief|Brief update:", text):
        each(lambda: require_ran_brief(issue, text), lambda: require_count_image(issue, text),
             lambda: require_searched_symbols(event, issue, text), lambda: require_no_wait_on_merge(issue, text),
             lambda: require_linux_criterion(issue, text))
    # Only my update is one, as is_update reads it: on 12-08 00:4xZ the speed lane's #2020 results quoted the words
    # `Brief update:` from the comments it tabled, and were refused for a ruling box only an update needs.
    if verb == "comment" and issue and is_update({"body": text}):
        comments = require_few_updates(issue)
        require_ruling(issue, comments)
        require_ruling_after_last_post(issue)
    briefs = "## Agent Brief" in text or "## Research brief" in text or "ready-for-agent" in text
    if not briefs:
        return
    # A builder's post carries no triage line, so a heading of a brief in it is its results, misnamed: on 12-05 the CI
    # lane's #1868 results opened "## Research brief: the facts" and were refused for a ruling only the maintainer writes.
    if verb == "comment" and "This was generated by AI during triage." not in text:
        deny("A builder's results open with `## Research results, part <n>: <the finding>`, never a brief's heading. "
             "Rename the heading and post again.")
    # A `verified:` box filled from an issue's comments carries another agent's numbers: on 12-05 #1849, #1856 and #1872
    # went out for research on a lane's report and each closed as no defect of PHP#'s (retro 14:2xZ, finding 2).
    verified = re.search(r"^- \[x\] verified:.*$", entry_for(issue or "") or "", re.MULTILINE)
    if verified and re.search(r"/comments\b|\bgh issue view\b", verified.group(0)):
        deny(f"#{issue}'s `verified:` box reads an issue's comments, which hold another agent's claim. Reproduce it with "
             "your own command on the released mago, CI's run log or the frozen project, then check the box (loop.md section 2).")
    if verb == "comment" and ("## Agent Brief" in text or "## Research brief" in text):
        each(lambda: require_backlog_read(issue or ""), lambda: require_nothing_unowned(issue or ""),
             lambda: require_compiled_programs(event, issue or "", text))
    elif verb == "comment" and "This was generated by AI during triage." in text and re.search(r"(?m)^Brief update:", text):
        require_compiled_programs(event, issue or "", text)
    if "## Research brief" in text and "## Agent Brief" not in text and "ready-for-agent" not in text:
        if entry_for(issue or "") is None:
            deny(f"#{issue} has no entry in ~/.claude/orchestrate/php-sharp/intake.md with its `issue:` box. Write it first (loop.md section 2).")
        # The limit holds when the part is posted, not only when it is dispatched: on 12-04 #1712's part 4 went out
        # past it, and only its dispatch was refused, so the lane's builder held a brief it could never get.
        # One part past the limit measures a fact the issue's design rests on and facts.py finds failing or unmeasured:
        # on 12-08 the limit moved #2126's research onto the maintainer, who guessed cut 2 (retro 23:0xZ, finding 3).
        parts = research_parts(issue, frozenset({issue}))
        if parts > RESEARCH or (parts == RESEARCH and not failing_facts(entry_for(issue or "") or "")):
            deny(f"#{issue} already holds {parts} research briefs since its last Agent Brief, counting the issues it "
                 "continues. Brief the change its parts located as a whole `## Agent Brief`, or, when the design's "
                 "`## Facts` hold one facts.py finds failing or unmeasured, one more part that measures it (loop.md section 2).")
        # A part names the build it measures: on 12-06 #1982's parts 3 and 4 measured an older program that printed to
        # stderr, found only by part 5 (retro 12-06 23:5xZ, finding 5).
        if not re.search(r"origin/master|\bv?\d+\.\d+\.\d+\b|\b[0-9a-f]{11,40}\b", text):
            deny(f"#{issue}'s research brief names no build to measure. Name `origin/master`, a release version or a "
                 "commit, so its counts come from one program (loop.md section 6).")
        require_fresh_ruling(issue, 30)
        require_ruling_after_last_post(issue)
        return
    if verb == "create":
        deny("A new issue is filed needs-triage. Brief it once its intake entry in ~/.claude/orchestrate/php-sharp/intake.md has every box checked (loop.md section 2).")
    entry = entry_for(issue)
    if entry is None:
        deny(f"#{issue} has no entry in ~/.claude/orchestrate/php-sharp/intake.md. Write it first, and brief it once every box is checked (loop.md section 2).")
    lines = [line.strip() for line in entry.splitlines()]
    checked = {key for key in REQUIRED if any(line.startswith(f"- [x] {key}") for line in lines)}
    if any(line.startswith("- [x] proposal: `proposals/") for line in lines):
        checked.add("design")
    unchecked = [line for line in lines if line.startswith("- [ ]") and line[6:].startswith(REQUIRED)]
    missing = [key for key in REQUIRED if key not in checked]
    if missing or unchecked:
        deny(f"#{issue}'s intake entry is not ready: " + "; ".join(missing + unchecked) + ". Every box is checked with what it asks for before the brief (loop.md section 2)."
             + (" `- [x] built on:` names each PHP extension, library or engine mechanism the design uses or keeps, against "
                "the Rust, C or C++ library that does the same job, and why the one chosen serves PHP# better."
                if "built on" in missing else ""))
    each(lambda: require_fresh_ruling(issue, 30), lambda: require_ruling_after_last_post(issue),
         lambda: require_tested_paths(issue, text), lambda: require_named_overlap(issue, text),
         lambda: require_code_change(issue, text),
        lambda: require_ci_repro(issue, text),
        lambda: require_class_list(issue, text),
         lambda: require_request(issue, entry, lines), lambda: require_listed_precedent(issue, lines),
         lambda: require_experiments_searched(issue, entry), lambda: require_speed_criterion(issue, text, entry),
         lambda: require_newest_release(issue, lines), lambda: require_facts(issue, entry))


def require_speed_criterion(issue: str, text: str, entry: str) -> None:
    # SPEED gates every count `benchmark/speed.php` takes, Lean's heartbeats among them, so a speed brief that changes the
    # compiler, the laws or the engine is judged by all of them: on 12-07 #2023's brief named instructions alone, and SPEED
    # failed its pull request on +9 to +25 thousand heartbeats (retro 02:3xZ, finding 1). A test file is no code SPEED
    # measures: on 12-08 #2095's cut 6, which only deletes tests of two crates, was refused for naming no count. Only the
    # brief's own files count: on 12-08 #2199's brief, which changes two CI scripts, was refused for the Cargo.toml its
    # **Overlap:** line named as another pull request's.
    changes = text.split("**Files it changes:**", 1)[-1].split("**Overlap:**", 1)[0].split("**Acceptance criteria:**", 1)[0]
    measured = [path for path in re.findall(r"`((?:sharp/mago|ext/sharp|Zend|sapi)/[^`\s]*)`", changes)
                if "/tests/" not in path and not path.endswith(".phpt")]
    if "## Agent Brief" in text and entry.startswith("Speed:") and measured and "benchmark/speed.php" not in text:
        deny(f"#{issue}'s brief changes code SPEED measures and names no `benchmark/speed.php` criterion. Add one comparing "
             "every count it prints, before and after, as SPEED does (loop.md section 5, a speed criterion).")


def require_compiled_programs(event: dict, issue: str, text: str) -> None:
    """Refuses a brief that holds a PHP# program no `mago compile` of this session ran: on 12-09 #2153 cut 2's brief
    (03:00Z) claimed `Routes`' constructor sets status 404 from a program never compiled, and three Brief updates and a
    new brief followed by 03:19Z (retro 06:30Z, finding 5)."""
    # A brief that tells the builder to call a library member holds a program too: on 12-11 #2362's Brief update 2 told
    # the worker to decode with `Class<T>.parse`, which read no event, and no compile tried it (retro 14:52Z, finding 2).
    if not re.search(r"```(?:sharp|php#)\b|`[A-Z][A-Za-z0-9_]*(?:<[^`<>]*>)?\.[a-z][A-Za-z0-9_]*\(", text):
        return
    commands = [(result.get("input") or {}).get("command", "") for result in session_results(event)
                if result.get("name") == "Bash" and not result.get("isError")]
    if not any(re.search(r"\bmago\b[^\n|;&]*\bcompile\b", command) for command in commands):
        deny(f"#{issue}'s brief holds a PHP# program, and no `mago compile` of it ran in this session. Write it into a "
             "probe project in docs/agents/<YYYYMMDD>-<slug>/, compile it with the released mago, and quote what it "
             "printed under **Verified:**.")


def require_rules_run(event: dict, head: str) -> None:
    """Refuses REVIEW of a head that changes a rulebook rule until a full `rulebook check`, every file each rule covers,
    passed in this session: on 12-08 a rule landed with 13 errors on master, and `require-local-loop-variables` with 19,
    9 of them its own false positives (retro 23:0xZ, finding 9; loop.md section 7)."""
    number = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/commits/{head}/pulls", "--jq", ".[0].number"],
                            capture_output=True, text=True, timeout=30).stdout.strip()
    files = subprocess.run(["gh", "pr", "view", number, "--repo", "heyJordanParker/php-sharp", "--json", "files", "--jq",
                            ".files[].path"], capture_output=True, text=True, timeout=30).stdout.split() if number else []
    rules = [file for file in files if file.startswith(".claude/rulebook/")]
    if not rules:
        return
    passed = [(result.get("input") or {}).get("command", "") for result in session_results(event)
              if result.get("name") == "Bash" and not result.get("isError")]
    if not any(re.search(r"\brulebook check\b(?![^\n]*--stdin)", command) for command in passed):
        deny(f"Head {head[:11]} changes {', '.join(rules)}. Run `rulebook check` on the pull request's tree, every file each "
             "rule covers, and fix each finding in the rule or brief it, before REVIEW (loop.md section 7).")


def require_proposal_system(event: dict, path: str) -> None:
    """Refuses a design whose `## Precedent` cites a system other than its issue's: the rulings' same-system check read
    intake alone, and on 12-08 the server issues' proposal went to the language owner on another system's precedent and
    waited 5 h 16 min (retro 23:0xZ, finding 1). The issue's system is the one its precedent box and rulings cite, which
    the ruling check holds to one."""
    given = event.get("tool_input", {})
    before = Path(path).read_text() if Path(path).is_file() else ""
    after = given["content"] if "content" in given else before.replace(given.get("old_string", ""),
                                                                       given.get("new_string", ""), 1)
    if "## Precedent" not in after:
        return
    section = after.split("## Precedent", 1)[1].split("\n## ", 1)[0]
    lines = {system: f"{system}: {precedent}" for system, precedent in precedents().items()}
    for issue in set(re.findall(r"^# .*?\(#(\d+)", after, re.MULTILINE)):
        entry = entry_for(issue) or ""
        cited = {lines[system] for line in re.findall(r"^- \[x\] (?:ruling .*|precedent: .*)$", entry, re.MULTILINE)
                 for system in re.findall(r"\bprecedent: ([^:;]+):", line) if system in lines}
        if cited and not any(line.lower() in section.lower() for line in cited) and "system changed:" not in section:
            deny(f"{Path(path).name}'s `## Precedent` doesn't cite #{issue}'s system, `{sorted(cited)[0]}`. Copy that "
                 "line, or write `system changed: <why the issue's system is now another>` in the section.")
        # One system, no second witness: on 12-09 #2212's section cited .NET's line and Rust as more evidence (retro
        # 13:2xZ, finding 8). A second line of precedents.md quoted beside the issue's is refused. A precedent's bare
        # name can't be told from a fact about it, as "Kotlin's withTimeout" under Kotlin on the JVM, so names aren't.
        others = [line for line in lines.values() if line not in cited and line.lower() in section.lower()]
        if cited and others:
            deny(f"{Path(path).name}'s `## Precedent` quotes `{others[0][:80]}` beside #{issue}'s system. Cite its one "
                 "system and copy only it (precedents.md).")


def require_no_wait_on_merge(issue: str, text: str) -> None:
    """Refuses a brief that starts once an open pull request merges: a lane builds its next issue while its pull request
    is in CI or the queue (loop.md section 6), on that pull request's branch when they share files. On 12-08 the speed lane's
    briefs waited "once PR #2188 has merged" (retro 23:0xZ, finding 2), and on 12-09 cut 5 of #1935 held the speed lane
    idle on PR #2215's merge until its 12:32 Brief update."""
    for number in re.findall(r"\b(?:once|after|when|until)\s+(?:PR|pull request)\s+#(\d+)\s+(?:has\s+)?(?:merge|land)",
                             text, re.IGNORECASE):
        state = subprocess.run(["gh", "pr", "view", number, "--repo", "heyJordanParker/php-sharp", "--json", "state",
                                "--jq", ".state"], capture_output=True, text=True, timeout=30).stdout.strip()
        if state == "OPEN":
            deny(f"#{issue}'s brief starts once open PR #{number} merges, which holds the lane idle while it waits. Build "
                 f"on PR #{number}'s branch, named under **Overlap:**, with the pull request against master.")


def failing_facts(entry: str) -> bool:
    """Whether facts.py finds a fact of a design `entry` names failing or unmeasured."""
    return any(subprocess.run([sys.executable, str(FACTS), str(INTAKE.parent / design)], capture_output=True, text=True,
                              timeout=110).returncode
               for design in re.findall(r"- \[x\] (?:design|proposal): `(proposals/[^`]+\.md)`", entry))


def require_facts(issue: str, entry: str) -> None:
    for design in re.findall(r"- \[x\] (?:design|proposal): `(proposals/[^`]+\.md)`", entry):
        run = subprocess.run([sys.executable, str(FACTS), str(INTAKE.parent / design)], capture_output=True, text=True, timeout=110)
        if run.returncode:
            deny(f"#{issue}'s design rests on a fact that fails today:\n{run.stdout.strip()}")


# A crash refuses the call, as a failed check does: from 16:01Z to 18:4xZ on 12-06 a local named `entries` shadowed
# `entries()`, every REVIEW and mail check raised, and the hook's non-blocking exit let each call through (retro
# 18:2xZ, finding 2). An edit of this file passes, so a crash can be fixed.
EVENT = json.load(sys.stdin)
try:
    main(EVENT)
except Refused:
    pass
except Exception:
    if Path(EVENT.get("tool_input", {}).get("file_path", "")).resolve() != Path(__file__).resolve():
        REFUSALS.append(f"The intake gate crashed, so it refuses the call. Fix .claude/hooks/intake_gate.py first:\n{traceback.format_exc()}")
if REFUSALS:
    refuse()

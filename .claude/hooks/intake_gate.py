"""Refuses a brief or a ready-for-agent label for an issue whose intake entry has a box left unchecked."""

import collections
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
sys.path.insert(0, str(Path(__file__).parent))
LOOP = __import__("maintain_tick")
RECORDS = LOOP.records
INTAKE = Path(LOOP.LOOP) / "intake.md"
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
RESEARCH = 1
REPRODUCES = re.compile(r"^(?:\w+=\S+\s+|timeout\s+\d+\s+|taskpolicy\s+-c\s+\w+\s+)*(?:\S*/)?"
                        r"(?:mago|sharp|php|docker|ssh|tar|curl|run|runtime\.sh)(?=\s|$)"
                        r"|^gh\s+run\s+view\b|^gh\s+api\s+\S*/actions/(?:jobs|runs)/")
# monitor.sh writes it when `ssh "$SHARP_HOST"` first fails and deletes it once ssh answers.
HOST_DOWN = INTAKE.parent / "host.down"
# The Stop hook excuses a lane waiting on the test host for the same briefs this gate holds, from one pattern.
HOST_ONLY = LOOP.HOST_ONLY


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
            "comments": sorted([{"createdAt": comment["created_at"], "body": comment["body"] or ""}
                                for page in json.loads(pages.stdout) for comment in page
                                if "<!-- board: " not in (comment["body"] or "")] + posts_of(thread_of(issue)),
                               key=lambda comment: comment["createdAt"][:19])}


# A post docs/agents/20261216-board-record/copy.py copied from the issue on 12-16 stands among the issue's own comments.
COPIED = "before the Board held the record.</sub>"


thread_of = RECORDS.thread_of


def issue_in(thread: str) -> str | None:
    record = RECORDS.synced()
    return str(record[thread]["issue"]) if thread in record else None


def read_thread(thread: str) -> dict:
    read = subprocess.run(["cmod", "board", "read", thread, "--json"], capture_output=True, text=True, timeout=30)
    if read.returncode:
        deny(f"Reading Board thread {thread} failed: {read.stderr.strip()[:200]}")
    return json.loads(read.stdout)


def posts_of(thread: str | None) -> list:
    if not thread:
        return []
    return [{"createdAt": reply["createdAt"], "body": reply["text"]} for reply in read_thread(thread)["replies"]
            if COPIED not in reply["text"][-200:]]


def wake_of(thread: str) -> str:
    return read_thread(thread)["message"]["labels"].get("wake", "")[:8]


def board_calls(command: str, verb: str) -> list:
    """Each `cmod board <verb> <id> …` the shell runs in `command`, as its id and its text: the text argument, the file
    `--file` names, or, for `--file -`, the command itself, which holds the heredoc it reads."""
    try:
        words = shlex.split(command, posix=True)
    except ValueError:
        return []
    found = []
    for at, word in enumerate(words):
        if word != verb or words[max(at - 2, 0):at] != ["cmod", "board"] or at + 1 >= len(words):
            continue
        rest, text = words[at + 2:], ""
        if "--file" in rest[:-1]:
            named = rest[rest.index("--file") + 1]
            text = command if named == "-" else (Path(named).expanduser().read_text(errors="replace")
                                                 if Path(named).expanduser().is_file() else "")
        elif rest and not rest[0].startswith("--"):
            text = rest[0]
        found.append((words[at + 1], text))
    return found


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


def gh_issue_calls(command: str, verbs: tuple) -> list:
    """Each `gh issue <verb>` the shell runs in `command`, as its verb, its issue number and its whole text, read the way
    the shell splits it: on 12-14 a line-based match read only the first line of a `--comment` spanning several, and
    refused #2755's close three times, and it took `gh issue close` inside a grep's pattern for a close."""
    lexer = shlex.shlex(command, posix=True, punctuation_chars=True)
    lexer.whitespace, lexer.commenters = " \t\r", ""
    calls, words = [], []
    try:
        tokens = list(lexer) + ["\n"]
    except ValueError:
        return []
    for token in tokens:
        if token != "\n" and not set(token) <= set(";&|()"):
            words.append(token)
            continue
        start = next((i for i, word in enumerate(words) if word.rsplit("/", 1)[-1] == "gh"), None)
        if start is not None and words[start + 1:start + 2] == ["issue"] and words[start + 2:start + 3] and words[start + 2] in verbs:
            number = words[start + 3] if words[start + 3:start + 4] and words[start + 3].isdigit() else None
            calls.append((words[start + 2], number, shlex.join(words[start:])))
        words = []
    return calls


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
    """Every open record, then the archive a record leaves for once every box is checked, which is when its brief is
    posted: on 12-06 #1982's dispatch found no ruling, and its pull request's REVIEW no diff box, both archived."""
    return RECORDS.entries()


def record_home(issue: str) -> str:
    thread = RECORDS.record_thread(issue)
    return f"the `## Triage record` of its Board thread {thread}" if thread else "$SHARP_LOOP/intake.md"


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


def open_records(but: str = "") -> str:
    return "".join(record for thread, record in RECORDS.thread_records().items() if thread != but)


def require_intake_change(event: dict) -> None:
    """Checks an Edit or Write of intake.md as a change of the open records, thread records included."""
    tool, given = event.get("tool_name"), event.get("tool_input", {})
    before = INTAKE.read_text() if INTAKE.is_file() else ""
    if tool == "Write":
        after = new = given.get("content", "")
        old = before
    elif tool == "Edit":
        count = -1 if given.get("replace_all") else 1
        after = before.replace(given.get("old_string", ""), given.get("new_string", ""), count)
        old, new = given.get("old_string", ""), given.get("new_string", "")
    else:
        return
    require_threadless(before, after)
    others = open_records()
    require_record_change(others + before, others + after, old, new)


def require_board_record(thread: str, text: str) -> None:
    """Checks a `cmod board edit` of a thread's first message whose text holds a `## Triage record`, as an intake edit."""
    new = RECORDS.record_of(text)
    if not new:
        return
    old = RECORDS.thread_records().get(thread, "")
    others = open_records(but=thread) + (INTAKE.read_text() if INTAKE.is_file() else "")
    require_record_change(others + old, others + new, old, new)


def require_threadless(before: str, after: str) -> None:
    """Refuses an intake.md entry for an issue that has a Board thread, whose first message holds its record, as a Linear
    issue's description holds its checklist (the language owner, 12-16: nothing waits only in a queue or loop file)."""
    added = collections.Counter(RECORDS.ISSUE.findall(after)) - collections.Counter(RECORDS.ISSUE.findall(before))
    for issue in sorted(added):
        thread = RECORDS.record_thread(issue)
        if thread:
            deny(f"#{issue}'s record is the `## Triage record` of its Board thread {thread}: change it with "
                 f"`cmod board edit {thread} --file <file>`.")


def require_record_change(before: str, after: str, old: str, new: str) -> None:
    """The checks of a change to the records: `before` and `after` hold every open record around it, and `old` and `new`
    the text it replaces and the text it writes."""
    require_generic_reasons("\n".join(set(new.splitlines()) - set(old.splitlines())))
    require_one_in_progress(before, after, old, new)


def require_one_in_progress(before: str, after: str, old: str, new: str) -> None:
    """Refuses a records edit that leaves several entries in progress without lowering their count: on 11-24 three
    were in progress at once, and the language owner's correction that morning was one entry at a time (loop.md section 2)."""
    if in_progress(after) > 1 and in_progress(after) >= in_progress(before):
        deny(f"This edit leaves {in_progress(after)} intake entries marked (in progress). One entry is worked at a time: "
             "mark the others (waiting on …) or (paused at …) with where each stopped (loop.md section 2).")
    # A ruling box carries its date and ten minutes, which ruling_age reads to order an issue's rulings.
    unread = r"^- \[x\] ruling (?!\d\d-\d\d \d\d:\dx\b).*$"
    if set(re.findall(unread, new, re.MULTILINE)) - set(re.findall(unread, old, re.MULTILINE)):
        deny("Stamp a ruling box `ruling MM-DD HH:Mx`, the day and the ten minutes it was written in, as "
             "`ruling 12-09 10:1x`.")
    # A new ruling is stamped no later than the ten minutes it is written in, since a later stamp reads as newer than the
    # next post and passes require_ruling_after_last_post, and its precedent is a precedents.md line verbatim, which
    # require_ruling counts: on 12-14 ten rulings carried the next ten minutes' stamp, and #2648's update was refused
    # four times as holding 0 whole rulings for a rustc-perf line written in six rulings from memory (retro 06:47Z,
    # finding 3).
    now = datetime.datetime.now(datetime.timezone.utc)
    current = f"{now:%m-%d %H}:{now.minute // 10}"
    for ruling in re.findall(r"^- \[x\] ruling (\d\d-\d\d \d\d:\d)x ?(\([^)\n]*\))?(.*)$", new, re.MULTILINE):
        if f"ruling {ruling[0]}x {ruling[1]}".rstrip() in old:
            continue
        if ruling[0] > current:
            deny(f"This ruling is stamped `ruling {ruling[0]}x`, later than now. Stamp it `ruling {current}x`, the ten "
                 "minutes it was written in.")
        for clause in misnamed_precedents(ruling[2]):
            deny(f"This ruling's precedent `{clause[:90]}` is no line of precedents.md. Copy its system's line whole, as "
                 "`grep -n '^- <system>:' $SHARP_LOOP/precedents.md` prints it.")
    # A red check's cause is the failed test its job's log prints: on 12-03 08:4x staging run 47067282589 was blamed on
    # the batch's one pull request, from the run's CI_PASSED alone, and the log showed a setpgid race no pull request
    # made (retro 06:2x-10:2x).
    for ruling in re.findall(r"^- \[x\] ruling [^(\n]*\([^)\n]*red check[^\n]*", new, re.M):
        if ruling not in old and " log" not in ruling.split("options:")[0]:
            deny("A red check's ruling reads the failed job's log first: name it in `read:` (`gh run view <run> --log-failed`, "
                 "or the job's log saved in docs/agents/) with the failed test's own line, before naming a cause.")
    if proposed_red_checks(after) > proposed_red_checks(before):
        deny("A red check is PHP#'s own build, CI or process, which the maintainer decides: it takes no proposal box. "
             "Only a change to what a PHP# program says or means goes to the language owner (loop.md section 2).")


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


def proposed_red_checks(text: str) -> int:
    """Red-check entries that carry a proposal box. On 11-24 the maintainer filed the Mac runner's cost and the lanes'
    split as proposals for the language owner, who owns the specimen, while CI and the process are the maintainer's."""
    entries = re.split(r"^(?=## )", text, flags=re.MULTILINE)
    return sum(1 for entry in entries if "(red check)" in entry.split("\n", 1)[0] and re.search(r"^- \[.\] proposal:", entry, re.MULTILINE))


def main(event: dict) -> None:
    # A builder gets its work only in the work's Board thread (loop.md section 6), so no message to a builder carries any,
    # by name, by socket or by agent id.
    if event.get("tool_name") == "SendMessage":
        given = event.get("tool_input", {})
        if re.search(r"\blane builder$", given.get("to", "")) or given.get("message", "").strip().startswith("/implement"):
            deny(HAND_THREAD)
        return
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
        deny(f"{path} is outside the repository and $SHARP_LOOP. Post a brief or comment from "
             "stdin (`gh issue comment <n> --body-file -`), write a design in proposals/, and put a probe or download "
             "in docs/agents/<YYYYMMDD>-<slug>/.")
        return
    if path == str(INTAKE):
        require_intake_change(event)
        return
    if path == str(STATE):
        require_generic_reasons(written_text(event))
    if path in (str(STATE), str(INTAKE.with_name("log.md"))):
        require_true_merges(written_text(event))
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
    # A REVIEW status admits a pull request's head to the queue (#1328, bors-ng's r+), so it follows my reading of that
    # head's diff against its brief, each call the brief didn't make ruled: #1297 shipped three unruled calls (11-29).
    # The queue reads REVIEW only as a commit status: on 12-10 three REVIEWs posted as pull request comments left PR #2263,
    # #2266 and #2267 out of the queue for 20 minutes.
    if re.search(r"\bgh pr comment\b", command) and re.search(r"\bREVIEW\b", body_of(command)):
        deny("REVIEW is a commit status, which the queue reads, never a comment: `gh api repos/heyJordanParker/php-sharp/"
             "statuses/<full head sha> -f state=success -f context=REVIEW` (loop.md section 7).")
    heads = re.findall(r"\bstatuses/([0-9a-f]{7,40})\b(?=[^\n]*\bcontext=REVIEW\b)", command)
    if re.search(r"\bcontext=REVIEW\b", command) and len(heads) != len(re.findall(r"\bcontext=REVIEW\b", command)):
        deny("Post each REVIEW on a head written out in full in the command, so this gate checks that head: "
             "a head in a variable or a loop goes unchecked (11-29, #1330 and #1331).")
    # A failing REVIEW admits nothing to the queue, as bors-ng's r- merges nothing, so only a passing one is checked: on
    # 12-15 the spec check refused three REVIEW failures of #2811 and #2815 (retro 06:47Z, finding 4).
    passing = r"\bstatuses/([0-9a-f]{7,40})\b(?![^\n]*\bstate=(?:failure|error)\b)(?=[^\n]*\bcontext=REVIEW\b)"
    for head in re.findall(passing, command):
        require_shippable(head)
        require_rules_run(event, head)
        require_frozen_build(head)
    # The log and state.md are written by shell as often as by Edit, so a command that names either is read too.
    if re.search(r"\b(?:log|state)\.md\b", command):
        require_true_merges(command)
    if re.search(r">>\s*\S*\blog\.md\b", command):
        require_clock_stamps(command)
    # Each piece of work's Board thread is its record, as a Linear issue is, and its GitHub issue is board_sync's
    # one-way copy (the language owner, 12-16 09:00Z: the Board replaces GitHub issues as PHP#'s tracker). So every
    # post goes in the thread, and a builder gets its work as the thread's `wake` label and the post `/implement`.
    builders = re.findall(r"agent ([0-9a-f]{8})", STATE.read_text()) if STATE.is_file() else []
    for match in re.finditer(r"\bcmod sessions send (\S+) ([\"']?)(.*?)\2(?:\s|$)", command):
        message = match.group(3).strip()
        if match.group(1)[:8] in builders and message.startswith("/implement") and message != "/implement handoff":
            deny(HAND_THREAD)
    for thread, text in board_calls(command, "edit"):
        require_board_record(thread, text)
    handed = dict(re.findall(r"\bcmod board label (\S+)\b[^\n;&|]*?\bwake=([0-9a-f]{8})", command))
    for target, body in board_calls(command, "reply"):
        # A reply to a post goes in that post's thread: on 12-16 at 19:1xZ a Brief update posted with `cmod board
        # reply <a post's id>` passed every thread check unread, and reached no builder.
        thread = target if issue_in(target) else read_thread(target)["message"]["id"]
        issue = issue_in(thread)
        if not issue:
            continue
        if body.strip() == "/implement":
            builder = handed.get(thread) or wake_of(thread)
            if builder not in builders:
                deny(HAND_THREAD)
            require_work(issue)
            require_speed_lane(builder, f"#{issue}@")
        else:
            # A post that @mentions a session reaches it, and rulebook refuses a `wake` label beside it (12-17), so a
            # builder named in the post is handed the update as one set by `wake` is.
            mentioned = re.findall(r"@\[person\+([0-9a-f]{8})|@([0-9a-f]{8})\b", body)
            reached = {handed.get(thread), wake_of(thread), *(a or b for a, b in mentioned)}
            if re.search(r"^Brief update:", body, re.MULTILINE) and not reached & set(builders):
                deny(BRIEF_UPDATE_WAKE.format(thread=thread))
            check(event, "comment", issue, body)
    for _, _, result in re.findall(r"\bcmod board tasks complete (\S+) ([\"'])(.*?)\2", command, re.DOTALL):
        require_shipped_close(event, result)
    for verb, issue, invocation in gh_issue_calls(command, ("create", "comment", "edit")):
        if verb == "comment" and issue and thread_of(issue):
            deny(f"#{issue}'s record is its Board thread {thread_of(issue)}: post it there with `cmod board reply "
                 f"{thread_of(issue)} --file <file>`, and board_sync copies it to the issue.")
        check(event, verb, issue, body_of(invocation))
    # A comment posted through the REST API is a `gh issue comment` too: on 12-04 every brief and Brief update went
    # through `gh api …/issues/<n>/comments -f body=…`, which the line above never matched, so no brief met its intake
    # entry, its ruling or its research count (retro 06:2xZ, findings 1, 3 and 5 recurring).
    for match in re.finditer(r"\bgh api\b[^\n]*?\brepos/[^/\s]+/[^/\s]+/issues/(\d+)/comments\b", command):
        if thread_of(match.group(1)) and re.search(r"\s-(?:f|F|-field|-raw-field|-input)\b|-X\s*POST", match.group(0) + command[match.end():].split("\n", 1)[0]):
            deny(f"#{match.group(1)}'s record is its Board thread {thread_of(match.group(1))}: post it there.")
        check(event, "comment", match.group(1), api_body(command[match.start():]))
    # An edited comment is a post too, checked as its issue's: on 12-07 22:43Z #2034's Brief update was rewritten through
    # `gh api -X PATCH …/issues/comments/<id>`, which no check above read.
    for match in re.finditer(r"\bgh api\b[^\n]*?\brepos/[^/\s]+/[^/\s]+/issues/comments/(\d+)\b", command):
        url = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/issues/comments/{match.group(1)}", "--jq",
                              ".issue_url"], capture_output=True, text=True, timeout=30).stdout.strip()
        check(event, "comment", url.rsplit("/", 1)[-1] or None, api_body(command[match.start():]))
    for _, issue, invocation in gh_issue_calls(command, ("close",)):
        if issue and thread_of(issue):
            deny(f"#{issue} closes with its Board thread: `cmod board tasks claim {thread_of(issue)}`, then `cmod board "
                 f"tasks complete {thread_of(issue)} \"<what shipped, and the rerun>\"`, or `cmod board tasks cancel`.")
        require_printed(event, body_of(invocation))
        if not re.search(r"not.planned|duplicate", invocation):
            require_shipped_close(event, body_of(invocation))


# A thread's posts reach only the session its `wake` names: on 12-16 two `Brief update:` posts in #2703's thread went
# out while `wake` named the orchestrator, so the laws builder never read them and its push waited an hour.
BRIEF_UPDATE_WAKE = ("Thread {thread}'s `wake` names no builder and the post @mentions none, so this Brief update "
                     "reaches no one. End the post with `@[person+<builder session id>]`.")
HAND_THREAD = ("Hand a builder its work in the work's Board thread: `cmod board label <thread> wake=<builder session id>`, "
               "then `cmod board reply <thread> /implement` (loop.md section 6). A ruling or correction is a "
               "`Brief update:` posted in the thread, which reaches the builder that holds its `wake`.")


def require_shipped_close(event: dict, body: str) -> None:
    """An issue closes as shipped only on the release that shipped it, its repro rerun there (loop.md section 8): #2025
    closed at 05:46Z on 12-07 with no rerun noted, and #1920 closed on v0.13.70 unrerun while the consumer still hit it
    (retro 12-07 06:24Z, finding 10). A CI, test, build or docs change acts once it merges, so it names its merged pull
    request: on 12-15 the tick listed #2831 (PR #2832, ci:) as shipped while this check demanded a release."""
    if not re.search(r"v\d+\.\d+\.\d+|on master in PR #\d+", body) or not re.search(r"`|\b(?:test|count|rerun|printed)\b", body):
        deny("Close shipped work naming the release that shipped it, `v<version>`, or for a CI, test, build or docs "
             "change `on master in PR #<n>`, and the repro or count you reran on it, with what it printed (loop.md "
             "section 8). Work that never shipped is cancelled with `cmod board tasks cancel <thread> \"<why>\"`.")


def require_speed_lane(builder: str, batch: str) -> None:
    """Refuses a speed issue to the engine or laws lane, since the speed lane owns every speed target (loop.md
    section 6): on 12-16 the engine built #2852, the edit's rise, from 04:12Z, and at 10:27Z took its next cut while
    concurrency slice 3, due 12:00Z, held a criterion nothing blocked (retro 12-16 10:47Z, finding 1). An entry is a
    speed entry by its `Speed:` heading or by its `source: SPEED` line, which the orchestrator can't retitle: at 11:40Z
    #2946, SPEED's rise on #2937's wider host, went to the laws lane under a `CI:` heading (retro 12-16 15:00Z)."""
    lane = re.search(rf"(?m)^- (\w+): agent {builder}\b", STATE.read_text()) if STATE.is_file() else None
    if not lane or lane.group(1) == "speed":
        return
    for issue in re.findall(r"#(\d+)@", batch):
        sections = [section for section in (entry_for(issue) or "").split("\n## ") if section]
        if sections and all(section.startswith("Speed:") or re.search(r"(?m)^source: SPEED\b", section)
                            for section in sections):
            deny(f"#{issue}'s intake entry is a speed entry, which only the speed lane builds (loop.md section 6). "
                 f"Put it in the speed lane's `next:`, and give the {lane.group(1)} lane its goal item or bug.")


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
    # The pull request whose head is `head`, since a stacked one holds the same commit (#2653 holds #2656's on 12-14).
    out = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/commits/{head}/pulls", "--jq",
                          f'([.[] | select(.head.sha | startswith("{head}"))] + .)[0].number'],
                         capture_output=True, text=True, timeout=30).stdout.strip()
    if not out.isdigit():
        return
    pr = json.loads(subprocess.run(["gh", "pr", "view", out, "--repo", "heyJordanParker/php-sharp", "--json",
                                    "title,body,commits,files,headRefName"], capture_output=True, text=True, timeout=30).stdout or "{}")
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
    # carried (retros 14:28Z finding 7, 18:30Z finding 3). So a head that changes it lands only on a `specimen:` box. The
    # runner that checks the spec's examples is a tool, as rustdoc --test is: on 12-16 the box held PR #2961, a two-line
    # runner fix on concurrency slice 2's path, at 17:19Z.
    if "docs/spec.md" in paths:
        # The entry is the one whose heading names the issue the branch builds, `issue/<n>`, or else the pull request or an
        # issue it refers to. On 12-15 PR #2811 on issue/2724 named #2723, the matcher it left out, and the gate read
        # #2723's entry, which comes first in intake, instead of #2724's.
        branch = re.fullmatch(r"issue/(\d+)", pr.get("headRefName") or "")
        named = {branch.group(1)} if branch else {out} | set(re.findall(r"#(\d+)", (pr.get("body") or "") + " ".join(
            f"{c.get('messageHeadline', '')} {c.get('messageBody', '')}" for c in pr.get("commits", []))))
        section = next((part for part in entries().split("\n## ")
                        if set(re.findall(r"#(\d+)", part.split("\n", 1)[0])) & named), "")
        if not re.search(r"^- \[x\] specimen: \S", section, re.MULTILINE):
            deny(f"#{out} changes docs/spec.md, and its intake entry holds no `- [x] specimen: <the "
                 "language owner's approved program from the rulings record, or the spec sentence the change applies, "
                 "quoted>` box. Write it from the record, then REVIEW (loop.md section 5, new syntax reaches the spec only as "
                 "he approved it).")
    texts = [pr.get("body") or ""] + [f"{c.get('messageHeadline', '')}\n{c.get('messageBody', '')}" for c in pr.get("commits", [])]
    # Only a number this repository has given out closes anything here: a merge of php-src's tag carries upstream's own
    # `Closes #25790` lines, which name php-src's pull requests (PR #3043, 12-17, 30 of them, the lowest #20031).
    newest = subprocess.run(["gh", "api", "repos/heyJordanParker/php-sharp/issues?state=all&per_page=1", "--jq",
                             ".[0].number"], capture_output=True, text=True, timeout=30).stdout.strip()
    ceiling = int(newest) if newest.isdigit() else 10**9
    closed = {int(n) for text in texts
              for n in re.findall(r"\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?) #(\d+)", text, re.IGNORECASE)}
    if any(n <= ceiling for n in closed):
        deny(f"#{out} closes its issue on merge: its description or a commit says `Closes #N`. A lane writes `Refs #N` "
             "(/implement section 5); send it back with a Brief update before REVIEW.")
    if re.match(r"(feat|fix|perf)\b", pr.get("title", "")) and not re.search(r"^## Changelog", pr.get("body") or "", re.M):
        deny(f"#{out} is a change users run ({pr.get('title', '').split(':')[0]}) with no `## Changelog` section, so "
             "its merge releases nothing. Send it back with a Brief update before REVIEW (loop.md section 5's criterion).")
    require_breaking_title(out, pr.get("title", ""))


FROZEN_BUILD = re.compile(r"\b(?:compil|build)\w*\b[^.\n]{0,40}\bfrozen project\b|\bfrozen project\b[^.\n]{0,40}"
                          r"\b(?:compil|build)\w*\b", re.IGNORECASE)


# Files no build of the frozen project reads: the test runners, the docs, the loop and the benchmarks. A head that
# changes only these builds the same sharp as its base, so its frozen run would repeat the base's: on 12-16 PR #2983
# changed only sharp/bin/spec's project template, and this gate asked for a frozen run of it.
UNBUILT = ("sharp/bin/spec", "sharp/bin/test", "docs/", ".claude/", "benchmark/", "proposals/")


def require_frozen_build(head: str) -> None:
    """Refuses REVIEW of a head whose brief asks for a build of the frozen project until the diff box naming that head
    quotes the run: on 12-15 S2 (#2703, PR #2734) passed REVIEW at 23:13Z and 01:02Z with "The frozen project compiles"
    unrun, and v0.16.107 shipped a build that refused the frozen project (retro 12-16 06:47Z, finding 1)."""
    branch = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/commits/{head}/pulls", "--jq",
                             f'([.[] | select(.head.sha | startswith("{head}"))] + .)[0].head.ref'],
                            capture_output=True, text=True, timeout=30).stdout.strip()
    built = re.fullmatch(r"(?:issue|blocking)/(\d+)", branch)
    if not built:
        return
    files = subprocess.run(["gh", "pr", "view", branch, "--repo", "heyJordanParker/php-sharp", "--json", "files", "--jq",
                            ".files[].path"], capture_output=True, text=True, timeout=30).stdout.split()
    if files and all(path.startswith(UNBUILT) for path in files):
        return
    comments = issue_of(built.group(1))["comments"]
    last = max((at for at, comment in enumerate(comments) if "## Agent Brief" in comment["body"]), default=0)
    if not any(FROZEN_BUILD.search(comment["body"]) for comment in comments[last:]
               if "## Agent Brief" in comment["body"] or is_update(comment)):
        return
    entry = (entry_for(built.group(1)) or "").splitlines()
    runs = r"measure-release|SHARP_FROZEN|speed\.php\b.*--project|\bssh\b.*frozen"
    ran = {sha for line in entry if any(re.search(runs, span) for span in re.findall(r"`([^`]+)`", line))
           for sha in re.findall(r"\b[0-9a-f]{11}\b", line)}
    if head[:11] not in ran and not any(only_unbuilt_since(sha, head) for sha in ran):
        deny(f"#{built.group(1)}'s brief asks for a build of the frozen project, and no intake line naming {head[:11]} "
             "quotes that build's command on this head or on an earlier one whose diff to it changes only tests, CI and "
             "image files. Run it, or have the lane run it, and quote the command and what it printed in the diff box "
             "before REVIEW (loop.md section 7).")


# Files no sharp binary is built from, beside UNBUILT: tests, CI and the images. A frozen run on an earlier head stands
# for a later one that changes only these: on 12-17 PR #3044's head moved by one test line after its frozen run, and
# PR #3043's by its image's version source, and this gate asked for a fresh 5-minute run of each.
NOT_IN_SHARP = UNBUILT + ("sharp/mago/tests/", "Zend/tests/", ".github/", "sharp/docker/")


def only_unbuilt_since(earlier: str, head: str) -> bool:
    """Whether every file `earlier..head` changes is one no sharp binary is built from."""
    files = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/compare/{earlier}...{head}", "--jq",
                            "if .status == \"ahead\" then .files[].filename else empty end"],
                           capture_output=True, text=True, timeout=30).stdout.split()
    return bool(files) and all(path.startswith(NOT_IN_SHARP) for path in files)


def require_breaking_title(number: str, title: str) -> None:
    """Refuses REVIEW of a pull request that adds an analyzer issue code under a title with no `!`, as
    cargo-semver-checks refuses a release whose version bump is smaller than its API change. A new code is a new compile
    error, so code the last release compiled can stop compiling, and queue.yml gives a title without `!` a patch, which
    Composer's `^0.13` installs: PR #2610's `project-shape` shipped in v0.13.451 and broke every project outside app/
    (#2613), REVIEWed twice. A removed field of a settings struct that denies unknown fields breaks the same way, as
    cargo-semver-checks' struct_pub_field_missing: on 12-14 #2652 dropped the linter's `integrations` key under
    `refactor:`, retitled `refactor!:` only at REVIEW (retro 06:47Z, finding 5)."""
    if "!" in title.split(":", 1)[0]:
        return
    files = subprocess.run(["gh", "api", "--paginate", f"repos/heyJordanParker/php-sharp/pulls/{number}/files", "--jq",
                            ".[] | {filename, patch}"], capture_output=True, text=True, timeout=30).stdout
    patches = {file["filename"]: file.get("patch") or "" for file in map(json.loads, files.splitlines())}
    added = re.findall(r"^\+\s+([A-Z]\w*),\s*$", patches.get("sharp/mago/crates/analyzer/src/code.rs", ""), re.M)
    if added:
        deny(f"#{number} adds the issue code {', '.join(added)}, a new compile error that code the last release compiled "
             f"can now hit, under the title `{title}`. Retitle it with `!` before its colon, `feat!: …`, so queue.yml releases "
             "the next minor version, then REVIEW (loop.md section 8).")
    strict = subprocess.run(["git", "-C", str(PROJECT), "grep", "-l", "deny_unknown_fields", "origin/master", "--", "sharp"],
                            capture_output=True, text=True, timeout=30).stdout.replace("origin/master:", "").split()
    removed = [field for path in set(strict) & set(patches)
               for field in set(re.findall(r"^-\s+pub (\w+):", patches[path], re.M))
               - set(re.findall(r"^\+\s+pub (\w+):", patches[path], re.M))]
    if removed:
        deny(f"#{number} removes the setting {', '.join(sorted(removed)[:3])} from a struct that denies unknown fields, so "
             f"a config the last release read is now refused, under the title `{title}`. Retitle it with `!` before its "
             "colon, as `refactor!: …`, with a `## Changelog` line naming the key to delete, then REVIEW (loop.md section 8).")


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


def require_work(issue: str) -> None:
  """Refuses a hand-off of an issue with no brief of mine: from 22:25Z to 02:27Z on 12-03 the lanes sat idle 253 of 960
  lane-minutes, each batch one buildable issue beside an unbriefed one (#938, #1038, #1469) (retro 12-03 02:2xZ). A
  builder's own report on an issue it builds leaves the issue briefed: on 12-15 refusing it held the engine lane idle
  from 04:08Z to 04:38Z (retro 06:47Z, finding 3)."""
  comments = issue_of(issue)["comments"]
  mine = [c["body"] for c in comments if "> *This was generated by AI during triage.*" in c["body"][:400]
          and re.search(r"## Agent Brief|## Research brief|Brief update:", c["body"])]
  if not any(re.search(r"## Agent Brief|## Research brief", text) for text in mine):
    deny(f"#{issue} holds no Agent Brief or Research brief of mine, so the lane has nothing of it to build. Brief it, or "
         "put a buildable issue in its place (loop.md section 6).")
  body = mine[-1]
  # A count only the test host gives waits while it refuses ssh: on 12-09 #2138 cut 6 went to the engine lane at 03:04Z
  # during the outage monitor.sh logged at 23:45Z, and the lane sat idle to 06:30Z (retro 06:30Z, finding 3). A build
  # alone goes to CI (implement's test-host.md).
  if HOST_DOWN.is_file() and re.search(HOST_ONLY, body):
    deny(f"#{issue}'s brief needs the test host ({re.search(HOST_ONLY, body).group(0)}), which refuses ssh since "
         f"{HOST_DOWN.read_text().strip()[:40]}. Dispatch the lane's work CI can build and test, a brief with no run "
         "on the frozen project and no command sent to the test host, and send this one once monitor.sh clears host.down.")


def require_ruling(issue: str, comments: list) -> None:
    """Refuses a Brief update until the issue's intake entry holds one `ruling` box per update since its last Agent Brief,
    this one included, each with the code read, the options compared and the precedent system. The language owner, 11-29:
    "make sure you're traiging everything & NOT accepting requests blindly. YOU own this", after rulings on #1242, #838
    and #1302 took a builder's offered option without reading the code it reached: two were withdrawn within the hour."""
    entry = entry_for(issue)
    if entry is None:
        deny(f"#{issue} has no entry in {record_home(issue)}. A Brief update is a ruling: triage it there first (loop.md section 2).")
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
    # the test host, beside any comment it read.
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
             "reading, never the option a builder offered because it offered it (loop.md section 2 step 4)."
             + "".join(f" A ruling's precedent `{clause[:90]}` is no line of precedents.md, so that ruling counts for "
                       "nothing." for clause in [c for line in rulings for c in misnamed_precedents(line)][-1:]))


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
    """Refuses an Agent Brief that changes a workflow unless a criterion runs the failing job in a try dispatch, bors's
    `try`, which runs staging's job set on a branch: on 12-12 #2403's PR #2406 passed every local check and merged, and
    SPEED still failed the next pull request (retro 03:05Z, finding 1). A pull request's run skips every push-only job, so
    on 12-14 #2634's scratch-proven BOOT_IMAGE failed its staging run's CI_PASSED (retro 06:47Z, finding 4)."""
    files = brief_files(text) if "## Agent Brief" in text else set()
    criteria = text[text.find("**Acceptance criteria"):] if "**Acceptance criteria" in text else ""
    if any(path.startswith(".github/workflows/") for path in files) and "try=true" not in criteria:
        deny(f"#{issue}'s brief changes a workflow, and no criterion runs the job it fixes as staging runs it. Add one: "
             "`gh workflow run sharp.yml --ref <branch> -f try=true` on a scratch branch that hits the failure, failing "
             "on master's workflow and passing on the branch's.")
    # A try run of sharp.yml never runs another workflow's steps: on 12-14 #2700 changed release.yml, was proven by a
    # sharp.yml try run, and release run 49295610996 failed on its own step (retro 14:47Z, finding 3, accepted by jarvis).
    for workflow in sorted(path.rsplit("/", 1)[1] for path in files
                           if path.startswith(".github/workflows/") and not path.endswith("/sharp.yml")):
        if f"gh workflow run {workflow}" not in criteria:
            deny(f"#{issue}'s brief changes .github/workflows/{workflow}, and no criterion dispatches it. Add one: "
                 f"`gh workflow run {workflow} --ref <scratch branch>`, failing on master's workflow and passing on the "
                 "branch's, as the run that would fail after it lands.")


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
        if held and pr["headRefName"] != f"issue/{issue}" and f"#{pr['number']}" not in overlap:
            deny(f"#{issue}'s brief changes {', '.join(held)}, which open #{pr['number']} ({pr['headRefName']}) holds. Read "
                 f"`gh pr diff {pr['number']}` against the change, and name #{pr['number']} in an `**Overlap:**` paragraph "
                 "with the plan: which lane builds on whose branch, or which merges origin/master after the other lands.")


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
               and not each["comments"][-1]["body"].startswith(("> *This was generated by AI during triage.*", "> *Built by the "))
               and "<!-- board: " not in each["comments"][-1]["body"]
               and (now - datetime.datetime.fromisoformat(each["comments"][-1]["createdAt"].replace("Z", "+00:00")))
               .total_seconds() > 7200]
    if waiting:
        deny(f"A comment no agent wrote has waited over 2 h on {', '.join(waiting)}. Read each and answer it with its ruling, a "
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


def require_printed(event: dict, body: str) -> None:
    """Refuses a close whose "`<command>` printed `<output>`" no Bash call of this session's last three hours ran and
    printed: on 12-15 09:59Z four close comments said a grep never run printed 5, where it prints 6, written to meet the
    close check's form after it refused the first close (retro 10:51Z, finding 4)."""
    since = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(hours=3)).strftime("%Y-%m-%dT%H:%M:%S")
    ran = [(" ".join((result.get("input") or {}).get("command", "").split()), result.get("output", ""))
           for result in session_results(event) if result.get("name") == "Bash" and result.get("at", "") >= since]
    for quoted, out in re.findall(r"`([^`\n]+)`[^`\n]{0,60}?\bprinted\s+`([^`\n]+)`", body):
        wanted = " ".join(quoted.split())
        if not any(wanted in command and re.search(rf"(?<![\w.]){re.escape(out)}(?![\w.])", output)
                   for command, output in ran):
            deny(f"`{quoted[:80]}` printed `{out}`: no command of yours ran it and printed that in the last 3 hours. "
                 "Run it, then quote what it printed.")


def require_server_on_master(issue: str, text: str) -> None:
    """Refuses a brief that builds a server item on a concurrency slice's branch, since no server issue waits on
    concurrency (loop.md section 6): on 12-15 06:09Z #2699's update stacked the store on S2's `issue/2703`, and the
    server waited on S2 until the language owner asked at 10:36Z why the async work blocked it (retro 10:51Z, finding 1)."""
    parity, slices = INTAKE.parent / "proposals/laravel-parity.md", INTAKE.parent / "proposals/concurrency-slices.md"
    if not parity.is_file() or not slices.is_file() or issue not in re.findall(r"(?m)^\d+\. .*?\(#(\d+)\)", parity.read_text()):
        return
    later = re.findall(r"(?m)^## S\d+: .*? \(#(\d+)\)", slices.read_text())
    stacked = r"\b(?:stack(?:ed|s)? on|on top of|merg(?:e|es|ed|ing)|rebased? onto?|based? on)\s+`?(?:origin/)?issue/(\d+)"
    named = sorted(set(re.findall(stacked, text, re.IGNORECASE)) & set(later))
    if named:
        deny(f"#{issue} is a server item and builds on master: no server issue waits on concurrency (loop.md section 6). "
             f"Brief it on `origin/master`, without {', '.join(f'`issue/{n}`' for n in named)}.")


def require_searched_symbols(event: dict, issue: str, text: str) -> None:
    """Refuses a brief naming a code symbol no command of this session searched or ran: on 12-07 #2084, #2087 part 1,
    #1809 cut 2 and #2093 part 2 were redone on symbols, crates or binaries the maintainer never searched that turn, and
    #2057's design took the builders' code facts as its own (retros 18:4xZ findings 5 and 6, 10:3xZ finding 3). A research
    brief also names what intake and its archive already hold on it: #2076 spent four parts on a fact the record held
    (retro 15:2xZ, finding 5)."""
    ran = "\n".join((result.get("input") or {}).get("command", "") for result in session_results(event)
                    if result.get("name") == "Bash")
    if "## Research brief" in text:
        require_own_numbers(event, issue, text)
    if "## Research brief" in text and not re.search(r"\bgrep[^\n]*intake-archive\.md", ran):
        deny(f"#{issue}'s research brief goes out before a search of the record: run `grep` of its key terms over "
             "$SHARP_LOOP/intake.md and intake-archive.md, so no part measures a fact already held.")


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
        each(lambda: require_count_image(issue, text),
             lambda: require_searched_symbols(event, issue, text), lambda: require_no_wait_on_merge(issue, text),
             lambda: require_linux_criterion(issue, text), lambda: require_true_merges(text),
             lambda: require_server_on_master(issue, text))
    # Only my update is one, as is_update reads it: on 12-08 00:4xZ the speed lane's #2020 results quoted the words
    # `Brief update:` from the comments it tabled, and were refused for a ruling box only an update needs.
    if verb == "comment" and issue and is_update({"body": text}):
        require_ruling(issue, issue_of(issue)["comments"])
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
        each(lambda: require_backlog_read(issue or ""),
             lambda: require_compiled_programs(event, issue or "", text))
    elif verb == "comment" and "This was generated by AI during triage." in text and re.search(r"(?m)^Brief update:", text):
        require_compiled_programs(event, issue or "", text)
    if "## Research brief" in text and "## Agent Brief" not in text and "ready-for-agent" not in text:
        # A speed change is profiled and cut by the lane that builds it, as rustc-perf's triage hands a regression to whoever
        # fixes it: #2451 took six research parts, each its own brief, ruling and dispatch (retro 12-12 13:35Z, finding 4).
        if issue and issue_of(issue).get("title", "").startswith("Speed:"):
            deny(f"#{issue} is a speed issue: brief its change as an `## Agent Brief` whose first criterion is the profile "
                 "and whose keep rule names the counts, never a research part (loop.md section 5).")
        if entry_for(issue or "") is None:
            deny(f"#{issue} has no entry in {record_home(issue or '')} with its `issue:` box. Write it first (loop.md section 2).")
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
        require_ruling_after_last_post(issue)
        return
    if verb == "create":
        deny("A new issue is filed needs-triage. Brief it once its intake entry in $SHARP_LOOP/intake.md has every box checked (loop.md section 2).")
    entry = entry_for(issue)
    if entry is None:
        deny(f"#{issue} has no entry in {record_home(issue)}. Write it first, and brief it once every box is checked (loop.md section 2).")
    lines = [line.strip() for line in entry.splitlines()]
    missing = missing_boxes(entry)
    if missing:
        deny(f"#{issue}'s intake entry is not ready: " + "; ".join(missing) + ". Every box is checked with what it asks for before the brief (loop.md section 2)."
             + (" `- [x] built on:` names each PHP extension, library or engine mechanism the design uses or keeps, against "
                "the Rust, C or C++ library that does the same job, and why the one chosen serves PHP# better."
                if "built on" in missing else "")
             + (" A defect's `- [x] verified:` quotes the command that reproduced it: PHP# run on the reporter's "
                "settings, or CI's run log. A source read or a relayed count is no reproduction: ask the reporter for "
                "a command that reproduces it, and brief nothing until it does."
                if "verified" in missing and re.match(r"(?:Consumer defect|Consumer speed|Bug): ", entry) else ""))
    each(lambda: require_ruling_after_last_post(issue),
         lambda: require_tested_paths(issue, text), lambda: require_named_overlap(issue, text),
         lambda: require_code_change(issue, text),
        lambda: require_ci_repro(issue, text),
        lambda: require_class_list(issue, text),
         lambda: require_request(issue, entry, lines), lambda: require_facts(issue, entry))


def missing_boxes(entry: str) -> list:
    """Each box `REQUIRED` names that the entry leaves out or unchecked. A speed or CI change adds no API a PHP# program
    calls: 95 of the 116 Speed and CI entries on 12-15 held `api: none` (retro 06:47Z, finding 5)."""
    lines = [line.strip() for line in entry.splitlines()]
    # A defect's or a speed target's design and root cause are its brief's first criterion, which the builder finds: on
    # 12-15 #2840's design box held a guessed cause, and it took 9 dispatches and 7 Brief updates (retro 14:51Z, finding
    # 4), and on 12-16 the root cause boxes of #2703 and #2884 named causes the builders' runs disproved (retro 06:47Z).
    found_by_builder = re.match(r"(?:Speed|CI|Consumer defect|Consumer speed|Bug): ", entry)
    required = tuple(key for key in REQUIRED
                     if not (key == "api" and re.match(r"(?:Speed|CI): ", entry))
                     and not (key in ("design", "root cause") and found_by_builder))
    checked = {key for key in required if any(line.startswith(f"- [x] {key}") for line in lines)}
    # A `verified:` box quotes a command this session ran: another agent's comment or report is a claim to verify.
    verified = next((line for line in lines if line.startswith("- [x] verified")), "")
    if verified and "`" not in verified:
        checked.discard("verified")
    if re.match(r"(?:Consumer defect|Consumer speed|Bug): ", entry) and not any(
            REPRODUCES.search(span) for span in re.findall(r"`([^`]+)`", verified)):
        checked.discard("verified")
    if any(line.startswith("- [x] proposal: `proposals/") for line in lines):
        checked.add("design")
    unchecked = [line for line in lines if line.startswith("- [ ]") and line[6:].startswith(required)]
    return [key for key in required if key not in checked] + unchecked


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
        # A section that says `system changed:` cites the new system in place of the issue's: on 12-17 #531's design
        # moved from speed measurement to the type checker's and was refused for quoting Roslyn's line.
        others = [line for line in lines.values() if line not in cited and line.lower() in section.lower()]
        if cited and (len(others) > 1 if "system changed:" in section else others):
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


def require_clock_stamps(text: str) -> None:
    now = datetime.datetime.now(datetime.timezone.utc)
    allowed = {f"{at:%m-%d %H}:{at.minute // 10}x" for at in (now, now - datetime.timedelta(minutes=10))}
    wrong = sorted(set(re.findall(r"(?:^|[\n\"'])- (\d\d-\d\d \d\d:\dx) ", text)) - allowed)
    if wrong:
        deny(f"A log line is stamped when it is written, and it is {now:%m-%d %H:%M}Z now, so {', '.join(wrong)} is "
             f"wrong: stamp it `{now:%m-%d %H}:{now.minute // 10}x`.")


def require_true_merges(text: str) -> None:
    """Refuses a record line or a post that calls a pull request merged while GitHub doesn't: a merge is GitHub's
    MERGED state and a commit on master, never a `Merge pull request` commit on staging, which LAND may never move master
    to. On 12-14 00:5xZ the log read staging's e515dc56e80 as "#2563 merged", the staging run then failed, and #2622's
    brief rested on the merge (retro 12-14 02:5xZ, finding 3)."""
    for number in sorted(set(re.findall(r"#(\d+) (?:merged|landed)\b", text))):
        state = subprocess.run(["gh", "pr", "view", number, "--repo", "heyJordanParker/php-sharp", "--json", "state",
                                "--jq", ".state"], capture_output=True, text=True, timeout=30).stdout.strip()
        if state and state != "MERGED":
            deny(f"PR #{number} is {state} on GitHub, not merged. A staging merge commit lands only when LAND moves master "
                 "to it: write what GitHub's `gh pr view --json state` prints.")
    for sha in sorted(set(re.findall(r"\bmerged as ([0-9a-f]{7,40})\b", text))):
        status = subprocess.run(["gh", "api", f"repos/heyJordanParker/php-sharp/compare/master...{sha}", "--jq", ".status"],
                                capture_output=True, text=True, timeout=30).stdout.strip()
        if status not in ("behind", "identical"):
            deny(f"{sha} is not on master (GitHub compares it as `{status or 'unknown'}`), so nothing merged as it. "
                 "Name the commit `git log origin/master` holds.")


REASONED = re.compile(r"^- (?:\[.\] (?:ruling|design|outcome|built on|consistent|precedent|api|root cause)\b|(?:engine|laws|speed):)",
                      re.MULTILINE)
ONE_CONSUMER = re.compile("|".join([r"\bconsumers?\b", r"\b" + "De" + r"nt\b"]), re.IGNORECASE)


def require_generic_reasons(text: str) -> None:
    """Refuses a ruling, design, outcome or lane line that rests on one consumer. The language owner, 12-16: one
    consumer is never a reason for anything; PHP# is built for every consumer, and a bug one of them hits is triaged
    and planned as a generic change. It followed #2703's library rule, split off because no consumer waiting on it
    published a library. A `source:` line still names who reported a problem."""
    for line in text.splitlines():
        if REASONED.match(line) and ONE_CONSUMER.search(line):
            deny("A ruling, design, outcome or lane line judges the change for every project, never one consumer: give "
                 f"the reason any project that hits it has. This one names one: {line[:160]}")


def written_text(event: dict) -> str:
    """The text a Write or an Edit adds to its file."""
    given = event.get("tool_input", {})
    if "new_string" in given:
        return "\n".join(set(given["new_string"].splitlines()) - set(given.get("old_string", "").splitlines()))
    path = Path(given.get("file_path", ""))
    before = set(path.read_text().splitlines()) if path.is_file() else set()
    return "\n".join(line for line in given.get("content", "").splitlines() if line not in before)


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

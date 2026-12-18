"""Copies each thread of the Board's `php-sharp` channel to one GitHub issue, one way, as Linear's GitHub Issues sync
copies its issues: the Board is PHP#'s tracker, and GitHub issues show its work to anyone outside it.

A thread's first message is the issue's title and body, each reply becomes a comment, its `stage` label becomes a
`stage:<stage>` label, a blocked task carries `blocked`, and a completed or cancelled task closes its issue as completed
or not planned. An open issue no thread copies, one CI or a person filed, gets a thread at triage whose `Source:` line
links it, as /board files work that came from a GitHub issue, and that thread copies into the same issue, so every issue
keeps its number. `$SHARP_LOOP/board-sync.json` records each thread's issue and the replies already copied, and is saved
after each thread, as a database commits each transaction, so a run its caller's `timeout` stops halfway copies nothing
twice when it runs again: on 12-17 a run stopped by the timeout before its one save at the end, and the next five runs
each filed GitHub issue #3025 as a new thread. One run holds the record at a time, as cron's `flock -n` guards a
job: a run that starts while another holds it exits, since on 12-16 two runs at once each filed what the other had just
filed and the thread for #2940 got a second issue, #2941.

A thread's `## Triage record` names this setup's machines and paths, so the copy leaves it out, and a completed or
cancelled thread appends its record to `$SHARP_LOOP/intake-archive.md`, the history of finished records, once.

Usage: python3 .claude/loop/board_sync.py
"""

import datetime as dt
import fcntl
import json
import os
import re
import subprocess

import records

REPO = "heyJordanParker/php-sharp"
CHANNEL = records.CHANNEL
RECORD = records.SYNC
LINKED = re.compile(rf"^Source: https://github\.com/{re.escape(REPO)}/issues/(\d+)", re.MULTILINE)
OWNER = os.environ["CLAUDE_CODE_SESSION_ID"]
STAGES = ("triage", "backlog", "todo", "design", "review", "build", "verify", "release")
# The tracker is public, and the consumer project is never named there: the same names
# `.claude/rulebook/block-consumer-names-in-posts.ts` refuses in a post keep a message off GitHub.
CONSUMER = re.compile("|".join([r"\b" + "De" + "nt" + r"\b", "-".join(["creator", "income", "blueprint"]),
                                r"\b" + "dn" + r"t (start|stop|test)\b"]), re.IGNORECASE)


def run(*command: str, given: str | None = None) -> str:
    return subprocess.run(command, input=given, capture_output=True, text=True, check=True, timeout=60).stdout


def github(method: str, path: str, fields: dict | None = None) -> dict:
    sent = ("--input", "-") if fields is not None else ()
    return json.loads(run("gh", "api", "-X", method, f"repos/{REPO}/{path}", *sent,
                          given=json.dumps(fields) if fields is not None else None) or "{}")


def stamp(message: dict) -> str:
    return f"\n\n---\n*Copied from the Board's `{CHANNEL}` thread `{message['thread']}`, the record of this work. " \
           f"Comments here aren't read.* <!-- board: {message['id']} -->"


def withheld(message: dict) -> bool:
    if CONSUMER.search(message["text"]):
        print(f"withheld {message['id']}: it names the consumer project; rename the shape on the Board")
        return True
    return False


def archive(message: dict, record: dict) -> None:
    entry = record.get(message["id"])
    finished = records.record_of(message["text"])
    if not entry or entry.get("archived") or records.is_open(message) or not finished:
        return
    with records.ARCHIVE.open("a", encoding="utf-8") as fh:
        fh.write(finished)
    entry["archived"] = True


def copy(message: dict, record: dict) -> None:
    message = {**message, "text": records.without_record(message["text"])}
    if withheld(message):
        return
    entry = record.setdefault(message["id"], {"issue": None, "revision": None, "replies": []})
    if entry["issue"] is None:
        linked = LINKED.search(message["text"])
        if linked:
            entry["issue"] = int(linked.group(1))
            entry["revision"] = message["revision"]
        else:
            title, _, body = message["text"].partition("\n")
            entry["issue"] = github("POST", "issues", {"title": title[:200], "body": body.strip() + stamp(message)})["number"]
            entry["revision"] = message["revision"]
            # Saved before the next call: on 12-18 a run stopped by its timeout between this POST and the save after
            # the thread filed #3098, #3099 and #3100 for one thread, and file_issues turned two into copied threads.
            save(record)
    elif entry["revision"] != message["revision"] and not LINKED.search(message["text"]):
        title, _, body = message["text"].partition("\n")
        github("PATCH", f"issues/{entry['issue']}", {"title": title[:200], "body": body.strip() + stamp(message)})
        entry["revision"] = message["revision"]
    for reply in json.loads(run("cmod", "board", "read", message["id"], "--json"))["replies"]:
        if reply["id"] not in entry["replies"] and not reply["deleted"] and not withheld(reply):
            github("POST", f"issues/{entry['issue']}/comments", {"body": reply["text"] + stamp(reply)})
            entry["replies"].append(reply["id"])
            save(record)
    labels = message["labels"]
    state = labels.get("board.task")
    wanted = {f"stage:{labels['stage']}"} if labels.get("stage") in STAGES else set()
    wanted |= {"blocked"} if state == "blocked" else set()
    issue = github("GET", f"issues/{entry['issue']}")
    held = {label["name"] for label in issue["labels"]}
    for name in sorted(held - wanted):
        if name.startswith("stage:") or name == "blocked":
            github("DELETE", f"issues/{entry['issue']}/labels/{name}")
    if wanted - held:
        github("POST", f"issues/{entry['issue']}/labels", {"labels": sorted(wanted - held)})
    closed = {"complete": "completed", "completed": "completed", "canceled": "not_planned",
              "failed": "not_planned"}.get(state)
    if closed and issue["state"] == "open":
        github("PATCH", f"issues/{entry['issue']}", {"state": "closed", "state_reason": closed})


def save(record: dict) -> None:
    written = RECORD.with_suffix(".tmp")
    written.write_text(json.dumps(record, indent=1) + "\n")
    written.replace(RECORD)


def file_issues(record: dict) -> None:
    copied = {entry["issue"] for entry in record.values()}
    due = (dt.datetime.now(dt.timezone.utc) + dt.timedelta(days=1)).strftime("%Y-%m-%dT%H:%MZ")
    issues = json.loads(run("gh", "issue", "list", "--repo", REPO, "--state", "open", "--limit", "500",
                            "--json", "number,title,body,author,createdAt,url"))
    for issue in issues:
        if issue["number"] in copied:
            continue
        text = f"{issue['title']}\n\nSource: {issue['url']}, filed by {issue['author']['login']} on " \
               f"{issue['createdAt'][:10]}.\n\n{issue['body'][:3000]}"
        # A thread created with `wake` would wake its Owner once for each issue, so `wake` is set after.
        made = json.loads(run("cmod", "board", "tasks", "create", CHANNEL, text, "--label", "stage=triage",
                              "--label", f"owner={OWNER}", "--label", f"due={due}", "--json"))
        thread = (made.get("task") or made)["id"]
        run("cmod", "board", "label", thread, f"wake={OWNER}")
        record[thread] = {"issue": issue["number"], "revision": None, "replies": []}
        save(record)


def main() -> None:
    lock = RECORD.with_suffix(".lock").open("w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        print("another run holds the record")
        return
    record = json.loads(RECORD.read_text()) if RECORD.exists() else {}
    file_issues(record)
    for message in records.threads():
        copy(message, record)
        archive(message, record)
        save(record)


main()

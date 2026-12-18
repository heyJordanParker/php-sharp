"""Each piece of work's triage record, as a Linear issue's description holds its checklist: the `## Triage record`
section at the end of its Board thread's first message, holding its intake entry's heading line, `source:` line and
boxes. intake.md keeps the entries that name no issue with a thread, and intake-archive.md every finished record.
"""

import functools
import json
import os
import re
import subprocess
from pathlib import Path

LOOP = Path(os.path.expanduser(os.environ["SHARP_LOOP"]))
INTAKE = LOOP / "intake.md"
ARCHIVE = LOOP / "intake-archive.md"
SYNC = LOOP / "board-sync.json"
CHANNEL = "php-sharp"
HEADING = "## Triage record"
SECTION = re.compile(rf"(?m)^{HEADING}[ \t]*$")
ISSUE = re.compile(r"(?m)^\s*- \[[ x]\] issue: #(\d+)")
CLOSED = ("complete", "completed", "canceled", "failed")
LIMIT = 10_000


def record_of(text: str) -> str:
    parts = SECTION.split(text, 1)
    return parts[1].strip("\n") + "\n" if len(parts) == 2 and parts[1].strip() else ""


def without_record(text: str) -> str:
    return SECTION.split(text, 1)[0].rstrip()


def with_record(text: str, record: str) -> tuple[str, str]:
    """The message `text` ending in `record`, and the boxes it leaves for intake-archive.md. A Board message holds at
    most LIMIT characters, so a record too long keeps each entry's heading, `source:` and `issue:` lines and its newest
    boxes, and its older boxes go to the archive under the entry's heading and `issue:` line, in their order, as Git's
    shallow history keeps the newest commits whole and points at the rest."""
    kept = [Entry(entry) for entry in split(record.strip("\n") + "\n")[1]]
    while len(message := f"{without_record(text)}\n\n{HEADING}\n\n{''.join(map(str, kept)).strip(chr(10))}\n") > LIMIT:
        widest = max((entry for entry in kept if entry.kept), key=lambda entry: len(str(entry)), default=None)
        if widest is None:
            raise ValueError(f"the message stays over {LIMIT} characters with no box in its record")
        widest.kept -= 1
    return message, "".join(entry.archived() for entry in kept)


class Entry:
    def __init__(self, text: str):
        self.heading, *lines = text.rstrip("\n").split("\n")
        self.fixed = {at for at, line in enumerate(lines) if line.startswith("source:") or ISSUE.match(line)}
        self.lines = lines
        self.boxes = [at for at in range(len(lines)) if at not in self.fixed]
        self.kept = len(self.boxes)

    def dropped(self) -> list:
        return self.boxes[:len(self.boxes) - self.kept]

    def __str__(self) -> str:
        shown = [line for at, line in enumerate(self.lines) if at not in self.dropped()]
        pointer = [f"- [x] earlier boxes: intake-archive.md, under {self.heading[3:]}"] if self.dropped() else []
        return "\n".join([self.heading, *shown, *pointer]) + "\n"

    def archived(self) -> str:
        if not self.dropped():
            return ""
        issue = [line for at, line in enumerate(self.lines) if at in self.fixed and ISSUE.match(line)]
        return "\n".join([self.heading, *issue, *(self.lines[at] for at in self.dropped())]) + "\n"


def issue_of(entry: str) -> str | None:
    found = ISSUE.search(entry)
    return found.group(1) if found else None


def split(text: str) -> tuple[str, list[str]]:
    head, *found = re.split(r"(?m)^(?=## )", text)
    return head, found


def synced() -> dict:
    return json.loads(SYNC.read_text()) if SYNC.is_file() else {}


def thread_of(issue: str) -> str | None:
    return next((thread for thread, entry in synced().items() if str(entry["issue"]) == str(issue)), None)


def record_thread(issue: str) -> str | None:
    """The thread whose first message holds `issue`'s record: its Board thread, when this session wrote that message.
    cmod lets only a message's author edit it, so a thread another session filed keeps its record in intake.md: on
    12-18 the CLI goal's threads, filed by the session that planned the goal, refused every record edit."""
    thread = thread_of(issue)
    me = os.environ.get("CLAUDE_CODE_SESSION_ID", "")[:8]
    written = next((message for message in threads() if message["id"] == thread), None)
    return thread if written and written.get("author", {}).get("handle") == me else None


def is_open(message: dict) -> bool:
    return message["labels"].get("board.task") not in CLOSED


@functools.cache
def threads() -> tuple:
    found, cursor = [], None
    while True:
        page = json.loads(subprocess.run(["cmod", "board", "read", CHANNEL, "--json", "--limit", "100",
                                          *(["--before", cursor] if cursor else [])], capture_output=True, text=True,
                                         check=True, timeout=30).stdout)
        found += [thread["message"] for thread in page["threads"]]
        cursor = page.get("older")
        if not cursor:
            return tuple(found)


def thread_records() -> dict:
    """Each open thread board_sync copies, by its id, and its record."""
    known = synced()
    if not known:
        return {}
    return {message["id"]: record_of(message["text"]) for message in threads()
            if message["id"] in known and is_open(message) and record_of(message["text"])}


def open_entries() -> str:
    """Every open record in intake.md's form: each open thread's record, then intake.md's entries whose issue has no
    record in its thread."""
    held = thread_records()
    recorded = {str(synced()[thread]["issue"]) for thread in held}
    head, found = split(INTAKE.read_text() if INTAKE.is_file() else "")
    return (head or "# Intake\n\n") + "".join(held.values()) + "".join(
        entry for entry in found if issue_of(entry) not in recorded)


def entries() -> str:
    """Every record, open and finished, in intake.md's form."""
    return "\n".join((open_entries(), ARCHIVE.read_text() if ARCHIVE.is_file() else ""))

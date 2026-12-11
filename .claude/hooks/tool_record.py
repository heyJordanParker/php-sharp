"""Appends each Bash, Edit, Write, SendMessage and Agent call a session made to that session's record, which the intake gate reads.

The gate checks a box's command against what the session ran in the last hour. It read that from cmod's index of the
transcript, and on 12-09 from 22:5xZ `cmod sessions read messages <session> --last 600 --json` hung past its 30 s
limit, so every intake edit and post crashed the gate. Claude Code hands this hook each call as it happens, as a shell
writes its history file, so the gate reads a file of its own.
"""

import datetime
import json
import os
import sys
from pathlib import Path

RECORDS = Path.home() / ".local/state/php-sharp/tool-calls"


def main() -> None:
    event = json.load(sys.stdin)
    session = event.get("session_id", "")
    if not session:
        return
    given = event.get("tool_input") or {}
    record = {
        "at": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.%f")[:-3] + "Z",
        "type": "toolResult",
        "name": event.get("tool_name", ""),
        "input": {key: given[key] for key in ("command", "file_path", "to", "message", "description") if key in given},
        "isError": event.get("hook_event_name") == "PostToolUseFailure",
    }
    # The gate checks a research brief's numbers against what the maintainer's own commands printed: on 12-11 #2324's
    # part 3 rested on part 2's "14.3 s of imports", which part 3 measured at 0.56 s (retro 00:50Z, finding 2).
    response = event.get("tool_response")
    if record["name"] == "Bash" and isinstance(response, dict):
        record["output"] = (str(response.get("stdout") or "") + "\n" + str(response.get("stderr") or ""))[-50000:]
    RECORDS.mkdir(parents=True, exist_ok=True)
    with open(RECORDS / f"{session}.jsonl", "a", encoding="utf-8") as fh:
        fh.write(json.dumps(record) + "\n")
        os.fsync(fh.fileno())


main()

"""The tick hook's Stop check, run the way Claude Code runs it: the Stop event on stdin, a block printed as JSON. Run
with `python3 .claude/hooks/test_maintain_tick.py`."""

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TICK = Path(__file__).with_name("maintain_tick.py")
STATE = ("- engine: agent 54c8503a php-sharp-builder | files: x | now: #2834@16:13 | next: #2855@15:08 (blocking), "
         "#2863@15:39\n- orchestrator: session 345d8519\n")


def stop(session: str, transcript_rows: list) -> str:
    with tempfile.TemporaryDirectory() as home:
        Path(home, "state.md").write_text(STATE)
        transcript = Path(home, "transcript.jsonl")
        transcript.write_text("".join(json.dumps(row, separators=(",", ":")) + "\n" for row in transcript_rows))
        event = {"session_id": session, "transcript_path": str(transcript), "hook_event_name": "Stop"}
        return subprocess.run([sys.executable, str(TICK), "stop"], input=json.dumps(event), capture_output=True,
                              text=True, timeout=60, env={**os.environ, "SHARP_LOOP": home, "SHARP_HOST": "host",
                                                          "SHARP_FROZEN": home}).stdout


def assistant(tool_input: dict) -> dict:
    return {"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Skill", "input": tool_input}]}}


class BuilderPulls(unittest.TestCase):
    def test_a_builder_ending_with_its_next_brief_unpulled_is_held(self):
        reply = stop("54c8503a-ca5e-4d86-9dcb-0a3345088935", [{"type": "user", "message": "/implement #2849@15:11"}])
        self.assertIn("#2855@15:08", json.loads(reply)["reason"])

    def test_a_builder_that_started_its_next_brief_ends(self):
        rows = [assistant({"skill": "implement", "args": "#2855@15:08"})]
        self.assertEqual(stop("54c8503a-ca5e-4d86-9dcb-0a3345088935", rows), "")

    def test_a_session_no_lane_names_ends(self):
        self.assertEqual(stop("0123abcd-0000-0000-0000-000000000000", []), "")


if __name__ == "__main__":
    unittest.main()

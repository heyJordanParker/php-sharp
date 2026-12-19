"""The tick hook's Stop check, run the way Claude Code runs it: the Stop event on stdin, a block printed as JSON. Run
with `python3 .claude/hooks/test_maintain_tick.py`."""

import importlib.util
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


def loaded_tick(home: str):
    os.environ.update({"SHARP_LOOP": home, "SHARP_HOST": "host", "SHARP_FROZEN": home})
    sys.modules.pop("records", None)
    spec = importlib.util.spec_from_file_location("tick_under_test", TICK)
    tick = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(tick)
    return tick


class LaneTargets(unittest.TestCase):
    def lanes(self, state: str) -> str:
        with tempfile.TemporaryDirectory() as home:
            Path(home, "state.md").write_text(state)
            Path(home, "projects").mkdir()
            for agent in ("7c1e9e6d", "b4e56d57"):
                Path(home, "projects", f"{agent}.jsonl").write_text("")
            tick = loaded_tick(home)
            tick.SUBAGENTS = str(Path(home, "projects"))
            tick.minutes_since_reply = lambda transcript: 0
            tick.waits_on_its_run = lambda transcript: False
            tick.free_gb = lambda: 100
            tick.host_gb = lambda: 100
            tick.unrunnable_steps = lambda: []
            return tick.lanes()

    def test_a_feature_lane_needs_no_speed_target(self):
        # 12-15 18:59Z to 22:05Z: the laws line's required target, "the consumer's compile and analyze speed", sent the
        # edit's rise (#2852) to laws three times while concurrency S2 was past due (retro 22:47Z, finding 1).
        out = self.lanes("- laws: agent 7c1e9e6d php-sharp-builder | files: x | now: #2703@22:05 | next: #2887@21:44\n")
        self.assertNotIn("for a target", out)

    def test_a_next_brief_on_a_board_thread_is_briefed(self):
        # 12-18 23:5xZ: every lane's next named a Board thread board_sync hadn't copied to GitHub yet, and the tick
        # called all three lanes unbriefed.
        out = self.lanes("- laws: agent 7c1e9e6d php-sharp-builder | files: x | now: #2703@22:05 | next: th_6djjyv7ynofg@00:22\n")
        self.assertNotIn("laws has no next batch briefed", out)

    def test_the_speed_lane_needs_its_target(self):
        out = self.lanes("- speed: agent b4e56d57 php-sharp-builder | files: x | now: #2843@20:29 | next: #2869@21:43\n")
        self.assertIn("speed has no next batch briefed for a target", out)


class MacTrash(unittest.TestCase):
    def test_the_trash_is_emptied_each_tick(self):
        # 12-19: the Trash held 35 GB while the loop asked the language owner each tick whether to empty it.
        with tempfile.TemporaryDirectory() as home:
            Path(home, ".Trash", "old-build").mkdir(parents=True)
            Path(home, ".Trash", "old-build", "f.export").write_text("x")
            Path(home, ".Trash", "notes.txt").write_text("x")
            previous = os.environ.get("HOME")
            os.environ["HOME"] = home
            try:
                told = loaded_tick(home).empty_trash()
            finally:
                os.environ["HOME"] = previous
            self.assertEqual(told, "")
            self.assertEqual(os.listdir(Path(home, ".Trash")), [])


class UnmeasuredServer(unittest.TestCase):
    def test_an_unmeasured_server_request_is_an_act_first_line(self):
        # 12-15: seven reports from 19:38Z to 22:41Z printed "Runtime  NOT MEASURED" and nothing acted on it until the
        # language owner asked whether the server was done (retro 22:47Z, finding 2).
        with tempfile.TemporaryDirectory() as home:
            Path(home, "intake.md").write_text("# Intake\n")
            Path(home, "runtime.json").write_text(json.dumps({"goal": {"server": "axum"},
                                                              "rows": [{"server": "axum", "us": 12.2}]}))
            Path(home, "speed.json").write_text(json.dumps({"release": "v0.16.90"}))
            told = loaded_tick(home).speed_entries("")
            Path(home, "speed.json").write_text(json.dumps({"release": "v0.16.92", "request_us": 17.0}))
            quiet = loaded_tick(home).speed_entries("")
        self.assertIn("SPEED, ACT FIRST: the server's time per request is not measured", told)
        self.assertNotIn("time per request", quiet)


class SearchedSpeedDesigns(unittest.TestCase):
    def test_a_trimmed_records_search_of_the_experiments_is_read_in_the_archive(self):
        # 12-16: #1712's record past the Board's 10,000 characters kept its design box, and its search of
        # benchmark/experiments/ went to intake-archive.md, so the tick read the design as unsearched.
        heading = "## Speed: edit to feedback is 1.4 s against 0.3 s (#1712)"
        with tempfile.TemporaryDirectory() as home:
            Path(home, "intake.md").write_text(f"# Intake\n\n{heading}\n- [x] issue: #1712\n- [x] design: cut 8\n"
                                               "## Speed: edit peak memory is 1,169 MiB (#2852)\n- [x] issue: #2852\n"
                                               "- [x] design: cut 2\n")
            Path(home, "intake-archive.md").write_text(f"{heading}\n- [x] issue: #1712\n"
                                                       "- [x] searched: `grep -rl edit benchmark/experiments/`\n")
            told = loaded_tick(home).speed_entries("")
        self.assertIn("Speed: edit peak memory is 1,169 MiB (#2852) checks its design box without searching", told)
        self.assertNotIn("(#1712) checks its design box", told)


class WorstRose(unittest.TestCase):
    def test_the_worst_rose_target_is_the_one_furthest_off_its_goal(self):
        # 12-15: every CI line goes on past its ratio, so all read 0x and the first ROSE line, CI run, pull request at
        # 7.1x, passed as the worst while CI CPU, staging rose at 16.6x (retro 22:47Z, finding 3).
        measured = ("TARGETS\n"
                    "  CI run, pull request: 14.2 min / 2 min x7.1, median of 48 green runs in 24 h\n"
                    "  CI CPU, staging: 166.0 CPU-min / 10 CPU-min x16.6, median of 37 green runs in 24 h\n"
                    "TREND\n"
                    "  CI run, pull request: 12.36 -> 14.18 ROSE\n"
                    "  CI CPU, staging: 146.48 -> 165.98 ROSE\n")
        with tempfile.TemporaryDirectory() as home:
            Path(home, "state.md").write_text("- speed: agent b4e56d57 php-sharp-builder | files: x | next: #2869@21:43\n")
            told = loaded_tick(home).unworked(measured)
        self.assertIn("the speed lane holds no `now` issue, and CI CPU, staging is the worst ROSE target", told)


class LandedCi(unittest.TestCase):
    def shipped(self, state: str) -> str:
        merged = [{"number": 2642, "title": "ci: sharp/bin/check workflows fails a download of an artifact no job uploads",
                   "headRefName": "issue/2636", "mergedAt": "2026-12-14T07:25:30Z", "mergeCommit": {"oid": "a" * 40}},
                  {"number": 2818, "title": "ci: a try dispatch's HOLD job checks out its folder in cone mode",
                   "headRefName": "issue/2772", "mergedAt": "2026-12-15T08:10:22Z", "mergeCommit": {"oid": "b" * 40}}]
        printed = {"pr": json.dumps(merged), "release": "2026-12-16T01:24:00Z v0.16.102", "issue": "2636\n2772\n"}

        def run(command, **_):
            return subprocess.CompletedProcess(command, 1, printed.get(command[1], ""), "")

        with tempfile.TemporaryDirectory() as home:
            Path(home, "state.md").write_text(state)
            tick = loaded_tick(home)
            tick.subprocess.run, real = run, tick.subprocess.run
            try:
                return tick.shipped_open()
            finally:
                tick.subprocess.run = real

    def test_a_merged_ci_issue_a_lane_only_parks_is_closed(self):
        # 12-14 to 12-16: #2636, #2637 and #2718 sat open up to 43 h after their ci pull requests landed, since the speed
        # line's parked list named them, and #2805 since its `next:` field kept a note of its merged PR #2809. A builder
        # found each done only when it pulled it (retro 02:47Z, finding 3).
        told = self.shipped("- speed: agent b4e56d57 php-sharp-builder | files: x | now: #2841@00:34 | next: "
                            "#2772@02:39 | parked by the 12-14 focus: #2600, #2636\n")
        self.assertIn("merged CI, test or docs changes: #2636", told)
        self.assertNotIn("#2772", told)


class ReleaseBlockers(unittest.TestCase):
    def test_a_failed_release_run_is_named_only_by_an_open_blocking_issue(self):
        # 12-16: the bot's #2910 named run 49715835694 and was closed as a duplicate of #2825, which had no `blocking`
        # label, so RELEASE BLOCKED called the run named while queue.yml held the release from 05:47Z to 06:12Z (retro
        # 06:47Z).
        bot = {"state": "closed", "labels": [], "text": "run 49715835694 failed"}
        fix = {"state": "open", "labels": ["blocking"], "text": "fixed in PR #2911; run 49715835694"}

        def named(issues: list) -> bool:
            def run(command, **_):
                state = command[command.index("--state") + 1]
                label = command[command.index("--label") + 1] if "--label" in command else None
                found = [issue for issue in issues if state in ("all", issue["state"])
                         and label in (None, *issue["labels"]) and "49715835694" in issue["text"]]
                return subprocess.CompletedProcess(command, 0, f"{len(found)}\n", "")

            with tempfile.TemporaryDirectory() as home:
                tick = loaded_tick(home)
                tick.subprocess.run, real = run, tick.subprocess.run
                try:
                    return tick.issue_names("49715835694")
                finally:
                    tick.subprocess.run = real

        self.assertFalse(named([bot]))
        self.assertTrue(named([bot, fix]))


if __name__ == "__main__":
    unittest.main()

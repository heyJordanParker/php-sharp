#!/usr/bin/env python3
"""Print the loop's state for one tick, which hook.py puts into the orchestrator's session.

The state is .claude/hooks/maintain_tick.py's: the report, the lanes, the targets and every ACT FIRST line, read from
GitHub, cmod, git, intake.md and state.md at once, within hook.py's 50 seconds.
"""
import os
import re
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "hooks"))
import maintain_tick

with open(maintain_tick.STATE, encoding="utf-8") as fh:
    orchestrator = re.search(r"^- orchestrator: session ([0-9a-f]{8})", fh.read(), re.M)
print(maintain_tick.state(orchestrator.group(1) if orchestrator else ""))

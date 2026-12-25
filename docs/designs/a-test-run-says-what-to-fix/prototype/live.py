"""live.py <php-http> <project> <seconds>: runs the project's compiled tests in one process, and reads its lines as they come."""
import json, os, re, select, signal, subprocess, sys, time

host, project, limit = sys.argv[1], sys.argv[2], float(sys.argv[3])
tests = [f"{m[1].replace('.', chr(92))}{chr(92)}{m[2]}::{t}" for f in sorted(os.listdir(f"{project}/tests"))
         for s in [open(f"{project}/tests/{f}").read()]
         for m in [re.search(r"namespace ([\\w.]+);.*?class (\\w+)".replace(chr(92) * 2, chr(92)), s, re.S)] if m
         for t in re.findall(r"public (?:async )?void (\\w+)\\(".replace(chr(92) * 2, chr(92)), s)]
json.dump(tests, open(f"{project}/.sharp/list.json", "w"))
begun, skip, failed, passed = time.time(), 0, {}, 0


def show(text):
    print(f"{time.time() - begun:5.1f} s  {text}", flush=True)


while skip is not None:
    env = dict(os.environ, SHARP_TEST_LIST=f"{project}/.sharp/list.json", SKIP_TO=str(skip))
    run = subprocess.Popen([host, "run", ".sharp/live.php", "run", "0", "1"], cwd=project, env=env,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    pipe, rest, now, since, printed, asked, skip = run.stdout.fileno(), b"", None, time.time(), [], False, None
    names = {}
    while True:
        left = since + limit - time.time() if now is not None else limit
        if left <= 0 and not asked:
            run.send_signal(signal.SIGTERM)
            asked = True
        if not select.select([pipe], [], [], max(left, 0) if not asked else 1)[0]:
            if asked:
                run.kill()
            continue
        block = os.read(pipe, 65536)
        if not block:
            break
        *lines, rest = (rest + block).split(b"\\n".replace(bytes([92, 92]), bytes([92])).decode("unicode_escape").encode())
        for line in lines:
            try:
                said = json.loads(line)
                assert isinstance(said, dict)
            except (ValueError, AssertionError):
                printed.append(line.decode(errors="replace"))
                continue
            if "cases" in said:
                names = {c["at"]: c["label"] for c in said["cases"]}
            elif "starts" in said:
                now, since, printed = said["at"], time.time(), []
            elif "stuck" in said:
                show(f"x {names[now]} at {said['stuck'][0]}: it ran for {limit:g} seconds and was ended.")
                failed[now], skip, now = True, now + 1, None
            elif said["failure"]:
                show(f"x {names[said['at']]} at {said['failure'][:200]}")
                failed[said["at"]], now = True, None
            else:
                passed, now = passed + 1, None
    run.wait()
    if now is not None:
        last = next((l for l in reversed(printed) if l.strip()), f"exit {run.returncode}")
        show(f"x {names[now]} ended its process: {last[:200]}")
        failed[now], skip = True, now + 1
    if skip is not None and skip not in names:
        skip = None
show(f"{len(failed)} failed, {passed} passed")

"""Writes, for each of the 71, `<place>.sources`: its own PHP files and those of what it requires, and `<place>.own`:
its own files, tests left out. Run as `python3 -I lists.py <packages folder> <lists folder> <path in the container>`."""
import json
import os
import sys

folder, out, inside = sys.argv[1:4]
state = json.load(open(os.path.join(folder, "index.json")))
packages = state["packages"]
TESTS = {"tests", "Tests", "test", "Test"}


def files(name):
    entry = packages.get(name)
    if not entry or not entry["folder"]:
        return []
    found = []
    for root, dirs, names in os.walk(os.path.join(folder, entry["folder"])):
        # Only the tests at the root of the archive's folder: PHPUnit's `src` holds folders named `Test`.
        inside_root = os.path.relpath(root, os.path.join(folder, entry["folder"]))
        top = inside_root != "." and os.sep not in inside_root
        dirs[:] = sorted(d for d in dirs if not (top and d in TESTS))
        for file in sorted(names):
            path = os.path.join(root, file)
            if file.endswith(".php") and os.path.isfile(path) and not os.path.islink(path):
                found.append(inside + "/" + os.path.relpath(path, folder))
    return found


for place, name in enumerate(state["top"]):
    closure, queue = [name], [name]
    while queue:
        for needed in packages.get(queue.pop(), {}).get("require", []):
            if needed not in closure:
                closure.append(needed)
                queue.append(needed)
    own = files(name)
    sources = [file for part in closure for file in files(part)]
    with open(os.path.join(out, "%02d.own" % place), "w") as to:
        to.write("".join(file + "\n" for file in own))
    with open(os.path.join(out, "%02d.sources" % place), "w") as to:
        to.write("".join(file + "\n" for file in sources))
    with open(os.path.join(out, "%02d.name" % place), "w") as to:
        to.write(name + "\n")
    print(place, name, len(own), len(sources))

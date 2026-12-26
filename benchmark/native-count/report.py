"""Sums the census. Run as `python3 -I report.py <lists folder> <the front's src folder>`."""
import collections
import glob
import os
import re
import sys

lists, src = sys.argv[1:3]
code = {}
for path in [src + "/php.rs"] + sorted(glob.glob(src + "/php/*.rs")):
    code[os.path.relpath(path, src)] = open(path).read().replace("\\\n", "")
totals = collections.Counter()
words = collections.defaultdict(collections.Counter)
packages = []
for out in sorted(glob.glob(lists + "/*.out")):
    name = open(out[:-4] + ".name").read().strip() if os.path.exists(out[:-4] + ".name") else out
    written = whole = 0
    for line in open(out).read().splitlines():
        if not line:
            continue
        parts = line.split("\t")
        whole += 1
        if parts[1] == "ok":
            written += 1
        else:
            totals[parts[1]] += 1
            words[parts[1]][parts[2].strip()] += 1
    packages.append((name, written, whole))


def where(construct):
    found = [file for file, text in code.items() if '"%s"' % construct in text]
    return ", ".join(found) or "?"


print("PACKAGES")
for name, written, whole in packages:
    print(name, written, whole)
print("ALL", sum(p[1] for p in packages), sum(p[2] for p in packages))
print("REASONS")
for construct, count in totals.most_common():
    print(count, "|", construct, "|", where(construct))
print("WORDS")
for construct, count in totals.most_common(14):
    print("==", construct, "::", "; ".join("%s %d" % (w[:40], n) for w, n in words[construct].most_common(25)))

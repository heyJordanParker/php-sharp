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
def outside(construct, word, file):
    """Whether the parent or trait the word names is a class of a package, which no census unit holds, and not PHP's."""
    if construct not in ("A class that extends one no file declares", "A trait no file declares"):
        return False
    found = re.match(r"(?:extends|use) \\?([\\\w]+)", word)
    if not found:
        return False
    name = found.group(1)
    if word.split(" ")[1].startswith("\\"):
        return "\\" in name
    try:
        text = open(file, errors="replace").read()
    except OSError:
        return False
    first = name.split("\\")[0]
    imported = re.search(r"^use ([\\\w]+\\)?%s(?: as \w+)?;" % re.escape(first), text, re.M) or re.search(
        r"^use [\\\w]+ as %s;" % re.escape(first), text, re.M
    )
    if imported:
        return "\\" in imported.group(0)[4:].split(" as ")[0].rstrip(";")
    return bool(re.search(r"^namespace [\\\w]+;", text, re.M))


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
            construct = parts[1]
            if outside(construct, parts[2].strip(), parts[3] if len(parts) > 3 else ""):
                construct += " (a class of a package outside the 71)"
            totals[construct] += 1
            words[construct][parts[2].strip()] += 1
    packages.append((name, written, whole))


def where(construct):
    construct = construct.removesuffix(" (a class of a package outside the 71)")
    found = [file for file, text in code.items() if '"%s"' % construct in text]
    return ", ".join(found) or "?"


print("PACKAGES")
for name, written, whole in packages:
    print(name, written, whole)
print("ALL", sum(p[1] for p in packages), sum(p[2] for p in packages))
left = sum(count for construct, count in totals.items() if construct.endswith("outside the 71)"))
print("OUTSIDE", left)
print("OF THE 71", sum(p[1] for p in packages), sum(p[2] for p in packages) - left)
print("REASONS")
for construct, count in totals.most_common():
    print(count, "|", construct, "|", where(construct))
print("WORDS")
for construct, count in totals.most_common(14):
    print("==", construct, "::", "; ".join("%s %d" % (w[:40], n) for w, n in words[construct].most_common(25)))

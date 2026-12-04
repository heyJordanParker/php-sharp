# Prints the peak snapshot peak.py kept: groups by executable and the five largest processes.
import collections, json, os, sys
snap = json.load(open(sys.argv[1]))
print(f"peak KiB {snap['kib']} MiB {snap['kib'] // 1024} processes {len(snap['rows'])}")
groups = collections.defaultdict(lambda: [0, 0])
for pid, ppid, kib, args in snap["rows"]:
    exe = os.path.basename(args.split(" ", 1)[0]) if args != "?" else "?"
    groups[exe][0] += kib
    groups[exe][1] += 1
for exe, (kib, n) in sorted(groups.items(), key=lambda kv: -kv[1][0]):
    print(f"GROUP {kib // 1024} MiB {n} processes {exe}")
for pid, ppid, kib, args in sorted(snap["rows"], key=lambda r: -r[2])[:8]:
    print(f"TOP {kib // 1024} MiB pid {pid} ppid {ppid} {args[:400]}")

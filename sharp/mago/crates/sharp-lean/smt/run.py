import sys, glob, os, re, subprocess, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from unfold import unfold
folder, binary = sys.argv[1], sys.argv[2]
prelude = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "prelude.smt2")).read()

def read(path):
    used, rest = open(path).read().split("\n", 1)
    return [k.replace("|", "") for k in used.split("\t") if k], rest

def declare(key, seen, out):
    path = os.path.join(folder, key + ".decl")
    if key in seen:
        return
    seen.add(key)
    if not os.path.exists(path):
        return
    used, text = read(path)
    for line in re.findall(r"(?m)^;as .*$", text):
        of, to = re.findall(r"\|[^|]*\|", line)
        declare(to.strip("|"), seen, out)
        declared = read(os.path.join(folder, to.strip("|") + ".decl"))[1]
        made = "mk." + to.strip("|")
        read_ = "".join(" (|%s.%s| this)" % (of.strip("|"), p) for p in re.findall(r"\(\|%s\.([^|]+)\| " % re.escape(to.strip("|")), declared))
        value = "(|%s|%s)" % (made, read_) if read_ else "|%s|" % made
        view = "|%s.as %s|" % (of.strip("|"), to.strip("|"))
        text = text.replace(line, "(define-fun %s ((this %s)) %s %s)" % (view, of, to, value))
    for k in used:
        declare(k, seen, out)
    out.append(text)

for path in sorted(glob.glob(folder + "/*.law")):
    used, cases = read(path)
    seen, out = set(), []
    for key in used:
        declare(key, seen, out)
    text = prelude + "\n".join(out) + "\n" + cases
    name = os.path.basename(path)[:-4]
    query = os.path.join(folder, name + ".smt2")
    open(query, "w").write(unfold(text))
    start = time.time()
    r = subprocess.run([binary, "--rlimit-per=100000", "--incremental", "--lang=smt2", query],
                       capture_output=True, text=True, timeout=30)
    answers = [l[:200] for l in (r.stdout + r.stderr).split("\n") if l]
    refused = sorted({l[11:] for l in text.split("\n") if l.startswith("; refused")})
    print(name, answers[:6], "%.2fs" % (time.time() - start), "; ".join(refused)[:200])

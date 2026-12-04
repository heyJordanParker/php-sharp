# Probe for #1719, never merged: samples the footprint of every process under Runner.Worker each second, as the usage
# action's sampler does, and at each new peak keeps every process's row: pid, ppid, footprint and its command line.
import ctypes, json, os, subprocess, sys, time
sys.path.insert(0, sys.argv[1])
import job
worker, out = int(sys.argv[2]), sys.argv[3]
libproc = job.libproc
def rows():
    pids = (ctypes.c_int * 8192)()
    count = libproc.proc_listallpids(pids, ctypes.sizeof(pids))
    parent, info = {}, ctypes.create_string_buffer(job.BSDINFO_SIZE)
    for pid in pids[:count]:
        if libproc.proc_pidinfo(pid, 3, ctypes.c_uint64(0), info, job.BSDINFO_SIZE) == job.BSDINFO_SIZE:
            parent[pid] = int.from_bytes(info.raw[job.PARENT_OFFSET:job.PARENT_OFFSET + 4], "little")
    found = []
    for pid in parent:
        node = pid
        while node in parent and node != worker:
            node = parent[node]
        usage = job.RusageInfoV2()
        if node == worker and libproc.proc_pid_rusage(pid, 2, ctypes.byref(usage)) == 0:
            found.append([pid, parent[pid], usage.phys_footprint // 1024])
    return found
peak = 0
def lives(pid):
    try:
        os.kill(pid, 0)
        return True
    except ProcessLookupError:
        return False
while lives(worker):
    found = rows()
    total = sum(r[2] for r in found)
    if total > peak:
        peak = total
        args = dict(line.strip().split(" ", 1) for line in subprocess.run(["ps", "-axwwo", "pid=,args="], capture_output=True, text=True).stdout.splitlines() if " " in line.strip())
        with open(out, "w") as file:
            json.dump({"at": time.time(), "kib": total, "rows": [r + [args.get(str(r[0]), "?")] for r in found]}, file)
    time.sleep(1)

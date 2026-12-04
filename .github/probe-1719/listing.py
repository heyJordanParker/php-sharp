import ctypes, os, sys, time
sys.path.insert(0, sys.argv[1])
import job
worker = int(sys.argv[2])
libproc = job.libproc
def snapshot():
    pids = (ctypes.c_int * 8192)()
    count = libproc.proc_listallpids(pids, ctypes.sizeof(pids))
    parent = {}
    info = ctypes.create_string_buffer(job.BSDINFO_SIZE)
    for pid in pids[:count]:
        if libproc.proc_pidinfo(pid, 3, ctypes.c_uint64(0), info, job.BSDINFO_SIZE) == job.BSDINFO_SIZE:
            parent[pid] = int.from_bytes(info.raw[job.PARENT_OFFSET:job.PARENT_OFFSET + 4], "little")
    rows = []
    for pid in parent:
        node = pid
        while node in parent and node != worker:
            node = parent[node]
        usage = job.RusageInfoV2()
        if node == worker and libproc.proc_pid_rusage(pid, 2, ctypes.byref(usage)) == 0:
            name = ctypes.create_string_buffer(1024)
            libproc.proc_pidpath(pid, name, 1024)
            rows.append((pid, parent[pid], usage.phys_footprint // 1024, os.path.basename(name.value.decode())))
    return rows
best = []
end = time.time() + float(sys.argv[3])
while time.time() < end:
    rows = snapshot()
    if sum(r[2] for r in rows) > sum(r[2] for r in best):
        best = rows
    time.sleep(0.2)
for pid, ppid, kib, name in sorted(best):
    print(f"pid {pid} ppid {ppid} footprint_kib {kib} {name}")
print(f"sum_kib {sum(r[2] for r in best)} sum_mib {sum(r[2] for r in best) // 1024}")

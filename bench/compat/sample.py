"""macOS physical footprint and process CPU. One sequential benchmark at a time."""
import ctypes as c
import json
import os
import select
import sys

lib = c.CDLL('/usr/lib/libproc.dylib')
scale = (c.c_uint32 * 2)()
lib.mach_timebase_info(c.byref(scale))
usage = (c.c_uint64 * 37)()  # rusage_info_v4, including child CPU
children = (c.c_int * 512)()
root = os.getppid()
own = os.getpid()
exclude = None


def sample(daemon):
    stack = [root, daemon] if daemon else [root]
    seen = set()
    cpu = size = 0
    while stack:
        pid = stack.pop()
        if pid in seen or pid in (own, exclude):
            continue
        seen.add(pid)
        if lib.proc_pid_rusage(pid, 4, c.byref(usage)):
            continue
        cpu += usage[2] + usage[3] + usage[12] + usage[13]
        size += usage[9]
        n = lib.proc_listchildpids(pid, children, c.sizeof(children))
        stack.extend(children[:max(0, n)])
    return cpu * scale[0] / scale[1] / 1e6, size / 1048576


active = False
while True:
    if active and not select.select([sys.stdin], [], [], .025)[0]:
        peak = max(peak, sample(daemon)[1])
        continue
    line = sys.stdin.readline()
    if not line:
        break
    op = line.strip()
    result = {}
    if op.startswith('exclude '):
        exclude = int(op.split()[1])
    elif op == 'start':
        daemon = 0
        start, peak = sample(daemon)
        active = True
    elif op == 'end':
        cpu, size = sample(daemon)
        result = dict(cpuMs=round(cpu - start, 1), peakMiB=round(max(size, peak), 1))
        active = False
    else:
        daemon = int(op)
    print(json.dumps(result), flush=True)

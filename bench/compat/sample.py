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
exclude = browser = None


def sample(daemon):
    stack = [(root, False)]
    if daemon:
        stack.append((daemon, False))
    seen = set()
    cpu = size = chrome = 0
    while stack:
        pid, in_chrome = stack.pop()
        in_chrome = in_chrome or pid == browser
        if pid in seen or pid in (own, exclude):
            continue
        seen.add(pid)
        if lib.proc_pid_rusage(pid, 4, c.byref(usage)):
            continue
        cpu += usage[2] + usage[3] + usage[12] + usage[13]
        size += usage[9]
        if in_chrome:
            chrome += usage[9]
        n = lib.proc_listchildpids(pid, children, c.sizeof(children))
        stack.extend((child, in_chrome) for child in children[:max(0, n)])
    return cpu * scale[0] / scale[1] / 1e6, size / 1048576, chrome / 1048576


active = False
while True:
    if active and not select.select([sys.stdin], [], [], .025)[0]:
        _, size, chrome = sample(daemon)
        peak = max(peak, size)
        chrome_peak = max(chrome_peak, chrome)
        continue
    line = sys.stdin.readline()
    if not line:
        break
    op = line.strip()
    result = {}
    if op.startswith('exclude '):
        exclude = int(op.split()[1])
    elif op.startswith('browser '):
        browser = int(op.split()[1])
    elif op == 'start':
        daemon = 0
        start, peak, chrome_peak = sample(daemon)
        active = True
    elif op == 'end':
        cpu, size, chrome = sample(daemon)
        result = dict(cpuMs=round(cpu - start, 1), peakMiB=round(max(size, peak), 1),
                      chromeMiB=round(max(chrome, chrome_peak), 1))
        active = False
    else:
        daemon = int(op)
    print(json.dumps(result), flush=True)

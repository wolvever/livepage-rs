"""macOS process accounting. See rusage_info_v4 in sys/resource.h."""
import ctypes
import sys
import json

lib = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True)
usage = (ctypes.c_uint64 * 37)()  # UUID, then 35 uint64 fields
# Only read a single process peak. Peaks can occur at different times.
peak = sys.argv[1] == '--peak'
if peak:
    assert len(sys.argv) == 3
    sys.argv.pop(1)
account = sys.argv[1] == '--account'
if account:
    sys.argv.pop(1)
    scale = (ctypes.c_uint32 * 2)()
    lib.mach_timebase_info(ctypes.byref(scale))
total = cpu = 0
for pid in sys.argv[1:]:
    if lib.proc_pid_rusage(int(pid), 4, ctypes.byref(usage)):
        raise OSError(ctypes.get_errno(), 'proc_pid_rusage', pid)
    total += usage[30] if peak else usage[9]  # ri_lifetime_max_phys_footprint or ri_phys_footprint
    # Include reaped helpers such as the short-lived dependency bundler.
    cpu += usage[2] + usage[3] + usage[12] + usage[13]
mib = round(total / 1048576, 1)
if account:
    print(json.dumps(dict(physicalMiB=mib, cpuMs=round(cpu * scale[0] / scale[1] / 1e6))))
else:
    print(mib)

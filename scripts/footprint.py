"""macOS process accounting. See rusage_info_v4 in sys/resource.h."""
import ctypes
import sys

lib = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True)
usage = (ctypes.c_uint64 * 37)()  # UUID, then 35 uint64 fields
# Only read a single process peak. Peaks can occur at different times.
peak = sys.argv[1] == '--peak'
if peak:
    assert len(sys.argv) == 3
    sys.argv.pop(1)
total = 0
for pid in sys.argv[1:]:
    if lib.proc_pid_rusage(int(pid), 4, ctypes.byref(usage)):
        raise OSError(ctypes.get_errno(), 'proc_pid_rusage', pid)
    total += usage[30] if peak else usage[9]  # ri_lifetime_max_phys_footprint or ri_phys_footprint
print(round(total / 1048576, 1))

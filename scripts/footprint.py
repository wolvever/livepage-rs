"""macOS process accounting. See rusage_info_v2 in sys/resource.h."""
import ctypes
import sys

lib = ctypes.CDLL('/usr/lib/libproc.dylib', use_errno=True)
usage = (ctypes.c_uint64 * 20)()  # UUID, then 18 uint64 fields
total = 0
for pid in sys.argv[1:]:
    if lib.proc_pid_rusage(int(pid), 2, ctypes.byref(usage)):
        raise OSError(ctypes.get_errno(), 'proc_pid_rusage', pid)
    total += usage[9]  # ri_phys_footprint
print(round(total / 1048576, 1))

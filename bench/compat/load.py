"""Run separately from run.mjs to exclude background work from app accounting."""
import hashlib
import os
import signal
import tempfile
import time

signal.signal(signal.SIGINT, signal.default_int_handler)
block = bytes(65536)
ticks = 0
start = time.monotonic()
with tempfile.TemporaryFile() as f:
    print("ready", flush=True)
    try:
        while True:
            until = time.monotonic() + .05
            f.seek(0)
            f.write(block)
            f.flush()
            os.fsync(f.fileno())
            ticks += 1
            while time.monotonic() < until:
                hashlib.sha256(block).digest()
    except KeyboardInterrupt:
        print(f"{ticks} syncs over {time.monotonic()-start:.1f}s, {time.process_time():.1f} CPU seconds")

"""Count LivePage volume operations under src/ with the bench-nfs binary."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

binary = Path(os.environ.get("CARGO_TARGET_DIR", "target")).resolve() / "release/livepage"
deps = Path(__file__).resolve().parent
code = 'export default (root:HTMLElement)=>root.textContent="alpha"'


def measure(label, args, expected):
    child = subprocess.Popen([binary, *args, "--json"], cwd=app, env=env,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    try:
        line = child.stdout.readline()
        if not line:
            raise RuntimeError(child.stderr.read())
        if args[0] == "dev":
            status, = json.loads(line)
            assert not status.get("error"), status
            if "--vite" in args:
                assert status["prepared"]
            subprocess.run([binary, "stop"], cwd=app, check=True, stdout=subprocess.DEVNULL)
        else:
            # The pool reports counters before announcing its admin endpoint.
            assert isinstance(json.loads(line), dict)
            child.terminate()
        _, log = child.communicate(timeout=30)
    finally:
        if child.poll() is None:
            child.kill()
            child.wait()
    samples = [json.loads(s.removeprefix("livepage-io ")) for s in log.splitlines()
               if s.startswith("livepage-io ")]
    assert samples, "build with --features bench-nfs"
    counts = {k: sum(x[k] for x in samples) for k in ("metadata", "reads", "readBytes", "writes")}
    print(label, json.dumps(counts))
    assert counts["reads"] == expected and not counts["writes"]
    if args[0] == "serve":
        assert counts["metadata"] == 0


with tempfile.TemporaryDirectory() as tmp:
    app = Path(tmp)
    src = app / "src"
    src.mkdir()
    for i in range(1000):
        (src / f"module{i}.ts").write_text(f"export const value={i};\n")
    entry = src / "main.ts"
    entry.write_text(code)
    (app / "index.html").write_text('<div id="root"></div><script type="module" src="/src/main.ts"></script>')
    (app / "node_modules").symlink_to(deps / "node_modules", target_is_directory=True)
    (app / "package.json").write_text('{"type":"module","scripts":{"dev":"vite"}}')
    shutil.copy(deps / "package-lock.json", app)
    env = dict(os.environ, LIVEPAGE_NFS_ROOT=str(src), LIVEPAGE_NFS_MODE="count",
               LIVEPAGE_STORE=str(app / ".store"), LIVEPAGE_BROWSER_WARM="0")
    env.pop("LIVEPAGE_CACHE_DIR", None)
    native = ["dev", "--entry", "src/main.ts"]
    measure("Rust first", native, 1001)
    measure("Rust restart", native, 0)
    entry.write_text(code.replace("alpha", "bravo"))
    measure("Rust one edit", native, 1)
    cache_env = env.copy()
    del cache_env["LIVEPAGE_NFS_ROOT"]
    cache = json.loads(subprocess.check_output([binary, "cache", "--vite", "--json"],
                                               cwd=app, env=cache_env))
    measure("Vite prepared", ["dev", "--vite"], 0)
    measure("Vite restart", ["dev", "--vite"], 0)
    measure("Vite pinned", ["serve", "--pool", "--cache", cache["path"]], 0)

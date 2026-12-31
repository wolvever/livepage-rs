# Shared browser in a sandbox

See [the latest web benchmark](web-preview.md#measured-costs) for the new idle policy. In the earlier baseline Chrome reached **81.42 ms p95 for the first DOM read after readiness** and **4.64 ms p95 for repeated reads**. The service and browser used 101.6 MiB at idle with 1,000 workspaces, down from 145.3 MiB. The [benchmark](#inspection-costs) separates startup, edits, screenshots and idle recovery.

## Startup

Run one LivePage service per sandbox. Install dependencies and build the cache once when building the image. Keep the project and `.livepage/cache` directory together.

```sh
livepage cache "$APP" --entry src/main.tsx --json
LIVEPAGE_WORKERS=2 LIVEPAGE_MAX_WORKSPACES=1000 \
  livepage serve "$APP" --entry src/main.tsx --pool
```

Create [workspaces](api.md) after the service returns its private connection details. Creation and browser startup overlap. For a large pool, send one `POST /v2/workspaces` with `{"count":1000}`. Give the service enough file descriptors for all the listeners, active connections and browser pipes. On Linux, `serve --pool` reserves table space for up to one batch plus 32 descriptors before it starts the worker threads. This keeps the existing open-file limit and leaves no extra sockets open. `dev` and single-project `serve` also start the browser. No external supervisor is needed.

- One Rust worker owns one Chrome process tree for the service. It uses a private DevTools pipe. A second pipe detects service exit so the launcher can close Chrome and remove the disposable profile.
- The first available workspace loads its scripts. For components this includes the vendor bundle and module factories. In a trusted template pool the first revision-zero workspace also mounts the application during warmup. Its timers, network calls and other startup effects can run before a request. Use `LIVEPAGE_BROWSER_WARM=0` to avoid this. A regular checkout waits for the first check to mount the app. A blank workspace needs a file before it can render.
- When the workspace using Chrome closes, the pool prepares a fresh origin for the next anonymous workspace, even if other workspaces remain open. Closing an unrelated workspace leaves the active page alone. A new request that arrives before preparation finishes pays the remaining cost.
- A cached Vite pool starts one page in Linux Chrome Headless Shell. After the first replacement it can prepare one extra page. The spare has its own origin and disposable browser context. It can run app code and requests before assignment. The worker requires at least one CPU per page and checks memory headroom. It drops spare contexts on idle and stops preparing extras when replacements are at least a second apart. Memory pressure stops the browser. Only one page accepts inspections at a time. Set `LIVEPAGE_BROWSER_WARM=0` to avoid speculative app startup.
- During template warmup, the inspector gives an empty `#root` or `#app` up to 400 ms to receive content. If the app has no first contentful paint yet, it waits up to 100 ms for a paint opportunity. Use `selector` and `expect` to check the content you need. LivePage reads the DOM again on every check.
- Read `inspectorReady` from `POST /v2/preview` with `{}` or `livepage preview --json`. It identifies the workspace whose current revision is loaded in the available inspector. A check sent earlier waits for startup. No need to poll the other 999 workspaces. The flag can disappear while the inspector is busy. It differs from a user tab's `ready` receipt.
- Use `livepage preview h1 --sandbox` for a DOM read. Follow with `livepage preview h1 --screenshot heading.png` for a visual check. The service queries live DOM each time. It sends changed modules and styles from the previous in-memory frame. It does not reload an unchanged page or cache the DOM answer.
- After a FULL commit, the pool can send a prepared Vite text change to the page you already inspected. The inspector waits up to 2 ms for a read of that revision. If it arrives, Chrome applies the change and reads the DOM in one call. Otherwise the browser receives the change on its own. This wait runs outside the save request. A draft never triggers this work. A busy browser, a skipped revision or a different owner leaves the update for the usual inspection path. The next check still reads the live page. A save receipt confirms persistence only. An open page receives a plain text binding as data. A reload still runs the compiled script.
- On the first cached Vite preview, LivePage lets the browser show fallback text while a recognized swap font stylesheet loads. This applies to the standard Miaoda catalog and simple Google Fonts links or imports with `display=swap`. The source stays intact. [Vite releases](cli.md) also defer eligible font links and keep the original CSS available. If a screenshot returns `fontsPending: true`, repeat the capture after the font loads to check the final spacing.
- Nearby checks in the same workspace can see changing text, timers, cookies and storage. A switch to another workspace or a change that requires a reload creates a new context. Use `--viewer ID` for [a specific user's tab](browser.md). The sandbox never captures that tab's screen.
- After a sandbox action, LivePage holds the active context for up to 30 idle seconds. For read-only checks the timeout is 3.5 seconds in warm mode and 1.5 seconds in on-demand mode. An unused initial page stays mounted until workspace closure or memory pressure. Warm mode retains the browser process while memory permits. Reopening a page still costs time. Set `LIVEPAGE_BROWSER_WARM=0` before service launch to skip prewarming and stop the browser after a burst.

The native inspector requires Unix and a supported Chrome installation. macOS prefers Google Chrome. Linux first looks for Chromium Headless Shell in the Playwright browser cache, including `PLAYWRIGHT_BROWSERS_PATH`, then checks `/opt/chrome-headless-shell/chrome-headless-shell-linux64/chrome-headless-shell` and `/usr/bin/chrome-headless-shell`. It falls back to `/usr/bin/google-chrome` or `/usr/bin/chromium`. Set `LIVEPAGE_BROWSER=chrome` or `LIVEPAGE_BROWSER=shell` to select one. The tested macOS shell did not deliver frames reliably. Use full Chrome there for PNGs.

## Where the work goes

The [Bun transpiler cache](https://bun.com/docs/runtime/environment-variables#runtime-transpiler-caching) reuses transformed files across starts. [esbuild rebuilds](https://esbuild.github.io/api/#rebuild) reuse state in a long-running process. LivePage uses both approaches. It reads compiled modules, CSS and npm code from the cache at startup and shares them across workspaces. The Rust binary includes the built-in tool inputs and computes their fingerprint once per process. Project inputs still need validation. Rebuild the binary when changing the built-in tools. Use `livepage cache "$APP" --refresh` when untracked config inputs change.

The component inspection path requires no Node process after preparation, including PNG capture. The first npm and Tailwind builds, unsupported CSS changes, selected lint tools and Vite builds can still run project tools. The benchmark driver runs separately.

## Limits

[Rolldown distinguishes its worker pools](https://rolldown.rs/guide/troubleshooting). LivePage limits blocking jobs and browser work separately. Set the following before launch.

| Resource | Behavior |
| --- | --- |
| Blocking work | `LIVEPAGE_WORKERS` defaults to 8. The ceiling is the smallest of 32, available parallelism and the rounded-up finite `cpu.max` quota. The HTTP event loop uses one thread. |
| Open workspaces per pool | `LIVEPAGE_MAX_WORKSPACES` defaults to 4,096. Creation reserves a slot before opening a listener. Closing the workspace returns the slot. |
| Workspace control requests | At most `max(16, 4 × workers)` in flight across all workspaces, except preview, GET, DELETE and user connection requests. Excess work returns HTTP 503. |
| Sandbox | One active job and two queue slots including warmup. A full queue returns a busy error. A screenshot is limited to 8 million pixels. The encoded DevTools message must fit in 8 MiB. |

On [Linux cgroup v2](https://www.kernel.org/doc/html/latest/admin-guide/cgroup-v2.html) the service reads limits from `/sys/fs/cgroup` at startup. When `memory.max` or `memory.high` is finite, the lower finite value is the ceiling. One background thread checks `memory.current` every 250 ms. At 87.5% the service requests browser shutdown and declines new workspace creation and heavy control requests. It resumes when use falls below that threshold by the smaller of 12.5% of the limit or 512 MiB. On an 8 GiB pod, admission stops at 7 GiB and resumes below 6.5 GiB. A ZIP request can still use a matching completed release. At most one request can wait up to two seconds for capacity. The service checks the saved revision again before starting a build. Starting Chrome requires at least 224 MiB of estimated headroom, or 96 MiB for the shell.

These checks reduce bursts. They cannot stop an allocation that is already in progress or control every project subprocess. Use [Kubernetes CPU and memory requests and limits](https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/). CPU limits can cause throttling. A memory limit can lead to an OOM kill. Leave headroom for Chrome, the template, concurrent edits, project tools and file cache. Test actual pod peaks before choosing a workspace count. No Kubernetes workload was available for this run.

## Miaoda React app with 1,000 workspaces

Tests on 26 December 2026 used an Apple M1, 16 GiB RAM, macOS 26.5.1, an external SSD, Google Chrome 159.0.8154.113 and Chromium Headless Shell 158.0.8127.18. The same Miaoda application has 74 TSX files and 40 reachable modules. It uses React 18.3.1, React Router, Tailwind 3.4.17, Lucide and Supabase. The test copy used dummy backend settings. Two manifest entries differed from the supplied lockfile. The test installed from the manifest in a disposable checkout. Preparation reused all 40 modules, the vendor bundle and Tailwind output.

Each browser ran 20 separate service starts. Each start created 1,000 workspace URLs. The first workspace received the checks and 999 stayed idle until a final switch. This measures one browser shared by 1,000 workspaces. The driver ran on Node 24.22.2. The service started with an empty executable search path.

### Inspection costs

Each cell gives **median / p95** in milliseconds. p95 uses nearest rank. Every inspection checked the real heading and revision over loopback HTTP. The heading size was 30 px. The first check starts after both pool creation and `inspectorReady`. The full path includes both. No timer includes dependency installation or snapshot preparation.

| Operation | Samples per browser | Chrome | Shell |
| --- | ---: | ---: | ---: |
| Launch to 1,000 URLs | 20 | 832.70 / 2,835.34 | 284.54 / 1,291.32 |
| Launch to pool and browser ready | 20 | 1,660.06 / 5,110.91 | 416.42 / 2,857.85 |
| First DOM read after readiness | 20 | 37.03 / 81.42 | 32.08 / 45.14 |
| Launch to first DOM answer | 20 | 1,694.41 / 5,192.33 | 452.55 / 2,899.92 |
| Repeated DOM read | 1,000 | 1.20 / 4.64 | 0.60 / 1.48 |
| Durable source edit and DOM read | 200 | 41.09 / 166.79 | 10.38 / 44.74 |
| Heading PNG | 20 Chrome | 36.63 / 67.70 | — |
| Resume after 2.3 s idle | 20 | 315.74 / 1,958.12 | 178.11 / 589.62 |
| Switch to a second workspace | 20 | 406.69 / 1,675.25 | 134.01 / 251.23 |
| Process CPU to first answer | 20 | 1,300.00 / 1,550.00 | 410.00 / 470.00 |
| Process CPU for 50 repeated reads | 20 batches | 75.00 / 110.00 | 20.00 / 30.00 |

These results apply to the first prepared workspace and repeated queries against its loaded page. With 20 starts the p95 is the second-slowest sample. The slowest Chrome start took 15.84 seconds through the first answer. One first read took 152 ms and one repeat took 122 ms. Releasing the renderer saves memory but makes the next check slower. Switching to a second workspace also pays for a clean context. A connected user tab can stay live independently.

The 10 consecutive edits per start changed a literal in `src/pages/HomePage.tsx` and verified the saved revision. An edit timer includes the PATCH and the following browser read. It excludes paint. The PNG check verifies the signature and heading. The macOS shell run omitted PNGs. CPU to the first answer counts cumulative CPU of the live service and browser processes. CPU for 50 reads is the change across that batch. The samples include background work and have 10 ms resolution per process. They can miss CPU spent in subprocesses that already exited.

### Memory and previous release

The following values are **median / p95**. Memory is the sum of macOS physical footprints for LivePage and its complete browser tree, including the launcher. The external driver is excluded. Active samples were taken just after the first read, or during a held read on the previous release. Idle samples were taken after the renderer had time to close. These samples can miss peaks.

| Service and browser | Active MiB | Idle MiB | First read ms | Repeat ms |
| --- | ---: | ---: | ---: | ---: |
| Chrome `9c1cfa4` | 192.70 / 194.80 | 145.30 / 150.10 | 140.91 / 341.87 | 409.20 / 1,311.77 |
| Chrome now | 187.80 / 190.40 | 101.60 / 103.90 | 37.03 / 81.42 | 1.20 / 4.64 |
| Shell `9c1cfa4` | 86.70 / 87.40 | 51.00 / 51.40 | 112.10 / 836.51 | 142.39 / 201.18 |
| Shell now | 85.55 / 86.20 | 38.60 / 38.70 | 32.08 / 45.14 | 0.60 / 1.48 |

The previous release used `LIVEPAGE_BROWSER_WARM=1`. It prepared a blank context and created a new one after every read. It made five repeats per start, 100 in total. The new run reuses the live page for 50 repeats per start. The host had other work, including compilation during part of the earlier test. Tail timings vary with load and the two versions do different work. Use the current results to size a trial, then measure on the actual pod.

### User tab with 1,000 connected workspaces

A separate test connected 1,000 WebSocket clients and one real user tab to a fresh pool. The shared sandbox Chrome also started with the service. The driver saved a distinct heading in every workspace with FULL sync and 16 requests in flight. It checked all saved revisions, read the user tab 30 times, streamed 1,000 drafts, restarted the service and verified every saved source. Both runs used the same cached app. Each column is one run.

| Operation | Source API | Direct file writes |
| --- | ---: | ---: |
| Launch to 1,000 URLs, ms | 1,073.38 | 3,834.06 |
| Save to patch p95, ms | 124.00 | 282.50 |
| Read paired heading p95, ms | 11.85 | 9.67 |
| Save and verify CPU, ms | 420.00 | 560.00 |
| Service with sandbox browser after saves, MiB | 227.70 | 150.10 |
| User browser after saves, MiB | 178.50 | 180.10 |
| Service and both browsers, MiB | 406.20 | 330.20 |
| Including the external driver, MiB | 768.20 | 693.50 |
| Restart to 1,000 reopened workspaces, ms | 1,287.20 | 1,401.55 |

The save timer ends at delivery to a protocol client. The user browser is a separate process tree that would normally run outside the pod. CPU includes the sandbox service and both browsers across the save and verification phase. The Node driver is a separate test cost. If all checks use a connected user tab, `LIVEPAGE_BROWSER_WARM=0` avoids starting the sandbox browser.

The API run still had the initial sandbox page loaded during the save sample. The slower file run had already passed the 15-second initial timeout. This affects the two memory figures. The direct-write test used ordinary file writes. It recorded 85 intermediate revisions. A write can expose temporarily truncated content. Every delivered patch contained the intended new heading. All 2,000 saved edits across the two runs matched after restart. To avoid exposing an intermediate file, write a sibling file and rename it over the original.

### Agent calls

A separate check ran Codex followed by Claude Code against the same service with a small React fixture. Both saw the changed heading in the paired tab, the original heading in the sandbox and the browser version. Codex took 26.61 ms for the paired read and 15.92 ms for the sandbox. Claude Code took 66.88 ms and 482.25 ms. Claude Code setup alone took 2.09 seconds, longer than the 1.5-second page retention time. These are individual tool calls. A pause between agent calls can make a later check slower than the repeated reads in the table.

## Reproduce

Use a disposable app checkout with dependencies installed. Set `APP` to the directory and `HEADING` to the unique literal heading in the source. Run these commands in a release checkout. Leave `LIVEPAGE_BROWSER_WARM`, `LIVEPAGE_WORKERS` and `LIVEPAGE_MAX_WORKSPACES` unset to test the defaults.

```sh
bin="${CARGO_TARGET_DIR:-target}/release/livepage"
"$bin" cache "$APP" --entry src/main.tsx --json
for browser in shell chrome; do
  LIVEPAGE_BROWSER="$browser" node scripts/bench-inspect.mjs \
    "$APP" src/main.tsx "$HEADING" 20 --pool --edit src/pages/HomePage.tsx
done
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs \
  "$APP" src/main.tsx src/pages/HomePage.tsx "$HEADING" 1000 --paired
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs \
  "$APP" src/main.tsx src/pages/HomePage.tsx "$HEADING" 1000 --paired --files
node scripts/bench-clients.mjs
```

For the previous release, use the [earlier commands](browser.md) with 20 starts and warm mode. The [client test](agents.md#installed-client-check) uses a small React fixture and a local Claude Code response fixture. It checks MCP calls and tab selection without timing model inference.

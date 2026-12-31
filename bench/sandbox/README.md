# Compare preview and export inside one sandbox

Use a dedicated Linux sandbox with cgroup v2, Node 24, Chromium and Python 3. Run each test as the same non-root user. Install the application dependencies first. Keep the same CPU, memory, filesystem and network settings for each run. Avoid simultaneous benchmarks in the sandbox.

Give each run an unused output directory outside the project. A run creates private launcher logs and `samples.jsonl`. Keep the logs private. The benchmark uses a fresh browser profile and cleans it up on exit.

## Supply a fixture

Keep the application and fixture outside this repository. Supply a local ES module that exports the project-relative file name, selector, initial label and a function to generate a complete replacement for each edit. For example, a test component can render `<h1>Inbox</h1>` and have a sibling `format.ts` with `export function format(n:number){return "Imported "+n}`. Include that unused helper in the original project before preparing either cache.

```js
export const file='src/App.tsx',selector='h1',label='Inbox';
export function edit(original,kind,n){
  const value=n+(kind==='remove'||kind==='readd'?1000:0);
  const imported=kind==='import'||kind==='readd';
  const text=kind==='text'?'New '+n:(imported?'Imported ':'Count ')+value;
  const child=kind==='text'?text:imported?'{format('+value+')}':"{'Count '+("+value+")}";
  const source=(imported?"import {format} from './format';\n":'')+
    original.replace('>Inbox<','>'+child+'<');
  return {text,source};
}
```

## Run

```sh
# Use the returned path as preview.lp below. Keep each .lp file under its digest.
./livepage cache app --vite --refresh --json
node sandbox.mjs fixture.mjs app result-live ./livepage preview.lp
node sandbox.mjs fixture.mjs private/app result-baseline --vite-sandbox private/server
# Use the new path as prepared.lp. Time preparation separately.
./livepage cache app --build --json
STEPS=prebuilt node sandbox.mjs fixture.mjs app result-prepared ./livepage prepared.lp
STARTS=1 SAMPLES=100 STEPS=preview node sandbox.mjs fixture.mjs app more ./livepage preview.lp
node sandbox-slot.mjs fixture.mjs app editor ./livepage preview.lp
# Run each export against the same service that served its preview.
STEPS=immediate node sandbox.mjs fixture.mjs app direct ./livepage preview.lp
STEPS=immediate node sandbox.mjs fixture.mjs app packed ./livepage prepared.lp
STEPS=idle node sandbox.mjs fixture.mjs app idle ./livepage preview.lp
STEPS=toolbar node sandbox.mjs fixture.mjs app toolbar ./livepage prepared.lp
STEPS=pool node sandbox.mjs fixture.mjs app pool ./livepage prepared.lp
```

The vite-sandbox command requires a separate installed copy of the comparison server with `index.js` and an expendable copy of the application. It starts the proxy in development mode on port 18082 and uses the installed launcher. The proxy may modify the project's configuration. The harness replaces the selected source file and restores its original bytes after editing.

Set `STEPS=preview,edit` for only navigations and edits or `STEPS=build` for ordinary production exports. The default runs all three. For a quick check, set `STARTS=1 SAMPLES=1`. Set `CHROME` to the browser executable if the command is not `chromium`.

## Exports from the visible workspace

Except for `pool`, each sample starts a new service with an empty journal and release directory. `immediate` requests a ZIP as soon as the expected label is visible. `idle` starts the service with `--build`, polls for `buildReady` every 50 ms, downloads the ZIP, saves one text change, checks the result in Chrome and repeats the wait and download. `toolbar` reads the actual link from the viewer and downloads it with an HTTP GET after preparation. `pool` repeats the toolbar test with one service. It closes the previous workspace and creates a new one for each download. The first download uses an empty journal. The other two modes use the authenticated ZIP API. The timer includes the transfer to a Node buffer and excludes validation. Use a fixture whose initial label and edited text are literals in the production JavaScript. The driver verifies the ZIP CRC, index and expected label. Compare the SHA-256 values of the unedited ZIPs before publishing only the numeric samples.

## Interpretation

- The process runs one Chromium instance. The three service starts include server readiness, creating a writable workspace, navigating to the page and checking visible text. The next 20 opens start from a blank tab with the server running. The probe checks exact text, visibility and positive layout width via a private CDP pipe, immediately and once per animation frame. It does not measure scanout.
- The optional editor test uses a same-origin host and the repository's `web/preview.js`. It measures a new slot load to visible application text behind the cover, then removes the cover and waits one frame. It checks the same DOM node and hit-tests the application through both frame boundaries. The final frame must receive a real edit. The test discards the frame between samples. The application needs a visible, clickable target with no overlay.
- The driver writes and syncs the file. It records write acknowledgement, visible text and the time to complete all checks. LivePage also has to report the saved revision. The 20 samples for each operation cover static text, local logic, calls to an imported helper and 20 pairs removing and adding the import. A 65 ms pause separates edits.
- The browser and server stay up for production exports. Each of the 20 first LivePage exports uses the same immutable preview input, a fresh CLI process, empty release directory and new ZIP path. The next 20 processes reuse the last release and destination. The `prebuilt` run requires a separately prepared input containing production output. Record its preparation time separately. It measures first export only. All production tests start from the original application. The comparison uses 20 stock Vite builds followed by an uncompressed ZIP in Python. The driver also records time to the Vite directory alone. Every archive gets an entry and CRC check outside the timed interval.
- Times are milliseconds. Compute p95 by sorting and taking sample `ceil(n*0.95)`, counting from one. Use a range for three starts. `cpuMs` is the change in cgroup CPU time for the operation. `totalMiB` samples cgroup memory including file cache. `anonMiB` samples anonymous memory. Both include the browser, service, runner and other activity in the same cgroup. Samples are taken before, after and every 25 ms during the operation. Short peaks can be missed and concurrent work can distort the results.

## Direct edits in new directories

The import test above uses an existing file. Run `direct.mjs` separately
to exercise filesystem delivery and changes to the module graph. Use a
disposable Vite project with its framework integration, installed dependencies
and a lockfile. For the two package tests install `clsx` and `lodash-es`
before preparing the cache. Keep both unused at startup.

The React entry imports `./base.css` and renders `./Page` with
`createRoot`. The Vue entry imports the same CSS and mounts `./Page.vue`.
Use `src/base.css` with `h1{color:#111}` and one of the following files.

```tsx
// src/Page.tsx
export default function Page(){return <h1>Before</h1>}
```

```vue
<!-- src/Page.vue -->
<template><h1>Before</h1></template>
```

Run from the repository root. Put the result directory and the store on the
same volume for the move test. Use a separate result file for each binary.

```sh
mkdir -p result
run_direct() {
  LIVEPAGE_PROFILE=1 node bench/sandbox/direct.mjs "$bin" "$1" result "$2" "$3" >> result/direct.jsonl
}
run_direct react 50 mkdir,again
run_direct react 5 move
run_direct react 10 text,css,package
run_direct react 5 package
run_direct react 5 uncached
run_direct vue 10 mkdir,again
```

Each command starts a pool and Chrome. Each round opens a new workspace
with only the page and CSS checked out. The driver writes synchronously,
without fsync, a preview hint or a pause between writes. It times the first
write through the expected visible heading and, after a CSS edit, the
computed color. It records the saved revision check separately. A timeout
counts as a failure after 3 seconds. The last step and any failed step
request a Vite build and search the resulting JavaScript for the label.
Build time is outside the edit timer. A failed round stops at its first
failure and the next round starts clean. The driver exits nonzero if any
round fails. Compare failure counts before comparing latency.

`package` imports a dependency in the prepared catalog. `uncached` imports
an installed dependency outside it. Neither test runs a package manager.
For a different dependency set, verify the catalog membership first.
Use `EDITING=1` to start Vite at workspace creation. Compare `open` plus
`visible` for the first edit in each workspace. The `mode` and `confirm`
runs recorded `open`. The earlier runs left this column blank.

## Check a prewarmed browser with 1,000 workspaces

Run from the repository root in a dedicated cgroup v2 sandbox. Use the
[fixture](#supply-a-fixture) and an installed app. Use the same cached Vite
page and separate release binaries for each comparison. The service runs
with one shared Chromium process tree and a fresh store per launch.

```sh
ulimit -Sn 8192
# Use the original 1,000 requests and full Chromium for the baseline.
export LIVEPAGE_BROWSER=chrome BATCH=0
# For the optimized path use the automatic browser selection and one request.
# export LIVEPAGE_BROWSER=auto BATCH=1
node bench/sandbox/warm.mjs fixture.mjs app ./livepage preview.lp > handoff.jsonl
FIRST_SHOT=1 node bench/sandbox/warm.mjs fixture.mjs app ./livepage preview.lp > crop.jsonl
GAP_MS=0 node bench/sandbox/warm.mjs fixture.mjs app ./livepage preview.lp > burst.jsonl
for i in $(seq 1 20); do
  SAMPLES=0 node bench/sandbox/warm.mjs fixture.mjs app ./livepage preview.lp || exit
done > launch.jsonl
```

`startup` runs from process spawn through 1,000 successful admissions and
`inspectorReady` for the first workspace. `initial` then checks its visible
text and bounds. Each of 20 rounds closes that workspace and waits 1,000 ms
by default (`prepare`). `first` includes the replacement workspace request and
the first successful check. Set `FIRST_SHOT=1` to request a PNG crop on that
same call. `inspect.times` contains 100 more live reads per round. `capture`
checks a separate PNG crop. `edit` includes saving the full source file and
verifying the new text and saved revision. Every round keeps 999 other
workspaces open. Include preparation in CPU totals. Memory samples include
the entire sandbox, including Chrome, the driver and filesystem cache.

### Linux admission and first browser check

For [the admission samples](admission.jsonl) run the same commands as
[the previous comparison](#cold-startup-and-durable-edit-comparison) with
both binaries and the same Vite cache. Keep `BATCH=1 LIVEPAGE_BROWSER=auto`.
Use two runs of 20 cold launches (`SAMPLES=0`), 100 replacements
(`GAP_MS=0 SAMPLES=100`) and 20 paused replacements
(`GAP_MS=1000 SAMPLES=20`) per binary. Reverse the order of versions and
workloads for the second pair. Use `LIVEPAGE_PROFILE=1` only for ten
separate cold launches per binary. Keep the server stage times separate
from the HTTP clocks.

The `primed` control runs the same launch loop with `PREWARM_MS=1000`.
Run it twice per version with ten launches per run. The delay starts when
the server prints the connection details. For the request to verified
text, subtract `startup.requestAtMs` from `startup.ms + initial.ms` within
each launch. The unadjusted time includes the full delay. The normal
cold workload has no delay and uses the full sum.

To diagnose a slow first check on Linux, trace `accept4` duration on
the service's HTTP thread in a separate run. Use `strace -T -e accept4`
and check for a long `EAGAIN` after accepting a connection at the end of
the file descriptor table. Read `FDSize` in `/proc/PID/status` to check
table capacity. The process still needs a sufficient open-file limit.

### Cold startup and durable edit comparison

For [the startup samples](startup.jsonl), build one fresh Vite cache per
revision from the same app and lockfile. Run each binary with its matching
scripts and cache. Use the same Chrome Headless Shell in every run. Use
`BATCH=1 LIVEPAGE_BROWSER=auto` for both versions and set the descriptor
limit as above. Use the launch loop above for each set of 20 fresh starts.
Use these two commands for replacement cycles.

```sh
export BATCH=1 LIVEPAGE_BROWSER=auto
GAP_MS=0 SAMPLES=100 node bench/sandbox/warm.mjs fixture.mjs app ./livepage preview.lp > burst.jsonl
GAP_MS=1000 SAMPLES=10 node bench/sandbox/warm.mjs fixture.mjs app ./livepage preview.lp > warm.jsonl
```

Run the first pair with the baseline first. Reverse the order of the
binaries and workloads for the second pair. Use a different output directory
for each run. Pool observations from both runs for nearest-rank p95.
`edit.ackMs` stops at the save response. Subtract it from the same row's
`ms` to measure the remaining live check. The two can overlap browser work.
Compute cold time from `startup.ms + initial.ms` for each launch.

Repeat 10 launches per version with `LIVEPAGE_PROFILE=1` and record stderr
separately. The revised worker prints `chrome-standby` before the first
`chrome-inspect`. Add these two durations per launch for `chrome-warm`,
comparable to the previous worker's first `chrome-inspect`. The second
`chrome-inspect` is `chrome-check`. Server timings have different clocks
from the client phases and can overlap.

To isolate the first save, launch 20 new processes per version with
`BATCH=1 GAP_MS=0 SAMPLES=1 LIVEPAGE_PROFILE=1 LIVEPAGE_BROWSER=auto`.
Use two runs of ten in opposite order. Each `first-save` row contains
the single edit and its `edit-render` time from stderr as `renderMs`.
For the separate one-worker control set `LIVEPAGE_WORKERS=1` on the
revised binary with profiling off. Repeat the 20-launch loop for
`onecore`, then use `SAMPLES=4 GAP_MS=0` for `onehandoff`.

### Earlier browser controls

For [the browser comparison](burst.jsonl), use the same harness for both versions.
`BATCH=1` sends one request for 1,000 distinct IDs and URLs. The default
sends 1,000 requests with up to 16 in flight. `GAP_MS=0` issues the next
request immediately after DELETE returns. The first replacement follows
the initial text check. Later cycles include the 100 reads, crop and edit
of the preceding workspace before DELETE. This tests sequential replacement,
not 1,000 simultaneous inspections. Use the `launch`, `burst` and `warm`
rows for comparisons. Keep the browser and admission controls separate.

| Scenario suffix | Version | Browser | Batch |
| --- | --- | --- | --- |
| none | before | chrome | 0 |
| none | after | auto | 1 |
| `-shell` | before | shell | 0 |
| `-single` | after | auto | 0 |
| `-full` | after | chrome | 1 |

For the older binary's `-shell` control, point `PLAYWRIGHT_BROWSERS_PATH`
to a directory with `chromium_headless_shell-1/chrome-headless-shell-linux64`
linked to the installed Chrome Headless Shell directory. Verify that both
shell runs use the same executable. The driver does not start Playwright.

The `profile` rows come from 10 extra `SAMPLES=0` launches per version
with `LIVEPAGE_PROFILE=1`. Use the normal before and after settings and
capture stderr separately. Each stage is in milliseconds. The two
`chrome-inspect` entries are labeled `chrome-warm` and `chrome-read` in
order. They measure the template warmup and first live DOM check.

For both this and [the earlier data](warm.jsonl), group by `scenario`, `version` and `kind`.
The paired results use `before` and `after`. Keep `verification` separate.
Pool both values of `pair` and use nearest rank on `ms` or on all entries of
`times` for a phase with individual observations. For total launch time,
add `startup.ms` and `initial.ms` for the same pair and sample number first.
The `on-demand` rows come from `scale.mjs` with `SAMPLES=100` at size 1000.

## Scale a shared pool

Use an installed, disposable React or Vue checkout with a deterministic fixture as above.
The fixture must change one visible text node and return its exact rendered text.
Use a separate directory for the results. Give the service enough file descriptors
and workspace slots for the largest pool. Use the same app, cache, Chrome version
and machine for both release binaries. Run from the repository root.

```sh
livepage cache ./app --build --json
# Use the returned path for prepared.lp. Pass absolute paths for both executables.
node bench/sandbox/scale.mjs fixture.mjs app "$BEFORE" prepared.lp > before.jsonl
node bench/sandbox/scale.mjs fixture.mjs app "$AFTER" prepared.lp > after.jsonl
# Optional final arguments select pool sizes.
node bench/sandbox/scale.mjs fixture.mjs app "$AFTER" prepared.lp 10 100 > small.jsonl
```

Each size gets a new service and journal. The default sizes are 1, 10, 100 and 1,000.
Chrome starts on demand so the idle sample covers the service alone. The driver
opens up to 16 workspaces at once, checks preview status, downloads verified ZIPs,
then saves a different edit to every workspace. It measures repeated saves at
fixed concurrency with one writer per active workspace. At 1,000 workspaces the
driver doubles concurrency from 1 to 128. It then launches one Chrome instance,
checks one active page, measures 20 repeated inspections and 20 save-to-visible
edits, and closes all workspaces. Set `SAMPLES=100` to repeat the two warm
Chrome phases 100 times each. The first and last workspace must reopen with
the correct revision and SHA-256 of the entire source file. Use results only after
the driver exits successfully.

Each JSON line describes a phase. For timed phases, `times` holds successful
wall times in ms, `count` counts successes, `ms` is total elapsed wall time and
`cpuMs` is service-tree CPU time. The repeated save test records HTTP 503 times
in `busy` without retrying. All other phases require success. Include rejected
requests in the elapsed time and CPU cost, and exclude them from successful
latency percentiles and completion counts.
The driver includes the local HTTP round trip in latency. ZIP timing includes
reading and hashing the entire response. CPU excludes the Node driver. A null
CPU sample means a closing process tree could not be compared. Memory is sampled
at phase boundaries, using physical footprint on macOS and summed RSS on Linux.
For multiple runs, pool individual times for nearest-rank p95, divide total
operations by total phase seconds for throughput, and use median memory samples.
See [the paired samples](scale.jsonl) and [results](../../PERF.md).

Run `node bench/sandbox/scale-report.mjs` for the checked-in samples. Pass one
or more JSONL files from the **same version** to pool your own runs. For a
side-by-side report, add a separate `variant` field to each version's rows.
Treat timing columns from fewer than 20 samples as individual observations.

For the [separate warm Chrome check](scale-chrome.jsonl), use `SAMPLES=100`
with size `1000`, keep the `inspect` and `visibleSave` rows from each binary, then
run `node bench/sandbox/scale-report.mjs bench/sandbox/scale-chrome.jsonl`.

### Chrome warmup and private projects

Use the [Linux admission procedure](#linux-admission-and-first-browser-check)
and the same 6,681,682-byte Field Notes cache for both builds. In
[warmup.jsonl](warmup.jsonl), `before` is `ef032e8` and `live` is the
revised build. Use `BATCH=1 LIVEPAGE_BROWSER=auto`. Set the open file
limit to 8192. Start a new process and store for each launch.

| Scenario | Runs per build | Settings |
| --- | ---: | --- |
| `cold` | 2 × 20 launches | `SAMPLES=0` |
| `prep` | 2 × 10 launches | `SAMPLES=0 PREWARM_MS=1000` |
| `burst` | 2 × 100 cycles | `SAMPLES=100 GAP_MS=0` |
| `pause` | 2 × 20 cycles | `SAMPLES=20 GAP_MS=1000` |
| `follow` | 4 × 10 cycles | `SAMPLES=10 GAP_MS=1000` |

Pair `startup` and `initial` by version, scenario, round and sample number.
Add their times before computing percentiles. For the prewarmed request
only, subtract `requestAtMs` from that sum. For cycles, exclude `n=0`,
sum each cycle's CPU across all five phases and combine `pause` with
`follow`. Each cycle replaces one workspace while 999 remain open.
Use `inspect.times` for single reads. The crop uses a separate request.

The `profile` rows cover ten additional launches per version with
`LIVEPAGE_PROFILE=1`. Add `chrome-standby` and the first `chrome-inspect`
per observation. `navigation` rows are separate direct CDP checks using
`sandbox-browser.mjs` at 1280 × 720 and the private sandbox page. Measure
from the iframe time origin through the return of `livepageCheck(null)`.
`resources` rows use the same method on six projects. The external entries
contain only initiator type, duration and response end in milliseconds.

[Project samples](real-apps.jsonl) use the project family and position
in the private input list. Keep the inputs, environment and browser data
outside the repository. Install with pnpm and skip install scripts.
Use the frozen lockfile first. On this dataset 21 installations required
lockfile updates in disposable checkouts. Supply the matching esbuild
binary for Expo. Export with `expo export --platform web` or
`taro build --type h5`. Start `livepage preview --dist dist --json`, open
the URL in fresh Chrome and check for nonempty visible body text and
positive dimensions. Capture a viewport PNG through CDP.

For Vite, pass the project's public Supabase URL and anonymous client
key to both cache creation and serving when present. Run
`livepage cache . --vite --refresh`, then `livepage serve . --pool --cache FILE.lp` with
a private store. Use the same cache for both versions where supported.
Verify 1,000 unique URLs, check the first workspace's visible body text
and bounds through the sandbox inspection API, then request a PNG without
a selector. Stop retrying after 4.2 seconds. An outstanding browser call
can finish later. The timers exclude installation and cache creation.

After the screenshot, wait 650 ms and read the page again. Pick a unique
literal in JSX or TSX that appears on the page, preferring headings.
Save the updated file with an appended marker. Require the saved revision
and the visible marker on that revision, with a 2,400 ms expectation wait.
Skip edits without a candidate or after a failed capture. A text match
in source can refer to another instance, so report unverified saves
separately. Never include app text, source paths or screenshots in samples.

### Preview resources and edit timing

[Field Notes measurements](preview-control.jsonl) follow the warmup
procedure above. Use commit `2a79915` for `before`. Use the same cache
file on both versions. We ran the two cold, rapid and paused passes in
opposite order. Use the four workloads above without the extra
`follow` cycles. Each profile row records a separate fresh Chrome run.
For the navigation trace, enable CDP Performance and Page events before
opening the sandbox preview. Add a mutation observer at document start
to record the first appearance of the expected heading. Read
`Performance.getMetrics` after `livepageCheck(null)`. Script and layout
durations are cumulative renderer counters. They can overlap.

[Project measurements](preview-projects.jsonl) use the same private
project list. Select the 20 Vite apps and the previously blank
`expo-web07` export. Run both binaries for each app and reverse their
order on the second pass. Check unique workspace IDs as well as URLs.
The text check must return the sandbox session and the expected current
and saved revisions. Prefer a JSX literal with just one match among
visible candidates, then headings, standalone lines and longer text.
For Expo Web use a 1280 × 720 viewport and keep checking for visible
body text for up to 15 seconds. The static export has no workspace pool.
Do not compare that longer wait to the earlier pass rate.

Use `kind=project` for the paired comparisons. The `resource` rows use
direct CDP in separate processes. They sample the iframe at the end
of the warmup check, before any retries for visible text. Each network
entry gives the initiator and response end relative to navigation.
The `export-trace` row records the Expo export and adds the request
start before each response end. These traces exclude network addresses.

## Check an unpacked release

Use Node 24 and a Chrome executable. Run the check in a sandbox that can reach the app's usual services. In this example the app should display “Inbox” on both screens. Use a new output directory and a ZIP you built.

```sh
bin="$CARGO_TARGET_DIR/release/livepage"
"$bin" build ./shop --vite --zip "$PWD/shop.zip"
unzip -q shop.zip -d unpacked
CHROME=/usr/bin/chromium node bench/sandbox/export.mjs "$bin" unpacked Inbox
```

The command starts a static server and a new Chrome profile. It checks for text in the viewport, waits 1.2 seconds, and checks again. The optional last argument requires a matching string in the rendered body. The check tries Tab and a wheel scroll, then reloads at mobile width. It verifies both PNG sizes. It prints counts and timings without page text, screenshots or URLs.

A missing screen, bad PNG, uncaught exception, failed local request or broken local image fails the run. Inspect `errors` and `externalFailures` separately. A console message or an external request failure can be significant even when the page renders. `focused` and `scrolled` describe what happened. Pages need not have a focusable control or scrollable document. This checks the landing page. Add a test for each required user action and authenticated route.

For a paired run, import `inspectExport(binary, directory, expectedText)`. The returned `result` is the same report. Keep the two strings in `text` private when comparing the desktop and mobile output across builds. Use the same Chrome version and alternate run order.

### Check an interaction

Pass a local callback as the fourth argument to `inspectExport`. It runs after mobile reload. Use a disposable profile, select a safe action, and return `true` only after checking the outcome. For example, a test can open a menu and verify its expanded state.

```js
import {inspectExport} from './bench/sandbox/export.mjs';
const {result}=await inspectExport(bin,dir,'Inbox',async({cdp,evaluate})=>{
  const selector='button[aria-label="Menu"]';
  const point=await evaluate(`(()=>{
    const el=document.querySelector('${selector}');
    if(!el||el.getAttribute('aria-expanded')!=='false')return null;
    const r=el.getBoundingClientRect();
    return {x:r.x+r.width/2,y:r.y+r.height/2};
  })()`);
  if(!point)return false;
  for(const type of ['mousePressed','mouseReleased'])
    await cdp('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});
  return evaluate(`document.querySelector('${selector}')?.getAttribute('aria-expanded')==='true'`);
});
if(!result.ok)process.exitCode=1;
```

`serverMs` and `chromeMs` measure concurrent work from the start of the check. `firstMs` includes both and ends when the renderer reports visible text. `navigationMs` starts just before navigation. `paintMs` comes from Chrome's first contentful paint entry relative to navigation. It can precede app text or occur after the DOM check. `action.ms` includes all callback work.

### Optional Linux font selection

On Debian sandbox images with `fonts-noto-extra`, first check whether
the app uses condensed Noto faces. If it does, use the system defaults.
Otherwise you can run the same check with a smaller font selection.

```sh
FONTCONFIG_FILE="$PWD/bench/sandbox/fonts.conf" CHROME=/usr/bin/chromium \
  node bench/sandbox/export.mjs "$bin" unpacked Inbox
```

The file includes the system configuration and excludes condensed Noto
variants under the Debian font path. The setting applies only to this
process and its children. Compare screenshots before adopting it. Use
the system defaults when testing a deployment's exact typography.

### Verify app controls in a disposable profile

Use `checkJourney` for a final, offline interaction after the page has loaded.
Choose a control whose effect is visible without a backend. Keep network
access disabled until the profile closes. This example checks that a menu
opens. Adapt the selector and text to the application.

```js
import {inspectExport} from './bench/sandbox/export.mjs';
import {checkJourney} from './bench/sandbox/journey.mjs';

const {result}=await inspectExport(bin,dir,'Inbox',async browser=>{
  const origin=await browser.evaluate('location.origin');
  return (await checkJourney(browser,origin,{
    selector:'button[aria-label="Menu"]',expected:'Preferences'
  })).ok;
});
if(!result.ok)process.exitCode=1;
```

Without a selector, the check tries up to two visible controls, such as a
tab or an empty text field. It skips links, form actions and covered controls.
A missing control leaves the interaction unverified. A successful field
edit only verifies the input. It cannot confirm a backend write.

### Compare downloaded jobs and a cached sandbox

1. Match each source ZIP to the job by digest in private storage. Record
   creation, observed start and completion separately. Use numeric slots
   for public results. Never include download URLs, logs or page text.
2. Rotate the worker, project Vite and LivePage order. Download the same
   archive into a fresh directory for each run. Use the same manifest
   preparation, package manager, registry and package store. Measure
   download, extraction, preparation, install, compile, ZIP and wall time.
   Compare `vite build --base ./` and `livepage build DIR --vite --outDir dist`
   with the same ZIP compressor. Run the worker without publishing.
3. With dependencies installed, measure `livepage cache DIR --vite --build --json`
   separately. For each hit, start a new process with
   `livepage build DIR --cache FILE.lp --zip NEW.zip`. Use a new file path
   for each ZIP. After edits, request a build of the saved revision.
4. Verify CRC and extract each output to a new directory. Serve the output
   alone. Check both viewports, the application root and an effect from the
   changed code. Record exceptions, missing local resources and app
   interactions separately from ZIP creation.

## Build during a preview session

Use an isolated Linux sandbox with cgroup v2. Install the app dependencies and the LivePage runtime dependencies separately. Check `node -p "require.resolve('@babel/parser')"` from the LivePage directory before preparing a React cache. A missing parser can leave a working initial page without edit metadata. Refresh the cache after restoring the dependency.

Use a React app with a visible `#root` and a `src/main.tsx` entry, or a standalone `index.html` with inline scripts and a closing body tag. For a standalone page the harness edits the HTML and adds a module script that imports the helper. Report this switch to a module build separately. Run each command separately. Use the exact cache path from each command. Time cache preparation separately. Keep `TMPDIR` outside the app. The app must be trusted to run its build code.

```sh
export LIVEPAGE_BROWSER_WARM=0 LIVEPAGE_VITE_WARM=0
./livepage cache ./app --vite --outDir ./preview-cache --json
node bench/sandbox/preview-build.mjs ./livepage ./app PREVIEW.lp auto
node bench/sandbox/preview-build.mjs ./livepage ./app PREVIEW.lp instant
node bench/sandbox/preview-build.mjs ./livepage ./app PREVIEW.lp live
node bench/sandbox/preview-build.mjs ./livepage ./app PREVIEW.lp manual
./livepage cache ./app --vite --build --json
node bench/sandbox/preview-build.mjs ./livepage ./app PRODUCTION.lp instant
node bench/sandbox/preview-build.mjs ./livepage ./app PRODUCTION.lp compare
node bench/sandbox/preview-build.mjs ./livepage ./app - stock
node bench/sandbox/preview-build.mjs ./livepage ./app - instant
```

For a separate React component run, pass the file that declares the default component. Use the same file in both runs.

```sh
node bench/sandbox/preview-build.mjs ./livepage ./app PRODUCTION.lp compare src/App.tsx
node bench/sandbox/preview-build.mjs ./livepage ./app - stock src/App.tsx
node bench/sandbox/export.mjs ./livepage ./extracted-zip --journey
```

The component run keeps the original entry and children. It adds a computed button to each JSX return in the selected function. A new nested TypeScript module supplies the value and click behavior. Check `sameDocument` after the first edit. The state and input assertions run separately in `tests/component-refresh.test.mjs`.

Use `--journey` on an extracted, unmodified app. Chrome checks desktop and mobile layouts, then tries a local interaction in the mobile viewport with networking disabled. It records the control type and verdict. Count missing controls and unchanged screens separately. Follow up with a known safe action before reporting interaction coverage.

A cache creates a private workspace. A dash uses a disposable local checkout with installed dependencies and no LivePage cache. Each run starts Chrome before timing the service. It adds three nested helpers one at a time. Each write changes the entry to use the newest helper. The harness waits for the computed result and a saved revision before the next write.

* `auto` waits up to 10 seconds for `buildReady` before requesting each new ZIP. Check both ready flags.
* `instant` downloads immediately at first view and after the third save.
* `live` starts editing at first view. It skips the initial download.
* `manual` uses the same edits as `live` with background builds off.
* `compare` flushes every helper and importer write. It downloads a ZIP at first view, after edit one, after edit three and again with no edits. It verifies all four archives and clicks the added control in both changed exports. It records navigation milestones after the first download. The largest buffered long task is in ms. A zero means that Chrome reported no long task. Script sizes in KiB come from the inner document. The outer frame can preload these same scripts, so the inner transfer count does not measure all network traffic.
* `stock` runs the same sequence with the project's Vite dev server and a new Vite CLI build for each ZIP. The machine needs Python 3. Stock Vite has no saved revision API. Compare the visible edit time separately from the LivePage confirmation time.

Use `wall` for elapsed time including the readiness check. Use `zip` for request through local file write. Check `phase`, `err` and `bad`. The test compares repeated ZIP bytes, extracts the changed build, opens it on a separate origin and clicks the added control. It blocks external HTTPS and WSS requests. It cannot test authenticated actions or data delivery. CPU is cgroup time in ms. Memory includes Chrome. The harness samples anonymous memory and total cgroup memory every 80 ms. The latter includes reclaimable file cache. Fields starting with `flow` stop at the last ZIP write, before checking the exported sites.

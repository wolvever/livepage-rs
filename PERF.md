# LivePage preview performance

## Component edits and full exports in Miaoda, 31 December 2026

We replayed the same 23 source archives and added 14 real archives.
The original group has 20 React archives, one standalone HTML page and two
Taro H5 exports. The new group adds nine React apps, three Taro H5 exports
and two Expo Web exports. The 30 Vite archives and seven SDK archives use
different workflows. Each group ran in a Miaoda development sandbox with
four CPUs, 8 GiB, Node 24 and Chrome 158 Headless Shell.

**Result.** On the original React components, p95 from the first write
through visible text and a FULL save was 30 ms. The p95 through ZIP download and file write was 58 ms. All 20 component edits kept the browser document.
First visible page missed 100 ms. The added apps exposed two expensive
production builds and one expensive preview fallback.

### Web timings

Median / nearest-rank p95, in ms. Each row has one fresh service and one
fresh Chrome profile per archive. The extra group has nine samples, so its
p95 is the maximum. A dash means the service has no save acknowledgement.
All edit times start before directory creation and both flushed writes.
Saved time includes the visible result. Through ZIP includes both, the
build, transfer and file write. The first ZIP uses the original preview.

| Group | Engine | n | URL | Visible | First ZIP | Edit visible | Edit saved | Edit through ZIP |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original entry | Vite | 21 | 459 / 694 | 2713 / 4029 | 1952 / 2643 | 251 / 321 | — | 1838 / 2557 |
| Original entry | LivePage | 21 | 73 / 84 | 264 / 418 | 13 / 33 | 64 / 101 | 66 / 103 | 74 / 114 |
| Original component | Vite | 20 | 474.5 / 689 | 2669 / 3079 | 1929 / 2402 | 110 / 142 | — | 1696 / 2042 |
| Original component | LivePage | 20 | 73.5 / 90 | 251 / 400 | 11.5 / 35 | 21 / 29 | 22.5 / 30 | 30.5 / 58 |
| Extra entry | Vite | 9 | 509 / 730 | 2794 / 6073 | 1918 / 6533 | 252 / 940 | — | 1892 / 6574 |
| Extra entry | LivePage | 9 | 72 / 96 | 330 / 1058 | 17 / 92 | 68 / 9373 | 74 / 9382 | 86 / 14992 |
| Extra component | Vite | 9 | 483 / 721 | 2898 / 6579 | 2146 / 6890 | 123 / 333 | — | 1759 / 6000 |
| Extra component | LivePage | 9 | 79 / 91 | 335 / 1103 | 12 / 106 | 15 / 9477 | 17 / 9486 | 26 / 15327 |

**LivePage observations strictly below 100 ms**

| Group | URL | Visible | Edit saved | Edit through ZIP |
| --- | ---: | ---: | ---: | ---: |
| Original entry | 20/21 | 0/21 | 19/21 | 19/21 |
| Original component | 20/20 | 0/20 | 20/20 | 20/20 |
| Extra entry | 9/9 | 0/9 | 6/9 | 6/9 |
| Extra component | 9/9 | 0/9 | 8/9 | 6/9 |

### Production reuse and resource cost

The first column of ZIP timings starts after the first edit is visible
and, for LivePage, saved. The third edit includes the full path from
writing a new module through receiving the file. Repeat exports request
the same revision. CPU is cumulative cgroup time in ms. Memory is the
cgroup peak in MiB sampled every 80 ms, including Chrome. Total includes
filesystem cache and kernel memory. The flow ends after the fourth ZIP,
before extraction and independent browser checks.

| Group | Engine | n | First edited ZIP only | Third edit through ZIP | Repeat ZIP | Flow CPU | Anonymous | Total |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Original entry | Vite | 21 | 1559 / 2154 | 1683 / 2187 | 1535 / 2054 | 17932 / 25080 | 1506 / 1856 | 7416 / 8192 |
| Original entry | LivePage | 21 | 8 / 14 | 45 / 68 | 5 / 10 | 788 / 1233 | 603 / 636 | 5782 / 5829 |
| Original component | Vite | 20 | 1593.5 / 1916 | 1642 / 2030 | 1497.5 / 2089 | 16690 / 21451 | 1501.5 / 1809 | 6591 / 7364 |
| Original component | LivePage | 20 | 8 / 35 | 21 / 42 | 6 / 7 | 601 / 1331 | 601.5 / 628 | 5896.5 / 5928 |
| Extra entry | Vite | 9 | 1636 / 5633 | 1803 / 6007 | 1760 / 5526 | 19407 / 57949 | 1483 / 2981 | 7014 / 8192 |
| Extra entry | LivePage | 9 | 13 / 5609 | 47 / 6309 | 6 / 54 | 880 / 47962 | 606 / 2828 | 5880 / 8183 |
| Extra component | Vite | 9 | 1641 / 5667 | 1745 / 5774 | 1689 / 5883 | 18599 / 56509 | 1534 / 2987 | 6622 / 8147 |
| Extra component | LivePage | 9 | 10 / 5841 | 22 / 5647 | 8 / 43 | 639 / 43884 | 581 / 2708 | 5949 / 8143 |

The timer starts after dependency installation, checkout staging and
Chrome launch. LivePage uses a published cache with preview and production
output. Preparation cost 7752 / 8801 ms for the original Web group and
7124 / 13145 ms for the extra group, measured separately. Up to two caches
were prepared concurrently. Vite starts the installed project dev server
and runs its CLI build with a stored ZIP on each request. This compares a
prepared workflow with native commands. It does not measure a cold build
from downloaded source. Native Vite ran first. The sessions ran in
sequence and shared the pod file cache. Cleanup between passes also
changed the cache. Total memory differences cannot be attributed to the
engine alone.

### What still takes time

* For the original entry group, pool launch took 35 / 41 ms.
  The first client request and workspace took 39 / 48 ms.
  URL to visible text took 181 / 345 ms. The frame HTML response
  took 2 / 3 ms and the longest observed browser task took
  67 / 159 ms. Browser work remains the largest part. These
  percentiles are independent. The visible check requires laid-out text
  and rejects common error screens. It does not measure physical display.
* A cached component can reuse its React family when direct state and ref
  declarations match. Changing hook layout, effects or uncertain aliases
  resets the component. Shared exports that depend on the replacement
  require a fallback. A separate browser test checks state, input identity,
  remount and the standalone release. 28/29 component sessions kept the
  same document. This does not by itself prove state preservation.
* The pool collects new helper paths per checkout for up to 60 ms.
  An importer wakes the worker. An idle journal writer commits directly.
  FULL synchronization remains enabled. A kill and reopen test checks both
  files. The largest logged journal sync per original session was
  0.2 / 0.75 ms, with a maximum of 2.71 ms across 41 sessions.
  This sample does not bound future storage latency.
* Vite records a direct JSX component's production dependencies at
  preparation. Rust links eligible edits to the same dependency output.
  54 sessions logged reuse for both edited releases. Standalone HTML
  has a separate path for an appended module importing simple local
  TypeScript functions. It keeps preview and production shells separate.

The workspace accepts 16 MiB of source across at most 4,096 files.
The per-file limit stays at 4 MiB. This lets the larger samples enter
the same workflow without lifting the limit on individual edits.

The two original entries above 100 ms took 114 and 255 ms through ZIP.
Their longest journal syncs took 0.21 and 0.16 ms. The slower entry
restarted the frame and had a 171 ms task. Reducing sync durability
would leave that cost in place. Across all 29 React samples, p95 was
774 ms to first visible text, 89 ms to first visible and saved component
edit and 2,086 ms through ZIP. Native Vite took 3,871 ms, 289 ms to a
visible edit without a journal, and 3,377 ms through ZIP.

### Coverage of larger projects

For the 14 additions we matched each source revision to its app and conversation. The counts
below use distinct nonempty coding agent request IDs in that conversation
through the source timestamp. They approximate coding turns and exclude
other messages. The additional sample covers Web, tools, H5, games,
mini programs and mobile apps. It includes 2, 2, 4, 7, 28, 43, 68, 77,
144, 402, 578, 792, 1,246 and 1,576 requests. This is a selected sample,
not a population estimate. No special cases use app identities.

| Source | Edit | Vite visible | LP visible | Vite edit | LP edit | LP saved | Vite through ZIP | LP through ZIP |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| First HTML module | entry | 1132 | 204 | 168 | 32 | 34 | 951 | 40 |
| 1,246 requests | component | 2840 | 1103 | 123 | 23 | 28 | 2033 | 2086 |
| 1,576 requests | component | 6579 | 774 | 333 | 9477 | 9486 | 6000 | 15327 |

The 1,246-request project uses dynamic imports and a custom production
target. Preview updated in place, but production required Vite. In the
1,576-request project, live raw glob imports matched the new source.
Skipping that expansion would ship stale data. This edit starts a Vite
dev graph and builds production output again. Native Vite already has
the dev graph, so it wins on this edit. Disjoint literal globs can skip
that work. A safe next step is to cache the resolved glob membership
and update just the affected importers and chunks.

### Memory pressure during consecutive builds

Before the fix, the third-edit ZIP request returned HTTP 503 in both
sessions on the largest glob case. A two-second wait alone still failed
in one of those sessions. The 8 GiB pod still stops admitting heavy work
at 7 GiB. Admission resumes below 6.5 GiB after the prior compiler exits.
The service can send an existing matching release under a bounded memory
budget. One ZIP request can wait up to two seconds without holding a
workspace lock. The service checks the saved revision again before
compiling. Both final sessions and 2/2 extra component replays completed.
The cgroup recorded no OOM kills. Sustained pressure can still return
HTTP 503.

### Independent export checks

We read all ZIP entries and checked CRCs. We opened the first and third
edited releases on independent static origins, verified the imported
function, clicked its button and required the computed value to change.
The same-revision download must be byte identical in LivePage.
All 59 final LivePage sessions passed, including 118 edited export
interactions. The 59 repeats were byte identical to their third-edit ZIP.

We also tested unmodified exports without an injected control. Chrome
checked desktop and phone layouts, screenshots, script errors, local
requests and broken images. 36/37 passed both views with default settings.
One history route reloaded with a missing script and stylesheet on both
LivePage and native Vite using relative paths. Rebuilding with
`--base /` for a root deployment passed both views. A client-route host
must serve the entry HTML on reload. This is still a limitation of the
default portable ZIP.

Offline follow-up tests confirmed 36/37 local interactions, including
input, navigation, disclosure and demo controls. The remaining screen
showed login instructions with no actionable controls. Only scrolling
was verified there. These tests do not establish successful login, data
submission or third-party service behavior. External requests were
blocked. Credentials and private source are absent from the results.

### SDK exports

These seven apps used their own installed Taro or Expo toolchain.
The SDK comparison alternated build order. The browser ran after ZIP
extraction. The memory columns are separate phase peaks in MiB. The
timings and CPU are in ms. The cached row requires the same pinned SDK
revision and inputs.

| Path | Build | ZIP | Build CPU | Build total | Browser total |
| --- | ---: | ---: | ---: | ---: | ---: |
| Project SDK | 24901 / 29663 | 64 / 90 | 37430 / 63088 | 8045 / 8192 | 6462 / 6652 |
| LivePage first | 25820 / 30131 | 8 / 16 | 40819 / 60170 | 8016 / 8192 | 6451 / 6630 |
| LivePage cached | 16 / 32 | 3 / 8 | 15 / 32 | 6312 / 6516 | 6462 / 6666 |

All seven cached file trees matched their first LivePage export. Fresh
SDK builds still pay toolchain startup. The first Expo attempts lacked
the pinned esbuild binary because dependency install scripts were off.
The sandbox copies received the matching platform binary. The failed
attempts remain in the data. These checks cover web exports only.

[Web sessions](bench/sandbox/component-edits.csv) ·
[Unmodified exports](bench/sandbox/component-exports.csv) ·
[SDK runs](bench/sandbox/sdk-exports.csv) ·
[Replay instructions](bench/sandbox/README.md#build-during-a-preview-session)

Web slot numbers follow the original archive order. Slots 23 through
36 are new. The CSV uses milliseconds for times and CPU, MiB for
memory, KiB for decoded scripts and bytes for archives. Missing metrics
stay empty on failed sessions. The `pass` column names the run. The
`phase` column identifies the last completed or attempted step.
The main rows pair `stock` with `final`. Earlier builds and isolated
retries remain separate. One Vite run reported three browser exceptions
and passed on replay. Its initial timing stays in the table. For one
component the original benchmark changed an unreachable return. The
corrected run instruments all JSX returns in the chosen function.
Only this corrected pair contributes to that timing row. The test
checks synthetic logic in real projects. It does not cover arbitrary
business changes.

## Smaller preview scripts and independent export checks

We repeated the original 16 React archives from 14 apps in one Miaoda
development sandbox with 4 CPUs, 8 GiB, Node 24 and Chrome 158 Headless
Shell. We added seven real apps and nine small regression apps. No
production source, URLs, credentials or app identifiers are in the data.

### Same 16 archives

The first pass below pairs one fresh session per checkout with each
engine. The values are median / nearest-rank p95. For 16 samples p95 is
the maximum. The prior binary is `4da8eaa`. We also kept an intermediate
run and two more passes of the final code in the
[session data](bench/sandbox/preview-exports.csv). The repeats appear
separately because only the final version ran three times.

| First pass | Project Vite | Prior LivePage | LivePage |
| --- | ---: | ---: | ---: |
| URL ready, ms | 455.5 / 721 | 72.5 / 110 | 69 / 92 |
| Visible in Chrome, ms | 2570.5 / 3779 | 278 / 438 | 253 / 1092 |
| First view to ZIP, ms | 1765.5 / 3459 | 13 / 34 | 13 / 38 |
| First edit visible, ms | 246 / 324 | 65 / 277 | 60.5 / 780 |
| First edit visible and saved, ms | — | 68 / 279 | 64.5 / 782 |
| First edit confirmation to ZIP, ms | 1584.5 / 3129 | 10.5 / 1970 | 8.5 / 25 |
| First edit through ZIP, ms | 1827.5 / 3396 | 81.5 / 2046 | 76 / 791 |
| Third edit confirmation to ZIP, ms | 1550.5 / 3362 | 10.5 / 1107 | 8 / 28 |
| Repeat ZIP, ms | 1639 / 3442 | 7 / 18 | 6 / 23 |
| Initial decoded scripts, KiB | 13185.5 / 19648 | 1208.5 / 2400 | 923.5 / 2114 |
| Flow CPU, ms | 17406.5 / 31844 | 856.5 / 6117 | 826.5 / 2075 |
| Peak anonymous memory, MiB | 1510.5 / 2014 | 605.5 / 1064 | 606.5 / 661 |
| Peak total memory, MiB | 6673 / 7230 | 5636.5 / 6109 | 5971.5 / 6047 |

### Repeating the final build

The next two passes used reverse and forward slot order. Each started
a new service and a fresh Chrome profile per archive. The combined row
contains all 48 sessions. It includes the two slow observations in the
first pass. These are sequential runs across apps, with no concurrent
user load.

| Final build | Visible, ms | Visible and saved, ms | Saved to ZIP, ms | Edit through ZIP, ms |
| --- | ---: | ---: | ---: | ---: |
| First pass | 253 / 1092 | 64.5 / 782 | 8.5 / 25 | 76 / 791 |
| Reverse | 255.5 / 474 | 61 / 253 | 8 / 24 | 70 / 265 |
| Forward | 242 / 397 | 60 / 252 | 7 / 20 | 68 / 263 |
| All 48 | 250.5 / 430 | 61 / 252 | 8 / 20 | 70.5 / 263 |

**Under 100 ms** — 48/48 URLs, 0/48 visible pages, 43/48 saved edits,
48/48 first edited ZIP requests and 41/48 edits through ZIP. All 96
changed exports passed the static browser interaction. Combined flow
CPU was 771 / 1912 ms. Anonymous memory was 593.5 / 642 MiB and total
memory was 5976.5 / 6042 MiB.

**What changed**

* Vite now keeps only the exports used by eligible React entry scripts.
  Rust checks how the code reads each namespace. Live getters retain
  changing values. For simple direct calls the generated code calls the
  method on its original module. A change in calling convention, a dynamic
  key or a namespace that escapes can require the full graph. This uses
  syntax and import relationships only.
* The intermediate run (`partial`) retained whole namespaces for methods.
  The final pass reduced decoded scripts on 15/16 archives. Median paired
  savings were 285 KiB of JS, 300,951 bytes per cache and 292,653 bytes
  per first edited ZIP. The final ZIP was a median 2,211 bytes larger
  than stock. The unchanged file trees matched prior LivePage on 16/16.
  Stock file hashes differed. We check behavior separately.
* Safe comments and inline setup scripts no longer disable immutable URLs.
  A lazy import of the entry resolves to the same version as the initial
  script. A newly loaded document can acknowledge edits after its module
  scripts run, even when an image has stalled.
* In this sandbox installing dependencies left several GiB of file cache.
  Four of the prior 20 React caches lacked the production graph, including
  slots 14 and 15. The same code can rebuild quickly with a complete cache,
  as the earlier benchmark below shows. Admission now discounts a
  conservative share of inactive file pages under pressure. It excludes
  shared, dirty, mapped and writeback pages and uses the raw total if
  counters are missing. See the [Linux cgroup memory counters](https://docs.kernel.org/admin-guide/cgroup-v2.html).
  The final caches linked both changed releases on all 20 React projects.
  Cache preparation happened at different times. The reduction in full
  rebuilds accounts for much of the CPU difference. The total for the
  first 16 flows fell from 24,458 to 14,589 CPU ms. Median total memory
  **rose** by 335 MiB with file cache included.

**Timing and limits**

* Run the [preview and ZIP commands](bench/sandbox/README.md#build-during-a-preview-session)
  with a fresh browser profile. Chrome starts before the clock. Measure
  service start through visible text, three direct writes of a new helper
  and its importer, and four ZIP downloads. The test flushes both files.
  LivePage confirms the saved revision with FULL sync. Vite has no such
  receipt. Each stock ZIP includes a new Vite production build. LivePage
  starts with `cache --vite --build`. Preparing that cache with two
  concurrent builders took 8033 / 15052 ms outside the preview clock.
* The flow ends at the last ZIP write. We sample the entire cgroup,
  including Chrome, at 80 ms intervals. Short peaks can be missed.
  Fields prefixed with `all_` also cover archive validation. The two
  edited ZIPs must work on separate static origins, display the result
  of the new import and change it from 12 to 15 on click. We check CRCs
  and the repeat download. The runner blocks external HTTPS and WSS.
* The first pass includes a 716.34 ms journal sync in slot 7. The watcher
  received helper and importer in separate batches. Slot 13 took 1092 ms
  to show text, despite DOMContentLoaded at 159 ms in the frame. We
  cannot attribute the entire gap to script evaluation. In slot 1 the
  longest observed main-thread tasks were 215 ms on open and 174 ms on
  edit. Reloading a changed bootstrap still runs the application's setup.
  Smaller scripts did not eliminate this work.

### Additional apps

Each of the seven original ZIPs was extracted into a clean directory and
served without the workspace. Chrome checked visible content and captured
screenshots at 1280 × 720 and 390 × 844. All seven passed with zero local
request failures, broken local images, console errors or uncaught exceptions.
External requests failed on six apps with the network restrictions. The
checks do not cover authenticated operations or remote data.

| Slot | App | ZIP bytes | Open, ms | Saved edit, ms | Edited ZIP, ms |
| --- | --- | ---: | ---: | ---: | ---: |
| 16 | React | 786084 | 483 | 64 | 8 |
| 17 | React | 629564 | 238 | 59 | 7 |
| 18 | Standalone HTML | 218568 | 192 | 1178 | 1037 |
| 19 | React with rolldown-vite | 1342252 | 342 | 83 | 10 |
| 20 | React | 984097 | 216 | 56 | 8 |
| 21 | Taro H5 | 1485733 | — | — | — |
| 22 | Taro H5 | 1107773 | — | — | — |

* Slots 16–20 use the same preview workflow. Slot 18 still had an unused
  starter TSX file. The old test waited for a React root. After fixing
  that check, the old service rejected the HTML checkout with HTTP 400.
  LivePage now keeps an inline HTML app editable. On the original export,
  clicking through to the demo filled seven table rows. Introducing the
  first TypeScript module still started Vite. Stock Vite showed the
  change in 181 ms and took 807 ms to build and package it.
* The project-local dev server in slot 19 failed with
  `$RefreshSig$ is not defined`. Its separate Vite production build
  passed both viewport checks. The CSV retains the failed preview.
* For slots 21 and 22 we built H5 with the installed Taro SDK, then
  packaged its output with `build --dist`. These are export-only checks.
  Full SDK builds took 29.3 and 25.3 seconds. The first staging pass
  omitted public `TARO_APP_*` settings and both apps showed a blank page.
  Restoring those settings fixed the copies. Regression tests also caught
  the template copier losing these keys and the pinned SDK cache ignoring
  changes to process values. Neither private variables nor raw dotenv
  files belong in a shared source cache.
* [Nine regression apps](tests/export-matrix.test.mjs) cover standalone
  HTML, four React apps and four Vue apps. The 36 browser checks use the
  original ZIP, edited preview, edited ZIP and a separate Vite build.
  They verify prices, CSS, lazy images, hash routes, scoped styles, async
  components, JSON and glob imports. Each case rejects stale revisions.
  Run `node --test tests/export-matrix.test.mjs` after a release build.

## First production ZIP after changing an import

The earlier 1.6 s was a full production compile. The cache contained the
unchanged release. Its files could not supply bindings to a new importer.
We reproduced this by asking for a ZIP immediately after the first edit.
The earlier three-edit measurement below timed a different request.

### Paired runs

One private Miaoda development sandbox, 4 CPUs, 8 GiB, Node 24 and
Chrome 158 Headless Shell. We used the same 16 React source archives
from 14 apps. They have project-local Vite 8.2, 8.3 or 8.4. We ran one
session per archive per variant in sequence. Numbers show median / p95.
With 16 samples nearest-rank p95 is the maximum. The runs measure
differences across archives. They do not estimate tail latency under
concurrent load. See [all 48 rows](bench/sandbox/production-graph.csv)
and [commands](bench/sandbox/README.md#build-during-a-preview-session).

| Operation | Stock Vite | Prior LivePage | LivePage |
| --- | ---: | ---: | ---: |
| Workspace or Vite URL ready, ms | 445.5 / 726 | 65.5 / 82 | 64 / 91 |
| First visible text in Chrome, ms | 2534 / 3680 | 251.5 / 444 | 252 / 469 |
| First visible text to ZIP, ms | 1749 / 3325 | 13.5 / 37 | 11.5 / 34 |
| First edit visible, ms | 226 / 295 | 58.5 / 246 | 56.5 / 236 |
| First edit visible and saved, ms | — | 61 / 248 | 59.5 / 238 |
| First edit confirmed to ZIP, ms | 1543.5 / 3029 | 1556 / 3125 | 10 / 21 |
| First edit through ZIP, ms | 1771 / 3305 | 1616.5 / 3191 | 70.5 / 250 |
| Third edit confirmed to ZIP, ms | 1569 / 2919 | 741 / 2330 | 10 / 23 |
| Repeat ZIP, ms | 1540.5 / 2862 | 6 / 22 | 6.5 / 14 |
| CPU for first edited ZIP, ms | 2709.5 / 5462 | 2480 / 6651 | 21 / 52 |
| Flow CPU, ms | 16945 / 29421 | 4670 / 11673 | 765.5 / 2040 |
| Flow peak anonymous, MiB | 1496.5 / 2009 | 909 / 1371 | 579 / 631 |
| Flow peak total, MiB | 5194.5 / 5703 | 4573.5 / 5067 | 4540 / 4621 |

* Stock uses the project's Vite dev server. Each export starts a fresh
  Vite CLI build with relative URLs, then writes an uncompressed ZIP.
  It has no saved-revision API. All three variants flush both file writes.
  Both LivePage versions open a new pool and a writable workspace from
  a cache built with `--vite --build`. Prior is the same checkout before
  adding transferable production chunks. Chrome is already running on a
  blank page. Timing starts before the service process starts. Installation,
  preparing the cache and launching Chrome are separate costs.
* Each of three edits creates a new nested TypeScript module and changes
  the React entry to call it. The browser must show the result. LivePage
  must also confirm the exact saved revision. No sleep or readiness poll
  precedes an export. ZIP time includes the request, transfer and local
  file write. Edit through ZIP starts before creating the directory.
* Flow includes startup, three edits and four downloads. CPU is cgroup
  CPU time. Peak memory includes Chrome and all other sandbox processes.
  The 80 ms sampler can miss short peaks. Total includes reclaimable page
  cache left by earlier runs. Anonymous memory better shows the cost of
  keeping compiler processes alive. The CSV also gives totals through
  archive checks and browser interactions.

### What changed and what it costs

[Vite can watch builds](https://vite.dev/guide/build.html#rebuild-on-files-changes).
[Rolldown's incremental option](https://rolldown.rs/reference/InputOptions.experimental#incrementalbuild)
requires a watcher. In a small local Vite 8 probe we still saw transforms
of unchanged modules on an entry edit. A warm worker also has no graph
to start with when a different process prepared the cache.

For eligible React apps, `cache --vite --build` now keeps the original
Vite release and runs a second production pass. That pass captures the
entry's static imports as live bindings and its referenced public environment
values. Other chunks can import the entry, so the graph keeps Vite's chunk
paths. Rust compiles the replacement entry and private helpers for preview.
Export links that code to the production graph and writes a new entry and
HTML. It does not ship the preview runtime. A separate test with Node absent
at export checks live bindings, a lazy import, production environment,
helper-only changes and CSS in Chrome.

* All 32 changed exports took that path. All 48 sessions passed ZIP checks
  and both browser actions. We opened each changed ZIP on its own origin
  and clicked the new button to change its computed result from 12 to 15.
  Repeated LivePage downloads matched byte for byte. The original file
  trees matched prior LivePage on 16/16. None had identical hashes to
  stock. In a spot check an entry chunk and its HTML reference differed.
  HTTPS and WSS were blocked. This does not validate private APIs or every
  existing feature.
* First edited ZIP p95 fell from 3125 to 21 ms. Median flow CPU fell 83.6%,
  peak anonymous memory 36.3% and total memory 0.7%. A ZIP in this test
  is a full standalone site. Keeping module namespaces can retain more
  code. The paired median increase in the first edited ZIP was 295,064 bytes.
* Rebuilding a cache with preview and production outputs took 6797 / 11739
  ms, 13308.5 / 22646 CPU ms and 1457.5 / 1817 MiB peak anonymous memory.
  The builder sampled at 40 ms intervals. The paired median increase in
  cache size was 646,607 bytes. These costs belong on a shared builder.
  A one-off checkout still pays for compilation. Refresh caches after
  upgrading. Older formats do not include the production graph.
* This is incremental for one changed React bootstrap and eligible local
  functions. Changing a package import, replacing existing dependencies,
  editing styles, adding new environment keys or changing the public base
  can require a full Vite build. No app identifiers or source fingerprints
  select the fast path.

### Remaining time in Chrome

All 16 initial edited ZIP requests took under 100 ms, as did 15/16 saved
edits and 14/16 complete edit-to-ZIP operations. No first view met the
target. First-view p95 increased from 444 to 469 ms in these runs.
The new static preload hints did not establish a first-view improvement.
A ready URL at 91 ms p95 does not mean a visible page.

The slowest session (slot 1) had a URL at 46 ms. Relative to top-level
navigation the inner document finished receiving bytes at 17 ms, became
interactive at 90 ms and completed DOMContentLoaded at 355 ms. It loaded
nine scripts with 1325 KiB of decoded content. The first edit also took
238 ms through confirmation. Changing the application bootstrap reloads
the inner document so mount effects run only once per document. Reducing
module evaluation and React mount work remains the largest opportunity
in this case. Navigation timing alone cannot separate these costs.

## Preview, edit and download in the same sandbox

We ran the tests in one private Miaoda development sandbox with 4 CPUs and 8 GiB.
We used 16 React archives from 14 apps, Linux, Node 24 and Chromium
158 Headless Shell. Sessions ran in sequence. Numbers are median / p95
in ms unless marked. A row has one run per archive, so nearest-rank p95
is the maximum. This measures variation across apps on one pod.
See the [samples](bench/sandbox/preview-build.csv) and
[commands](bench/sandbox/README.md#build-during-a-preview-session).

### What the user waits for

| Session | First view | View to ZIP | First edit visible + saved | Last save to ZIP | Repeat ZIP | CPU ms | Peak anon MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Earlier build, wait for ready | 294 / 602 | 2609 / 4327 | 74 / 274 | 2342 / 4382 | 7 / 23 | 6706 / 14524 | 807 / 1067 |
| Reuse compiler, wait for ready | 298 / 490 | 1850 / 3177 | 72 / 252 | 1086 / 2499 | 5 / 18 | 5246 / 10772 | 910 / 1357 |
| Download at first view and last save | 292 / 460 | 1689 / 3272 | 82 / 319 | 774 / 2291 | 6 / 29 | 5131 / 10703 | 902 / 1353 |
| Include production files in the cache, download immediately | 291 / 438 | 13 / 50 | 76 / 272 | 1626 / 3245 | 6 / 28 | 3526 / 6716 | 808 / 1121 |
| Edit at first view, download only after edits | 295 / 563 | — | 75 / 250 | 1676 / 3078 | 8 / 38 | 3572 / 6662 | 822 / 1112 |
| Same edits with background builds off | 293 / 437 | — | 78 / 249 | 1758 / 3404 | 8 / 36 | 3720 / 7103 | 816 / 1109 |
| Installed checkout, download immediately | 2758 / 3770 | 1774 / 3347 | 255 / 319 | 842 / 2417 | 7 / 19 | 12414 / 20593 | 1632 / 2179 |

The first six rows open a new pool and a private editable workspace.
They start with a compiled preview. Only row four has production files
in that cache. Preparing a preview took 4399 / 11446 ms. Adding production
files to it took another 1644 / 3080 ms. The final row starts a fresh
checkout with dependencies installed. No row includes installation,
cache preparation, Chrome launch, an upload or a remote job queue.

All 64 pool sessions with the 250 ms delay passed the browser and ZIP
checks. Each confirmed all three saved edits.

After `buildReady: true`, the user can download in
**7 / 22 ms** on the first revision and **4 / 27 ms** after edits.
Those times start at the ZIP request and include the local write.
Row two includes the earlier wait as well. We polled every 20 ms for up to
10 seconds. All 32 readiness checks in that row succeeded. A direct
request skips the quiet period and joins an active build for the same
revision. The API checks the supplied base revision. A pinned cache
export always selects the original files.

* Waiting for the release took less time on all 16 archives. Median
  first export fell 29%, and the export after three edits fell 54%.
  Total CPU fell 22%. Retaining a worker for up to five idle seconds
  raised median peak anonymous memory by 103 MiB and p95 by 290 MiB.
  A separate production worker lets the preview continue to respond.
* A stored production release saves a compiler start only for that
  revision. After three edits the first real compile still cost 1626 ms
  at the median. In row three a compiler had already run. It could
  reuse the private checkout and Vite config, reducing the median to
  774 ms. Vite may still link the entire graph. The preview and
  production file formats differ.
* If editing starts immediately, there may be no time to prepare a
  useful release. Starting a production compile on the first receipt
  and waiting 100 ms after later receipts cost 6394 / 13288 CPU ms and
  1088 / 1595 MiB. In one trace the initial and final compiles each
  took over 2100 ms. Three save steps took 0.66, 15.87 and 0.59 ms.
  Waiting 250 ms before speculative work reduced CPU in every pair.
  This policy performed close to manual builds on this workload.
  The first edit appeared in 70 / 247 ms and later edits in 42 / 215 ms.
  The 100 ms p95 goal remains open.

### First preview without a template

The dev server can acknowledge a change while the browser is still
reloading its entry. With an immediate first compile and a 100 ms delay
after edits, last save to ZIP took 1616 / 8264 ms. In a four-archive
trial, even 250 ms allowed concurrent obsolete builds. On slot 2, three
compiles ran and the repeated download returned HTTP 503. The trace
does not establish why the request was refused. The current policy
keeps 750 ms after edits on a Vite development server. Explicit downloads
start immediately. In the same slot, two compiles ran, the last export
fell from 4538 to 2417 ms and the repeat succeeded in 19 ms.

On the final 16 installed checkouts each trace showed two production
compiles, one per requested revision. The first private source copy took
6.05 / 19.43 ms and its compile took 1246.84 / 2941.96 ms.
Applying changed inputs took 2.12 / 5.11 ms. The next compile still
took 823.86 / 2339.00 ms. Disk writes alone cannot explain the wait.
All 48 edits were visible and saved. All 16 edited releases passed the
browser check. These runs include profiling. They use a fresh service and
cache directory for every run. Dependency files and the OS cache can be
warm.

### Checks and limits

The clock starts at service launch with a new running browser profile.
Require visible text in the app root, reject common error screens and
check runtime exceptions and local HTTP errors. Write a new nested TS
helper and change its importer without a sleep. Check its computed
value in the viewport and confirm the saved revision before the next
write. Repeat three times. Compare repeated ZIPs byte for byte, check
CRC, extract the edited ZIP and serve it on a separate origin. Click
the added control and check that the new function changes its result.
This exercises shipped JS and import resolution. It does not test a
login or an app's backend. CPU covers the pod including Chrome, the
service, edits, downloads and the export check. Sample anonymous memory
every 80 ms. File cache is excluded. Short peaks may be missed.

The CSV uses `old-auto` for the prior checkout, `new-*` for the immediate
background experiment and `quiet-*` for the 250 ms pool policy.
`new-manual` is the no-background control. `compiled` adds production
files. `fresh-instant` and `local-instant` are the initial and intermediate
local trials. `direct-instant` uses the final Vite dev delay. CPU,
visible, confirm, wait, wall and ZIP duration fields are ms. The same pod
ran the groups in sequence, so host load and the filesystem cache can
vary. Trace fields list event times in ms in execution order, separated
by a vertical bar. The 16-archive pool runs preceded safeguards for configs
that enumerate files and explicit exports that borrow an idle compiler.
After both changes, we repeated the live and ready paths with fresh caches
on three archives across Vite 8.2, 8.3 and 8.4. All six checks passed
(`final-live`, `final-auto`). Avoid reusing the builder for project code
that depends on mutable state outside the source graph. Set
`LIVEPAGE_BUILD_REUSE=0` for such projects.

## Downloaded builds and first visible React pages

This run compares 16 private React archives from 14 apps on one Miaoda
development sandbox with 4 CPUs, 8 GiB, Linux, Node 24 and Chrome 158.
The projects use React 18.3.1 and Vite 8.2 to 8.4. See the anonymous
[preview samples](bench/sandbox/react-preview.csv),
[build jobs](bench/sandbox/react-jobs.csv) and
[cache samples](bench/sandbox/react-cache.csv).
Each cell gives median / nearest-rank p95. With 8 or 16 single samples,
p95 is the slowest archive. These samples do not measure throughput.

### A build request with no prepared source

Eight successful Job Manager records matched the downloaded archives by
digest. The recorded time from creation to completion was 10,930 / 13,804 ms.
The interval to observed start was 4,854 / 6,296 ms. Polling affects both
timestamps. Treat them as service observations, not a precise queue timer.

In the sandbox, rotate the real build worker, project Vite and LivePage.
Each replay downloads and verifies the source again, extracts to a new
directory, applies the same manifest and lock migration and runs pnpm in a
fresh checkout. The pnpm package store is warm. No installed tree, preview,
production result or LivePage cache is supplied. Use a relative base, skip
install scripts and publish nothing. Use identical ZIP compression for
all three. The worker applies its own web settings. The two CLI runs use
the app's Vite configuration. Only their compiler comparison is like for like.

| Replay, ms | Download | Extract | Prepare | Install | Compile | ZIP | Wall |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Worker | 114 / 157 | 89 / 114 | 266 / 318 | 2591 / 4600 | 1778 / 2035 | 35 / 56 | 5218 / 6730 |
| Project Vite | 100 / 158 | 114 / 114 | 281 / 290 | 2443 / 4427 | 1645 / 2157 | 41 / 73 | 5096 / 6555 |
| LivePage | 112 / 160 | 114 / 114 | 286 / 297 | 2614 / 4509 | 1544 / 1836 | 38 / 63 | 5086 / 6595 |

Wall time includes process launch and verification. Extraction includes
subprocess polling in intervals of up to 50 ms. Do not add column medians.
Compile plus ZIP took 1580 / 1895 ms for LivePage and 1680 / 2216 ms for
project Vite. The compiler saved time on five of eight archives. The
10 ms difference in total medians is too small to establish a service
speedup. Total p95 was 40 ms higher. Dependency setup is the largest cost.
This run did not create production jobs or include queue, upload or delivery.

All 24 ZIPs passed CRC and independent Chrome checks at 1280×720 and
390×844. The two archives with a safe input accepted text on all three
paths. Six had no safe offline control. No account or backend was tested.

### Preview, edit and export in a sandbox

| Mode | Visible ms | First import ms | Later imports ms | Edited ZIP ms | CPU ms | Peak anonymous MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Project Vite | 2818 / 4390 | 246 / 360 | 137 / 237 | 1935 / 3923 | 10356 / 16386 | 1148 / 1347 |
| LivePage without template | 2660 / 3866 | 194 / 243 | 141 / 176 | 1672 / 3164 | 10624 / 16019 | 1494 / 2122 |
| LivePage prepared pool | 274 / 480 | 62 / 232 | 34 / 201 | 1644 / 3014 | 3712 / 6802 | 817 / 1098 |

Use a fresh process and a running Chrome with a new profile. Start at
process spawn and wait for the real app root in the viewport. Exclude
dependency installation, cache preparation and Chrome launch. For the
prepared row, include creation of a pool and a private workspace from an
exact cache. Each edit creates a nested directory, writes a TS helper and
immediately imports it from the entry. Wait for its computed value. Check
the saved revision separately. The export timer includes production
compilation and a stored ZIP after edit three. Each export runs on a new
origin. Test the changed function again after extraction. CPU includes
Chrome, all three edits, export and both viewport checks. Sample pod
anonymous memory every 60 ms. This excludes file cache and can miss peaks.

All 96 LivePage edits reached a saved revision. Visible plus saved for
the first edit took 234 / 287 ms without a template and 65 / 235 ms in the pool.
The prepared first edit transferred 4 / 14 KiB. All 48 edited ZIPs
showed the changed function on both screens. In the Vite run for slot 2,
Chrome reported three exceptions after the build timer started. The
measurement cannot locate the errors in the old page or the exported
page. Count that run as a failure. The table keeps it. Three independent
reruns had no exceptions. Six of 16 apps in each mode showed a control
change in an offline interaction.
The other ten had no eligible control. A passing load does not establish
backend correctness.

The template-free median improved by 5.6% against project Vite, with
higher median CPU time and peak anonymous memory. The dev graph stays
active while the production compiler runs. Preparing the exact page saves more CPU. Neither
path meets 100 ms p95 for visible startup or the first saved edit.

### What changed

- In a cold trace, discovery took 4 ms and the private tree took 7 ms.
  Vite import took 109 ms, server creation 317 ms including 282 ms of
  configuration, and the initial module walk took 1056 ms. Browser,
  transforms and dependency optimization overlap. Faster copying alone
  cannot remove that delay.
- Keep large optimized dependency maps available to debuggers without
  sending them inline. First-view transfer fell from 16866 to 5884 KiB.
  On sufficiently large pods, overlap the standard Tailwind 3 and
  Autoprefixer pipeline with Vite 8 development. A three-project trial
  saved about 240 ms per first view and used more CPU. Production
  CSS was identical across eight trials, but a second worker usually
  increased build time. Production keeps the normal pipeline.
- Keep one stable Vite root per checkout or compatible shared installation.
  Serialize use by exclusive directory creation. Fall back to a private
  directory on conflict. Reuse compiler bytecode between preview and build.
  Configuration, environment and optimizer compatibility still matter.
  In three repeat checkouts with managed packages and optimized
  dependencies, first view took 1532–1727 ms without a prepared page.
  This is a small warm sample. It excludes production export.
- A self-accepting React entry without exports ran twice during refresh.
  A second save landed during navigation and the browser kept stale code.
  The trace reproduced this on three of three runs. A single reload for
  that entry passed three more runs with nine edits and three exports.
  Explicit HMR and component exports keep their normal update path.
- Prepared entries preserve immutable module URLs. Changes can reuse
  compiled code and styles while remounting the entry. Keep live import
  bindings. A compatible Vite 8.4 production graph can accept a small set
  of new JS or TS helpers. Changes with possible file discovery, shadowed
  imports or custom transforms can still require a clean build. Reuse
  unchanged public ZIP entries when their order and the memory budget
  allow it. None of these steps makes a development bundle deployable.

### What the cache costs

With dependencies installed, preparing the preview and production
release together took 5584 / 9653 ms. In a separate two-step run, preview
preparation took 3890 / 6354 ms and adding production output took
1524 / 3131 ms. A matching release exported to a new path in
15 / 32 ms. A second process and another new path took 13 / 30 ms.
The eight job archives alone took 15 / 16 ms on a hit. These values
exclude preparation, installation and download. The ZIP uses stored
entries. After a code change, the production output must reflect that
revision. Without speculative builds the edited pool export took
1644 / 3014 ms. All 16 unchanged ZIPs passed both viewport checks.

Nine stale lockfiles needed private resolution. Eight archives reused a
managed install. The original locks stayed unchanged. Use
[the cache commands](docs/cli.md#reuse-dependencies-across-separate-checkouts)
to prepare a frequently reused starter. Reserve the production step for
revisions likely to be exported. For jobs with little source reuse, measure
the install policy before attributing wall time to the compiler.

## Real React source archives in a Miaoda sandbox

This run used 16 private source archives from 14 apps, React 18.3.1 and
project Vite 8.2–8.4. It used one sandbox with 4 CPUs, 8 GiB of RAM, Node 24
and Chrome 158. The [per-archive measurements](bench/sandbox/react-sources.csv)
use numeric slots. They contain no source, project identifiers or URLs.

Each cell shows median / nearest-rank p95. With one run per archive per
mode, p95 is the slowest archive for startup, first edit and ZIP. Later edits
have 32 samples per mode. These are differences between apps, not a load test.

| Mode | Visible ms | First import ms | Later imports ms | Edited ZIP ms | CPU seconds | Peak anonymous MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Project Vite | 2695 / 3969 | 241 / 341 | 137 / 243 | 1684 / 3386 | 9.44 / 14.75 | 1169 / 1345 |
| LivePage without a template | 3012 / 4189 | 180 / 270 | 130 / 183 | 1633 / 3333 | 10.49 / 15.42 | 1505 / 2029 |
| LivePage with 8 of 16 prepared, modeled | 1310 / 4189 | 121 / 270 | 86 / 183 | 1648 / 3333 | 6.58 / 15.42 | 1083 / 2029 |
| LivePage with all 16 prepared | 266 / 447 | 117 / 232 | 47 / 209 | 1677 / 3125 | 4.17 / 7.37 | 867 / 1190 |

- Start the clock with the service process. Stop when the app root has
  visible content in a fresh Chrome profile. Chrome is already running.
  The prepared case includes a new pool and workspace from the exact source
  cache. Sharing the React framework alone does not give a page cache hit.
  The mixed row uses prepared timings for the eight archives that reused
  dependency installations and cold timings for the rest. It combines
  measured samples. A dependency hit alone does not prepare an app.
- Exclude installation and cache preparation. The initial install plus
  preparation took 5.38 s median. Nine locks needed a private resolution.
  All original locks stayed byte-identical. With dependencies ready, a full
  cache refresh took 4.27 s median. Prepare once when reuse is likely.
- For each edit create a new nested directory, write a TypeScript helper
  and import it from the React entry without a delay. Verify the computed
  result in the viewport. All 96 LivePage edits also reached their saved
  revision. First visible **and** saved took 224 / 312 ms cold and 120 / 234 ms
  prepared. A prepared entry can reuse Vite's static imports and remount
  the preview frame. Custom transforms or changes in import order can still
  require Vite. The first prepared edit is still 2.5 times the later median.
- Build after the third edit. Project Vite uses its own CLI and a stored
  ZIP. LivePage requests a production ZIP for the saved revision. Check CRC,
  extract to a new directory, serve on an independent origin, and check the
  root and a button that calls the helper at 1280×720 and 390×844.
  All 48 edited exports passed both sizes in the reported run. One initial
  Vite run raised three DOM exceptions during editing. The table uses a
  successful separate rerun of that archive.
- CPU covers the pod from service launch through the two export checks.
  Peak memory samples the pod's anonymous memory every 60 ms including
  Chrome. This excludes file cache and can miss short peaks. The extra
  app-control checks run after the resource samples.
- Without a prepared page, median service readiness took 580 ms vs 425 ms
  for Vite. Navigation to visible content took 2408 ms vs 2267 ms. The
  private checkout, proxy and Vite module graph still cost time. The
  prepared case took 69 ms to be ready and 197 ms for navigation. Adding
  startup, three visible edits and one ZIP per archive gives medians of
  4.90 s for Vite, 5.08 s cold and 2.19 s prepared. This sum excludes waits.
  The first production build still costs about the same as Vite.

### Exporting unchanged source

[Production checks by archive](bench/sandbox/react-exports.csv) use the
original entry files without the benchmark button. The cache was stored
outside each project. Two independent CLI invocations wrote different ZIP
paths for the same source.

| Unmodified source | First ZIP ms, median / p95 | Repeat ZIP ms, median / p95 |
| --- | ---: | ---: |
| `build DIR --vite --zip FILE` without a local cache reference | 1630 / 3154 | 1642 / 3187 |
| `build DIR --cache PACK --zip FILE` with a matching immutable pack | 1664 / 3133 | 14 / 38 |

Use the pack only to export that exact snapshot. For subsequent edits,
build the live revision or the current directory. A preview cache alone
does not contain production JS. Reuse pays off after the first production
build for the same inputs.

Both sets of 16 original exports passed the desktop and phone viewport
checks, including PNG dimensions, local images, runtime exceptions and
common error screens. Across the original exports, every archive showed at
least one response to typing, navigation, expansion, a tab or another
button. The CSV keeps failed and unavailable control attempts. Three
archives needed an extra offline button check, one needed a second choice.
These checks can detect a blank page, a broken module and common config
errors. A text input accepting characters cannot prove business behavior.
External HTTPS and secure WebSockets were blocked. No remote login, write
or live backend workflow was tested.

The sandbox edits used direct file writes. A subsequent local regression test
also covered a CLI `preview --after` request arriving before helper events.
For prepared React files this request now checks missing static local imports
in the same batch. It does not scan the whole tree. A stale read can retry
once with the same file hash and remaining time. Browser actions never replay.

## Direct writes in a Miaoda Linux sandbox

The old import benchmark referenced a helper already present in the cache.
It did not test directory discovery. In a new test of immediate directory
creation, file write and import, **43 of 50 React workspaces** on
`e95ce0b` never displayed the label within 3 seconds. All 43 reported a
saved revision and then returned HTTP 409 for an unresolved import. A
separate exploratory run failed 36 of 50 times. This race has no fixed rate.

The previous [CLI test helper](tests/cli.test.mjs#L28) fetched the preview
revision between creating the folder and writing its first file. That extra
process gave the OS time to install the watch. The export checks below
exercise built files. They never execute the source watcher. A saved
revision alone proves only that LivePage saved the changes it observed.

The two fixed runs each passed **85 of 85** fresh workspaces, including
165 visible changes and 85 production builds with the expected JavaScript.
The old binary completed 35 of 85 workflows. All runs used the same
4 CPU, 8 GiB development sandbox, Vite 8.4.6, React 18.3.1, Vue 3.5.48,
Node 24.23.0 and Chrome 158. These are small generated apps. This comparison
does not measure the original production app, package installation, ZIP
download, or another server.

[Reproduction](bench/sandbox/README.md#direct-edits-in-new-directories) ·
[All timed samples](bench/sandbox/direct.csv)

The table compares `before` to `confirm`, the final build. The earlier
`after` run preceded a change to batch rename events and report channel
errors. Its React new-file p95 was 17.6 ms, compared with 34.9 ms in the
final run. The two medians were 16.7 and 16.6 ms. The variation in the
tail makes a single timing unreliable.

Each scenario uses one service and browser. Each round starts from an open,
cached page in a new sparse checkout. The timer starts before the first
filesystem write. It ends when Chrome sees the expected text and, where
applicable, computed color. We then check the saved revision. Builds run
after the last step or on failure. The table gives nearest-rank p95 in ms.
A timeout stays in the denominator. A dash means the p95 exceeded the
3,000 ms deadline. Only rounds that reached a step are counted for it.

| Scenario | Passed before → after | Visible p95 before → after | Reloads before → after |
| --- | ---: | ---: | ---: |
| React, create folder, helper and import | 7/50 → 50/50 | — → 34.9 | 0 → 0 |
| React, edit the new helper again | 7/7 → 50/50 | 15.3 → 15.5 | 0 → 0 |
| React, move in a populated tree and import | 0/5 → 5/5 | — → 16.8 | 0 → 0 |
| React, change component output | 10/10 → 10/10 | 19.9 → 61.9 | 0 → 0 |
| Then change plain linked CSS | 10/10 → 10/10 | 568.7 → 31.1 | 10 → 0 |
| Then import a prepared package | 10/10 → 10/10 | 208.3 → 48.8 | 10 → 0 |
| React, prepared package as first edit | 5/5 → 5/5 | 22.8 → 24.0 | 0 → 0 |
| React, installed package outside the catalog | 5/5 → 5/5 | 800.6 → 665.9 | 5 → 5 |
| Vue, create folder, helper and import | 8/10 → 10/10 | — → 703.1 | 8 → 10 |
| Vue, edit the new helper again | 8/8 → 10/10 | 64.8 → 76.6 | 8 → 10 |

A reload counts a changed document time origin on a successful visibility
check. A timeout cannot report that field. For 5 or 10 samples p95 is the
maximum. Compare these small sets as diagnostics only. The mixed React
sequence regressed on the first component change. Its median was nearly
unchanged at 16.4 → 16.6 ms. One 61.9 ms sample raised p95. The cause
is unknown. The final React directory test took 65.5 ms p95 from workspace
request to visible text before editing. This excludes pool and Chrome launch,
cache creation, and the external editor proxy.

- Linux could send a directory event before installing descendant watches.
  LivePage discarded that event. The old React run saw both changed files
  in only 7 first batches. The revised run saw both in all 50. The consumer
  now subscribes before scanning the affected subtree. A separate test
  published a broken import first. Adding only the missing source restored
  preview and build in 5 React and 5 Vue workspaces without a restart.
- In the mixed React sequence, the old CSS step started a Vite server 10
  times. The new step retained the component and started none. Median server
  render time fell from 296.35 to 0.03 ms. Median journal sync was 0.29 and
  0.21 ms. Mean cgroup CPU per CSS step fell from 889 to 9.8 ms. Sampled
  peak anonymous memory fell from 652 to 563 MiB and total memory from
  2,134 to 2,095 MiB. These include Chrome and the runner. Total memory
  includes file cache.
- The 100 ms target still fails on a new dependency outside the prepared
  graph and on this Vue import. Vue started Vite and replaced the document
  in every round. Median server render was 413.4 ms, including 121.9 ms
  importing Vite and 175.5 ms creating the server. Journal sync was 0.26 ms.
  Profile phases overlap. They do not add up to end-to-end time.

### Moving work to startup

The `mode` rows repeat five workspaces per setting on the fixed binary.
Use `EDITING=1` for an eager Vite server. Open starts immediately before
the workspace request with the pool and Chrome already running. Each
total is the median of per-workspace sums. The edit includes the same
visible check as above.

| Median ms | Cached open | First edit | Combined | Eager open | First edit | Combined |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vue, new helper | 35.7 | 635.7 | 671.7 | 628.6 | 66.2 | 695.9 |
| React, uncached import | 36.1 | 66.2 | 102.4 | 53.6 | 95.3 | 146.2 |

The first React import outside the catalog took 667 ms on the cached path.
Later workspaces could reuse the server. Reporting only the median hides
the first transition. Measure graph changes separately from repeated edits
and report the first transition, errors and reloads for each group.

For a production comparison, start both tools with the same cache state
and dependency tree. Include source retrieval and preparation on both
sides of a cold run. Keep first builds, builds after a change and repeated
downloads separate. Measure from the editor through the real preview
proxy. Correlate observed paths, save and render revisions, server startup,
dependency processing, reloads and browser assertions. Check the artifact
from that same revision. Keep failed rounds and their error codes.

## First visible text and user actions in 40 exported apps

**Cold startup still misses 100 ms.** All 40 revised ZIPs passed a
desktop check, a mobile reload and an app-specific action. Across these
projects, fresh Chrome to visible text improved from **2,772 to 827 ms
p95**. None opened within 100 ms. The Vite p95 fell from 3,800 to 426 ms.
The longest wait was still an Expo app loading external resources.

The earlier 301 ms was the rounded **median** for 20 Vite exports in a
different run. The timed path included the Rust static server, a fresh
browser process and profile, navigation, JavaScript execution and a
visible text check. In this run the revised server reported its URL at
7 ms median and Chrome was ready at 81 ms median. These run in parallel.
Navigation to visible text took another 191.5 ms median. Adding these
medians does not give the median of the whole run.

### Paired results

Arrows compare `e3d17f2` with this revision. Each row uses one fresh
Chrome process per app and binary, alternating order within each group.
Times are milliseconds. Percentiles use nearest rank across projects.
In a group of ten the p95 is the slowest project.

| Group | Apps | Fresh p50 | Fresh p95 | Reload p95 | Mean CPU ms | Peak anonymous MiB | Peak total MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Vite | 20 | 283.5 → 269.5 | 3,800 → 426 | 101 → 92 | 2,166 → 2,265 | 600 → 596 | 6,940 → 6,951 |
| Expo Web | 10 | 658 → 636.5 | 2,607 → 11,562 | 791 → 763 | 2,286 → 2,317 | 658 → 625 | 4,576 → 4,558 |
| Taro H5 | 10 | 223.5 → 218 | 345 → 352 | 136 → 81 | 1,503 → 1,434 | 584 → 580 | 4,537 → 4,518 |
| All | 40 | 288 → 283.5 | 2,772 → 827 | 238 → 221 | 2,030 → 2,070 | 658 → 625 | 6,940 → 6,951 |

**Resource cost.** Mean CPU rose 2.0%. One continuously animated game
used 18.35 → 19.58 CPU seconds. This includes rendering during the
observation windows. Peak anonymous memory fell 33 MiB. Total memory
including filesystem cache rose 12 MiB before rounding. The sample
includes Chrome, the server, the test driver and other pod processes.
CPU is cumulative across cores. Sampling at start, end and every 25 ms
can miss short memory peaks.

### Where time went

- **Blocking stylesheets.** Fifteen Vite releases now let the browser
  display fallback text while eligible font stylesheets load. The
  `web01` pair took 7,355 → 426 ms and `web03` took 3,800 → 426 ms.
  A regression test held the remote response open, verified that the
  deployed page showed its text and then verified that the delayed style
  applied. Network variation affects the comparison. The same 20 Vite
  projects previously had a 636 ms p95 in a separate measurement.
- **Application work.** A separate trace began after a new Chrome process
  had rendered two blank frames. No app had loaded. The HTML response
  ended at 5 ms median. Visible text took 152.5 ms median and 639 ms p95
  even with the process ready. Vite layout took 65 ms median. Expo Web
  spent 185 ms median executing scripts. Its largest page loaded 25,505
  KiB of local JavaScript. Chrome's first contentful paint can occur well
  before the app has text. The blank-frame trace used a body text check
  and Chrome performance counters, separate from the main viewport test.
- **External resources.** The unchanged `expo-web07` export took 11,562 ms
  on the revised run. On the follow-up trace Chrome reported first paint
  at 276 ms, the last observed HTTPS resource at 9,889 ms and body text
  at 12,341 ms. `expo-web03` still had a failed external fetch on both
  versions. Neither case was dropped from the results.

### What passed

We extracted each ZIP into an empty directory and served that directory
with `preview --dist`. We checked CRCs and compared extracted files to
archive entries. The SDK exports also matched their deployment trees.
A Vite build ran for each revision. Both versions packaged the same
Expo Web and Taro H5 SDK output. Two Miaoda development pods each had
four CPUs, 8 GiB, Node 24 and Chrome Headless Shell 158. Builds and
installation finished before the timed pairs. Each browser started with a fresh profile and could only
request files in the deployment tree from the static server.

The same Chrome driver checked both versions. It started the server
and browser together, checked viewport text in the renderer, waited
1.2 seconds for each view and verified PNGs at 1280×720 and 390×844.
Fresh time ends when visible DOM text is detected. Chrome's paint
timing is recorded separately. The check includes no artificial delay
before the first text observation. Both versions passed all 40 actions
with zero broken local images, failed local requests or uncaught exceptions.

Each action used Chrome input and a required outcome. Examples include
moving a legal puzzle tile and checking its new position, changing a
password field's visibility, entering text in a draft, opening an editor,
switching a game mode and following a tab to another route. Input to
observed outcome took 38 ms median and 543 ms p95 on the revised run.
32/40 responded within 100 ms. The driver sampled responses every 25 ms.
It did not submit forms, sign in to external accounts, make purchases
or test native binaries. One scenario per app cannot establish coverage
of every screen.

### Optional Linux font selection

We repeated the 40 checks with the same binary and the
[optional Fontconfig file](bench/sandbox/fonts.conf). On this image,
omitting condensed Noto variants reduced the installed faces seen by
Chrome from 2,039 to 921. All 245 primary font families remained available.
All 40 actions passed. Opt in only if the project does not use those
variants. Layout and screenshots can change.

| Same revised ZIPs | Default | Optional |
| --- | ---: | ---: |
| Fresh text, p50 / p95 ms | 283.5 / 827 | 224.5 / 749 |
| Vite fresh text, p50 / p95 ms | 269.5 / 426 | 218 / 390 |
| Mobile reload, p50 / p95 ms | 62 / 221 | 72.5 / 202 |
| Mean CPU ms | 2,070 | 1,913 |
| Peak anonymous / total MiB | 625 / 6,951 | 642 / 6,953 |

This was a separate pass. Network conditions varied, especially for
Expo Web. The optional file has no effect on visitors' browsers.

[Per-app measurements and actions](bench/sandbox/export-actions.jsonl) ·
[How to check an exported app](bench/sandbox/README.md#check-an-unpacked-release).
`previous`, `revised` and `compactFonts` cover complete interaction runs.
`profile` covers only the separate navigation trace. The new ZIPs contained
1,396 files. Keeping two original CSS assets alongside their optimized
versions accounted for most of the 178,191 additional bytes across all ZIPs.

## Production ZIPs from 40 Miaoda apps

All **40 extracted ZIPs** showed text and produced a desktop screenshot,
then did so again after a mobile reload. The previous Taro H5 output
had four missing tab icons on one landing page. The new output had
**zero failed local requests, broken local images or uncaught exceptions**
across the 80 screens. This checks the web exports. It does not establish
that every user flow, external service or native app works.

| Export | Projects | Files checked | Chrome checks | What changed |
| --- | ---: | ---: | ---: | --- |
| React and Vite | 20 | 443 | 40/40 | Four media-heavy apps now use separate assets. The other 16 had identical file names and bytes. |
| Expo Web | 10 | 447 | 20/20 | Every ZIP entry matched the Expo output. A later check found an external HTTP 403 on one app. |
| Taro H5 | 10 | 504 | 20/20 | Eight projects gained 72 missing icon paths. The original files stayed byte-identical. |

### Vite release cost

The previous adapter forced imported images and video into JavaScript
and CSS as Base64. Production now follows the installed Vite defaults
and explicit project settings. The browser can request media separately.
Across the 20 projects, JavaScript plus CSS fell from **84.86 to 24.26 MB**
and the combined ZIPs fell from **136.62 to 121.49 MB**. These totals
use decimal MB. Recreate prepared Vite caches with the new binary.

| Vite metric | Previous | Revised |
| --- | ---: | ---: |
| Build through ZIP, median / p95 ms | 1,623 / 3,966 | 1,505 / 3,344 |
| Mean build CPU ms | 3,182 | 3,048 |
| Peak build memory, anonymous / total MiB | 1,529 / 7,413 | 1,181 / 6,998 |
| Fresh Chrome to text, median / p95 ms | 391 / 7,852 | 301 / 636 |
| Mobile reload to text, median / p95 ms | 66 / 191 | 47 / 94 |
| Mean CPU for both screens, including Chrome, ms | 2,220 | 2,010 |
| Peak memory for both screens, anonymous / total MiB | 761 / 6,866 | 608 / 6,618 |

**External stylesheets made fresh starts highly variable.** On the
largest changed app `freestyle04`, the online time actually rose from
1,568 to 4,423 ms. The table has one pair per app. Its p95 describes the
mix of projects and network conditions. It cannot predict repeatability
for one project.
Fresh startup still exceeds 100 ms.

To separate those effects, we blocked HTTPS in Chrome for both versions
of the four changed apps and ran each pair twice in opposite order.
The blocked requests were stylesheets. All eight pairs still matched
the reference text on both screens. Median first text fell from **382
to 271 ms**, median reload from **162 to 36 ms**, and mean CPU for the
two checks from **1,779 to 1,021 ms**. Peak anonymous memory fell from
761 to 508 MiB and total memory from 6,865 to 6,553 MiB. On `freestyle04`
the script and style payload fell from 45,254 to 701 KiB. Its two starts
took 1,561 and 1,667 ms before, 279 and 329 ms after. This control omits
external styling and measures local processing only.

**Seeking.** We made 40 HTTP range requests per binary against the same
6,061,775-byte MP4. The previous static server sent the entire file on
every seek. The new server returned exactly the requested 65,536 bytes
with HTTP 206 on all 40 requests. Read p95 fell from **10.42 to 0.32 ms**.
Peak server RSS fell from 19,800 to 8,060 KiB. This test used a local
HTTP client. It excludes video decoding and Chrome. The server streams
large responses and the release builder now hashes decoded media in
chunks.

### What the checks covered

- Two Miaoda development pods had four CPUs, 8 GiB, Node 24 and Chrome
  Headless Shell 158 each. We compared `f1a4678` with this change. The
  Vite pod ran builds sequentially, revised then previous, after setup.
  Build time includes CLI startup and ZIP output. Browser order alternated
  by project. Cgroup samples every 25 ms and at boundaries include other
  pod processes. Total memory includes filesystem cache. Mobile packaging
  overlapped SDK work, so we report correctness only for those projects.
- We ran `build --vite --zip` for Vite and `build --target taro-h5`
  for Taro. We used the installed Expo Web exporter with two workers.
  Four Expo installs needed the matching esbuild 0.12.29 Linux executable
  after lifecycle scripts were skipped. We packaged both SDK outputs with
  `build --dist`, checked archive paths and CRCs, and compared every file
  to its deployment directory. Taro restored URLs only from images
  already in the SDK output.
- Each unpacked ZIP ran on its own static origin with a fresh profile
  and no source directory fallback. First text includes starting the
  server and Chrome. We checked text in the viewport and PNG dimensions
  at 1280×720 and 390×844. We compared unique trimmed body lines after
  replacing runs of digits with a marker. References were the previous
  Vite exports or direct SDK output. At 1.2 s after first text, **37/40**
  matched all lines on both views. At 4 s `miniapp08` and `expo-web03`
  matched too. One desktop line varied on `web03` even with identical
  files. Additional four-second probes also showed changing content on
  `miniapp04` and `expo-web06`.
- Tab reached a control on 39 apps. Six documents scrolled. Separate
  clicks changed a tab in `web01`, followed a navigation link in `web09`
  and changed the tab route in `miniapp03`. A regression test loads
  a lazy module and checks the rendered image after a click and reload.
  We did not submit forms, make purchases or test authenticated operations.
- **Remaining dependencies.** A later fetch on `expo-web03` returned
  HTTP 403 on both the unpacked ZIP and the direct Expo output.
  Blocking external requests
  from the start triggered five exceptions in `miniapp03`. The normal
  connected run passed. These apps still require working services.

[Chrome check](bench/sandbox/README.md#check-an-unpacked-release) ·
[Anonymized measurements](bench/sandbox/export-results.jsonl).
Paired arrays list previous then revised values. Text counts list
desktop then mobile. The data contains no source, URLs, page text or images.

## Preview resources and edit timing

**Fresh Chrome still misses 100 ms.** With Field Notes and 1,000
workspaces, launch to verified text took **354.07 ms p95**. With the
app already mounted, the batch and first read took **82.94 ms p95**.
On the supplied Vite apps the largest gains were in the slowest network
loads and WebGL edits. Matched startup p95 fell 60% and visible edit
p95 fell 49%.

Arrows in this section compare `2a79915` with this revision. We used
one Miaoda pod for Field Notes and a second for the supplied projects.
Each pod had four CPUs, 8 GiB, Node 24.23.0 and Chrome Headless Shell
158.0.8127.18. Counts are per binary. Both binaries used the same
prepared inputs with a fresh process, store and Chrome profile per
launch. Times exclude installation and cache creation. Memory includes
Chrome, the driver and the service. Total memory includes filesystem
cache. Samples every 25 ms and at phase boundaries can miss short peaks.

### Field Notes with 1,000 workspaces

| Operation | Samples | p50 ms | p95 ms |
| --- | ---: | ---: | ---: |
| Listening | 40 | 25.70 → 25.94 | 32.35 → 33.28 |
| 1,000 URLs | 40 | 88.59 → 90.14 | 113.51 → 124.47 |
| Fresh process to verified text | 40 | 314.81 → 316.01 | 354.00 → 354.07 |
| First read after readiness | 40 | 2.97 → 3.10 | 3.72 → 4.26 |
| Prewarmed batch to verified text | 20 | 72.81 → 72.44 | 157.20 → 82.94 |
| Rapid replacement | 200 | 45.24 → 59.38 | 70.48 → 88.76 |
| Rapid live read | 20,000 | 0.66 → 0.65 | 1.63 → 1.40 |
| Rapid PNG crop | 200 | 21.79 → 19.92 | 39.41 → 39.53 |
| Rapid FULL save | 200 | 1.65 → 1.67 | 3.67 → 3.21 |
| Rapid save through verified text | 200 | 3.67 → 3.92 | 6.79 → 6.84 |
| Paused replacement | 40 | 4.38 → 4.61 | 10.24 → 18.14 |
| Paused live read | 4,000 | 0.70 → 0.74 | 1.40 → 1.33 |
| Paused PNG crop | 40 | 20.18 → 19.18 | 35.92 → 36.88 |
| Paused FULL save | 40 | 1.73 → 1.71 | 3.70 → 2.91 |
| Paused save through verified text | 40 | 3.61 → 4.07 | 5.41 → 6.15 |

| Workload | Mean CPU ms | Peak anonymous MiB | Peak total MiB |
| --- | ---: | ---: | ---: |
| Fresh launch | 714.19 → 720.79 | 541.51 → 539.07 | 2,763.23 → 2,762.96 |
| Prewarmed launch including preparation | 675.49 → 666.51 | 528.18 → 526.91 | 2,755.64 → 2,753.70 |
| Rapid cycle | 437.37 → 439.22 | 763.07 → 722.90 | 3,004.09 → 2,959.22 |
| Paused cycle | 484.13 → 492.10 | 605.66 → 598.75 | 2,831.22 → 2,824.07 |

**Why warmup took about 211 ms.** Ten extra launches per binary measured
median Chrome launch at 51.27 → 49.17 ms, context creation at
28.16 → 26.06 ms and outer document setup at
16.20 → 14.81 ms. The next call took 224.81 → 227.78 ms.
It waits for the app to mount and checks for a paint opportunity.
These stages overlap service setup and workspace admission.

In ten separate Chrome traces, the last local response arrived at
11.0 ms from iframe navigation. Chrome processed 1,217,187 bytes of
JavaScript. DOMContentLoaded ended at 71.0 ms, the heading appeared
in the DOM at 130.5 ms and the warmup check returned at 226.5 ms.
Median renderer time included 102.5 ms of script execution and
69.0 ms of layout. These counters can overlap. The fastest complete
cold launch took 282.48 ms. The prewarmed request excludes a one-second
wait after listening. Including preparation its p95 was 1,115.54 ms.
Two baseline batches alone took 150 and 193 ms. The prewarmed
medians differed by less than 1 ms, so the p95 change is sensitive
to those two samples.

**Tradeoffs.** With 999 workspaces open, each cycle replaces one
workspace, reads the page 100 times, captures a PNG crop and saves
a text edit with SQLite FULL sync. The paused run waits one second
after closing a workspace. One spare page instead of two saved 40 MiB
of peak anonymous memory during rapid cycles. Replacement p95 rose
18.28 ms. The first immediate replacement in each run still took
197.32 and 188.28 ms. CPU rose 0.4% during rapid cycles and 1.6% after
pauses. Edit and crop p95 also rose slightly on this control.

A saved text change gives the next read up to 2 ms to join the same
Chrome call.
The writer does not wait. Without a matching read the browser still
receives the edit. Readiness refers to the current revision. Reads skip
unused diagnostics and page lists. Every check still queries the DOM.

### Supplied React/Vite projects

We opened 1,000 distinct workspaces for each of the 20 supplied Vite
apps. Each app ran twice per binary, in opposite order. The table uses
matched successful operations. On the old binary, one `web01` run showed
text only on the later check. The new binary showed text on **40/40**
launches with **521.74 ms p95** across all 40. The slowest took 544.24 ms.
None of these fresh starts met 100 ms.

| Operation | Samples | p50 ms | p95 ms |
| --- | ---: | ---: | ---: |
| Fresh launch to visible text | 39 | 268.16 → 247.03 | 1,364.44 → 539.91 |
| Viewport PNG | 40 | 92.53 → 79.48 | 228.63 → 146.08 |
| FULL save | 34 | 3.40 → 3.62 | 5.54 → 4.88 |
| Save through visible marker | 34 | 6.97 → 7.71 | 171.50 → 86.99 |

| Workload | Mean CPU ms | Peak anonymous MiB | Peak total MiB |
| --- | ---: | ---: | ---: |
| Vite launch | 597.06 → 584.68 | 726.08 → 696.81 | 6,334.71 → 6,305.70 |
| Viewport PNG | 104.30 → 104.89 | 617.62 → 620.80 | 6,249.36 → 6,256.14 |
| Save through visible marker | 54.10 → 33.35 | 626.10 → 622.43 | 6,259.31 → 6,267.39 |

- **Network.** The initial cached Vite response defers the standard swap
  font catalog and narrowly matched Google Fonts styles. A sole leading
  import becomes a link before the local rules. The change affects only the
  first preview response. The cache, source and exports stay intact.
  In a separate `web03` trace, local requests finished at 17 → 20 ms. The old CSS request
  finished at 395 ms. With the font still pending, DOMContentLoaded
  finished at 132 ms instead of 431 ms. Neither observation alone
  confirmed visible text. Live network variation was large. In an earlier
  pass the baseline launch p95 reached 8.19 s.
- **Edits.** Both versions saved and displayed 34/34 markers in JSX or
  TSX. Three projects lacked a suitable literal. The new build finished
  all 34 within 96 ms. The two Three.js edits took 171.50 and 189.56 ms
  before, 86.99 and 95.41 ms after. Mean edit CPU fell 38%. The median
  edit took 0.74 ms longer. These are text edits. This run did not time
  dependency or component logic changes.
- **Screenshots.** All 80 PNG requests succeeded. Chrome now skips
  an explicit clip for an exact viewport and allows 16 ms for pending
  fonts. The capture flags a pending stylesheet even before Chrome
  registers its fonts. The flag appeared on 18 → 21 images out of 40.
  The image can show fallback text. 27/40 new captures finished within
  100 ms. The slowest took 415.79 ms on `freestyle02`.
- **Expo Web.** We separately revisited `expo-web07` with a 15 s limit.
  The static export showed text at 2.82 and 12.41 s before, 2.53 and
  12.44 s after. Another trace finished local responses at 42 ms.
  The last of three external font requests finished at 11,006 ms and
  text appeared at 11,206 ms. The static server leaves this app intact.
  This was one export, outside the pool. We did not rerun the other
  19 unchanged static exports.

[Field Notes samples](bench/sandbox/preview-control.jsonl) ·
[Project samples](bench/sandbox/preview-projects.jsonl) ·
[Method](bench/sandbox/README.md#preview-resources-and-edit-timing)

## Chrome warmup and 40 real Miaoda projects

**Fresh startup still missed 100 ms.** With Field Notes and 1,000 workspaces,
process start to verified text fell from **401.41 to 344.97 ms p95** on
the same pod. Launch CPU fell 32%. With the app already mounted in shared
Chrome, the request took **74.95 ms p95**. Across the supplied Vite projects,
median startup improved slightly and p95 got worse. External requests from
CSS delayed some pages by seconds.

### Field Notes control

| Operation | Samples per version | Main `ef032e8` p95, ms | Revised p95, ms |
| --- | ---: | ---: | ---: |
| Process start to listening | 40 | 34.81 | 49.23 |
| Process start to 1,000 URLs | 40 | 118.77 | 120.42 |
| Process start to verified text in fresh Chrome | 40 | 401.41 | **344.97** |
| First live check after readiness | 40 | 5.16 | 3.40 |
| Prewarmed batch request to verified text | 20 | 84.25 | **74.95** |
| Immediate replacement to verified text | 200 | 55.96 | 59.48 |
| Live read during rapid replacements | 20,000 | 1.61 | 1.67 |
| PNG crop during rapid replacements | 200 | 37.10 | 35.69 |
| FULL save response during rapid replacements | 200 | 3.64 | 3.23 |
| FULL save through verified text during rapid replacements | 200 | 6.49 | **5.83** |
| Replacement after a one-second pause | 80 | 15.75 | 36.11 |
| PNG crop after a pause | 80 | 31.82 | 52.54 |
| FULL save through verified text after a pause | 80 | 5.99 | 6.61 |

**Where the previous 211 ms went.** This was a median from the outer
document to app readiness. It included overlapping work on a second page.
In ten profiled launches per version here, this interval took 221.06 →
205.25 ms. Starting Chrome itself took 48.01 → 46.46 ms, creating the
context took 28.91 → 24.93 ms and opening the outer document took
14.62 → 13.84 ms. LivePage reads the cache and opens listeners concurrently.

Ten additional browser traces of the revised page put the last local
response at 10.10 ms, `DOMContentLoaded` completion at 69.85 ms and the
mount and paint check at 218.50 ms, all medians from iframe navigation.
Chrome still processes five JavaScript files with 1,217,187 decoded
bytes. The interval after module evaluation includes React work,
layout and waiting for a paint opportunity. A cached build cannot
supply a running app. The fastest fresh launch took 287.78 ms.
The prewarmed control waits one second after listening before sending
the batch. Including this delay, the revised p95 was 1,135.06 ms.

**Work avoided and tradeoffs.** LivePage sends viewport, network and page
setup together and waits for each reply. It prepares a spare browser page
only after a replacement starts. This removes a second mount at startup
but the very first immediate replacement rose from 38 and 42 ms to
174 and 191 ms. Sustained replacements still use up to two spares.
Removing Chrome's frame limit reduced small crop latency but drove a
continuous animation from 31 to 2,569 callbacks in about 0.57 s. We
kept the frame limit.

| Workload | Mean CPU ms, main → revised | Peak anonymous MiB | Peak total MiB |
| --- | ---: | ---: | ---: |
| Launch to verified text | 1,021.27 → 694.53 | 568.50 → 539.80 | 2,812.31 → 2,773.57 |
| Prewarmed control including preparation | 977.04 → 655.60 | 558.14 → 523.64 | 2,800.32 → 2,759.95 |
| Rapid replacement cycle | 424.75 → 429.17 | 754.27 → 755.11 | 3,009.11 → 3,007.28 |
| Cycle with a pause | 482.88 → 515.98 | 595.86 → 607.63 | 2,833.66 → 2,846.13 |

CPU rose 1% during rapid cycles and 7% during paused cycles. The original
40 paused cycles had a 99.39 ms revised crop p95 and one 216.52 ms edit.
Another 40 in shorter alternating runs measured 32.92 ms crop p95 and
5.71 ms edit p95. The table includes both sets. All 200 revised rapid
edits completed within 73 ms. SQLite still uses FULL sync.

### Supplied project results

We used a second Miaoda pod for all 40 archives. Each version had two
passes in opposite order. Each of the 20 React/Vite apps opened 1,000
workspaces with one shared Chrome. The 10 Expo Web and 10 Taro H5 apps
ran as web exports through `preview --dist` in fresh Chrome. These are
single static sites. They do not test native devices or source edits.

| Matched operation | Pairs | p50 ms, main → revised | p95 ms, main → revised | Mean CPU ms, main → revised |
| --- | ---: | ---: | ---: | ---: |
| Vite pool to visible text | 38 | 302.25 → 291.65 | 1,746.65 → 3,049.06 | 840.67 → 613.91 |
| Vite viewport PNG | 35 | 143.41 → 88.31 | 6,462.75 → 240.90 | 470.55 → 96.77 |
| Vite source save through verified text | 28 | 7.46 → 7.27 | 197.68 → 171.59 | 90.52 → 62.67 |
| Static export to visible text | 38 | 394.12 → 341.38 | 963.63 → 967.44 | 555.18 → 561.68 |
| Static viewport PNG | 40 | 74.76 → 74.52 | 138.59 → 106.32 | 102.84 → 104.63 |

- **Compatibility.** Vite previews with visible text rose from 38/40 to
  40/40. Stock Vite built `web03`. LivePage had skipped React pages in
  a nested `public` directory. Only the root `public` directory is reserved
  for static files now. Static exports showed text in 39/40 → 38/40 runs.
  `expo-web07` had no visible text during both revised checks. A follow-up
  found fonts still loading. A valid PNG alone does not count as visible text.
- **Startup.** The cache reader now decodes larger source blocks alongside
  the page within the worker limit. Matched cache decode p95 fell from
  104.56 to 98.41 ms. The slowest revised launch still spent 5,669 ms
  in the browser check. In separate traces, `web03` finished local requests
  in 18 ms but a request from CSS took 4,412 ms. That request took
  192 ms on a repeat. These runs include live network variability.
- **Screenshots.** The Vite runs returned 35/40 → 40/40 PNGs. Three
  previous captures timed out and two had no cache. The inspector now
  waits up to 50 ms for pending fonts, rechecks bounds and returns
  `fontsPending: true` if fonts are still loading. This occurred on 18/40
  revised captures. A later capture can show different type. The revised
  p95 across all 40 captures was 163.40 ms.
- **Edits.** We verified visible changes and the saved revision in
  28/30 → 32/34 attempted TSX or JSX edits. The first candidate on
  `web04` saved but did not change the visible text on either version.
  Two other literals verified in 8.31 and 8.12 ms on a separate revised
  run. On matched edits the save response p95 rose from 15.00 to 42.56 ms.
  `freestyle03` accounted for both revised verified edits over 100 ms.
- **Memory.** Vite launches peaked at 708.09 → 695.49 MiB anonymous
  and 5,914.28 → 5,894.28 MiB total. Static launches peaked at
  616.28 → 612.02 MiB anonymous and 5,844.21 → 5,841.21 MiB total.
  These totals include the pod's filesystem cache after dependency
  installation. Compare versions within the same pod.

Both pods had four CPUs, 8 GiB, Node 24.23.0 and Chrome Headless Shell
158.0.8127.18. Cgroup CPU includes Chrome, the driver and other processes.
We sampled memory every 25 ms and at phase boundaries. Short peaks can
fall between samples. We used nearest-rank p95 and matched projects by
app and pass for each successful operation. Failures are counted separately.

[Control samples and traces](bench/sandbox/warmup.jsonl) ·
[Project samples](bench/sandbox/real-apps.jsonl) ·
[Method](bench/sandbox/README.md#chrome-warmup-and-private-projects)

## Linux cold startup, first check and edits after a pause

**Cold startup missed 100 ms.** On the same Miaoda sandbox, launch to
verified text improved from **386.89 to 339.58 ms p95**. The prewarmed
service handled the full batch and first live check in **73.97 ms p95**.
The two cold pairs measured 386.00 → 342.71 ms and 390.24 → 330.99 ms.
Even the fastest new launch took 291.83 ms. The previous 409.73 ms was a
different run of `4b0976c`. This comparison uses that same binary as the
control.

| Operation | Samples per version | Main `4b0976c` p95, ms | Revised p95, ms |
| --- | ---: | ---: | ---: |
| Process start to listening | 40 | 29.74 | 31.13 |
| Process start to all 1,000 workspace URLs | 40 | 201.57 | 100.64 |
| From listening to all 1,000 URLs | 40 | 174.55 | 73.36 |
| Process start to first verified page with fresh Chrome | 40 | 386.89 | **339.58** |
| First live check after readiness | 40 | 35.94 | **4.56** |
| Prewarmed service, batch request through first verified page | 20 | 162.54 | **73.97** |
| Replacement after one second of preparation | 40 | 10.79 | 7.46 |
| Durable edit after that replacement | 40 | 6.84 | **5.09** |
| Immediate replacement through visible text | 200 | 56.37 | 57.09 |
| Live read during immediate replacements | 20,000 | 1.49 | 1.47 |
| Separate PNG crop during immediate replacements | 200 | 34.80 | 38.23 |
| Durable edit during immediate replacements | 200 | 6.24 | 6.90 |

**Why the first check was slow.** In a separate Linux trace, the server
accepted connection 1023. The next nonblocking `accept4` took 14.21 ms
to return `EAGAIN`. The service could only read the pending request
after that call. The descriptor table grew at a power-of-two boundary
while other threads shared it. On Linux, `serve --pool` now duplicates
one descriptor at a higher number and immediately closes it before
starting workers. This reserves space for the listeners and connections
without raising the file limit or holding additional ports. The same
call took 0.017 ms in the revised trace.

**Why cold launch still takes longer.** Ten separate profiled launches
per version gave these server medians. Chrome starts while LivePage reads
the compiled cache. Browser activity overlaps listener setup. The rows
are not additive.

| Stage | Main median, ms | Revised median, ms |
| --- | ---: | ---: |
| Cache read | 4.55 | 4.56 |
| Cache decode | 15.00 | 14.53 |
| Listener and workspace setup | 102.11 | 8.95 |
| Publish all workspaces | 2.31 | 2.17 |
| Chrome process launch | 45.09 | 43.77 |
| Fresh browser context | 24.37 | 25.70 |
| Outer document | 23.81 | 15.21 |
| App warmup including overlapping spare setup | 244.21 | 210.56 |
| Browser evaluation for the first check | 1.34 | 1.39 |

The app warmup alone still exceeds 100 ms. The bundle cache avoids
starting Vite. A new renderer still compiles and executes JavaScript,
mounts React and computes layout. The control with a prewarmed service
delays the batch by one second after listening. It measures the user
request after that delay. Including preparation, its revised p95 was
1,100.51 ms. Keep the service running from sandbox startup to use this
path. The normal cold test uses no preparation delay.

**Durable edits.** For an existing compiled text binding, the server
now sends the key and literal value directly. The browser updates the
framework binding without inserting a script. Computed expressions and
reloads keep their scripts. SQLite still commits with FULL sync before
acknowledgement. After a pause, the response took 3.04 → 2.73 ms p95
and the remaining live check took 3.50 → 2.45 ms p95. The complete edit
improved in both pairs. During rapid replacement, save response p95 rose
from 3.55 to 4.02 ms and the remaining check fell from 2.80 to 2.46 ms.
The slowest rapid edit took 46.83 ms. All 200 immediate replacements
verified the new workspace in less than 89 ms.

| Workload | Mean CPU ms, main → revised | Peak anonymous MiB | Peak total MiB |
| --- | ---: | ---: | ---: |
| Launch through first verified text | 958.33 → 976.49 | 563.66 → 564.18 | 2,814.02 → 2,814.34 |
| Prewarmed control including startup and delay | 941.41 → 917.77 | 553.56 → 554.29 | 2,802.79 → 2,803.67 |
| Immediate replacement cycle | 415.76 → 417.21 | 753.40 → 749.16 | 3,007.38 → 3,009.25 |
| Cycle with a one-second gap | 446.72 → 447.66 | 590.87 → 591.39 | 2,836.10 → 2,836.51 |

Cold launch used 1.9% more CPU time. Peak total memory changed by
less than 2 MiB in each comparison. The timings do not show a reduction
in the cost of rendering the app itself.

**Method.** Real Miaoda development sandbox with four CPUs, 8 GiB,
Node 24.23.0, Chrome Headless Shell 158.0.8127.18 and Field Notes on
React 18.3.1, Vite 8.3.8 and Tailwind 3.4.19. Both binaries used the same
6,681,682-byte cache. Each cold observation starts a new service, journal,
Chrome process and profile with a warm OS file cache. A single request
opens 1,000 independent origins. The driver polls readiness every 10 ms,
then verifies the first workspace's visible text, positive bounds and
saved revision. It does not open 1,000 browser tabs.

Each replacement keeps 999 workspaces resident, closes the inspected
workspace, waits zero or 1,000 ms, and requests a fresh workspace. It
checks the page, repeats 100 reads, captures a PNG, saves a full TSX file
with a text change and verifies the new text and saved revision.
Replacement latency starts at the request. CPU includes preparation.
Cgroup totals include Chrome, the driver and other sandbox activity.
Total memory includes file cache. Sampling at phase boundaries and every
25 ms can miss short peaks. For each operation we pooled the two runs
in opposite order and took nearest-rank p95. We combined durations
within each observation before computing percentiles.

[Samples](bench/sandbox/admission.jsonl) and
[reproduction steps](bench/sandbox/README.md#linux-admission-and-first-browser-check).

## Application warmup and durable edits with 1,000 workspaces

Earlier comparison ending at `4b0976c`.

**A fresh launch still misses 100 ms.** With the app cache available,
the first verified page took **409.73 ms p95**. Even the fastest admission
of 1,000 workspaces took 148.85 ms. With one running service and shared
Chrome, all 200 immediate replacements showed the right text in under
89 ms. The first durable edit per service took **8.60 ms p95**.

| Operation | Samples per version | Main `331f048` p95, ms | Revised p95, ms |
| --- | ---: | ---: | ---: |
| Spawn to listening | 40 | 39.60 | 32.12 |
| Spawn to all 1,000 workspace URLs | 40 | 251.03 | 220.94 |
| Spawn to first visible text, including all admissions and fresh Chrome | 40 | 538.27 | **409.73** |
| First live check after readiness | 40 | 5.15 | 36.76 |
| Immediate replacement to visible text | 200 | 68.21 | **60.01** |
| Same replacement including DELETE | 200 | 75.87 | 61.28 |
| Live read during rapid replacements | 20,000 | 1.87 | 1.63 |
| Separate PNG crop | 200 | 37.04 | 35.83 |
| Durable save response during rapid replacements | 200 | 3.32 | 3.27 |
| From that response to verified text | 200 | 4.54 | 3.58 |
| Full durable edit to verified text and saved revision | 200 | 7.60 | **7.35** |
| Replacement after one second of preparation | 20 | 12.14 | 15.79 |
| Full durable edit after that replacement | 20 | 8.81 | 10.25 |

**Where the 254 ms went.** The earlier figure was a median from the
outer document loading to the warmup response. The timer includes some
work to start a clean successor in parallel. A compiled Vite cache saves
a rebuild. Chrome still has to execute the app in a new context.

In a separate trace of the original page, the 1.22 MB entry and 104 KB
stylesheet arrived in 14 and 16 ms, respectively. The longest background
compile took 67 ms. Module evaluation took 45 ms, the first React task
67 ms and style and layout 71 ms. Splitting the static KaTeX, Streamdown
and Sentry graphs let Chrome compile several scripts in parallel. The
longest compile fell to 23 ms and evaluation to 38 ms. React still took
65 ms and layout 75 ms. These are individual trace events from two
diagnostic launches without a spare context. They can overlap. The
change applies to large prepared React previews on Vite 8.3 and 8.4.
It keeps lazy imports, custom output settings and deployment builds intact.

In 10 separate profiled starts per version, median app warmup went
from 300.7 to 249.8 ms. The latter includes 47.4 ms median for the
overlapping spare setup. Chrome launch, context and outer document
medians were 47.6, 24.2 and 24.0 ms. The pool now reserves capacity
once and prepares large batches on a blocking worker while the HTTP
thread serves the page. Listener setup took 98.7 ms and publication
2.4 ms at the median. These timings overlap Chrome startup.

**Limits of the comparison.** Run order mattered. Cold p95 for the
baseline was 538.88 ms in the first pair and 408.44 ms in the second.
The revised values were 407.99 and 409.73 ms. The previous run on
`331f048` measured 411.96 ms. The pooled result overstates the evidence
for a repeatable cold speedup. After readiness, the first HTTP check
regressed to 36.76 ms p95 even though the separate Chrome check took
1.5 ms at the median. The cause of the extra wait is unresolved.

A control with one worker disabled speculative spare pages. Across 20
cold starts it used 732 CPU ms on average and 538 MiB peak anonymous
memory. Cold p95 was 414.20 ms. The first check after readiness took
3.86 ms p95, but four immediate replacements took 181–193 ms.

**Durable edits.** The first lookup for a compiled text marker now uses
one search pattern across the JavaScript chunks. After a FULL commit, an
idle inspector can apply the next text change while the save response
travels back to the client. It must already own the inspected page.
Skipped revisions and busy browsers use the regular check. The check
still reads the live DOM and verifies the saved revision. In 20 additional
fresh services per version, the first edit's server render fell from
4.15 to 1.65 ms p95. The full save response fell from 6.74 to 4.89 ms
and the edit through live verification fell from 10.23 to 8.60 ms.

Rapid replacement edits improved modestly from 7.60 to 7.35 ms p95,
below the prior run's 9.04 ms. The median fell from 4.98 to 4.06 ms.
With a one-second gap, both replacement and full edit p95 rose. The
slowest such edit took 43.28 ms. These tests cover prepared text
edits only. They do not measure new imports or component rewrites.

| Workload | Mean CPU ms, main → revised | Peak anonymous MiB | Peak total MiB |
| --- | ---: | ---: | ---: |
| Cold launch and first live check | 1,148.08 → 1,027.97 | 577.34 → 571.84 | 2,635.83 → 2,630.13 |
| Immediate replacement cycle | 494.83 → 438.62 | 766.51 → 758.25 | 2,832.87 → 2,828.63 |
| Cycle with a one-second gap | 560.38 → 494.40 | 590.96 → 582.82 | 2,644.14 → 2,635.87 |

**Method.** Real Miaoda development sandbox with four CPUs and 8 GiB.
Both releases used the same Field Notes checkout, React 18.3.1, Vite
8.3.8, Tailwind 3.4.19, Node 24.23.0 and Chrome Headless Shell 158.0.8127.18.
Each used its own 6.68 MB Vite cache. Cold starts used a new service,
journal, browser and profile. The OS file cache stayed warm. Each launch
created 1,000 distinct workspace origins in one batch and checked the
first page for the expected text and positive bounds. The driver polls
readiness at 10 ms intervals. Each cycle kept 999 workspaces open,
replaced the active one, checked the new page, made 100 live reads,
captured a PNG and saved a full TSX file with a text change. The cycle
CPU includes preparation. Total memory includes Chrome, the runner,
other sandbox activity and filesystem cache. Samples at phase boundaries
and every 25 ms can miss peaks.

The main comparison used two pairs in opposite order. We pooled
individual observations for nearest-rank p95. Cold latency sums startup
and the live check within each launch. Edit latency runs from request to
verified text. Percentiles for the two parts do not add.
[Samples](bench/sandbox/startup.jsonl)
and [reproduction steps](bench/sandbox/README.md#cold-startup-and-durable-edit-comparison).

## Cold launch and immediate replacement with 1,000 workspaces

Earlier comparison ending at `331f048`.

**Immediate replacement met the 100 ms target. Cold launch missed it.**
All 40 replacements returned the correct visible app text in under 87 ms
with no sleep after closing the previous workspace. Starting LivePage
and Chrome from scratch, opening 1,000 workspaces and reading the first
visible text took **411.96 ms p95**. The 5.46 ms check after readiness
excludes almost all startup work.

| Operation | Samples per version | Main `8a51dbf` p95, ms | Revised p95, ms |
| --- | ---: | ---: | ---: |
| Spawn to service listening | 40 | 30.95 | 40.17 |
| Spawn to all 1,000 admissions | 40 | 639.87 | 204.23 |
| Spawn through visible text, including admission and Chrome | 40 | 818.71 | **411.96** |
| Visible text check after readiness | 40 | 12.24 | 5.46 |
| Immediate replacement request through visible text | 40 | 402.18 | **53.16** |
| Same replacement including DELETE | 40 | 403.05 | **54.21** |
| Live read during replacement cycles | 4,000 | 2.01 | 1.50 |
| Separate PNG crop | 40 | 66.85 | 34.84 |
| Durable TSX text save through visible text and matching saved revision | 40 | 5.70 | 9.04 |
| Replacement after a one-second preparation interval | 40 | 10.36 | 10.96 |
| Durable save in the one-second case | 40 | 7.92 | 7.37 |

The previous 962.39 and 504.47 ms results were from another sandbox run.
The comparison above reruns that release on the same pod as the new code.
Startup phases overlap. Each total uses times from the same launch before
taking p95. The first replacements in the two series took 41.90 and
40.64 ms. The slowest took 86.20 ms.

**Why startup remains slow.** Reading the cache avoids a Vite build. It
still leaves 1,000 listeners, credentials, a fresh browser and a real app
to start. Even the fastest batch returned all credentials at 157.35 ms
from spawn. A separate Chrome trace saw the 1.22 MB JavaScript entry
and 104 KB of CSS arrive in about 10 ms. The new renderer still had to
evaluate the modules, run React and lay out the page before a live check
could pass. The service prints its URL well before that.

Ten separate profiled launches per version put the largest remaining wait
in the app warmup. Median browser launch fell from 214 to 46 ms, context
setup from 137 to 26 ms, and loading the outer document from 29 to 20 ms.
From that point to the warmup response took 361 → 254 ms, including the
overlapping spare setup on the revised path. Reading and parsing the
compiled cache took about 20 ms in both versions.

**What changed.** The old service spent much of startup processing 1,000
individual HTTP requests. A single `POST /v2/workspaces` with
`{"count":1000}` now creates 1,000 separate origins and credentials. The
server yields between groups of socket binds so Chrome can load the app.
Linux now finds the installed Chrome Headless Shell automatically. The
inspector loads a clean successor before the current owner closes. It
can overlap a second load during bursts. It checks the live DOM again
on every request. Chrome never hands a used context to another workspace.

| Browser and admission path | Cold p95, ms | Immediate p95, ms | CPU ms per cycle | Peak cycle total MiB |
| --- | ---: | ---: | ---: | ---: |
| Main, Chromium 156, 1,000 requests | 818.71 | 402.18 | 1,417 | 3,235 |
| Main, Headless Shell 158, 1,000 requests | 505.88 | 220.95 | 419 | 3,107 |
| Revised, Headless Shell 158, 1,000 requests | 515.75 | 73.31 | 439 | 3,186 |
| Revised, Chromium 156, one batch | 729.53 | 387.75 | 1,404 | 3,160 |
| Revised, Headless Shell 158, one batch | 411.96 | 53.16 | 437 | 3,169 |

The three middle rows are separate controls with 20 launches and 20
replacements each. On the same shell and request pattern, overlap improved
replacement latency but slightly increased cold time, CPU and memory.
The largest CPU saving came from changing browsers. With full Chromium
the inspector keeps only one page and misses the replacement target.
Browser versions also differ. This comparison cannot isolate the effect
of version from the effect of using the shell.

**Resource cost.** CPU is mean cgroup CPU time in milliseconds. Memory
is peak sampled MiB for the entire sandbox. Each cell shows main → revised.

| Workload | CPU ms | Anonymous MiB | Total MiB |
| --- | ---: | ---: | ---: |
| Launch to first visible text | 2,531.70 → 992.21 | 767.48 → 651.22 | 3,174.32 → 3,051.84 |
| Complete immediate cycle | 1,417.32 → 436.79 | 825.20 → 762.91 | 3,234.84 → 3,168.80 |
| Complete cycle with a one-second gap | 1,417.29 → 460.25 | 807.05 → 673.24 | 3,216.71 → 3,070.05 |

Preparation overlaps reads during bursts. The cgroup charged 1.92 → 2.27
CPU ms per read during that phase. The full cycle used 69% less CPU.
Burst saves and the listening milestone were slower. Spare contexts cost
memory compared with a single shell page. A busy pool uses up to three
contexts in one browser, one active and up to two preparing. The extra
contexts expire on idle. Startup effects can run before assignment.
Use `LIVEPAGE_BROWSER_WARM=0` to disable this work.

**Method.** Real Miaoda development sandbox, four CPUs, 8 GiB, Node 24,
Field Notes on React 18, Vite 8 and Tailwind 3, same 6.68 MB Vite cache.
Cold means new service, journal, Chrome process and profile with an existing
compiled cache. The OS file cache was left intact. Two runs of 20 per
version in opposite orders used one driver, a soft file limit of 8,192 and
one browser per service. Each cycle kept 999 workspaces resident, closed
the inspected workspace, created one, checked visible text and bounds,
read the live page 100 times, captured a PNG and saved a TSX edit. CPU
includes preparation. This measures sequential churn and DOM visibility,
not 1,000 concurrent browsers or display scanout. The 25 ms memory samples
and phase boundaries include Chrome, the driver, sandbox services and,
for total memory, file cache. Brief peaks can be missed.

[Numeric samples](bench/sandbox/burst.jsonl) ·
[Reproduction](bench/sandbox/README.md#check-a-prewarmed-browser-with-1000-workspaces) ·
[Pool API](docs/api.md) · [Browser behavior](docs/sandbox.md)

## First visible preview in a shared Miaoda sandbox

This earlier comparison ends at `8a51dbf`. See the cold launch and
immediate replacement results above for the latest run.

**35.22 ms p95** from requesting a new workspace to reading its visible
app text with one shared, prewarmed Chromium and **1,000 open workspaces**.
All 40 prepared handoffs took under 50 ms. An immediate replacement still
takes **504.47 ms p95**. Use the warm numbers only when the service can
prepare a page before the next request.

The previous pool waited for *every* workspace to close before preparing
another page. LivePage now tracks the owner of the inspector independently
of its ready flag. When that workspace closes, the pool prepares a clean
origin and browser context. Closing any of the other 999 leaves Chrome
alone. Warmup allows time for the first render and a paint opportunity.
Settled reads query the live DOM synchronously. They never reuse prior text.

| Operation | Samples per version | Main `1579dd6` p95, ms | Revised p95, ms |
| --- | ---: | ---: | ---: |
| Process launch through 1,000 admissions and inspector readiness | 40 | 724.03 | 953.72 |
| First visible text check after readiness | 40 | 212.31 | 5.84 |
| Process launch through that first visible text | 40 | 897.78 | 962.39 |
| New workspace through visible text after 1 s for preparation | 40 | 446.49 | **35.22** |
| New workspace through visible text and PNG crop on the first call, same preparation | 40 | 741.56 | **42.97** |
| New workspace through visible text with no preparation interval | 40 | 491.52 | 504.47 |
| Repeated live inspection of the prepared workspace | 4,000 | 2.56 | **1.75** |
| Separate PNG crop after inspections | 40 | 64.95 | 42.56 |
| Save TSX text edit through matching visible text and saved revision | 40 | 47.72 | 9.40 |
| Original on-demand test, repeated inspection after write load | 400 | 2.23 | 1.56 |
| Original on-demand test, save through visible text | 400 | 7.11 | 6.51 |

**CPU and memory.** The warm text run used 2.46 → 1.32 CPU ms per repeated
inspection. Preparing and handing off a fresh page used 1,368 → 1,530 CPU ms.
A complete cycle including the interval, admission, first check, 100 live
reads, a PNG and the edit used 1,638 → 1,682 CPU ms on average. Peak sampled
sandbox memory rose from 3,175 to 3,196 MiB, including filesystem cache.
Anonymous memory peaked at 776 → 816 MiB. These cgroup v2 totals include
Chromium, LivePage, the Node driver and resident sandbox services. We sampled
memory at phase boundaries and every 25 ms. The faster first response moves
work ahead of the request. Cold launch and total CPU both increased.

**Method.** We used a real Miaoda development sandbox with a four-CPU quota,
8 GiB limit, Chromium 156 and the Field Notes React 18 app with Vite 8 and
Tailwind 3. Both releases read the same local 6.68 MB Vite cache. Each
comparison ran twice in opposite orders with 20 samples per run. Times
include loopback HTTP. Each handoff replaces the inspected workspace while
999 distinct workspaces stay open. The one-second interval starts after
deletion and precedes the timed request. The burst run sets the interval to
zero. The text check requires an exact match, visibility, positive dimensions
and the correct revision. The crop run also requires a PNG of that element.
These checks cover the sandbox inspector. They do not measure display scanout,
a user's browser over the network or 1,000 simultaneous tabs.

The last two rows repeat the [original scale test](#longer-chrome-check) in
the same sandbox with prewarming disabled, the 12.68 MB build cache and four
alternating pairs of 100 checks. Median read time was 0.84 → 0.85 ms.
Individual runs varied. The p95 improvement applies to the pooled samples.
All p95s use nearest rank. The end-to-end launch time sums each matched pair
of observations before calculating the percentile.

**Final verification.** After the paired runs we changed Chrome shutdown
and temporary file handling. The final Linux binary left the dedicated
temporary directory empty after 20 launches. A separate run of 20 samples
per scenario measured **8.15 ms** p95 for prepared text, **43.17 ms** with a
PNG crop, **1.22 ms** for 2,000 repeated reads and **9.96 ms** for a durable
text edit. Cold launch through visible text was **813.11 ms** p95. The text
run used 1,530 CPU ms per cycle and peaked at 3,255 MiB across the sandbox.
These samples use `version: "verification"` and are excluded from the paired
table.

[Run the benchmark](bench/sandbox/README.md#check-a-prewarmed-browser-with-1000-workspaces)
or inspect the [numeric samples](bench/sandbox/warm.jsonl).

## How far can a shared pool scale?

On one eight-core M1 with **1,000 open workspaces**, the revised pool completed
**3,495 durable saves/s at 32 concurrent writers**, up from 1,650. There were
no HTTP 503 responses through 32 writers. **16 writers** delivered 91% of peak
throughput and a lower p95 of 8.49 ms. Use this as a starting point for this
machine. Smaller CPU quotas and slower disks need a separate measurement.

Three paired runs compare `b99dbb2` → the [20 review rounds](bench/sandbox/review.md).
Each run loaded one 12.68 MB production-ready Vite cache of the same private
Miaoda Field Notes React app from the local T7. Each workspace had its own
revision history. We changed the same text node to a different value in each
workspace by replacing one 17,930-byte TSX file. SQLite used FULL sync. The
browser checks used one Chrome instance and one active page. These results do
not measure simultaneous browser tabs, component rewrites, or remote storage.

### Pool size and edit latency

Times are milliseconds. Creation uses an already listening service. The first
save goes to each workspace once, with up to 16 writes in flight. Serial saves
use one workspace after that first pass. The last column includes the save and
a separate Chrome DOM check for the exact text. It follows the load test and
does not overlap it.

| Open workspaces | Create p95 | First durable save p95 | Serial save p95 | Save through visible text p95 |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 18.84 → 18.67† | 4.63 → 4.24† | 0.84 → 0.85 | 82.0 → 66.1 |
| 10 | 3.31 → 2.27 | 8.50 → 6.00 | 0.72 → 0.76 | 66.8 → 65.4 |
| 100 | 3.59 → 2.74 | 13.80 → 7.64 | 1.13 → 1.13 | 75.9 → 65.4 |
| 1,000 | 2.03 → 1.70 | 16.15 → 9.51 | 1.60 → 1.08 | 64.8 → 74.1 |

† Median of three observations. The first create includes Node's initial HTTP
client setup. Each visible-edit cell has 60 samples per version.

On the first save, CPU sampling found a compiled JavaScript search for the
same binding in each workspace. Restricting reuse to verified matches on the
immutable starting frame avoids repeat scans. With 1,000 workspaces, the first
pass went from **3.170 to 0.217 CPU ms/save** and from 1,445 to 3,488 saves/s.
The benefit depends on how often workspaces edit the same binding. New frames
and different bindings still require verification.

### Repeated writes with 1,000 workspaces

Each writer updates a distinct workspace. The first writer starts immediately.
Saves already queued during a sync can share the next transaction, up to 64
per commit. A stale base fails only that write. A transaction failure rolls
back the whole group. The service replies after commit. No timer delays an
isolated save.

| Writers | Committed/s | Successful p95 ms | CPU ms per successful save | HTTP 503 % |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 1,466 → 1,510 | 1.60 → 1.08 | 0.195 → 0.178 | 0.0 → 0.0 |
| 2 | 1,549 → 1,671 | 6.27 → 5.62 | 0.223 → 0.201 | 0.0 → 0.0 |
| 4 | 1,539 → 2,046 | 9.14 → 7.71 | 0.219 → 0.188 | 0.0 → 0.0 |
| 8 | 1,601 → 2,604 | 10.25 → 8.24 | 0.220 → 0.191 | 0.0 → 0.0 |
| 16 | 1,656 → 3,164 | 14.00 → 8.49 | 0.221 → 0.221 | 0.0 → 0.0 |
| 32 | 1,650 → 3,495 | 27.69 → 11.96 | 0.221 → 0.228 | 0.0 → 0.0 |
| 64 | 1,619 → 3,305 | 32.77 → 22.10 | 0.281 → 0.244 | 51.2 → 25.8 |
| 128 | 1,576 → 2,978 | 54.26 → 43.92 | 0.263 → 0.258 | 63.4 → 38.0 |

The default request limit here is 32 outstanding writes, four per worker. A
request that arrives when all slots are taken returns HTTP 503. The driver never
retries it. Counts are 768 attempts per row through 32 writers, 1,536 at 64,
and 3,072 at 128. CPU per successful save includes time spent rejecting excess
requests. At 32 writers, CPU per successful save rose about 3%.

### Total process memory

Median physical footprint in MiB at each phase boundary. Idle covers the service
before any browser starts. The first-save phase follows status reads and ZIP
downloads. Chrome starts on demand after repeated saves. The final sample is
350 ms after closing every workspace. The process retains its shared cache.

| Open workspaces | Idle | After first saves | After edits with Chrome | After close |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 55.4 → 55.3 | 104.3 → 71.8 | 284.5 → 250.9 | 284.5 → 72.5 |
| 10 | 55.7 → 55.7 | 106.1 → 73.8 | 285.8 → 255.7 | 285.5 → 75.6 |
| 100 | 56.7 → 56.8 | 116.8 → 84.8 | 299.7 → 267.2 | 299.5 → 88.5 |
| 1,000 | 62.5 → 62.1 | 223.7 → 191.7 | 414.4 → 387.6 | 266.2 → 99.9 |

The extra 999 idle workspaces added about 7 KiB each. Open HTTP connections,
private edited files, the journal, and Chrome increase the working set. The
memory figures include the service and its children. They exclude the driver
and are not peak measurements. Closing the inspected workspace now wakes the
browser worker immediately. This experiment disabled browser prewarming to
separate idle and active memory.

### Preview and ZIP limits

- Across 12 starts per version, median time from process launch to the pool's
  listening address was 23.2 → 21.5 ms. The first launch of the new executable
  took **1,783 ms**. The data does not establish the cause. Median time from
  requesting a fresh Chrome to reading the edited text was **630 → 638 ms**.
  A ready pool does not mean Chrome has rendered a page.
- Across 240 warm visible saves per version, p95 was 75.9 → 69.0 ms. Two
  revised samples exceeded 100 ms. At 1,000 workspaces, p95 rose to 74.1 ms
  and CPU rose from 10.3 to 11.1 ms per visible save. Repeated DOM reads at
  this size had median 0.39 → 0.35 ms and p95 0.82 → 1.60 ms. Closing a
  workspace took 5.24 → 5.75 ms p95.
- With 1,000 workspaces, one cached ZIP download took 21.53 → 21.33 ms p95.
  Four concurrent downloads took 75.10 → 69.62 ms p95 per ZIP. Sharing live
  archive buffers cut CPU from 5.40 to 3.27 ms per ZIP and end-of-phase memory
  from 129.7 to 97.0 MiB. This includes transfer and hash verification of
  prepared output. It excludes compilation.

### Longer Chrome check

A [separate pair of runs](bench/sandbox/scale-chrome.jsonl) at 1,000 workspaces
reversed the order and took 100 consecutive samples of each warm Chrome phase
per binary. The revised service ran first. Save-to-DOM p95 was **51.0 → 41.9 ms**.
All 100 revised samples were under 100 ms. The first 20 had a p95 of 66.9 ms.
The next four groups of 20 each had a p95 below 2 ms. Repeated inspection p95
rose again, from 0.48 to 1.26 ms. The shorter and longer runs show different
edit results, so the data does not establish a consistent Chrome latency gain.
These checks end at a matching DOM value. They do not measure a painted pixel.

[Run the benchmark](bench/sandbox/README.md#scale-a-shared-pool) or run
`node bench/sandbox/scale-report.mjs` on the [paired samples](bench/sandbox/scale.jsonl).
The machine had 16 GiB RAM, macOS 26.5.1, Node 24.22.2 and Chrome 159.0.8154.113.
Runs used separate journals, alternating which binary ran first in each pair.
Latency uses nearest-rank p95 of pooled successes. Throughput divides successful
requests by total phase wall time. CPU is user plus system time for the process
tree. The driver checked identical ZIP hashes within a run, rendered text and
revision numbers, and the full source hashes on reopen at both ends of each pool.

## Does previewing an app make the next build faster?

**Only when production output is available.** In the real Miaoda sandbox, a ZIP requested as soon as Field Notes appeared took **3,319 ms p95** with a preview-only cache. The same request took **87 ms p95** with production files already in the cache. Preview code contains edit hooks and uses a different base URL. Exporting it as a deployment would be incorrect.

- **For a reusable starter**, run `livepage cache ./app --build`. A matching `dev --template` checkout now keeps the verified production files. Preparing the preview once took 5.15 s. Adding production files took another 3.38 s and grew the cache from 6.68 to 12.68 MB. Rechecking it took 24 ms. These are single measurements.
- **For a changing app**, start `livepage dev ./app --build -d` or add `--build` to the pool command. Open the preview or inspect it with `livepage -C ./app preview --sandbox body`. The service waits 750 ms after a successful render before it can run project code. A superseding edit cancels a pending build. An unsaved draft waits for a save. Only one background compiler runs per service, subject to spare capacity.
- **For a ZIP**, run `livepage -C ./app build --zip ../site.zip`. Request it when needed. A request can start the build before the timer fires or share work already in progress. `preview --json` reports `buildReady: true` when the default production output is in memory. A different base or preset can require another build. See [CLI details](docs/cli.md#build-after-preview).

### Export from the same visible workspace

We used a dedicated four-vCPU, 8 GiB Miaoda development sandbox with Node 24.22.3 and Chromium 156. The Field Notes app uses React 18.3.1, Vite 8.3.8 and Tailwind 3.4.19. Each test used an installed checkout. Each sample started a fresh service with a new journal and empty release directory, except the shared pool test. A running Chrome instance checked visible text. The API timer includes the full 15.47 MB ZIP response to Node over loopback. The toolbar test reads the actual link from Chrome and times its HTTP GET. It includes saving a durable copy. Neither timer includes a user's remote network or browser save dialog.

| Step | n | Median ms | p95 ms | CPU ms p95 | Peak anon MiB | Peak total MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Immediate API ZIP, preview only | 20 | 3,169.0 | 3,319.4 | 7,480.8 | 1,465 | 5,143 |
| Immediate API ZIP, production cache | 20 | 69.1 | 87.1 | 181.7 | 708 | 3,962 |
| Preview to build ready, no production cache | 20 | 3,949.9 | 4,443.9 | 8,245.8 | 1,456 | 5,421 |
| API ZIP after that wait | 20 | 46.2 | 74.1 | 96.9 | 678 | 4,650 |
| Visible text edit to build ready | 20 | 4,043.3 | 4,488.7 | 7,935.7 | 1,469 | 5,449 |
| API ZIP after the edited build is ready | 20 | 49.8 | 61.0 | 88.5 | 703 | 4,679 |
| Production cache to ready after preview | 20 | 721.7 | 727.9 | 224.7 | 697 | 3,909 |
| Toolbar ZIP, new service | 20 | 88.7 | 123.5 | 148.4 | 704 | 3,935 |
| Toolbar ZIP, shared pool | 20 | 57.1 | 75.3 | 153.7 | 663 | 4,557 |

The wait includes the quiet period, compilation or decoding, and polling every 50 ms. It starts when the probe sees the expected text, which can be later than the viewer receipt. **Do not count the subsequent ZIP time as the whole build.** The background work uses CPU and memory even if nobody downloads the result. All 120 unedited HTTP downloads matched by SHA-256, including the serial comparison below. The retained CLI archives also matched. The 20 edited downloads had 20 distinct digests. Every ZIP passed a CRC check and contained the expected label in production JavaScript.

The toolbar runs ZIP creation in parallel with the SQLite transaction for large releases when there is spare capacity. It waits for both, with FULL sync enabled. In a separate earlier run with serial writes, the median was 114.8 ms and p95 was 131.8 ms. That earlier run used the previous preview bundle. The new result with a fresh journal still misses 100 ms. The pool used a cache containing production output. The first download took 129.2 ms. We closed the workspace and created a new one for each of the next 19 downloads. The service could reuse the release and SQLite could reuse asset contents. At n = 20, p95 is the second-slowest sample.

### Comparison with vite-sandbox and the previous release

| Operation | Service | n | Median ms | p95 ms | CPU ms p95 | Peak anon MiB | Peak total MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Reopen URL | vite-sandbox | 120 | 547.0 | 626.5 | 1,508.1 | 1,795 | 3,687 |
| Reopen URL | LivePage `2c208d2` | 120 | 86.8 | 105.2 | 219.8 | 537 | 2,336 |
| Reopen URL | LivePage now | 120 | 83.3 | 102.6 | 210.2 | 550 | 3,514 |
| Edit and verify | vite-sandbox | 100 | 117.6 | 134.5 | 225.3 | 1,942 | 3,735 |
| Edit and verify | LivePage `2c208d2` | 100 | 26.6 | 35.4 | 54.1 | 534 | 2,252 |
| Edit and verify | LivePage now | 100 | 27.1 | 35.6 | 62.5 | 554 | 3,432 |
| Compile and write ZIP | Vite CLI + ZIP | 20 | 3,574.6 | 4,033.0 | 8,473.3 | 2,765 | 4,645 |
| Compile and write ZIP | LivePage `2c208d2` | 20 | 3,248.0 | 3,508.8 | 8,569.5 | 1,351 | 3,157 |
| Compile and write ZIP | LivePage now | 20 | 3,181.9 | 3,525.4 | 7,524.7 | 1,370 | 4,318 |
| First ZIP with production cache | LivePage CLI | 20 | 57.0 | 64.4 | 78.4 | 504 | 3,407 |
| Repeat ZIP | LivePage CLI | 20 | 57.2 | 63.5 | 75.7 | 1,163 | 4,171 |

We ran the sandbox image’s vite-sandbox service with its usual proxy on a private copy of the same app. Its export row uses the project’s Vite CLI followed by a stored ZIP. LivePage used the default service settings here, without background compilation. The CLI tests export the original source, independent of the private edits. Every cold build used a new output directory. Three launches to visible text took 5.02–6.54 s for vite-sandbox and 246–579 ms for LivePage. The open rows start in a blank tab after launch and include all 120 navigations.

**Remaining costs.** Opening fell from 105.2 to 102.6 ms p95. 109 of 120 opens met the 100 ms target. A local comparison of the same source showed that skipping automatic React Router namespace imports when named imports exist reduced the entry script from 1,372,307 to 1,210,807 characters. New router exports outside the precompiled set can start Vite. Chrome still has to execute the app and lay it out. First compilation stayed near 3.5 s, despite lower p95 CPU. A fresh launch and an uncached production build still miss the target.

Each edit included a synced source write and a visible text check. LivePage also verified the saved revision. Text, component logic, imported calls, removing the import and restoring it took 25.2, 38.3, 34.4, 32.8 and 32.4 ms p95 respectively. No edit reloaded the page. Edit p95 CPU rose from 54.1 to 62.5 ms. The build peak rose 19 MiB in anonymous memory and 1,161 MiB in total memory. Total memory includes the file cache accumulated over successive tests in the same sandbox. Use the anonymous column to compare memory with most disk cache excluded.

CPU is cgroup CPU time. Memory includes the service, workers, Chrome and driver. We sampled the whole cgroup at both endpoints and every 25 ms. Short peaks can be missed. We use nearest-rank p95. See the [driver](bench/sandbox/README.md) and [numeric samples](bench/sandbox/after.csv).

## Reopening a preview and exporting a production ZIP

We repeated the Field Notes test in a dedicated Miaoda development sandbox with four vCPUs, 8 GiB of memory, Node 24.22.3 and Chromium 156. The React 18.3.1 app uses Vite 8.3.8, Tailwind 3.4.19, SVG imports and the Miaoda tagger. This is the same app as in the previous test below. The baseline used a private copy of the sandbox image’s vite-sandbox server with its normal development proxy and configuration. The earlier LivePage commit was `4d22921`. All services used installed dependencies and the same application source. The private app and server are excluded. See the [driver and fixture contract](bench/sandbox/README.md) and [individual samples](bench/sandbox/results.csv).

| Operation | Service | n | Median ms | p95 ms | CPU ms p95 | Peak anon MiB | Peak total MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Open existing URL | vite-sandbox | 120 | 538.7 | 623.3 | 1,418.8 | 1,764 | 5,886 |
| Open existing URL | LivePage before | 120 | 140.4 | 167.1 | 407.9 | 565 | 4,504 |
| Open existing URL | LivePage now | 120 | 86.3 | 105.1 | 231.6 | 556 | 4,563 |
| Prepare editor frame | LivePage now | 20 | 80.8 | 124.7 | 223.1 | 555 | 4,494 |
| Reveal prepared frame | LivePage now | 20 | 14.2 | 21.8 | 34.3 | 554 | 4,493 |
| Save and verify edit | vite-sandbox | 100 | 103.4 | 131.5 | 186.3 | 1,927 | 5,713 |
| Save and verify edit | LivePage before | 100 | 26.3 | 33.0 | 49.5 | 555 | 4,230 |
| Save and verify edit | LivePage now | 100 | 26.3 | 32.4 | 54.8 | 555 | 4,501 |
| Compile and write ZIP | Vite CLI + ZIP | 20 | 3,224.0 | 3,723.9 | 7,834.8 | 2,760 | 6,593 |
| Compile and write ZIP | LivePage before | 20 | 3,292.9 | 3,679.5 | 8,164.9 | 1,414 | 5,153 |
| Compile and write ZIP | LivePage now | 20 | 3,221.2 | 3,707.3 | 7,775.8 | 1,351 | 5,380 |
| First ZIP with production cache | LivePage now | 20 | 59.5 | 69.8 | 86.2 | 507 | 4,477 |
| Repeat ZIP | LivePage before | 20 | 56.1 | 74.0 | 78.9 | 844 | 4,655 |
| Repeat ZIP | LivePage now | 20 | 55.8 | 57.6 | 59.2 | 1,188 | 5,263 |

**The 100 ms target.** Opening an existing URL fell 37% against the previous commit, with 43% less CPU at p95. It missed the target by 5.1 ms. Of 120 opens, 107 finished in under 100 ms. Cached ZIP export and edits met it. A first production compilation still takes seconds. Compared with the previous commit, the full compile and ZIP p95 rose 0.8% and its CPU time fell 4.8%. Edit CPU rose from 49.5 to 54.8 ms. The total memory peak during compilation rose by 228 MiB while anonymous memory fell by 63 MiB.

**Why 186 ms for a running preview?** The earlier test opened the URL in a blank tab. Chrome still had to check assets, start a new document and run the application. In this sandbox, the earlier version revalidated 41 scripts and styles. We now give the verified initial assets private, versioned URLs. The entry, preloads and module imports agree on their versions. Edited pages use normal revalidation. For large React component collections on Vite 8.3 and 8.4 with no custom entry or output, the prepared preview groups the static entry graph and keeps dynamic imports separate. Production builds retain the project's settings.

In separate Chrome traces, the first page used three script and style resources, down from 41. Repeat opens fetched no script or stylesheet bytes from the server. Median inner DOMContentLoaded fell from 81.2 to 33.7 ms (20 and 35 traces). The median time from that event to our visibility check was still 44.0 ms. These timings overlap other browser work. React execution, style calculation, layout and the next animation frame still cost time.

In a separate test with 100 opens per case, removing the viewer’s entry and CSS preloads produced 102.2 ms p95 versus 101.3 ms with preloads. We kept the preloads. These diagnostic runs are separate from the service comparison.

**Opening from an editor.** Use [previewSlot](docs/api.md#preload-an-embedded-preview) on pointer entry or focus if the app may start before the click. In 20 trials the slot took 124.7 ms p95 to prepare, including a 405 ms first load. Once ready, revealing it and checking the same live node after one animation frame took 21.8 ms p95. We checked the hit target through both frames and verified that a subsequent edit reached the displayed app. The warmup runs application code and consumes resources. The reveal time excludes that work.

**Why four seconds for the first ZIP?** The old cache held an editable preview. A deployment needs different URLs and excludes the preview runtime. A fresh export ran the project's Vite production compiler, sent the output to Rust and wrote the ZIP. The new worker streams large outputs using UTF-8 byte lengths. This avoids turning every output file into an escaped JSON string. It leaves Vite's transform and bundling work intact.

**Move compilation to the builder** when the original revision will be downloaded repeatedly.

```sh
livepage cache ./app --build --json
# Use the returned path for FILE.lp on a host with matching dependencies.
livepage build ./app --cache FILE.lp --zip ../site.zip
```

One preview preparation took 5.11 s and produced a 6.76 MB file. Adding the production output to that cache took 3.00 s and increased it to 12.76 MB. Looking up the same prepared cache took 18.7 ms. Preparing both outputs in an empty directory took 8.13 s and produced the same digest. These one-off setup timings exclude Chrome. A normal preview cache still skips the extra production build. The prepared export only applies to the unchanged default-base build. Omit `--cache` to build the current checkout, or use the workspace build API after edits.

**How we measured.** Each path used 20 blank-tab navigations followed by a separate 100-open run. We kept both sets. One additional vite-sandbox process timed out during the initial Chrome check before recording a sample. We restarted it and completed the 100 opens. The visible-page times below include a new process, a writable project or workspace and a navigation in already running Chrome. They are ranges across three launches per service. For the independent viewer comparison we turned off LivePage's extra inspection browser with `LIVEPAGE_BROWSER_WARM=0`. Chrome checked exact rendered text, visibility and layout width on localhost. The measurement ends before display scanout.

| New process to | vite-sandbox | LivePage before | LivePage now |
| --- | ---: | ---: | ---: |
| Server ready, ms | 1,366–1,680 | 32–54 | 44–70 |
| Visible page, ms | 4,329–6,417 | 223–624 | 267–624 |

Each service received 100 file edits with fsync, 20 each for text, component logic, calling an imported helper, removing it and reintroducing it. The visibility check precedes the LivePage saved-revision check. SQLite WAL used FULL sync. There were no reloads during these edits.

The browser and preview service stayed running for builds. Each first ZIP used a fresh CLI process, empty release directory and new destination. Repeats used another process with the last directory and destination. The comparison service has no equivalent release ZIP operation. We ran the app's Vite CLI and timed it through directory output (3,629.6 ms p95), then included a separate Python ZIP_STORED step for the ZIP comparison. Vite and LivePage have different asset settings. All ZIPs passed CRC and index checks. The retained LivePage ZIPs from the earlier revision, fresh production compile and prepared export matched byte for byte (406 files, 15,474,333 bytes).

CPU is the p95 change in Linux cgroup CPU time across cores, in milliseconds. Memory is the maximum sampled cgroup usage in MiB, including Chromium, the driver, service and child processes. Total includes filesystem cache that can persist between tests. Anonymous memory helps separate that effect. We sampled before and after each operation and every 25 ms in between. Short peaks may be missed. Percentiles use nearest rank.

## Preview and durable edits in a real sandbox

29 December 2026 · [Sample times in CSV](bench/sandbox.csv) · [Run a warm pool](docs/vite-workspaces.md#choose-the-working-set)

**The warm sandbox met the 100 ms target. A fresh viewer missed it.** Creating a writable workspace and checking the preloaded page took 14.6 ms p95. The first edit changed React logic and added an import. Confirming both the browser result and the saved revision took 50.6 ms p95 for direct writes and 52.7 ms for HTTP edits. An independent browser still had to load and execute the application.

The test ran in one new Miaoda development sandbox with four vCPUs, 8 GiB, local block storage, Node 24.22.3 and Chromium 156. The original screenshot's pod and app were unavailable. We used Field Notes, a real React 18.3.1 app with Vite 8.3.8, Tailwind 3.4.19, SVG imports and the Miaoda tagger. The original used Vite 8.4.6. The private app and service code are excluded from this repository.

| Operation | Samples per path | vite-sandbox p95, ms | LivePage p95, ms |
| --- | ---: | ---: | ---: |
| New process to server ready | 3 / 20 | 1,353–1,732 range | 49.1 |
| New process to visible app in running Chrome | 3 / 20 | 4,212–5,374 range | 290.8 |
| Same URL from a blank tab, server running | 20 | 621.0 | 185.8 |
| New writable workspace to visible app in independent Chrome | 20 | — | 262.9 |
| New writable workspace to first check in prewarmed Chrome | 20 | — | 14.6 |
| Repeat sandbox DOM check | 20 | — | 6.4 |
| File write to visible label | 20 | 150.8 | 30.6 |
| Change component logic using current search state | 20 | 117.7 | 33.9 |
| Change the argument of an imported helper | 20 | 128.2 | 30.7 |
| Remove the import and restore local logic | 20 | 116.2 | 29.3 |
| Reintroduce the import | 20 | 122.9 | 29.9 |
| All five file edit groups to visible content | 100 | 131.8 | 30.6 |

**How to interpret startup.** Both services used installed dependencies and an already running, separate Chromium for the viewer comparison. The baseline used the sandbox image's vite-sandbox server with its normal proxy and Vite configuration in development mode. Project sync was disabled. LivePage used a prepared cache, a fresh journal per start and `LIVEPAGE_BROWSER_WARM=0` for this viewer test. Server ready means a successful HTML HEAD for vite-sandbox or a private connection record for LivePage. The visible test includes workspace creation. It checks exact text, visibility and positive layout width via CDP, immediately and then each animation frame. It does not time display scanout or a public network round trip. Both services finished the 100 edits without a viewer reload. Times use nearest-rank p95. The three-start runs report ranges.

**Where the time goes.** `livepage cache app --vite --refresh` took 4.66 s once and produced a 6.76 MB file. Splitting a 16.6 MB preview across four bounded decode jobs reduced median process readiness from 53.1 to 32.1 ms across two 20-start runs. A browser trace still showed more than 20 requests for modules, including React DOM and math rendering. A warm navigation spent about 82 ms in the inner document before DOMContentLoaded. Mounting the UI and the next visibility check took additional time. Preloading another 12 JS dependencies in the viewer changed warm navigation from 185.8 to 184.6 ms p95 but increased process-to-visible p95 from 290.8 to 323.0 ms. We dropped that change.

**Durability.** The same driver wrote and synced the TSX file on both services. The LivePage runs then checked `savedRevision` after each visible change. The journal used SQLite WAL with FULL sync. The HTTP run used `PATCH /v2/source`. The inspector run submitted complete changes through the editor and used the service's own sandbox browser. The initial edit imported an existing, previously unused sibling TypeScript file without an extension. The function read the live search state and called the imported helper. The next 100 changes used the last workspace. Each change had a unique expected label, with 65 ms between changes.

| Path | First edit, 20 workspaces | Next 100 edits | All 120 edits |
| --- | ---: | ---: | ---: |
| Direct file, browser and revision confirmed, p95 ms | 50.6 | 32.8 | 43.3 |
| HTTP edit, browser and revision confirmed, p95 ms | 52.7 | 34.4 | 48.1 |
| Editor with sandbox Chrome and revision confirmed, p95 ms | 53.8 | 37.6 | 48.1 |

A pool can lend one mounted page to an unnamed workspace, including one requesting files. We allowed 650 ms between closing that workspace and requesting the next one. This measures sequential arrivals after warmup. Starting the service and its own Chrome together took 757–824 ms in three runs. Simultaneous arrivals, arbitrary project transforms and slow durable volumes can exceed the target. Unrecognized module changes still use the project's Vite server.

**Production ZIP.** A pinned build validates the full cache digest and reads the source and environment without decompressing the preview. The first export still ran Vite and took 4.00 s. Three stock Vite directory builds took 3.06–3.31 s with different asset settings. Repeated pinned ZIP exports to the same destination went from 103.8 to 72.5 ms p95. Writing a new destination went from 101.3 to 78.3 ms p95. Each comparison used 20 fresh CLI processes per case. The pinned, explicit Vite and automatic LivePage exports had identical SHA-256 hashes. These results apply to unchanged releases. They do not measure production builds after a source change.

**Recovery and export after a real edit.** After LivePage reported saved revision 1, the test sent SIGKILL to the server, restarted it on the same journal and reopened the same workspace ID. It verified the exact TSX bytes, revision and visible result. Building the recovered revision and downloading the first 15,474,404-byte production ZIP took 3.91 s. The ZIP contained the changed marker. Twenty further build requests and full loopback downloads matched its hash and took 59.3 ms p95.

The CSV records cumulative milliseconds from the start of each operation. The previous-cache and zip-previous rows use the older cache layout. The extra-preload rows cover the discarded preloading experiment. `write_ack_ms` covers file sync or the HTTP response. `revision_confirmed_ms` includes checking the browser and reading the saved revision. A blank field means the operation did not measure that event. The five edit groups compare identical source changes. The separate first-edit test covers new LivePage workspaces only.

## Earlier local checks on the external T7

29 December 2026 · Apple M1, 16 GiB, external T7, Chrome 159.0.8154.113. The native compatibility check uses 18 fixtures. The Vite workflow uses two fixtures. The broader comparison uses 100 generated apps. Earlier results cover seven Miaoda projects and [30 pinned public projects](bench/projects.json).

### Cached label changes under disk load

29 December 2026 · React 18.3.1 · Vite 8.3.8 · Node 24.22.2 · Chrome 159 · external T7

This is a local reproduction using Field Notes. The original pod and its Vite 8.4.6 app were unavailable. The reported ranges imply a 1.33–1.94× improvement in warm startup to visible text and a 5.75–14.07× improvement in browser navigation alone. Later edits took 1.97–3.11× as long as the reported Vite sandbox baseline. These are bounds from independent ranges. They cannot identify how much of the request time was spent inside Vite.

Compared with `398da62`, the new server accepts the same 6.76 MB Vite cache. The configuration includes React, SVG imports and the Miaoda tagger. Previously the first API edit started a development server and replaced the iframe. Asking for files started Vite before the workspace opened. The updated server kept the compiled page for all 24 text changes. It checked the original JSX context and compiled binding. That revision still deferred changes outside this text rule to Vite. The sandbox results above include the later component and import changes.

| Time in ms, median (min–max) | Previous LivePage | Updated LivePage |
| --- | ---: | ---: |
| Process to visible text, empty workspace request | 655 (134–2,066) | 285 (131–3,036) |
| First saved API edit to visible text | 14,867 (10,159–16,179) | 61 (47–2,623) |
| Later saved API edits to visible text | 121 (114–333) | 2.3 (1.9–93) |
| Process to visible text, one writable file | 5,183 (4,296–5,839) | 293 (281–307) |
| First direct write to visible text | 158 (134–331) | 22 (19–30) |
| Later direct writes to visible text | 121 (112–548) | 33 (16–34) |
| Process to first text check, fresh sandbox Chrome | 800 (784–2,786) | 764 (702–799) |

Each pair used a new server and journal. Three pairs alternated order for each workspace mode. One running Chrome opened each workspace URL with the internal browser off. After the first visible label, each run changed that label four times and verified the final saved revision. The browser probe checked exact text, visibility and layout. Each API call also checked its saved revision. Direct writes include watcher delay. The last row used three separate pairs with the built-in browser enabled. These samples do not establish p95. Concurrent disk work varied sharply. Two earlier attempts failed to display the old Vite page within 30 seconds and are excluded. One host stall delayed a simple version check through the test launcher for 105 seconds.

**Storage can still dominate.** In a separate run through the user preview URL, first saved API changes took 33–2,193 ms. Rendering took at most 3.0 ms. Journal setup reached 1,190 ms and its first FULL sync reached 996 ms. The three first direct writes took 15–27 ms. Starting a single workspace with `serve DIR --cache FILE.lp` overlaps journal creation with page load. First saved API edits in that viewer took 6–51 ms. In a separate single-workspace run under heavier I/O, the built-in browser rechecked the mounted page in 2.7–6.7 ms but a FULL sync took up to 2,113 ms. Keep the process running and use a durable local volume for `LIVEPAGE_STORE`. See [stage timings](docs/vite-workspaces.md#choose-the-working-set).

For streaming output, three runs through the user preview URL showed the first draft in 5.7–6.4 ms and later drafts in 1.8–3.0 ms. Saving four drafts as one revision took another 38–47 ms. The [explicit save](docs/api.md#editor) verifies the last revision. A draft alone is volatile.

**Exports.** A first cache ZIP took 3.04 s. Repeating it took 399 ms. Two explicit Vite ZIPs took 0.66–3.75 s, automatic ZIPs took 2.48–3.87 s and the stock Vite CLI took 1.94–2.09 s without ZIP packaging. All LivePage exports contained the same 406 files with matching contents. Stock Vite used root URLs and emitted 59 additional font files. LivePage used relative URLs and embedded the fonts in CSS. These runs show reuse on a repeat export. They do not establish a first-build advantage.

## 100 React and Vue applications

29 December 2026 · [Per-app CSV](bench/compat/results.csv) · [Sources and prompts](dataset/README.md) · [How to repeat](bench/compat/README.md)

### Lucide, Sass and Tailwind cold starts

29 December 2026 · Apple M1, 16 GiB, external T7 · Node 24.22.2 · Vite 8.4.0 · Rolldown 1.3.4 · Chrome 159.0.8154.113

**Cold startup and the first Vite build still miss 100 ms p95.** In the comparison set, all 300 Chrome workflows passed. All 100 Rust previews stayed on Rust and all 100 optimized Vite previews kept the prepared page through the first edit. Both engines met the target for cached launch, saved and visible edits and repeat exports. See [contention and retries](#contention-and-retries) for the original pass and how the comparison set was selected.

Compared with the [previous run](https://github.com/wolvever/livepage-rs/blob/8c6663e678de747c6c26343cd3f634938d20043e/bench/compat/results.csv), Rust cold page p95 fell from 260.0 to 151.0 ms. Optimized Vite cold page p95 fell from 528.3 to 517.1 ms and first export p95 fell from 200.9 to 187.6 ms. The Vue half improved from 247.3 to 128.2 ms for the first export. The React half regressed from 187.4 to 215.3 ms.

Combined CPU p95 fell from 1917.8 to 1696.5 ms on Rust and from 2482.7 to 2204.3 ms on optimized Vite. Both are below the earlier 1808.8 and 2445.3 ms before the CPU increase. Stock Vite also improved from 3548.4 to 3252.6 ms. This comparison cannot attribute the whole change to LivePage. Peak total memory p95 rose 2.3 MiB on Rust and fell 9.9 MiB on optimized Vite. Chrome alone fell 2.5 and 2.6 MiB respectively.

**What changed**

* Rust checks the installed Lucide React entry and export map. For direct named icons it can resolve just the public icon modules, including aliases. A namespace import, unsupported layout or project path mapping keeps normal esbuild resolution. For eligible Vite configurations the project’s Rolldown can skip unused re-exports. Enabling this for every app changed the output hash on a Vue Query app during development. The setting now requires a named Lucide import and excludes Vue source trees.
* For flat SCSS rules with simple variables, literal colors and integer dimensions, Rust can produce the CSS directly. More complex styles still load Sass. Vite continues to use its project stylesheet pipeline.
* The LivePage install step can build a table of common utility rules with the installed Tailwind compiler. At runtime the native path checks compiler inputs, including the stock theme, and uses the project’s extractor. Custom settings, unknown utilities, mixed stylesheets or missing data go to the normal compiler.
* Vue edits have their own embedded compiler queue. For a local prepared Vue edit, Vite imports can run while the embedded compiler checks the component. Later edits can reuse the embedded compiler even if the production worker is busy. Viewing a prepared page alone still needs no Node process.

**Where the time went** · Five launches per app, median ms, new local checkout with installed dependencies. The server timer ends at the first ready response. These separate profiles exclude Chrome and the load generator. The earlier column is the [previous profile](https://github.com/wolvever/livepage-rs/blob/8c6663e678de747c6c26343cd3f634938d20043e/PERF.md#first-page-export-and-graph-memory). Graph time includes stylesheet transforms. Dependencies include verification or bundling. Stage medians need not sum to the server median.

| App | Earlier server | New server | Graph | Dependencies | Utility CSS |
|---|---:|---:|---:|---:|---:|
| Icon catalogue · Lucide | 164.8 | 38.2 | 0.3 | 27.9 | 0.0 |
| Meal planner · SCSS | 180.0 | 24.1 | 13.9 | 1.1 | 0.0 |
| Panel designer · Tailwind | 205.1 | 54.4 | 40.8 | 0.9 | 3.3 |
| Shift register · React | 10.4 | 10.0 | 0.3 | 0.9 | 0.0 |
| Solar stations · Vue | 26.2 | 24.1 | 14.2 | 1.1 | 0.0 |

**Cold CPU check** · Six paired runs per app, alternating which version went first. Each started a fresh Rust server on a separate checkout with the corresponding JS helpers. The controller sampled the process tree from launch until the first ready response, including compiler children. These medians exclude Chrome and the load process. Memory sampling at 25 ms can miss fast peaks.

| App | Ready ms | CPU ms | Sampled peak MiB |
|---|---:|---:|---:|
| Icon catalogue | 153.3 → 37.5 | 258.9 → 40.2 | 158.9 → 44.0 |
| Meal planner | 166.3 → 24.1 | 180.4 → 23.6 | 111.9 → 34.9 |
| Panel designer | 194.5 → 56.7 | 275.4 → 58.5 | 95.5 → 48.5 |

**The same three apps under load** · One observation per app per run in ms, including the live backend and Chrome in the page clock. Earlier → current values use the [prior CSV](https://github.com/wolvever/livepage-rs/blob/8c6663e678de747c6c26343cd3f634938d20043e/bench/compat/results.csv).

| App | Rust cold page | Optimized Vite cold page | First Vite export | Repeat Vite export |
|---|---:|---:|---:|---:|
| Icon catalogue | 670.7 → 109.9 | 460.4 → 291.5 | 187.4 → 86.6 | 51.5 → 13.4 |
| Meal planner | 238.4 → 72.2 | 467.8 → 439.0 | 247.3 → 192.6 | 30.7 → 9.5 |
| Panel designer | 258.6 → 170.5 | 933.2 → 804.6 | 235.1 → 187.6 | 13.9 → 9.1 |

**Timing across all 100 apps** · Median / p95 in ms. P95 is the 95th sorted value across projects. The cold clock includes cache preparation for optimized Vite. The cached clock starts a new server in that checkout. Both end when Chrome shows the expected heading and revision and enables an action with live backend data. Each navigation gets a fresh context in a running Chrome process. Installation and browser launch are outside these clocks.

| Engine | Cold page | Cached page | Visible edit | Saved and visible | First export | Second export | Second edit to files |
|---|---:|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 74.6 / 151.0 | 57.0 / 69.3 | 38.7 / 56.4 | 38.7 / 56.4 | 8.6 / 10.3 | 8.6 / 11.7 | 98.0 / 158.9 |
| LivePage optimized Vite | 309.9 / 517.1 | 60.3 / 80.3 | 38.5 / 54.8 | 38.8 / 54.8 | 100.0 / 187.6 | 9.8 / 14.3 | 122.8 / 176.4 |
| Stock Vite | 382.4 / 652.7 | 307.6 / 423.1 | 74.5 / 142.7 | — | 182.8 / 250.3 | 181.9 / 206.6 | 331.3 / 432.6 |

The first direct edit must become visible and match the FULL save receipt. Each export clock covers the CLI and file writes. The second export uses another source change and an empty output directory. The longer second edit to files interval includes the browser check, backend action, receipt or stock Vite shutdown, and file export. An idle graph can start a build at save time. Chrome verifies both exported revisions.

**Resource use** · Median / p95. The first window starts at cached launch and ends after Chrome verifies the first export. The second starts when reopening the preview and ends after checking the second export. For each app the combined row sums CPU time and uses the larger peak for each memory column.

| Engine | Window | CPU ms | Peak Chrome MiB | Peak LivePage MiB | Peak total MiB with Chrome |
|---|---|---:|---:|---:|---:|
| LivePage Rust | First | 665.7 / 747.5 | 152.4 / 156.3 | 7.5 / 8.9 | 385.0 / 422.0 |
| LivePage Rust | Second | 883.7 / 963.5 | 152.9 / 157.2 | 7.7 / 9.3 | 387.6 / 418.9 |
| LivePage Rust | Combined | 1551.2 / 1696.5 | 153.2 / 157.4 | 7.7 / 9.3 | 388.6 / 424.8 |
| LivePage optimized Vite | First | 965.2 / 1112.9 | 156.9 / 160.3 | 86.2 / 103.6 | 458.6 / 495.2 |
| LivePage optimized Vite | Second | 1011.5 / 1127.4 | 156.6 / 159.4 | 97.2 / 122.8 | 480.1 / 518.5 |
| LivePage optimized Vite | Combined | 1980.6 / 2204.3 | 157.1 / 160.3 | 97.2 / 122.8 | 480.1 / 518.5 |
| Stock Vite | First | 1321.7 / 1534.0 | 160.9 / 172.8 | — | 476.9 / 562.1 |
| Stock Vite | Second | 1527.2 / 1756.7 | 159.9 / 172.5 | — | 475.4 / 564.5 |
| Stock Vite | Combined | 2843.2 / 3252.6 | 161.0 / 173.4 | — | 478.4 / 565.6 |

Totals include Chrome, the controller, backend, server and build processes. Physical memory samples at 25 ms intervals can miss short spikes. Cold preparation and the [load process](bench/compat/load.py) are outside these two windows. The load process repeatedly synced a private 64 KiB file and used the remainder of each 50 ms interval for CPU work. The first full pass included a 91-second pause between rounds with that process running. It completed 16,291 syncs over 878.5 seconds with 622.5 CPU seconds. The four-round replay completed 8,874 syncs over 451.1 seconds with 419.5 CPU seconds.

**Apps under 100 ms** · Count out of 100

| Engine | Cold page | Cached page | Saved and visible | First export | Second export | Second edit to files |
|---|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 66 | 100 | 100 | 100 | 100 | 54 |
| LivePage optimized Vite | 0 | 96 | 100 | 49 | 100 | 7 |
| Stock Vite | 0 | 0 | — | 0 | 0 | 0 |

**Correctness** · The [independent comparison](bench/compat/equivalence.mjs) checked every output filename and byte against clean Vite builds with matching base and asset options. All 200 revisions matched. All 100 repeat exports retained their graph in this separate check.

**Remaining costs** · Optimized Vite still compiles a preview and a separate production build. Preparing the cache alone took 251.9 / 398.3 ms median / p95. Panel designer spent 742.2 ms preparing a preview and 804.6 ms reaching a usable page. The utility table speeds up the native path only. The slowest first Vite exports were Metrics studio (222.1 ms), CAD estimates (215.9 ms) and Custom controls (215.3 ms). Slow Rust cold pages included Trail marker (313.9 ms) and Notification center (258.9 ms). These are individual observations. The isolated server profiles omit the browser and concurrent disk work.

#### Contention and retries

The first 20-app pass overlapped another build. The one-minute load average peaked at 73.5. We stopped at the round boundary. Cold page p95 was 283.9 / 1496.8 / 1471.8 ms for Rust, optimized Vite and stock Vite. All 60 workflows finished.

On the next full pass, a process count taken every 10 seconds found other Rust compilers during rounds 1–4. The table below shows the complete pass, including those overlaps. Both LivePage engines passed all 100 apps. Stock Vite timed out waiting for Order desk during its second live edit. First-window p95 uses all 100 apps. For stock Vite, the second export and combined resource columns use the 99 complete workflows.

| First full pass | Cold page ms | Cached page ms | Saved and visible ms | First export ms | Second export ms | Combined CPU ms | Total MiB with Chrome |
|---|---:|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 258.9 | 180.1 | 88.5 | 32.5 | 28.7 | 2493.2 | 413.1 |
| LivePage optimized Vite | 1175.1 | 142.9 | 126.8 | 393.5 | 52.4 | 3168.9 | 514.6 |
| Stock Vite | 1205.9 | 859.5 | — | 699.0 | 734.2 | 5034.0 | 577.1 |

The [comparison CSV](bench/compat/results.csv) uses the next run of every app and engine in rounds 1–4 and the original fifth round. The timeout remained five seconds. Order desk passed the replay. No competing Rust compiler appeared in the samples for these 80 replays or the original fifth round. Other system load can vary. The release binary checksum stayed constant.


### First page, export and graph memory

[Earlier per-app data](https://github.com/wolvever/livepage-rs/blob/8c6663e678de747c6c26343cd3f634938d20043e/bench/compat/results.csv)

29 December 2026 · Apple M1, 16 GiB, T7 · Node 24.22.2 · Vite 8.4.0 · Rolldown 1.3.4 · Chrome 159.0.8154.113

**All 300 Chrome workflows passed on the first attempt.** Each engine ran 50 React and 50 Vue apps with a live Node backend, two direct edits and two production exports. Every Rust entry stayed on Rust. Every prepared Vite session kept its prepared preview. The binary checksum stayed constant across all five rounds.

**Both LivePage engines met 100 ms p95 for cached startup, durable first edit and repeat export.** Rust also met it for the first export. Both missed cold startup. The optimized Vite first export and the full second edit through written files also exceeded 100 ms p95.

Compared with the [previous run](https://github.com/wolvever/livepage-rs/blob/96095f8c4d0afed4a082177d72211ec09776fb21/bench/compat/results.csv), optimized Vite cache preparation fell from 401.4 / 613.0 to 271.8 / 447.9 ms median / p95. It was faster on 83 apps. React's median dropped from 427.9 to 282.8 ms and Vue's from 261.4 to 240.1 ms. Cold page p95 fell from 697.1 to 528.3 ms. First and repeat export p95 fell from 234.8 to 200.9 ms and from 37.4 to 17.2 ms. Their medians rose by 1.4 and 1.2 ms.

**Regressions.** Rust cold page p95 rose from 234.5 to 260.0 ms. Saved and visible edit p95 rose from 42.4 to 58.1 ms on Rust and 54.3 to 62.8 ms on optimized Vite. Combined CPU p95 rose from 1808.8 to 1917.8 ms on Rust and from 2445.3 to 2482.7 ms on optimized Vite. Peak total memory p95 fell from 430.2 to 422.5 MiB and from 549.2 to 528.4 MiB respectively. Chrome alone rose by 0.6 and 0.1 MiB. Load varies across runs. These comparisons cannot assign a cause to each change.

**What changed**

* Rust stores a short reference for an exact match to an embedded React or Vue runtime. The cache stamp includes both runtimes. Other bundles retain their full bytes. Existing native caches rebuild once.
* A prepared preview can reuse the loaded Vue compiler at the same version. Optional React imports run only when a page needs them. For an unused Lucide namespace, the preview can load its single bundled file instead of traversing the icon modules. Explicit source imports keep the project resolution. A plain standalone Vite 8 module can skip config bundling. A single CSS preprocessor can share the compiler process.
* LivePage checks simple literal transforms and the default Tailwind 3.4 utilities before advancing a production graph. It starts fresh when a utility changes. See [reuse limits](docs/vite-workspaces.md#which-work-can-stay-warm).
* For the standard memory budget the build worker uses 2 MiB V8 semi-spaces unless the caller sets them. It releases the worker after five idle seconds. A later edit can require a new worker. On one separate Solar stations replay, the LivePage process tree measured 89.8 MiB shortly after export and 9.2 MiB after 6.2 more seconds. The previous binary measured 84.2 MiB at both checks. Both used the same current JS files. These samples exclude Chrome and describe idle retention only.

**Timing** · Median / p95 in milliseconds. Each engine ran each app once. P95 is rank 95 across the 100 apps. Each cold start uses a new checkout with installed packages. Optimized Vite includes `cache --vite`. The next start uses the same checkout and a new server. A fresh context in running Chrome must display the right revision, fetch backend data and enable the control. These clocks exclude installing packages and launching Chrome.

| Engine | Cold page | Cached page | Visible edit | Saved and visible | First export | Second export | Second edit to files |
|---|---:|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 90.2 / 260.0 | 60.1 / 77.5 | 40.0 / 57.6 | 40.0 / 58.1 | 9.6 / 13.5 | 9.4 / 14.8 | 104.5 / 174.5 |
| LivePage optimized Vite | 330.1 / 528.3 | 65.8 / 86.5 | 37.5 / 60.4 | 37.5 / 62.8 | 122.6 / 200.9 | 11.3 / 17.2 | 148.2 / 214.2 |
| Stock Vite | 413.6 / 594.6 | 328.4 / 453.7 | 70.7 / 142.4 | — | 190.4 / 260.7 | 194.0 / 263.5 | 371.4 / 476.7 |

The saved edit waits for the direct write, visible update and matching FULL receipt. Each export timer covers the CLI call through completed files. The second export uses a new edit and an empty output directory. The longer second edit to files interval includes the direct write, browser check, backend action, receipt or stock Vite shutdown, and export. An idle worker can start work on the saved edit before the export command. Chrome also runs both exports.

**Resource use** · Median / p95. For each app the combined row sums CPU and takes the higher peak for each memory column across both windows. The first window runs from cached startup through the first exported page check. The second runs from reopening the preview through the second exported page check.

| Engine | Window | CPU ms | Peak Chrome MiB | Peak LivePage MiB | Peak total MiB with Chrome |
|---|---|---:|---:|---:|---:|
| LivePage Rust | First | 725.0 / 828.6 | 152.0 / 159.0 | 7.5 / 9.0 | 385.1 / 417.1 |
| LivePage Rust | Second | 938.2 / 1076.0 | 152.9 / 158.9 | 7.8 / 9.4 | 386.6 / 414.9 |
| LivePage Rust | Combined | 1668.0 / 1917.8 | 153.6 / 159.9 | 7.8 / 9.4 | 387.2 / 422.5 |
| LivePage optimized Vite | First | 1017.9 / 1212.5 | 156.8 / 162.4 | 87.6 / 108.0 | 460.9 / 501.9 |
| LivePage optimized Vite | Second | 1110.6 / 1279.1 | 156.7 / 162.6 | 111.4 / 137.0 | 480.9 / 528.4 |
| LivePage optimized Vite | Combined | 2128.6 / 2482.7 | 157.1 / 162.9 | 111.4 / 137.0 | 480.9 / 528.4 |
| Stock Vite | First | 1406.3 / 1704.4 | 159.4 / 173.3 | — | 472.9 / 559.8 |
| Stock Vite | Second | 1630.1 / 1915.6 | 159.4 / 171.1 | — | 470.8 / 564.8 |
| Stock Vite | Combined | 3036.7 / 3548.4 | 160.1 / 173.4 | — | 473.6 / 565.5 |

Total physical memory includes the controller, backend, serving and build processes, and Chrome. The 25 ms sampler can miss short peaks. Cold preparation and the separate [load process](bench/compat/load.py) are outside these windows. The load process synced a private 64 KiB file every 50 ms and used the remaining time for CPU work. It completed 11,957 syncs in 603.8 seconds with 527.4 CPU seconds.

**Apps under 100 ms** · Count out of 100

| Engine | Cold page | Cached page | Saved and visible | First export | Second export | Second edit to files |
|---|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 58 | 99 | 96 | 100 | 100 | 36 |
| LivePage optimized Vite | 0 | 98 | 99 | 33 | 99 | 9 |
| Stock Vite | 0 | 0 | — | 0 | 0 | 0 |

**Production correctness.** The [independent output check](bench/compat/equivalence.mjs) compared both revisions of all 100 projects with clean builds under matching production options. All 200 matched in filenames and bytes. All 100 second exports kept their graph, up from 96. The four previously excluded cases had these repeat export times in the Chrome run.

| App | Change eligible for reuse | Previous ms | Current ms |
|---|---|---:|---:|
| Badge printer | Literal PostCSS declaration | 61.5 | 11.6 |
| Pricing console | Literal virtual module | 55.3 | 9.1 |
| CAD estimates | Literal source replacement | 42.8 | 17.2 |
| Panel designer | Stable Tailwind utility set | 45.4 | 13.9 |

**Remaining costs.** Vite still needs an initial preview build and a separate deployable build without preview bindings. Stylesheet inspector and Workspace navigator spent 3846.7 and 2843.3 ms preparing their caches. Backup console was the only optimized repeat export above 100 ms at 162.3 ms. The timed run retains those samples. Filesystem delays can cause a regular build. The graph count is from the separate correctness check.

**Rust cold profile.** After the loaded run, five paired launches per app alternated the previous and current release binaries on fresh local checkouts with the same JS helpers. These medians measure process launch through server readiness, excluding Chrome and background load. The dependency column includes verification or bundling. Graph time includes source and style transforms. The isolated launches did not reproduce the large loaded delays for Zustand and RxJS. Lucide, SCSS and Tailwind still exceeded 100 ms before navigation.

| App | Previous server ms | Current server ms | Current graph ms | Current dependencies ms | Current utility CSS ms |
|---|---:|---:|---:|---:|---:|
| Shift register | 10.3 | 10.4 | 0.3 | 0.9 | 0.0 |
| Solar stations | 25.0 | 26.2 | 14.6 | 1.1 | 0.0 |
| Warehouse pick list | 30.8 | 30.7 | 0.3 | 20.3 | 0.0 |
| Altitude readings | 60.8 | 61.6 | 15.1 | 36.0 | 0.0 |
| Metrics studio | 51.4 | 46.3 | 0.4 | 35.3 | 0.0 |
| Icon catalogue | 179.2 | 164.8 | 0.3 | 154.3 | 0.0 |
| Meal planner | 207.7 | 180.0 | 169.2 | 1.2 | 0.0 |
| Panel designer | 203.5 | 205.1 | 101.2 | 1.0 | 90.7 |

### Incremental production exports

[Earlier data for this section](https://github.com/wolvever/livepage-rs/blob/96095f8c4d0afed4a082177d72211ec09776fb21/bench/compat/results.csv)

29 December 2026 · Apple M1, 16 GiB, T7 · Node 24.22.2 · Vite 8.4.0 · Rolldown 1.3.4 · Chrome 159.0.8154.113

**All 300 workflows passed on the first attempt.** Each engine ran 50 React and 50 Vue apps. Chrome checked two edits and both production exports against a live Node service. Every Rust entry stayed on Rust. Every optimized Vite entry stayed on its prepared preview. The release binary checksum matched before and after all five rounds.

**The 100 ms p95 target held for cached startup, durable first edits and repeat exports on both LivePage paths.** Only Rust met it for the first export. Neither path met it for a cold page. Optimized Vite first export dropped from 390.8 to 234.8 ms p95, a 40% decrease. The second export took 37.4 ms p95. Starting at the second edit and including the live browser checks gave 230.8 ms p95.

**Why the previous build took 391 ms.** The [old CSV](https://github.com/wolvever/livepage-rs/blob/b4f6022a44aafb3b142a9a190ee42c7c70958c49/bench/compat/results.csv) puts Meal planner at rank 95. Its Vue component uses SCSS. The first export after the edit took 390.8 ms in LivePage and 380.1 ms in stock Vite. The prepared preview uses editing bindings and `/site/` URLs. Deployment needs a separate production compile. The previous worker retained the checkout and Vite configuration between exports, but Vite closed the bundle after each build. The first request also paid for Node, Vite imports, config evaluation and CSS processing. That CSV did not time those stages individually. In the new run Meal planner took 242.4 ms for the first export and 10.9 ms for the second. The second edit through completed files took 187.7 ms.

In a separate replay of this app with the previous worker, five fresh Node processes spent a median 29.2 ms importing Vite, 1.5 ms creating the private checkout, 44.8 ms resolving the configuration and 129.0 ms compiling. That profile uses the same source with a local Node service, cached Node bytecode and no background load. It excludes process startup, CLI transport and disk export. These times explain the main costs, and cannot reconstruct the exact historical sample.

**What changed.** On a small local prepared page, LivePage can start loading the compiler after the first completed component edit. It leaves the project config and build hooks for an explicit export. The first eligible Vite build keeps one Rolldown production graph in a private directory. After that export an idle graph may process one local save of up to 256 KiB. This overlaps the compile with the browser checks. The worker verifies the changed source bytes in the transform step before accepting the next complete output. If the input check fails or a filesystem event is late, it uses the regular builder. Filesystem delays and final linking still affect latency. [Limits and controls](docs/vite-workspaces.md) describe eligible projects and worker lifetime.

The Rust path can skip dependency bundling for a shared install when the embedded runtime covers the requested framework exports. LivePage checks the input files and package manifests against their build-time digests. A mismatch, nested dependency, alias configuration or additional library keeps the project bundler in use. Prepared React previews also skip loading the Vue compiler.

**One measurement per app and engine.** Values are median / p95 in milliseconds unless a column gives memory units. P95 is the 95th sorted value across apps. The cold clock includes a new checkout's first server launch and, for optimized Vite, `livepage cache --vite`. The cached clock starts a new server in that checkout. Both end at a visible heading, correct version and enabled control with data from the Node service. Each navigation uses a fresh context in running Chrome. Dependency installation and Chrome launch are outside these timers.

| Engine | Cold page | Cached page | Visible edit | Saved and visible | First export | Second export | Second edit to files |
|---|---:|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 82.5 / 234.5 | 57.7 / 76.4 | 39.8 / 42.4 | 39.8 / 42.4 | 8.9 / 12.1 | 8.8 / 12.4 | 99.8 / 159.4 |
| LivePage optimized Vite | 455.4 / 697.1 | 63.5 / 83.1 | 36.6 / 54.3 | 36.6 / 54.3 | 121.2 / 234.8 | 10.1 / 37.4 | 146.7 / 230.8 |
| Stock Vite | 404.5 / 539.3 | 317.1 / 444.5 | 90.3 / 142.0 | — | 186.6 / 291.0 | 185.8 / 252.3 | 375.6 / 487.8 |

Optimized Vite spent 401.4 / 613.0 ms preparing the preview cache on a cold checkout.

Resource use from cached launch through the first production check

| Engine | CPU ms | Peak Chrome MiB | Peak LivePage MiB | Peak total MiB with Chrome |
|---|---:|---:|---:|---:|
| LivePage Rust | 684.9 / 789.8 | 153.4 / 158.6 | 7.8 / 9.0 | 394.0 / 425.8 |
| LivePage optimized Vite | 982.2 / 1190.5 | 158.6 / 162.3 | 91.7 / 116.1 | 473.0 / 511.2 |
| Stock Vite | 1337.2 / 1709.8 | 159.4 / 173.0 | — | 476.9 / 561.7 |

Resource use from reopening the preview through the second production check

| Engine | CPU ms | Peak Chrome MiB | Peak LivePage MiB | Peak total MiB with Chrome |
|---|---:|---:|---:|---:|
| LivePage Rust | 901.3 / 1024.1 | 154.3 / 158.4 | 8.2 / 9.5 | 395.6 / 427.8 |
| LivePage optimized Vite | 1059.2 / 1284.3 | 158.0 / 162.1 | 120.3 / 147.8 | 496.6 / 549.2 |
| Stock Vite | 1565.8 / 1933.1 | 159.7 / 171.8 | — | 478.1 / 568.9 |

Both measured windows combined. For each app, sum CPU time and take the larger peak in each memory column before computing percentiles.

| Engine | CPU ms | Peak Chrome MiB | Peak total MiB with Chrome |
|---|---:|---:|---:|
| LivePage Rust | 1588.0 / 1808.8 | 154.9 / 159.3 | 397.6 / 430.2 |
| LivePage optimized Vite | 2033.7 / 2445.3 | 158.7 / 162.8 | 496.6 / 549.2 |
| Stock Vite | 2902.3 / 3530.5 | 159.9 / 173.0 | 480.2 / 571.0 |

Number of apps below 100 ms out of 100 per engine

| Engine | Cold page | Cached page | Durable edit | First export | Second export | Second edit to files |
|---|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 68 | 98 | 100 | 100 | 100 | 50 |
| LivePage optimized Vite | 0 | 98 | 100 | 30 | 99 | 12 |
| Stock Vite | 0 | 0 | — | 0 | 0 | 0 |

The two edits change the component version and the value sent to the backend. The first edit clock includes a direct disk write. The durable time ends when both Chrome and the matching FULL save receipt confirm the revision. Stock Vite has no equivalent receipt. Each export clock starts before the CLI call and ends when it writes the deployable files. The second export uses a new edit and an empty output directory. **Second edit to files** starts before the direct write. It includes waiting for the new view, clicking the control, confirming the backend write, checking the receipt or stopping stock Vite, and writing the export. The second export column measures only the CLI call. Chrome then runs the exported code and checks its backend write. LivePage uses the same session. Stock Vite starts a new build CLI on each export.

**Resource scope.** To preserve the previous measurement, process CPU and physical memory cover cached launch through verification of the first export. They include Chrome, the controller, the Node service, the server and its children. A second window covers reopening the preview through the second production check, including background work. The sampler subtracts the running daemon’s earlier CPU time. Cold preparation and the [load generator](bench/compat/load.py) are outside both windows. Short spikes between 25 ms samples can be missed. Peak columns can occur at different times. The load process wrote and synced a private 64 KiB file every 50 ms and used the rest of each interval for CPU work. It finished 11,843 syncs in 595.3 seconds and used 533.7 CPU seconds.

**Output checks.** A [separate comparison](bench/compat/equivalence.mjs) checked both exported revisions of all 100 apps against clean Vite production builds with the same base URL and asset settings. All 200 matched in filenames and content. In that check 96 second exports used the incremental graph. Badge printer and Panel designer used the regular builder for PostCSS configuration. Pricing console and CAD estimates used it for custom hooks. Watcher delays can also trigger a regular build, so this count applies only to the separate comparison.

**Costs and limits**

* In the comparable first window, Rust CPU p95 fell from 820.3 to 789.8 ms and optimized Vite from 1263.1 to 1190.5 ms. Peak total memory p95 rose from 415.3 to 425.8 MiB for Rust and from 492.4 to 511.2 MiB for optimized Vite. Chrome alone used slightly less at p95. The optimized Vite process tree grew from 103.4 to 116.1 MiB p95. Keeping the production worker and graph available costs memory.
* The old report only measured first exports. An intermediate run that kept the graph but waited until the second build command to update it reached 97.0 ms p95 for repeat exports. In five paired worker-only trials on Meal planner, the prior warm builder took 33.3 ms median and the incremental watcher took 49.2 ms. Icon catalogue took 80.9 and 117.1 ms. The new command benefits from work that starts at save time. An immediate export can still wait for the compiler. A separate stress test with 1,000 added Vue components took 463 ms median over three incremental updates. A file notification timeout now stops when compilation starts, preventing duplicate builds on long compiles.
* Room booking was the only optimized repeat export over 100 ms at 126.1 ms. The largest first export was Stylesheet inspector at 539.5 ms. Preparing the Vite cache still dominates its cold launch. Rust had 32 cold misses. Dispatch queue took 1311.5 ms. The benchmark keeps these observations. It uses the same apps and load settings as the previous report. Host contention varies between runs, so the changes do not isolate the effect of each optimization.

### Before production graph reuse

29 December 2026 · [Earlier per-app CSV](https://github.com/wolvever/livepage-rs/blob/b4f6022a44aafb3b142a9a190ee42c7c70958c49/bench/compat/results.csv)

**All 300 workflows passed on the first attempt.** Each engine previewed, edited and built all 50 React and 50 Vue apps. All explicit Rust entries stayed on Rust. All optimized Vite entries stayed on the prepared page through the edit. The same release binary ran throughout the comparison. We verified its checksum before and after.

**Both LivePage paths met the 100 ms p95 target for cached startup and durable edits in this run.** Rust reached a usable page in 77.9 ms p95 and saved and displayed the edit in 79.5 ms. Optimized Vite took 91.2 and 53.7 ms. Cold startup exceeded 100 ms p95 on all three paths. The [high-contention run](#earlier-run-on-a-busy-disk) also missed both cached targets.

Each app starts cold, stops and restarts in the same checkout. A new Chrome context checks the loaded heading, app revision and enabled control, then exercises the Node service. Times are **median / p95 in milliseconds** across apps, one observation per app and engine, with nearest-rank p95. The startup clock includes the new server process. Chrome is already running. The results exclude installation and do not measure a fresh Chrome launch.

| Engine | Cold page | Cached URL | URL to usable page | Cached page | Visible edit | FULL receipt | Saved and visible | Build to disk |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 102.6 / 271.8 | 19.1 / 27.5 | 40.0 / 52.0 | 60.2 / 77.9 | 39.8 / 57.6 | 36.4 / 75.7 | 39.8 / 79.5 | 9.6 / 18.0 |
| LivePage optimized Vite | 511.1 / 1208.7 | 20.3 / 29.5 | 46.4 / 62.1 | 67.3 / 91.2 | 37.6 / 53.7 | 32.0 / 47.1 | 37.8 / 53.7 | 200.9 / 390.8 |
| Stock Vite | 429.1 / 1198.9 | 181.8 / 273.4 | 188.6 / 280.4 | 329.9 / 512.9 | 58.5 / 140.8 | — | — | 195.0 / 397.5 |

The URL phase is part of cached page time. Edit time starts before a direct component edit. The two LivePage checks run in parallel. The slower of a usable edited page and a matching durable revision sets the end time. Stock Vite provides no save receipt. Its unmodified dev server and build CLI use the same Vite version as the optimized path. Cold optimized Vite includes preparation at 445.8 / 1110.6 ms. Rust emits a static client with its own module runtime. Vite produces the project's production output. A separate Chrome page runs each edited build.

| Engine | CPU ms | Peak Chrome MiB | Peak LivePage MiB | Peak total MiB including Chrome |
|---|---:|---:|---:|---:|
| LivePage Rust | 702.9 / 820.3 | 154.4 / 161.4 | 7.5 / 9.1 | 337.6 / 415.3 |
| LivePage optimized Vite | 992.1 / 1263.1 | 159.1 / 163.0 | 89.3 / 103.4 | 415.6 / 492.4 |
| Stock Vite | 1382.0 / 1813.4 | 160.9 / 172.4 | — | 464.1 / 549.8 |

The sampler tracks the controller, app backend, server, worker processes and Chrome during cached launch, use, edit, export and verification. It samples physical memory about every 25 ms. The individual peaks can occur at different times. Short peaks can be missed. Cache preparation and the [separate load process](bench/compat/load.py) are excluded. The helper wrote and synced a private 64 KiB file every 50 ms and used the rest of each interval for CPU work. It completed 8,561 syncs in 478 seconds and used 365 CPU seconds. Other builds shared T7 early in the run. See the [measurement details](#measurement-boundaries) for the common procedure. We used Chrome for all five rounds. The separate Electron run belongs to the previous report.

### Where the 100 ms target was missed

| Apps below 100 ms | Cached page | Saved and visible | Both | Build |
|---|---:|---:|---:|---:|
| LivePage Rust | 97 | 98 | 95 | 98 |
| LivePage optimized Vite | 98 | 99 | 97 | 0 |

92 apps met both deadlines on both paths. On Rust, cached page time exceeded 100 ms on Icon inventory (109 ms), Prize pool (132 ms) and Image presets (455 ms). Durable edits exceeded it on Line efficiency (181 ms) and Error stream (978 ms). On optimized Vite, the slow starts were Shift register (287 ms) and Solar stations (133 ms). The Report library edit took 109 ms.

Against the [previous comparison](#previous-100-app-comparison), Rust cached startup p95 fell from 83.9 to 77.9 ms, but its durable edit rose from 42.3 to 79.5 ms. Optimized Vite startup rose from 75.8 to 91.2 ms and durable edit from 49.7 to 53.7 ms. CPU p95 rose from 781 to 820 ms for Rust, 1,058 to 1,263 ms for optimized Vite and 1,588 to 1,813 ms for stock Vite. Total memory p95 fell 3.4 and 2.6 MiB for the two LivePage paths. Their Chrome peaks rose 2.8 and 1.7 MiB. Disk contention and CPU load varied. These are observed changes across runs.

Rust had the fastest export. Optimized Vite and stock Vite had similar first production builds. For a repeated build with few changes, the larger gain comes from reusing the worker and transferring only changed files. See the [incremental build comparison](#editing-and-packaging-with-the-vite-engine).

### Startup and edit findings

* A shared framework install used to start the dependency bundler on a React project without a lockfile. Repeated launches with the same mounted dependencies now check the installed framework manifests and reuse LivePage's prepared runtime. Three warm traces of this small fixture gave 37.95, 38.10 and 70.96 ms for the workspace render stage before the change, and 1.20, 0.71 and 1.45 ms afterward. This stage excludes process launch, discovery, file watching, session registration and Chrome. Independent installs still use their own dependencies.
* Native pages can deliver the vendor code in the first HTML response within the 256 KiB graph and vendor budget. The browser removes the script node after execution. Larger scripts and code with HTML script delimiters or a currentScript dependency keep a separate URL. The Chrome regression test checks the rendered heading and counts vendor requests.
* Rust recognizes a standard Vue MTS entry and static glob extension sets. A prepared Vite page can accept a new local React child with resolvable exports, shared imports and existing styles. Other changes can still need Vite dev. The tests cover missing exports and switching components after a logic edit.
* An intermediate run of rounds 1–3 overlapped builds and disk stalls. Both LivePage paths passed 60/60. Stock Vite timed out on the Rent ledger edit. Rust and optimized Vite cached startup p95 were 190.4 and 154.8 ms. Their durable edit p95 was 371.1 and 561.9 ms. The load helper managed 9,886 syncs in 951 seconds. This run used the earlier external vendor path. Its samples are separate from the full comparison. We cannot attribute all differences between runs to the code changes.

### Direct Chrome startup profile

The [foreground driver](bench/compat/foreground.mjs) warmed each checkout once, then launched a fresh Rust server and used a direct DevTools pipe to check the same heading, version and enabled control in a new tab. Both passes used the final binary and a running Chrome process. All [200 traces](bench/compat/native-stages.csv) include the native graph. The profile omits the synthetic load generator, edits, builds and resource sampler. The busy pass overlapped other builds on T7. The quiet pass followed the full benchmark when the other builds had finished.

| Stage, median / p95 ms | Busy | Quiet |
|---|---:|---:|
| Process to URL | 19.44 / 91.65 | 10.99 / 13.03 |
| Discovery | 1.20 / 3.67 | 0.79 / 1.15 |
| Workspace and rendering | 5.19 / 36.77 | 2.49 / 3.54 |
| Journal within workspace | 3.19 / 28.07 | 1.65 / 2.39 |
| Native dependencies within rendering | 0.27 / 0.81 | 0.22 / 0.37 |
| App and watcher | 2.71 / 39.20 | 1.34 / 2.23 |
| URL to usable page | 52.56 / 89.13 | 34.20 / 49.45 |
| Process to usable page | 76.30 / 165.59 | 46.22 / 63.06 |

69/100 starts came in under 100 ms in the busy pass and 100/100 in the quiet pass. Native dependencies took under 1 ms at p95 in both. The journal and file watcher had much longer delays on a busy drive. Chrome and the backend read still took 34.20 ms at the median on the quiet drive. Timings overlap and percentiles do not add. Neither run measures a new Chrome process.

### Earlier run on a busy disk

The [earlier per-app measurements](bench/compat/results-contended.csv) retain the other 297 workflows and use three replacement observations. The [original attempts and retries](bench/compat/rechecks.csv) show two optimized Vite edits that exceeded the five-second wait, Report library and Course signup. Both passed a rerun. Data dictionary previewed, edited and built on the first attempt but switched from Rust to Vite, then did so again on retry. Its sole Vite resolver setting was `tsconfigPaths: true`. The native parser now accepts a single fully resolved local mapping configuration. The focused rerun stayed on Rust and took 84.6 ms to open, 45.9 ms to save and display the edit and 15.8 ms to build.

The first full pass ran alongside other builds. Its load helper completed 18,037 syncs in 1,534.5 seconds with 443.4 CPU seconds. The first three retries ran with 807 syncs over 95.7 seconds. The fixed mapping check ran with 245 syncs over 16.9 seconds.

| Engine, p95 after rechecks | Cached page ms | Saved and visible ms | Build ms | CPU ms | Chrome MiB | Total MiB |
|---|---:|---:|---:|---:|---:|---:|
| LivePage Rust | 269.1 | 230.6 | 230.8 | 1,013.4 | 154.6 | 368.8 |
| LivePage optimized Vite | 202.4 | 891.0 | 5,993.1 | 1,567.8 | 158.3 | 452.1 |
| Stock Vite | 1,205.2 | — | 5,050.8 | 2,129.7 | 168.9 | 511.6 |

Two isolated entry tests exceeded their initial ten-second timeout under concurrent disk activity. All seven passed on rerun. The large vendor test also timed out once. Both vendor delivery tests passed on the next run.

### Downloading the edited build

[Driver](bench/native-zip.mjs) · [Samples](bench/native-zip.csv). Run `node bench/native-zip.mjs` against a release binary with `unzip` available. The baseline is the preceding local build with the initial Rust compatibility work. Each version served one React app, one 2 MiB public asset and 20 completed edits. The driver requested four deployable ZIPs at `/app/` per revision. It consumed the HTTP body, checked repeated bytes, extracted the media and checked the changed JS and base path. The table excludes edit time and the initial session export.

| ZIP response ms, median / p95 | First after edit | Second | Third and fourth |
|---|---:|---:|---:|
| Before | 6.38 / 8.88 | 5.98 / 18.85 | 5.88 / 12.00 |
| After | 3.28 / 5.14 | 3.21 / 5.37 | 2.12 / 3.80 |

Initial exports took 87.0 and 222.5 ms, respectively. Those are single observations. File and CPU contention varied during both sessions. The release now shares public paths and hashes across edits, and repeated requests can reuse ZIP bytes. The process shares a 4 MiB retention budget across all workspaces, revisions and archive types. Concurrent misses for the same output serialize. Large archives still require transient memory. Static client ZIPs keep `index.html` at the root with hashed assets. LivePage writes files or sends an archive. Uploads are outside this measurement.

### Loading a remote workspace

[Driver](bench/remote.mjs) · [Samples](bench/remote.csv). A 71,713-byte prepared React workspace came from a file on T7 or a private local MinIO server over loopback. Each source had three cold imports and ten pinned opens. The driver removed the provider from the child process search path after import. It checked the heading in Chrome and the app text inside the ZIP. Each visible page starts a new service with `serve --cache`. The separate `build --cache --zip` command can reuse the production files on disk. It does not borrow the running preview.

| Source | Cold imports ms | Local hit ms | Visible page ms | First build and ZIP ms | Repeat ZIP ms |
|---|---|---:|---:|---:|---:|
| File | 368, 183, 87 | 7.0 / 9.5 | 61.7 / 109.9 | 1,901 | 5.8 / 7.2 |
| MinIO | 771, 2,290, 791 | 11.3 / 30.0 | 117.8 / 301.8 | 2,132 | 11.5 / 14.2 |

Warm columns show median / p95. With ten opens or nine repeat builds the p95 is the maximum. Both warm paths run locally. Their timing difference cannot be attributed to network latency. A separate cold test launched four CLI processes for one MinIO digest. One filled the cache and three reused it. All four completed in 683.4 ms. The object and local bucket were removed. The loader stages the file privately and promotes verified bytes by rename when possible.

Live BOS authentication failed before upload. There is no live BOS timing. Tests with a substitute client cover the BOS command path and integrity checks. No AWS cloud benchmark ran. The file row uses local disk. It does not measure NFS.

To repeat, run `livepage cache DIR --vite --json` on a project with the same installed Vite and framework dependencies as this checkout. Publish its one immutable cache file. Set `BENCH_URI` to the absolute path or object URI, `LIVEPAGE_CACHE_DIGEST` to the emitted digest and `BENCH_HEADING` to a visible heading also present in the production JS. Run `node bench/remote.mjs` from the repo root. The driver only reads the source and uses a private temporary cache. For MinIO, configure the AWS CLI endpoint for that server. The source checkout and cloud account settings stay outside the report.

## Native Rust and Vite compatibility

29 December 2026 · [Chrome driver](bench/rust-parity.mjs) · [Results by case](bench/rust-parity.csv) · [Supported syntax](docs/web-preview.md#react-and-vue-compatibility)

We selected nine known gaps and tested each in React TSX and a Vue single-file component. These 18 fixtures measure specific features. The 100-app comparison measures a different workload.

| Case in each framework | Previous LivePage behavior | What Chrome checks |
|---|---|---|
| Environment | Missing built-in values | Development and production flags, mode, base path and a public variable |
| Resolution | Switched to Vite | JS before TS, TS and MTS substitutions and a directory with index.json |
| Aliases | Started Vite dev | Local imports via fileURLToPath and path.resolve |
| Cascade | Wrong color | Three stylesheets in source order that differs from alphabetical and reverse order |
| CSS modules | Switched to Vite | Computed color under @media, @supports, :global() and :is() |
| Relative CSS image | Image failed to load | A decoded SVG relative to a nested stylesheet |
| Recursive glob | Switched to Vite | An exclusion and named exports after editing a matched TypeScript file |
| Raw glob | Switched to Vite and missed the live edit | Markdown changes in the open tab and exported page |
| Inline SVG | Switched to Vite | A data URL that decodes to the expected width |

The previous local release binary predates these Rust changes and includes the Vite workflow changes below. It passed the full sequence in 10/18 cases using Vite. It handed 12/18 cases to Vite in total. Six stayed on Rust and displayed incorrect results. The CSV records this compatibility baseline as run 0. Its timings are omitted because failed checks waited for a timeout and compilation ran concurrently.

In the initial feature comparison, Rust and stock Vite both passed **54/54** preview, edit and production checks across three runs. Every Rust preview reported `rust` before and after the edit. All 18 Rust cases also passed a separate check with an empty `PATH` for the LivePage processes. The driver and independent server for the built files still used Node.

Times show **median / p95 in milliseconds**. Each engine has 27 observations per framework, 54 combined. P95 uses nearest rank.

| Framework | Engine | Start to visible | Write to visible | Export to disk |
|---|---|---:|---:|---:|
| Both | LivePage Rust | 93.0 / 178.7 | 23.1 / 35.7 | 7.0 / 9.1 |
| Both | Stock Vite | 191.3 / 287.4 | 135.1 / 228.3 | 40.2 / 62.6 |
| React | LivePage Rust | 87.3 / 178.7 | 22.8 / 37.4 | 7.1 / 9.6 |
| React | Stock Vite | 220.0 / 343.1 | 166.5 / 230.8 | 38.8 / 76.7 |
| Vue | LivePage Rust | 94.8 / 133.2 | 25.6 / 32.6 | 6.9 / 7.6 |
| Vue | Stock Vite | 126.8 / 230.2 | 108.0 / 120.5 | 40.2 / 44.4 |

Rust reached a visible page in under 100 ms in 44/54 runs. All 54 edits and 53/54 exports took under 100 ms. The slowest Rust startup was 344.3 ms. The two slowest Rust starts were the first fixture for each framework in run 2. These data do not separate framework initialization from filesystem or scheduling delays.

Run `node bench/rust-parity.mjs` from the repo root after `npm ci` and `cargo build --release --locked`. Set `ENGINES=rust,vite` to reverse the order. The driver writes one JSON record per case and engine, and exits with an error on a mismatch, a browser exception, an unsaved LivePage revision or a switch from Rust to Vite.

The three runs used Vite first, Rust first, then Vite first. Each case had a fresh directory, linked dependencies, a new browser context and an existing Chrome process. Startup includes starting the server and waiting for visible content with the expected text, styles or decoded image. Edit starts at the direct file write and ends at the visible change. Each glob test changes a matched file. Other cases change component logic. The driver confirms the saved revision separately, after the visible edit. Build ends when the output directory is ready. The driver then serves that directory independently and checks the updated page.

These are workflow timings. Stock Vite 8.4.0 uses `createServer` and `build` in an existing Node 24 process. React 18 uses Vite's TSX transform. Vue 3 uses `@vitejs/plugin-vue`. LivePage starts with `livepage dev -d` and runs `livepage build --outDir dist` against the active session. It reuses the native graph. The outputs differ in bundling and optimization. The checks compare observable behavior. The measurements exclude dependency installation, Chrome launch and server shutdown.

## Editing and packaging with the Vite engine

29 December 2026 · [Run the benchmark](bench/vite-workflow.mjs) with `node bench/vite-workflow.mjs 20` on macOS after `npm ci` and `cargo build --release --locked`. [Raw samples](bench/vite-workflow.jsonl) cover two generated fixtures, React TSX and Vue SFC. The baseline is LivePage at `baa7d80`. Both versions use the same installed Vite 8.4.0. The 100-app comparison below uses different workloads.

Each checkout has 500 additional unimported TypeScript files of about 4 KiB each, the repo lockfile and a 3 MiB public file. The harness prepares a cache, validates 20 hits, then opens one local `dev --vite` session and two pages in Chrome. Each of 20 edits changes a calculation through `PATCH /v2/source`. The harness checks the saved revision and the computed heading on an animation frame. It also checks the production page, the unchanged build receipt, two HTTP ZIP responses and two CLI exports on every revision, including the initial revision. It compares ZIP bytes and extracts the public file for verification.

The table uses the final comparison, runs 1–3 in the raw file. We alternated the baseline and final binaries in the order AB, BA, AB, using each revision’s worker scripts. Other applications shared the T7 drive. Background load varied. Times are **median / p95 in ms** across three runs per framework. There are 60 edits and rebuilds, 60 cache hits and 63 pairs of exports per column. P95 uses nearest rank. Single numbers are medians of three sessions. The CPU and memory sampler follows the harness, CLI, daemon, Node workers and Chrome. The daemon contributes its CPU since launch. Sampling starts after the first preview and ends after the last export. Peak physical memory is sampled every 25 ms. Separate peaks need not occur together.

| Operation | React before | React after | Vue before | Vue after |
|---|---:|---:|---:|---:|
| Prepare cache | 1,272.8 | 1,726.2 | 847.4 | 670.5 |
| Validate cache hit | 20.79 / 38.30 | 22.47 / 32.71 | 20.66 / 25.44 | 20.84 / 28.86 |
| Save receipt | 75.34 / 155.29 | 53.49 / 540.36 | 60.76 / 123.38 | 52.09 / 318.16 |
| Visible edit | 84.16 / 168.52 | 65.49 / 542.80 | 73.62 / 138.14 | 62.63 / 332.26 |
| Saved and visible | 84.55 / 168.92 | 65.76 / 544.80 | 73.91 / 138.43 | 63.08 / 333.99 |
| First production build | 762.0 | 885.7 | 814.0 | 747.1 |
| Rebuild after edit | 68.25 / 210.18 | 41.54 / 105.73 | 59.97 / 151.80 | 41.27 / 90.25 |
| Repeat build receipt | 0.61 / 1.46 | 0.57 / 1.54 | 0.55 / 0.74 | 0.56 / 1.39 |
| First ZIP response | 5.12 / 8.49 | 4.11 / 8.00 | 3.75 / 6.03 | 4.22 / 5.88 |
| Second ZIP response | 5.14 / 12.66 | 4.89 / 11.34 | 4.64 / 8.14 | 5.01 / 12.12 |
| CLI write ZIP | 35.31 / 104.36 | 24.60 / 147.33 | 25.84 / 89.16 | 22.30 / 80.82 |
| CLI repeat ZIP | 87.56 / 155.23 | 58.63 / 121.03 | 87.91 / 125.80 | 53.84 / 97.75 |
| CPU ms | 4,886.7 | 4,523.0 | 4,933.4 | 4,515.9 |
| Peak total MiB | 758.5 | 599.0 | 789.1 | 629.4 |
| Peak server MiB | 353.5 | 189.1 | 370.5 | 203.1 |
| Peak Chrome MiB | 253.3 | 255.0 | 248.3 | 252.2 |

**Results.** Median rebuild time fell by 39% for React and 31% for Vue. Median peak memory fell by about 160 MiB on both. The server accounted for the reduction. Chrome used 1.7–3.9 MiB more. CPU fell by 7–8%. Median cache validation stayed near 21–22 ms. The first React cache preparation and production build took longer.

**The slowest edits regressed.** Median time to save and display the edit improved, but p95 rose from 169 to 545 ms on React and from 138 to 334 ms on Vue. The save receipt alone reached 540 and 318 ms at p95. The runs do not isolate the effect of concurrent disk activity. Vue met the 100 ms rebuild target in this comparison. Neither app met it for durable edits.

**Where the work went**

* On a separate `LIVEPAGE_PROFILE=1` run, the first production transfer was 506 files and 6,356,239 bytes for React and 507 files and 6,356,245 bytes for Vue. A matching component edit sent one file, 238 bytes for React and 221 bytes for Vue. The worker still ran Vite’s production build. Repeated preview edits reused the original module’s imports and marker.
* The build reuses public asset hashes and decoded lengths. SQLite checks for a large asset before copying its contents into a statement. The default relative export survives alternate base URLs. A second ZIP request can retain the archive for subsequent requests, including the CLI calls here. The process has a shared 4 MiB limit. The CLI skipped all 126 unchanged ZIP writes after comparing existing bytes. A same-length damaged file still needs a rewrite.
* On a local build that pins a release, SQLite now checkpoints after 1,000 pages instead of 256. With 4 KiB pages the threshold grows from 1 MiB to about 3.9 MiB of log data. A large transaction can exceed that threshold. The change keeps FULL sync on every commit. The pool interval stays at 8,192 pages.

### Other runs and limits

Runs 4–6 include the earlier baseline, the intermediate build (`beforeCheckpoint`) and the final build (`optimized`). Before the checkpoint change, the rebuilds at every sixth React edit and every tenth Vue edit took over 90 ms. Rebuild p95 was 147.2 ms for React and 115.4 ms for Vue. After the change it was 90.4 and 71.1 ms. These sessions ran at different times. React CPU rose from 4.03 to 5.20 seconds during other compile jobs. This variation prompted the alternating comparison above.

Run 7 used `node bench/vite-workflow.mjs 50` with the final binary. React and Vue rebuild medians were 49.1 and 52.5 ms, but p95 reached 1,356.6 and 277.9 ms. Saved and visible edit p95 reached 1,016.5 and 323.9 ms. The longest React CLI ZIP export took 4.3 seconds. The worker can avoid repeated input transfer. It still needs the compiler, local storage and durable commits. These runs do not demonstrate a 100 ms bound under load.

The last baseline pair had to restart. Chrome displayed the Vue app before the server published the CLI session file. The harness now waits for that file before timing the first build. The table excludes the incomplete pair. The raw file keeps the completed React result as run 8.

One integration test split staggered helper writes into two revisions during the parallel suite. Both the 18 ms and 85 ms cases passed on three isolated reruns. The watcher groups new helpers for up to 200 ms after each distinct helper. Send one `POST /v2/editor/draft` with a `changes` map when files must share a revision.

## Previous 100-app comparison

29 December 2026 · Apple M1, 16 GiB, external T7, macOS 26.5.1, Node 24.22.2, Chrome 159.0.8154.113, Vite 8.4.0, React 18.3.1 and Vue 3.5.48. See the [source ZIP and prompt](dataset/README.md), [earlier app results](https://github.com/wolvever/livepage-rs/blob/baa7d807c63856d1a02669c33d4de8bb721d70f4/bench/compat/results.csv) and [test instructions](bench/compat/README.md).

**Stock Vite** runs the installed Vite package directly. The [server](bench/compat/stock.mjs) calls `createServer` in the app directory. The build invokes the Vite CLI. LivePage optimized Vite uses the same unmodified package to prepare a page and build production files. It can update eligible components without starting a development server. LivePage Rust uses the native graph and static exporter.

### Cached restart under load

One app ran at a time. Each checkout started cold, stopped and restarted from disk. Each measurement used a new context and blank tab in an already running Chrome. A [separate process](bench/compat/load.py) repeatedly synced a 64 KiB file on T7 and used the remaining time in each 50 ms period for CPU work. It completed 8,070 syncs in 404 seconds and used 376 CPU seconds. Other processes shared the disk. The load helper is excluded from app CPU and memory.

Times are **p50 / p95 in ms**. Cached page time starts before process launch and includes the URL phase. URL to page starts when the server returns a URL. Each app contributes one interval per column. Percentiles do not add.

| Path | Cold page | Cached URL | URL to page | Cached page | Visible edit | Save receipt | Durable edit | Build |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Stock Vite | 422.8 / 568.3 | 176.0 / 204.8 | 179.8 / 256.5 | 319.4 / 391.7 | 93.4 / 154.0 | — | — | 185.1 / 242.3 |
| LivePage Rust | 105.8 / 226.6 | 19.9 / 26.3 | 44.3 / 58.7 | 63.9 / 83.9 | 38.5 / 42.3 | 31.8 / 35.0 | 38.5 / 42.3 | 9.3 / 11.9 |
| LivePage optimized Vite | 493.0 / 622.1 | 20.1 / 24.1 | 42.8 / 54.1 | 62.7 / 75.8 | 36.4 / 49.7 | 28.8 / 40.0 | 36.4 / 49.7 | 188.1 / 214.2 |

A durable edit ends when Chrome shows the changed logic and the CLI confirms the matching source and revision after FULL sync. Stock Vite reports the visible edit only. Cold optimized Vite includes cache preparation (422.8 / 543.3 ms).

| Path | CPU ms | Chrome MiB | Server MiB | Total MiB including Chrome |
|---|---:|---:|---:|---:|
| Stock Vite | 1334.6 / 1587.6 | 159.2 / 171.9 | — | 464.8 / 547.7 |
| LivePage Rust | 704.7 / 781.4 | 153.1 / 158.6 | 6.6 / 9.1 | 337.3 / 418.7 |
| LivePage optimized Vite | 945.6 / 1057.6 | 156.4 / 161.3 | 89.2 / 104.2 | 413.3 / 495.0 |

### The 100 ms target

| Apps under 100 ms | Cached page | Visible edit | Durable edit | Cached page and durable edit |
|---|---:|---:|---:|---:|
| LivePage Rust | 99 | 99 | 99 | 98 |
| LivePage optimized Vite | 100 | 100 | 100 | 100 |

98/100 apps met both deadlines on both LivePage paths. Only two samples missed 100 ms. Both ran on Rust. Polling service needed 106.5 ms to start, and Support requests needed 104.9 ms for a durable edit.

Both LivePage paths met the 100 ms p95 target for cached startup and durable edit in this run. The earlier pass below missed those targets during heavy disk contention. This result does not extend to cold starts, a new Chrome process or arbitrary filesystem load.

### Change from the [previous 100 apps](https://github.com/wolvever/livepage-rs/blob/39b6e420fa14bdc239ce2928fb1f286f7ea2ac6c/bench/compat/results.csv)

p95 before → now. The previous pass had uncontrolled disk contention and no dedicated load generator. These are observed changes across runs. The change in stock Vite shows why this comparison cannot isolate a code change.

| Path | Cached page ms | Durable edit ms | CPU ms | Chrome MiB | Total MiB |
|---|---:|---:|---:|---:|---:|
| Stock Vite | 1705.0 → 391.7 | — | 2039.8 → 1587.6 | 170.4 → 171.9 | 479.1 → 547.7 |
| LivePage Rust | 3204.8 → 83.9 | 760.5 → 42.3 | 936.3 → 781.4 | 152.5 → 158.6 | 323.1 → 418.7 |
| LivePage optimized Vite | 2819.7 → 75.8 | 500.1 → 49.7 | 1418.3 → 1057.6 | 156.9 → 161.3 | 410.3 → 495.0 |

Optimized Vite used 25.4% less CPU at p95, Rust used 16.5% less and stock Vite used 22.2% less. The optimized Vite Chrome peak rose by 4.4 MiB and its total peak rose by 84.7 MiB. Rust total memory rose by 95.6 MiB. Memory peaks are sampled for each app before computing percentiles.

A separate check isolated the Vite production worker from Chrome. It ran one warmup pair and eight measured pairs per checkout, alternating the old and new worker in fresh Node processes. Generated files matched byte for byte. Median child CPU went from 207.03 to 204.20 ms on Report library (React) and from 276.78 to 293.07 ms on Album explorer (Vue). The new worker used less CPU in seven React pairs and three Vue pairs. Sending one file map reduced the reply size by 200 and 193 bytes respectively. This check did not show a consistent CPU reduction from the worker change alone.

### What changed

- The checkout cache shares source, configuration, public assets and directory listings across the readers. Local `dev` saves its own validated index. A matching restart reuses the bytes and leaves the index untouched. Project files still get metadata checks to detect changes while stopped. A running session with a matching entry or prepared Vite engine reuses the server.
- The Vite worker now sends one file map to Rust, enables Node bytecode caching before loading framework tools and skips compressed-size reporting for in-memory output. A prepared page with a module entry can start its HTML frame while the viewer is parsed.
- Session credentials, file locks, recovery and FULL journal commits stay outside the content cache. Stop waits on the directory lock instead of polling it every 2 ms. The limit is 30 seconds.

### Source I/O on restart

The [checkout probe](bench/compat/restart.py) puts one entry and 1,000 other TypeScript files in `src/`. It counts LivePage volume operations under that directory with the NFS counter in count mode, with no added delay. Every row starts a new process. The edit replaces five characters with five others while the server is stopped. Vite preparation runs separately.

| Startup | Metadata operations | File reads | Bytes read | Writes |
|---|---:|---:|---:|---:|
| Rust first open | 2,005 | 1,001 | 23,949 | 0 |
| Rust unchanged | 1,004 | 0 | 0 | 0 |
| Rust after one edit | 1,005 | 1 | 59 | 0 |
| Optimized Vite unchanged | 1,009 | 0 | 0 | 0 |
| Pool from a pinned Vite file | 0 | 0 | 0 | 0 |

For a fixed template on NFS, keep the `.lp` file local and use `livepage serve DIR --pool --cache FILE.lp`. The pool loads the selected revision without walking `src/`. For live disk edits use `dev`. It must detect changes even when no watcher was running. The counters exclude the cache itself, dependencies, the journal, OS startup and session files. Zero source reads does not mean zero process I/O.

### Final compatibility results

| First pass | Preview | Edit | Build | Electron |
|---|---:|---:|---:|---:|
| Stock Vite | 100 | 100 | 100 | 20 |
| LivePage Rust | 100 | 100 | 100 | 20 |
| LivePage optimized Vite | 100 | 100 | 100 | 20 |

All 300 workflows and 60 Electron checks passed on the first attempt. No retries were needed. All 100 explicit entries stayed on Rust. All 100 optimized Vite previews stayed on the prepared page through the edit. The runner checks the visible result, the saved revision on LivePage, a backend interaction and the built app in Chrome. Electron runs after the measured workload.

### Earlier pass during heavy storage contention

An earlier run of the same 100 apps overlapped other builds and disk activity on T7. The [load helper](bench/compat/load.py) used the same settings, but managed only 20,316 syncs in 1,838 seconds and consumed 501.3 CPU seconds. It could not sustain the requested 20 syncs per second. A slower background writer can indicate more contention. This pass preceded the final session-registration fix. It shows how badly disk stalls can affect the result. It is not a controlled comparison of that fix.

| Earlier p95 | URL ms | Cached page ms | Durable edit ms | Build ms | CPU ms | Chrome MiB | Total MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| Stock Vite | 628.6 | 926.0 | — | 4434.5 | 2108.0 | 171.7 | 486.7 |
| LivePage Rust | 81.6 | 233.6 | 739.1 | 147.9 | 1034.2 | 153.8 | 340.8 |
| LivePage optimized Vite | 62.2 | 168.5 | 503.4 | 4693.6 | 1456.5 | 156.4 | 418.4 |

The earlier pass completed 295/300 preview and edit checks, 298/300 build checks and 60/60 Electron checks on the first attempt. The table above includes five successful retries after the shutdown change. Cleanup had hidden the original error on Report library (Rust) and Album explorer (Vite). Dispatch queue and Panel designer (Vite) and Language selector (Rust) reported a timeout while stopping the cold session. In a separate test a 5.4-second directory lock reproduced the five-second timeout and the misleading cleanup error. The new CLI completed the same test in 5.41 seconds.

For Budget copy on Rust, a URL took 24.6 ms and the usable page took another 218.7 ms. On Tax rules, optimized Vite showed the edit after 1,345.3 ms and confirmed it after 4,641.9 ms. The URL alone misses both delays. The final run used the updated CLI throughout.

### Measurement boundaries

1. Each round has 20 generated React and Vue apps with a live Node service. Each path gets a new checkout. The comparison uses Playwright as an external driver for all three paths. Full Chrome starts once per round. Each launch gets a new context and blank page. Cold time includes server startup until the expected heading, version and enabled control appear after data load. It excludes Chrome launch and dependency installation. Optimized cold startup includes `cache --vite` at 666.1 / 9211.7 ms. OS caches can be warm.
2. Stop the server and restart it in the same checkout. Cached startup includes process launch and page navigation. The edit changes component logic and a version attribute on disk. Both edit clocks start before the file write. Chrome checks the visible version and enabled action. The CLI runs `preview --after FILE --wait 5000` concurrently and must return a nonzero revision equal to `savedRevision` with no error. Receipt time includes CLI startup, rendering and storage. It does not measure disk sync alone. The next interaction checks the new calculation and backend write.
3. Build the edited app to disk. LivePage can reuse memory. Stock Vite launches its build CLI. Optimized Vite uses the project compiler. The Rust static export differs from Vite's production chunks. The build clock ends when the command returns. A new Chrome context checks the exported app.
4. CPU and memory cover cached relaunch, interaction, edit, build and Chrome verification. The macOS sampler follows the harness, Node backend, Chrome, build helpers and detached LivePage server. It uses process CPU plus reaped child CPU and samples simultaneous physical footprint about every 25 ms. The server joins the sample when preview reports its PID. Short peaks can be missed. Cache preparation and extra Electron checks are excluded.
5. One case runs at a time with rotating engine order. Nearest-rank percentiles use one sample per app and path. They measure variation across apps. Individual apps need repeated tests to estimate their own p95. See [platform coverage and limits](bench/compat/README.md#additional-host-checks).

## Earlier Chrome and storage profiles

These measurements are from the [previous release](https://github.com/wolvever/livepage-rs/blob/39b6e420fa14bdc239ce2928fb1f286f7ea2ac6c/PERF.md). They are separate from the loaded restart comparison above.

### Rust foreground startup on the fixed binary

The [direct Chrome profile](bench/compat/foreground.csv) ran the 100 apps in order three times. The client launched one Chrome per pass and used the DevTools pipe without Playwright. Each app had a live backend and a separate directory with prior cache and journal files. Before timing, the driver rewrote the input files, started the server, fetched the page, waited 55 ms and stopped the server. It then created an empty browser context and timed `livepage dev --entry FILE` through a visible heading, initial version and enabled control. The timer includes spawning the Rust process. It excludes Chrome launch and preparation.

| Pass | Visible p50 ms | Visible p95 ms | URL p95 ms | URL to page p95 ms | Under 100 ms |
|---|---:|---:|---:|---:|---:|
| 1 | 65.35 | 115.34 | 40.71 | 68.86 | 93/100 |
| 2 | 63.52 | 110.95 | 73.10 | 59.85 | 94/100 |
| 3 | 63.70 | 79.95 | 34.52 | 59.55 | 97/100 |
| All | 64.50 | **102.32** | 55.28 | 61.22 | 284/300 |

The pooled p95 missed 100 ms. Source discovery took 34.93 ms p95, the workspace and first render took 5.07 ms including the journal, and app and watcher setup took 6.61 ms. The foreground profile uses existing checkout directories. The comparison above uses a fresh directory per app and engine, a detached launcher, and a full build and edit workflow. These tests answer different questions.

A separate verification of the [standalone runner](bench/compat/foreground.mjs) used a new temporary directory for each app, warmed it once, then timed the next process with the same Chrome checks. The rows labeled `fresh` had 61.97 ms median and **82.67 ms p95** to a visible page. 99/100 were below 100 ms. The URL took 31.09 ms p95. Chrome stayed open for this pass.

### Five rounds of profiling and changes

1. **Rust startup.** In the earlier run, six Rust launches had already exceeded 100 ms before Chrome received the URL. Eight missed the visible deadline. The launch p95 was 110.7 ms and the subsequent page step was 59.2 ms. The old CSV cannot identify the OS cause of each stall. On macOS, adding watched paths one by one restarted the FSEvents stream. LivePage now registers all paths together before returning the URL. In two separate foreground profiles of the same 100 generated entries with `LIVEPAGE_PROFILE=1`, the app and watcher step dropped from 15.73 to 1.55 ms p95. Spawn to URL fell from 44.27 to 11.93 ms. Journal and discovery times also varied. These foreground diagnostics exclude Chrome and the detached launcher.
2. **Reuse across commands.** The CLI reads the session file directly. The native source index, transforms and Vite release now honor `LIVEPAGE_CACHE_DIR`. An explicit `build DIR --cache FILE` uses the immutable object even if a different revision is open. A release hit requires a matching source and dependency key. Private edits stay out of the shared release cache.
3. **Vite CPU.** The project builder enables [Node's compile cache](https://nodejs.org/api/module.html#moduleenablecompilecacheoptions) before importing Vite on supported runtimes. It respects Node's own settings. In 16 paired worker builds with alternating order and identical inputs, median CPU fell from 297.6 to 270.0 ms and median import time fell from 66.06 to 45.07 ms. In the full comparison, optimized Vite CPU increased from 1,199.7 to 1,418.3 ms p95. The cache reduced import cost but did not resolve the end-to-end regression.
4. **Direct Chrome inspection.** The Rust DevTools client skips one startup request. DOM waits wake on changes with a timer for CSS. Control discovery stops after 40 visible matches. Small screenshots can skip full-page layout. See the separate measurements below.
5. **Mounted and object storage.** A 64 KiB buffer combines header and data reads. A 4 KiB payload required nine nonempty reads before and one after. A pinned local hit avoids the mount or client. See [workspace commands](docs/vite-workspaces.md#preview-and-export-the-same-revision).

**Storage check.** The `bench-nfs` build charged 20 ms per metadata request and 5,000,000 B/s on one simulated link. The mount held one 484-byte Vite cache containing an HTML page and TypeScript, with dependencies, journal and pinned cache on local disk. On first use the mock counted one open, one read and no writes. The edit had zero mount operations. Chrome showed the changed heading and the workspace export contained that edit. After removal of the mounted file, a pinned restart showed the original page. The immutable build and repeat ZIP each recorded zero mount operations. The ZIP also worked with Node absent from PATH.

These counts cover the instrumented Rust calls on that mount. They exclude all local I/O. The 100-app table uses local disk. Separate integration tests used stand-ins for AWS CLI and BCE CLI, checked the object arguments and repeated exports without a client. They do not measure real service latency or authentication.

### Direct Chrome operations

[Run the HTTP benchmark](bench/compat/README.md#direct-chrome-checks). One warm React page has 1,500 extra buttons. The client sends each query to LivePage through its HTTP API. The Rust inspector uses Chrome directly. Times are p95 in ms. These are small samples, especially for PNGs.

| Operation | Samples per version | Before | Now |
|---|---:|---:|---:|
| Read heading | 40 | 2.06 | 2.82 |
| List controls | 40 | 3.46 | 2.14 |
| Fill, click and verify | 40 | 10.60 | 7.46 |
| Capture heading PNG | 10 | 66.74 | 53.87 |

A separate [agent-browser](https://github.com/vercel-labs/agent-browser) 0.45.1 smoke test opened a React preview in Chrome, found the counter with `snapshot -i`, clicked its reference and verified the increment. This checks URL interoperability. Browser state and reference IDs belong to the client that created them.

### Storage contention

The full run overlapped unrelated T7 cleanup, indexing and compilation. Development of the lock fix also overlapped part of that run. Two CLI tests hit the 30 s launch timeout before passing unchanged in isolation. Comparisons with earlier days mix changes in load with code changes. They cannot isolate the effect of any single patch. For an interactive session, keep `livepage dev DIR -d` running through inspect, edit and export. The URL-to-page column shows what remains after server launch in this test.

An exploratory run of the first 40 apps overlapped a large file deletion and concurrent compilation on T7. The run also overlapped a local Rust build near the end. Cached startup p95 reached 1,822.3 ms for Rust, 2,485.3 ms for optimized Vite and 848.2 ms for stock Vite. Rust and optimized Vite had already spent 1,777.0 and 2,444.4 ms respectively before returning a URL at p95. This was an uncontrolled load sample on an earlier binary. It is separate from the complete comparison. A local cache on the same saturated disk cannot guarantee a sub-100 ms deadline.

## FULL sync and direct file writes in Field Notes

28 December 2026 · Miaoda React release/1217, React 18.3.1, Vite 8.3.8 and Node 24.22.2. Each of 100 trials started a new daemon and full Chrome with a fresh profile. Edits began immediately after the first DOM check, with no settling delay. The local trials used a new checkout. The pool trials used a new private SQLite store. Both used prepared caches with no import hints. The [previous run](https://github.com/wolvever/livepage-rs/blob/a36f3720e1ce57af8e065dfd2e1af57e2ea03e78/PERF.md) used the same files and timing method. One-minute system load averages at trial group boundaries ranged from 22 to 32. These are separate runs under varying load.

**The 100 ms p95 target is still open.** The rewrite fell from 430 to 295 ms at p95. All 40 timed rewrites produced one four-file SQLite revision each. The next caption and CSS changes each produced one more revision. A read-only database check after shutdown verified the patch sizes. The next caption edit regressed from 146 to 173 ms at p95. First CSS and import edits improved but still missed the target. All 100 trials passed the page and revision checks.

### Write through verified preview

All times are milliseconds. p95 uses the nearest rank. The two parts of a rewrite add up per trial. Their percentiles cannot be added.

| Operation | Trials | Previous p95 | Median | p95 | Max | Under 100 ms |
|---|---:|---:|---:|---:|---:|---:|
| Four-file rewrite | 40 | 430.0 | 168.4 | 295.0 | 308.9 | 8/40 |
| Source writes alone | 40 | 232.6 | 91.5 | 197.3 | 218.0 | 24/40 |
| Last write to verified result | 40 | 245.8 | 78.7 | 111.6 | 115.1 | 36/40 |
| Next caption edit | 40 | 146.1 | 65.3 | 172.7 | 188.1 | 29/40 |
| Next CSS edit | 40 | 155.2 | 50.7 | 100.2 | 183.4 | 37/40 |
| First CSS edit in finished app | 20 | 139.0 | 71.2 | 120.4 | 192.5 | 13/20 |
| First date-fns import in finished app | 20 | 192.4 | 85.4 | 158.5 | 162.3 | 12/20 |
| Four files in one pool request through preview | 20 | 236.0 | 127.1 | 293.1 | 347.2 | 3/20 |
| Pool request through FULL commit | 20 | 171.2 | 71.2 | 239.2 | 293.4 | 11/20 |
| Pool preview after commit | 20 | 64.8 | 52.8 | 57.8 | 58.0 | 20/20 |

The rewrite clock includes directory creation and ordinary writes of 35,371 bytes from memory in this order — two TypeScript helpers, plain CSS and the importing TSX page. It ends when the CLI confirms both the expected text in Chrome and matching `revision` and `savedRevision` from LivePage. CSS checks also require the computed color. On the finished app the first edit alternates between appending a CSS rule and importing `format` to render a year. The first page load is timed separately. The checks measure DOM and style, excluding display scanout.

The pool test sends all four sources in one `POST /v2/editor/draft` request, waits for the FULL commit and checks Chrome through `POST /v2/preview`. It stores changes in a private overlay and avoids writing a checkout. Both requests use the same HTTP connection. Pool p95 rose from 236 to 293 ms. The commit reached 239 ms at p95, while all 20 post-commit previews finished within 58 ms. The pool already saved this request in one transaction. It does not use the local watcher.

### File I/O and durability

- The local watcher groups new helpers and styles on a prepared React page for up to 200 ms. An existing file, component or matching `--after` ends the wait. A slower writer can still produce multiple revisions. Use one API request when the edit must be one revision.
- The watcher reuses directory checks within a batch. On supported macOS and Linux versions it opens a source once, refuses symlinks and reads the same file descriptor it checked.
- Read-only sandbox checks can start during the local FULL commit. A matching `--after` check waits for the result of the commit. Tests block the database, force an insert failure and check that the saved revision stays unchanged. A separate test kills the daemon after success, restarts and undoes all four files together.

Sixteen rewrites spent at least 100 ms on direct writes alone. Even after the last write, p95 was 111.6 ms. That interval includes any remaining watcher work, SQLite sync, CLI and browser work.

Five additional profiled runs used the same workload with `LIVEPAGE_PROFILE=1`. Four grouped all four files. In those four runs the watcher read the batch in 0.14–0.39 ms, the server rendered in 6.59–10.15 ms and SQLite sync took 14.56–39.72 ms. In the fifth run the writer took 266 ms, crossed the 200 ms window and produced two commits. Those syncs took 65.90 and 22.27 ms. The read timer starts after notification and grouping.

A separate disk check wrote the same sources and made one FULL SQLite commit per run. I ran six trials each with no browser, a new blank Chrome page, and a new blank Chrome page at lower disk priority. Without Chrome, the file writes took 2–3 ms. With Chrome on the same volume they took 2–390 ms. Lowering the browser's disk priority still produced writes up to 249 ms, so the default priority stays unchanged. These small samples show contention on this machine. They do not identify a single cause for every slow edit.

### Launch and resources

Each cell gives median / p95. Launch starts before the daemon command. Initial check includes launch. The 200 ms sampler sums CPU and physical footprint across LivePage and its children, including Chrome. Peak is the largest simultaneous footprint per run. Disk counts use macOS per-process bytes, excluding the external writer and client. Short-lived processes and spikes can be missed. The rewrite row includes both later edits.

| Case | URL ms | Initial check ms | CPU s | Peak MiB | Disk read KiB | Disk written KiB |
|---|---:|---:|---:|---:|---:|---:|
| Rewrite | 286 / 1,340 | 1,100 / 11,225 | 1.44 / 1.60 | 228 / 251 | 2,160 / 11,280 | 1,780 / 2,076 |
| CSS first | 260 / 1,271 | 1,072 / 1,912 | 1.44 / 1.49 | 231 / 241 | 894 / 11,896 | 1,484 / 1,896 |
| Import first | 309 / 1,107 | 1,094 / 10,450 | 1.44 / 1.51 | 230 / 243 | 868 / 11,244 | 1,484 / 1,908 |
| Pool | 75 / 146 | 1,031 / 12,270 | 1.31 / 1.40 | 207 / 223 | 24 / 11,932 | 1,242 / 1,768 |

### Codex Desktop replay

One fixed-source replay ran via the LivePage skill in the ongoing Desktop chat using isolated app and browser data. The script took 16.27 s from launch through stop. It created a Markdown note, edited it and verified the rendered text after reload. I checked the desktop and mobile screenshots. All three lint checks passed. All 406 files in the 15,474,265-byte ZIP matched a fresh directory build byte for byte.

| Operation | Time or count |
|---|---:|
| URL / launch through first DOM check | 146 / 1,013 ms |
| Four-file writes / total through verified preview | 142 / 222 ms |
| Create / edit / reload note | 68 / 37 / 136 ms |
| Desktop / mobile screenshot | 129 / 74 ms |
| Caption / CSS edit through verification | 54 / 33 ms |
| Full / changed / final lint | 2,902 / 1,220 / 720 ms |
| First / second build | 6,107 / 2,813 ms |
| ZIP / separate build / byte comparison | 291 / 309 / 70 ms |
| Sampled CPU / peak physical footprint | 15.44 s / 1,612 MiB |
| CLI commands / browser checks / command retries | 18 / 9 / 0 |

The scripted replay and screenshot retrieval used two Desktop tool calls. Session counters across those calls recorded 176,050 input tokens including 175,313 cached, and 149 output tokens. These counters include the long chat context and exclude script preparation and subsequent analysis. They cannot be compared with an independent coding turn.

## Previous four-file Field Notes rewrite with fresh Chrome

28 December 2026 · Miaoda React release/1217, React 18.3.1, Vite 8.3.8, Node 24.22.2. A four-file rewrite starts at the sample page. A separate first-edit test starts with the finished app. Both caches use the installed starter dependencies and **no** `livepage.imports` hints.

### Where the 9.82 seconds went

The earlier 9,819 ms result included a switch from the cached page to Vite development. The new page imported two new helpers, local UI, icons, Markdown and a new stylesheet. Sharing the install saved package work, but the previous preview could only replace a component using known exports.

A [replay on the previous main](https://github.com/wolvever/livepage-rs/tree/33233ad16196f8143948e7d8fce097215cfc5fd4) took 9,509 ms, including 191 ms writing the files. The first server render took 2,434 ms. It included importing Vite (364 ms), preparing files (16 ms) and creating the server (1,668 ms, including 791 ms for configuration). Background graph work took 1,343 ms and overlapped subsequent work. The first journal sync took 0.58 ms. The total also includes Chrome loading the development page and the DOM check. These spans overlap. They do not explain every millisecond. Sampled CPU was 12.22 s and peak footprint was 1,219 MiB in that single replay.

Vite now prepares split chunks for selected installed libraries and UI components. The project's own Tailwind scan includes common utilities. Rust compiles the changed component and eligible helpers. A new plain stylesheet can change without remounting React. Existing linked stylesheets can update in place when the source region is intact. LivePage can also append plain rules after compiled CSS. Unsupported changes still use Vite. Production builds read the actual sources.

This shifts work into cache creation. The starter cache grew from 421,342 to 6,964,405 bytes. One refresh spent 5,958 ms in Vite compilation. An early on-demand trial fetched 18 resources (1.39 MB decoded) when the page first used the new imports. Sandbox Chrome now warms Lucide, Streamdown and date-fns when available on the prepared starter. Ordinary browsers load optional imports on demand.

### Timed replay on the release binary

Times are milliseconds. Each of the 80 trials started a new project, daemon and full Chrome process with an empty profile. The first edit followed the first DOM check immediately. The rewrite trials also have two later edits. Every check required the expected DOM, the prepared engine and matching saved and visible revisions. CSS checks also required the new computed color.

| Edit through checked result | Trials | Median | p95 | Max | Under 100 ms |
|---|---:|---:|---:|---:|---:|
| First edit, four-file rewrite | 40 | 228.1 | 430.0 | 519.6 | 3/40 |
| Four source writes only | 40 | 92.5 | 232.6 | 305.0 | 24/40 |
| Last write return to check | 40 | 137.4 | 245.8 | 250.0 | 10/40 |
| Later caption change | 40 | 64.9 | 146.1 | 217.4 | 31/40 |
| Later CSS change | 40 | 30.9 | 155.2 | 232.8 | 37/40 |
| First edit, existing app CSS | 20 | 60.0 | 139.0 | 182.5 | 14/20 |
| First edit, automatic date-fns import | 20 | 115.5 | 192.4 | 266.4 | 8/20 |

| Launch and service footprint | Median URL (ms) | Initial check (ms), median / p95 | CPU (s), median / p95 | Peak MiB, median / p95 / max |
|---|---:|---:|---:|---:|
| Starter to Field Notes | 972 | 1,506 / 13,012 | 1.41 / 1.60 | 224 / 248 / 252 |
| Field Notes, first CSS | 1,128 | 1,652 / 6,788 | 1.43 / 1.53 | 229 / 236 / 238 |
| Field Notes, first import | 740 | 1,221 / 4,064 | 1.41 / 1.52 | 232 / 241 / 241 |

**The 100 ms p95 goal was missed.** All 80 first edits stayed on the prepared page. The four-file median fell to 228 ms versus one previous 9,819 ms observation. That comparison has no previous p95. In 16 of the 40 rewrites the direct writes alone took at least 100 ms. Time after the last write also exceeded the budget at p95. It includes remaining watcher work, persistence, the CLI, Chrome imports, rendering and verification. These timings do not isolate Chrome. The two parts of each individual rewrite sum to the total. Their percentiles do not.

The launch clock starts before `dev --template STARTER NEW_DIR --vite -d`. URL time ends when the command returns. The initial check includes launch and the first successful sandbox DOM query. For the rewrite, the edit clock starts before creating the first directory. It includes writing 35,371 bytes in two TS helpers, one CSS file and the page component, in that order. Source bytes were already in memory. It stops when `preview --sandbox .brand-caption --after src/pages/SamplePage.tsx --expect "Personal notebook" --wait 5000 --json` returns. Display scanout is outside this measurement. The caption edit changes Personal to Private. The CSS edit adds a color rule. On the finished app the first edit alternates between appending the same CSS rule and importing `format` from date-fns to render a year.

The tests set `LIVEPAGE_VITE_WARM=0` and `LIVEPAGE_BROWSER_WARM=1`. Two LivePage workers, V8 old space 512 MiB, semi-space 4 MiB. The runs kept all samples. No sleeps, separate builds or test suites ran during measurement. The host was busy. Its one-minute load averages were 24.59, 41.05 and 33.08 at the start, between groups and at the end. Percentiles use nearest rank. CPU sums the latest observed user and system CPU times per process. Peak memory is the largest simultaneous sum of macOS physical footprints. Sampling every 200 ms after the command returned covered LivePage and its children, including Chrome. Sampling can miss short-lived processes. It excludes Codex and separate CLI processes. The rewrite resource row covers all three edits. The other rows cover one first edit each.

### Follow-up trace

The final change kept Vite's CSS defaults in projects without global styles. After rebuilding, all 576 starter assets and all 568 finished-app assets matched the benchmark versions byte for byte. Three extra checks used the new binary. They are separate from the distributions above.

One profiled rewrite took 691 ms, including 303 ms for the direct writes. The watcher delivered three revisions. Server rendering took 0.10, 0.08 and 11.44 ms. Full journal sync took 30.79, 118.16 and 53.15 ms. These operations can overlap the writes. A single sync exceeded the entire target. The two other first edits took 51 ms for CSS and 185 ms for the new import.

### One durable batch against a shared cache

A separate 20-run test opened a fresh daemon, Chrome profile and private store with `serve STARTER --cache FILE.lp`. After the sample page check, one `POST /v2/editor/draft` sent the same four sources as `changes` with `base: 0`. The next `POST /v2/preview` checked the caption and saved revision 1. All 20 passed. This uses a private SQLite overlay with FULL sync. It avoids creating a checkout and running the CLI for each check. Agents that require physical source files should use the checkout results above.

| Shared-cache operation | Median (ms) | p95 (ms) |
|---|---:|---:|
| Launch through initial check | 1,088.3 | 16,448.3 |
| Four-file commit | 92.5 | 171.2 |
| Preview after commit | 55.5 | 64.8 |
| Commit through verified preview | 151.8 | 236.0 |

6/20 total edits finished under 100 ms. All 20 post-commit preview checks took less than 100 ms. The slowest launch took 26.48 s. Median sampled CPU was 1.36 s. Median peak footprint was 208.6 MiB.

### One new Codex Desktop chat

The chat used the local LivePage skill, the same four fixed files and isolated browser storage. It created and edited a Markdown note, reloaded it, checked the rendered text and took desktop and mobile screenshots. I reviewed the 1440×900 and 390×844 images. All three lint passes were clean. All 406 ZIP entries matched a fresh directory export byte for byte. The ZIP was 15,474,265 bytes.

| Step | Time or count |
|---|---:|
| Turn elapsed | 152.03 s |
| Launch / initial sample page check | 156 / 1,066 ms |
| Four-file rewrite, including 204 ms of writes | 326 ms |
| Create / edit / reload note | 70 / 42 / 171 ms |
| Desktop / mobile screenshots | 124 / 100 ms |
| Caption / CSS edit through check | 379 / 96 ms |
| Full / changed / final lint | 1,904 / 1,455 / 952 ms |
| First / second directory build | 5,968 / 3,049 ms |
| ZIP / separate export / compare | 370 / 450 / 74 ms |
| Sampled service CPU / peak footprint | 18.64 s / 1,552 MiB |
| Preview commands / command retries | 9 / 0 |
| Codex tool calls | 16 |
| Input tokens / cached input / uncached input | 373,919 / 358,366 / 15,553 |
| Output / total tokens | 4,625 / 378,544 |

The Desktop token counter includes repeated context reads. The call count uses recorded tool invocations. One initial environment check returned a nonzero status. All LivePage commands succeeded. Internal browser retries were not reported. This single session includes lint, builds and model time. It is separate from the latency distribution.

## Earlier Field Notes first edit and shared installs

28 December 2026 · Miaoda React release/1217, React 18.3.1, Vite 8.3.8, Node 24.22.2. The app uses Tailwind, Streamdown and local note storage. The tests used separate projects and browser storage. No private app source is included.

### First edit to a checked, saved result

**Shared Chrome met the 100 ms p95 goal.** All 40 first edits took 58.2 ms or less. For a sandbox that hosts several checkouts, run one `livepage dev DIR1 DIR2 … --vite -d` and switch projects with `-C DIR`.

| First edit | Runs | Median | p95 | Max | Under 100 ms | Source write p95 |
|---|---:|---:|---:|---:|---:|---:|
| Shared Chrome, import | 20 | 51.9 ms | 55.4 ms | 58.2 ms | 20/20 | 0.6 ms |
| Shared Chrome, text | 20 | 39.1 ms | 50.6 ms | 53.4 ms | 20/20 | 0.6 ms |
| Shared Chrome, both | 40 | 47.8 ms | 55.1 ms | 58.2 ms | 40/40 | 0.6 ms |
| Fresh Chrome, import | 20 | 58.4 ms | 163.3 ms | 174.0 ms | 15/20 | 57.8 ms |
| Fresh Chrome, text | 20 | 59.1 ms | 113.4 ms | 172.9 ms | 14/20 | 43.2 ms |
| Fresh Chrome, both | 40 | 58.6 ms | 163.3 ms | 174.0 ms | 29/40 | 57.8 ms |

All 80 checks passed on the prepared page. Each shared run opened ten fresh projects in one daemon and visited them in turn. Each fresh run created a project with `dev --template`, a daemon and a Chrome profile. The write followed the first caption check immediately in both cases. No sleep or excluded slow sample.

| Process tree | Runs | Median command to URLs | Median initial check | Median CPU per run | Median peak | Highest peak |
|---|---:|---:|---:|---:|---:|---:|
| Shared Chrome | 4 | 1,771 ms | 307 ms | 6.27 s | 404 MiB | 414 MiB |
| Fresh Chrome | 40 | 226 ms | 1,066 ms | 1.28 s | 194 MiB | 230 MiB |

For the shared daemon, the initial check measures a project switch and caption verification after the batch returned its URLs. CPU and memory cover all ten projects per run. For fresh Chrome, the initial check includes project creation, launch and loading the app. CPU and memory cover one project per run.

**Fresh Chrome missed the target.** First-edit p95 was 163.3 ms, including a source write that alone reached 57.8 ms p95. Initial content took 1.07 s at the median, 10.74 s at p95 and 13.89 s at worst. These startup times are outside the edit timer. The machine was busy. No Rust builds or test suites ran during these samples. This run does not isolate the cause of the startup outliers.

**Why defer journals?** An earlier build opened all ten SQLite journals at launch. On the same four batches of ten projects, the first edit in each batch took 117–312 ms. The other 36 edits stayed under 100 ms. Combined p95 was 121.8 ms. The final version initializes the first project's journal at launch and the rest when viewed or edited. That cut the observed p95 to 55.1 ms. Median sampled CPU per batch went from 7.30 to 6.27 s. Median peak footprint stayed close to 404 MiB. Run order and other machine load can also affect these differences. The first project in every batch received the import edit.

The fixed replay used the existing Field Notes app. The new prepared version listed `"livepage":{"imports":{"date-fns":["format"]}}` in package.json. This grew the page cache from 6,218,541 to 6,226,566 bytes. Vite processed the named import once during preparation. The local SQLite journal uses WAL and FULL sync when preopened. A local watcher can send an update to viewers during the commit. The measurement required a saved revision.

The clock starts before writing `src/pages/SamplePage.tsx` and stops when `preview --sandbox .brand-caption --after src/pages/SamplePage.tsx --expect … --wait 5000 --json` returns. The check requires the expected DOM text and matching saved and visible revisions. This includes the CLI, file watcher and Chrome query. It does not measure display scanout. The text case replaces “Personal notebook” with “Private notebook”. The import case adds `import { format } from 'date-fns'` and renders `Notebook {format(new Date(2026, 0, 2), "yyyy")}`. Each project gets exactly one edit after checking the original caption. Vite background warming was off. Chrome warming was on. Two workers, V8 old space 512 MiB, semi-space 4 MiB. Percentiles use nearest rank.

| Other first edits, one run each | Time | Sampled CPU | Peak footprint | Engine |
|---|---:|---:|---:|---|
| [Previous main](https://github.com/wolvever/livepage-rs/tree/f318af8807a5f7f4aeeafca96cc32837c22e25e3), text | 41.4 ms | 1.31 s | 184 MiB | Prepared |
| Previous main, new import | 10,516 ms | 10.21 s | 1,284 MiB | Vite dev |
| New shared pnpm install, starter to full app | 9,819 ms | 11.39 s | 1,245 MiB | Vite dev |

**The previous four-file rewrite took seconds.** It replaced the placeholder page and added two TypeScript files, a stylesheet, new imports and new class names. LivePage used Vite for that graph. A shared install removes package installation work. Prepared React updates cover eligible components and known exports. Keep the import list short because those modules load with the preview. The [CLI guide](docs/cli.md#prepare-imports-for-future-react-edits) gives the setup.

### Codex Desktop check

One fresh Desktop chat edited the existing app. It ran after import and browser changes, before journal warmup, with other work on the machine. This measures an editing session. The earlier sessions below generated a new app.

| Step | Result |
|---|---:|
| Turn elapsed | 89.03 s |
| Launch / original caption check | 152 / 141 ms |
| First import edit / second caption edit | 523 / 40 ms |
| Create / edit / reload note | 322 / 45 / 109 ms |
| Full / changed-file lint | 1,490 / 1,219 ms |
| First / second directory build | 6,261 / 3,631 ms |
| Current-revision ZIP | 300 ms |
| Sampled service CPU / peak footprint | 19.26 s / 1,822 MiB |
| Shell calls / image views | 9 / 2 |
| Completed browser actions / action retries | 7 / 0 |
| Input tokens, including cached | 269,379 |
| Cached / uncached input | 249,428 / 19,951 |
| Output / total tokens | 2,299 / 271,678 |

Markdown survived reload. The agent checked desktop and mobile images. The first archive comparison failed because a reused output directory retained 74 old assets. All 406 ZIP entries matched a fresh export byte for byte. Use a fresh directory to verify a release. Browser steps now wait for the next target within one deadline. They never replay a dispatched click or fill. A delayed-control test checks that a click increments a counter only once.

The macOS sampler recorded the LivePage process and children, including Chrome and Vite, every 200 ms after launch. CPU sums the last observed user and system times per PID. Peak footprint is the largest simultaneous sum of process physical footprints. Both can miss short-lived work. These figures exclude Codex itself and separate CLI processes.

### Scripted replay on the final binary

One additional run repeated the Desktop edits, seven browser actions, reload, screenshots and exports without model calls. All actions completed on the first attempt. The two captions and the saved note were correct. The ZIP matched all 406 files in a fresh directory.

| Operation | Result |
|---|---:|
| Launch / initial caption check | 875 / 444 ms |
| Import edit / second caption edit | 86.4 / 111.8 ms |
| Create / edit / reload note | 48 / 20 / 91 ms |
| Desktop / mobile screenshot | 104 / 73 ms |
| Full / changed-file / final lint | 2,462 / 1,341 / 829 ms |
| First / incremental build | 6,118 / 2,835 ms |
| Current-revision ZIP / fresh directory verification export | 251 / 135 ms |
| Sampled CPU / peak footprint | 16.60 s / 1,616 MiB |

### Dependency cache

Each run used `livepage cache DIR --deps STORE --json` in a separate checkout with the real manifest and lockfile plus minimal HTML to isolate installation. First use populated an empty LivePage store. Two more checkouts linked the same packages. Package manager download caches could already have content. First installs overlapped other work. The two projects have different dependency graphs.

| Project and manager | First use | Reuse 1 | Reuse 2 | CPU seconds, same order |
|---|---:|---:|---:|---:|
| Miaoda React, pnpm 11.28.9 | 36.77 s | 760 ms | 730 ms | 23.75 / 0.68 / 0.67 |
| TodoMVC ES6 webpack, npm 11.19.1 | 16.82 s | 260 ms | 230 ms | 9.07 / 0.21 / 0.18 |

CPU here is user plus system time from macOS `time -lp`. Both sequences returned miss, hit, hit. A complete Miaoda starter also reused the pnpm store for `cache --vite`. The linked checkouts ran Vite and resolved React and webpack. The store is opt-in for trusted single-package Unix checkouts. Each checkout has local links and its own writable tool caches. Treat package targets as read-only.

## Earlier Miaoda Field Notes runs in Codex Desktop

28 December 2026 · Same Mac and T7. Two measurements answer different questions. The Desktop sessions include writing and testing an app. The fixed replay uses the same source bytes in both versions. Each value below comes from one run per configuration. These are not p95 estimates.

### Independent Desktop sessions

| From the Desktop turn | Original | New |
|---|---:|---:|
| Elapsed | 488.73 s | 749.17 s |
| Project creation and preview command | 21.90 s | 0.163 s |
| Commands / browser tools / image views | 21 / 24 / 3 | 51 / 0 / 16 |
| Tool calls, including failed calls | 48 | 67 |
| Failed tool calls | 5 | 5 |
| Input tokens, including cache reads | 3,783,171 | 4,017,730 |
| Cached input tokens | 3,718,142 | 3,944,350 |
| Uncached input tokens | 65,029 | 73,380 |
| Output tokens | 19,873 | 22,272 |
| Total reported tokens | 3,803,044 | 4,040,002 |
| Sampled LivePage CPU including managed Chrome | Unavailable | 80.66 s |
| Peak sampled LivePage tree footprint | Unavailable | 2,944.9 MiB |

**The session took 53% longer and used 19 more calls.** The new project reached a preview URL faster. The second prompt also required a second production export, a ZIP, a persistence check after reload, and teardown. Codex generated a fresh implementation, reviewed more images, and used shell commands to run browser checks. Five failures in the new turn were shell commands. A command can contain several checks and can succeed despite a failed browser assertion. In particular two selector misses reported zero completed steps. The agent retried verification. The counts come from Desktop turn items. Token totals come from the last cumulative usage event in each new chat. Cached input counts repeated context. These totals do not measure billing.

The second run produced 406 files and a ZIP that passed an integrity test. Rust compilation and integration tests overlapped part of the session. Do not attribute the end-to-end difference to LivePage alone. The run used the first version of the new skill. It revealed that the sandbox lost interaction state between calls. The subsequent fix keeps an active interaction for 30 idle seconds and adds `preview --reload`. A separate regression checks the pause and reload. The final helper also defers Vite warmup until the first edit. The Desktop session was not repeated after those changes.

### Fixed source replay

The replay used the original four Field Notes source files, including the original storage code, and the release/1217 Miaoda React starter with Tailwind and installed packages. It started one local daemon, asserted the starter heading in managed Chrome, wrote the app, checked the heading, took a PNG, linted and built. It changed one label, verified it, created and previewed a Markdown note, linted again, rebuilt, exported, repeated the build, ran full lint and stopped the daemon.

| Operation | [Previous version](https://github.com/wolvever/livepage-rs/tree/5e40637db50f4b69fe70b944848edbbe839bd9a5) | Current, default heap |
|---|---:|---:|
| Create project through preview URL | 33.49 s | 218 ms |
| Create project through verified starter heading | 36.46 s | 1.06 s |
| Verify the app heading after writing four files | Failed after 5.04 s with a stale revision | 9.56 s, passed |
| Screenshot | 1,706 ms | 100 ms |
| First full lint | 11.74 s | 1.83 s |
| First production directory | 6.60 s | 6.60 s |
| Label edit to verified content | 690 ms | 992 ms |
| Four actions and text assertion | 108 ms | 72 ms |
| Lint after the edit | 5.33 s full | 1.31 s changed |
| Second production directory | 5.40 s | 3.70 s |
| Pack the entire directory | 385 ms | 523 ms |
| Repeat build, same revision | 58 ms | 51 ms |
| Final full lint | 5.05 s | 928 ms |
| Sum of command wall times, including stop | 78.58 s | 26.70 s |
| Sampled LivePage CPU including Chrome | 50.26 s | 24.65 s |
| Peak sampled tree footprint | 2,618 MiB | 3,060 MiB |

The older workflow cloned node_modules in 26.24 s and then started Vite. The new command links the installed packages and reads a previously prepared page. Both exclude one-time installation. The new run excludes `livepage cache STARTER --vite`. The original failed assertion makes the command sums different in coverage. The new run uses `--after` on both direct writes. Browser startup and Vite compilation can exceed the text assertion timeout.

**The first full edit and the next label change remain slow.** The first edit adds imports including a Markdown renderer. An exploratory run that started Vite during the initial preview took 13.92 s on this edit. Deferring Vite took 9.05 s. Bundled development took 5.64 s, but the later label change took 1.67 s compared with 751 ms in standard development. The helper defers Vite and keeps standard development.

Miaoda's installed tsgo now retains type information across checks. Changed-file lint still checks the TypeScript project. The second production build reused a Vite builder and wrote 75 of 406 files. Vite still runs its compilation pipeline. A repeat build can return the same revision from memory. Keeping two Vite processes ready increased peak memory. A separate test with `--max-old-space-size=768 --max-semi-space-size=4` used 2,665 MiB and 25.43 CPU seconds. The command sum rose to 30.08 s.

### Current-revision ZIP and the Desktop helper

The earlier directory export intentionally keeps unrelated files. Packing that reused directory included 74 old hashed assets. For an exact release, the skill now uses `livepage build --vite --zip site.zip` after the second directory build. Both direct archives passed integrity checks. All 406 file hashes matched the current output, with no old files.

| Fresh replay with direct ZIP | Default V8 | Miaoda helper |
|---|---:|---:|
| Project and URL | 295 ms | 170 ms |
| Through verified starter heading | 4.58 s | 1.16 s |
| Four source files to verified app | 8.02 s | 9.51 s |
| Label edit to verified content | 789 ms | 817 ms |
| First / second Vite directory | 6.29 / 3.51 s | 5.82 / 3.21 s |
| Current-revision ZIP | 201 ms | 324 ms |
| Sum of command wall times | 27.61 s | 25.47 s |
| Sampled CPU | 25.74 s | 28.89 s |
| Peak sampled footprint | 3,122 MiB | 2,640 MiB |

The local Miaoda helper defaults to `--max-old-space-size=512 --max-semi-space-size=4` unless the caller supplies `NODE_OPTIONS`. This reduced peak footprint by 15% in the direct ZIP comparison at a 12% CPU cost. Peak footprint was still 22 MiB higher than the original replay. LivePage leaves the heap settings alone for other apps. The observed Chrome startup range was wide. These single trials cannot establish a heap effect on browser latency.

CPU is the sum of the highest observed user and system CPU times for each sampled process. Memory is the largest concurrent sum of macOS physical footprints. The sampler followed LivePage and descendants every 200 ms from session discovery to shutdown, including its managed Chrome, Vite and checkers. It misses short-lived processes and excludes the foreground CLI, Codex, external browser tests and work before discovery. These are estimates for the managed processes. The machine was shared. The older Desktop session had no sampler, so its resource columns stay empty. The app source and chat transcripts are excluded from this repository.

### Install work avoided

| Local checkout and package manager | Clean install with warm cache | Installed tree unchanged | Promote an existing transitive dependency |
|---|---:|---:|---:|
| Miaoda React, 733 packages, pnpm 11.28.9 | 24.20 s | 1.05 s | 2.00 s |
| LivePage, 108 packages, npm 11.19.1 | 5.47 s | 2.25 s | 1.56 s |

These projects use different lockfiles and package counts. Compare across each row. The last column made picocolors 1.1.1 a direct dependency using the existing install and `--prefer-offline`. This does not measure downloading a new package.

For Miaoda, `pnpm install --offline --frozen-lockfile` reused 733 packages and downloaded zero. It still used 3.90 s user CPU and 11.31 s system CPU for a fresh node_modules. The initial offline attempts failed because registry metadata for the release-age check was missing. A successful `--prefer-offline` run populated it first. Keep policy checks enabled and cache the metadata with the store.

For LivePage, `npm ci --prefer-offline` took 15.08 s with an empty cache and 5.47 s with a populated cache. The unchanged-tree timing used `npm install --offline` and kept the lockfile hash. Both ran the project's prepare script. The npm timings exclude audit and funding requests. Run audit separately. Use clean installs when verifying a release. For an unchanged, trusted template, skip installation at project creation. For dependency changes, move the generated package links aside and install privately.

## Earlier 37-project run under load

**Process launch to verified content 306.2 ms p95. FULL save 31.0 ms p95. Visible edit including save 85.1 ms p95.** The target is below 100 ms. All 15 cacheable apps missed it for launch. All met it for durable save. Only A Dark Room missed it for visible edit. After the editor had loaded the page, reveal took 52.1 ms p95. Preparation still counts in the separate full startup measurement.

| Metric | [Previous](https://github.com/wolvever/livepage-rs/blob/2cedbc8bf99d65061ffab3d918a5124e5059f577/PERF.md) | This run | Change |
|---|---:|---:|---:|
| URL to verified page p95 | 230.8 ms | 257.4 ms | +11.5% |
| Process launch to verified page p95 | 291.5 ms | 306.2 ms | +5.0% |
| First durable save p95 | 31.4 ms | 31.0 ms | -1.3% |
| First visible edit p95 | 87.0 ms | 85.1 ms | -2.2% |
| Reveal after preload p95 | 53.7 ms | 52.1 ms | -3.0% |
| Median CPU per pool with Chrome | 3.65 s | 3.50 s | -4.2% |
| Median total memory | 313.2 MiB | 288.3 MiB | -8.0% |
| Median Chrome memory | 306.4 MiB | 284.0 MiB | -7.3% |

First page p95 rose by 14.7 ms. CPU and memory fell below both recent baselines. The [earlier CPU and memory baseline](https://github.com/wolvever/livepage-rs/blob/451e17f1c720b2762f36e0c91029be384cdf4d73/PERF.md) was 3.62 s and 288.9 MiB. The largest sample this time was usememos/memos at 537.7 MiB. The one-minute system load at each group start ranged from 23.4 to 31.5, compared with 21.4–23.8 previously. Other host activity varied. The differences include that variation.

Each of the 15 cacheable apps supplied 20 fresh processes on separate origins with empty local journals. Another 20 workspaces per app used a running pool. The timers exclude cache creation, prefetch, Chrome launch and HTTP client setup. The [load driver](bench/load.mjs) kept two CPU workers busy and synced 3,622 writes of 64 KiB each on T7 with a 20 ms pause. Those workers ran outside the measured process trees.

| Operation | Median ms | p95 ms | Trials under 100 ms | Apps with p95 under 100 ms |
|---|---:|---:|---:|---:|
| Launch to workspace URL | 18.8 | 53.8 | 299/300 | 15/15 |
| URL to verified page | 102.2 | 257.4 | 144/300 | 0/15 |
| Launch to verified page | 118.9 | 306.2 | 71/300 | 0/15 |
| First edit to FULL commit and saved revision 1 | 9.1 | 31.0 | 300/300 | 15/15 |
| First edit to visible result, including commit | 47.0 | 85.1 | 297/300 | 14/15 |
| Reveal an already loaded editor frame | 31.9 | 52.1 | 300/300 | 15/15 |
| Allocate a pool workspace through reveal | 112.9 | 291.4 | 71/300 | 0/15 |
| First durable save in that workspace | 8.4 | 28.3 | 300/300 | 15/15 |
| First visible edit in that workspace | 40.8 | 84.8 | 294/300 | 14/15 |

For the eight prepared Vite apps, p95 was 333.6 ms to first content, 34.0 ms to commit and 69.0 ms to show the edit. Eleven apps exercised an imported helper and component logic. Four changed text or expressions. The 15 pools started 0 Vite development servers. A Dark Room took 20.6 ms to save and 119.0 ms to show the edit at p95. The game navigated again on each of its 20 pool edits.

### Why a new page takes longer than reveal

The [browser probe](bench/latency.mjs) checks the expected text on two successive animation frames. The browser milestones below are cumulative from viewer navigation. The driver starts at URL delivery. These p95 values overlap. They do not add up to an individual request.

| Sample | Trials | Viewer response ms | App response ms | App DOMContentLoaded ms | Second verified frame ms | Driver URL to content ms |
|---|---:|---:|---:|---:|---:|---:|
| All apps | 300 | 12.3 | 47.5 | 216.7 | 239.3 | 257.4 |
| Prepared Vite | 160 | 10.8 | 55.2 | 223.8 | 254.9 | 270.9 |
| Native | 140 | 14.2 | 39.6 | 85.8 | 114.6 | 137.2 |
| Slowest 5% by URL to content | 15 | 18.1 | 96.2 | 301.1 | 320.3 | 335.2 |

Three apps accounted for the 15 slowest launches, in order of frequency — CorentinTh/it-tools (9), usememos/memos (3), louislam/uptime-kuma (3). For Memos, the median cache read took 14.9 ms, decode 23.0 ms and graph setup 2.4 ms. The previous median decode took 36.5 ms. On the browser clock for Memos, the median viewer response ended at 6.5 ms. The last observed script response ended at 162.8 ms and verified content at 212.2 ms. Chrome had recorded contentful paint by verification in 104/300 trials. Text can appear before other assets load.

On IT-Tools the median viewer response took 4.8 ms. The last script response ended at 107.2 ms, the app fired DOMContentLoaded at 221.2 ms and the second verified frame arrived at 242.4 ms. Even without the server launch time, the median browser path for that page was over budget.

The [editor control](docs/api.md) can start the actual page on hover or focus. It keeps one candidate beside the active page. Selection reuses that frame. Leaving the control without focus frees the unused page. The reveal trials explicitly warm the page and wait for the expected text. A click before preparation finishes still waits for outstanding work.

### CPU and memory

Managed Chrome now uses low-memory mode and one raster thread. Attached user browsers keep their own settings. A separate dashboard test ran four configurations in forward then reverse order, with ten new workspaces per group on the previous cache and server. The low-memory profile used 5.35–5.53 CPU seconds and 403.5–423.7 MiB compared with 5.81–6.05 seconds and 481.7–501.5 MiB on the previous settings. Median time through reveal ranged from 242.8 to 247.4 ms versus 219.4 to 259.3 ms. This trial tested resource use, with no consistent latency gain. The extra V8 size setting stays limited to constrained sessions.

In the loaded matrix the median total footprint after the initial edit was 177.8 MiB and after 20 additional workspaces it was 288.3 MiB. These samples include the active preview. They do not establish a long-term memory bound.

A follow-up used the same two CPU workers and sync writer. Each app ran the three settings in forward then reverse order. All used one raster thread. Each row covers 20 fresh launches. CPU and memory are the means of two samples after ten additional editor workspaces per process.

| App | Chrome setting | Page median ms | Page p95 ms | Visible edit median ms | CPU s | Total MiB |
|---|---|---:|---:|---:|---:|---:|
| IT-Tools | Low-memory mode | 306.2 | 325.3 | 42.2 | 5.81 | 490.2 |
| IT-Tools | V8 size optimization | 305.6 | 360.7 | 47.8 | 5.90 | 466.9 |
| IT-Tools | One raster thread alone | 289.4 | 320.6 | 44.8 | 5.65 | 672.0 |
| Memos | Low-memory mode | 292.2 | 319.2 | 59.4 | 5.95 | 423.7 |
| Memos | V8 size optimization | 288.1 | 321.7 | 54.7 | 6.05 | 428.5 |
| Memos | One raster thread alone | 280.6 | 390.8 | 53.9 | 6.03 | 497.9 |

On IT-Tools, one raster thread alone saved 16.8 ms at the median compared with low-memory mode and used 181.8 MiB more. None of the settings brought these apps below 100 ms.

### Cache and save profile

The cache stores page and source in two compressed blocks with a common digest. A local page hit skips source decoding. On a sufficiently large pool cache, two workers can decode the blocks in parallel when memory permits. Asset paths reference existing input buffers. The prepared Vite build defaults to ES2022 without the preload shim and respects explicit project settings. React shares one event listener. A React component or Vue interpolation can import several adjacent helpers with named function exports in one edit. Other changes can still start Vite. FULL sync stays enabled.

A separate comparison alternated previous and new builds in repeating A/B/B/A order. Each cell shows the median of 20 server processes per version, each with its matching cache and an empty journal. Other builds were active. These timings exclude Chrome. The large cache decoded faster, while the smaller dashboard did not. The URL timer includes process launch.

| App | Cache MB, previous → new | Decode ms | URL ms | CPU ms | Peak RSS MiB |
|---|---:|---:|---:|---:|---:|
| Memos | 10.238 → 10.134 | 102.24 → 47.36 | 164.67 → 96.30 | 56.66 → 54.55 | 61.33 → 61.03 |
| Miaoda dashboard | 0.983 → 0.980 | 3.54 → 3.81 | 28.49 → 37.03 | 14.69 → 14.00 | 15.88 → 14.82 |

These stage times come from the 300 loaded launches.

| Server timer | Samples | Median ms | p95 ms |
|---|---:|---:|---:|
| cache-read | 160 | 0.98 | 16.10 |
| cache-parse | 160 | 2.88 | 25.34 |
| cache-graph | 160 | 1.21 | 3.98 |
| edit-render | 300 | 0.81 | 7.07 |
| journal-wait | 300 | 0.04 | 0.26 |
| journal-write | 300 | 0.06 | 0.27 |
| journal-sync | 300 | 0.84 | 20.64 |
| edit-save | 300 | 1.63 | 21.92 |

Set `LIVEPAGE_PROFILE=1` to print stage times. Cache read includes integrity checks. Cache timers apply to Vite. SQLite wait includes acquiring the writer and starting the transaction. Sync measures commit. Save includes journal work and patch preparation. The server acknowledges the revision after commit.

## Chrome and storage results for 37 apps

Chrome showed the expected edit in all 37. The four rows marked **!** also reported a browser error. A dash means the operation was outside the test.

- **Files** counts the regular files tested. **Scan M/R** counts metadata operations and reads by the Rust cache command. **NFS M/R** covers initial transfer through the mock. The 37 apps used 37 metadata operations, 169 reads, 124.709 MB and 0 writes.
- **Fetch** includes 20 ms per metadata operation and 5 MB/s for data. The eight Vite pools prefetched pinned cache files. Their measured restarts and edits needed no remote reads or writes. The other 29 projects staged a gzip archive. Dependencies, Chrome, journals and temporary files stayed local. The mock excludes local activity inside Node, SDK tools and Chrome.
- **Native and Vite** show nearest-rank p95 over 20 restarts per app for URL, Page, Save and Edit. Reveal covers 20 prepared frames. CPU and memory follow the initial workspace and 20 editor workspaces, before restart trials.
- **Dev and SDK** show one startup and one edit per app under variable host load. Dev includes project startup and a direct file change. SDK measures first static preview after build, then rebuild plus preview for the edit. These 22 rows have no durable-save p95.
- **CPU** is cumulative time of the live server and Chrome process trees. **Total** is macOS physical memory at sampling time. Peaks can be higher. Dev samples follow the edit. SDK samples follow 20 repeat navigations and exclude completed builds.

| Project | Mode | Files | Scan M/R | NFS M/R | MB | Fetch ms | URL ms | Page ms | Save ms | Edit ms | Reveal ms | CPU s | Total MiB | Chrome MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Miaoda 01 · React UI | Vite | 106 | 239/101 | 1/16 | 0.421 | 132.9 | 25.1 | 143.7 | 19.3 | 53.4 | 51.2 | 3.51 | 277.0 | 270.8 |
| Miaoda 02 · React starter | Vite | 34 | 55/20 | 1/15 | 0.188 | 72.6 | 22.6 | 125.7 | 22.4 | 53.2 | 37.4 | 3.37 | 280.9 | 276.0 |
| Miaoda 03 · React dashboard | Vite | 242 | 512/237 | 1/17 | 0.980 | 309.9 | 31.7 | 198.3 | 31.0 | 64.2 | 51.0 | 7.40 | 439.1 | 429.0 |
| Miaoda 04 · Game canvas | SDK | 58 | — | 1/1 | 0.061 | 40.0 | — | 630.1 | — | 23,565.3 | — | 2.48 | 253.8 | 251.5 |
| Miaoda 05 · Taro H5 | SDK | 44 | — | 1/1 | 0.145 | 66.1 | — | 326.0 | — | 76,522.4 | — | 3.00 | 238.9 | 236.1 |
| Miaoda 06 · Mini program web | SDK | 82 | — | 1/1 | 1.463 | 340.5 | — | 414.7 | — | 11,106.6 | — | 4.76 | 317.3 | 312.4 |
| Miaoda 07 · Expo Web | SDK | 2,955 | — | 1/1 | 9.049 | 1,851.7 | — | 343.2 | — | 17,592.1 | — | 4.01 | 357.3 | 351.8 |
| gabrielecirulli/2048 | Native | 34 | 83/23 | 1/1 | 0.330 | 116.6 | 20.9 | 137.6 | 27.2 | 68.3 | 42.7 | 4.25 | 333.5 | 327.7 |
| bradtraversy/50projects50days | Native | 3 | 30/3 | 1/1 | 0.002 | 24.0 | 21.5 | 135.2 | 25.6 | 67.1 | 40.6 | 2.92 | 242.8 | 238.5 |
| doublespeakgames/adarkroom | Native | 231 | 341/107 | 1/1 | 6.759 | 1,406.7 | 52.2 | 208.3 | 20.6 | 119.0 | 54.5 | 8.48 | 348.3 | 333.4 |
| simonw/tools | Native | 1 | 18/1 | 1/1 | 0.002 | 26.3 | 18.8 | 132.3 | 24.9 | 66.9 | 38.9 | 3.26 | 288.3 | 284.0 |
| tastejs/todomvc | Dev | 22 | — | 1/1 | 0.132 | 50.1 | — | 5,500.8 | — | 6,111.7 | — | 4.49 | 384.0 | 198.3 |
| hakimel/reveal.js | Dev | 230 | — | 1/1 | 8.177 | 1,690.1 | — | 4,548.3 | — | 196.6 | — | 4.73 | 658.5 | 227.1 |
| midudev/aprendiendo-react | Native | 10 | 35/7 | 1/1 | 0.004 | 28.7 | 24.1 | 128.3 | 30.7 | 67.7 | 49.5 | 2.80 | 269.5 | 264.3 |
| alan2207/bulletproof-react | Dev | 168 | — | 1/1 | 0.282 | 81.0 | — | 12,905.6 | — | 273.4 | — | 8.47 | 883.4 | 262.4 |
| usememos/memos | Vite | 849 | 1206/567 | 1/21 | 10.134 | 2,271.3 | 69.4 | 336.5 | 34.6 | 74.1 | 57.7 | 9.96 | 537.7 | 481.0 |
| excalidraw/excalidraw | Dev | 1,482 | — | 1/1 | 38.258 | 7,727.6 | — | 24,530.5 | — | 197.5 | — | 36.52 | 2,069.5 | 410.3 |
| TanStack/query | Native | 9 | 20/4 | 1/1 | 0.007 | 24.9 | 27.2 | 155.0 | 24.6 | 51.3 | 52.1 | 3.21 | 257.4 | 250.5 |
| gothinkster/react-redux-realworld-example-app | Native | 45 | 266/40 | 1/1 | 0.095 | 46.3 | 23.0 | 142.5 | 29.8 | 70.2 | 40.8 | 3.08 | 271.2 | 265.7 |
| taniarascia/takenote | Dev | 178 | — | 1/1 | 2.447 | 526.3 | — | 48,246.9 | — | 3,261.0 | — | 40.13 | 1,017.2 | 394.4 |
| shadcn-ui/taxonomy | Dev | 188 | — | 1/1 | 1.169 | 259.4 | — | 37,055.0 | — | 2,754.0 | — | 33.84 | 1,763.2 | 294.3 |
| vercel/commerce ! | Dev | 78 | — | 1/1 | 0.210 | 67.3 | — | 21,146.0 | — | 393.4 | — | 13.80 | 1,182.3 | 254.5 |
| tldraw/make-real ! | Dev | 68 | — | 1/1 | 1.482 | 319.7 | — | 49,918.5 | — | 23,837.3 | — | 49.73 | 2,024.6 | 531.3 |
| remix-run/indie-stack | Dev | 69 | — | 1/1 | 0.036 | 30.0 | — | 84,178.9 | — | 1,493.3 | — | 8.25 | 478.7 | 195.3 |
| antfu/vitesse-lite | Vite | 39 | 99/28 | 1/15 | 0.184 | 76.2 | 17.3 | 125.7 | 43.5 | 72.4 | 42.1 | 3.18 | 273.7 | 268.8 |
| antfu/vitesse | Vite | 81 | 197/68 | 1/16 | 0.407 | 134.4 | 19.6 | 117.6 | 18.5 | 49.6 | 38.8 | 3.50 | 316.0 | 309.7 |
| CorentinTh/it-tools | Vite | 498 | 1367/469 | 1/20 | 6.629 | 1,473.2 | 67.4 | 363.5 | 26.2 | 55.6 | 44.7 | 9.76 | 464.9 | 427.4 |
| louislam/uptime-kuma | Vite | 981 | 1884/832 | 1/20 | 8.077 | 1,856.9 | 57.0 | 324.7 | 33.5 | 63.6 | 53.3 | 7.16 | 508.6 | 459.9 |
| PanJiaChen/vue-element-admin | Dev | 307 | — | 1/1 | 0.486 | 125.5 | — | 73,547.2 | — | 1,665.3 | — | 32.33 | 1,509.3 | 412.4 |
| vuejs/docs | Dev | 515 | — | 1/1 | 3.903 | 830.5 | — | 11,928.4 | — | 120.1 | — | 7.17 | 628.5 | 268.5 |
| nuxt/hackernews | Dev | 43 | — | 1/1 | 0.150 | 54.3 | — | 49,732.3 | — | 3,092.5 | — | 14.32 | 919.2 | 251.8 |
| elk-zone/elk ! | Dev | 576 | — | 1/1 | 4.309 | 966.2 | — | 130,915.6 | — | 350.0 | — | 85.44 | 2,510.9 | 501.5 |
| sveltejs/realworld | Dev | 62 | — | 1/1 | 0.096 | 44.1 | — | 11,668.7 | — | 7,897.8 | — | 7.04 | 570.2 | 211.7 |
| solidjs/solid-docs | Dev | 418 | — | 1/1 | 8.168 | 1,674.0 | — | 31,152.3 | — | 20,486.9 | — | 31.48 | 2,184.9 | 319.9 |
| preactjs/preact-www | Dev | 640 | — | 1/1 | 4.616 | 965.7 | — | 12,132.2 | — | 1,836.9 | — | 9.15 | 649.6 | 253.9 |
| satnaing/astro-paper | Dev | 153 | — | 1/1 | 5.699 | 1,192.3 | — | 24,561.7 | — | 886.2 | — | 12.49 | 915.0 | 247.9 |
| gothinkster/angular-realworld-example-app ! | Dev | 88 | — | 1/1 | 0.150 | 54.3 | — | 12,889.7 | — | 4,228.6 | — | 18.41 | 1,512.7 | 217.6 |

### SDK web outputs

| Template | First build ms | Rebuild ms | Open rebuilt page ms |
|---|---:|---:|---:|
| Miaoda 04 · Game canvas | 55,803.6 | 23,445.9 | 119.4 |
| Miaoda 05 · Taro H5 | 95,098.4 | 76,355.7 | 166.7 |
| Miaoda 06 · Mini program web | 24,539.8 | 10,787.3 | 319.3 |
| Miaoda 07 · Expo Web | 134,779.3 | 17,324.1 | 268.0 |

### Scope and reproduction

Use the [matrix and storage commands](docs/evaluation.md#measure-first-workspace-startup-and-remote-reads). Run each cacheable app separately with `node bench/load.mjs node bench/matrix.mjs "$CORPUS" owner/project --deps "$DEPS" --mode latency --nfs --logic --preload --edits 20`. The reported run prepared all inputs before starting the load driver. It used the release build with `bench-nfs`, two LivePage workers and managed Chrome. The single HTML test used the selected file. The React examples used their monorepo lockfiles and React Redux used its installed Bun lock.

For the framework projects use `--mode cold --nfs --edits 1`. Dev and SDK checks ran on the previous release with unchanged project-script and static-serving code during other work. They used Node 24.22.2 except for TakeNote's webpack script, which used Node 16.20.2 and Dart Sass. TakeNote needed a retry after a startup timeout. IT-Tools cache creation exceeded a 200 s timeout during simultaneous builds. The successful retry took 164 s including preparation and prefetch. Indie Stack used a generated Prisma client. Local fixtures covered selected backend calls, the Preact release, the mini-program feed and the game canvas host. These checks cover visible web output and a specific edit in each app. They do not exercise complete backends or native devices.

TodoMVC, Make Real, Svelte RealWorld and Solid Docs needed a reload to show the edit.
Commerce returned HTTP 500. Make Real reported an image decode error. Elk logged a failed module fetch. Angular reported an unhandled object. All four still showed the target text after editing.

## Vite Sandbox, Render Tool and LivePage

This [earlier comparison](https://github.com/wolvever/livepage-rs/blob/2cedbc8bf99d65061ffab3d918a5124e5059f577/PERF.md) covers four input sizes. This pass reran the 37 apps.

The common input was Miaoda React UI at `95237ceb9dde`, with Vite 8.3.8, Tailwind and the installed dependencies. The [growth fixture](bench/growth.mjs) adds 20, 100 or 500 TypeScript modules. The page imports every module and shows a checksum based on all their results. The unchanged starter has 106 source files. This is a wide, shallow import graph. Larger components, extra packages and data requests can have different costs.

Each cell below is **one timed run in milliseconds**, under the same two CPU workers and sync writer as the pool tests. The comparison ran separately. Tool order alternated by size. All times start after staging, with Chrome running. Live previews end on two frames of expected text. All production builds wrote a new output directory. The runner then opened each output in Chrome and verified the expected heading and checksum.

| Added files | Total | Vite Sandbox preview | Render Tool build + open | LivePage dev | LivePage cached preview | Vite Sandbox build | Render Tool build | LivePage cold build | LivePage repeat build |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Starter | 106 | 8,827.0 | 2,196.0 | 4,801.9 | 110.6 | 5,340.5 | 2,057.1 | 2,147.9 | 54.5 |
| +20 | 126 | 8,407.3 | 4,077.1 | 3,654.1 | 98.4 | 4,775.2 | 3,461.9 | 2,738.0 | 41.1 |
| +100 | 206 | 10,762.3 | 3,591.8 | 5,081.4 | 129.8 | 3,868.7 | 3,458.9 | 3,027.4 | 43.9 |
| +500 | 606 | 10,830.1 | 3,265.7 | 6,633.2 | 102.2 | 4,936.0 | 3,162.3 | 3,431.2 | 36.8 |

- **Vite Sandbox** used its CLI launcher and cloud Vite config at `a0c0ad4` with a fresh dependency cache. Its build ran `npx vite build --base=./`.
- **Render Tool** used the production Vite worker at `ea89364` with a relative base. This worker supplies its own configuration and skips the project Vite config. It has no live development server in this test. The preview column adds the time to open its output on the same static server used for every tool. This path has no live edit timing.
- **LivePage** used `dev --vite` with a clean dev cache, then `serve --cache` from the prepared local file in a fresh process and journal. The cached start excludes preparation. `build --vite --outDir dist` used the original source and project configuration. The cold build preceded cache creation. The first production build after preparation populated the separate release cache. Repeat wrote a new directory from that unchanged release.
- The two existing tools ran at the local process boundary. The comparison excludes service routing, provisioning, dependency installation, uploads and CDN time. A cached LivePage result assumes the same template and matching environment. It should be compared with the cost of preparation and the number of future starts.

At +500 files the LivePage prepared page took 102.2 ms and the edit took 99.3 ms. The +20 run took 118.7 ms to acknowledge its save. This small set includes slower individual saves than the 37-app run. Use the larger sample for percentiles. Preview cache creation took 2.30–3.97 seconds across sizes.

### Restart and repeat build

The second pass ran in reverse size order. Vite Sandbox restarted with the dependency cache in place. Render Tool and Vite Sandbox repeated their own production commands on the unchanged source, each writing a new output directory. Chrome verified all outputs again. LivePage columns repeat the cache and release reuse results from the first table for comparison. Some restarts took longer than the first launch. For example, the +100 Vite Sandbox restart took 14.55 seconds. These single observations include scheduling delays. They cannot establish how cost changes per file.

| Added | Vite Sandbox restart ms | LivePage cached preview ms | Render Tool rebuild + open ms | Vite Sandbox rebuild ms | Render Tool rebuild ms | LivePage repeat build ms |
|---|---:|---:|---:|---:|---:|---:|
| Starter | 12,940.3 | 110.6 | 4,429.4 | 22,572.3 | 4,147.3 | 54.5 |
| +20 | 12,474.9 | 98.4 | 12,476.4 | 14,189.3 | 12,257.5 | 41.1 |
| +100 | 14,549.8 | 129.8 | 4,095.4 | 4,354.8 | 3,817.4 | 43.9 |
| +500 | 6,243.1 | 102.2 | 2,719.7 | 3,667.0 | 2,599.8 | 36.8 |

### Live preview and first edit

The two dev servers received the same direct file write. The prepared workspace received those bytes in an editor request and returned saved revision 1. Edit includes the visible result. CPU covers the live server tree and change in Chrome CPU through the edit. Exited child processes can be absent. Memory is the combined physical footprint at that point. The runner created a new browser context per operation in one shared Chrome.

| Added | Path | URL ms | Page ms | Save ms | Edit ms | CPU s | Total MiB | Chrome MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Starter | Vite Sandbox | 3,979.6 | 8,827.0 | — | 179.8 | 4.27 | 727.1 | 200.4 |
| Starter | Vite Sandbox restart | 7,409.0 | 12,940.3 | — | 297.2 | 4.73 | 598.6 | 204.1 |
| Starter | LivePage dev | 909.6 | 4,801.9 | — | 169.0 | 3.93 | 651.0 | 182.3 |
| Starter | LivePage cache | 16.4 | 110.6 | 33.7 | 48.8 | 0.14 | 172.5 | 166.0 |
| +20 | Vite Sandbox | 5,456.2 | 8,407.3 | — | 265.0 | 4.38 | 735.7 | 211.4 |
| +20 | Vite Sandbox restart | 5,996.1 | 12,474.9 | — | 368.3 | 4.76 | 606.6 | 202.0 |
| +20 | LivePage dev | 772.0 | 3,654.1 | — | 149.5 | 3.77 | 670.5 | 186.7 |
| +20 | LivePage cache | 17.3 | 98.4 | 118.7 | 149.3 | 0.16 | 174.1 | 167.4 |
| +100 | Vite Sandbox | 7,924.8 | 10,762.3 | — | 270.2 | 4.90 | 688.3 | 209.1 |
| +100 | Vite Sandbox restart | 5,898.6 | 14,549.8 | — | 313.9 | 5.12 | 609.7 | 214.6 |
| +100 | LivePage dev | 1,340.8 | 5,081.4 | — | 263.7 | 4.93 | 647.9 | 185.5 |
| +100 | LivePage cache | 35.6 | 129.8 | 73.4 | 103.0 | 0.17 | 173.4 | 166.0 |
| +500 | Vite Sandbox | 3,493.7 | 10,830.1 | — | 1,248.6 | 7.60 | 753.7 | 234.1 |
| +500 | Vite Sandbox restart | 2,294.3 | 6,243.1 | — | 732.3 | 5.87 | 621.8 | 230.1 |
| +500 | LivePage dev | 1,821.4 | 6,633.2 | — | 819.4 | 6.78 | 689.6 | 202.2 |
| +500 | LivePage cache | 21.4 | 102.2 | 92.2 | 99.3 | 0.19 | 186.1 | 176.7 |

### Production files and reuse

Open starts at static server launch and includes navigation and content verification. File sizes below cover all emitted files. Vite Sandbox and LivePage cold outputs matched byte for byte in 4/4 cases. Each of the three tools reproduced its own output byte for byte on all four unchanged builds. Render Tool emitted smaller bundles with its own configuration.

| Added | Prepare preview ms | First build after prepare ms | Repeat build ms | Vite Sandbox open ms | Render Tool open ms | LivePage open ms | Vite Sandbox files / KiB | Render Tool files / KiB | LivePage files / KiB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Starter | 2,299.9 | 1,846.2 | 54.5 | 213.5 | 138.9 | 116.7 | 15 / 497 | 15 / 428 | 15 / 497 |
| +20 | 3,313.2 | 2,545.0 | 41.1 | 243.1 | 615.2 | 301.2 | 15 / 497 | 15 / 429 | 15 / 497 |
| +100 | 2,577.1 | 2,160.7 | 43.9 | 169.0 | 132.9 | 167.4 | 15 / 500 | 15 / 432 | 15 / 500 |
| +500 | 3,967.6 | 2,815.0 | 36.8 | 231.3 | 103.4 | 140.8 | 15 / 513 | 15 / 445 | 15 / 513 |

Each input was staged once through the NFS mock. All tools used this local source tree. Fetch and unpack times are separate from the preview and build clocks.

| Added | Remote metadata / reads / writes | Bytes | Fetch ms | Unpack ms |
|---|---:|---:|---:|---:|
| Starter | 1/1/0 | 155,171 | 54.1 | 55.3 |
| +20 | 1/1/0 | 156,423 | 54.9 | 53.4 |
| +100 | 1/1/0 | 160,945 | 54.7 | 77.5 |
| +500 | 1/1/0 | 185,016 | 60.8 | 173.8 |

## Earlier measurements

### Why an unrelated file used to take 2.3 seconds

The [previous run](https://github.com/wolvever/livepage-rs/blob/d2968db9384dd9bc5db0c43bd59f61e12e59cdd7/PERF.md) added a standalone TypeScript file. LivePage could patch an existing component and its new import together, but a helper on its own had no existing component to patch. It reserved a worker, set up a private source tree and started Vite before acknowledging the save. The 2.3 s included that work.

We repeated the dashboard storage probe under the same load driver on both versions. Each used one initial trial and 20 timed launches. This probe measures persistence without Chrome. The visible edit measurements use actual changes to the page.

| Dashboard helper addition | Save p95 ms | Vite starts in 21 launches |
|---|---:|---:|
| Previous main | 1,173.5 | 21 |
| 451e17f | 34.9 | 0 |

The new path checks syntax, new filenames and project discovery rules. An eligible unreferenced helper reuses the compiled page and advances the displayed revision without a frame reload. The server still waits for the FULL commit. This shortcut covers a limited set of new JS and TS declarations under `src/`. Ambiguous imports, possible name collisions, globs and unfamiliar configuration use Vite.

The sections below preserve the prior results for comparison. Their startup clocks and storage paths differ from the first-workspace test above.

### Did cached Vite reach 100 ms?

**First edit 43.4 ms p95. Direct startup 231.9 ms p95.** The eight prepared Vite apps contributed 160 new workspaces per pass. 8/8 apps met the edit target and 4/8 met the startup target. The direct startup misses were Miaoda 03 · React dashboard, usememos/memos, CorentinTh/it-tools, louislam/uptime-kuma.

- Creating a workspace took 2.3 ms p95. The viewer document was ready at 36.6 ms p95. From that event to visible application content took 202.0 ms p95. Each new origin still has to load and run the app. These separate percentiles do not add. During warm-up, Memos and Uptime Kuma transferred 2.90 MB and 2.77 MB respectively.
- Revealing an editor frame that was already loaded took **50.5 ms p95**. The next edit took **49.9 ms p95**. All eight apps met both targets. Frame preparation took 278.2 ms p95. The full interval from workspace request through reveal took 322.0 ms p95. Use this option when template selection gives the editor time to start loading.
- Across all 15 pools, direct startup and edit took **229.9 / 64.3 ms p95**, with 9/15 and 15/15 apps under 100 ms. The 11 component and import cases took 42.5 ms p95 to edit. FULL saves across all pools took 11.1 ms p95. The edit clock includes saving. There were no development server starts in either pass.
- The median Vite pool series used 6.29 CPU seconds and 298.0 MiB including Chrome for direct previews and 5.84 CPU seconds and 374.6 MiB including Chrome for the editor. The editor keeps an extra document alive. Avoid preloading pages with side effects.

The table uses a second run after the large checkout copies finished. During the first pass, with concurrent disk activity, the eight Vite pools took 251.3 / 79.5 ms p95 for direct startup / edit and 50.1 / 49.2 ms for reveal / edit. Other workloads shared the host throughout testing. The second editor pass overlapped a low-priority Rust build.

### CPU and consecutive edits

For these two apps, CPU fell **66% on React and 80% on Vue**. Vue still exceeded the 100 ms target across consecutive edits.

The previous release started a Vite server on the second edit to a new component and helper pair. LivePage now keeps the prepared page when it can validate both files against the original component. It sends small changes with their revision. A reload still reads the saved script. Complex changes still start Vite.

| Prepared app | Vite starts | Second edit ms | All edits p95 ms | CPU s | Total MiB |
|---|---:|---:|---:|---:|---:|
| Miaoda React starter | 3 → 0 | 4,668.0 → 36.6 | 1,003.7 → 51.3 | 4.78 → 1.60 | 343.4 → 189.3 |
| Vitesse Lite | 3 → 0 | 4,884.9 → 49.2 | 356.1 → 115.0 | 7.76 → 1.54 | 407.4 → 184.8 |

Each cell shows `6158217` → this change. Each build ran three times, with one workspace and 20 consecutive FULL saves per run. The first adds a sibling function and calls it in a component. The next 19 change the calculation in that component. Each save must advance the revision and show the computed result across two frames. The table sums starts, takes p95 across 60 edits per build and reports medians for other columns. A single slow switch can fall outside p95, so the second edit has its own column. Some runs overlapped compilation or other browser trials.

#### Direct development with the project's Vite

These checks force `dev --vite` on a fresh checkout. The server must load project configuration. It now tracks a source overlay, skips a second import walk when Vite schedules transforms, and lets Chrome reuse versioned immutable optimizer files. Source still revalidates. CPU fell 3.2% on Vue and rose 1.5% on React. These small changes are within the spread of the runs.

| Project | Start to visible ms | First edit ms | Edits p95 ms | CPU s | Total MiB |
|---|---:|---:|---:|---:|---:|
| TanStack Query React | 1,909 → 2,007 | 85.9 → 98.2 | 100.0 → 115.1 | 4.69 → 4.75 | 530.4 → 533.9 |
| Vitesse Lite Vue | 4,518 → 4,478 | 182.6 → 156.8 | 117.6 → 223.6 | 6.27 → 6.07 | 570.4 → 565.0 |

Four launches per version, in alternating order. Each launch used one repeat navigation and 20 direct disk edits. Values are medians except p95 over 80 edits per version. The first navigation includes LivePage launch with Chrome running. The third new run overlapped other browser work. On the new release, Vue configuration alone took a median 2,432 ms of 2,610 ms for Vite server creation. The final file sync took 0.8 ms on React and 0.5 ms on Vue. React discovery varied from 0.8 to 240 ms on T7. On Vue the repeat optimizer transfer fell from 1,500 bytes to zero. The React API fixture disabled browser caching and both versions transferred 1,082,662 dependency bytes again. React logged a duplicate root warning and Vue logged a blocked external request in both versions.

In separate runs with **20 repeat navigations and 20 edits**, p95 was **249.9 / 83.6 ms** on React and **200.2 / 116.7 ms** on Vue. This measures a live dev server, with a different sample count and cache lifecycle from the template pools. See the [earlier operation profile](docs/vite-profile.md) and [27 December build, deployment ZIP and 100-workspace memory results](https://github.com/wolvever/livepage-rs/blob/61582179adc987474b6b936e443c4407a69f42b0/PERF.md).

### File I/O on layered and remote storage

Directory names and types are shared across discovery passes for one scan. The index stops retaining entries at 32,768 names and directory records. A new scan sees new files. LivePage checks for the output registry once per root. Vite receives the full checkout on local worker launch or restart, then only changed files and deletions.

| Prepared checkout | Directory listings before → after | Median cached prepare ms before → after |
|---|---:|---:|
| Miaoda dashboard | 48 → 25 | 31.3 → 31.0 |
| Memos | 119 → 61 | 130.7 → 129.4 |
| IT Tools | 407 → 138 | 105.8 → 93.8 |

Ten launches per build per checkout in alternating order, all zero recompiles. The baseline listing count is actual reads plus reused visits from `LIVEPAGE_PROFILE=1`. These count directory requests in LivePage. Kernel calls and network round trips can differ.

Use a [digest-pinned cache file and local cache](docs/vite-workspaces.md) for read-only NFS or S3 mounts. The first miss reads one object and populates a private cache atomically. A hit validates local bytes without opening the mounted cache file. Keep installed packages and temporary work on local storage. Keep the journal on storage that meets the durability requirement. An S3 stream on stdin still reads the object on each launch.

The dashboard cache file contained 2,830,413 bytes. After priming, the source cache file was unavailable for 20 fresh processes. All 20 opened the pool and saved a component and helper. On the final build, p95 was 36.3 ms to ready, 38.5 ms from process launch to workspace creation and 24.6 ms for the separate FULL save. The initial warm-up took 213.3 ms to ready. An earlier run of 20 cache hits measured 31.4 / 34.9 / 41.1 ms respectively. These are local T7 cache hits without Chrome. No NFS or S3 mount was available for a network measurement.

#### NFS cost model

**The dashboard spent 5.66 seconds of its 6.23 seconds of modeled I/O on metadata.** Its prepared checkout needed 242 `lstat` calls, 11 `stat` calls, 25 directory listings, two path resolutions and three opens. A single cache file cut the measured median time to service readiness from 6,309 to 634 ms on a cache miss. A digest-pinned local hit took 24 ms and made no calls to the remote directory.

The [benchmark mock](docs/evaluation.md#model-a-slow-nfs-mount) ran on T7. It counted LivePage's Rust template calls under one selected directory. Each metadata call cost 20 ms, including failed probes. Reads and writes in each process shared 5,000,000 bytes/s. Model time in ms is `20 × metadata + bytes / 5,000` for serial calls. Local and mock are measured wall times for the same binary with delays off and on. Both include the local work. Real NFS clients can cache or combine operations.

| App | Path | Metadata calls | Reads / writes | Bytes | Model ms | Local ms | Mock ms |
|---|---|---:|---:|---:|---:|---:|---:|
| Miaoda dashboard | Prepared checkout | 283 | 3 / 0 | 2,850,757 | 6,230.2 | 33.3 | 6,309.0 |
| Miaoda dashboard | Cache file miss | 1 | 19 / 0 | 2,830,413 | 586.1 | 45.7 | 633.8 |
| Miaoda dashboard | Local hit | 0 | 0 / 0 | 0 | 0.0 | 24.9 | 24.3 |
| Miaoda dashboard | Publish layer | 262 | 0 / 236 | 1,191,913 | 5,478.4 | 76.8 | 5,699.3 |
| Miaoda dashboard | Publish cache file | 5 | 0 / 2 | 2,830,413 | 666.1 | 152.4 | 819.5 |
| Miaoda React starter | Prepared checkout | 45 | 3 / 0 | 410,777 | 982.2 | 12.8 | 1,004.9 |
| Miaoda React starter | Cache file miss | 1 | 16 / 0 | 414,750 | 103.0 | 20.6 | 125.0 |
| Miaoda React starter | Local hit | 0 | 0 / 0 | 0 | 0.0 | 15.8 | 13.1 |
| Miaoda React starter | Publish layer | 25 | 0 / 19 | 199,591 | 539.9 | 20.2 | 573.6 |
| Miaoda React starter | Publish cache file | 5 | 0 / 2 | 414,750 | 182.9 | 60.1 | 244.3 |
| Vitesse Lite | Prepared checkout | 79 | 4 / 0 | 392,265 | 1,658.5 | 14.5 | 1,686.1 |
| Vitesse Lite | Cache file miss | 1 | 16 / 0 | 388,049 | 97.6 | 20.6 | 116.6 |
| Vitesse Lite | Local hit | 0 | 0 / 0 | 0 | 0.0 | 14.8 | 13.7 |
| Vitesse Lite | Publish layer | 38 | 0 / 26 | 262,802 | 812.6 | 23.2 | 851.4 |
| Vitesse Lite | Publish cache file | 5 | 0 / 2 | 388,049 | 177.6 | 57.6 | 240.6 |

These are 108 fresh processes. Elapsed times are medians of three trials per mode, or six for local hits. Calls and bytes matched on every repeat. Reads and writes count nonempty transfers. One cache file open reads the header and then streams the rest in chunks. Each checkout used an existing Vite build. The checkout rows charge the app tree. Cache file and layer rows charge the object directory. Installed dependencies, scratch space, the local copy and the FULL journal stayed on local storage.

- **Load** measures process launch to pool readiness without Chrome. A miss includes validation and filling the empty cache. Each miss was followed by two new processes using that cache.
- **Publish** measures process launch through exit with a fresh output path and no recompile. A layer contains source files and an index. A cache file also includes the prepared page. On the dashboard the cache file wrote 2.4 times as many bytes but reduced elapsed time by 86% with delays because metadata calls fell from 262 to five.
- **Save** changed component logic and imported a new helper in all 72 workspace trials. From template load through the first durable save, the mock counted zero further remote calls. Save p95 across the three apps was 23.1 ms locally and 14.4 ms with delays (36 each). Neither sample paid simulated I/O during the save. These times do not show a speedup from the mock.

**Modeled I/O for the other five Vite pools.** Two launches of each prepared checkout and each file on a cold mount gave identical counts per path. Each cache file needed one metadata operation to open it. The times below come from the counts alone. They exclude local CPU time and timer overhead.

| App | Checkout metadata | Checkout reads | Checkout bytes | Checkout ms | Cache file reads | Cache file bytes | Cache file ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| Miaoda React UI | 148 | 3 | 1,067,430 | 3,173.5 | 18 | 1,124,313 | 244.9 |
| Memos | 646 | 3 | 21,558,781 | 17,231.8 | 22 | 21,606,680 | 4,341.3 |
| Vitesse | 137 | 4 | 916,804 | 2,923.4 | 17 | 929,556 | 205.9 |
| IT Tools | 907 | 5 | 14,956,984 | 21,131.4 | 21 | 15,248,330 | 3,069.7 |
| Uptime Kuma | 1,064 | 4 | 18,651,179 | 25,010.2 | 22 | 18,652,091 | 3,750.4 |

A separate IT Tools check measured one launch per path in each mode, including process shutdown after readiness. The checkout took 87.8 ms locally and 21,368.1 ms with delays. The cache file took 66.5 ms locally and 3,141.3 ms with delays.

For this storage profile, prepare locally, publish one immutable cache file and keep a verified copy on each pod. The first download exceeded 100 ms on all three apps in the timed table. The five additional cache files also exceed 100 ms in the model. Fetch it before serving the first workspace to remove the download from that request.

#### Prefetch a reusable cache

The [cache command](docs/vite-workspaces.md#create-a-reusable-cache) produced a 2,830,413-byte cache file of the Miaoda React dashboard. With the same NFS mock, the median of three transfers to an empty local cache was 628.4 ms. Each transfer opened the cache file once. With the remote file removed, 20 runs of the same pinned prefetch command took 27.6 ms p95 and made zero remote calls. The pod directory held only the lockfile and installed dependencies.

Each trial started a new service process and created one workspace. The first launch was separate. Each save changed component logic and imported a new helper with FULL sync. All runs used the verified local cache file, without Chrome or a Vite rebuild. The counters recorded no remote calls during startup or the edit.

| Run | Samples | Pool ready p95 ms | Workspace from launch p95 ms | Save p95 ms |
|---|---:|---:|---:|---:|
| Initial | 20 | 24.3 | 26.3 | 147.8 |
| Repeat | 20 | 29.9 | 32.6 | 11.8 |
| Fresh local journal | 100 | 30.6 | 33.0 | 12.6 |

With the fresh journal, the separate first launch took 74.3 ms to pool readiness and 126.5 ms through workspace creation. Its save took 67.8 ms. The next 100 saves peaked at 14.0 ms. The initial 20-sample run had a slow tail in local saves. The cause is unknown.

### Results by app

| App | Method | Startup ms | Edit ms | Ready frame open / edit ms | CPU s | Total MiB | Chrome MiB | Prior stock Vite start / edit ms | Check |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| Miaoda 01 · React UI | Vite pool | 85.3 | 34.4 | 31.4 / 47.8 | 4.0 | 219.8 | 213.0 | 707.8 / 722.8 | component + import |
| Miaoda 02 · React starter | Vite pool | 81.9 | 33.7 | 34.2 / 33.6 | 3.7 | 219.8 | 214.4 | 729.8 / 485.4 | component + import |
| Miaoda 03 · React dashboard | Vite pool | 177.7 | 41.8 | 44.4 / 50.0 | 8.2 | 376.6 | 363.3 | 892.1 / 898.1 | component + import |
| Miaoda 04 · game canvas | SDK | 56.0 | 15,241.3 | — | 2.2 | 239.0 | 236.7 | 214.1 / 19107.8 | SDK rebuild |
| Miaoda 05 · Taro H5 | SDK | 100.9 | 114,438.3 | — | 2.5 | 236.8 | 234.0 | 240.1 / 40540.9 | SDK rebuild |
| Miaoda 06 · mini program web | SDK | 147.1 | 9,087.7 | — | 3.6 | 345.2 | 340.4 | 575.7 / 18153.7 | SDK rebuild |
| Miaoda 07 · Expo Web | SDK | 98.4 | 21,660.5 | — | 3.3 | 361.1 | 355.6 | 212.2 / 34580.4 | SDK rebuild |
| gabrielecirulli/2048 | Native pool | 68.8 | 50.0 | 38.2 / 51.2 | 4.7 | 248.6 | 243.4 | 695.7 / 1175.9 | HTML |
| bradtraversy/50projects50days | Native pool | 66.2 | 33.5 | 35.5 / 35.7 | 3.4 | 195.5 | 191.3 | 216.4 / 265.4 | HTML |
| doublespeakgames/adarkroom | Native pool | 137.1 | 76.2 | 45.0 / 97.0 | 9.1 | 302.3 | 292.3 | 521.5 / 384.3 | JS reload |
| simonw/tools | Native pool | 67.1 | 35.4 | 43.4 / 59.8 | 3.8 | 227.1 | 222.9 | 266.7 / 335.4 | HTML |
| tastejs/todomvc | Dev ×2 | 65.7 | 6,112.5 | — | 4.9 | 409.8 | 205.1 | — | source change · reload |
| hakimel/reveal.js | Dev ×2 | 101.1 | 298.8 | — | 4.5 | 679.0 | 244.2 | 433.4 / 549.6 | source change |
| midudev/aprendiendo-react | Native pool | 65.5 | 33.3 | 38.0 / 49.8 | 3.5 | 208.8 | 203.5 | 293.0 / 392.2 | component + import |
| alan2207/bulletproof-react | Dev ×2 | 1,484.2 | 623.7 | — | 9.9 | 898.6 | 261.3 | 633.1 / 292.2 | source change |
| usememos/memos | Vite pool | 210.9 | 43.2 | 51.3 / 49.9 | 11.3 | 428.8 | 374.0 | 2709.4 / 5299.9 | component + import |
| excalidraw/excalidraw | Dev ×2 | 884.7 | 229.6 | — | 31.9 | 1,978.6 | 401.2 | 6633.9 / 223.2 | source change |
| TanStack/query | Native pool | 100.0 | 33.6 | 47.5 / 47.9 | 4.2 | 204.5 | 199.3 | 1046.0 / 721.5 | component + import |
| gothinkster/react-redux-realworld-example-app | Native pool | 97.8 | 33.7 | 49.7 / 35.5 | 4.0 | 206.2 | 200.6 | — | component + import |
| taniarascia/takenote | Dev ×2 | 901.7 | 3,330.8 | — | 35.6 | 1,330.9 | 381.0 | — | source change |
| shadcn-ui/taxonomy | Dev ×2 | 968.4 | 3,203.4 | — | 43.4 | 1,830.9 | 273.4 | — | source change |
| vercel/commerce | Dev ×2 | 908.4 | 482.6 | — | 14.7 | 1,194.8 | 264.5 | — | source change · page error |
| tldraw/make-real | Dev ×2 | 5,601.0 | 22,713.2 | — | 54.9 | 2,162.5 | 594.6 | — | source change · reload · page error |
| remix-run/indie-stack | Dev ×2 | 149.2 | 1,118.6 | — | 7.0 | 629.0 | 207.9 | — | source change |
| antfu/vitesse-lite | Vite pool | 80.8 | 35.3 | 42.6 / 36.2 | 3.8 | 203.2 | 198.2 | 335.8 / 326.7 | component + import |
| antfu/vitesse | Vite pool | 82.2 | 50.4 | 39.0 / 36.1 | 4.4 | 213.1 | 206.6 | 268.1 / 384.2 | component + import |
| CorentinTh/it-tools | Vite pool | 239.3 | 43.7 | 56.2 / 50.8 | 11.3 | 544.6 | 506.7 | 955.3 / 704.6 | component + import |
| louislam/uptime-kuma | Vite pool | 246.6 | 32.9 | 50.5 / 47.3 | 8.4 | 376.2 | 335.1 | 619.1 / 599.0 | component + import |
| PanJiaChen/vue-element-admin | Dev ×2 | 373.2 | 1,538.8 | — | 35.7 | 1,816.2 | 426.4 | — | source change |
| vuejs/docs | Dev ×2 | 2,694.2 | 194.4 | — | 7.6 | 615.8 | 276.9 | — | source change |
| nuxt/hackernews | Dev ×2 | 2,175.2 | 8,992.3 | — | 18.0 | 1,036.6 | 309.7 | — | source change · reload |
| elk-zone/elk | Dev ×2 | 2,323.9 | 372.3 | — | 53.0 | 2,471.7 | 434.9 | — | source change |
| sveltejs/realworld | Dev ×2 | 583.9 | 697.1 | — | 5.6 | 589.1 | 210.3 | 601.5 / 7219.9 | source change |
| solidjs/solid-docs | Dev ×2 | 8,996.8 | 10,584.3 | — | 36.2 | 2,077.6 | 374.8 | 3285.1 / 14415.5 | source change · reload · hydration |
| preactjs/preact-www | Dev ×2 | 534.5 | 3,920.9 | — | 10.6 | 682.5 | 265.8 | 810.9 / 2094.8 | source change |
| satnaing/astro-paper | Dev ×2 | 248.9 | 480.3 | — | 15.8 | 925.6 | 241.3 | — | source change |
| gothinkster/angular-realworld-example-app | Dev ×2 | 214.8 | 2,839.9 | — | 19.4 | 1,514.7 | 235.1 | — | source change |

- **Pool** uses one running template service and one Chrome tab per app. After one warm-up, 20 new workspaces each receive a distinct origin. Startup runs from request to visible content. Edit runs from submission at revision zero through revision one and the changed text on two animation frames. P95 uses nearest rank over individual samples. The separate editor pass uses managed browser settings and one preloaded frame. Neither pass times Chrome launch or initial compilation.
- **Dev ×2** uses the project's own development server. Startup is one warm navigation. Edit is the first of two direct file changes. These are individual samples. A reload flag includes timeout and recovery for at least one edit. **SDK** uses 20 warm navigations to built files and one SDK rebuild plus a verified load of the new output. The game uses a canvas harness. The mini program uses a local feed. These checks cover web output only.
- **CPU and memory** cover the server and Chrome process trees alive at the last edit or the last warm SDK load. CPU is cumulative through that point. Memory is physical footprint at that point. Chrome is included in total. Exited workers, SDK builds and peak usage are outside these samples. The initial framework trials and SDK builds used the previous release on unchanged project and SDK paths. The SDK previews and the Elk repeat used the final binary. The two pool passes and direct Vite comparison preceded the final fallback for pages with a script policy.
- **Prior stock Vite** comes from the linked 27 December report. That test used a new tab, a shared origin and filesystem edits. For some framework rows the project already ran Vite. SDK rows used Vite to serve generated files. A dash means the measurement does not apply or was unavailable.
- **Limitations** include a service error in Commerce, an image decode error in Make Real and a hydration mismatch in Solid Docs. Elk reported a failed dynamic import during dependency optimization. The table uses the repeat with warm dependencies. Some apps need local API responses, generated Prisma clients or the [Solid test config](bench/solid.config.ts). TakeNote used Node 22, Dart Sass 1.98 and PostCSS 8.5.35. The checks verify the chosen page and change only.

### Reproduce

See the [installation instructions and test scope](docs/evaluation.md). Use disposable copies with dependencies installed. The private templates and credentials stay outside this repository.

For the consecutive edit test, start a prepared Vite pool and open one new workspace. Call [change](bench/change.mjs) with the original source, `logic: true` and indices 1 through 20. Keep the new helper in the first request only. Submit `editor/draft` with the preceding saved revision as `base`. Wait for [visible](bench/latency.mjs) to confirm the new computed label before the next save. The standard latency command creates a new workspace per edit.

```sh
cargo build --release --locked
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 20
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 20 --preload
node bench/matrix.mjs "$CORPUS" TanStack/query antfu/vitesse-lite --deps "$DEPS" --mode cold --engine vite --logic --local --navigations 20 --edits 20
node bench/matrix.mjs "$CORPUS" remix-run/indie-stack --deps "$DEPS" --mode browser --edits 2 --local
LIVEPAGE_PROFILE=1 livepage cache "$APP" --vite --json
LIVEPAGE_CACHE_DIGEST="$DIGEST" LIVEPAGE_CACHE_DIR="$CACHE" \
  node bench/storage.mjs "$APP" "$MOUNT/template.lp" --change "$EDIT" --runs 20
```

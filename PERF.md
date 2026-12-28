# LivePage preview performance

28 December 2026 · Apple M1, 16 GiB, external T7, Chrome 159.0.8154.113. Seven Miaoda projects and [30 pinned public projects](bench/projects.json).

## First workspace under load

**Fresh process to visible page 394.1 ms p95. First durable save 94.0 ms p95. First edit visible 129.1 ms p95.** Opening a preview that the editor had already loaded took **58.0 ms p95**. Its full preparation and reveal took 360.6 ms. Only one project reached the 100 ms first-page target at p95. Eleven met it for durable saves. The reveal clock assumes the application is ready.

The 15 cacheable projects each ran 20 fresh LivePage processes and 20 additional workspaces in a running pool. Each fresh process used a new local journal and origin. Cache preparation and download finished before the timer started. Chrome and the HTTP caller were running. Two CPU workers ran continuously. A disk worker synced 64 KiB writes on the same drive with a 20 ms pause between writes. The [load driver](bench/load.mjs) ran outside the measured process trees.

| Operation | p95 ms | Trials under 100 ms | Projects with p95 under 100 ms |
|---|---:|---:|---:|
| Launch to workspace URL | 94.5 | 287/300 | 13/15 |
| Launch to first visible content | 394.1 | 88/300 | 1/15 |
| Submit first edit to FULL commit and saved revision 1 | 94.0 | 287/300 | 11/15 |
| Submit first edit to visible change, including save | 129.1 | 275/300 | 8/15 |
| Reveal an already loaded editor frame | 58.0 | 297/300 | 14/15 |
| Allocate a workspace in a running pool through reveal | 360.6 | 77/300 | 0/15 |
| First durable save in that workspace | 44.4 | 297/300 | 14/15 |
| First visible edit in that workspace | 100.4 | 284/300 | 11/15 |

Time from URL to visible content alone reached **308.5 ms p95**. Chrome still has to load a separate origin, execute application code and show the expected text on two animation frames. The eight Vite pools measured 443.5 ms to first content, 99.8 ms to commit and 136.7 ms to show the change at p95. Eleven pool projects exercised a new import, helper and component logic. The other four exercised text or expressions. None of the 15 running pools started the Vite development server during these edits.

The median running pool used **3.62 CPU seconds** and **288.9 MiB** with Chrome. Chrome alone accounted for a median 284.7 MiB. The editor starts the preview as soon as it receives the URL. It raises the frame priority and keeps the same frame when the user opens it. For large files that still share the original bytes, the server derives the HTTP validator from the verified cache digest and path. Changed files use their own content hash.

The initial launch can also stall on local work. In the first Uptime Kuma pool process, reading and verifying the file took 168.6 ms, decoding took 35.0 ms and preparing the graph took 193.1 ms. These numbers come from one startup trace. The restart trials reuse the same local file.

### Host contention

The machine also ran other jobs. During the first pass the one-minute system load average exceeded 90. We repeated all nine projects whose first run overlapped the release build. Both passes used the same CPU and disk workers. The main table uses the second run for those projects. The first pass over all 15 projects measured 910.6 ms p95 from launch to content and 163.6 ms to save. Other activity varied, so the difference cannot be attributed to a single cause.

| Same 9 projects, p95 ms | URL | Page | Save | Edit visible |
|---|---:|---:|---:|---:|
| During the release build | 125.1 | 1,062.3 | 173.6 | 445.0 |
| After the release build | 37.2 | 186.2 | 35.1 | 97.2 |

### Why an unrelated file used to take 2.3 seconds

The [previous run](https://github.com/wolvever/livepage-rs/blob/d2968db9384dd9bc5db0c43bd59f61e12e59cdd7/PERF.md) added a standalone TypeScript file. LivePage could patch an existing component and its new import together, but a helper on its own had no existing component to patch. It reserved a worker, set up a private source tree and started Vite before acknowledging the save. The 2.3 s included that work.

We repeated the dashboard storage probe under the same load driver on both versions. Each used one initial trial and 20 timed launches. This probe measures persistence without Chrome. The visible edit measurements above use actual changes to the page.

| Dashboard helper addition | Save p95 ms | Vite starts in 21 launches |
|---|---:|---:|
| Previous main | 1,173.5 | 21 |
| This revision | 34.9 | 0 |

The new path checks syntax, new filenames and project discovery rules. An eligible unreferenced helper reuses the compiled page and advances the displayed revision without a frame reload. The server still waits for the FULL commit. This shortcut covers a limited set of new JS and TS declarations under `src/`. Ambiguous imports, possible name collisions, globs and unfamiliar configuration use Vite.

## Chrome and storage results for 37 apps

All 37 displayed the expected edit. The four rows marked **!** also reported a browser error. A dash means that the test did not measure that operation.

- **Files** counts regular source files in scope. **Scan M/R** counts metadata calls and reads by the Rust cache command on the checkout. **NFS M/R** counts metadata calls and reads for a separate initial transfer. Across the 37 apps the model recorded 37 metadata calls, 169 reads, 123.669 MB and 0 writes.
- **Fetch** includes 20 ms per metadata call and 5 MB/s transfer. The eight Vite pools verified a pinned cache and stored it locally. The restart and edit checks measured zero remote operations after prefetch. The other 29 projects staged one gzip archive. Dependencies, Chrome, the journal and temporary files were local. Counts exclude local activity inside Node, SDK tools and Chrome.
- **Native and Vite** show nearest-rank p95 over 20 restarts for URL, Page, Save and Edit. Reveal covers 20 already loaded frames. The first edit request from each new runner took a median 60.8 ms to save. Each CPU and memory sample follows the initial workspace and 20 editor workspaces, before the restart pass.
- **Dev and SDK** show one launch and one edit each. These checks ran alongside other work, with variable load. Dev includes project startup and a direct file change. SDK measures first static preview after build, then a rebuild plus preview for the edit. These 22 rows have no durable-save p95.
- **CPU** is cumulative time for live server and Chrome processes. **Total** is the macOS physical memory footprint including Chrome at the time of sampling. Peaks can be higher. Dev samples follow the edit. SDK samples follow 20 repeat navigations and exclude the completed SDK builds.

| Project | Mode | Files | Scan M/R | NFS M/R | MB | Fetch ms | URL ms | Page ms | Save ms | Edit ms | Reveal ms | CPU s | Total MiB | Chrome MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Miaoda 01 · React UI | Vite | 106 | 239/101 | 1/16 | 0.444 | 175.2 | 23.4 | 115.8 | 26.5 | 53.9 | 48.0 | 3.62 | 285.4 | 278.2 |
| Miaoda 02 · React starter | Vite | 34 | 55/20 | 1/15 | 0.189 | 105.4 | 33.7 | 125.9 | 29.1 | 66.7 | 34.6 | 3.37 | 287.4 | 282.0 |
| Miaoda 03 · React dashboard | Vite | 242 | 512/237 | 1/17 | 0.983 | 329.6 | 31.9 | 213.3 | 29.7 | 64.4 | 45.4 | 8.16 | 452.3 | 440.2 |
| Miaoda 04 · Game canvas | SDK | 58 | — | 1/1 | 0.061 | 35.5 | — | 160.9 | — | 27,040.0 | — | 2.27 | 228.0 | 225.8 |
| Miaoda 05 · Taro H5 | SDK | 44 | — | 1/1 | 0.145 | 57.7 | — | 1,496.8 | — | 58,989.8 | — | 3.31 | 219.1 | 216.6 |
| Miaoda 06 · Mini program web | SDK | 82 | — | 1/1 | 1.463 | 320.9 | — | 536.9 | — | 9,176.8 | — | 4.52 | 298.4 | 295.9 |
| Miaoda 07 · Expo Web | SDK | 1,263 | — | 1/1 | 7.437 | 1,600.6 | — | 1,049.3 | — | 26,694.7 | — | 4.28 | 344.8 | 342.3 |
| gabrielecirulli/2048 | Native | 34 | 83/23 | 1/1 | 0.330 | 99.4 | 26.7 | 125.0 | 313.6 | 351.7 | 48.3 | 4.46 | 336.2 | 330.4 |
| bradtraversy/50projects50days | Native | 3 | 30/3 | 1/1 | 0.002 | 26.7 | 17.4 | 111.5 | 22.1 | 51.0 | 39.1 | 3.17 | 247.8 | 243.7 |
| doublespeakgames/adarkroom | Native | 231 | 341/107 | 1/1 | 6.759 | 1,395.0 | 44.6 | 183.1 | 37.6 | 128.1 | 52.2 | 8.89 | 339.1 | 323.5 |
| simonw/tools | Native | 1 | 18/1 | 1/1 | 0.002 | 24.2 | 20.1 | 113.3 | 20.3 | 51.3 | 35.3 | 3.57 | 288.9 | 284.7 |
| tastejs/todomvc | Dev | 22 | — | 1/1 | 0.132 | 50.0 | — | 6,170.1 | — | 6,098.4 | — | 4.45 | 380.2 | 196.3 |
| hakimel/reveal.js | Dev | 230 | — | 1/1 | 8.177 | 1,690.9 | — | 5,194.1 | — | 185.7 | — | 4.13 | 654.0 | 228.2 |
| midudev/aprendiendo-react | Native | 10 | 35/7 | 1/1 | 0.004 | 25.7 | 21.1 | 96.0 | 21.7 | 51.4 | 44.4 | 3.02 | 272.9 | 267.7 |
| alan2207/bulletproof-react | Dev | 168 | — | 1/1 | 0.282 | 81.3 | — | 9,764.1 | — | 273.1 | — | 7.95 | 924.4 | 273.1 |
| usememos/memos | Vite | 849 | 1206/567 | 1/21 | 10.238 | 2,420.6 | 129.0 | 423.0 | 169.2 | 201.5 | 91.5 | 11.34 | 502.9 | 437.1 |
| excalidraw/excalidraw | Dev | 1,482 | — | 1/1 | 38.258 | 7,684.1 | — | 32,756.9 | — | 227.9 | — | 35.72 | 2,039.1 | 394.7 |
| TanStack/query | Native | 9 | 20/4 | 1/1 | 0.007 | 27.1 | 23.9 | 136.1 | 24.6 | 57.2 | 52.2 | 3.49 | 255.8 | 249.0 |
| gothinkster/react-redux-realworld-example-app | Native | 45 | 266/40 | 1/1 | 0.095 | 44.7 | 30.0 | 151.3 | 29.0 | 65.0 | 38.0 | 3.45 | 275.5 | 270.1 |
| taniarascia/takenote | Dev | 178 | — | 1/1 | 2.447 | 540.9 | — | 64,672.8 | — | 4,091.2 | — | 39.01 | 1,057.5 | 380.5 |
| shadcn-ui/taxonomy | Dev | 188 | — | 1/1 | 1.169 | 257.0 | — | 58,537.0 | — | 7,456.7 | — | 35.43 | 1,797.6 | 298.2 |
| vercel/commerce ! | Dev | 78 | — | 1/1 | 0.210 | 73.5 | — | 36,393.9 | — | 1,330.6 | — | 15.62 | 1,180.4 | 281.3 |
| tldraw/make-real ! | Dev | 68 | — | 1/1 | 1.482 | 326.6 | — | 72,917.9 | — | 26,742.3 | — | 54.37 | 2,078.9 | 541.1 |
| remix-run/indie-stack | Dev | 69 | — | 1/1 | 0.036 | 34.1 | — | 14,936.2 | — | 1,679.7 | — | 6.38 | 607.8 | 206.4 |
| antfu/vitesse-lite | Vite | 39 | 99/28 | 1/15 | 0.184 | 70.0 | 22.7 | 118.5 | 94.0 | 111.5 | 45.8 | 3.44 | 274.4 | 269.3 |
| antfu/vitesse | Vite | 81 | 197/68 | 1/16 | 0.428 | 128.8 | 52.0 | 512.8 | 137.9 | 175.3 | 124.3 | 4.33 | 309.3 | 302.4 |
| CorentinTh/it-tools | Vite | 498 | 1367/469 | 1/20 | 6.963 | 1,861.5 | 221.7 | 629.4 | 60.2 | 127.5 | 56.4 | 11.15 | 490.5 | 448.2 |
| louislam/uptime-kuma | Vite | 981 | 1884/832 | 1/20 | 8.164 | 1,918.9 | 84.5 | 376.2 | 139.3 | 167.6 | 58.0 | 8.04 | 444.3 | 392.2 |
| PanJiaChen/vue-element-admin | Dev | 307 | — | 1/1 | 0.486 | 127.5 | — | 41,085.8 | — | 840.3 | — | 30.30 | 1,696.9 | 448.3 |
| vuejs/docs | Dev | 515 | — | 1/1 | 3.903 | 825.8 | — | 5,446.6 | — | 82.5 | — | 6.17 | 612.7 | 272.8 |
| nuxt/hackernews | Dev | 43 | — | 1/1 | 0.150 | 53.0 | — | 21,305.2 | — | 6,209.5 | — | 13.69 | 914.4 | 292.6 |
| elk-zone/elk ! | Dev | 576 | — | 1/1 | 4.309 | 935.0 | — | 118,507.0 | — | 399.6 | — | 74.75 | 2,375.6 | 488.5 |
| sveltejs/realworld | Dev | 62 | — | 1/1 | 0.096 | 43.9 | — | 20,179.2 | — | 7,380.4 | — | 6.97 | 593.0 | 213.3 |
| solidjs/solid-docs | Dev | 418 | — | 1/1 | 8.168 | 1,696.1 | — | 33,819.6 | — | 12,925.8 | — | 29.01 | 2,151.1 | 341.7 |
| preactjs/preact-www | Dev | 640 | — | 1/1 | 4.616 | 979.2 | — | 10,568.3 | — | 1,921.9 | — | 9.21 | 623.2 | 245.8 |
| satnaing/astro-paper | Dev | 153 | — | 1/1 | 5.699 | 1,205.1 | — | 82,292.7 | — | 1,689.7 | — | 11.34 | 845.5 | 214.1 |
| gothinkster/angular-realworld-example-app ! | Dev | 88 | — | 1/1 | 0.150 | 55.1 | — | 27,731.2 | — | 6,725.6 | — | 21.49 | 1,465.0 | 228.3 |

### Scope and reproduction

Use the [matrix and storage commands](docs/evaluation.md#measure-first-workspace-startup-and-remote-reads). Run the cacheable apps one at a time with `node bench/load.mjs node bench/matrix.mjs "$CORPUS" owner/project --deps "$DEPS" --mode latency --nfs --logic --preload --edits 20`. Use `--mode cold --nfs --edits 1` for framework projects. For the unrelated-file test, omit `--change` from `bench/storage.mjs` and add the same load wrapper. The NFS model uses local storage. This test did not contact a live object store.

The pool run used the release binary with `bench-nfs` and the managed Chrome settings. The earlier 277.6 ms page and 11.2 ms save used a different load and browser configuration. They are historical reference points. The single-file project used the selected HTML. Excalidraw used its workspace tree. The React examples kept their monorepo lockfiles and React Redux used its installed Bun lock.

Dev and SDK checks used the prior release on unchanged project-script and static-serving paths. The Elk and Astro retries used this branch. Both retries overlapped part of the load run. Node was 24.22.2 except for TakeNote's webpack script, which used Node 16.20.2 and Dart Sass. Indie Stack used a generated Prisma client. Offline fixtures included the Preact release, mini-program feed and game canvas host. SDK tests covered web output only.

TodoMVC, Taxonomy, Make Real, Hacker News, Svelte RealWorld and Angular needed a reload to show the edit. The first Astro launch changed ports and timed out. Its retry used the assigned port. Elk failed to fetch a module on its first run. The retry includes a wait and a reload after a dynamic import error. Commerce reported HTTP 500, Make Real an image decode error and Angular an unhandled object. Some pages logged blocked resources. The checks cover specific visible changes with limited backend coverage.

---

## Earlier measurements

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

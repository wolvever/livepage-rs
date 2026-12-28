# LivePage preview performance

28 December 2026 · Apple M1, 16 GiB, external T7, Chrome 159.0.8154.113. The same seven Miaoda projects and [30 pinned public projects](bench/projects.json) ran with the [NFS model](docs/evaluation.md#model-a-slow-nfs-mount).

## How fast is the first workspace?

**First visible page 277.6 ms p95. First durable save 11.2 ms p95. First edit visible 64.6 ms p95.** These results cover 300 fresh LivePage processes across the 15 cached projects. Each process started with an empty journal and an already running Chrome. Seven projects met the 100 ms page target. The other eight still need work.

| Operation | p95 ms | Trials under 100 ms | Projects with p95 under 100 ms |
|---|---:|---:|---:|
| Start process and receive workspace URL | 63.1 | 300/300 | 15/15 |
| Start process and see the page | 277.6 | 175/300 | 7/15 |
| Send first edit and confirm durable revision 1 | 11.2 | 300/300 | 15/15 |
| Send first edit and see changed content | 64.6 | 300/300 | 15/15 |

The eight Vite projects took **280.3 ms** from process launch to visible page, **12.1 ms** to save and **44.9 ms** to display an edit at p95. The seven native projects took **145.2 ms**, **4.5 ms** and **69.4 ms** respectively. The apps differ in size and workload.

From URL to visible content alone took 219.1 ms p95. The browser still loads and executes the app on a new origin. The [editor preload](docs/api.md#preload-an-embedded-preview) reached **53.3 ms p95** from selecting an already loaded frame to seeing its content (15/15 projects under 100 ms). Including the background load took 321.1 ms p95. In that editor run the first save took 41.0 ms p95. An edit through visible output took 98.1 ms p95. A Dark Room and simonw/tools exceeded 100 ms for that edit. The editor used a median 292.4 MiB total at the final sample, including the host page. Only preload a page for the current user when it is safe to run its scripts early.

The 15 pool runs used a median **4.32 CPU seconds** and **221.2 MiB total**, including a median 215.9 MiB for Chrome. Each resource sample covers the initial workspace and 20 more workspaces in a running pool. Their additional workspaces took 215.8 ms p95 to display the page and 64.4 ms p95 to display the first edit.

### What changed

- Build one project cache with `livepage cache ./shop`. Start it with `livepage serve ./shop --workspace`. A Vite checkout and a pinned deployment now read the same compiled page. A local HTML project reuses its source index. Edits stay in the separate workspace journal. See [cache placement](docs/vite-workspaces.md#create-a-reusable-cache).
- Start SQLite initialization while Chrome loads the page. The first save waits for the same connection and a FULL commit. An unassigned `--pool` keeps lazy initialization. A browser-free writer that edits immediately may still wait for setup.
- Prioritize the inner preview, serialize the backup response only on demand and let Vite apply the project's asset inline limit during preview. This keeps large optional images out of the default startup script. Production export settings stay unchanged.

On the Miaoda dashboard we alternated [the previous main](https://github.com/wolvever/livepage-rs/commit/00e6565e3aef85271a1692756b79e82363514c83) and this version. Each used its own local cache of the same source. After one warm-up each, 20 new processes per version opened a new journal and changed a calculation through a new import. The clocks match the first table.

| Dashboard, p95 ms | URL | Page | Save | Edit visible |
|---|---:|---:|---:|---:|
| Previous main | 19.2 | 161.5 | 106.4 | 135.1 |
| This revision | 20.3 | 161.2 | 14.9 | 42.8 |

**An unrelated file can still start Vite.** The dashboard probe in `bench/storage.mjs` adds a new TypeScript file without a matching component edit when `--change` is absent. The worker could stall on a rejected reset during workspace close. It now reports that failure before running shutdown hooks. All 20 fresh processes closed. Saving took 768.1 ms median and 2,337.8 ms p95 while tests were running. This separate API probe excludes Chrome and has no page timing. The cached edit results above apply to the tested changes only.

Disk pressure still matters. A separate 300-launch pass overlapped dependency copies, builds and another browser run. It recorded 440.5 ms p95 to see the page and 120.6 ms p95 for the first save. The direct pool results below ran serially after these jobs. This comparison includes host load and does not isolate any single cause.

## Chrome and storage results for 37 apps

All 37 displayed the expected edit. Four marked **!** also raised a browser error. A dash means that the mode did not measure that operation. Only Native and Vite rows have first-workspace percentiles.

- **Files** counts regular source files in scope. **Scan M/R** is a separate count of metadata calls and reads by the Rust cache command on a local checkout. **NFS M/R** covers one initial transfer per app. Across all apps the model counted 37 remote metadata operations, 169 reads, 123.67 MB and zero writes. The mock charges 20 ms per metadata operation and 5,000,000 bytes/s for reads and writes. These are application calls, excluding system calls inside Chrome and build tools.
- **Fetch** includes the delay. For eight Vite pools it includes verification and local storage of a pinned cache file. All measured Vite restarts and edits recorded zero remote operations after prefetch. The other 29 projects stage one gzip archive and then use local files. Extraction, installation, cache creation and Chrome launch are outside the page clock. No real NFS mount was used.
- **URL**, **Page**, **Save** and **Edit** follow the first table for pools. Each uses nearest rank over 20 restarts per app. The HTTP client stays warm across fresh service processes. A separate first request in a fresh Node runner took a median 37.4 ms across the 15 apps, with a maximum of 232.0 ms. The browser must show the target content on two animation frames. The [source edit](bench/change.mjs) adds an imported helper and a calculation where supported. HTML and data checks change content. The eight cached Vite cases needed no dev server for these edits. **Reveal** is a separate 20-workspace editor test with a preloaded frame.
- **Dev** measures one framework server launch and one direct file edit through the visible result. **SDK** measures one static preview after the first build. Its edit includes a platform rebuild and a new preview. These modes do not measure an API save or establish p95. Their times can include framework initialization, HMR or a reload.
- **CPU** counts cumulative time in live server and Chrome process trees. **Total** uses macOS physical footprint including Chrome. The sample follows the last edit of a 21-workspace pool run, one Dev edit or the last of 20 SDK repeat navigations. It excludes exited compilers, the runner, other apps, separate restart probes and the editor preload pass. Memory is a point sample. Work counts differ by mode.

| Project | Mode | Files | Scan M/R | NFS M/R | MB | Fetch ms | URL ms | Page ms | Save ms | Edit ms | Reveal ms | CPU s | Total MiB | Chrome MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Miaoda 01 · React UI | Vite | 106 | 239/101 | 1/16 | 0.444 | 147.6 | 15.2 | 98.4 | 4.0 | 35.2 | 32.8 | 3.99 | 221.2 | 214.3 |
| Miaoda 02 · React starter | Vite | 34 | 55/20 | 1/15 | 0.189 | 72.6 | 14.9 | 108.0 | 5.5 | 34.1 | 38.1 | 3.78 | 224.8 | 219.3 |
| Miaoda 03 · React dashboard | Vite | 242 | 512/237 | 1/17 | 0.983 | 235.0 | 18.6 | 170.1 | 8.0 | 46.0 | 66.6 | 8.09 | 379.0 | 367.2 |
| Miaoda 04 · Game canvas | SDK | 58 | — | 1/1 | 0.061 | 37.5 | — | 115.9 | — | 8,229.6 | — | 2.24 | 253.3 | 251.0 |
| Miaoda 05 · Taro H5 | SDK | 44 | — | 1/1 | 0.145 | 54.6 | — | 230.7 | — | 30,731.7 | — | 2.75 | 229.4 | 226.6 |
| Miaoda 06 · Mini program web | SDK | 82 | — | 1/1 | 1.463 | 325.3 | — | 298.5 | — | 4,993.1 | — | 3.94 | 347.7 | 342.9 |
| Miaoda 07 · Expo Web | SDK | 1,263 | — | 1/1 | 7.436 | 1,552.5 | — | 288.3 | — | 14,352.8 | — | 3.68 | 365.8 | 360.3 |
| gabrielecirulli/2048 | Native | 34 | 83/23 | 1/1 | 0.330 | 89.1 | 15.9 | 81.6 | 3.5 | 45.3 | 38.0 | 4.88 | 240.0 | 234.2 |
| bradtraversy/50projects50days | Native | 3 | 30/3 | 1/1 | 0.002 | 23.9 | 17.0 | 99.7 | 4.5 | 34.7 | 40.0 | 3.35 | 195.2 | 191.0 |
| doublespeakgames/adarkroom | Native | 231 | 341/107 | 1/1 | 6.759 | 1,420.3 | 40.3 | 166.8 | 5.9 | 73.6 | 58.6 | 8.97 | 306.9 | 291.6 |
| simonw/tools | Native | 1 | 18/1 | 1/1 | 0.002 | 23.6 | 13.0 | 81.8 | 3.3 | 34.9 | 62.0 | 3.61 | 220.0 | 215.9 |
| tastejs/todomvc | Dev | 22 | — | 1/1 | 0.132 | 50.7 | — | 6,796.3 | — | 6,213.4 | — | 4.16 | 378.9 | 195.2 |
| hakimel/reveal.js | Dev | 230 | — | 1/1 | 8.177 | 1,700.8 | — | 4,231.6 | — | 300.1 | — | 4.64 | 661.2 | 231.8 |
| midudev/aprendiendo-react | Native | 10 | 35/7 | 1/1 | 0.004 | 23.6 | 16.7 | 66.9 | 3.8 | 33.2 | 44.9 | 3.19 | 210.0 | 204.6 |
| alan2207/bulletproof-react | Dev | 168 | — | 1/1 | 0.282 | 82.1 | — | 7,120.0 | — | 259.3 | — | 8.06 | 912.7 | 267.2 |
| usememos/memos | Vite | 849 | 1206/567 | 1/21 | 10.238 | 2,347.6 | 68.8 | 269.4 | 17.8 | 52.2 | 53.0 | 11.12 | 444.0 | 378.1 |
| excalidraw/excalidraw | Dev | 1,482 | — | 1/1 | 38.258 | 7,724.7 | — | 19,485.9 | — | 137.3 | — | 34.87 | 2,019.2 | 413.6 |
| TanStack/query | Native | 9 | 20/4 | 1/1 | 0.007 | 27.2 | 18.9 | 132.4 | 4.2 | 35.1 | 53.3 | 4.50 | 210.3 | 203.5 |
| gothinkster/react-redux-realworld-example-app | Native | 45 | 266/40 | 1/1 | 0.095 | 45.0 | 19.8 | 112.6 | 4.3 | 35.1 | 50.8 | 3.97 | 212.4 | 206.5 |
| taniarascia/takenote | Dev | 178 | — | 1/1 | 2.447 | 537.0 | — | 42,767.2 | — | 3,715.4 | — | 40.32 | 1,063.5 | 387.5 |
| shadcn-ui/taxonomy | Dev | 188 | — | 1/1 | 1.169 | 259.5 | — | 36,766.1 | — | 2,990.6 | — | 33.27 | 1,847.2 | 281.7 |
| vercel/commerce ! | Dev | 78 | — | 1/1 | 0.210 | 66.9 | — | 16,047.1 | — | 468.4 | — | 15.34 | 1,147.4 | 262.9 |
| tldraw/make-real ! | Dev | 68 | — | 1/1 | 1.482 | 322.6 | — | 35,600.2 | — | 18,709.7 | — | 48.41 | 2,066.9 | 548.7 |
| remix-run/indie-stack | Dev | 69 | — | 1/1 | 0.036 | 32.7 | — | 20,674.3 | — | 2,655.0 | — | 6.58 | 469.3 | 202.7 |
| antfu/vitesse-lite | Vite | 39 | 99/28 | 1/15 | 0.184 | 175.1 | 13.6 | 86.9 | 3.9 | 34.0 | 59.9 | 3.77 | 203.2 | 198.1 |
| antfu/vitesse | Vite | 81 | 197/68 | 1/16 | 0.428 | 123.0 | 18.0 | 97.9 | 5.2 | 34.3 | 52.8 | 4.32 | 215.3 | 208.9 |
| CorentinTh/it-tools | Vite | 498 | 1367/469 | 1/20 | 6.963 | 1,614.6 | 45.1 | 283.3 | 12.7 | 45.6 | 50.3 | 10.67 | 522.8 | 480.7 |
| louislam/uptime-kuma | Vite | 981 | 1884/832 | 1/20 | 8.164 | 2,071.3 | 61.6 | 295.7 | 6.8 | 35.6 | 50.3 | 8.10 | 394.7 | 342.3 |
| PanJiaChen/vue-element-admin | Dev | 307 | — | 1/1 | 0.486 | 121.7 | — | 45,310.6 | — | 2,321.8 | — | 31.96 | 1,678.3 | 428.0 |
| vuejs/docs | Dev | 515 | — | 1/1 | 3.903 | 844.6 | — | 8,181.2 | — | 229.7 | — | 6.38 | 635.9 | 279.3 |
| nuxt/hackernews | Dev | 43 | — | 1/1 | 0.150 | 53.6 | — | 26,363.8 | — | 1,459.4 | — | 13.94 | 880.9 | 264.0 |
| elk-zone/elk ! | Dev | 576 | — | 1/1 | 4.309 | 914.8 | — | 114,592.0 | — | 412.8 | — | 75.05 | 3,070.3 | 472.8 |
| sveltejs/realworld | Dev | 62 | — | 1/1 | 0.096 | 45.1 | — | 8,760.8 | — | 7,148.4 | — | 5.86 | 616.0 | 222.7 |
| solidjs/solid-docs | Dev | 418 | — | 1/1 | 8.168 | 1,659.7 | — | 24,560.4 | — | 10,636.1 | — | 28.87 | 2,255.2 | 336.2 |
| preactjs/preact-www | Dev | 640 | — | 1/1 | 4.616 | 975.9 | — | 6,680.6 | — | 1,325.6 | — | 8.01 | 644.6 | 255.4 |
| satnaing/astro-paper | Dev | 153 | — | 1/1 | 5.699 | 1,179.4 | — | 19,345.5 | — | 611.7 | — | 12.39 | 925.2 | 244.2 |
| gothinkster/angular-realworld-example-app ! | Dev | 88 | — | 1/1 | 0.150 | 51.9 | — | 15,366.8 | — | 3,698.7 | — | 18.04 | 1,514.6 | 215.5 |

### Scope and reproduction

Use the [matrix and storage commands](docs/evaluation.md#measure-first-workspace-startup-and-remote-reads). Run pools with `--mode latency --nfs --logic --edits 20`, add `--preload` for the editor pass and use `--mode cold --nfs --edits 1` for project scripts. The single-file app uses the selected HTML. Excalidraw uses its workspace tree. Preserve monorepo lockfiles for the two React examples and the installed Bun lock for React Redux.

The direct pool test used the release binary with `bench-nfs`. The editor pass overlapped other work and used the same preview code before the last diagnostic renames. The 37-app run preceded the Vite shutdown fix. The cached pool edits did not start that worker. Framework and SDK runs used the previous binary on the unchanged development and static serving paths, except for the Elk retry. Node was 24.22.2 except for TakeNote's webpack script, which used Node 16.20.2 and Dart Sass. Indie Stack used a generated Prisma client. Offline fixtures include Preact's release response, the mini program feed and the game canvas host. SDK results cover web output only.

TodoMVC, Make Real and Svelte RealWorld needed a reload. Commerce reported HTTP 500, Make Real an image decode error and Angular an unhandled object. Elk failed to load a module on its first run. The retry shown here displayed the edit but reported a failed dynamic import and an outdated optimized dependency. Some sites logged blocked resources. These checks establish specific UI changes with limited backend coverage.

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

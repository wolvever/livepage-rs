# LivePage preview performance

28 December 2026 · Apple M1, 16 GiB RAM, external T7, Chrome 159.0.8154.113, Node 24.22.2 except TakeNote. All seven Miaoda templates and 30 [pinned public apps](bench/projects.json) displayed a source change. Some pages also reported errors. See the checks below.

## Did cached Vite reach 100 ms?

**First edit 43.4 ms p95. Direct startup 231.9 ms p95.** The eight prepared Vite apps contributed 160 new workspaces per pass. 8/8 apps met the edit target and 4/8 met the startup target. The direct startup misses were Miaoda 03 · React dashboard, usememos/memos, CorentinTh/it-tools, louislam/uptime-kuma.

- Creating a workspace took 2.3 ms p95. The viewer document was ready at 36.6 ms p95. From that event to visible application content took 202.0 ms p95. Each new origin still has to load and run the app. These separate percentiles do not add. During warm-up, Memos and Uptime Kuma transferred 2.90 MB and 2.77 MB respectively.
- Revealing an editor frame that was already loaded took **50.5 ms p95**. The next edit took **49.9 ms p95**. All eight apps met both targets. Frame preparation took 278.2 ms p95. The full interval from workspace request through reveal took 322.0 ms p95. Use this option when template selection gives the editor time to start loading.
- Across all 15 pools, direct startup and edit took **229.9 / 64.3 ms p95**, with 9/15 and 15/15 apps under 100 ms. The 11 component and import cases took 42.5 ms p95 to edit. FULL saves across all pools took 11.1 ms p95. The edit clock includes saving. There were no development server starts in either pass.
- The median Vite pool series used 6.29 CPU seconds and 298.0 MiB including Chrome for direct previews and 5.84 CPU seconds and 374.6 MiB including Chrome for the editor. The editor keeps an extra document alive. Avoid preloading pages with side effects.

The table uses a second run after the large checkout copies finished. During the first pass, with concurrent disk activity, the eight Vite pools took 251.3 / 79.5 ms p95 for direct startup / edit and 50.1 / 49.2 ms for reveal / edit. Other workloads shared the host throughout testing. The second editor pass overlapped a low-priority Rust build.

## CPU and consecutive edits

For these two apps, CPU fell **66% on React and 80% on Vue**. Vue still exceeded the 100 ms target across consecutive edits.

The previous release started a Vite server on the second edit to a new component and helper pair. LivePage now keeps the prepared page when it can validate both files against the original component. It sends small changes with their revision. A reload still reads the saved script. Complex changes still start Vite.

| Prepared app | Vite starts | Second edit ms | All edits p95 ms | CPU s | Total MiB |
|---|---:|---:|---:|---:|---:|
| Miaoda React starter | 3 → 0 | 4,668.0 → 36.6 | 1,003.7 → 51.3 | 4.78 → 1.60 | 343.4 → 189.3 |
| Vitesse Lite | 3 → 0 | 4,884.9 → 49.2 | 356.1 → 115.0 | 7.76 → 1.54 | 407.4 → 184.8 |

Each cell shows `6158217` → this change. Each build ran three times, with one workspace and 20 consecutive FULL saves per run. The first adds a sibling function and calls it in a component. The next 19 change the calculation in that component. Each save must advance the revision and show the computed result across two frames. The table sums starts, takes p95 across 60 edits per build and reports medians for other columns. A single slow switch can fall outside p95, so the second edit has its own column. Some runs overlapped compilation or other browser trials.

### Direct development with the project's Vite

These checks force `dev --vite` on a fresh checkout. The server must load project configuration. It now tracks a source overlay, skips a second import walk when Vite schedules transforms, and lets Chrome reuse versioned immutable optimizer files. Source still revalidates. CPU fell 3.2% on Vue and rose 1.5% on React. These small changes are within the spread of the runs.

| Project | Start to visible ms | First edit ms | Edits p95 ms | CPU s | Total MiB |
|---|---:|---:|---:|---:|---:|
| TanStack Query React | 1,909 → 2,007 | 85.9 → 98.2 | 100.0 → 115.1 | 4.69 → 4.75 | 530.4 → 533.9 |
| Vitesse Lite Vue | 4,518 → 4,478 | 182.6 → 156.8 | 117.6 → 223.6 | 6.27 → 6.07 | 570.4 → 565.0 |

Four launches per version, in alternating order. Each launch used one repeat navigation and 20 direct disk edits. Values are medians except p95 over 80 edits per version. The first navigation includes LivePage launch with Chrome running. The third new run overlapped other browser work. On the new release, Vue configuration alone took a median 2,432 ms of 2,610 ms for Vite server creation. The final file sync took 0.8 ms on React and 0.5 ms on Vue. React discovery varied from 0.8 to 240 ms on T7. On Vue the repeat optimizer transfer fell from 1,500 bytes to zero. The React API fixture disabled browser caching and both versions transferred 1,082,662 dependency bytes again. React logged a duplicate root warning and Vue logged a blocked external request in both versions.

In separate runs with **20 repeat navigations and 20 edits**, p95 was **249.9 / 83.6 ms** on React and **200.2 / 116.7 ms** on Vue. This measures a live dev server, with a different sample count and cache lifecycle from the template pools. See the [earlier operation profile](docs/vite-profile.md) and [27 December build, deployment ZIP and 100-workspace memory results](https://github.com/wolvever/livepage-rs/blob/61582179adc987474b6b936e443c4407a69f42b0/PERF.md).

## File I/O on layered and remote storage

Directory names and types are shared across discovery passes for one scan. The index stops retaining entries at 32,768 names and directory records. A new scan sees new files. LivePage checks for the output registry once per root. Vite receives the full checkout on local worker launch or restart, then only changed files and deletions.

| Prepared checkout | Directory listings before → after | Median cached prepare ms before → after |
|---|---:|---:|
| Miaoda dashboard | 48 → 25 | 31.3 → 31.0 |
| Memos | 119 → 61 | 130.7 → 129.4 |
| IT Tools | 407 → 138 | 105.8 → 93.8 |

Ten launches per build per checkout in alternating order, all zero recompiles. The baseline listing count is actual reads plus reused visits from `LIVEPAGE_PROFILE=1`. These count directory requests in LivePage. Kernel calls and network round trips can differ.

Use a [digest-pinned snapshot and local cache](docs/vite-workspaces.md) for read-only NFS or S3 mounts. The first miss reads one object and populates a private cache atomically. A hit validates local bytes without opening the mounted snapshot. Keep installed packages and temporary work on local storage. Keep the journal on storage that meets the durability requirement. An S3 stream on stdin still reads the object on each launch.

The dashboard snapshot contained 2,830,413 bytes. After priming, the source snapshot was unavailable for 20 fresh processes. All 20 opened the pool and saved a component and helper. On the final build, p95 was 36.3 ms to ready, 38.5 ms from process launch to workspace creation and 24.6 ms for the separate FULL save. The initial warm-up took 213.3 ms to ready. An earlier run of 20 cache hits measured 31.4 / 34.9 / 41.1 ms respectively. These are local T7 cache hits without Chrome. No NFS or S3 mount was available for a network measurement.

## Results by app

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

## Reproduce

See the [installation instructions and test scope](docs/evaluation.md). Use disposable copies with dependencies installed. The private templates and credentials stay outside this repository.

For the consecutive edit test, start a prepared Vite pool and open one new workspace. Call [change](bench/change.mjs) with the original source, `logic: true` and indices 1 through 20. Keep the new helper in the first request only. Submit `editor/draft` with the preceding saved revision as `base`. Wait for [visible](bench/latency.mjs) to confirm the new computed label before the next save. The standard latency command creates a new workspace per edit.

```sh
cargo build --release --locked
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 20
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 20 --preload
node bench/matrix.mjs "$CORPUS" TanStack/query antfu/vitesse-lite --deps "$DEPS" --mode cold --engine vite --logic --local --navigations 20 --edits 20
node bench/matrix.mjs "$CORPUS" remix-run/indie-stack --deps "$DEPS" --mode browser --edits 2 --local
LIVEPAGE_PROFILE=1 livepage serve "$APP" --prepare --vite --json
LIVEPAGE_SNAPSHOT_DIGEST="$DIGEST" LIVEPAGE_SNAPSHOT_CACHE="$CACHE" \
  node bench/storage.mjs "$APP" "$MOUNT/template.lp" --change "$EDIT" --runs 20
```

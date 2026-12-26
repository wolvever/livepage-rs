# Large checkouts and durable edits

26 December 2026, 16 GiB Apple M1, external APFS SSD, release binary, Node 24 and full Google Chrome 159.0.8154.113. The machine had other active processes. Treat the times as samples from this machine.

## 100 builds of a React app

[All 100 rows](scale.csv) include times in milliseconds, sampled physical memory, output bytes, changed files and two values verified in Chrome. Each row used a separate checkout of the same Miaoda React app, a separate build cache and a separate output directory. The app uses React 18.3.1, Tailwind 3.4.17, Lucide 0.576.0, React Router 7.9.5 and Supabase JS 2.103.1.

| Build step | Median | p95 | Slowest | Below 100 ms |
| --- | ---: | ---: | ---: | ---: |
| Cold | 1,528.76 ms | 31,123.86 ms | 37,114.31 ms | 0/100 |
| Unchanged | 31.31 ms | 105.28 ms | 353.81 ms | 93/100 |
| One TSX heading edit | 37.70 ms | 95.59 ms | 295.77 ms | 95/100 |

The 10 million file checkout with 10,000 added dependencies took 31,363.51 ms cold, 71.52 ms unchanged and 56.48 ms after the edit. Its cold build used up to 585.4 MiB in sampled process footprints. Across the 100 cold builds the median sampled peak was 253.2 MiB. The largest was 659.9 MiB. This includes Rust, Node and esbuild. Chrome ran separately to check the results.

### Effect of dependency count

Each row is the median across the ten tree sizes. The base app declares 63 runtime packages. Each added dependency is a small local ESM package with a manifest and a numeric export. All added packages were installed and statically imported. Package installation and network time are excluded. This measures resolution and bundling for many small packages. Larger packages or a deeper dependency tree can have very different costs.

| Added packages | Cold ms | Unchanged ms | Edited ms | Cold peak MiB |
| ---: | ---: | ---: | ---: | ---: |
| 10 | 1,305.89 | 26.59 | 35.15 | 239.05 |
| 20 | 1,312.17 | 25.88 | 33.03 | 243.05 |
| 50 | 1,337.99 | 28.02 | 32.29 | 243.25 |
| 100 | 1,361.67 | 29.15 | 35.86 | 245.60 |
| 200 | 1,423.49 | 30.82 | 38.90 | 246.40 |
| 500 | 1,646.26 | 32.31 | 36.61 | 251.30 |
| 1,000 | 2,013.14 | 33.92 | 40.95 | 269.25 |
| 2,000 | 3,141.78 | 34.20 | 45.11 | 319.80 |
| 5,000 | 10,272.44 | 42.18 | 49.83 | 418.90 |
| 10,000 | 31,243.68 | 96.41 | 59.37 | 602.20 |

### What the file counts mean

The ten sizes were 1,000, 3,000, 10,000, 30,000, 100,000, 300,000, 1 million, 3 million, 6 million and 10 million real files under `src/`. The counts exclude dependencies, assets and output. An APFS clone of each 1,000-file block gave the TypeScript files distinct directory entries and shared data blocks. The tests moved the same growing source library into each checkout in sequence. They shared a frozen package installation. Only one build ran at a time.

The original app has 40 reachable source modules. A new entry import loads a benchmark module, which imports the last file in the checkout and every added dependency. Each build therefore resolves **42 local modules**. In all 100 edited builds Chrome verified the new heading, a 30 px computed font size, 42 SVG elements, the end-of-tree value and the sum of the package exports. The largest sum was 50,005,000. The test served the generated files at a loopback origin and blocked external requests.

The previous loader read every eligible source file before resolving imports. It rejected a checkout at the editable snapshot limit. Native disk builds and warmup now load reachable files as the compiler resolves them. An unchanged importer still checks extension and index-file precedence. A cached transform needs matching source bytes. The compiler rejects symlinks in imported paths. Live editing, HTML and explicit Vite builds retain their existing snapshot rules. A native graph or an editable snapshot is still limited to 4,096 source files and 4 MiB. Public assets are scanned separately.

### How to repeat a row

1. Start with a disposable installed checkout. Add the desired number of real local packages to the existing runtime dependencies. Use distinct exports from 1 to the package count. Generate the source tree and import the last module and all package values as described above.
2. Begin with no Livepage cache or output. Run `livepage build "$APP" --entry src/main.tsx --json` three times in separate processes. Edit one literal TSX heading before the third call. The default directory output writes two changed files after this edit. The test includes process creation, build and output writes. It excludes the source write itself.
3. Run `livepage serve "$APP" --entry src/main.tsx --prepare --json`. Every row reported 42 reused transforms, zero compilations and cache hits for dependencies and Tailwind. Check the edited output through a web server in Chrome.
4. For cold builds, sample the process tree with macOS `proc_pid_rusage` at approximately 10 ms intervals and sum physical footprints at each sample. Polling adds up to one sampling interval plus scheduling and sampling overhead. Short peaks can fall between samples. Cold means no Livepage cache. The OS file cache and installed dependencies can already be warm.

## What gets synced

Pools now use SQLite WAL with `synchronous=FULL` by default. The previous environment switch is unnecessary. Standalone projects retain FULL. Livepage waits for commit before it acknowledges a save. Streaming drafts stay in memory. [Why SQLite](workspaces.md#why-sqlite) describes the saved records and failure recovery. A process kill tests recovery from software failure. It cannot prove that a storage device will survive a power cut.

## Chrome memory across 100 apps

Each run used one fresh full Chrome process and one visible app at a time. Each navigation loaded a different generated bundle. The driver verified the heading, style, icons and module values, waited for two animation frames and sampled the browser process tree. Samples are physical footprints in MiB. The highest sample can miss a short peak.

| Chrome lifecycle | First | Median | Highest | Last |
| --- | ---: | ---: | ---: | ---: |
| Previous launch options, reuse the same tab | 182.5 | 302.1 | 389.9 | 371.0 |
| Smaller caches and one raster thread, reuse the same tab | 179.3 | 307.3 | 392.9 | 379.1 |
| Same new options, new context for each app | 181.1 | 190.9 | 197.2 | 191.0 |

The launch settings alone showed no consistent reduction. Closing each app's context before loading the next reduced the median by 38% relative to reusing a tab with the same settings. This costs additional CPU and discards cookies and local storage. The Chrome tree used about 35.7 CPU seconds in the fresh-context run versus 21.0 seconds with the same tab. Browser processes exited between runs, so these are separate samples. The static bundle measurements exclude the driver and the build process.

**Keep the tab for live edits to one app.** The preview can mount the first compiled frame while the socket connects. It uses the revision to confirm receipt, then applies changes over the socket. The service can reuse template JavaScript across clients.

**Use one context per independent app for batch checks.** The local Node inspection driver accepts a JSON array of trusted Livepage preview URLs and queries. It opens one browser, closes each context before starting the next and streams one JSON line per result. One request object still returns one result. This is a local helper. The HTTP API continues to scope each operation to its own workspace. Attached user tabs keep their existing settings and storage.

```sh
export LIVEPAGE_BROWSER=chrome
printf '%s\n' "[
  {\"url\":\"$FIRST_PREVIEW\",\"query\":{\"selector\":\"h1\"}},
  {\"url\":\"$NEXT_PREVIEW\",\"query\":{\"selector\":\"h1\"}}
]" | node scripts/page.mjs
```

## First edit with a fresh Chrome process

Each of six trials used a fresh writable Miaoda checkout, a prepared 40-module cache, a new local database, a new Chrome process and a new profile. The first edit began as soon as the original heading, 42 icons and 30 px style were verified. There was no settling delay. The API changed the heading with one exact replacement. The direct trial replaced the file through the filesystem. The driver started the clock before the request or file write, checked the saved bytes and counted two animation frames after the new heading appeared. This approximates visible paint. All six trials recovered revision 31 and its source after a forced process stop.

| Path | First saved, median / max | First two frames, median / max | Next 90 saves, p50 / p95 | Next 90 displays, p50 / p95 |
| --- | ---: | ---: | ---: | ---: |
| API | 68.46 / 81.99 ms | 74.71 / 83.04 ms | 35.42 / 44.92 ms | 66.13 / 67.93 ms |
| Direct file | 23.58 / 26.34 ms | 25.55 / 27.14 ms | 17.85 / 25.45 ms | 33.11 / 35.05 ms |

All six first saves and displays finished within 100 ms **from the edit**. These figures exclude Chrome startup and initial app load. They do not establish a 100 ms browser launch time.

### Empty directory

An independent test opened a fresh blank Chrome tab and immediately started Livepage in a new empty folder. Browser initialization can still write to the same SSD. The API sent a draft and a separate save request. The direct path used the normal editor write and watcher, including session discovery for the checkpoint. The watcher skips a zero-byte entry creation while it waits for the first source. This avoids an invalid Vue compilation between create and write. The service reports a checkpoint only after the complete edit commits.

The table shows three-run medians in milliseconds. Each timer starts at service launch, after Chrome has a blank tab. Display means the second animation frame. Checkpoint means the server acknowledged the revision. The last column is the time from beginning the direct file write through the frame signal. Each column has an independent median.

| Entry | API display | API checkpoint | Direct display | Direct checkpoint | Write to display |
| --- | ---: | ---: | ---: | ---: | ---: |
| React | 84.78 | 445.82 | 125.88 | 301.88 | 90.54 |
| Vue template | 586.01 | 611.58 | 151.22 | 333.85 | 136.21 |
| HTML | 100.46 | 469.59 | 614.27 | 596.89 | 198.36 |

**The cold-start target remains open.** These samples had substantial scheduling and SSD contention. Even opening a blank Chrome tab took 717 ms to 23.2 s across the 18 trials. The six Miaoda trials took 1.75–6.06 s from starting Chrome to reaching the first edit. The same machine was running other jobs. These results are unsuitable for estimating a speedup against historical runs on a less busy machine.

### Overlap launch and editing

Start the service and Chrome concurrently. As soon as the service returns a URL, send the edit or write the file. Open the preview URL when the blank tab is available. This lets the save proceed during browser launch. The following React tests include Chrome startup in the first and last columns. Each row is a median of three trials.

| Parallel start | Launch to checkpoint | Navigation to display | Launch to display |
| --- | ---: | ---: | ---: |
| API | 89.43 ms | 63.86 ms | 848.88 ms |
| Direct | 52.37 ms | 50.13 ms | 1,204.96 ms |

Five of the six checkpoints finished in under 100 ms. One API save took 111.08 ms from launch. No full launch reached the display in 100 ms. Do not add the medians. Navigation and persistence can overlap.

A separate check on the same volume timed 15 temporary files, each with an 8 KiB payload. The median write and flush to the OS took 0.52 ms. The following macOS `F_FULLFSYNC` took 58.21 ms at the median. An earlier busy sample took 163.14 ms at the median for the same flush. This check illustrates storage variance. It measures a raw file operation independently of SQLite. The local API still stages and syncs the source and records undo data before replacing files.

To repeat the empty project measurements, use the release executable with the installed full Chrome channel. Repeat with `vue` and `html` for the blank-tab cases.

```sh
node scripts/bench-start.mjs . - - react --api
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs . - - react --api --parallel
node scripts/bench-start.mjs . - - react --immediate --parallel
```

## 1,000 workspaces with FULL sync

One read-only Miaoda template, 1,000 live protocol clients, one real Chrome tab and 16 concurrent requests. Each row is the median of three runs. A patch time includes persistence and delivery to the protocol client. It excludes paint. CPU covers saving and verifying all workspaces and sums the service and Chrome trees. Recovery starts when the harness relaunches the pool and ends after reopening every workspace. The harness then verified each source.

| Path | Create all | Patch p50 / p95 | CPU | Restart and reopen |
| --- | ---: | ---: | ---: | ---: |
| API | 276 ms | 11.10 / 21.46 ms | 0.90 s | 370 ms |
| Direct files | 520 ms | 14.98 / 24.84 ms | 0.84 s | 323 ms |

| Physical MiB | Idle service | Service after saves | Chrome | Combined | Including driver | Service and Chrome with drafts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| API | 13.1 | 59.1 | 182.2 | 241.4 | 603.0 | 257.1 |
| Direct files | 14.9 | 61.1 | 182.7 | 243.6 | 603.3 | 259.5 |

The combined column is the median of sums, so the individual medians may not add up to it. The single live tab stayed close to the [previous FULL runs](persistence.md). The large memory reduction occurred when switching between different apps. All six runs verified the template was unchanged, 1,000 streaming drafts did not modify the journal and every saved source survived a forced restart. See [pool commands](../README.md#checks).

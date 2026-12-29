# React and Vue compatibility

The [source archive and prompt](../../dataset/README.md) and [per-app results](results.csv) cover 100 generated applications. Each round has ten React and ten Vue apps. Each app has a small UI and a live Node backend. The cases share a test harness, an input set, and a save operation. They test specific integration points. They cannot establish compatibility with arbitrary repositories or every possible Vite configuration.

## Results

Measured on an Apple M1 with Node 24.22.2, Chrome 159.0.8154.113, Vite 8.4.0, React 18.3.1 and Vue 3.5.48. Each pass requires a working preview, a verified live edit, and a working production build. See [timings and limits](../../PERF.md#100-react-and-vue-applications). The last two columns break down how LivePage served the preview after the edit.

| Round | Stock Vite | LivePage Rust entry | LivePage optimized Vite | Rust preview | Prepared after edit |
|---|---:|---:|---:|---:|---:|
| Vite transforms | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Application libraries | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Node services | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Mobile web | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Desktop web | 20/20 | 20/20 | 20/20 | 20 | 20 |
| **Total** | **100/100** | **100/100** | **100/100** | **100** | **100** |

All 100 explicit entries stayed on Rust. All 100 optimized Vite sessions stayed on the prepared build during the first edit. Both the runner and CSV report fail on an engine change. The current run uses Chrome. The [earlier comparison](../../PERF.md#previous-100-app-comparison) included 60 additional Electron checks. The Rust column describes the preview engine. It can use JavaScript tooling to bundle dependencies and the embedded Vue compiler. See [PERF.md](../../PERF.md) for measurements and methodology.

### Differences found and corrected

- Rust resolves JSON exports, raw text, inline CSS, SVG and binary URL imports, WebAssembly initialization, simple CSS imports, self-contained workers and static relative glob patterns. New glob matches are resolved on each graph change. Dynamic patterns and worker dependencies go to Vite.
- Rust supports simple static mappings with `resolve.tsconfigPaths: true`, local URL aliases, primitive defines, literal virtual modules, filename-based string replacement and Vue CSS modules. Cold style processing can use installed Sass, Less and PostCSS packages. The cache checks project configuration and processor dependencies. Use `--vite` for computed settings and complex transforms.
- For a supported Lucide React package, Rust can follow named icons to their public subpaths. Namespace imports and projects with path mappings use normal resolution. With Vite the compiler can skip unused re-exports on eligible projects.
- Rust accepts a limited SCSS syntax for flat rules, literal colors, integer dimensions and whole-value variables. Other SCSS goes to Sass. The LivePage install step can prepare a Tailwind 3 utility table when its development dependencies are present. The worker checks the installed compiler files, uses the project extractor and falls back on custom settings, unrecognized utilities or missing cache data.
- React and Vue components reuse Vite references for unchanged dynamic imports, globs, workers and asset URLs. The Vue adapter runs after the SFC compiler and before Vite processes URLs and globs. It keeps compiled CSS module names and scoped styles on a logic edit. A new import or changed style can require the development server.
- A local stop now waits for the workspace lock before returning success on Unix. The journal retains that lock until SQLite closes, even during background startup. An immediate restart previously raced with graceful shutdown.
- A prepared React edit could lose a Vite constant or a custom transform. LivePage applies supported static rules when it recompiles the component. Unrecognized hooks stay with the project compiler.
- React could replace server-rendered controls during hydration. The live component and text wrappers now supply the original value to React during hydration. A regression test checks the identity of the original button.

Stock Vite means the unmodified project Vite server and build CLI, with no LivePage process. The [stock server](stock.mjs) runs in its own Node process with the app as its working directory, so relative Tailwind paths and Less workers use the same environment as a normal Vite project. The browser can display a new revision while storage is still synchronizing. The harness waits for the final receipt before judging persistence.

## Repeat the comparison

Use Node 24, Rust, Chrome and a Unix checkout. For the macOS timing run, export `PERF=1 REBUILD=1` before the loop. Python 3 with libproc is required for process sampling. Timed runs use one worker, rotate engine order, and stop and restart the server before editing. Each engine uses the same [Chrome options](../../scripts/chrome.args) as the managed inspector for compositing, raster threads and memory. The options apply to benchmark Chrome only. Connecting a user's existing browser leaves its settings intact.

| CSV field | What it measures |
|---|---|
| `coldMs`, `launchMs`, `devMs` | Cold start, cached launch to URL and cached launch to a usable page, in ms. Cold optimized Vite includes `prepareMs`. |
| `editMs` | Time from the start of the direct file write to the visible new version with an enabled control. |
| `receiptMs` | From the same start to a successful LivePage CLI check of the source hash and saved revision. The timer includes CLI startup and FULL commit. |
| `durableMs` | The later of `receiptMs` and `editMs`. Both checks run in parallel. Stock Vite has no equivalent save receipt. |
| `buildMs`, `cpuMs` | Time to export the first edited app and process CPU time from cached launch through Chrome verification of the first export, in ms. |
| `reedit`, `rebuild`, `rebuildMs` | With `REBUILD=1`, the second component edit, production check and second export duration. Each app must show revision 2 and write the new calculated value to the backend. |
| `reeditToExportMs` | Second direct write through the second build command returning with files on disk. Includes live checks, backend interaction, the LivePage receipt or stock server shutdown, and export. Excludes production verification. |
| `rebuildCpuMs`, `rebuildPeakMiB`, `rebuildChromeMiB`, `rebuildServerMiB` | Second window CPU time and peak physical memory for the workload, Chrome and the LivePage daemon with their children. Stock Vite has no daemon column. |
| `chromeMiB`, `serverMiB`, `peakMiB` | Sampled peak physical memory for Chrome, the LivePage process after PID discovery, and the whole workload. Each includes child processes. The peaks can occur at different times. |

With `PERF=1 REBUILD=1`, the second resource window starts before stock Vite restarts or LivePage reopens the live page. It ends after Chrome verifies the second production export and its backend write. The first window stays unchanged. LivePage keeps the same session. The sampler subtracts the running daemon’s prior CPU time. Stock Vite starts a new dev server to verify the second edit and stops it before the build CLI runs. The harness removes the first output directory before timing the second export. A new Chrome context checks each production result. The export timers include writing the files and exclude browser verification.

Without `PERF=1` the suite runs only compatibility checks with up to two workers. From the repository root, install the pinned app dependencies separately from LivePage. Set `TMPDIR` to a writable local directory. Set `ELECTRON_BIN` to the absolute path of an Electron executable for the extra desktop checks in round five. If it is unset, those columns stay empty.

```sh
npm ci
npm ci --prefix bench/compat --ignore-scripts
cargo build --release --locked
out=$(mktemp -d)
for round in 1 2 3 4 5; do
  node bench/compat/run.mjs "$round" > "$out/$round.jsonl" || break
done
node bench/compat/report.mjs "$out"/*.jsonl > "$out/results.csv"
```

### Check production bytes independently

Run `LIVEPAGE_PROFILE=1 node bench/compat/equivalence.mjs 1` and repeat with rounds 2 through 5. This separate check exports both edits in the same worker, then builds each revision with a clean Vite graph and the same base and asset options. It compares the full set of returned filenames and every byte. Each row shows `graph` for a retained incremental graph or `builder` for the regular builder. The check sends the saved delta before it asks for the second export. A delayed filesystem event can change this count.

### Repeat with CPU and disk load

In a separate terminal on the same disk, set `TMPDIR` to the benchmark scratch directory and run `python3 -B bench/compat/load.py`. Wait for `ready`. This helper overwrites and syncs one private 64 KiB file, then uses one CPU for the rest of each 50 ms period. Disk stalls can reduce both rates. Its CPU and memory stay outside the measured process tree. Stop it with Ctrl+C after the five rounds to see actual counts.

Run the loop above with `PERF=1 REBUILD=1 LIVEPAGE_BROWSER_WARM=0 LIVEPAGE_WORKERS=2 RAYON_NUM_THREADS=2 GOMAXPROCS=2` exported, a local `LIVEPAGE_STORE` under `TMPDIR`. Leave `ELECTRON_BIN` unset for the Chrome-only run. Keep one timed worker. Record failures before retrying individual cases.

Use `node bench/compat/run.mjs 3 1 2` for just the two Express cases. Set `ENGINES=rust,optimized` to run only LivePage. The report expects all five complete rounds and all three engines. The runner returns a nonzero status on failed checks. Keep the JSON lines for diagnostics.

### Count source I/O

With the same installed dependencies, run these commands from the repository root on Unix. The probe uses Python 3.9 or later. It creates an isolated checkout with one entry and 1,000 inactive files. It checks for zero reads under `src/` on unchanged restarts, one read after one edit, and zero metadata operations for the pinned pool. It does not simulate delay or count SQLite, dependencies or other processes.

```sh
cargo build --release --locked --features bench-nfs
python3 -B bench/compat/restart.py
```

To repeat the six slow cases from the prior report, keep `PERF=1` and run the following block five times. Keep these measurements separate from the full comparison.

```sh
(
  unset ELECTRON_BIN
  ENGINES=optimized node bench/compat/run.mjs 2 3
  ENGINES=optimized node bench/compat/run.mjs 3 1 18
  ENGINES=optimized node bench/compat/run.mjs 5 5 9
  ENGINES=rust node bench/compat/run.mjs 5 19
)
```

## What a pass means

1. Generate the same sources, lockfile and project configuration for each path. Use a new temporary checkout and a separate browser context. Each app has its own HTTP service on loopback.
2. Open the page in Chrome and check the heading, loaded records and enabled action. Run the app-specific interaction. Require both a new server write and its expected value in the page. Check the computed color in style cases.
3. Edit the mounted component on disk. Change its calculation and version, wait for the existing page to update, then repeat the interaction with the new expected answer. A framework reload is allowed. LivePage must also return the saved revision for the edited file via `preview --after`.
4. Build the edited app and serve the files with the same static preview server. Run the interaction in a new Chrome context. With the optional Electron executable, also load this HTTP URL in an Electron BrowserWindow with context isolation and no Node access in the renderer.

The stock path runs unmodified Vite in the app's directory. The Rust path starts `livepage dev --entry src/main.tsx` or the corresponding JSX or Vue bootstrap and uses the default build. The optimized path prepares `livepage cache --vite`, starts `livepage dev --vite` and exports with `livepage build --vite`. Each LivePage case checks the running engine before and after editing. A Rust entry must report `rust` both times. The optimized session must start prepared and report `vite` before and after the edit. `vite-dev` indicates a development server. Leave `LIVEPAGE_VITE_WARM` unset to test the default behavior.

## Coverage

| Round | Cases | Examples |
|---|---|---|
| [1](round1.mjs) | Vite transforms | JSX, TSX, Vue SFCs, scoped and modular styles, Sass, Less, PostCSS, JSON, SVG, raw imports, glob imports, workers, aliases, constants and virtual modules |
| [2](round2.mjs) | Application libraries | Redux, Zustand, Pinia, React Router, Vue Router, TanStack Query, React Hook Form, Zod, Vue I18n, RxJS, XState and CSS-in-JS |
| [3](round3.mjs) | Node services | Express with server-rendered controls and client hydration, Fastify, Hono, WebSockets, SSE, GraphQL, SQLite, binary bodies, forms and Axios |
| [4](round4.mjs) | Mobile web | 390×844 Chrome, touch actions, React Native Web, Capacitor web APIs, simulated location, file input, IndexedDB, service workers and media queries |
| [5](round5.mjs) | Desktop web | Keyboard shortcuts, portals, charts, WASM, Lit, origin-private files, Tailwind, TypeScript paths, Vue history, Tauri's web fallback and Electron |

The generated apps use the same pinned dependencies. The Express cases hydrate fragments. The additional checks below run separately from the 100 applications.

## Additional host checks

The following host checks are historical. The current run covers web output in Chrome.

- The packaged macOS Electron 40 app loaded case 081 from an ASAR archive with renderer Node access disabled. The keyboard shortcut and server save returned `Saved 8!`. A Tauri 2.13.1 macOS host loaded case 082 from embedded release files. Its native branch displayed `Tauri panels` and saved zero. These checks used local test builds without installer distribution or signing for release.
- Capacitor 7.6.11 created an Android project for case 062 and synchronized every web release file byte for byte. This checks project generation and asset sync. There was no Android SDK or full Xcode for a native binary or device run.
- Metro built Android and iOS bundles for an Expo Go SDK 58 project. The project loads the LivePage release of case 064 in a React Native WebView. A Chrome touch check against the same endpoint saved two drinks. A physical Expo Go session requires a device on the local network. The browser check cannot establish native behavior.
- [ssr.mjs](ssr.mjs) adds one server-rendered route in disposable copies of Vercel Commerce (`f7521d5`, Next.js 15.6.0-canary.60) and Nuxt Hacker News (`c245427`, Nuxt 4.7.1). Both passed an HTML response check, a click after hydration and a live edit in Chrome through `dev --project`. The test uses the real layouts and avoids external accounts. The Next copy skips the initial cart write without Shopify credentials. Next uses webpack because Turbopack rejected the external dependency symlink. These are development checks through the framework server, outside both compile paths.

To repeat a framework check, pass the repository checkout and its installed dependency directory. Use the revisions above.

```sh
node bench/compat/ssr.mjs next /path/to/commerce /path/to/commerce/node_modules
node bench/compat/ssr.mjs nuxt /path/to/hackernews /path/to/hackernews/node_modules
```

To repeat the mobile check, create a new directory outside the repository with the following commands. The server exposes this test app on the local network. It serves no LivePage workspace or editor API.

```sh
node bench/compat/mobile.mjs ../livepage-mobile
cd ../livepage-mobile
npm install
npm start
```

Scan the QR code with Expo Go on the same network. Tap **Drink** twice and then **Log glasses**. Check for `Saved 2!` and a matching device and save message in the Metro console. Stop the test server when done.

## Direct Chrome checks

Run `node bench/compat/inspect.mjs` from the repository root after a release build. Set `BIN` to compare a second binary. The script uses the LivePage HTTP API, the Rust DevTools client and installed Chrome. It checks a page with 1,500 extra buttons. It measures 40 reads, 40 control queries, 40 fill and click operations with verified output, and ten PNG captures. Each line reports p50 and p95 in milliseconds. The first page load is outside this measurement. The separate 100-app runner uses Playwright as an external driver for all three paths.

For a Rust foreground startup profile, run `node bench/compat/foreground.mjs` from the repository root. Set `CHROME` to the Chrome executable outside macOS. The runner uses a direct DevTools pipe and the same generated apps. It creates an isolated temporary directory, warms each entry with an HTTP request, stops the process and opens a blank browser context. It times the next foreground process from spawn to URL and to a visible heading, initial version and enabled control. The [current stage data](native-stages.csv) includes the journal within the workspace and render time. Browser launch, warmup and context creation are outside the clock. This profile omits edits and builds. Use the full comparison for those.

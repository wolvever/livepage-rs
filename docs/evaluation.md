# Livepage evaluation

Use [projects.json](../bench/projects.json) for all new comparisons. The manifest selects 30 public GitHub repositories. Each record specifies the full revision, tree digest, stack, app directory, sample file and, for packaged apps, the upstream script names. A monorepo counts once. For example, the React sample in TanStack Query is one app in a much larger checkout. File counts include docs, tests, assets and lockfiles. They are not counts of imported modules.

See the [installed project matrix](matrix.md), [first measured results](corpus-results.md) and [engine design](engine-design.md). Keep old reports for historical context. The earlier synthetic, example and single-template runs are excluded from this baseline. Do not mix those samples into the new percentiles.

## Run the installed project matrix

Use an isolated machine and a clean environment. This executes third-party code, including framework configuration and package scripts. The browser blocks external requests by default. Server processes can still make network requests. Keep credentials out of the environment.

```sh
node bench/matrix.mjs "$CORPUS" --deps "$DEPS" --edits 5 > matrix.ndjson
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --local --edits 20
```

Set up each app as described below. The [selected checks](../bench/checks.mjs) identify a visible label and a real source file. Use the project root from the manifest, including its associated workspace for monorepos. The runner makes independent build and preview directories. For Angular, copy the pinned submodule [assets](https://github.com/realworld-apps/realworld/tree/4248dbe042138a357578c15a655a38c12abba353/assets) into `$DEPS/gothinkster/angular-realworld-example-app/realworld/assets`. Supply Node 26 for Uptime Kuma. To run a subset, give the repository names after the corpus path. Use `--mode build`, `--mode browser`, `--mode cold`, `--mode cached` or `--mode pool` to isolate a stage. Use `--engine project` to compare a framework command. The default follows the per-app choice. Native React cases with Vite installed select the native entry explicitly.

For a running server, pass `--navigations 20` to the browser or cold mode to measure 20 repeat loads before editing. `startToPageMs` includes the first launch and visible label. `warmMs` records the first repeat. `warmP95Ms` uses nearest rank over the repeats when the count reaches 20. Keep this count constant for CPU comparisons because navigation runs the app again.

For self-contained apps, `--local` uses an unavailable loopback proxy for external requests. This keeps Chrome HTTP caching active. The standard run intercepts requests so it can supply fixed API responses, which disables the browser HTTP cache. See [measurement details and limitations](matrix.md).

## Cached workspace latency

```sh
node bench/matrix.mjs "$CORPUS" --deps "$DEPS" --mode latency --edits 20
```

This mode runs the native and Vite pool cases. Use the normal matrix for projects that own their development process. The runner starts one Chrome instance per app and disables the internal inspector. It creates a new workspace and origin for each trial. It reports the first trial separately and computes nearest-rank p50 and p95 only for at least 20 more completed samples. Each edit posts the full changed file at revision zero and checks that revision one was saved. A real application label must stay visible across animation frames. The startup clock includes workspace allocation and navigation. The edit clock includes the request, save and visible result. Preparation, Chrome launch and the service startup are outside both clocks.

`initial`, `edited` and `final` are point samples of the server and Chrome process trees. CPU is cumulative for processes alive at the sample. A worker that exited earlier is absent. Total memory uses physical footprint on macOS and summed RSS elsewhere. These values do not measure peak memory. The browser uses a local proxy to block external traffic. Selected API-dependent examples use local fixture responses. A text edit does not establish the cost of a new import, changed component logic or a rebuild.

Use `--logic` to add a helper module and compute the new label through a real import in supported components. The plain JS case uses an expression. HTML checks change visible content.

Add `--preload` to test an [editor preview](api.md#preload-an-embedded-preview) under the managed Chrome settings. In this mode `start` ends when the pending frame signals readiness and contains the expected text. `open` measures activation through the two-frame check. `total` starts at workspace allocation and includes both intervals. Compare the default navigation clock to `total` when no preload time is available. Report `open` only for an editor that has already warmed the preview.

Add `--fresh-context` to measure disposable browser sessions. The benchmark closes the previous page and its storage, keeps Chrome running and includes creation of the next context in each measured startup. Combine it with `--preload` to include editor initialization. Use the default persistent context for an existing user tab.

Add `--zip` to time two CLI exports after the last edit. The first includes any required production compilation. The second uses the same saved revision. The runner checks both ZIPs outside the timed interval.

Use `--expressions` to measure the default workspace with executable edits in JS, TS, JSX and Vue. The computed text must match the new value in Chrome. This exercises a narrow change to a rendered label. It cannot predict arbitrary edits. Records in `retained` combine process memory with JS heap size, document, DOM node and event listener counts from Chrome every ten trials. Compare them with the first and last samples before drawing conclusions about growth.

Add `--editing` to start a private Vite development session at workspace creation. This counts worker startup, configuration and loading the development app in the open time. A workspace creation retry after HTTP 503 also counts. For JavaScript, TypeScript, JSX and Vue pool cases this option inserts a computed expression in the source. HTML and JSON cases change content. The harness records frame navigations for each edit, workspace close time and counts of Vite server starts and resets. A normal prepared preview and a live editing session have different startup costs.

To combine build checks, cached workspace trials and direct edits in framework projects, run the full evaluation. A failed preparation triggers a development launch for diagnostic and resource data.

```sh
node bench/matrix.mjs "$CORPUS" --deps "$DEPS" --mode evaluation --edits 20
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --edits 20 --editing
```

A project server can answer HTTP 503 while it initializes. The test retries up to eight times and includes that delay. If a source edit times out on a project that does not refresh, the runner tries a reload and counts `reloads`. Check `status` as well as `verified`. A visible edit can coexist with a runtime error. Project scripts need their full installation, including workspace links and any generated clients. Excalidraw uses the full install in `$DEPS/excalidraw/excalidraw-workspace`.

### Trace the first page and edit

On the cached NFS run, each entry in `restarts` records elapsed milliseconds from process launch through `launch`, `dom` and `visible`. The `browser` fields start at viewer navigation. For an embedded app, the probe converts frame timestamps to the viewer clock. A missing paint or DOM event has a null time. Resource counts and transfer bytes cover available resource timing entries in the app. They exclude the HTML navigation. The two-frame text check still decides success. In `stages`, `edit-save` includes the journal timers. `journal-sync` measures SQLite commit including FULL sync.

### Grow a React starter

Use a separate disposable checkout per size. The [fixture](../bench/growth.mjs) expects a TSX page with an h3 heading. It adds direct imports and appends their checksum to the heading. The count excludes the existing page that it edits. For example, to add 100 modules from the LivePage repo, run

```sh
node --input-type=module -e 'import {grow} from "./bench/growth.mjs"; console.log(grow(process.argv[1],Number(process.argv[2])))' "$APP/src/pages/SamplePage.tsx" 100
```

Append the printed suffix to the original heading in the Chrome check. Repeat with 0, 20 and 500 on clean copies. Start each tool from the same input and verify both the live preview and the static output before counting a result. Record cache preparation, first production build and output reuse separately.

## Compare storage inside one pod

Set `LIVEPAGE_BIN` to the release executable. Use a new durable directory for `LIVEPAGE_STORE` and a local scratch directory for `TMPDIR`. Use the same read-only dependency image for all cases. The edit file is a JSON map from relative path to complete source text.

```sh
node bench/storage.mjs /checkout --change edit.json
node bench/storage.mjs /app /templates/shop.lp --change edit.json
node bench/storage.mjs /app /templates/shop.lp --pipe --change edit.json
```

Each trial starts a process and opens a new workspace. The first trial is separate. The default 20 additional trials report p95 time to service readiness and workspace creation from process start, plus time to acknowledge a durable save. Add `--inspect 'Page title'` to include a cold sandbox browser check. Run one benchmark per pod. The before and after cgroup v2 counters cover the whole cgroup, including the runner and Chrome. A pre-existing peak can exceed this run's usage. Missing counters are unavailable. Record the volume type, cache state, CPU limit and memory limit with the result.

### Measure first workspace startup and remote reads

```sh
cargo build --release --locked --features bench-nfs
node bench/load.mjs node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --nfs --logic --preload --edits 20
node bench/matrix.mjs "$CORPUS" vuejs/docs --deps "$DEPS" --mode cold --nfs --edits 1
node bench/storage.mjs /app /templates/shop.lp --workspace --change edit.json
```

The optional `node bench/load.mjs COMMAND ...` wrapper keeps two CPU workers busy and syncs a 64 KiB write to a rotating 8 MiB file in the temporary directory, waiting 20 ms between writes. Run it with a local temporary directory. The load workers sit outside the LivePage and Chrome process trees. Omit the wrapper for an idle comparison.

Use `--mode latency` for pools. With `--nfs`, the first server opens a workspace in its startup record. Chrome is running before the process starts. `readyMs` ends at credentials and `launchToVisible` waits for the expected text on two frames. `launchP95Ms` covers 20 further process launches to first workspace credentials, each with the same local cache. Each of those processes opens its own journal and a new origin. `visibleP95Ms` includes browser navigation and two frames with the app label. `saveP95Ms` measures the first edit request through the FULL commit and saved revision. `editP95Ms` includes that request and two frames with the changed text. The test keeps the HTTP caller and Chrome running. `samples` covers new origins in the original pool and includes actual page loads and edits. Add `--preload` to time background load, reveal and the combined interval separately on the running pool. The restart pass still navigates directly without a prepared frame. Use `--mode cold` for project scripts. This measures one server launch per run. The source archive, dependency installation, preparation and browser launch are outside the page clock.

For Vite pools the builder creates a cache file. A separate app directory has only the local installation and lockfile. The benchmark fetches one pinned cache file through the Rust delay model and checks that the main process reports zero remote work on startup and edits. Other engines stage one gzip archive of the selected source tree. The runner charges one 20 ms open and one read at 5,000,000 bytes/s and records unpack time separately. App scripts, dependencies and writes run locally. These counts describe the remote boundary, excluding local calls inside framework tools or Chrome. To count reads from an unpacked checkout, use the Rust model below.

### Model a slow NFS mount

The [Rust mock](../bench/nfs.rs) runs the actual cache loader against a directory on local disk. It needs no mount privileges. Compile it explicitly with `bench-nfs`. A standard release has no timer or counter. The host can compare the same operations in two modes.

- `count` records the calls and computes how long they would take in sequence.
- `delay` also waits 20 ms for each metadata call and limits reads and writes to **5,000,000 bytes per second combined**. Transfers in one process share the bandwidth. Independent metadata waits can overlap. Each process has its own limit.

Use absolute paths. `APP` is an installed Vite checkout with a lockfile. `EDIT` is the JSON change map for a supported component edit. Keep `LIVEPAGE_STORE`, `TMPDIR` and the snapshot cache on local disk. Use a fresh directory for `REMOTE` outside the app and an empty local directory for `CACHE`.

```sh
cargo build --release --locked --features bench-nfs
export LIVEPAGE_BIN="${CARGO_TARGET_DIR:-target}/release/livepage"
"$LIVEPAGE_BIN" cache "$APP" --vite --json

# Count first. A large checkout can take minutes with delays enabled.
LIVEPAGE_NFS_ROOT="$APP" LIVEPAGE_NFS_MODE=count \
  node bench/storage.mjs "$APP" --change "$EDIT" --runs 2
LIVEPAGE_NFS_ROOT="$APP" LIVEPAGE_NFS_MODE=delay \
  node bench/storage.mjs "$APP" --change "$EDIT" --runs 2

# Charge the destination mount for publication. Use new paths on every run.
LIVEPAGE_NFS_ROOT="$REMOTE" LIVEPAGE_NFS_MODE=delay \
  "$LIVEPAGE_BIN" cache "$APP" --refresh --layer "$REMOTE/layer" --json
LIVEPAGE_NFS_ROOT="$REMOTE" LIVEPAGE_NFS_MODE=delay \
  "$LIVEPAGE_BIN" cache "$APP" --vite --outDir "$REMOTE" --json

# Set DIGEST to the digest from the previous command.
LIVEPAGE_NFS_ROOT="$REMOTE" LIVEPAGE_NFS_MODE=delay \
  LIVEPAGE_CACHE_DIGEST="$DIGEST" LIVEPAGE_CACHE_DIR="$CACHE" \
  node bench/storage.mjs "$APP" "$REMOTE/$DIGEST.lp" --change "$EDIT" --runs 2
```

For a cache file, `first` measures one miss if the cache is empty. The two following `samples` use the local copy. Repeat with `count` and a different empty cache to get a matched local control. Use 20 or more samples for p95. Keep the same install, binary and edits for both modes.

The runner records `io.cache` through cache loading and `io.edit` from that point through the first save. A cache build writes a `livepage-io` JSON line to stderr. No path or source content appears in the counters. `byOp` breaks down metadata calls. A lookup, stat, link check, directory listing, directory creation, path resolution, open, create, sync, removal or publish counts once, including failed probes. A listing includes the entry types it returns. `reads` and `writes` count nonempty application transfers. A whole-file read counts once. A streamed cache file can take multiple reads after one open.

```text
serialNs = 20,000,000 × metadata + 200 × (readBytes + writeBytes)
```

For example, the Miaoda dashboard checkout used 283 metadata calls and read 2,850,757 bytes. The serial estimate is 5,660 ms for metadata plus 570.2 ms for data. Compare this with `ready` from both modes. The [results](../PERF.md#nfs-cost-model) also show the effect of a local cache.

The model covers Rust discovery of Vite checkouts, cache reads, layer publication, cache files and detached public objects under `LIVEPAGE_NFS_ROOT`. Use the same root spelling for the tested paths. An operation on an alias outside that tree can escape the model. It excludes child tools, browser traffic, SQLite, kernel-internal operations and reads from stdin. It adds delay to the local operation. Use the elapsed fields to measure the full request, including local work and timer overhead.

[slowfs](https://github.com/nirs/slowfs) delays individual FUSE operations. [nfsserve](https://github.com/huggingface/nfsserve) supports building a user-space NFSv3 server. Both approaches require a mounted filesystem for an application test. The mock works inside an ordinary sandbox. [NFS clients cache file attributes and lookup results](https://man7.org/linux/man-pages/man5/nfs.5.html), so these application counts can differ from network RPC counts. Use the pod benchmark above on a real mount to measure that difference.

## Reproduce

Use Node 24, Python 3.12 or later, curl and a release build of Livepage. Install this repository's npm dependencies first. Set `CORPUS` to a dedicated directory outside the checkout. Fetching runs no code from the projects.

```sh
python3 bench/fetch.py "$CORPUS"
npm run --silent bench -- "$CORPUS" > reads.ndjson
```

The fetcher checks the Git commit recorded in the archive. The runner verifies the paths, file bytes and symlink targets against a SHA-256 digest. It also checks that each sample file exists and that the package declares the selected scripts. If a tree changed, fetch again into an empty directory. Keep dependencies, edits and output outside the corpus.

Each JSON line covers one project. `readAllMs` is the median of five warm recursive reads of the whole repository. `readOneMs` is the median of 50 warm reads of a known source path. Both exclude hashing, compilation and browser time. This comparison estimates the work avoided when a reliable change event replaces a full scan. It does not measure cold storage, remote filesystem latency, durable writes or Livepage's actual edit path.

## Execute projects

Use a disposable sandbox with no credentials. Build and browser trials execute project code. Copying files to a temporary directory protects the original checkout from ordinary source edits. It does not isolate processes. Use disposable dependency installations.

```sh
npm run --silent bench -- "$CORPUS" --build --deps "$DEPS" > builds.ndjson
npm run --silent bench -- "$CORPUS" midudev/aprendiendo-react antfu/vitesse-lite \
  --deps "$DEPS" --browser vite
```

The runner makes a private checkout per project outside the timed interval. It links `$DEPS/OWNER/REPO/node_modules` into the selected app. For a workspace install, link to the **app's** installed modules and retain the workspace that owns them. Links outside that directory, required services and environment variables may need project-specific setup. The runner never installs packages automatically. Use an absolute `CARGO_TARGET_DIR` if the release binary is outside `target`.

To prepare the two main browser cases, use the following commands with pnpm 7.33.7 for React and pnpm 12.3.4 for Vue. Use the pinned package managers in separate shells if necessary. Run once in an empty `$DEPS`. Keep `CORPUS` and `DEPS` absolute.

```sh
mkdir -p "$DEPS/midudev" "$DEPS/antfu"
cp -R "$CORPUS"/midudev/aprendiendo-react/* "$DEPS/midudev/work"
(cd "$DEPS/midudev/work" && pnpm --filter 01-twitter-follow-card install --frozen-lockfile --ignore-scripts)
ln -s "$DEPS/midudev/work/projects/01-twitter-follow-card" "$DEPS/midudev/aprendiendo-react"
cp -R "$CORPUS"/antfu/vitesse-lite/* "$DEPS/antfu/vitesse-lite"
(cd "$DEPS/antfu/vitesse-lite" && pnpm install --frozen-lockfile --ignore-scripts)
```

For the Preact case, copy the pinned Preact WWW tree to `$DEPS/preactjs/preact-www` and run `npm ci --ignore-scripts` there.

`--build` runs `livepage build` and reports process time and errors. An emitted bundle still needs browser and deployment checks. A missing dependency is a setup result. Never count it as a framework failure. The manifest's upstream commands are reference commands, not automatically executed builds.

`--browser` requires Chrome. Choose one engine per invocation.

| Engine | What runs |
| --- | --- |
| `livepage` | Normal Livepage development mode with automatic selection |
| `livepage-vite` | Livepage with the project's Vite server |
| `vite` | Vite's JS API in Node |
| `bun-vite` | The same Vite API in Bun |
| `bun` | Bun's own HTML import and development server |

Vite uses the installed project version. HTML-only projects use the evaluation repository's Vite version. Each Vite process starts with a private cache. A restart keeps that directory. Bun automatic installation is disabled. For each browser case the runner opens Chrome before the timer, blocks external page requests, disables service workers, and substitutes an empty response for the Preact homepage's optional GitHub list. Playwright routing disables the browser HTTP cache. Livepage's own background Chrome is disabled. Server code can still make network requests.

Each case checks visible app content on first and repeat navigation. It then changes one real source file 20 times. Each timing ends after the expected text appears and two animation frames pass. This approximates a visible update. It does not measure a display compositor or user input latency. The React case checks state changes on click and CSS. Vue checks the input enables the action. The cards case changes panels. The 2048 case checks for tiles. The Preact case edits the English Markdown tagline. Other apps report `unprobed`. A timed-out page never contributes a success latency. Review `stage` and partial samples on failures.

`startToPageMs` includes process launch. `firstMs` and `repeatMs` start at navigation. `restartToPageMs` starts at relaunch with the Vite cache retained and the source restored. Livepage modes also measure a restart on the same checkout with the disk cache retained. The worker is gone, so the in-memory transform graph is cold again. See [startup profiling](startup.md). The raw edit times and nearest-rank p50 and p95 include the file write. `server` is a process-tree snapshot after edits, excluding Chrome and the driver. macOS physical footprint differs from summed RSS. CPU time is cumulative through the sample. These figures are not peak pod memory.

The command emits records for failed cases and exits nonzero after finishing the requested set. Compare only matching project revisions, installed dependency graphs, engine versions, cache state, machine and browser conditions. Run the same matrix on the target sandbox filesystem before setting latency budgets.

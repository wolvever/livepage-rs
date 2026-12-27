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

This mode runs the native and Vite template cases. Use the normal matrix for projects that own their development process. The runner starts one Chrome instance per app and disables the internal inspector. It creates a new workspace and origin for each trial. It reports the first trial separately and computes nearest-rank p50 and p95 only for at least 20 more completed samples. Each edit posts the full changed file at revision zero and checks that revision one was saved. A real application label must stay visible across animation frames. The startup clock includes workspace allocation and navigation. The edit clock includes the request, save and visible result. Preparation, Chrome launch and the service startup are outside both clocks.

`initial`, `edited` and `final` are point samples of the server and Chrome process trees. CPU is cumulative for processes alive at the sample. A worker that exited earlier is absent. Total memory uses physical footprint on macOS and summed RSS elsewhere. These values do not measure peak memory. The browser uses a local proxy to block external traffic. Selected API-dependent examples use local fixture responses. A text edit does not establish the cost of a new import, changed component logic or a rebuild.

Use `--logic` to add a helper module and compute the new label through a real import in supported components. The plain JS case uses an expression. HTML checks change visible content.

Add `--preload` to test an [editor preview](api.md#preload-an-embedded-preview) under the managed Chrome settings. In this mode `start` ends when the pending frame has loaded and contains the expected text. `open` measures activation through the two-frame check. `total` starts at workspace allocation and includes both intervals. Compare the default navigation clock to `total` when no preload time is available. Report `open` only for an editor that has already warmed the preview.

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

## Compare storage inside one pod

Set `LIVEPAGE_BIN` to the release executable. Use a new durable directory for `LIVEPAGE_STORE` and a local scratch directory for `TMPDIR`. Use the same read-only dependency image for all cases. The edit file is a JSON map from relative path to complete source text.

```sh
node bench/storage.mjs /checkout --change edit.json
node bench/storage.mjs /app /templates/shop.lp --change edit.json
node bench/storage.mjs /app /templates/shop.lp --pipe --change edit.json
```

Each trial starts a process and opens a new workspace. The first trial is separate. The default 20 additional trials report p95 time to service readiness and workspace creation from process start, plus time to acknowledge a durable save. Add `--inspect 'Page title'` to include a cold sandbox browser check. Run one benchmark per pod. The before and after cgroup v2 counters cover the whole cgroup, including the runner and Chrome. A pre-existing peak can exceed this run's usage. Missing counters are unavailable. Record the volume type, cache state, CPU limit and memory limit with the result.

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

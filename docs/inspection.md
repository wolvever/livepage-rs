# Edit a workspace and check the result

Use a trusted project with its dependencies installed. The examples assume the release binary is on `PATH`. Local [CLI commands](cli.md) discover the current folder. For a pool set `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` from the workspace response for `livepage` and `livepage mcp`. Keep the administrator token separate.

## Prepare the template

```sh
livepage serve /path/to/starter --entry src/main.tsx --prepare --json
livepage serve /path/to/starter --entry src/main.tsx --template
```

Run `serve --prepare` when you receive a template. It compiles reachable source files and prepares the dependency bundle and CSS. Use the same entry for each run. Pin dependencies with a lockfile. A second `serve --prepare` reports the modules reused and the status of each asset. Make the template read-only after preparation. A pool can also start without a snapshot. In that case it builds shared output in memory once.

The first Tailwind 3 pass records CSS rules and their positions in the cascade. Rust can insert common spacing, text and layout utilities, including supported whole pixel values such as `text-[37px]`. This works after the Node worker has exited. Each workspace starts with the template CSS. Removing a class can leave its original template rule in the stylesheet. Private additions stay local to the workspace. Unsupported candidates, changed stylesheets and configurations that use a prefix or global `important` still use the installed compiler. Use `serve ROOT --entry ENTRY --prepare --refresh` and restart the service when a configuration depends on files or environment values outside the tracked inputs.

## Edit files with any local editor

For a normal checkout, start `livepage dev ROOT` and write files in the source tree. No edit request is needed. For an entry under `src/`, keep editable sources there. Save a complete file in one rename when possible. A watcher can see intermediate writes.

In a pool, request a writable directory when creating the workspace. This example uses the administrator URL and token printed by `serve --template`.

```sh
workspace=$(curl -fsS -H "Authorization: Bearer $ADMIN_TOKEN" \
  -d '{"files":["src/App.tsx"]}' "${ADMIN_URL}v2/workspaces")
export LIVEPAGE_URL=$(echo "$workspace" | jq -r .url)
export LIVEPAGE_TOKEN=$(echo "$workspace" | jq -r .agentToken)
dir=$(echo "$workspace" | jq -r .directory)
"$EDITOR" "$dir/src/App.tsx"
livepage preview --json
```

The directory holds only the files requested and files you create. Imports still resolve against the shared template. To expose another existing file, send `{"paths":["src/Card.tsx"]}` to `PUT /v2/editor/files` with the workspace owner token. For an existing pool session, this also works if you omitted `files` at creation. An empty list requests an empty directory for new files.

A successful compile saves the workspace overlay. In a local checkout the browser can display a disk edit while Livepage writes the history. Check that `savedRevision` has advanced before relying on that checkpoint. The pool commits a completed edit before sending the patch. During a syntax error the invalid bytes are still in the editor's file and the previous page stays visible. Correct the file to resume. Normal workspace closure removes its private directory. Reopen by ID and request paths again to recreate the files from saved state. Abrupt termination can leave temporary directories in the store.

For atomic batches, concurrent clients or an incomplete stream, use the [revisioned edit API](api.md#editor). Complete API edits also update exposed files. Finish or discard a streaming draft before changing its files on disk. Use `draft:true` or a temporary tail to keep intermediate edits in memory.

## Check source code

```sh
livepage lint /path/to/starter
livepage lint /path/to/starter --tool eslint --config eslint=eslint.config.mjs \
  --path src/App.tsx --ignore eslint:no-console --severity error --limit 20
livepage lint src/App.tsx --tool biome --tool typescript --ignore TS6133
livepage lint --tool ast-grep --config ast-grep=.rules/example.yml
```

Use `lint ROOT` for a project. It checks disk files when no session is running. Add `--json` for full diagnostics. The command exits with a failure if errors remain or a tool failed. The workspace tool checks the saved revision. A changed pool workspace uses a temporary source tree for the duration of the check and shares the installed dependencies. This work runs on demand. Run it after completing a change. Livepage checks for rule files before starting Node. During a burst it reuses the adapter, runs the selected tools again and reads the current configuration.

| Tool | Files detected at the project root | Command |
| --- | --- | --- |
| Biome | `biome.json`, `biome.jsonc` | `biome lint` |
| ESLint | `eslint.config.js`, `.mjs`, `.cjs`, `.ts` or legacy `.eslintrc.json`, `.js`, `.cjs` | `eslint` |
| TypeScript | First of `tsconfig.check.json`, `tsconfig.app.json`, `tsconfig.json` | local `tsgo` or `tsc --noEmit` |
| ast-grep | `sgconfig.yml` or `sgconfig.yaml` | `ast-grep scan` |

Binaries come from the project's `node_modules/.bin` first, then `PATH`. Install compatible versions. Config files can execute code. No package scripts run automatically. TypeScript checks the configured project and filters the reported paths afterward. The other tools target the selected file, `src` when present, or the project root.

- Each issue includes its tool, rule, severity and message. Locations, source lines and suggested fixes appear when available.
- Repeat `--tool`, `--config tool=path` or `--ignore` as needed. Ignore an exact rule ID or qualify it with its tool. Filtering affects this response only. Tool failures stay visible.
- `severity` is a minimum of `all`, `warning` or `error`. The default limit is 50 issues and the maximum is 500. The summary counts errors before truncation. Read `ok`, `failures` and `summary`. A source compilation failure returns `error` directly.

## Inspect the rendered page

```sh
livepage preview body --sandbox
livepage preview --json
livepage preview body --viewer ID
livepage preview h1 --expect Dashboard --wait 250
livepage preview h1 --screenshot heading.png
```

A DOM query reuses an open `previewUrl` viewer. When several viewers are open, select a viewer ID from `preview --json` with `--viewer ID`. With no viewer the server opens a temporary browser context and closes it after inspection. Requests in a short burst reuse the browser process. By default the browser exits after 1.5 seconds of idle time. On Unix a native worker uses a private DevTools pipe when it finds the Chromium shell or Chrome. There is no debugging port. Set `LIVEPAGE_BROWSER_WARM=1` for a persistent blank context. Each completed check discards its storage. The service uses Playwright for PNGs and when the native worker has no supported executable. Interactive actions require the [owner API](api.md#editor) and a connected viewer. Include `base` for a specific revision. A concurrent revision change can return HTTP 409.

The report includes the route, title, matching count, first match's text, bounds, visibility and computed styles, up to 40 controls, and recent errors. Text is limited to 4,096 characters. `expect` tests for a substring in this text. `route` checks the current pathname. The temporary browser also records HTTP error responses. `waitMs` allows up to five seconds for asynchronous work. Inspect `ok` in the JSON from `livepage preview body --json`. The MCP response marks failures with `isError`.

Install the smaller Chromium shell from the checkout to use it for DOM inspections.

```sh
node node_modules/playwright-core/cli.js install chromium --only-shell
```

If the shell is missing, the default uses installed Google Chrome. Set `LIVEPAGE_BROWSER=chrome` on the **service** for animation or frame-dependent checks. Use `LIVEPAGE_BROWSER=shell` to require the smaller browser. An existing viewer uses no additional browser process. See [HTTP calls and MCP inputs](api.md#three-operations).

## v1 CPU and memory with 1,000 workspaces

On 26 December 2026, three runs per column used one read-only React 18 template with 40 reachable modules, Tailwind 3.4.17, React Router, Lucide and Supabase. The machine was an Apple M1 with 16 GiB of memory, macOS 26.5.1, an external SSD and Node 24.22.2. Each binary reused its own compatible snapshot. Preparation, package installation and the initial compile are outside the measurements.

Each run created 1,000 workspace URLs and connected 1,000 WebSocket clients plus **one rendering browser tab**. The driver saved a distinct heading in each workspace with up to 16 concurrent requests. Chrome checked a 30 px heading, 42 SVGs and one input. The browser blocked external HTTP. Each run added 1,000 unfinished drafts, closed the sessions, killed the process, reopened the saved IDs and checked all source contents and revisions.

| Median | Previous API + Chrome | v1 API + Chrome | v1 files + Chrome | v1 API + shell |
| --- | ---: | ---: | ---: | ---: |
| Launch to 1,000 URLs | 274 ms | 281 ms | 453 ms | 279 ms |
| Idle service | 13.3 MiB | 13.0 MiB | 14.9 MiB | 13.5 MiB |
| Save to patch p50 / p95 | 14.77 / 23.08 ms | 12.84 / 21.20 ms | 11.09 / 27.58 ms | 13.96 / 22.22 ms |
| All 1,000 saves and patches | 992 ms | 822 ms | 802 ms | 957 ms |
| Save and verify, elapsed | 1.35 s | 1.25 s | 1.21 s | 1.39 s |
| Save and verify, service + browser CPU | 1.30 s | 0.90 s | 1.01 s | 0.89 s |
| Save and verify, including driver CPU | 2.03 s | 1.69 s | 1.68 s | 1.59 s |
| Service after saves | 73.3 MiB | 59.5 MiB | 60.8 MiB | 59.9 MiB |
| Browser after saves | 191.3 MiB | 197.4 MiB | 202.0 MiB | 49.4 MiB |
| Service + browser after saves | 264.9 MiB | 256.9 MiB | 262.2 MiB | 109.0 MiB |
| Including Node driver after saves | 636.3 MiB | 625.5 MiB | 630.6 MiB | 464.9 MiB |
| Service + browser with 1,000 drafts | 304.2 MiB | 287.3 MiB | 293.7 MiB | 122.8 MiB |
| Including Node driver with drafts | 690.1 MiB | 670.3 MiB | 668.9 MiB | 488.4 MiB |
| Restart to 1,000 reopened IDs | 535 ms | 373 ms | 349 ms | 513 ms |

The previous binary was `247fc02`. For matched API + Chrome runs, service and browser CPU fell 31%, service memory fell 19%, and combined memory fell 3%. Chrome itself used 6.1 MiB more at the median. The 1,000 URLs took 7 ms longer to create. The three measurements per case are too few to establish tail guarantees.

CPU measures cumulative process time between connecting the clients and finishing the state checks. The memory values are macOS physical footprint samples and can miss peaks. Totals are sums per run before taking medians. The driver includes the protocol clients and Playwright. The Chromium 158 shell is for DOM checks. Use Chrome 159 for frame timing. Patch timings end at delivery and exclude paint.

All 12,000 saved edits across the 12 trials survived restart. All unfinished drafts disappeared. Direct writes exposed 62 intermediate revisions across 3,000 saves. Each first valid patch contained the intended heading. A temporary file followed by an atomic rename avoids exposing a partial write.

Use the [pool commands](../README.md#checks) for v2. Use the matching historical client to reproduce the v1 measurements.

## CPU and memory with 1,000 workspaces

The following earlier results used `247fc02`.

Each run started a fresh pool with one read-only snapshot of the React and Tailwind app described [below](#benchmark). There were 1,000 connected WebSocket clients and **one rendering tab**. Each workspace saved a different heading, with at most 16 saves in flight. The file test exposed just the edited TSX file in each workspace. Preparation and installation ran once, before the test.

| Median of three runs | API + Chrome 159 | Files + Chrome 159 | API + Chromium shell 158 |
| --- | ---: | ---: | ---: |
| Launch to 1,000 URLs | 369 ms | 646 ms | 265 ms |
| Idle service | 13.2 MiB | 15.1 MiB | 13.3 MiB |
| Save to patch p50 / p95 | 15.26 / 23.30 ms | 15.01 / 26.47 ms | 16.82 / 24.64 ms |
| All saves and patches | 986 ms | 1,021 ms | 1,079 ms |
| Save and verify, elapsed | 1.40 s | 1.39 s | 1.50 s |
| Save and verify, service + browser CPU | 1.42 s | 1.37 s | 1.44 s |
| Save and verify, including test driver CPU | 2.20 s | 2.18 s | 2.22 s |
| Service after saves | 72.8 MiB | 74.0 MiB | 72.6 MiB |
| Browser after saves | 195.7 MiB | 191.5 MiB | 49.4 MiB |
| Service + browser after saves | 268.1 MiB | 265.3 MiB | 121.9 MiB |
| Including Node test driver after saves | 635.9 MiB | 637.4 MiB | 487.6 MiB |
| Service + browser with 1,000 drafts | 306.0 MiB | 304.8 MiB | 135.9 MiB |
| Including Node test driver with drafts | 691.5 MiB | 691.9 MiB | 515.2 MiB |
| Restart to 1,000 reopened IDs | 508 ms | 499 ms | 548 ms |

CPU is the change in cumulative process time for the service and browser trees, with Node measured separately. This window includes the edits, WebSocket receipts, one DOM check and 1,000 state checks. Memory is sampled macOS physical footprint. A sample can miss peaks. Totals use sums within each run before taking medians. Patch time stops before browser paint. Use Chrome for frame timing because the smaller shell did not reliably schedule animation frames on this host.

All 9,000 saved sources and revisions matched after a forced restart. All 9,000 unfinished drafts disappeared. The shared cache retained its file identities, sizes and modification times. The watcher saw 35 intermediate revisions during 3,000 direct writes. Each first valid patch contained the expected heading. Use an atomic rename to avoid exposing temporary file contents.

The earlier service + browser figures were 265.7, 269.4 and 122.5 MiB respectively. Memory stayed close to those values. The changes mainly affect [fresh local previews](cli.md#empty-folder-latency). See [benchmark commands](../README.md#checks) and [the measurement script](../scripts/bench-pool.mjs).

### Matched CPU comparison

A separate comparison alternated `0ff566a` and this release for three API + Chrome runs each. Each binary reused a compatible read-only snapshot with 40 module hits plus the npm and Tailwind outputs. Rerun `livepage warm` once after upgrading because the compiler fingerprint changes.

| Median | Previous | Current |
| --- | ---: | ---: |
| Launch to 1,000 URLs | 278 ms | 261 ms |
| Save to patch p50 / p95 | 13.39 / 21.91 ms | 15.18 / 22.12 ms |
| Save and verify, elapsed | 1.31 s | 1.44 s |
| Save and verify, service + browser CPU | 1.22 s | 1.30 s |
| Service + browser after saves | 266.4 MiB | 263.9 MiB |

CPU increased by 80 ms across 1,000 saves and checks, about 6.6%. All three pairs used more CPU in the new build. The sample is too small to assign the cause. The footprint changed by less than 1%.

## Benchmark

The following results are from the earlier run. On 26 December 2026 the same React 18 app served [in the earlier test](workspaces.md#benchmark) ran with Tailwind 3.4.17, React Router, Lucide and Supabase. The project had 74 TSX files and 40 reachable modules. Tests used an Apple M1 with 16 GiB, macOS 26.5.1, an external SSD, Node 24.22.2 and a release binary. The test blocked external HTTP requests. Each column shows medians across three runs. The host also ran other builds.

**Template preparation** took 1.83 s for a forced build including npm bundling. The three runs ranged from 1.35 to 2.70 s. Nine fresh processes then reused all 40 modules, the bundle and the Tailwind output in 28.5 ms at the median. Eight checks took 24–41 ms and one took 1.48 s. The read-only snapshot was 1,060,195 bytes. Preparation and package installation are outside the timings below.

### One browser and 1,000 workspaces

Each run created 1,000 workspace URLs. Then 1,000 protocol clients connected and saved distinct headings in the same source file with up to 16 concurrent edits. One browser tab showed the initial and changed headings. Each run checked 42 SVGs, one input and a 30 px heading. The direct-write runs also created 1,000 private copies of just the edited TSX file, about 8 MiB of source data on disk. No run copied the template or dependencies per workspace.

| Measurement | API + Chrome 159 | Direct files + Chrome 159 | API + Chromium shell 158 |
| --- | ---: | ---: | ---: |
| Launch to 1,000 workspace URLs | 294 ms | 665 ms | 295 ms |
| Launch through 1,000 state checks | 588 ms | 1,086 ms | 596 ms |
| Idle service | 13.4 MiB | 15.2 MiB | 13.0 MiB |
| Save to WebSocket patch p50 / p95 | 13.16 / 21.00 ms | 14.86 / 20.04 ms | 12.54 / 21.14 ms |
| All 1,000 saves and patches | 861 ms | 927 ms | 855 ms |
| Service after saves | 72.8 MiB | 73.8 MiB | 72.8 MiB |
| Browser after saves | 193.0 MiB | 195.3 MiB | 49.7 MiB |
| Service + browser after saves | 265.7 MiB | 269.4 MiB | 122.5 MiB |
| Including the Node load driver | 658.6 MiB | 643.6 MiB | 519.6 MiB |
| Service + browser with 1,000 unsaved drafts | 305.1 MiB | 306.7 MiB | 136.1 MiB |
| Restart to reopening 1,000 saved IDs | 629 ms | 670 ms | 696 ms |

The API timers include the save response. The file timers begin before writing and include the file notification. Neither includes browser paint. Drafts used the API in all runs. All 9,000 saves recovered byte for byte across the nine runs. All unfinished drafts disappeared. Reopening IDs did not request new writable files. Direct file setup ranged from 653 to 1,992 ms including process launch.

Memory uses macOS physical footprint samples of each process tree. Totals sum each run before taking the median. Sampling can miss peaks. The load driver runs the protocol clients and Playwright. The test measures a single rendering browser. The smaller shell saved 74% of browser memory in this workload. It produced no animation frames on this Mac. Use full Chrome for visual timing. The earlier full Chrome result was 192.6 MiB, so regular Chrome memory was effectively unchanged. Earlier API workspace creation was faster at 248 ms.

### Visible edits and Tailwind

A separate Chrome run kept 999 workspaces idle. A DOM observer measured 40 heading edits after five warmups. The test requested a chunked release and a ZIP, waited 2.3 seconds for the Node worker to exit, then replaced the responsive heading size with `text-[37px]`. The timer stopped when Chrome reported a computed size of 37 px. Each column shows medians of three runs.

| Measurement | Earlier build | Current |
| --- | ---: | ---: |
| First new indexed utility after idle | 1,038.52 ms | 20.29 ms |
| Service immediately after utility edit | 97.3 MiB | 17.8 MiB |
| Service + Chrome at that point | 329.7 MiB | 253.7 MiB |
| Heading edit to DOM p50 / p95 | 5.05 / 6.03 ms | 5.23 / 7.00 ms |
| Heading edit to two animation frames p50 / p95 | 33.06 / 33.70 ms | 33.23 / 34.73 ms |
| Incremental release manifest | 3.49 ms | 3.98 ms |

The indexed edit ran with one Rust process and no CSS worker. A first build or an unknown utility can still start the full compiler. Two animation frames approximate display time. One 15,719-byte module changed in a 1,037,511-byte release. See [the pool benchmark commands](../README.md#checks).

### Temporary page inspections

With 1,000 idle workspaces and no viewer, three consecutive `page` calls per engine checked the real heading and its 30 px size. The table includes the Rust service, temporary Node process and browser. It excludes the external test driver. The timer includes process startup, the default wait, process teardown and polling overhead. These are separate trials from the connected-client measurements.

| Median of three calls | Chromium shell 158 | Chrome 159 |
| --- | ---: | ---: |
| Largest observed service tree sample per call | 158.1 MiB | 330.8 MiB |
| Service tree 400 ms after return | 13.8 MiB | 14.4 MiB |
| Time per call | 1.35 s | 3.89 s |

The sampler waited at least 65 ms between readings and can miss short peaks. The temporary browser costs more time than a patch to an existing viewer. Keep the preview open for a sequence of interactive checks.

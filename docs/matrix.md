# Installed app trials, December 2026

[Per-project times and memory](matrix.csv) · [Stage samples](matrix.ndjson) · [Focused samples](focus.ndjson) · [Pinned revisions](../bench/projects.json) · [Run the trials](evaluation.md#run-the-installed-project-matrix)

## What passed

**17 of 30 apps passed build, live preview and all five edits.** All 30 projects were exercised. Twenty-six built, 20 passed the live startup check and 21 showed the expected page in at least one mode. The extra page came from a prepared IT-Tools build.

| Trial | Passed | Median for successful trials |
| --- | ---: | ---: |
| Build | 26 / 30 | 16,251 ms |
| Live startup in open Chrome | 20 / 30 | 6,965 ms |
| Live startup including fresh Chrome | 20 / 30 | 8,777 ms |
| Five live edits | 17 / 30 | 285 ms per-app p95 |
| Template preparation | 12 / 13 eligible | See individual times |
| New process to prepared page | 10 / 12 prepared | 555 ms |
| Five edits after preparation | 9 / 12 prepared | See individual times |
| Ten visible workspaces per pool | 10 / 12 prepared | 209 ms per-app p95 |

The 17 complete live trials used a median **5,772 CPU ms** and **637.4 MiB** including Chrome. These medians combine very different workloads. The six successful native apps used 202.9 MiB median and had a median edit p95 of 87.6 ms. The eight successful framework commands used 972.3 MiB median and had a median edit p95 of 1,002 ms. The samples differ by app and cannot establish an engine speed ratio.

**The 100 ms goal is still open.** None of the ten successful pools reached 100 ms p95 in the full intercepted run. The focused run below enabled the normal browser cache. The two trials also differed in host load. They cannot isolate the benefit of browser caching.

The checks cover one route and one edit target per project. A build needs a zero exit code. A visible page needs the expected rendered text and two animation frames without an uncaught browser exception. An edit needs the new text after a real source write. A passing build does not certify that every output route works, that SSR is deployable, or that production and development render identically.

## A running pool and a new process have different costs

In a separate `--local` run with browser caching enabled, three of four templates hit **under 100 ms p95** from requesting a new workspace to visible content. Each row includes ten separate workspace opens in an existing pool. The edit column uses 20 source changes in a separate local session after preparation. These trials do not include a user network hop.

| App | Create median | Visible median | Visible p95 | Pool CPU | Pool server + Chrome | First local edit | Local edit p95 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2048 | 2.2 ms | 99.2 ms | 117.7 ms | 2,356 ms | 288.5 MiB | 90.3 ms | 100.3 ms |
| Expanding cards | 1.4 ms | 80.3 ms | 84.3 ms | 2,051 ms | 223.1 MiB | 51.3 ms | 67.2 ms |
| React follow card | 1.4 ms | 66.9 ms | 79.6 ms | 2,089 ms | 249.0 MiB | 59.6 ms | 83.3 ms |
| Vue Vitesse Lite | 1.3 ms | 82.8 ms | 95.0 ms | 2,283 ms | 237.6 MiB | 2,902.5 ms | 133.3 ms |

Chrome accounted for 219–283 MiB across these four pools. The Livepage process tree used 4.0–5.7 MiB. These are pools serving unchanged templates. The Vite worker has a substantial cost when active. The new workspace API was fast. Browser navigation and application rendering took most of the remaining time.

A new prepared local process still took 192.7–675.4 ms to visible content in an already running Chrome. Starting Chrome too raised this to 1,144.3–3,538.8 ms. The under-100 ms result does not extend to those launches. On the shared machine, a fresh local process sometimes spent longer on journal creation and registration than it saved by using a native template cache.

## Why Vite is slow

On Vitesse Lite, the full matrix measured 5,561 ms through config resolution inside 5,817 ms of server creation. Import took 683 ms and snapshot setup took 10 ms. The fresh-process page appeared in 9,337 ms. With a prepared template, it appeared in 465 ms. Server construction times include config evaluation. Do not add those intervals together.

The separate 20-edit comparison used the very same Vitesse Lite checkout and installed dependencies. The first row runs the app's own `npm run dev` through `--project`. The last two rows use `--vite`. CPU and physical memory include Chrome and a live worker, sampled after 20 edits.

| Mode | Ready | Visible | Including fresh Chrome | Reload | First edit | Edit p95 | CPU | Total |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Project command | 3,285 ms | 4,224.5 ms | 5,102 ms | 200 ms | 99.9 ms | 116.6 ms | 6,044 ms | 605.2 MiB |
| Livepage Vite | 2,836 ms | 3,702.8 ms | 4,509 ms | 199 ms | 86.9 ms | 116.7 ms | 5,829 ms | 584.9 MiB |
| Prepared Livepage Vite | 280 ms | 370.0 ms | 1,144 ms | 67 ms | 2,902.5 ms | 133.3 ms | 5,646 ms | 594.0 MiB |

In this run, config resolution took 1,881 ms inside 2,063 ms of server creation. Snapshot setup took 416 ms. Both costs varied under disk contention. A separate CLI preparation took 3,173 ms. Twenty exact repeats with Node unavailable on `PATH` reused all six outputs in 22.0 ms median and 40.9 ms p95. This measures preparation only. The 20-edit p95 excludes the slowest edit by definition. The first edit and the median of the other 19 edits (100 ms for prepared Vite) show the difference.

Livepage keeps the project's Vite config. It can serve a prepared production page while the development worker starts. This moves config work off the first page request. A first edit that arrives early still waits for the worker, then reloads the document. Subsequent edits reuse the worker. A read-only workspace in a prepared pool never starts a separate Vite process. Its first mutation needs a private worker. See [prepared previews and the mount contract](cli.md#prepared-previews).

## Coverage limits

- TodoMVC showed the page. Editing the HTML template did not update the text in the open Webpack session. SvelteKit RealWorld also rendered but did not show the changed label in time.
- Memos displayed an offline state without its backend. TakeNote and Remix Indie Stack did not start usable servers. Taxonomy failed to build and its Next process exited.
- Excalidraw imports a transform from outside the selected app and has a workspace-level lockfile. The Vite snapshot could not load the parent script. Elk lacked a generated translation file and its Cloudflare storage configuration. Solid Docs hit a build timeout and failed to load an external workspace path in development.
- Commerce displayed the page, then reported a backend error on the first edit. Make Real showed part of its UI but raised an image decoding exception. Neither passes the full check.
- IT-Tools built successfully in 216.8 s after support for emitted binary assets was added. The live dev page missed the text deadline. A prepared page appeared in 2.57 s, but its switch to live editing missed the edit deadline.
- Uptime Kuma built and prepared after support for `@` in output names. Its router ignores the Vite base path and showed a 404 under `/site/`. The app name also occurs on the error page, so the check explicitly rejects it.

The framework command mode preserves the framework's own URL and routing. Reveal.js and Bulletproof React needed that path. It supports direct source editing and project builds. It does not provide Livepage's browser connection, edit API or prepared pool. The current implementation is not a drop-in replacement for arbitrary web repositories.

## Measurement details

- Apple M1, 16 GB, macOS 26.5.1, external T7 disk, Chrome 159.0.8154.113, Rust 1.97.1, Node 24.22.2, Node 26.2.0 for Uptime Kuma. Three worker threads requested. The machine also ran other jobs. Full trials, targeted retries and compilation overlapped. Use the times as observations on this host. Small differences can reflect contention.
- Each row uses a verified tree, the selected subapp and its installed dependencies. The build and preview run in separate disposable directories. Checkout, install and directory setup time are excluded. Existing OS and dependency caches can be warm. Each stage shows the latest measured attempt after fixes. Time limits increased for slow projects from 120 to 240 seconds for builds and from 12 to 60 seconds for the initial text check. A stage timeout is a failure. A dash means no successful timing or no applicable mode. A failed preview can still have a process sample.
- `ready_ms` starts at CLI spawn. `visible_ms` ends when the expected page is visible in an already launched Chrome. `with_chrome_ms` also includes a fresh Chrome launch, driver connection, new tab and request setup. `reload_ms` times a second navigation. `edit1_ms` includes the first direct write and any switch to a live server. `edit_p95_ms` is the nearest rank over five successful writes, so it is the maximum. These are rendered text checks, not a measurement of the display panel or a screenshot comparison.
- `prepare_ms` is a separate CLI invocation. The `prepared_` columns measure a new local preview after preparation. The `workspace_` times start at a workspace request on an existing template server with Chrome open. Ten distinct workspaces use one tab, ten distinct loopback origins and no per-workspace source copies. Creation ends at the API reply. DOM time includes navigation to DOMContentLoaded. Visible time includes the content check. Workspace p95 is the slowest of ten. The pool memory sample includes all ten resident workspaces.
- `cpu_ms` is cumulative CPU time for Livepage, Chrome and their children through sampling. It includes browser startup, rendering and edits. `total_MiB` sums both process trees' physical footprint using macOS `proc_pid_rusage`. The sample follows the last edit or the last navigation. Failures can show an earlier or failure-time sample. These values exclude the benchmark driver and install processes. They are not peak memory, a CPU percentage, or a Kubernetes memory limit.
- The main trials use Playwright interception with browser HTTP caching disabled. Third-party requests are blocked. Fixed responses cover GitHub repository metadata, the React and Angular RealWorld article and tag endpoints, Preact's repository list, the Bulletproof React session endpoint, and Vue's jobs and sponsor feeds. Bulletproof React gets the public URL `/api`. No production credentials were used. This limits the checks to frontend behavior. Framework processes can still depend on external services.

## Dependencies

Two static examples have no packages. All 28 manifests with dependencies had their direct packages available at the end of installation. The source trees remain unchanged. npm, Yarn, pnpm and Bun were used according to the available lockfiles and runtime requirements. The install trees include three existing installs. Legacy npm projects needed legacy peer resolution. Some installs used Bun and skipped lifecycle scripts. This was not a frozen installation for every project.

Angular required the `assets` directory from its `realworld-apps/realworld` submodule at `4248dbe042138a357578c15a655a38c12abba353` under `$DEPS/gothinkster/angular-realworld-example-app/realworld`. The TanStack example used its workspace builds for query core, devtools and React bindings. The SvelteKit install copy needed a duplicate `devalue@5.8.1` lockfile entry removed. SvelteKit and Commerce needed the installed directory inside the disposable workspace. The runner links the other dependency trees. Simon Willison's Tools check selects `word-counter.html` alone.

## Rust dependency bundler experiment

The [standalone probe](../bench/rolldown/) uses [Rolldown's Rust API](https://rolldown.rs/apis/rust-crates). It pins Rolldown 1.2.19 and a compatible resolver. Seven fresh-process runs alternated order with esbuild. Both had two worker threads and bundled the same production React, JSX runtime and React DOM client from the pinned follow-card sample. Both outputs loaded in Node and exposed the expected React version and functions.

| Tool | Median including process start | Minified bytes |
| --- | ---: | ---: |
| Rolldown Rust | 115.43 ms | 141,662 |
| esbuild | 49.68 ms | 143,212 |

Keep esbuild on this path. This small trial does not compare incremental builds, other dependency graphs or current Vite releases. The probe adds no dependencies to the shipping service.

To repeat, build with `cargo build --release --manifest-path bench/rolldown/Cargo.toml`. Copy `vendor-input.js` into a disposable copy of the installed sample. Run `lp-rd-probe` there. Compare with `esbuild vendor-input.js --minify --bundle --format=iife --platform=browser '--define:process.env.NODE_ENV="production"' --outfile=es.js`. Set `RAYON_NUM_THREADS=2` and `GOMAXPROCS=2`. Time each command through process exit.

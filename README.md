# livepage-rs

Edit a React, Vue, DOM or HTML page as a stream of source changes. Completed agent edits save automatically. Incomplete drafts stay in memory. Use the same Rust module graph to preview it, export a saved revision, or run the editor entirely in a browser.

Use ordinary file writes in a checkout. Agents need three operations.

| CLI | MCP | HTTP | Result |
| --- | --- | --- | --- |
| `livepage preview [CSS]` | `preview` | POST `/v2/preview` | URL, revision and errors. Add a selector for DOM details or request a screenshot |
| `livepage lint [FILE]` | `lint` | POST `/v2/lint` | Project diagnostics with rule filters |
| `livepage build` | `build` | POST `/v2/build` | Local files from the CLI. Pinned review and download links from the API |

Run `livepage dev` to start watching and warming a project. Use `dev -d` for background work and `stop` to release a project. The two integration commands are `serve` and `mcp`. **v2 removes the old commands and control routes.** See the [migration guide](docs/migration.md).

**Use trusted code only.** This runs the app in its own top-level page. It provides no execution isolation. Use a separate origin and an isolated process or VM for untrusted projects. Dependency resolution and Tailwind configuration run local code. The editor needs dynamic JavaScript evaluation. Browser exports include source files.

See the [complete API, CLI and framework reference](docs/reference.md) for supported builds, previews and visual edits. See [large checkouts and FULL sync](docs/scale.md) for build, preview, memory and recovery results.

See [web preview and release checks](docs/web-preview.md) for engine selection, local Vite hot updates, task pages, source archives and the 1,000-workspace results.

## Two browser workflows

Use `livepage preview h1 --sandbox` to inspect the app independently of user tabs. On Unix, `serve` and `dev` start one shared Chrome in parallel with project setup. A template pool runs the first workspace’s app during warmup. Nearby checks reuse the same page in a workspace. Check `inspectorReady` in `preview --json` for readiness. Set `LIVEPAGE_BROWSER_WARM=0` to start Chrome on demand. See [inspection times and pod budgets](docs/sandbox.md).

Use `livepage preview --connect` to invite a user's Chrome tab. Read `livepage preview --json` for browser details and recent errors. Inspect one tab with `livepage preview h1 --viewer ID`. The user can disconnect at any time. For remote sandboxes, [configure the public preview origin](docs/api.md#across-the-sandbox-boundary). See the [browser measurements](docs/browser.md).

## Try it

Use stable Rust with edition 2024 support, SQLite development libraries, Node 22.12 or later and npm. Run these commands from the checkout. The native binary locates its JS tools in the checkout where it was built.

```sh
npm ci
cargo build --release
bin="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)/livepage"
"$bin" dev examples/react
```

Open the printed URL. Edit a file and the preview updates. Try `examples/vue` or `examples/dom` in the same way. For an existing project, install dependencies in that project first. The native compiler reads public `VITE_*` variables from the launching environment. It does not load dotenv files. Preview and export expose these values to the page.

To keep the terminal free, start a background process with one or more folders. Each gets its own loopback URL. An empty folder waits for its first entry.

```sh
mkdir -p demo
"$bin" dev -d examples/vue demo
printf '%s\n' '<h1>Welcome</h1>' > demo/index.html
"$bin" -C demo preview h1 --expect Welcome
"$bin" -C demo preview --screenshot home.png
"$bin" -C demo build --zip site.zip
"$bin" stop demo
"$bin" stop examples/vue
```

See [CLI examples, preview timings and Vite support](docs/cli.md) and [file editing and page inspection](docs/inspection.md).

## Start from an existing React or Vue template

Install the template dependencies from its lockfile. Warm the same entry you will serve or build. For example, run these commands on a React app.

```sh
"$bin" serve /path/to/starter --entry src/main.tsx --prepare --json
"$bin" serve /path/to/starter --entry src/main.tsx
```

Use the Vue component path, such as `src/App.vue`, for a Vue starter. The first successful `dev`, `serve` or `build` also warms the cache. Run `serve --prepare --json` again to see the reuse counts. A React template with 200 components, an entry and a stylesheet can report

```json
{"compiled":0,"reused":202,"vendor":"hit","tailwind":"hit"}
```

Use `serve --template` below to share one template across workspaces. For a separate standalone installation, include the hidden `.livepage-cache/` directory in the trusted template archive. A normal Git clone omits it. Keep the same relative source paths, tool versions, dependency manifests and lockfile. The cache contains executable project and dependency code. Keep it private to the project. Do not accept snapshots from untrusted sources.

- Each entry has one snapshot of its reachable modules. Native disk builds and warmup read the entry and follow its imports. They check file contents and resolve imports again. Unrelated source files stay on disk. HTML and editable sessions still scan their source tree. Changed files compile individually. New imports load on demand. Counts include stylesheets.
- Reuse of the npm bundle requires the same imported symbols and a frozen install. Without a lockfile, only source transforms persist. After editing installed packages or linked dependencies outside the lockfile, delete `.livepage-cache/` and restart.
- A prepared template includes CSS and a rule index from the installed Tailwind 3 compiler. JSX text edits reuse CSS. Common utilities and supported pixel lengths can update in Rust. Other changes use Tailwind. See [what the cache covers](docs/inspection.md#prepare-the-template).
- The cache stores the initial disk revision. The server saves completed edits separately. A restart checks saved files. A failed compile leaves the previous snapshot intact. On a missing or damaged snapshot the next successful build replaces it atomically. Normal previews and builds can run without a writable cache. Explicit `serve --prepare` reports write errors. Snapshots are limited to 32 MiB per entry.

## Share a template across agent workspaces

Start `livepage serve /path/to/starter --template --entry src/main.tsx`. Read the first JSON line privately. Use its `url` and `token` as `ADMIN_URL` and `ADMIN_TOKEN`. Create an independent workspace for each agent.

```sh
curl -fsS -H "Authorization: Bearer $ADMIN_TOKEN" \
  -H 'Content-Type: application/json' -d '{"id":"demo","files":["src/pages/Home.tsx"]}' \
  "${ADMIN_URL}v2/workspaces"
```

Use the returned `directory` for direct edits and `previewUrl` to view the result. Omit `files` if the client needs no disk copy. The workspace has its own `url` and credentials. Give a client only the credential it needs. Close the workspace with the pool credential.

```sh
curl -fsS -X DELETE -H "Authorization: Bearer $ADMIN_TOKEN" "${ADMIN_URL}v2/workspaces/demo"
```

Use the same ID to reopen saved content with fresh credentials. An already open ID returns 409.

The default database is in `.livepage-workspaces` beside the template directory. Set `LIVEPAGE_STORE` to a writable directory if the parent is also read-only. Keep the path, entry and template source fixed to reopen the same history. Changes to the template source select a different database. See [workspace storage and recovery](docs/workspaces.md).

- The pool reads sources and validates the snapshot once at startup. It builds missing output once in memory. It never writes the cache. Each new workspace starts at revision zero and shares the initial sources, compiled modules, npm bundle, CSS and first preview frame. Edits and deletions stay in that workspace. New imports can compile additional files.
- Each pool uses one embedded SQLite database with WAL and FULL synchronization. See [why SQLite](docs/workspaces.md#why-sqlite).
- By default a workspace needs no private directory. Supply `files` at creation or use `PUT /v2/editor/files` to edit selected files directly. One watcher serves all these directories. All workspaces share the same public `VITE_*` values and one on-demand Node helper. Restart the pool to change the template. Restarting drops unsaved drafts.
- Startup checks the Tailwind config, lockfile, source and stylesheet inputs. This applies to pools, local previews and exports. If the config reads other files or environment values, run `serve ROOT --entry ENTRY --prepare --refresh` when they change. Restart the server after refreshing.
- Each workspace uses a loopback port so browser routes can start at `/`. Allow enough file descriptors for one listener per workspace plus live connections. The preview URL and assets are readable by local clients. Tokens protect administration and agent operations. Use one trust boundary per pool.

## Preview and download

Open `previewUrl` from `serve` or the workspace creation response. The same page shows the mounted revision and a **Download ZIP** link. The plain `url` omits these controls. Share only the preview URL with viewers on the same machine. It grants read access to builds in this workspace. Keep the edit token and administrator credentials private.

The default component ZIP contains `index.html`, `app.js`, `vendor.js`, `style.css` and supported public assets. Extract it and open `index.html`, or serve the directory at the site root. Apps with client routes or network services may require an HTTP host. The download link targets one revision. A build or download pins the bytes for that revision. Links remain usable during the session after later edits. An invalid or incomplete draft cannot produce a release. A compile error keeps the last working page on screen.

## Agents and browsers

See [Claude Code and Codex setup](docs/agents.md#claude-code-and-codex). Run `livepage mcp` in a project with an active dev session. For a private service, set `LIVEPAGE_URL` to the workspace `url` and `LIVEPAGE_TOKEN` to `agentToken`. Keep these values on the control process. Use `sourceToken` and `mcp --source` only when the client needs remote `read` and `edit`. Those tools support exact replacements in existing files. Use your normal file tools to create files.

1. Write a file. Call `preview` with `{"selector":"h1","expect":"Welcome"}` to wait for visible text. For an exact disk write, include `after` with its `path` and `sha256`. An empty request reads status without starting a browser.
2. Run `lint` with `{"ignore":["TS6133"]}` to omit a known rule from the report.
3. Call `build`. Keep the returned `id`. Send it as `since` on the next build to get changed and removed paths. Request `manifest:true` for hashes and sizes. Use `downloadUrl` to fetch the ZIP.

The host can [connect a user's Chrome tab](docs/api.md#connect-the-users-chrome-tab) with `livepage preview --connect`. A selector reads that tab when selected. Screenshots capture the sandbox page. [The owner API](docs/api.md#editor) supports visual edits, temporary drafts, undo and review comments.

## Browser-only editing

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.126 --locked
npm run wasm
"$bin" build examples/react --target browser --entry App.tsx --outDir "$PWD/dist/editor"
python3 -m http.server 8080 --bind 127.0.0.1 --directory dist/editor
```

Open the local site, then use the page's JavaScript API. The browser needs only static HTTP hosting for the initial resources. The tests take the browser offline after the first edit.

```js
await window.livepage.ready;
const {revision} = window.livepage.state();
await window.livepage.edit({
  base: revision,
  changes: {'App.tsx': 'export default () => <h1>Hello</h1>'}
});
```

The browser uses the npm exports and Tailwind stylesheet prepared at export time. Run a new export for additional dependencies or new Tailwind utilities. Plain CSS and inline Vue styles can change in the browser. Successful complete edits persist as a private overlay in local storage for this origin, page path and export version. Await `window.livepage.ready` before issuing edits. Use `window.livepage.patch()` to retrieve pending changes. Browser quotas apply.

## How it works

Rust parses TypeScript and JSX with SWC. It caches transformed modules, follows relative imports and `@/` under `src`, and sends only changed modules and links. Slow viewers receive the latest complete snapshot after acknowledging the previous update. Native React and Vue previews mount in one document. HTML sites use a frame for navigation and script reloads. A module that exports a single named React function can preserve hook state across JSX text edits. Structural edits remount the app and can reset state.

Run `npm ci` before the release build to embed the Vue single-file component compiler. Rust runs it with QuickJS on demand. The compiler is released after 1.5 seconds of inactivity. Node handles npm bundles with esbuild, Tailwind 3 CSS and the fallback Vue compiler when the embedded version is unavailable. Changes to the npm export set rebuild the bundle and reload viewers. The standalone editor starts with the native build's import map so it can skip parsing unchanged modules.

Supported entries include a default React component, a React 18 entry that calls `createRoot(...).render(...)`, a default Vue 3 component with an inline template and plain styles, and a default DOM function that receives the root element. DOM functions can return a cleanup function.

The native compiler expects static imports and a single entry. For a fixed production build use `livepage build --web`. See [build modes and SDK commands](docs/cli.md#production-web-builds). For a configured Vite app use `index.html` with a typed module script, or the explicit Vite build mode. Prerendering needs a default React or Vue component that can run on the server. Use `lint` to run the installed type checker on demand. Install dependencies and deploy separately. Module-level effects and asynchronous browser failures cannot be rolled back. Restart after changing dependencies or configuration.

## Checks

See [agent benchmarks and reproduction steps](docs/agents.md) for the CLI, MCP and Chrome measurements.

```sh
cargo test
cargo clippy --all-targets --all-features -- -D warnings
cargo build --release
npm run wasm
npm test
```

The browser tests need Google Chrome. The benchmark needs a disposable project copy with a unique visible heading in the selected module. It writes to that module in watch mode. Run a server and pass its PID. Set TOKEN in agent mode.

```sh
node scripts/bench.mjs watch "$URL" "$PID" "$PROJECT" src/pages/Home.tsx 'Page title' 40
```

Use `agent` for HTTP edits or `browser` for in-page edits. The harness starts fresh Chrome, blocks non-loopback HTTP requests and reports edit-to-DOM and two-animation-frame p50 and p95 times. It samples server and browser process trees. RSS can count shared pages many times. On macOS the harness also reads physical footprint via Python 3. Samples are snapshots, so they can miss short-lived helper processes.

To benchmark a pool, use Node 24 and Chrome. Choose a module with a unique, literal heading in its JSX. The harness saves one private heading per workspace and then streams an unfinished draft. It leaves the template and cache untouched.

```sh
"$bin" serve /path/to/starter --entry src/main.tsx --prepare --json
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs /path/to/starter src/main.tsx src/pages/Home.tsx 'Page title' 1000
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs /path/to/starter src/main.tsx src/pages/Home.tsx 'Page title' 1000 --files
LIVEPAGE_BROWSER=shell node scripts/bench-pool.mjs /path/to/starter src/main.tsx src/pages/Home.tsx 'Page title' 1000
```

The JSON report separates process startup, workspace creation, HTTP verification, initial frame delivery and edit-to-patch latency. `saveAndVerifyCpu` and `draftCpu` report elapsed milliseconds and CPU milliseconds for the service, browser and test driver. The driver uses 16 concurrent requests, keeps all workspaces live and checks a distinct edit in each. Each protocol client reads and acknowledges frames. One browser tab checks the initial heading and its edit. The tab timings start at navigation. Two animation frames approximate paint. A missing frame measurement is `null`. For each memory pair the first value covers the service tree and the second covers the browser. The `--files` run writes one private file per workspace. Driver memory is separate. Repeat with an unprepared template to measure a cache miss.

### Measurements with 1,000 workspaces

See [the v2 shared workspace test](docs/agents.md#v2-shared-workspaces), the [earlier CPU and physical memory measurements](docs/inspection.md#v1-cpu-and-memory-with-1000-workspaces), [empty-folder startup](docs/cli.md#fresh-chrome-and-an-empty-folder) and [earlier Tailwind measurements](docs/inspection.md#benchmark).

#### Earlier cache comparison at `c8b5691`

Each workspace received a unique heading edit and a streaming draft. After a restart, all saved edits matched the expected source and all drafts were gone. The results below are medians of three release runs per condition on an Apple M1 with 16 GiB, macOS 26.5.1, Node 24 and Chrome 159. The React 18 app used a custom Tailwind 3 configuration and 40 reachable modules. A cache miss built the shared template once in memory.

| Measurement | Prepared | Missing snapshot |
| --- | ---: | ---: |
| Process launch to pool ready | 84.4 ms | 1,726.9 ms |
| Launch to 1,000 workspace URLs | 248.4 ms | 1,973.3 ms |
| Launch through all 1,000 HTTP state checks | 532.2 ms | 2,377.9 ms |
| Service tree just after state checks | 13.0 MiB | 247.7 MiB |
| Service after helpers exit | 13.0 MiB | 14.1 MiB |
| Service with 1,000 protocol clients and one open tab | 15.6 MiB | 17.8 MiB |
| Service after 1,000 saved edits | 70.9 MiB | 71.9 MiB |
| Service with 1,000 open drafts | 83.2 MiB | 84.5 MiB |
| Restart to 1,000 saved workspaces open | 661.1 ms | 2,623.7 ms |

With the prepared template, a completed edit reached its protocol client after saving in 18.09 ms at p50 and 27.30 ms at p95. Streaming draft times were 12.32 and 20.20 ms. After saves the service and one Chrome tab together used 264.0 MiB of physical memory. Including the Node load driver raised the total to 646.7 MiB. See [persistence, memory and test conditions](docs/workspaces.md#benchmark).

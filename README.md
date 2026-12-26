# livepage-rs

Edit a React, Vue, DOM or HTML page as a stream of source changes. Completed agent edits save automatically. Incomplete drafts stay in memory. Use the same Rust module graph to preview it, export a saved revision, or run the editor entirely in a browser.

| Mode | Where edits compile | Output |
| --- | --- | --- |
| `warm` | Local Rust process | Prepare a reusable snapshot for one template entry |
| `dev`, `daemon` | One Rust process | Live URLs for one or more folders, automatic preparation and file watching |
| `preview` | Rust | Current URL or a local server for built files |
| `lint` | Project lint and type tools | Short findings or JSON with source lines and rule filters |
| `pool` | Shared Rust process | Independent agent workspaces on one read-only template |
| `serve` | Local Rust process | File watcher, agent HTTP API and one WebSocket per viewer |
| `browser` | Rust compiled to WebAssembly | Static folder with an in-page editor API. The compiler loads on the first edit |
| `build` | Local Rust process | Static site without the editor, WebAssembly or a live connection |

**Use trusted code only.** This runs the app in its own top-level page. It provides no execution isolation. Use a separate origin and an isolated process or VM for untrusted projects. Dependency resolution and Tailwind configuration run local code. The editor needs dynamic JavaScript evaluation. Browser exports include source files.

See the [complete API, CLI and framework reference](docs/reference.md) for supported builds, previews and visual edits. See [large checkouts and FULL sync](docs/scale.md) for build, preview, memory and recovery results.

## Attach a browser

Use [the v1 control API](docs/api.md) inside the sandbox. Run `livepage serve ROOT` for an API workspace with automatic entry detection, including an empty folder. For local CLI work, run `livepage daemon .` then `livepage pair --json`. A one-use link connects a Chrome tab to the workspace. Select that tab with `livepage page '{"viewer":"ID","selector":"h1"}'`. The user can disconnect at any time. See [routing a sandbox preview](docs/api.md#across-the-sandbox-boundary) for the HTTPS proxy settings.

## Try it

Use stable Rust with edition 2024 support, SQLite development libraries, Node 22 or later and npm. Run these commands from the checkout. The native binary locates its JS tools in the checkout where it was built.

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
"$bin" daemon examples/vue demo
printf '%s\n' '<h1>Welcome</h1>' | "$bin" -C demo edit index.html
"$bin" -C demo page h1
"$bin" -C demo screenshot home.png
"$bin" -C demo build --zip site.zip
"$bin" stop demo
"$bin" stop examples/vue
```

See [CLI examples, preview timings and Vite support](docs/cli.md) and [file editing and page inspection](docs/inspection.md).

## Start from an existing React or Vue template

Install the template dependencies from its lockfile. Warm the same entry you will serve or build. For example, run these commands on a React app.

```sh
"$bin" warm /path/to/starter src/main.tsx
"$bin" serve /path/to/starter src/main.tsx
```

Use the Vue component path, such as `src/App.vue`, for a Vue starter. The first successful `serve`, `build` or `browser` also warms the cache. Run `warm` again to see the reuse counts. A React template with 200 components, an entry and a stylesheet can report

```json
{"compiled":0,"reused":202,"vendor":"hit","tailwind":"hit"}
```

Use `pool` below to share one template across workspaces. For a separate standalone installation, include the hidden `.livepage-cache/` directory in the trusted template archive. A normal Git clone omits it. Keep the same relative source paths, tool versions, dependency manifests and lockfile. The cache contains executable project and dependency code. Keep it private to the project. Do not accept snapshots from untrusted sources.

- Each entry has one snapshot of its reachable modules. Native disk builds and warmup read the entry and follow its imports. They check file contents and resolve imports again. Unrelated source files stay on disk. HTML and editable sessions still scan their source tree. Changed files compile individually. New imports load on demand. Counts include stylesheets.
- Reuse of the npm bundle requires the same imported symbols and a frozen install. Without a lockfile, only source transforms persist. After editing installed packages or linked dependencies outside the lockfile, delete `.livepage-cache/` and restart.
- A prepared template includes CSS and a rule index from the installed Tailwind 3 compiler. JSX text edits reuse CSS. Common utilities and supported pixel lengths can update in Rust. Other changes use Tailwind. See [what the cache covers](docs/inspection.md#prepare-the-template).
- The cache stores the initial disk revision. The server saves completed edits separately. A restart checks saved files. A failed compile leaves the previous snapshot intact. On a missing or damaged snapshot the next successful build replaces it atomically. Normal previews and builds can run without a writable cache. Explicit `warm` reports write errors. Snapshots are limited to 32 MiB per entry.

## Share a template across agent workspaces

Use one trusted, immutable directory with installed dependencies. Run `warm` once while the directory is writable. You can then mount it read-only. Start one pool for each template version and entry.

```sh
"$bin" warm /path/to/starter src/main.tsx
"$bin" pool /path/to/starter src/main.tsx
```

The pool prints an administrator URL and token. Use them to create workspaces. Each response contains an `id`, a plain `url`, a `previewUrl` with controls and a separate agent `token`. The examples use jq.

```sh
workspace=$(curl -fsS -X POST -H "Authorization: Bearer $ADMIN_TOKEN" "${ADMIN_URL}workspaces")
URL=$(echo "$workspace" | jq -r .url)
TOKEN=$(echo "$workspace" | jq -r .token)
ID=$(echo "$workspace" | jq -r .id)
curl -fsS -H "Authorization: Bearer $TOKEN" "${URL}state"
```

Open the workspace URL to preview it. Use its token for the agent API below. The following request closes the listener and viewers. It drops unfinished drafts and retains saved checkpoints.

```sh
curl -fsS -X DELETE -H "Authorization: Bearer $ADMIN_TOKEN" "${ADMIN_URL}workspaces/$ID"
```

Reopen the same workspace after closing it or restarting the pool. Supply the previous ID to the new administrator URL. This returns new credentials and URLs. A new name creates a workspace. An ID already open in the same pool returns 409.

```sh
curl -fsS -X POST -H "Authorization: Bearer $ADMIN_TOKEN" \
  -d "$(jq -nc --arg id "$ID" '{id:$id}')" "${ADMIN_URL}workspaces"
```

The default database is in `.livepage-workspaces` beside the template directory. Set `LIVEPAGE_STORE` to a writable directory if the parent is also read-only. Keep the path, entry and template source fixed to reopen the same history. Changes to the template source select a different database. See [workspace storage and recovery](docs/workspaces.md).

- The pool reads sources and validates the snapshot once at startup. It builds missing output once in memory. It never writes the cache. Each new workspace starts at revision zero and shares the initial sources, compiled modules, npm bundle, CSS and first preview frame. Edits and deletions stay in that workspace. New imports can compile additional files.
- Each pool uses one embedded SQLite database with WAL and FULL synchronization. See [why SQLite](docs/workspaces.md#why-sqlite).
- By default a workspace needs no private directory. Supply `files` at creation or call the `files` tool to edit selected files directly. One watcher serves all these directories. All workspaces share the same public `VITE_*` values and one on-demand Node helper. Restart the pool to change the template. Restarting drops unsaved drafts.
- Startup checks the Tailwind config, lockfile, source and stylesheet inputs. This applies to pools, local previews and exports. If the config reads other files or environment values, run `warm ROOT ENTRY --refresh` when they change. Restart the server after refreshing.
- Each workspace uses a loopback port so browser routes can start at `/`. Allow enough file descriptors for one listener per workspace plus live connections. The preview URL and assets are readable by local clients. Tokens protect administration and agent operations. Use one trust boundary per pool.

## Preview and download

Open `previewUrl` from `serve` or the workspace creation response. The same page shows the mounted revision and a **Download ZIP** link. The plain `url` omits these controls. Share only the preview URL with viewers on the same machine. It grants read access to builds in this workspace. Keep the edit token and administrator credentials private.

The default component ZIP contains `index.html`, `app.js`, `vendor.js`, `style.css` and supported public assets. Extract it and open `index.html`, or serve the directory at the site root. Apps with client routes or network services may require an HTTP host. The download link targets one revision. A build or download pins the bytes for that revision. Links remain usable during the session after later edits. An invalid or incomplete draft cannot produce a release. A compile error keeps the last working page on screen.

## CLI and MCP

Use a project running under `dev` or `daemon`. Run commands from that folder or select it with `-C`. For `serve` or a pool workspace, export its `url` as `LIVEPAGE_URL` and `token` as `LIVEPAGE_TOKEN`. Only IPv4 loopback URLs are accepted. The commands below assume a fresh copy of the React example.

```sh
livepage state
livepage edit App.tsx 'React preview' Hello
livepage preview '{"waitMs":2000}' --json
livepage build --outDir dist
```

Use `--json` for complete results. Tools that take JSON also accept `-` for standard input. Start `livepage mcp` from the same folder or use the same workspace environment. With Claude Code, a temporary session can use the absolute path to the binary.

```sh
claude --strict-mcp-config --mcp-config '{"mcpServers":{"livepage":{"command":"/absolute/path/to/livepage","args":["mcp"]}}}'
```

See [editing, review and browser checks](docs/workspaces.md) for complete examples. Each MCP server operates on one workspace. Use local file tools and Git for a checkout. MCP and HTTP retain `inspect`, `files` and `diff` to read drafts, expose pool files and compare pending changes without a checkout. Use `check` for lint and `screenshot` for an image. The MCP client can use the workspace credentials without project files.

| Tool | HTTP endpoint | Result |
| --- | --- | --- |
| `state` | `GET /state` | Draft and saved revisions, last receipt, error and viewer count |
| `files` | `POST /files` | Request selected source files in a writable directory for a local editor. |
| `check` | `POST /check` | Check a saved revision using the project rule files. Return errors, warnings and tool failures. |
| `page` | `POST /page` | Read rendered text, controls, bounds, styles and runtime errors. Reuse a viewer or start a temporary browser. |
| `screenshot` | `POST /page` with `screenshot: true` | Fresh Chrome capture. CLI writes a PNG. MCP returns an image. |
| `build --zip` | `POST /bundle` | ZIP of the current saved revision. Accepts `baseUrl` and `vite`. |
| `inspect` | `POST /inspect` | Entry, sources and npm packages. With `path`, returns the draft text, full SHA-256 and resolved local imports. Pass `next` back as `offset` for another 16,000 characters. Imports describe `compiledRevision`. |
| `edit` | `POST /edit` | Use [exact source edits](docs/api.md#exact-source-edits) with `path`, `old`, `new` and optional `if_sha256`. Use `base` for streaming or visual edits. |
| `preview` | `POST /preview` | Local URL, mounted heading, error and readiness. Optional `waitMs` waits up to 5 seconds for a browser receipt. A client must open the URL. |
| `build` | `POST /release` | Revision, preview and download URLs, file sizes, BLAKE3 hashes and changed names. A browser is optional. |
| `locate` | `POST /locate` | Resolve a source path, element tag and index into a precise target. |
| `verify` | `POST /verify` | Read, select or click an element in a connected preview. |
| `diff` | `POST /diff` | Compare pending source with the saved checkpoint. |
| `save` | `POST /save` | Persist an explicit draft after successful compilation. |
| `restore` | `POST /restore` | Discard a draft or restore a checkpoint. |
| `source` | `POST /source` | Read editable sources at a saved revision. An authenticated `GET /source.zip` downloads them. |
| `comments` | `POST /comments` | Read or add feedback at a pinned revision. |

### Incremental output

Builds use the current compiled graph and reuse the release for repeated requests at the same revision. Workspaces share the initial release. ZIPs are generated on demand. The default build emits one `app.js`. Set `mode` to `chunks` for individual modules, `static` for populated HTML with no app script, `hydrate` for interactive prerendering or `vite` to use the installed project bundler.

Keep the hashes of the files you actually have. Pass them as `known` to the build tool to see changed names. To fetch just the changed contents use `POST /build`. For example, after saving the first build and making another edit, set `BASE` to the new revision. This example uses jq.

```sh
known=$(jq -c '.files | map_values(.hash)' previous-release.json)
body=$(jq -nc --argjson base "$BASE" --argjson known "$known" '{base:$base,known:$known}')
curl -fsS -H "Authorization: Bearer $LIVEPAGE_TOKEN" -H 'Content-Type: application/json' \
  -d "$body" "${LIVEPAGE_URL}build"
```

The response maps changed filenames to their full contents. Identical files produce no entries. Omit `known` to fetch all files. The user-facing ZIP always contains all files.

## Agent API

For new integrations use [v1](docs/api.md). The following unversioned routes serve earlier Livepage clients. In v1, `POST /v1/build` returns the manifest and download link. `POST /v1/bundle` returns a ZIP.

Use the workspace URL and token returned by the pool, or the pair printed by `serve`. Each request uses an Authorization header of the form `Bearer TOKEN`. The URL ends in a slash.

```sh
curl -H "Authorization: Bearer $TOKEN" "${URL}state"
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"base":0,"changes":{"App.tsx":"export default () => <main>"}}' "${URL}edit"
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"base":1,"changes":{"App.tsx":{"append":"Hello","tail":"</main>"}}}' "${URL}edit"
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"base":2,"changes":{"App.tsx":{"append":" world</main>"}}}' "${URL}edit"
curl -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"base":3}' "${URL}build" > release.json
```

- `GET /state` returns the draft revision, last saved checkpoint (`savedRevision`), last successful viewer receipt (`displayed`), active client count and latest error. A receipt means a synchronous mount completed. It does not measure display hardware or later network activity.
- `POST /edit` accepts a batch of replacements, deletions (`null`) or appends. The temporary `tail` completes unfinished syntax for a preview. The next append discards the old tail. A conflict returns HTTP 409 without changing the draft. A syntax error advances the draft and leaves the prior page visible. Inspect `error` and use the returned revision for the next edit.
- `POST /build` returns a JSON map of static files for the requested revision. It rejects stale revisions, syntax errors and unfinished tails. It does not wait for a viewer or check runtime behavior. Check the viewer receipt first if you need visual confirmation.
- Completed edits update disk in `serve` and a private overlay in `pool`. Set `draft:true` to defer a valid intermediate edit. Use a temporary tail while streaming incomplete syntax. The CLI build reads disk. The limit is 4,096 files and 4 MiB of source per editable snapshot or active native build graph. Send one batch per revision and await the response.

## Browser-only editing

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.126 --locked
npm run wasm
"$bin" browser examples/react App.tsx dist/editor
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

The native compiler expects static imports and a single entry. For a fixed production build use `livepage build --web`. See [build modes and SDK commands](docs/cli.md#production-web-builds). For a configured Vite app use `index.html` with a typed module script, or the explicit Vite build mode. Prerendering needs a default React or Vue component that can run on the server. Use `check` to run the installed type checker on demand. Install dependencies and deploy separately. Module-level effects and asynchronous browser failures cannot be rolled back. Restart after changing dependencies or configuration.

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
"$bin" warm /path/to/starter src/main.tsx
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs /path/to/starter src/main.tsx src/pages/Home.tsx 'Page title' 1000
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs /path/to/starter src/main.tsx src/pages/Home.tsx 'Page title' 1000 --files
LIVEPAGE_BROWSER=shell node scripts/bench-pool.mjs /path/to/starter src/main.tsx src/pages/Home.tsx 'Page title' 1000
```

The JSON report separates process startup, workspace creation, HTTP verification, initial frame delivery and edit-to-patch latency. `saveAndVerifyCpu` and `draftCpu` report elapsed milliseconds and CPU milliseconds for the service, browser and test driver. The driver uses 16 concurrent requests, keeps all workspaces live and checks a distinct edit in each. Each protocol client reads and acknowledges frames. One browser tab checks the initial heading and its edit. The tab timings start at navigation. Two animation frames approximate paint. A missing frame measurement is `null`. For each memory pair the first value covers the service tree and the second covers the browser. The `--files` run writes one private file per workspace. Driver memory is separate. Repeat with an unprepared template to measure a cache miss.

### Measurements with 1,000 workspaces

See the [CPU and physical memory measurements](docs/inspection.md#v1-cpu-and-memory-with-1000-workspaces), [empty-folder startup](docs/cli.md#fresh-chrome-and-an-empty-folder) and [earlier Tailwind measurements](docs/inspection.md#benchmark).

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

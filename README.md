# livepage-rs

Edit a React, Vue or DOM page as a stream of source changes. Use the same Rust module graph to preview it, export the current draft, or run the editor entirely in a browser.

| Mode | Where edits compile | Output |
| --- | --- | --- |
| `warm` | Local Rust process | Prepare a reusable snapshot for one template entry |
| `serve` | Local Rust process | File watcher, agent HTTP API and one WebSocket per viewer |
| `browser` | Rust compiled to WebAssembly | Static folder with an in-page editor API. The compiler loads on the first edit |
| `build` | Local Rust process | Static site without the editor, WebAssembly or a live connection |

**Use trusted code only.** This runs the app in its own top-level page. It provides no execution isolation. Use a separate origin and an isolated process or VM for untrusted projects. Dependency resolution and Tailwind configuration run local code. The editor needs dynamic JavaScript evaluation. Browser exports include source files.

## Try it

Use stable Rust with edition 2024 support, Node 22 or later and npm. Run these commands from the checkout. The native binary locates its JS tools in the checkout where it was built.

```sh
npm ci
cargo build --release
bin="${CARGO_TARGET_DIR:-target}/release/livepage"
"$bin" serve examples/react App.tsx
```

Open the loopback URL printed on stdout. Keep the bearer token private. Edit the file or send an edit to the API. For Vue use `examples/vue App.vue`. For a plain DOM example use `examples/dom main.ts`.

For an existing project install its dependencies in that project, then run the binary with the project directory and its relative entry file. Set public `VITE_*` variables in the launching environment. The tool does not load dotenv files. Both preview and export expose these values to the page.

```sh
"$bin" serve /path/to/project src/main.tsx
"$bin" build examples/react App.tsx dist/release
```

Choose an empty output directory. Serve static files at the site root. Configure your host to return index.html for client routes.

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

When creating new workspaces, **include the hidden `.livepage-cache/` directory in the trusted template archive**. A normal Git clone omits it. Keep the same relative source paths, tool versions, dependency manifests and lockfile. The cache contains executable project and dependency code. Keep it private to the project. Do not accept snapshots from untrusted sources.

- Each entry has one snapshot of its reachable modules. Startup still reads source files, checks their contents and resolves imports again. Changed files compile individually. New imports load on demand. Counts include stylesheets.
- Reuse of the npm bundle requires the same imported symbols and a frozen install. Without a lockfile, only source transforms persist. After editing installed packages or linked dependencies outside the lockfile, delete `.livepage-cache/` and restart.
- Default Tailwind output can be reused across JSX text edits. Changes to class declarations or CSS trigger a new pass. Custom Tailwind configurations run on each startup because they can depend on other files or environment values.
- The cache stores the initial disk revision. The editor keeps subsequent changes in memory. A restart checks saved files. A failed compile leaves the previous snapshot intact. On a missing or damaged snapshot the next successful build replaces it atomically. Normal previews and builds can run without a writable cache. Explicit `warm` reports write errors. Snapshots are limited to 32 MiB per entry.

## Agent API

Use the URL and token from stdout. Each request uses an Authorization header of the form `Bearer TOKEN`. The URL ends in a slash.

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

- `GET /state` returns the draft revision, last successful viewer receipt (`displayed`), active client count and latest error. A receipt means a synchronous mount completed. It does not measure display hardware or later network activity.
- `POST /edit` accepts a batch of replacements, deletions (`null`) or appends. The temporary `tail` completes unfinished syntax for a preview. The next append discards the old tail. A conflict returns HTTP 409 without changing the draft. A syntax error advances the draft and leaves the prior page visible. Inspect `error` and use the returned revision for the next edit.
- `POST /build` returns a JSON map of four static files for the requested revision. It rejects stale revisions, syntax errors and unfinished tails. It does not wait for a viewer or check runtime behavior. Check the viewer receipt first if you need visual confirmation.
- API edits stay in memory. Watched disk writes supersede edits to the same path. The CLI build reads disk. The limit is 4,096 files and 4 MiB of source. Send one batch per revision and await the response.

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
const {revision} = window.livepage.state();
await window.livepage.edit({
  base: revision,
  changes: {'App.tsx': 'export default () => <h1>Hello</h1>'}
});
```

The browser uses the npm exports and Tailwind stylesheet prepared at export time. Run a new export for additional dependencies or new Tailwind utilities. Plain CSS and inline Vue styles can change in the browser. Keep a copy of important edits outside the tab.

## How it works

Rust parses TypeScript and JSX with SWC. It caches transformed modules, follows relative imports and `@/` under `src`, and sends only changed modules and links. Slow viewers receive the latest complete snapshot after acknowledging the previous update. The native preview uses one document, with no compiler worker or nested frame. A module that exports a single named React function can preserve hook state across JSX text edits. Structural edits remount the app and can reset state.

Node runs esbuild for the npm bundle, the Vue compiler for single-file components, and Tailwind 3 for utility CSS. A helper stays available during a burst and exits after 1.5 seconds of inactivity. Changes to the npm export set rebuild the bundle and reload viewers. The standalone editor starts with the native build's import map so it can skip parsing unchanged modules.

Supported entries include a default React component, a React 18 entry that calls `createRoot(...).render(...)`, a default Vue 3 component with an inline template and plain styles, and a default DOM function that receives the root element. DOM functions can return a cleanup function.

This is an early implementation for client-side pages. It assumes static imports and a single root. It does not implement arbitrary Vite transforms, HTML entry customization, asset pipelines, dynamic imports, SSR, routing on the preview server, package installation, cloud release jobs or TypeScript type checking. Keep cleanup functions for side effects. Module scope effects and asynchronous failures cannot be rolled back. Restart after changing dependencies or build configuration.

## Checks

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

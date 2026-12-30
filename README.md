# LivePage

LivePage previews React, Vue and HTML projects as you edit. It keeps incomplete drafts in memory and saves completed edits. Use the native Rust engine for supported projects or the project's Vite setup for custom transforms.

Start once with `livepage dev -d`. Edit files with your usual tools. Use `livepage preview` to get the URL and check for errors. Run `livepage build --zip ../site.zip` to export the saved app. Stop the session with `livepage stop`.

| CLI | MCP | HTTP | Result |
| --- | --- | --- | --- |
| Edit files directly | `edit` | PATCH `/v2/source` | Replace exact source text. Use `livepage mcp --source` and a source credential for remote edits |
| `livepage preview [CSS]` | `preview` | POST `/v2/preview` | URL, revision and errors. Add a selector for DOM details or request a screenshot |
| `livepage lint [FILE]` | `lint` | POST `/v2/lint` | Project diagnostics with rule filters |
| `livepage build` | `build` | POST `/v2/build` | Local files from the CLI. Pinned review and download links from the API |

For a remote workspace, use [MCP or HTTP](docs/api.md). The default MCP tools are `preview`, `lint` and `build`. Enable `read` and `edit` only if the agent needs remote file access.

**Use trusted code only.** LivePage runs project code in the preview. It provides no execution isolation. Use a separate origin and an isolated process or VM for untrusted projects. Dependency resolution and Tailwind configuration run local code. The editor needs dynamic JavaScript evaluation. Browser exports include source files.

See the [complete API, CLI and framework reference](docs/reference.md) for supported builds, previews and visual edits. See [large checkouts and FULL sync](docs/scale.md) for build, preview, memory and recovery results.

See [startup profiling and the new native entry support](docs/startup.md).

See [web preview and release checks](docs/web-preview.md) for engine selection, local Vite hot updates, task pages, source archives and the 1,000-workspace results.

## Two browser workflows

Use `livepage preview h1 --sandbox` to inspect the app independently of user tabs. On Unix, `serve` and `dev` start one shared Chrome in parallel with project setup. A template pool runs the first workspace’s app during warmup. Nearby checks reuse the same page in a workspace. Check `inspectorReady` in `preview --json` for readiness. Set `LIVEPAGE_BROWSER_WARM=0` to start Chrome on demand. See [inspection times and pod budgets](docs/sandbox.md).

For an embedded viewer, [preload the page](docs/api.md#preload-an-embedded-preview) when the editor receives the URL. This starts the browser work before the user opens the preview.

Use `livepage preview --connect` to invite a user's Chrome tab. Read `livepage preview --json` for browser details and recent errors. Inspect one tab with `livepage preview h1 --viewer ID`. The user can disconnect at any time. For remote sandboxes, [configure the public preview origin](docs/api.md#across-the-sandbox-boundary). See the [browser measurements](docs/browser.md).

## Try it

Use stable Rust with edition 2024 support, SQLite development libraries, Node 22.12 or later and npm. Run these commands from the checkout. For a portable installation, place the matching `scripts/` and `node_modules/` next to the binary. A development build can also use its original checkout.

```sh
npm ci
cargo build --release
bin="$(cd "${CARGO_TARGET_DIR:-target}/release" && pwd)/livepage"
"$bin" dev examples/react
```

Open the printed URL. Edit a file and the preview updates. Try `examples/vue` or `examples/dom` in the same way. For an existing project, install dependencies in that project first. LivePage reads public `VITE_*` values from root dotenv files for the selected mode. Process values take precedence. When you use `dev --template` with a Taro project, LivePage also copies public `TARO_APP_*` assignments. Use only values that you can expose to a browser.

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

## Cache a project once

For trusted Unix checkouts without `node_modules`, use `livepage cache ./shop --deps /data/livepage/deps --vite` to [share an npm or pnpm install](docs/cli.md#reuse-dependencies-across-separate-checkouts). The Vite cache prepares [common React imports](docs/cli.md#prepare-imports-for-future-react-edits) automatically. Write new helpers and plain CSS first, then save the component that imports them.

For local files, run `livepage dev ./shop`. To start with a published Vite cache, use one of these commands. Mount NFS first. Configure `aws` for S3 or `bcecmd` for BOS.

```sh
livepage dev ./shop --cache /mnt/nfs/shop.lp
livepage dev ./shop --cache s3://templates/shop.lp
livepage dev ./shop --cache bos://templates/shop.lp
```

The local checkout stays editable. LivePage uses the cached page only for a matching checkout. For a separate copy-on-write workspace based on the published source, use `livepage serve ./shop --cache s3://templates/shop.lp`. See [cache placement and prefetch](docs/vite-workspaces.md#start-a-local-checkout-with-a-published-cache).

To create a cache and open a private workspace from the default cache, install dependencies from the project lockfile and run both commands in the same checkout.

```sh
livepage cache ./shop
livepage serve ./shop --workspace
```

- **Project** is the source folder. A starter template is an ordinary project.
- **Cache** is the reusable output in `.livepage/cache/`. Add `.livepage/` to the project's Git ignore file. Run `livepage cache ./shop` again after a source change. Use `--refresh` when replacing installed dependencies in place.
- **Workspace** is an editable view. The startup JSON contains `workspace.previewUrl` and private credentials. The workspace journal holds completed edits separately. Clearing the cache leaves saved changes intact.
- **Pool** is the process that shares one cached revision between workspaces. Use `--pool` to start it without assigning a workspace.

LivePage detects standard Vite apps. Use `--vite` for other Vite setups, or use `--entry src/main.tsx` on both commands for a native entry. The native cache holds transformed modules, dependency output and CSS. HTML projects reuse the source index. A Vite cache also contains the compiled first page and source in one portable `.lp` file. The app needs a matching dependency installation. See [cache placement and remote storage](docs/vite-workspaces.md#create-a-reusable-cache).

Use `--outDir /scratch/shop` to keep the cache outside the project. The printed serve command uses that cache. With `--json`, read `path` and `hit`. Keep caches private because they can contain source code and public build settings.

For a fast first download of an unchanged Vite app, run `livepage cache ./shop --build` on the builder. It prepares the production files and prints an export command. For eligible React projects, an extra Vite pass captures dependencies for [incremental exports](docs/cli.md#build-after-preview). The larger `.lp` file contains both the preview and the deployable files. Use `livepage build ./shop --zip ../site.zip` for the current checkout. Add `--cache FILE.lp` to export [the exact published revision](docs/vite-workspaces.md#preview-and-export-the-same-revision), even after edits.

For an app that changes during preview, run `livepage dev ./shop --build -d`. Open the URL or run `livepage -C ./shop preview --sandbox body`. After a successful preview, LivePage can prepare a production release in the background. Keep the session open while you edit. Once `preview --json` reports `buildReady: true` for the saved revision, the compiler has finished. Use `livepage -C ./shop build --zip ../site.zip` to export that saved revision. This is optional because project build hooks run code and use CPU. See [when a preview speeds up a build](docs/cli.md#build-after-preview).

## Run in a sandbox

Prepare once with `livepage cache ./shop --vite --json`. Use the returned `path` for `livepage serve ./shop --cache FILE.lp --pool` at sandbox startup. Leave it running. An unnamed [workspace](docs/api.md) can claim the first prepared Chrome page even when it requests writable files. Pass `{"files":["src/App.tsx"]}` and edit inside the returned `directory`. Check `savedRevision` before closing. Set `LIVEPAGE_STORE` to fast persistent storage with local filesystem semantics when the project is on a network mount. The journal uses FULL sync.

Use `LIVEPAGE_PROFILE=1` only to diagnose latency. It prints stage timings in milliseconds to stderr. It does not change the CPU limit. LivePage uses available cores and the Linux CPU quota, with a default maximum of eight workers. Set `LIVEPAGE_WORKERS=2` to cap that at two. See [browser and memory limits](docs/sandbox.md) and [measurements](PERF.md).

## Share a cache across agent workspaces

Start `livepage serve /path/to/starter --pool --entry src/main.tsx`. Read the first JSON line privately. Use its `url` and `token` as `ADMIN_URL` and `ADMIN_TOKEN`. Create an independent workspace for each agent.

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

The default database is in `.livepage-workspaces` beside the project directory. Set `LIVEPAGE_STORE` to a writable directory if the parent is also read-only. Keep the path, entry and project source fixed to reopen the same history. Changes to the project source select a different database. See [workspace storage and recovery](docs/workspaces.md).

- The pool reads sources and validates the cache once at startup. Native projects can build missing output once in memory. For a stale Vite cache, run `livepage cache DIR` again. Each new workspace starts at revision zero and shares the initial sources, compiled modules, npm bundle, CSS and first preview frame. Edits and deletions stay in that workspace. New imports can compile additional files.
- Each pool uses one embedded SQLite database with WAL and FULL synchronization. See [why SQLite](docs/workspaces.md#why-sqlite).
- By default a workspace needs no private directory. Supply `files` at creation or use `PUT /v2/editor/files` to edit selected files directly. One watcher serves all these directories. All workspaces share the same public `VITE_*` values and one on-demand Node helper. Restart the pool to load a new revision. Restarting drops unsaved drafts.
- Startup checks the Tailwind config, lockfile, source and stylesheet inputs. This applies to pools, local previews and exports. If the config reads other files or environment values, run `cache ROOT --entry ENTRY --refresh` when they change. Restart the server after refreshing.
- Each workspace uses a loopback port so browser routes can start at `/`. Allow enough file descriptors for one listener per workspace plus live connections. The preview URL and assets are readable by local clients. Tokens protect administration and agent operations. Use one trust boundary per pool.

## Preview and download

Open `previewUrl` from `serve` or the workspace creation response. The same page shows the mounted revision and a **Download ZIP** link. The plain `url` omits these controls. Share only the preview URL with viewers on the same machine. It grants read access to builds in this workspace. Keep the edit token and administrator credentials private.

The default component ZIP contains `index.html`, `app.js`, `vendor.js`, `style.css` and supported public assets. Extract it and open `index.html`, or serve the directory at the site root. Apps with client routes or network services may require an HTTP host. The download link targets one revision. A build or download pins the bytes for that revision. Links remain usable during the session after later edits. An invalid or incomplete draft cannot produce a release. A compile error keeps the last working page on screen.

For a Vite release, deploy every file in the ZIP. Vite may emit large images, fonts and video separately. To check the release, unpack it in an empty directory and run `livepage preview --dist DIR`. The [Chrome export check](bench/sandbox/README.md#check-an-unpacked-release) tests the files at desktop and mobile sizes.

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

```sh
cargo test
cargo clippy --all-targets --all-features -- -D warnings
cargo build --release
npm run wasm
npm test
```

The browser tests need Google Chrome.

## Evaluation

See the [preview performance comparison](PERF.md). Use the [30-project corpus](docs/evaluation.md) for compatibility and performance. It covers HTML, React, Vue, Preact, Angular, SvelteKit, SolidStart, Astro, Next, Nuxt and more. Each source tree is pinned to a GitHub commit. Keep the corpus separate from the Livepage checkout.

```sh
python3 bench/fetch.py "$CORPUS"
npm run --silent bench -- "$CORPUS"
```

This checks source integrity and measures local reads. See the [installed project results](docs/matrix.md), [initial checks](docs/corpus-results.md) and [engine design](docs/engine-design.md). See [the evaluation guide](docs/evaluation.md) for release builds and interactive Chrome trials. Past measurements in the other guides describe older workloads. Exclude them from comparisons with this corpus.

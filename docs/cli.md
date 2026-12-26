# Livepage CLI

Run `livepage` or `livepage dev` in a trusted project. Open the printed URL. Use ordinary file writes or the edit command. All commands use the project directory by default.

## One process, several projects

```sh
mkdir -p scratch
livepage daemon ./shop ./scratch
livepage -C shop preview
livepage -C shop state
livepage -C shop page h1
livepage -C shop screenshot home.png
livepage -C shop lint src/App.tsx --ignore TS6133
livepage -C shop build
livepage stop shop
livepage stop scratch
```

`dev` runs in the foreground. `daemon` detaches. Both prepare the requested projects in parallel and print one line per folder. Each project has its own port, edit credentials, watcher and cache. Stopping one leaves its siblings running. The process exits after the last project stops. Use `--port 4100` for a single project. By default the OS selects a free loopback port.

```text
/work/shop     http://127.0.0.1:50102/?preview=…  src/main.tsx
/work/scratch  http://127.0.0.1:50103/?preview=…  waiting for entry
```

Keep the URLs private. They include read access for the preview. The client reads edit credentials from `.livepage/session.json`. Keep the entire `.livepage` folder out of version control. An explicit `-C` selects a local project even when `LIVEPAGE_URL` points at a pool. The CLI uses top-level verbs. Remove the old `agent` prefix from scripts and add `--json` if they parse responses.

Livepage detects common React entries, HTML, Vue components and DOM scripts. For unusual layouts use `livepage dev --entry src/Start.tsx`. For an entry under `src/`, keep edited modules there. A project with dependencies needs its normal installation. An empty folder can start with `index.html`, `App.tsx` or `App.vue`. Running `npm ci` in the Livepage checkout prepares shared React and Vue runtimes for bare folders. The first Vue component initializes an embedded compiler when the binary was built after dependency preparation.

Use `livepage serve ROOT` for a private, machine-readable control session. It returns the API credentials directly. It supports an empty folder without registering a local CLI session. In an interactive shell, use `daemon` for automatic CLI discovery. A foreground `dev` on Unix can print the browser URL before its first session file is written. The CLI waits briefly for that file if the project directory is locked.

Use `livepage pair --json` to invite a user's Chrome tab. Use `livepage unpair VIEWER_ID` to end its session. See [v1 API and pairing](api.md).

## Short results and visual checks

Run these in the empty project after starting the daemon.

```sh
printf '%s\n' 'export default () => <h1>Start</h1>' | livepage edit App.tsx
livepage edit App.tsx Start Hello
livepage page h1
livepage screenshot heading.png --selector h1
livepage edit App.tsx Start Goodbye
```

```text
r1 saved
r2 saved
r2 /  Hello
heading.png  r2
error: no match in App.tsx
```

- `edit FILE OLD NEW` requires exactly one match. Piping source replaces the whole file. Use `livepage edit '{"path":"App.tsx","old":"Hello","new":"Welcome","replace_all":true}'` to replace all matches. Use [the same JSON](api.md#exact-source-edits) for multiple changes or a SHA-256 check. An invalid edit leaves the last working preview on screen.
- Use your editor, filesystem tools and Git for local files. For remote or unsaved state, use `inspect`, `files` and `diff` over HTTP or MCP.
- `page` reads visible text, controls and errors. It can use the open browser, including the user's current route. With no viewer it starts a temporary browser. Use `page h1 --json` for bounds and styles. Use `preview --json` for viewer IDs and the last receipt.
- `screenshot` launches fresh Chrome at the entry URL, hides the toolbar and writes `preview.png` by default. It does not copy an open tab's form or navigation state. Give the PNG to a vision model or use the MCP `screenshot` tool, which returns the image directly. Use [verify](workspaces.md) for interactions with an open viewer.
- `lint` reads project rules for TypeScript, ESLint, Biome and ast-grep. Use `--tool`, `--config tool=path`, `--ignore` or `--limit` to narrow the result. [Filter syntax and tool selection](inspection.md#check-source-code).
- Failures exit nonzero. Use `--json` for machine output. After a direct file write, wait for the new saved revision before exporting. A watcher runs asynchronously. A successful non-draft `edit` acknowledges the save before returning.

## Files, ZIPs and Vite

```sh
livepage build
livepage build --outDir release --base /shop/
livepage build --zip site.zip --base https://cdn.example/shop/
livepage build --vite --outDir dist
livepage preview --outDir dist
```

The first command writes `dist/`. A live session supplies a snapshot of the saved revision. Without a session the CLI builds from disk. A draft blocks a live export. The native component build reuses compiled modules, CSS and npm code. It writes hashed JS and CSS, supported public assets and finally `index.html`. It skips identical files and leaves other files in place. Reserve custom output folders for builds. Livepage records these folders under `.livepage/outputs` so their contents stay out of source scans. Use a fresh directory or a ZIP for an exact file set. No command uploads files.

```text
dist  891878 B  16 changed  memory
dist  891878 B  0 changed  memory
```

`--base` sets generated asset URLs. Root-relative URLs written inside app code still point at the root. Configure the host for client routes as needed. The preview's **Download ZIP** link remains tied to the displayed revision. The CLI adds deployment filenames and base options.

Use `--vite` for the installed project's Vite configuration. The first compile reads the current source snapshot and asks Vite for in-memory output. Repeating the same build reuses the last result for that revision and base. A changed revision requires a new Vite build. Restart after changing configuration, dependencies, environment or binary assets. The adapter inlines imported assets and omits source maps. It does not reproduce every custom build script.

`preview` prints the live URL when available. Otherwise it serves `dist/`. Pass `--outDir` to always serve files, including output from `vite build`. The Rust server supports local static files and extensionless SPA routes. Use the project's Vite server when it needs custom middleware or proxies. Livepage does not install a `vite` alias, change npm scripts or reserve Vite's ports.

For a coding assistant, add this instruction to the project workflow if desired.

> Use `livepage dev` for previews. Edit files directly, then run `livepage page` and `livepage lint`. Use `livepage screenshot` for layout. Use `livepage build --vite` when deployment needs the project's Vite configuration.

## Production web builds

```sh
livepage build --web --outDir web-release
livepage build --web --base /public/app/ --zip app.zip
```

The default native build reuses compact JS modules, CSS and the browser runtime from the preview. Use `--web` to run a fixed Vite build from an installed web project with an HTML entry. The preset ignores the project Vite config, targets ES2022 and maps `@` to `src`. It uses installed React or Vue support, named SVG components, and optional source and error-reporting transforms. Output remains in memory until requested. The revision, preset and base URL determine reuse. The frame retains the most recent Vite result. Use `--vite` when a project needs its own config. Both modes can execute installed code. Neither performs deployment.

## Platform builds

```sh
livepage build --target expo-android --outDir android-export
livepage build --target taro-h5
livepage build --target cocos --outDir game
livepage build --target native --outDir native-release
```

Use these local commands on a saved project with its SDK installed. Choose a new or empty directory. A `build:NAME` script in package.json takes precedence. It receives `LIVEPAGE_TARGET` and the absolute `LIVEPAGE_OUT_DIR`. The CLI checks for generated files and reports the byte count. It never accepts SDK commands from the HTTP API.

| Target | Behavior without a matching script |
| --- | --- |
| expo, expo-web, expo-android, expo-ios | Run installed `expo export` for all platforms or the selected platform. These are JS bundles and assets. |
| taro, taro-h5, taro-weapp | Run installed `taro build` for H5 or WeChat using the default dist directory. |
| cocos, native, android, ios | Require a project script to select the installed SDK, export settings and artifacts. |

The CLI does not install SDKs, sign applications, publish files or emulate devices. Keep project scripts inside the sandbox. Write ordinary files and directories to the requested output. Symlinks are rejected.

## Fresh Chrome and an empty folder

See [current save, file edit and browser measurements](persistence.md). The table below records the earlier baseline at `c52cd5d`.

Each sample used a new Chrome 159 process, blank page, Livepage process, port and empty folder. A trial starts when the harness launches Livepage, after Chrome opens the blank page. Browser startup can still overlap the test. The timer excludes launching Chrome itself. The harness opens the preview and writes source concurrently. It measures two animation frames after the expected heading appears. The machine was a 16 GiB M1 Mac with a T7 SSD. Other processes were active.

| Five-run median | Previous direct file | Direct file at `c52cd5d` | v1 API draft | v1 save complete |
| --- | ---: | ---: | ---: | ---: |
| React | 201.0 ms | 120.6 ms | 92.0 ms | 660.7 ms |
| Vue template | 205.0 ms | 107.5 ms | 97.5 ms | 643.4 ms |
| HTML | 233.3 ms | 122.2 ms | 95.7 ms | 567.2 ms |

The previous binary was `247fc02`. The v1 test uses `livepage serve ROOT`, sends a complete first file as an in-memory draft and immediately calls save. It checks the saved revision and source on disk. The last column measures from launch to the save response, including disk sync. A normal edit without `draft:true` waits for persistence before responding. The direct test uses `livepage dev` and an ordinary file write.

All three API medians reached the 100 ms target. Twelve of the 15 individual API samples were below 100 ms. The slowest took 114 ms. Direct writes missed the target. Filesystem latency varied while Chrome initialized its profile on the same drive. The first direct React sample on the previous binary took 2.74 seconds and is included.

The server now registers a new empty project's CLI session in the background on Unix. Small initial frames can render in the document while the socket connects. A matching receipt avoids resending the first frame. Small standalone HTML fragments can load in the preview frame without another HTTP request. The build embeds the bare React and Vue runtimes when prepared by `npm ci`. Projects with installed dependencies retain their own versions.

Run each command five times, changing `react` to `vue` or `html`. Use the same timer for each binary.

```sh
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs . - - react --api
```

## Empty-folder latency

There are three different clocks. **URL** starts before spawning `livepage dev`. **Launch to display** starts at the same time, then opens the URL and writes the first source file in parallel. **First edit** starts at the file write with a preview tab already open. Display is the second animation frame after the expected heading appears in the DOM. This approximates when a user sees the edit.

The following earlier comparison ended at `247fc02`. Each trial used a fresh project, port, server process and page. One Chrome 159 process served five rounds on an M1 Mac with 16 GiB of RAM and an external SSD. The table shows medians. The reference binary was `0ff566a`. Neither binary had a project cache or local dependencies in the new folders.

| Entry | URL | Previous launch to display | New launch to display | Previous first edit | New first edit |
| --- | ---: | ---: | ---: | ---: | ---: |
| React component | 18 ms | 115 ms | 80 ms | 37 ms | 34 ms |
| Vue template | 16 ms | 287 ms | 80 ms | 215 ms | 55 ms |
| Vue setup, typed ref and scoped CSS | 18 ms | 329 ms | 81 ms | 245 ms | 63 ms |
| HTML | 16 ms | 135 ms | 93 ms | 62 ms | 52 ms |

These medians met the 100 ms target in this setup. Individual launches took longer. The very first React run took 409 ms.

**A new Chrome process for every trial gives different results.** In the earlier 644 ms React run, 482 ms elapsed before the URL appeared. Opening the URL and displaying the edit took another 161 ms. A new project initialized SQLite on disk. A prepared project reused its journal. Paired traces of the previous binary showed additional waits between creating the journal and announcing the URL. Browser startup and disk contention varied across runs.

Running the original `bench-start.mjs` harness again produced medians of 164 ms for React, 279 ms for Vue and 178 ms for HTML across three launches each. The earlier medians were 644, 771 and 757 ms. The timer excludes launching Chrome itself but starts immediately after opening a new browser page. Background initialization can overlap the measurement. With the preview already open, the first Vue edit took 62 ms in that harness, down from 199 ms.

### How it works

- An empty local project can accept connections before creating the SQLite journal. Existing projects still recover before serving. Files saved by an editor can appear while history is being written. Wait for `savedRevision` before relying on that checkpoint. Completed API edits still return after persistence.
- A small preview starts the client in the first document. Its socket can deliver a runtime of up to 256 KiB with the first change. Larger dependencies and shared templates keep their separate HTTP resources. An HTML preview loads the initial document once.
- Run `npm ci` before `cargo build --release`. The build embeds the official Vue component compiler as QuickJS bytecode. A native base64 decoder handles its HTML entity table. The worker releases the compiler after an idle burst. Browser exports use the same JavaScript adapter. A binary built without the prepared compiler uses the existing Node path.

Run the comparison from the checkout with Chrome installed. The first command reuses a browser across independent servers. The next two start fresh browsers.

```sh
node scripts/bench-cold.mjs 5
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs . - - vue
```

## Earlier application and export measurements

These measurements used `0ff566a` and a prepared React project with npm dependencies and Tailwind 3. Adding a module and updating the parent import took 463 ms from launch or 37 ms with an open preview. Later changes took 33 ms at p50 and 34 ms at p95. Vite dev took 212 ms for the first change and 100 ms at p50 for subsequent changes.

A native file export took 23 ms for 16 files, 14 ms for a repeat and 14 ms for a ZIP after the first export. The Vite build took 2.78 s initially and 18 ms on the same revision. Serving the same Vite-built files through the Rust server took 135 ms from launch to two frames, versus 2.22 s for `vite preview` on this configuration. Both rendered the same heading, font size and SVG count. This comparison measures startup and serving, with compilation already complete.

To reproduce, provide a disposable React project with a unique literal heading. The script changes the file during the run. Use `vite` in place of `native` to measure Vite dev. Use `react`, `html` or `vue` to measure new temporary folders. Use the same built directory for both static servers.

```sh
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' native
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' native --immediate
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' static dist
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' preview dist
```

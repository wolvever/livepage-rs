# Livepage CLI

Run `livepage` or `livepage dev` in a trusted project. Open the printed URL and edit files directly. The [migration guide](migration.md) covers removed commands.

## One process, several projects

```sh
mkdir -p scratch
livepage dev -d ./shop ./scratch
livepage -C shop preview
printf '%s\n' '<h1>Start</h1>' > scratch/index.html
livepage -C scratch preview h1 --expect Start
livepage -C scratch preview h1 --screenshot heading.png
livepage -C scratch build --zip site.zip
livepage stop scratch
livepage stop shop
```

Each folder gets a loopback port, watcher and warm cache. The default foreground process stops on Ctrl+C. `-d` leaves the process running. Use `--port N` with one folder, or `--entry src/main.tsx` for an explicit entry. A blank folder waits for the first supported file. Existing dev sessions can be reused by path. Protect `.livepage/session.json` and keep it out of version control.

`-C DIR` selects a local project and makes output paths relative to that directory. Without it, `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` select a service workspace for remote requests. See [the reference](reference.md#cli) for all seven commands.

## Check a page in the sandbox

```sh
livepage preview --sandbox h1 --json
livepage preview --sandbox main --expect Welcome --wait 2000
```

This checks the sandbox page even when the user has a different state open in Chrome. Use `--viewer ID` separately to inspect that tab. One browser starts with `dev` or `serve`. Look for `inspectorReady:true` in `preview --json` before timing a check. Repeated checks can see timers and storage from the same page. Switching workspaces discards this state. See [browser lifetime and resource limits](sandbox.md).

## Connect a Chrome tab

```sh
livepage preview --connect
livepage preview --json
livepage preview h1 --viewer ID --expect Welcome
livepage preview --disconnect ID
```

Open the first command's one-use link in Chrome and substitute the printed ID in the next two commands. The owner controls pairing. Agents can inspect a connected viewer with their workspace credential. See [Claude Code and Codex](agents.md#claude-code-and-codex).

## Short results and visual checks

```sh
livepage preview
livepage preview h1 --expect Welcome --wait 2000
livepage preview main --route / --json
livepage preview --screenshot page.png
livepage lint src/App.tsx --ignore TS6133
livepage build
```

Typical output for a status request, a matching heading and a failed assertion follows.

```text
http://127.0.0.1:5178/?preview=…  r1 saved
r1 /  Welcome
Chrome 159.0.8154.113  1280x720
error: Expected text missing
```

A plain preview uses the current session. Add a selector to inspect the first match, `--viewer ID` to select one open tab, or `--expect TEXT` to wait for a substring. Use `--wait MS` up to 5,000 ms. A screenshot captures the sandbox page. It may differ from a user's signed-in tab. Use `--json` for structured results. Failed checks exit with a nonzero status.

## Actions and project development

```sh
livepage dev -d --vite ./shop
livepage -C ./shop preview --sandbox
livepage -C ./shop preview --steps '[{"fill":"#search","value":"tea"},{"click":"#apply"}]' --expect Tea
livepage -C ./shop preview --screenshot result.png
livepage -C ./shop build --zip site.zip
```

Use `--vite` for a trusted local project with an installed Vite and `index.html`. This starts the project development server. Keep the default engine for prepared templates. The [engine table](web-preview.md) explains how the automatic choice works. Stop the running session before switching to Vite development.

`--steps` runs in the sandbox. It accepts a unique CSS selector or an `@` reference from a recent sandbox inspection. If the reference expired, inspect again. Avoid repeating a click when checking the result of a previous action. Use `--expect` or `--route` on a read.

## Files, ZIPs and Vite

```sh
livepage build
livepage build --outDir release --base /shop/
livepage build --zip site.zip --base https://cdn.example/shop/
livepage build --vite --outDir dist
livepage preview --dist dist
```

The first command writes `dist/`. A live session supplies a snapshot of the saved revision. Without a session the CLI builds from disk. A draft blocks a live export. The native component build reuses compiled modules, CSS and npm code. It writes hashed JS and CSS, supported public assets and finally `index.html`. It skips identical files and leaves other files in place. Reserve custom output folders for builds. Livepage records these folders under `.livepage/outputs` so their contents stay out of source scans. Use a fresh directory or a ZIP for an exact file set. No command uploads files.

```text
dist  891878 B  16 changed  memory
dist  891878 B  0 changed  memory
```

`--base` sets generated asset URLs. Root-relative URLs written inside app code still point at the root. Configure the host for client routes as needed. The preview's **Download ZIP** link remains tied to the displayed revision. The CLI adds deployment filenames and base options.

Use `--vite` for the installed project's Vite configuration. The first compile reads the current source snapshot and asks Vite for in-memory output. Repeating the same build reuses the last result for that revision and base. A changed revision requires a new Vite build. Restart after changing configuration, dependencies, environment or binary assets. The adapter inlines imported assets and omits source maps. It does not reproduce every custom build script.

`preview` requires a live session. Use `preview --dist DIR` to serve files, including output from `vite build`. The Rust server supports local static files and extensionless SPA routes. Use the project's Vite server when it needs custom middleware or proxies. Livepage does not install a `vite` alias, change npm scripts or reserve Vite's ports.

For a coding assistant, add this instruction to the project workflow if desired.

> Use `livepage dev` for previews. Edit files directly, then run `livepage preview body` and `livepage lint`. Use `livepage preview --screenshot page.png` for layout. Use `livepage build --vite` when deployment needs the project's Vite configuration.

Use `build ROOT --entry ENTRY --outDir OUT --mode MODE` for a [local output mode](workspaces.md#build-and-review). Use `--target browser` for a [browser-only editor](../README.md#browser-only-editing).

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

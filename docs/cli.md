# Livepage CLI

Run `livepage` or `livepage dev` in a trusted project. Open the printed URL. Use ordinary file writes or the edit command. All commands use the project directory by default.

## One process, several projects

```sh
mkdir -p scratch
livepage daemon ./shop ./scratch
livepage -C shop preview
livepage -C shop inspect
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

- `edit FILE OLD NEW` requires exactly one match. Piping source replaces the whole file. For concurrent edits, send an explicit base revision and a batch of changes through the [edit API](../README.md#agent-api). An invalid edit leaves the last working preview on screen.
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
dist  1034679 B  16 changed  memory
dist  1034679 B  0 changed  memory
```

`--base` sets generated asset URLs. Root-relative URLs written inside app code still point at the root. Configure the host for client routes as needed. The preview's **Download ZIP** link remains tied to the displayed revision. The CLI adds deployment filenames and base options.

Use `--vite` for the installed project's Vite configuration. The first compile reads the current source snapshot and asks Vite for in-memory output. Repeating the same build reuses the last result for that revision and base. A changed revision requires a new Vite build. Restart after changing configuration, dependencies, environment or binary assets. The adapter inlines imported assets and omits source maps. It does not reproduce every custom build script.

`preview` prints the live URL when available. Otherwise it serves `dist/`. Pass `--outDir` to always serve files, including output from `vite build`. The Rust server supports local static files and extensionless SPA routes. Use the project's Vite server when it needs custom middleware or proxies. Livepage does not install a `vite` alias, change npm scripts or reserve Vite's ports.

For a coding assistant, add this instruction to the project workflow if desired.

> Use `livepage dev` for previews. Edit files directly, then run `livepage page` and `livepage lint`. Use `livepage screenshot` for layout. Use `livepage build --vite` when deployment needs the project's Vite configuration.

## Empty-folder latency

There are three different clocks. **URL** starts before spawning `livepage dev`. **Launch to display** starts at the same time, then opens the URL and writes the first source file in parallel. **First edit** starts at the file write with a preview tab already open. Display is the second animation frame after the expected heading appears in the DOM. This approximates when a user sees the edit.

Each trial used a fresh project, port, server process and page. One Chrome 159 process served five rounds on an M1 Mac with 16 GiB of RAM and an external SSD. The table shows medians. The reference binary was `0ff566a`. Neither binary had a project cache or local dependencies in the new folders.

| Entry | URL | Previous launch to display | New launch to display | Previous first edit | New first edit |
| --- | ---: | ---: | ---: | ---: | ---: |
| React component | 18 ms | 115 ms | 80 ms | 37 ms | 34 ms |
| Vue template | 16 ms | 287 ms | 80 ms | 215 ms | 55 ms |
| Vue setup, typed ref and scoped CSS | 18 ms | 329 ms | 81 ms | 245 ms | 63 ms |
| HTML | 16 ms | 135 ms | 93 ms | 62 ms | 52 ms |

The target of 100 ms applies to the medians in this setup. Individual launches took longer. The very first React run took 409 ms.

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

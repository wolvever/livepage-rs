# React and Vue compatibility

The [source archive and prompt](../../dataset/README.md) and [per-app results](results.csv) cover 100 generated applications. Each round has ten React and ten Vue apps. Each app has a small UI and a live Node backend. The cases share a test harness, an input set, and a save operation. They test specific integration points. They cannot establish compatibility with arbitrary repositories or every possible Vite configuration.

## Results

Measured on an Apple M1 with Node 24.22.2, Chrome 159.0.8154.113, Electron 40.0.0, Vite 8.4.0, React 18.3.1 and Vue 3.5.48. Each pass requires a working preview, a verified live edit, and a working production build. The last two columns break down how LivePage served the preview after the edit.

| Round | Stock Vite | LivePage Rust entry | LivePage optimized Vite | Rust preview | Prepared after edit |
|---|---:|---:|---:|---:|---:|
| Vite transforms | 20/20 | 20/20 | 20/20 | 13 | 11 |
| Application libraries | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Node services | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Mobile web | 20/20 | 20/20 | 20/20 | 20 | 20 |
| Desktop web | 20/20 | 20/20 | 20/20 | 18 | 17 |
| **Total** | **100/100** | **100/100** | **100/100** | **91** | **88** |

All 100 optimized previews started from the prepared cache. After an edit, 12 used the project dev server. Of the 100 explicit Rust entries, nine used project Vite. All 60 desktop builds passed the additional Electron check. The Rust column describes the preview engine. It can use JavaScript tooling to bundle dependencies and the embedded Vue compiler. See [PERF.md](../../PERF.md) for measurements and reruns.

### Differences found and corrected

- Rust resolves JSON exports, raw text, inline CSS, SVG and binary URL imports, WebAssembly initialization, simple CSS imports, self-contained workers and static relative glob patterns. New glob matches are resolved on each graph change. Dynamic patterns and worker dependencies go to Vite.
- LivePage uses project Vite for Vite aliases, custom transforms, PostCSS and unsupported SFC styles. It also checks imported integrations and object hooks. This is conservative detection. Use `--vite` for computed configuration.
- A plain Vue setup component can reuse Vue and its prepared imports after a logic edit. New imports, a different dependency graph or unsupported component options still require the project's compiler.
- A local stop now waits for the workspace lock before returning success on Unix. An immediate restart previously raced with graceful shutdown.
- A prepared React edit could lose a Vite constant or a custom transform. LivePage now sends these edits through the project toolchain.
- React could replace server-rendered controls during hydration. The live component and text wrappers now supply the original value to React during hydration. A regression test checks the identity of the original button.

The results include retests after fixes. The stock server runs in its own Node process with the app as its working directory, so relative Tailwind paths and Less workers use the same environment as a normal Vite project. The browser can display a new revision while storage is still synchronizing. The harness waits for the final receipt before judging persistence.

## Repeat the comparison

Use Node 24, Rust, Chrome and a Unix checkout. For the macOS timing run, export `PERF=1` before the loop. Python 3 with libproc is required for process sampling. Timed runs use one worker, rotate engine order, and stop and restart the server before editing. The CSV includes cold start, cached start (`devMs`), edit, build, CPU and sampled peak memory for each path. Without this flag the suite runs only compatibility checks with up to two workers. From the repository root, install the pinned app dependencies separately from LivePage. Set `TMPDIR` to a writable local directory. Set `ELECTRON_BIN` to the absolute path of an Electron executable for the extra desktop checks in round five. If it is unset, those columns stay empty.

```sh
npm ci
npm ci --prefix bench/compat --ignore-scripts
cargo build --release --locked
out=$(mktemp -d)
for round in 1 2 3 4 5; do
  node bench/compat/run.mjs "$round" > "$out/$round.jsonl" || break
done
node bench/compat/report.mjs "$out"/*.jsonl > "$out/results.csv"
```

Use `node bench/compat/run.mjs 3 1 2` for just the two Express cases. Set `ENGINES=rust,optimized` to run only LivePage. The report expects all five complete rounds and all three engines. The runner returns a nonzero status on failed checks. Keep the JSON lines for diagnostics.

## What a pass means

1. Generate the same sources, lockfile and project configuration for each path. Use a new temporary checkout and a separate browser context. Each app has its own HTTP service on loopback.
2. Open the page in Chrome and check the heading, loaded records and enabled action. Run the app-specific interaction. Require both a new server write and its expected value in the page. Check the computed color in style cases.
3. Edit the mounted component on disk. Change its calculation and version, wait for the existing page to update, then repeat the interaction with the new expected answer. A framework reload is allowed. LivePage must also return the saved revision for the edited file via `preview --after`.
4. Build the edited app and serve the files with the same static preview server. Run the interaction in a new Chrome context. In round five, also load this HTTP URL in an Electron BrowserWindow with context isolation and no Node access in the renderer.

The stock path runs unmodified Vite in the app's directory. The Rust path starts `livepage dev --entry src/main.tsx` or the corresponding JSX or Vue bootstrap and uses the default build. The optimized path prepares `livepage cache --vite`, starts `livepage dev --vite` and exports with `livepage build --vite`. Each LivePage case checks the running engine before and after editing. A Rust entry can switch to the project's Vite. A prepared page can stay on its cached output with a patch or start Vite's dev server for hot updates.

## Coverage

| Round | Cases | Examples |
|---|---|---|
| [1](round1.mjs) | Vite transforms | JSX, TSX, Vue SFCs, scoped and modular styles, Sass, Less, PostCSS, JSON, SVG, raw imports, glob imports, workers, aliases, constants and virtual modules |
| [2](round2.mjs) | Application libraries | Redux, Zustand, Pinia, React Router, Vue Router, TanStack Query, React Hook Form, Zod, Vue I18n, RxJS, XState and CSS-in-JS |
| [3](round3.mjs) | Node services | Express with server-rendered controls and client hydration, Fastify, Hono, WebSockets, SSE, GraphQL, SQLite, binary bodies, forms and Axios |
| [4](round4.mjs) | Mobile web | 390×844 Chrome, touch actions, React Native Web, Capacitor web APIs, simulated location, file input, IndexedDB, service workers and media queries |
| [5](round5.mjs) | Desktop web | Keyboard shortcuts, portals, charts, WASM, Lit, origin-private files, Tailwind, TypeScript paths, Vue history, Tauri's web fallback and Electron |

The generated apps use the same pinned dependencies. The Express cases hydrate fragments. The additional checks below run separately from the 100 applications.

## Additional host checks

- The packaged macOS Electron 40 app loaded case 081 from an ASAR archive with renderer Node access disabled. The keyboard shortcut and server save returned `Saved 8!`. A Tauri 2.13.1 macOS host loaded case 082 from embedded release files. Its native branch displayed `Tauri panels` and saved zero. These checks used local test builds without installer distribution or signing for release.
- Capacitor 7.6.11 created an Android project for case 062 and synchronized every web release file byte for byte. This checks project generation and asset sync. There was no Android SDK or full Xcode for a native binary or device run.
- Metro built Android and iOS bundles for an Expo Go SDK 58 project. The project loads the LivePage release of case 064 in a React Native WebView. A Chrome touch check against the same endpoint saved two drinks. A physical Expo Go session requires a device on the local network. The browser check cannot establish native behavior.
- [ssr.mjs](ssr.mjs) adds one server-rendered route in disposable copies of Vercel Commerce (`f7521d5`, Next.js 15.6.0-canary.60) and Nuxt Hacker News (`c245427`, Nuxt 4.7.1). Both passed an HTML response check, a click after hydration and a live edit in Chrome through `dev --project`. The test uses the real layouts and avoids external accounts. The Next copy skips the initial cart write without Shopify credentials. Next uses webpack because Turbopack rejected the external dependency symlink. These are development checks through the framework server, outside both compile paths.

To repeat a framework check, pass the repository checkout and its installed dependency directory. Use the revisions above.

```sh
node bench/compat/ssr.mjs next /path/to/commerce /path/to/commerce/node_modules
node bench/compat/ssr.mjs nuxt /path/to/hackernews /path/to/hackernews/node_modules
```

To repeat the mobile check, create a new directory outside the repository with the following commands. The server exposes this test app on the local network. It serves no LivePage workspace or editor API.

```sh
node bench/compat/mobile.mjs ../livepage-mobile
cd ../livepage-mobile
npm install
npm start
```

Scan the QR code with Expo Go on the same network. Tap **Drink** twice and then **Log glasses**. Check for `Saved 2!` and a matching device and save message in the Metro console. Stop the test server when done.

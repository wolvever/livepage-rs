# React and Vue compatibility

The [per-app results](results.csv) cover 100 generated applications. Each round has ten React and ten Vue apps. Each app has a small UI and a live Node backend. The cases share a test harness, an input set, and a save operation. They test specific integration points. They cannot establish compatibility with arbitrary repositories or every possible Vite configuration.

## Results

Measured on an Apple M1 with Node 24.22.2, Chrome 159.0.8154.113, Electron 40.0.0, Vite 8.4.0, React 18.3.1 and Vue 3.5.48. Each pass requires a working preview, a verified live edit, and a working production build. The last two columns break down how LivePage served the preview after the edit.

| Round | Stock Vite | LivePage Rust entry | LivePage optimized Vite | Rust only | Prepared after edit |
|---|---:|---:|---:|---:|---:|
| Vite transforms | 20/20 | 20/20 | 20/20 | 5 | 6 |
| Application libraries | 20/20 | 20/20 | 20/20 | 20 | 10 |
| Node services | 20/20 | 20/20 | 20/20 | 20 | 10 |
| Mobile web | 20/20 | 20/20 | 20/20 | 20 | 10 |
| Desktop web | 20/20 | 20/20 | 20/20 | 14 | 9 |
| **Total** | **100/100** | **100/100** | **100/100** | **79** | **45** |

All 100 optimized previews started from the prepared cache. After an edit, 55 used the project dev server. Of the 100 explicit Rust entries, 21 used project Vite. Those cases include JSON and raw imports, worker loaders, glob imports, custom transforms, CSS preprocessors and WebAssembly. All 60 desktop builds passed the additional Electron check.

### Differences found and corrected

- The native path missed Vite aliases, custom transforms, relative CSS imports and PostCSS. Vue CSS modules and SCSS failed in the embedded compiler. LivePage now uses project Vite for these cases.
- A prepared React edit could lose a Vite constant or a custom transform. LivePage now sends these edits through the project toolchain.
- React could replace server-rendered controls during hydration. The live component and text wrappers now supply the original value to React during hydration. A regression test checks the identity of the original button.

The results include retests after fixes. The stock server runs in its own Node process with the app as its working directory, so relative Tailwind paths and Less workers use the same environment as a normal Vite project. The browser can display a new revision while storage is still synchronizing. The harness waits for the final receipt before judging persistence.

## Repeat the comparison

Use Node 24, Rust, Chrome and a Unix checkout. From the repository root, install the pinned app dependencies separately from LivePage. Set `TMPDIR` to a writable local directory. Set `ELECTRON_BIN` to the absolute path of an Electron executable for the extra desktop checks in round five. If it is unset, those columns stay empty.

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

The checks use the same pinned dependency set across the generated projects. The Express cases hydrate fragments. The suite does not package an Electron installer, run a Tauri host, use a native mobile SDK or deploy a full server-rendering framework. It does not measure cold-start latency or memory.

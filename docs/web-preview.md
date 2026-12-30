# Web preview and release checks

## Choose an engine

Start with `livepage dev -d .`. Run `livepage preview --json` to see the active engine and page paths. Use an installed Vite for projects with a development server or custom build logic.

| Engine | Typical inputs | Edit behavior |
| --- | --- | --- |
| `rust` | React or DOM entry, Vue entry, static aliases, local imports, CSS modules and asset URLs | Reuse unchanged modules, prepared styles and npm code. Send changed modules to the page. |
| `html` | Full HTML, named `.htm` pages and nested index pages | Patch text and attributes when the structure permits. Reload changed scripts. |
| `vite` | Computed imports, complex globs, advanced CSS modules, typed HTML entries and project configuration | Build a snapshot with project Vite. Reuse the output for a matching revision and relative base. |
| `vite-dev` | `livepage dev --vite .` or [automatic dev selection](startup.md) with installed project Vite and `index.html` | Keep one project server for the local checkout. Send changed files and deletions after the initial sync. Use the project's hot updates. Production export is a separate build. |
| `project` | A trusted installed project with its own dev or build scripts | Runs in the checkout. The framework owns the page and the file watcher. |

See [native React and Vue support](#react-and-vue-compatibility) for import rules, assets and build settings. See [prepared previews and project scripts](cli.md#cached-previews) for the Vite path.

Automatic detection handles common syntax. It cannot infer arbitrary JavaScript configuration. Select `dev --vite` explicitly for development transforms. The Vite worker runs trusted project code. Its HTTP and hot update connections use loopback. The browser must be on the same machine for this hot update connection. Use the normal service preview for remote viewers. The local HTTP forwarder serves Vite GET requests under `/site/` with a 32 MiB response limit and a 15-second deadline. It does not forward credentials, cookies or application API requests. Restart the session after changes to dependencies, environment, immutable inputs or the configuration.

A Vite config that imports `@tailwindcss/vite` uses the project compiler. This preserves Tailwind 4 imports and theme rules. The native style cache still targets Tailwind 3.

For Vite previews, the viewer recognizes common uses of React Router without `basename` and Vue Router with `createWebHistory()`. It opens the same-origin preview frame at `/` so those routers see the application home. Module requests still use `/site/`. This relies on browser fetch metadata and source detection. Test custom router wrappers, deep links and explicit base paths separately.

Use `livepage build --vite` when a page depends on the project's Vite settings. `livepage build --web` applies a fixed ES2022 preset and ignores project Vite config. For example, a value supplied only by the project's `define` setting will be missing from that preset. `livepage preview --dist dist` serves a finished directory. Neither path publishes the output.

## Inputs, edits and releases

```text
shared template + workspace additions and edits - deleted files
                            |
                  current revision
                  /       |       \
             preview   source ZIP   build -> pinned review and ZIP
```

- [Input discovery](../src/inputs.rs) keeps package metadata, common lockfiles, supported root configuration, HTML and selected additional source inputs outside the editable graph. The graph-only build path checks a fixed set of config names. It does not traverse unrelated source trees for native compilation.
- [The Vite adapter](../scripts/snapshot.mjs) uses a temporary revision tree by default. Local Vite workers can use a sandbox-mounted layer instead. Globs, CSS imports, assets and HTML entries see the same names as the selected revision. The tree links the project's dependency install. A pool keeps no permanent copy per workspace. The local dev worker retains its tree until shutdown. New builds require space for temporary source and public files.
- [Task routes](../src/server/pages.rs) give `tasks/offer.html` priority over a public `offer.html`. Open `/offer.html` or `/tasks/offer.html`. Direct page links subscribe to revision changes without counting as mounted app clients. The reload script stays out of release files.
- The owner source archive includes supported inputs for a rebuild. It omits hidden paths, installed packages and local history. It is a filtered source set. Keep the original repository for custom scripts, other directories, environment files, linked packages and unusual tooling. Reinstall from a reviewed lockfile. Review source before sharing.
- [Public assets](../src/assets.rs) include common images, fonts, audio, video, PDF, WebAssembly, text, JSON, manifests, scripts and styles. Asset bytes have a 64 MiB total limit. Additional project inputs have a separate 64 MiB limit. The editable source budget is unchanged.

## Agent verification

1. Inspect `preview` with `sandbox:true`. Read the current revision, controls, bounds, issues and text. Use the screenshot option when checking layout.
2. Run [click and fill steps](api.md#sandbox-actions) with that revision. Use the returned references to distinguish two controls with the same label. After a partial failure, check `completed` and inspect again before applying any more actions.
3. Use [visual selection](api.md#visual-edits) for a source-backed change. A unique string inside a simple React array map can identify one data row. Preserve the returned revision and hash. With computed data or duplicate labels, edit the actual source.
4. Write the file directly or use the existing edit operation. Verify the new bytes with `after` and the rendered result with `expect`. Inspect the URL for a connected browser separately when diagnosing user-specific errors.
5. Call `build` with the saved revision. Open `reviewUrl` and check `changed` and `removed`. Give the user `downloadUrl` for the pinned release.

The design takes short references from [agent-browser](https://github.com/vercel-labs/agent-browser), structured page observations from [Playwright MCP](https://github.com/microsoft/playwright-mcp), source location context from [React Grab](https://github.com/aidenybai/react-grab) and request diagnostics from [Chrome DevTools MCP](https://github.com/ChromeDevTools/chrome-devtools-mcp). The development worker calls [Vite's server API](https://vite.dev/guide/api-javascript). Livepage exposes these workflows through the existing preview, lint and build tools. It implements a bounded subset of browser actions.

## React and Vue compatibility

The [100-app comparison](../bench/compat/README.md) checks 50 React and 50 Vue applications against stock Vite. Each application reads and writes data through a Node service. See [results by app](../bench/compat/results.csv) for the actual engines before and after each edit.

LivePage can switch to project Vite. Check `livepage preview --json` for the active engine before and after an edit.

The [Chrome comparison](../PERF.md#native-rust-and-vite-compatibility) checks preview, direct edits and production files. Use the native engine for these cases. A standard Vue shell can also point to `src/main.mts` or `src/main.mjs`. For a project with a shared framework install, LivePage checks the resolved dependency directory and the installed React or Vue manifests before using its bundled runtime. Separate installations use their own packages.

- Imports prefer the exact file. A missing `.js`, `.jsx` or `.mjs` import can resolve to TypeScript. An extensionless path checks `.mjs`, `.js`, `.mts`, `.ts`, `.jsx`, `.tsx`, `.json`, then `.vue` before trying the same list under `index`. Keep `.mts` and JSON files in `src/`.
- Use a local `resolve.alias` object with `fileURLToPath(new URL('./src', import.meta.url))` or `path.resolve(__dirname, 'src')`. JSON `paths` mappings in `tsconfig.json`, `tsconfig.app.json` and `jsconfig.json` accept one target per exact name or trailing wildcard. For explicit `resolve.tsconfigPaths: true`, use a single config with complete, local paths. Inherited or partial configuration goes through Vite.
- `import.meta.glob` accepts relative literals, arrays, exclusions, a single `**/` directory match, extension sets such as `./pages/**/*.{ts,tsx}`, eager or lazy loads, named exports, text `?raw` and SVG `?url`. Local lazy imports load from the same bundle. Use Vite for code splitting or arbitrary patterns.
- Static imports preserve the CSS cascade. CSS modules support local classes, `:global(.name)`, selector lists in `:is()`, `:where()`, `:not()` and `:has()`, and nested `@media`, `@supports`, `@layer` and `@container` rules. Use Vite for composition and nested selectors with `&`.
- Relative CSS URLs resolve from the owning stylesheet. Local SVGs and supported media can be inlined. Use `?inline` to request a data URL from an image import. The native inliner checks a 16 MiB budget before each asset.
- `import.meta.env` exposes public `VITE_*` values, `MODE`, `BASE_URL`, `DEV`, `PROD` and `SSR`. The project root can supply `.env`, `.env.local`, `.env.[mode]` and `.env.[mode].local` in increasing priority. Process values have highest priority. Use literal strings for native builds. Only public assignments travel with the Vite cache. Never put secrets in `VITE_*`. Restart the session and regenerate the cache after changing these inputs. Native preview uses development mode and `/`. The client build uses production mode and defaults to `./`. A custom `--base` also sets the value in the exported code. Use Vite for project-specific environment loading and modes.
- A primitive `define` value can replace a free identifier. A relative `new URL(..., import.meta.url).pathname` alias can point to a local file or directory.
- A pair of literal `resolveId` and `load` hooks can supply a self-contained virtual module. A transform can match a filename suffix and replace one literal string in JSX or TSX.
- The native graph uses installed processors on a cache miss for supported standalone Less, SCSS and PostCSS styles. Reusing an unchanged style block avoids that work on the next script edit. Plain Vue CSS modules use the native CSS parser.

Computed settings, complex hooks, external style dependencies and new imports may still require Vite. Use `dev --vite` for projects that rely on arbitrary project code.

## Browser comparison

The comparison used six React fixtures and four build paths in Chrome. A separate running-preview check compared the first five fixtures with stock Vite development. It read the rendered document inside the Livepage frame when applicable.

| Fixture | Stock Vite 8.4 | Default | `--vite` | `--web` |
| --- | --- | --- | --- | --- |
| Basic page | Control | Control | Control | Control |
| Dynamic import | Loaded | Loaded | Loaded | Loaded |
| Glob | `./lazy.ts` | `./lazy.ts` | `./lazy.ts` | `./lazy.ts` |
| Config-defined constant | From config | From config | From config | Missing constant |
| CSS module | RGB 10,20,30 | Same | Same | Same |
| Two HTML inputs | About | About | About | About |

All 24 outputs included the three tested public files. Both Vite modes picked up a new module in a pooled workspace and excluded a removed glob match. The adjacent workspace retained the original page. The [regression suite](../tests/parity.test.mjs) also covers a Vue bootstrap with scoped CSS, a restored source ZIP, hot updates with form state, task routing, form steps and one-row visual edits.

The real React and Tailwind application used its installed Vite 7.3.1. Both project Vite and the web preset emitted 15 files. Chrome rendered the expected heading at 30 px without an uncaught page exception in either build. The check blocked external network calls. It did not exercise backend workflows.

## Measured costs

The 26 December 2026 run used macOS, Node 24.22.2 and Chrome 159.0.8154.113. It used the same prepared React and Tailwind application as the [previous run](sandbox.md#inspection-costs). The application had 40 reachable modules. The second preparation reused all 40 and hit the CSS and vendor caches. The fixture required a non-frozen pnpm install because its dependency specifications differ from the lockfile. Install scripts were disabled. Database credentials were local dummy values.

Each of 20 fresh service starts created 1,000 workspaces sharing a template. One workspace received the inspections and ten edits. A final check switched to a second workspace. The driver ran outside the service. The service had no Node on its executable path. Quantiles use nearest rank. The measured build preceded the final file watcher, local Vite sync and test dependency changes.

| Operation | Samples | Median ms | p95 ms |
| --- | ---: | ---: | ---: |
| Launch to all workspace URLs | 20 | 442.55 | 777.88 |
| Launch to both pool and inspector ready | 20 | 1,045.27 | 8,808.96 |
| First DOM read after readiness | 20 | 35.24 | 44.41 |
| Repeated DOM read | 1,000 | 0.86 | 2.03 |
| FULL sync source save and DOM read | 200 | 20.36 | 65.98 |
| Heading PNG | 20 | 30.67 | 37.98 |
| Resume after 2.3 seconds | 20 | 1.88 | 6.55 |
| Switch to a clean workspace | 20 | 282.89 | 327.20 |
| Process CPU through first read | 20 | 1,280 | 1,450 |
| Process CPU for 50 repeated reads | 20 | 60 | 100 |

First-read maximum was 148.98 ms. One edit and inspection took 104.40 ms. The warm p95 target excludes browser launch, page switches and paint. The slower startup tail needs more work. The previous warm page expired after 1.5 seconds. Keeping it for 3.5 seconds improved the 2.3-second resume p95 from 1,958.12 ms to 6.55 ms at a memory cost.

| Service, Chrome and helpers | Median physical MiB | p95 physical MiB |
| --- | ---: | ---: |
| First read | 187.5 | 189.9 |
| 2.3 seconds after edits and screenshot | 208.7 | 211.4 |
| 4.3 seconds after the workspace switch | 102.5 | 105.9 |

The parked median was 101.6 MiB in the earlier run. The current run shows no parked memory improvement. Summed RSS at the first read and after release was 641 and 392 MiB respectively. It includes shared mappings. These are macOS process measurements. Test pod limits, throttling and restarts on the deployment cluster before setting capacity.

```sh
livepage cache "$APP" --entry src/main.tsx
LIVEPAGE_BROWSER=chrome node scripts/bench-inspect.mjs "$APP" src/main.tsx "$HEADING" 20 --pool --edit src/pages/HomePage.tsx --park
node scripts/bench-clients.mjs
```

The client check used Codex and Claude Code with local protocol fixtures. Both read a user tab, checked the separate sandbox, queried status, ran lint and built a release. One run took 17.05 ms and 9.35 ms respectively for the sandbox call. These are single observations of dispatch and execution. They exclude model inference.

### Editing every workspace

Two additional runs used the final release build, FULL sync and 16 concurrent clients. Each of the 1,000 workspaces received one distinct saved edit and one incomplete draft. Each had a protocol connection. One workspace also had a paired user Chrome tab. Both runs verified all 1,000 saved files after restart and checked that the shared cache stayed unchanged. The incomplete drafts did not persist.

| Operation | Editor API | Direct file write |
| --- | ---: | ---: |
| Save to protocol update, median / p95 ms | 9.58 / 14.10 | 13.17 / 34.28 |
| Save to protocol update, p99 ms | 19.17 | 108.73 |
| Draft to protocol update, p95 ms | 7.57 | 7.80 |
| Paired user tab inspection, p95 ms | 1.74 | 1.27 |
| Service tree CPU for saves and verification, ms | 320 | 330 |
| Service tree physical memory after saves, MiB | 229.2 | 227.8 |
| Separate user browser physical memory, MiB | 189.4 | 192.4 |
| Restart through reopening 1,000 workspaces, ms | 249.37 | 319.59 |

Protocol delivery excludes paint. The driver checked the rendered heading in the paired tab. Its 30 checks per run reported no issues. These two runs are single batches. They do not describe 1,000 simultaneous Chrome tabs.

```sh
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs "$APP" src/main.tsx src/pages/HomePage.tsx "$HEADING" 1000 --paired
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs "$APP" src/main.tsx src/pages/HomePage.tsx "$HEADING" 1000 --paired --files
```

## Deployment boundaries

Use this for trusted web workspaces that pass the relevant template and browser checks. Retain a host for authentication, dependency installation, environment updates, queued build jobs, retries, cancellation, publishing and rollback. Retain specialist workers for Metro and device diagnostics, Expo capabilities and prebuild, Taro mini-program development and native build pipelines. The [platform build commands](cli.md#platform-builds) invoke installed SDKs or project scripts. There is no legacy service protocol or CDN client.

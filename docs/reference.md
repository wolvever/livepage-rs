# Livepage reference

Use [the v2 API](api.md) from a sandbox and [the CLI](cli.md) from a checkout. For the fastest feedback, open a preview once, keep it connected and send edits to that workspace. The agent can also write files directly. A rendered revision can be ahead of its saved checkpoint.

## Build, preview and visual editing

| Source or target | Build output | Preview | Visual editing |
| --- | --- | --- | --- |
| React JSX, TSX or JSX in JavaScript | Native client and chunks. Static or hydrated output for renderable components. Vite options below | Live components or a supported `createRoot` entry | JSX source ranges, including components that forward the source marker to the DOM |
| Vue 3 single-file component | Native client and chunks. Static and hydration for a component entry. Vite options below | Live `.vue` or [simple Vue bootstrap](startup.md) with inline template, script or script setup, plain or scoped CSS | Native elements inside the template |
| DOM JavaScript or TypeScript | Native client and chunks | A default function that receives the mount element and can return cleanup code | Inspect the DOM. Edit the script directly |
| Full HTML and multipage sites | Client mode copies documents, scripts, styles and supported assets | Browser frame. Text and attributes can update in place. Script or structural changes can reload the document | Literal HTML elements and attributes |
| Tailwind 3 and npm dependencies | CSS and vendor assets shared by template. New imports or unindexed utilities can run the full tools | Live in the supported entries above | Edit class lists or source. No general CSS rule editor |
| Project Vite and fixed web preset | `--vite` loads project configuration. `--web` uses fixed ES2022 settings and installed integrations | Use `dev --vite` for local hot updates or `preview --dist DIR` for a static output | Use the source workflow above when supported. Built files have no source mapping for edits |
| Browser-only editor | `build ROOT --entry ENTRY --target browser --outDir OUT` for module projects with the WebAssembly artifacts installed | Static host with an in-page compiler. Re-export for new npm exports or Tailwind utilities | Browser edit API and local storage. No host file or paired-tab tools |
| Expo and Taro | Local SDK export or project script. See targets below | Serve a static web output if compatible | No device or mini-program editor |
| Cocos, Android, iOS and other native projects | Project build scripts | No emulator. A static web export can be served | No native visual editing |
| Other frameworks | Use an installed Vite build when supported, or supply prebuilt files | Static files, or a compatible HTML or DOM entry | No framework-specific source mapping |

The native graph handles static imports and one entry. [Automatic selection](web-preview.md) routes dynamic imports, globs and CSS modules to installed Vite. Use the Vue component itself as the entry for a Vue starter. External SFC blocks, template preprocessors and CSS modules require a different build path. Static rendering and hydration need server-renderable components and installed dependencies. A production build does not run a persistent SSR server.

For a visual edit, use the [owner API](api.md#visual-edits). Choose a viewer and send `action:"locate"` with a selector or `action:"selection"` after a user selects an element. Include the returned `target` with the current `base`, `field` and `value`. Use `GET /v2/editor/draft` to review unsaved changes.

| Field | Source operation |
| --- | --- |
| `text` | Replace one literal text node |
| `class`, `style` | Replace the class list. JSX uses `className` |
| `href`, `link`, `src`, `image` | Set an attribute. Use `image` on an image element |
| `icon`, `video`, `map` | Replace an icon with an image, set video source and optional poster, or update an iframe URL or supported JSX map options |
| `copy`, `delete` | Duplicate or remove a source element. Copy rejects duplicate IDs and keys |

Stale targets fail. Shared instances require `scope:"all"`. Edit dynamic expressions, computed attributes and list data in source. Changes to generated DOM alone cannot persist. See [source selection](../scripts/selection.mjs).

## CLI

Use `livepage -C DIR COMMAND --json` to select a checkout and get structured output. With no command, Livepage runs `dev`.

| Command | Purpose |
| --- | --- |
| `dev [DIR...] [-d] [--entry FILE] [--port N] [--vite] [--cache FILE]` | Watch and warm each project. Use `--cache` with one Vite checkout. Use `-d` for background work |
| `preview [CSS]` | Status or a DOM check. Use `--expect TEXT`, `--sandbox`, `--steps JSON`, `--viewer ID`, `--route PATH`, `--wait MS` or `--screenshot FILE.png`. Use `--connect` or `--disconnect ID` for tab pairing and `--dist DIR [--port N]` for a static server |
| `lint [FILE or DIR]` | Check saved files. See [rule filters](inspection.md#check-source-code) |
| `build [DIR]` | Write `dist/`, `--outDir DIR` or `--zip FILE`. See [build options](cli.md#files-zips-and-vite) |
| `stop [DIR]` | Close one dev session |
| `cache [DIR] [--deps DIR] [--vite] [--outDir DIR] [--refresh]` | [Build the project cache](vite-workspaces.md#create-a-reusable-cache). Use `--deps` to [share locked installs](cli.md#reuse-dependencies-across-separate-checkouts). Import a Vite cache with `--from FILE`, `--from s3://bucket/key`, `--from bos://bucket/key` or `--from -`. |
| `serve [DIR] [--entry FILE]` | Serve the checkout. Use `--workspace` for the first workspace, `--pool` for an unassigned pool or `--cache PATH` to select a cache and open the first workspace. |
| `mcp [--source]` | Stdio tools. Optional remote source access |

## HTTP and WebSocket routes

See the [control API](api.md) for requests, scopes, editor and viewer operations and workspace lifecycle.

### Browser and file delivery

| Method and route | Purpose |
| --- | --- |
| GET `/connect`, POST and DELETE `/v2/connect` | Pairing page, one-use invitation exchange, browser disconnect. The browser sends raw invitation or viewer text and its origin |
| GET `/`, `/vendor.js`, `/app.js`, `/template.json` | Preview shell, dependency code, runtime and initial page data |
| GET `/site/{*name}`, `/{*name}` | HTML project files and public assets |
| WS `/events`, `/actions/{key}/{id}` | Initial frame and updates with receipts, and separate viewer actions |
| GET `/mapped/{key}/{rev}` | Source markers for the selected viewer |
| GET `/review/{key}/{rev}/{mode}/{*name}`, `/download/{key}/{base}` | Pinned review files and ZIP. Download accepts an optional mode for local viewers |
| GET `/v2/editor/source.zip` | Owner-only source archive |
| GET `/`, `/{*path}` on the static preview port | Built files only, including index documents and fallback for HTML routes |

## MCP, browser and Rust APIs

- MCP supports `initialize`, `ping`, `tools/list` and `tools/call`. The default tools are `preview`, `lint` and `build`. `mcp --source` adds `read` and `edit`. [Schemas](../src/interface.rs)
- The live page exposes `window.livepageInspect(query)`. The browser export provides `await window.livepage.ready`, `edit(request)`, `state()` and `patch()` on `window.livepage`. The WebAssembly class exposes `new Session(entry, manifest)`, `source(path)`, `edit(json, sfc)` and the generated `free()`. [Browser editor](../web/browser.js)
- The [Rust library](../src/lib.rs) exports `compile`, `valid_name`, `Imports`, `Unit`, `Change`, `Edit`, `Patch`, `Sfc`, `MAX_BYTES` (4 MiB) and `MAX_FILES` (4,096). [Draft](../src/draft.rs) supports `apply`, `is_open`, `text`, `shared_text`, `template_text`, `contains` and `names`. Native builds also provide `Draft::sha256`. [Graph](../src/graph.rs) supports `new`, `apply`, `freeze`, `is_shared`, `restore`, `render`, `render_from` and `render_next`. Use `Snapshot::delta` for module changes.

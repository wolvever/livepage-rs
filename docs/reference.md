# Livepage reference

Use [the v1 API](api.md) from a sandbox and [the CLI](cli.md) from a checkout. For the fastest feedback, open a preview once, keep it connected and send edits to that workspace. The agent can also write files directly. A rendered revision can be ahead of its saved checkpoint.

## Build, preview and visual editing

| Source or target | Build output | Preview | Visual editing |
| --- | --- | --- | --- |
| React JSX or TSX | Native client and chunks. Static or hydrated output for renderable components. Vite options below | Live components or a supported `createRoot` entry | JSX source ranges, including components that forward the source marker to the DOM |
| Vue 3 single-file component | Native client and chunks. Static and hydration for a component entry. Vite options below | Live `.vue` entry with inline template, script or script setup, plain or scoped CSS | Native elements inside the template |
| DOM JavaScript or TypeScript | Native client and chunks | A default function that receives the mount element and can return cleanup code | Inspect the DOM. Edit the script directly |
| Full HTML and multipage sites | Client mode copies documents, scripts, styles and supported assets | Browser frame. Text and attributes can update in place. Script or structural changes can reload the document | Literal HTML elements and attributes |
| Tailwind 3 and npm dependencies | CSS and vendor assets shared by template. New imports or unindexed utilities can run the full tools | Live in the supported entries above | Edit class lists or source. No general CSS rule editor |
| Project Vite and fixed web preset | `--vite` loads project configuration. `--web` uses fixed ES2022 settings and installed integrations | Serve built files with `preview --outDir DIR`. Native live mode requires a supported entry | Use the source workflow above when supported. Built files have no source mapping for edits |
| Browser-only editor | `browser ROOT ENTRY OUT` for module projects with the WebAssembly artifacts installed | Static host with an in-page compiler. Re-export for new npm exports or Tailwind utilities | Browser edit API and local storage. No host file or paired-tab tools |
| Expo and Taro | Local SDK export or project script. See targets below | Serve a static web output if compatible | No device or mini-program editor |
| Cocos, Android, iOS and other native projects | Project build scripts | No emulator. A static web export can be served | No native visual editing |
| Other frameworks | Use an installed Vite build when supported, or supply prebuilt files | Static files, or a compatible HTML or DOM entry | No framework-specific source mapping |

The native graph handles static imports and one entry. Use the Vue component itself as the entry for a Vue starter. External SFC blocks, template preprocessors and CSS modules require a different build path. Static rendering and hydration need server-renderable components and installed dependencies. A production build does not run a persistent SSR server.

For a visual edit, call `preview` to choose a viewer. Use `verify` with `action:"locate"` and a selector, or `action:"selection"` after a user selects an element. For a source-only lookup use `locate` with a path, tag and zero-based index. Pass the returned `target`, current `base`, `field` and `value` to `edit`. Use MCP `diff` or `POST /v1/diff` to check a draft before saving. For example, after opening a viewer and selecting a unique heading at revision 0, run

```sh
target=$(livepage verify '{"base":0,"selector":"h1","action":"locate"}' --json | jq -ce .target)
jq -n --argjson target "$target" '{base:0,target:$target,field:"text",value:"Welcome"}' | livepage edit -
livepage page h1
```

| Field | Source operation |
| --- | --- |
| `text` | Replace one literal text node |
| `class`, `style` | Replace the class list. JSX uses `className` |
| `href`, `link`, `src`, `image` | Set an attribute. Use `image` on an image element |
| `icon`, `video`, `map` | Replace an icon with an image, set video source and optional poster, or update an iframe URL or supported JSX map options |
| `copy`, `delete` | Duplicate or remove a source element. Copy rejects duplicate IDs and keys |

Stale targets fail. Shared instances require `scope:"all"`. Edit dynamic expressions, computed attributes and list data in source. Changes to generated DOM alone cannot persist. See [source selection](../scripts/selection.mjs).

## CLI

Use `livepage -C DIR COMMAND --json` to select a checkout and get structured output. With no command, Livepage runs `dev`. For a remote workspace inside the sandbox, set `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` on the control process. Keep credentials private.

| Command | Operation |
| --- | --- |
| `help`, `-h`, `--help` | Print usage |
| `dev [DIR...]`, `daemon [DIR...]` | Watch and warm folders in the foreground or background. Options include `--entry FILE` and `--port N` for a single folder |
| `warm [DIR] [--entry FILE] [--refresh]`, `warm ROOT ENTRY [--refresh]` | Prepare or refresh the cache |
| `serve ROOT [ENTRY]`, `pool ROOT ENTRY` | Start a private workspace service or a template pool |
| `preview [DIR] [--outDir DIR] [--port N]` | Print the live URL or serve the output directory |
| `pair`, `unpair VIEWER` | Invite or disconnect a browser |
| `state [DIR]`, `stop [DIR]` | Read status or stop one dev session |
| `edit FILE [OLD NEW]`, `edit JSON` | Replace one exact match, read full source from stdin or send [guarded edits](api.md#exact-source-edits) |
| `save`, `restore`, `source` | Use the current revision by default. Pass JSON to specify a base or checkpoint |
| `page [SELECTOR]`, `screenshot [FILE.png] [--selector CSS]` | Inspect a live tab or capture a PNG in a separate Chrome session |
| `verify JSON`, `locate JSON`, `comments JSON` | Run a viewer action, resolve source, or read or add notes on a pinned build |
| `lint [DIR or FILE]`, `check [DIR or FILE]` | Run project checks. Options are `--tool NAME`, `--config NAME=PATH`, `--ignore RULE`, `--path FILE`, `--severity all\|error\|warning`, `--limit N`. Tools include TypeScript, Biome, ESLint and ast-grep |
| `build [DIR] [--entry FILE] [--outDir DIR or --zip FILE] [--base URL] [--web or --vite]` | Export deployable files, defaulting to `dist/`. No upload |
| `build JSON` | Return the pinned manifest and links |
| `build ROOT ENTRY OUT [MODE]` | Explicit file export to an empty directory |
| `build [DIR] --target NAME [--outDir DIR]` | Run a local SDK or script |
| `browser ROOT ENTRY OUT` | Export the browser editor |
| `mcp` | Serve MCP over standard input and output |

For JSON operations, use a single JSON object argument or `-` to read JSON from stdin. SDK targets are `expo`, `expo-web`, `expo-android`, `expo-ios`, `taro`, `taro-h5`, `taro-weapp`, `cocos`, `native`, `android` and `ios`. An installed project script named `build:NAME` takes precedence. Cocos and native targets require one. Expo exports bundles and assets. See [platform requirements](cli.md#platform-builds).

## HTTP and WebSocket routes

Control requests use the loopback port, a bearer token and JSON for POST. Keep the pool token separate from workspace tokens. Use [the pairing flow](api.md) for a browser outside the sandbox.

| Method and route | Purpose |
| --- | --- |
| POST `/v1/workspaces`, DELETE `/v1/workspaces/{id}` | Pool only. Create with optional `files`, reopen by `id`, or close and retain history |
| GET `/v1/state` | Current, saved and displayed revisions, errors and clients |
| POST `/v1/preview`, `/v1/pair`, `/v1/unpair` | Get URL and viewer state, invite a tab or revoke a viewer |
| POST `/v1/inspect`, `/v1/files` | Inspect the graph or paginated source, expose selected paths |
| POST `/v1/edit` | Use `path` with `old` and `new` or an `edits` array. For file batches or a visual target, supply `base` with `changes` or `target`. Source values accept text, null for removal, `{find,replace}` or `{append,tail}`. Use `draft:true` for streaming or `dryRun:true` to calculate a diff |
| POST `/v1/diff`, `/v1/save`, `/v1/restore` | Supply `base`. Restore with `revision` for undo or omit it to discard drafts |
| POST `/v1/page`, `/v1/check` | Read a viewer, request a temporary PNG with `screenshot:true`, or run lint checks |
| POST `/v1/verify`, `/v1/locate` | Supply `base`. Viewer actions include `read`, `click`, `locate`, `selection`. Source lookup can run without a browser |
| POST `/v1/build` | Pin a saved `base` and return file hashes, changed and removed names, review and download links. Optional `known` maps filenames to hashes |
| POST `/v1/bundle` | Download a complete ZIP for `base`. Supports `baseUrl`, `web` or `vite` |
| POST `/v1/source`, `/v1/comments` | Request saved files or read and append review comments for `base` |

Build modes are `client` (default), `chunks` (per module), `static` (prerender), `hydrate` (interactive prerender), `web` (fixed preset) and `vite` (project configuration). A successful draft or a browser receipt does not confirm a save. Check `error` and compare `savedRevision` to the intended revision. See [recovery and storage](workspaces.md).

### Browser and file delivery

| Method and route | Purpose |
| --- | --- |
| GET `/connect`, POST and DELETE `/v1/connect` | Pairing page, one-use invitation exchange, browser disconnect. The browser sends raw invitation or viewer text and its origin |
| GET `/`, `/vendor.js`, `/app.js`, `/template.json` | Preview shell, dependency code, runtime and pool snapshot |
| GET `/site/{*name}`, `/{*name}` | HTML project files and public assets |
| WS `/events`, `/actions/{key}/{id}` | Initial frame and updates with receipts, and separate viewer actions |
| GET `/mapped/{key}/{rev}` | Source markers for the selected viewer |
| GET `/review/{key}/{rev}/{mode}/{*name}`, `/download/{key}/{base}` | Pinned review files and ZIP. Download accepts an optional mode for local viewers |
| GET `/source.zip` | Owner-only source archive |
| GET `/`, `/{*path}` on the static preview port | Built files only, including index documents and fallback for HTML routes |

### Other local routes

The pool also accepts POST `/workspaces` and DELETE `/workspaces/{id}`. Workspace routes include GET `/state` and POST `/check`, `/page`, `/verify`, `/locate`, `/preview`, `/inspect`, `/files`, `/edit`, `/save`, `/restore`, `/diff`, `/comments`, `/source` and `/bundle`. POST `/release` pins a manifest like v1 build. POST `/build` returns changed file contents. POST `/stop` exists only for dev and daemon sessions.

## MCP, browser and Rust APIs

- MCP supports `initialize`, `ping`, `tools/list` and `tools/call`. Its 18 tools are `state`, `preview`, `pair`, `unpair`, `inspect`, `files`, `edit`, `diff`, `save`, `restore`, `locate`, `verify`, `page`, `screenshot`, `check`, `build`, `source` and `comments`. [Schemas](../src/agent.rs)
- The live page exposes `window.livepageInspect(query)`. The browser export provides `await window.livepage.ready`, `edit(request)`, `state()` and `patch()` on `window.livepage`. The WebAssembly class exposes `new Session(entry, manifest)`, `source(path)`, `edit(json, sfc)` and the generated `free()`. [Browser editor](../web/browser.js)
- The [Rust library](../src/lib.rs) exports `compile`, `valid_name`, `Imports`, `Unit`, `Change`, `Edit`, `Patch`, `Sfc`, `MAX_BYTES` (4 MiB) and `MAX_FILES` (4,096). [Draft](../src/draft.rs) supports `apply`, `is_open`, `text`, `shared_text`, `template_text`, `contains` and `names`. [Graph](../src/graph.rs) supports `new`, `apply`, `freeze`, `is_shared`, `restore`, `render`, `render_from` and `render_next`. Use `Snapshot::delta` for module changes.

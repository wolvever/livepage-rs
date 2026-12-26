# Editing and recovering a workspace

Use `dev` or `daemon` for a checkout. Use `serve ROOT ENTRY` for an explicit HTTP session. Choose `pool` when several agents start from the same immutable project. Run trusted projects only. The local server is a development tool. Run untrusted code in a separate isolated environment.

## What gets saved

| Action | Result |
| --- | --- |
| A valid edit with no temporary tail | Save before returning success. Check `savedRevision`. |
| A syntax error or unfinished tail | Keep work in memory. Keep the last successful view if compilation failed. |
| A valid intermediate edit with `draft: true` | Render without saving. Use this for streaming HTML or other intermediate content that parses successfully. |
| `save` at the current revision | Persist the full pending batch if it is complete. |
| `restore` with only `base` | Discard the current draft. |
| `restore` with `base` and `revision` | Restore a saved checkpoint as a new revision. To redo, restore a later checkpoint. |
| A stale request, invalid path or failed write | Return an error. Reinspect before retrying. |

A successful compile only checks the source transformation and import graph. Use [check and page](inspection.md) to run the project checks and inspect the rendered page. Run the project tests separately. Review the displayed revision before a browser action.

### Why SQLite

The compiler reads source files and a disposable build cache. A disk build or `warm` needs no workspace database. Rendering a page also needs no database server.

The editor needs durable revision numbers and a way to undo a partial update across files. With a read-only template there is nowhere to put private changes in the template itself. One embedded SQLite file stores the change history for the pool. It also holds review notes, pinned manifests and their shared assets. An untouched workspace needs no private copy of the template. Losing that file can lose saved work. Losing the build cache only costs a rebuild.

### Local projects

The server compares original bytes before replacing files. A SQLite journal under `.livepage/` records the prior version before the first replacement. On a fresh database, SQLite creates the schema in the same transaction as the first undo record or direct checkpoint. A local save prepares and syncs temporary files while SQLite writes the undo record. Only then does Livepage recheck the source and rename the files. It commits the version and clears the undo record together. If an update fails, the server rolls back. On restart it checks the journal before serving. An unrelated program can observe intermediate files during a batch. The editor rejects conflicting bytes instead of silently applying a stale save. A disk watcher follows ordinary filesystem edits.

### Shared templates

Each pool uses one database in the sibling directory `.livepage-workspaces` by default. One process shares source, transformed modules, vendor output, CSS and the initial preview. Creation of an untouched workspace makes no private source tree. For each changed path the database records a deletion, a new file or the changed span of an existing file. Spans refer to the immutable template. A short file or a large rewrite can use a full replacement. Earlier revisions stay available for undo. Reopening combines those changes with the original read-only files. Keep the same absolute template path, entry, source version and storage directory. A fresh pool administrator can reopen a workspace with its ID. Each session has new URLs and credentials.

Set `LIVEPAGE_STORE` to select a private writable directory. Pools use SQLite WAL with `synchronous=FULL` on every connection. SQLite syncs the log at commit. Local projects use FULL too. No environment variable is needed. The guarantee depends on the operating system and storage device honoring sync requests. New local databases start with a reusable rollback journal. Existing databases reopen through SQLite WAL. A direct edit can appear in the browser before the checkpoint completes. Wait for the expected `savedRevision` before stopping the service. Workspaces and releases have no automatic time limit. Closing a listener retains history. Keep the database, WAL and any backups private. Stop the service before moving them.

### Browser-only exports

The standalone editor stores completed changes in local storage. It keys them by origin, path and export version. Wait for `window.livepage.ready` before editing. A temporary tail or `draft: true` stays in memory. Use `window.livepage.patch()` to copy the latest overlay out of the browser. The browser's quota and site-data retention settings apply. Browser storage does not update the host filesystem.

## Inspect and edit

Use the same operations through `livepage`, stdio MCP or authenticated HTTP. Point `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` at one workspace. The example assumes the original React example is open in a clean disposable project. Open its `previewUrl` in a browser.

```sh
livepage preview '{"waitMs":2000}' --json
livepage verify '{"base":0,"selector":"button","action":"click","expect":"Count 1"}'
target=$(livepage verify '{"base":0,"selector":"h1","action":"locate"}' --json | jq .target)
request=$(jq -nc --argjson target "$target" '{base:0,target:$target,field:"text",value:"Welcome"}')
livepage edit "$(echo "$request" | jq '.dryRun=true')"
livepage edit "$request"
livepage preview '{"waitMs":2000}' --json
livepage verify '{"base":1,"selector":"h1","expect":"Welcome"}'
livepage build '{"base":1,"mode":"chunks"}' --json
```

If two previews are open, pass one of the IDs returned in `preview.viewers` as `viewer`. Supply `route` to check the current pathname. Use `after` to inspect another selector after a click. The result includes a short text excerpt, visibility, the route and recent asynchronous errors. A viewer must be open on the local preview URL with controls enabled.

The Select button lets the user pick an element. Read it via `verify` with `action:"selection"`. Starting selection may remount components. Source markers exist only in the inspection view. The normal viewer never receives the edit credential. A source-only agent can call `locate` with `base`, `path`, `tag` and a zero-based `index`. The response includes byte offsets. Pass the complete opaque target to `edit`.

Direct edits support a single literal text node or the `class`, `href` or `src` attribute. Class edits replace the complete literal class list. Dynamic bindings, ambiguous matches and stale targets require a fresh selection or a source patch. Repeated elements require an explicit `scope:"all"` when the change belongs to the shared definition. An individual data row must be changed at its owner.

## Build and review

| Mode | Output |
| --- | --- |
| `client` | Client-rendered app or a plain HTML site. |
| `chunks` | Separate module scripts with stable names. Send `known` hashes and remove any returned `removed` paths. |
| `static` | Populated HTML and CSS. Use a default React or Vue component that supports server rendering. |
| `hydrate` | Populated HTML plus the JavaScript that attaches interactivity. |
| `vite` | Use the project's installed Vite and configuration. The app needs an HTML entry. |

Use `livepage build ROOT ENTRY OUTPUT MODE` for a disk project. For a pool use the JSON build operation. Build results give a live preview link, a read-only review URL and a downloadable ZIP. Each release stores assets by content hash. A later edit keeps the reviewed bytes intact for the session. A new listener needs fresh links. Attach feedback with `comments` and a saved `base`. Include a `comment` object with `text` and optional route, viewport, selection or screenshot reference. Omit the object to list comments.

The authenticated source ZIP contains editable source files only. It excludes the install, credentials in dotenv files, generated output and history. Keep a copy of the base project, package manifest and lockfile to reproduce the install.

```sh
curl -fsS -H "Authorization: Bearer $LIVEPAGE_TOKEN" "${LIVEPAGE_URL}source.zip" -o source.zip
```

Use an HTML entry for a directory site. The preview preserves compatible DOM edits and reloads scripts when they change. A typed module script can trigger a Vite build. The native compiler also tries the project Vite configuration when a local import cannot resolve and the project includes Vite and an HTML entry. Generated Vite markup does not carry editable source markers. Use source edits there. Common image and font assets load from `public/` or an HTML directory, with a 64 MiB limit. JSON file maps use base64 for binary assets. ZIPs contain the original bytes.

## Benchmark

This section records the earlier baseline at `c8b5691`. See [the follow-up measurements](inspection.md#benchmark) for the current implementation.

On 26 December 2026, one Rust process served 1,000 simultaneous workspaces from one 1,007,404-byte snapshot. The read-only React 18 project had 74 TSX files, 40 reachable modules, Tailwind 3, React Router, Lucide and Supabase. Each workspace changed a different heading value in the same 8,346-byte module. All 3,000 saved versions matched byte for byte after restart. None of the 3,000 temporary tails survived.

| Prepared template, 1,000 workspaces | Median of three runs |
| --- | ---: |
| Launch to all workspace URLs | 248.42 ms |
| Launch through all state checks | 532.15 ms |
| Create one workspace, p50 / p95 | 2.04 / 5.96 ms |
| Save and receive a patch, p50 / p95 | 18.09 / 27.30 ms |
| Stream and receive a draft patch, p50 / p95 | 12.32 / 20.20 ms |
| Restart to all saved workspaces open | 661.13 ms |
| Idle service | 13.0 MiB |
| Service after 1,000 saves | 70.9 MiB |
| Service and Chrome after saves | 264.0 MiB |
| Service, Chrome and test driver after saves | 646.7 MiB |
| Service with 1,000 drafts open | 83.2 MiB |
| Service and Chrome with drafts open | 300.6 MiB |
| Service, Chrome and test driver with drafts open | 700.8 MiB |
| Peak physical memory of the Rust process through drafts | 83.2 MiB |
| Database and side files after shutdown | 6.25 MiB |

The load driver used 16 concurrent requests and 1,000 WebSocket clients. One real Chrome tab checked the initial and updated heading, a 30 px computed font size, 42 SVGs and one input. The patch timings end when the client has both the HTTP result and the WebSocket update. They exclude browser paint. The Rust peak uses the operating system’s process high water mark. All other memory values are physical footprint samples and can miss short peaks.

The host was an Apple M1 with 16 GiB, macOS 26.5.1, Node 24.22.2 and Chrome 159.0.8154.113. A fresh database used normal synchronization on an external SSD for each run. Package installation and template preparation were outside the measured interval. The template hash stayed unchanged. See [how to reproduce the pool benchmark](../README.md#checks).

### Visible edits and incremental output

A second set of runs left 999 workspaces idle and edited the remaining one in Chrome. Each run used five warm-up changes and 40 measured changes. Each cell is the median of three runs. The controls column includes the preview toolbar with source selection inactive.

| Measurement | Plain page | With controls |
| --- | ---: | ---: |
| Edit to heading in the DOM, p50 / p95 | 5.05 / 6.03 ms | 5.49 / 12.18 ms |
| Edit through two animation frames, p50 / p95 | 33.06 / 33.70 ms | 32.94 / 35.12 ms |
| First build with module chunks | 8.26 ms | 14.78 ms |
| Incremental release manifest | 3.49 ms | 8.03 ms |
| Full ZIP download | 23.15 ms | 39.58 ms |
| New Tailwind utility after idle | 1,039 ms | 1,046 ms |

The heading edit changed one 15,719-byte module in a 1,037,626-byte build. Two animation frames approximate paint. The Tailwind test changed the computed heading font size from 30 px to 37 px after a 2.3 s pause. This includes restarting the CSS helper. The machine also ran unrelated builds, so use these timings as observations for this project.

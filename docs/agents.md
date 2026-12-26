# Five rounds of agent workflow tests

The harnesses separate local tool latency, Chrome receipts and model execution. Run them from the repository root after building the release binary and installing the project packages.

## Claude Code and Codex

Start in a trusted checkout with the Livepage binary on your PATH. Start the daemon and open the invitation in Chrome. To register the server, choose the command for your client. Each command pins the current directory. Use a distinct server name for each project if you share a client configuration.

```sh
livepage dev -d
livepage preview --connect

claude mcp add --scope local livepage -- livepage -C "$PWD" mcp
codex mcp add livepage -- livepage -C "$PWD" mcp
```

The invitation expires after 60 seconds. Open it in the Chrome tab you want to share. The tab loads the project's preview. Keep the printed viewer ID. The agent can read this tab's rendered text, controls, computed styles and errors. It cannot access unrelated tabs or click through the default MCP tools. The host can run `livepage preview --disconnect ID`, or the user can select **Disconnect agent** in the tab. For a sandbox with a separate user machine, configure the [public preview origin](api.md#across-the-sandbox-boundary) first.

For a shared service pass `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` to the server process. Use the workspace's `agentToken` and omit `-C`. Use neither the owner nor pool token for agent calls. Prefer ordinary checkout edits. Only enable `mcp --source` if remote exact replacements are needed.

A short instruction for the coding agent is usually enough.

> Edit files normally. Call Livepage preview with a CSS selector and expected text. If the user has connected a tab, pass its viewer ID. Use screenshots for a visual check of the sandbox page. Use lint to check the saved revision. Use build to get a downloadable ZIP and keep its ID for the next build.

Use `{"sandbox":true,"selector":"h1"}` for an independent check. [Repeated sandbox checks](sandbox.md) share page state during a burst. To diagnose a user report, request status first. Match the tab ID and revision in `diagnostics`. Compare the same selector on the connected tab and inside the sandbox. Check the browser version, viewport and issues before editing source.

For a named tab, call `preview` with `{"viewer":"ID","selector":"h1","expect":"Welcome"}`. With no arguments, `preview` lists connected viewers. A DOM result omits duplicate discovery fields. The HTTP interface keeps the full result. A pending MCP lint call allows other requests to complete. Match replies by JSON-RPC ID.

### Installed client check

```sh
node scripts/bench-clients.mjs
```

This local test uses a disposable project and client profiles. It changes one heading in a connected Chrome tab. Each client checks the changed heading in that tab, the original heading in the sandbox and the reported browser version. The test also requires the missing-rule diagnostic from lint and a pinned build link. It revokes the viewer after the test. Codex uses its app server. Claude Code uses a loopback Messages fixture that drives a fixed sequence of real MCP calls. This measures client and tool behavior. It excludes model inference and makes no changes to your client configuration.

Three runs per client used the same release build on the M1. Times are medians in milliseconds. Setup includes starting the client and discovering the server after the browser connected. Each client uses a different protocol, so compare a client with its own later runs.

| Client | Setup | Read paired heading | Lint with no rules | Build |
| --- | ---: | ---: | ---: | ---: |
| Claude Code 2.1.339 | 1,748 | 67.97 | 22.03 | 12.98 |
| Codex CLI 0.156.0 | 1,456 | 6.15 | 2.47 | 10.80 |

One Codex build took 165 ms. No tool ran against a personal Chrome profile.

See [the latest browser and CPU comparison](sandbox.md) for the current implementation.

## Previous five performance changes

1. **Source reads and edits.** Keep a file's SHA-256 until that file changes. Shared files compute the digest once. Page through ASCII directly and retain character offsets for Unicode.
2. **Builds and downloads.** Reuse a pinned release while its frame is live. SQLite still holds durable pins for older revisions and restarts. Serve the existing HTML and JS buffers and release the project lock before ZIP creation.
3. **Lint.** Check for rules in Rust. A project with no rules returns a diagnostic without starting Node. Reuse the adapter for bursts and run the configured tools each time.
4. **Browser.** Read the selected viewer immediately. With no open viewer, reuse the browser for a burst and close each context after the request. Stop the worker after 1.5 seconds idle. Use `expect` or `waitMs` for asynchronous content.
5. **MCP.** Keep source operations ordered while a lint call is pending. Return only the relevant tab details when a selector matches. The three default tool definitions fell from 1,545 to 1,437 bytes of compact JSON. The paired heading result in the client test fell from 567 to 337 bytes.

### HTTP and browser timings

```sh
node scripts/bench-api.mjs --typescript
```

This needs the release binary, project dependencies, Chrome and `tsc` on the project or shell path. Omit `--typescript` to skip the compiler. Use `--no-browser` to skip inspection. The test starts a disposable pool with the React and Tailwind example and an extra 1 MiB source file outside the import graph. TypeScript 6.0.3 checks only that file. Time includes local HTTP and response transfer. The source read starts at character 768,000. The editor action reads the heading. The screenshot captures the heading in a fresh Chrome context. A paired read checks a specific open Chrome tab.

The table compares release builds against `bbe5eaf` on an Apple M1 with Node 24. Each column shows the median of three runs, in milliseconds. Each run computes its own percentiles. For one sample per run the p50 column shows the median of the three individual calls. The table omits p95 for fewer than ten samples per run. Other processes were active on this machine. Small differences and launch times can vary substantially.

| Operation | Calls per run | Before p50 | After p50 | Before p95 | After p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Create workspace | 30 | 0.84 | 0.80 | 2.29 | 2.18 |
| Close workspace | 30 | 1.24 | 1.29 | 2.57 | 2.29 |
| Preview status | 30 | 0.65 | 0.88 | 1.60 | 1.79 |
| List files | 30 | 0.80 | 0.76 | 1.91 | 1.52 |
| Read page near end of 1 MiB file | 30 | 1.48 | 0.85 | 2.71 | 1.61 |
| Confirm write with `after` | 30 | 1.96 | 0.77 | 3.11 | 1.78 |
| Lint with no rules | 10 | 90.75 | 0.88 | 109.38 | 1.73 |
| TypeScript check | 3 | 620.43 | 541.99 | — | — |
| Save source edit | 10 | 1.82 | 1.92 | 2.72 | 2.87 |
| Find visual target | 10 | 3.02 | 3.89 | 245.61 | 223.07 |
| Stream draft | 30 | 1.18 | 1.25 | 2.15 | 2.52 |
| Read draft diff | 30 | 0.75 | 0.77 | 5.15 | 4.25 |
| Save draft | 1 | 1.94 | 2.09 | — | — |
| Unchanged build with `since` | 30 | 0.88 | 0.84 | 1.86 | 1.29 |
| Deployment ZIP | 30 | 1.12 | 1.08 | 2.00 | 1.82 |
| List comments | 30 | 0.76 | 0.75 | 1.50 | 1.69 |
| Fetch review vendor script | 30 | 0.98 | 1.04 | 1.88 | 1.92 |
| Fetch pinned ZIP | 30 | 1.02 | 1.01 | 2.58 | 1.90 |
| Download source ZIP | 10 | 3.89 | 2.98 | 13.38 | 19.24 |
| Expose editable file | 1 | 5.14 | 5.45 | — | — |
| Restore revision zero | 1 | 78.37 | 29.52 | — | — |
| First DOM inspection | 1 | 1,447.50 | 792.40 | — | — |
| Repeat DOM inspection | 5 | 1,388.07 | 99.66 | — | — |
| First PNG | 1 | 2,566.60 | 961.97 | — | — |
| Repeat PNG | 3 | 4,948.79 | 334.80 | — | — |
| Create invitation | 1 | 2.96 | 2.70 | — | — |
| Open invitation in running Chrome | 1 | 145.52 | 140.65 | — | — |
| Read paired DOM | 30 | 1.24 | 1.00 | 2.61 | 1.41 |
| Read via editor actions | 30 | 23.63 | 0.76 | 24.54 | 1.10 |
| Disconnect tab | 1 | 1.62 | 1.17 | — | — |

The fastest way to check an interactive page is to keep its tab connected. The first DOM probe and PNG capture both exceeded 100 ms. The old browser started a process on every call. Its per-run median repeat PNG times ranged from 2.42 to 5.80 seconds, compared with 0.32 to 0.41 seconds after reuse. The median time rose for status, target lookup and some edits. Source ZIP p95 also rose. This comparison does not show a speedup for every route.

## Design and verification

1. **Inspect the draft.** The [MCP tools specification](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) defines discovery and calls. Read checkout files directly. For a draft, use `GET /v2/source` or MCP `read`. Tests compare both responses and reject requests outside the draft.
2. **Send a small edit.** [Claude Code's Edit tool](https://code.claude.com/docs/en/tools-reference) uses targeted replacements. The [edit API](api.md#exact-source-edits) checks the optional file hash and matches each edit against the same original text. Tests cover stale edits, ambiguous text and rollback on a missing match.
3. **Verify the browser.** [Animation callbacks](https://developer.mozilla.org/en-US/docs/Web/API/Window/requestAnimationFrame) can pause in background tabs. The browser sends a receipt after mounting. The agent can wait for this receipt without polling. The tests check the actual heading in Chrome and the last working page after a syntax error. The receipt is a DOM check. It cannot confirm paint, asynchronous data or layout.
4. **Download the page.** The viewer uses [Content-Disposition](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Content-Disposition) for a revision-specific attachment. Playwright downloads and extracts the ZIP, compares the four files to the API output, opens the page offline and clicks the React counter. A subsequent edit preserves the pinned build.
5. **Reuse build output.** Like [HTTP validators](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/ETag), one content hash per file lets the client avoid unchanged transfers. Tests check an empty delta, a heading-only change, invalid source and a stale base. Compile reuse operates per module. Output reuse operates per file.

## Local benchmark

```sh
node scripts/bench-agent.mjs
```

The driver starts a local React workspace and one long-lived `mcp --source` process. It measures source inspection, targeted edits, edit through the browser receipt, full ZIP downloads, unchanged manifests and edits followed by incremental builds. A receipt includes the extra preview tool call. ZIP timing includes fetching the response body. A build timing covers the manifest, with file download measured separately.

### v2 with automatic persistence

The React example used 50 samples per operation, one persistent MCP connection and one open Chrome tab. Timing starts before the MCP request and includes the reply. The earlier run was recorded separately. The two runs had different machine load. Neither used a model.

| Operation | Earlier p50 / p95 | Current p50 / p95 |
| --- | ---: | ---: |
| Read source | 0.59 / 1.60 ms | 0.49 / 0.93 ms |
| Save an exact edit | 35.32 / 43.88 ms | 31.97 / 42.58 ms |
| Edit to Chrome heading receipt | 37.08 / 214.45 ms | 33.93 / 94.83 ms |
| Download pinned ZIP | 1.20 / 2.75 ms | 0.87 / 1.96 ms |
| Unchanged build with `since` | 0.44 / 0.59 ms | 0.27 / 0.43 ms |
| Edit and build with `since` | 39.93 / 48.83 ms | 38.37 / 89.40 ms |

A heading change affected only `app.js`, or 5,078 of 148,968 bytes. The browser receipt includes the rendered heading. It excludes first launch and paint. Edit and build p95 increased in this run.

### v2 shared workspaces

After the five changes, the benchmark compared the new release with `bbe5eaf` on the same prepared React and Tailwind example. Each run used 1,000 workspaces, 1,000 protocol clients, one Chrome 159 tab, 16 concurrent requests and FULL sync. Each cell is the median of three runs per binary and path. The order of the binaries changed between runs.

| Measurement | API before | API after | Direct files before | Direct files after |
| --- | ---: | ---: | ---: | ---: |
| Launch through creation of all workspaces | 4039 ms | 275 ms | 450 ms | 549 ms |
| Idle server | 10.0 MiB | 10.0 MiB | 11.3 MiB | 11.5 MiB |
| Saved edit to protocol patch, p50 / p95 | 10.42 / 20.62 ms | 10.76 / 17.69 ms | 12.08 / 19.66 ms | 11.54 / 19.32 ms |
| Draft to protocol patch, p50 / p95 | 5.57 / 8.77 ms | 5.73 / 7.88 ms | 5.77 / 15.94 ms | 5.76 / 9.33 ms |
| Server and Chrome CPU to save and verify all edits | 330 ms | 350 ms | 370 ms | 390 ms |
| Server after edits | 20.6 MiB | 20.8 MiB | 21.6 MiB | 22.2 MiB |
| Chrome after edits | 132.5 MiB | 132.3 MiB | 133.6 MiB | 132.7 MiB |
| Combined after edits | 153.0 MiB | 153.2 MiB | 155.2 MiB | 154.8 MiB |
| Load driver after edits | 299.2 MiB | 302.5 MiB | 292.8 MiB | 292.2 MiB |
| Restart through reopening all workspaces | 181 ms | 149 ms | 275 ms | 122 ms |

Startup varied widely. The three API runs took 352 to 4,910 ms before the changes and 258 to 392 ms after them. One direct-file run took 4,966 ms after the changes. These results cannot establish a stable startup improvement. Median CPU increased by 20 ms per 1,000 saves on each path.

All runs recovered 1,000 saved changes and kept drafts out of the journal. Patch times stop at protocol delivery, before paint. Combined physical memory is the median of server and Chrome totals. The load driver is separate. The [Miaoda measurements](scale.md) used a larger application.

#### Earlier v2 runs

Each run used the same prepared React example with Tailwind, 1,000 workspaces, 1,000 protocol clients, one Chrome 159 tab, 16 concurrent requests and FULL sync. The example has a 278-byte TSX file and one stylesheet. The [larger Miaoda results](scale.md) used an earlier interface and a different application.

| Measurement | Editor API | Direct files |
| --- | ---: | ---: |
| Process launch to pool ready | 50 ms | 41 ms |
| Launch through creation of 1,000 workspaces | 270 ms | 430 ms |
| Idle server footprint | 9.8 MiB | 11.5 MiB |
| Saved edit to protocol patch, p50 / p95 | 10.24 / 15.21 ms | 11.49 / 19.64 ms |
| Draft to protocol patch, p50 / p95 | 6.24 / 8.46 ms | 5.09 / 7.65 ms |
| Server and Chrome CPU to save and verify all edits | 340 ms | 380 ms |
| Server after edits | 20.5 MiB | 22.4 MiB |
| Chrome after edits | 135.9 MiB | 134.9 MiB |
| Combined after edits | 156.4 MiB | 157.3 MiB |

Each column is one run with the test suite paused. Another editor run concurrent with integration tests had a p95 of 112.90 ms. These are protocol timings, before browser paint. Footprints are macOS physical memory snapshots and exclude the load driver. Both paths recovered all saves after restart. The driver checked that transient drafts left the journal untouched and that the template cache stayed unchanged.

Reproduce with a fresh directory at `$APP`. From the repository root, copy `examples/react/App.tsx`, `examples/react/style.css`, `package.json` and `package-lock.json` into it and link its `node_modules` to the repository install.

```sh
livepage serve "$APP" --entry App.tsx --prepare --json
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs "$APP" App.tsx App.tsx 'React preview' 1000
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs "$APP" App.tsx App.tsx 'React preview' 1000 --files
```

### Earlier baseline

These measurements predate automatic persistence. The table shows the median of each per-run percentile across three release runs with 50 samples per operation. The machine was an Apple M1 with 16 GiB of RAM, macOS 26.5.1, Chrome 159 and Node 24. The test used the small React example with Tailwind. Model calls and workspace startup are outside these measurements.

| Operation | p50 | p95 |
| --- | ---: | ---: |
| Inspect source | 0.808 ms | 1.724 ms |
| Edit one heading | 0.935 ms | 4.081 ms |
| Edit to Chrome heading receipt | 1.460 ms | 4.237 ms |
| Download ZIP | 1.018 ms | 3.530 ms |
| Unchanged build manifest | 0.614 ms | 1.846 ms |
| Edit and build manifest | 1.342 ms | 6.140 ms |

A heading change affected 5,183 of 149,043 static bytes. Downloading the changed file alone saves 96.5% of the file payload. This excludes JSON framing and HTTP headers.

## Claude Code

```sh
node scripts/bench-claude.mjs --check
node scripts/bench-claude.mjs --run
```

The connection check creates five disposable Claude Code profiles and runs [Claude Code's local MCP health check](https://code.claude.com/docs/en/mcp) on the React, Vue and DOM workspaces. It uses no model credential. Its timing includes starting the Claude Code CLI.

The model run requires an authorized Anthropic-compatible endpoint. Export `ANTHROPIC_BASE_URL`, `ANTHROPIC_MODEL` and either `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY` through the environment. This mode sends example source and tool responses to that endpoint and may incur charges. It uses fresh workspace tokens, disables the built-in tools and enables only the Livepage MCP server. The configuration is temporary.

The five tasks ask Claude Code to inspect React, change a heading, verify a Vue change in Chrome, return a working DOM download and rebuild React using the previous build ID. The driver checks tool use and the resulting state. Each successful line includes elapsed time, model API time, token counts, tools and verification status. The driver suppresses model text and raw error output.

The v2 connection check passed for all five profiles in 191–256 ms each. This check used no model inference.

In an earlier run Claude Code 2.1.339 connected to all five profiles. The median health check took 752 ms, with a range of 257 to 823 ms. These figures measure connection setup only. No model inference is included.

# Five rounds of agent workflow tests

The harnesses separate local tool latency, Chrome receipts and model execution. Run them from the repository root after building the release binary and installing the project packages.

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

One run of the React example used 50 samples for each operation. Chrome was already open for the receipt test. Timing starts before the MCP request and includes the reply. There was no model call.

| Operation | p50 | p95 |
| --- | ---: | ---: |
| Read source | 0.59 ms | 1.60 ms |
| Save an exact edit | 35.32 ms | 43.88 ms |
| Edit to Chrome heading receipt | 37.08 ms | 214.45 ms |
| Download pinned ZIP | 1.20 ms | 2.75 ms |
| Unchanged build with `since` | 0.44 ms | 0.59 ms |
| Edit and build with `since` | 39.93 ms | 48.83 ms |

A heading change affected only `app.js`, or 5,078 of 148,968 bytes. The browser receipt exceeded 100 ms at p95. This test does not measure first launch or paint.

### v2 shared workspaces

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

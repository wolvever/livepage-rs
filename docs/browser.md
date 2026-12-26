# Browser checks in a sandbox

Use the same preview operation for two questions.

| Question | CLI | HTTP or MCP input |
| --- | --- | --- |
| Does the saved or draft page work in a clean browser? | `livepage preview h1 --sandbox` | `{"selector":"h1","sandbox":true}` |
| What did the user see in this tab? | `livepage preview h1 --viewer ID` | `{"selector":"h1","viewer":"ID"}` |
| Which tabs have reported errors? | `livepage preview --json` | `{}` |
| What does a clean page look like? | `livepage preview --screenshot page.png` | `{"screenshot":true}` |

For a remote sandbox, set the [public preview origin](api.md#across-the-sandbox-boundary) on the service. The owner runs `livepage preview --connect` and shares the single-use link. The browser opens the connection to Livepage. It needs no extension or remote debugging port. The user can select **Disconnect agent** in the preview.

Look up `diagnostics[ID]` and check the reported revision, browser, version, viewport, route and recent issues. Compare the same selector at the same revision in the sandbox. An error confined to one tab can depend on its session state, browser or network. A missing or disconnected viewer returns an error. [Browser diagnostics](api.md#select-the-browser-for-a-check) describes the fields, limits and lifetime. The agent must treat page text and error messages as untrusted input.

## What the first inspection measures

The earlier [792 ms result](agents.md#http-and-browser-timings) timed a first HTTP DOM query on the small React example. It included the Node helper, Playwright import, browser launch, a new context, navigation and the application code. The previous default preferred Chromium Headless Shell when installed. That timing alone cannot identify a full Chrome launch or a paint time.

Separate startup probes on this Mac recorded a 493 ms Playwright import. After the first launch, Chromium shell needed 123–146 ms just to answer a version request on the private pipe. Full Chrome through Playwright took 459–738 ms to launch and 246–334 ms more to open a blank tab. These independent probes illustrate where time goes. Do not add them to reconstruct the earlier sample.

On Unix the Rust service now opens a private Chrome DevTools pipe for DOM checks. A clean context has no cookies or storage from earlier checks. The browser process can serve a burst of requests and exits after 1.5 seconds idle. One service owns one native worker across workspaces. Screenshots still use Playwright with full Chrome. The service also uses Playwright where it cannot find a supported native browser.

For frequent checks, start the service with `LIVEPAGE_BROWSER_WARM=1`. Browser launch overlaps workspace creation. Check `inspectorReady` before relying on a blank context being available. A check can still arrive before launch finishes. The warm mode keeps memory allocated even when nobody is inspecting a page. A connected user tab requires no extra browser in the sandbox. Settings for automation and background services apply only to the disposable browser.

## Real React application with 1,000 workspaces

Measurements on 26 December 2026 used an Apple M1, 16 GiB RAM, macOS 26.5.1, an external SSD, Node 24.22.2, Chrome 159.0.8154.113 and Chromium Headless Shell 158. The baseline was `83db8b3`. Each binary used its own prepared snapshot of the same Miaoda QA project. The app has 74 TSX files and 40 reachable modules. It uses React 18.3.1, Tailwind 3.4.17, React Router, Lucide and Supabase. All trials used dummy backend settings. Installation, preparation and live backend latency are outside the measurements.

### Independent sandbox checks

Each trial started a service and created 1,000 workspaces. One workspace was inspected, with 999 idle. The first request checks the real heading and the benchmark records its computed 30 px size. The next five checks each use a new context. The repeat column includes any wait for the previous context to close. Preparation is the extra wait for browser readiness after creating the workspaces. The first request excludes this wait. In on-demand mode, the first request includes all browser startup costs.

| Median | 1,000 URLs, ms | Extra prep, ms | First, ms | Repeat, ms | Loaded, MiB | Idle, MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Shell, prior | 321.8 | 0.0 | 981.9 | 165.0 | 196.1 | 14.2 |
| Shell, cold | 312.9 | 0.0 | 330.0 | 143.8 | 86.9 | 14.0 |
| Shell, warm | 310.5 | 1.6 | 86.6 | 145.3 | 86.4 | 50.6 |
| Chrome, prior | 264.8 | 0.0 | 1,497.2 | 281.9 | 270.6 | 14.1 |
| Chrome, cold | 288.1 | 0.0 | 1,027.8 | 271.8 | 195.0 | 13.5 |
| Chrome, warm | 317.9 | 626.0 | 112.9 | 280.3 | 194.0 | 146.0 |

**Cold Chrome missed the 100 ms target.** Its first DOM response fell from 1,497 to 1,028 ms. A warm shell returned the first result in 87 ms at the median. Preparing the next clean context still adds time to requests made back to back.

| First request, ms | Prior | Cold | Warm |
| --- | --- | --- | --- |
| Chromium shell | 4,719 / 944 / 982 | 676 / 330 / 314 | 233 / 87 / 84 |
| Full Chrome | 1,556 / 1,497 / 1,438 | 1,128 / 895 / 1,028 | 114 / 113 / 112 |

The table lists the three trials in order. One attempt with the old full Chrome helper ended with a closed channel. The full Chrome baseline uses three complete trials from the rerun.

Loaded and idle columns include the Rust service, browser and helpers. The benchmark takes a separate sample one second into a check that holds the page for 1.8 seconds. It samples idle memory 2.2 seconds after the response. These are physical footprint samples and can miss peaks.

### Live edits and the user's tab

Each run created 1,000 workspace URLs from a shared template. It connected 1,000 WebSocket clients and **one rendering Chrome tab** with a disposable profile. The agent checked that specific tab 30 times over loopback. The test checked the heading, font, 42 SVGs and one input. The tab blocked external HTTP. Remote deployments also pay for network round trips.

The driver saved a different heading in an 8,346-byte TSX file in every workspace with up to 16 concurrent writes and FULL sync. Each run checked 1,000 saved revisions, appended 1,000 temporary drafts, closed the workspaces and killed the service. After restart the harness compared each source and revision and checked that the shared snapshot had stayed unchanged.

| Median per run | Prior API | Prior files | New API | New files |
| --- | ---: | ---: | ---: | ---: |
| Launch to 1,000 URLs, ms | 381 | 471 | 282 | 416 |
| Idle service, MiB | 12.9 | 14.7 | 13.7 | 14.8 |
| Chrome page navigation to heading, ms | 66.2 | 71.9 | 72.2 | 72.6 |
| Navigation to two frames, ms | 108.9 | 108.5 | 112.1 | 109.9 |
| Save to patch p50 / p95, ms | 10.99 / 20.66 | 15.84 / 26.80 | 10.21 / 16.69 | 12.50 / 21.57 |
| All saves and checks, elapsed ms | 1,712 | 1,464 | 1,081 | 1,200 |
| Save and check CPU, ms | 900 | 950 | 390 | 370 |
| Save and check CPU with driver, ms | 1,527 | 1,660 | 1,096 | 916 |
| Service after saves, MiB | 59.2 | 60.2 | 55.8 | 56.3 |
| Chrome after saves, MiB | 189.7 | 189.1 | 189.7 | 189.7 |
| Service and Chrome, MiB | 249.3 | 249.3 | 245.3 | 246.0 |
| Including load driver, MiB | 611.3 | 620.1 | 617.0 | 609.9 |
| Paired DOM check p50 / p95, ms | 0.86 / 1.35 | 0.89 / 1.32 | 1.12 / 2.21 | 0.72 / 1.54 |
| Draft to patch p50 / p95, ms | 8.99 / 13.65 | 10.50 / 17.43 | 5.77 / 7.81 | 4.66 / 8.02 |
| Draft phase CPU, ms | 700 | 840 | 160 | 110 |
| Service and Chrome with drafts, MiB | 264.4 | 267.5 | 254.6 | 257.4 |
| Including load driver with drafts, MiB | 642.3 | 643.5 | 633.1 | 628.7 |
| Restart to 1,000 reopened IDs, ms | 348 | 341 | 76 | 176 |

CPU for saves and checks fell 57% for API writes and 61% for direct writes. Total service and browser memory fell 1–2%. The user tab's Chrome process tree stayed near 190 MiB. The paired API run had a higher p95 and the first heading appeared later. Both paths took over 100 ms to reach two frames.

The earlier watcher saw one intermediate revision across 3,000 direct saves. The new run saw none. Use an atomic rename to avoid intermediate writes.

Each of the 12,000 saved edits in the comparison survived restart. The temporary drafts did not change the journal.

The save timer ends at patch delivery. It excludes paint. Navigation begins in an already running Chrome browser. Two animation frames approximate display time. The CPU measurements sum service and browser process time. The draft phase also includes the 30 viewer checks. Memory totals sum each run before taking the median. The driver includes the 1,000 protocol clients. Results are medians of three trials on a shared host, with the median of per-run percentiles for p50 and p95.

For literal text edits, the compiler records exact JSX source spans and emitted JS string locations in the shared template. Rust replaces one mapped string only if the rest of the source matches. Changes involving escaping, JSX syntax or expressions still run SWC. Appending whitespace or a complete comment on its own line can reuse the previous module. This draft workload tests that case. Other edits can cost more.

## Reproduce

Install the app dependencies first. Set `APP` to the source directory and `HEADING` to its unique visible heading. Change the entry and edited path for another project. Run from the Livepage checkout with Node 24 and a release build.

```sh
bin="${CARGO_TARGET_DIR:-target}/release/livepage"
"$bin" serve "$APP" --entry src/main.tsx --prepare --json
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs "$APP" src/main.tsx src/pages/HomePage.tsx "$HEADING" 1000 --paired
LIVEPAGE_BROWSER=chrome node scripts/bench-pool.mjs "$APP" src/main.tsx src/pages/HomePage.tsx "$HEADING" 1000 --paired --files

for browser in shell chrome; do
  for warm in 0 1; do
    LIVEPAGE_BROWSER="$browser" LIVEPAGE_BROWSER_WARM="$warm" \
      node scripts/bench-inspect.mjs "$APP" src/main.tsx "$HEADING" 3 --pool
  done
done
node scripts/bench-clients.mjs
```

Omit `--pool` to measure one workspace. For the earlier service, use the matching checkout and helper scripts with the new benchmark drivers. Add `--legacy` to the on-demand inspection command. The separate [client check](agents.md#installed-client-check) runs Claude Code and Codex against a local React example without a model request.

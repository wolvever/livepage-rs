# Vite operation profile

27 December 2026. Direct development with the installed Vite version on the [pinned corpus](../bench/projects.json). These numbers describe a fresh local checkout with installed dependencies. The [prepared workspace results](../PERF.md) use a different clock.

**Export after a saved edit** took a median **163 ms for React** and **324 ms for Vue** with a retained builder. These were 70% and 89% lower than the fresh-worker control in the same release. [All 32 archives passed content checks](#production-builds-after-a-saved-edit). Direct preview remains above the latency target.

## Changes under test

- LivePage already deferred large source maps in the template pool. Local Vite 6+ sessions now also return a reference for large, versioned optimizer dependencies marked immutable. Chrome can request the map from Vite for debugging. The integration test downloads a real React map and checks its sources and mappings. The change saves transfer bytes. Vite may still generate the map.
- The import walk still has a limit of three outstanding requests and 32 transforms. It fills a free slot when a module finishes. Previously a slow sibling could hold up all three slots. A test blocks a stylesheet and checks that a nested import starts before the stylesheet finishes.
- The benchmark now waits for the worker's output streams to close on shutdown. Two early Vue trials lost their results during cache cleanup. They are excluded from the table.

## Direct preview, edit and export

TanStack Query's simple React example uses Vite 8.3.8. Vitesse Lite uses Vue and Vite 8.2.2. Each launch used 20 edits. The table compares the original worker at `8a4c01f` with the new source map and warm-up behavior, before the local builder reuse change measured below. Each column reports medians across launches. The two edit percentiles use the individual edit times.

| Measure | React before | React after | Vue before | Vue after |
| --- | ---: | ---: | ---: | ---: |
| Verified launches | 4 | 4 | 2 | 4 |
| Ready URL (ms) | 1,346.3 | 1,460.3 | 14,707.1 | 11,456.1 |
| Start to visible page (ms) | 2,587.3 | 4,836.4 | 15,665.5 | 13,361.0 |
| URL to visible page (ms) | 1,104.0 | 2,832.3 | 958.4 | 1,696.2 |
| Repeat navigation (ms) | 305.6 | 446.0 | 197.9 | 311.9 |
| First dependency transfer (KiB) | 3,319.7 | 1,057.4 | 3,119.4 | 896.3 |
| Repeat dependency transfer (KiB) | 3,319.7 | 1,057.4 | 1.5 | 1.5 |
| First import edit (ms) | 384.2 | 136.9 | 121.2 | 190.1 |
| All edits p50 (ms) | 69.9 | 133.9 | 100.0 | 115.9 |
| All edits p95 (ms) | 666.8 | 372.6 | 116.7 | 313.1 |
| First production ZIP (ms) | 772.1 | 3,457.1 | 3,760.4 | 6,761.4 |
| Repeat ZIP (ms) | 12.7 | 19.9 | 12.9 | 20.1 |
| CPU through edits (ms) | 4,870.5 | 6,400.0 | 6,640.0 | 8,242.0 |
| Chrome (MiB) | 307.6 | 287.4 | 200.2 | 193.8 |
| Server + Chrome (MiB) | 565.9 | 530.5 | 568.5 | 547.7 |

The dependency transfer fell **68% for React** and **71% for Vue**. Combined memory also fell at the sample point. Both apps used more CPU in the second series. React startup, repeat navigation and both median edit times regressed. Neither project met the 100 ms edit p95 target. These small, sequential runs used Node 24.22.2 and Chrome 159.0.8154.113 on an Apple M1 with 16 GiB of memory and an external T7 drive. Other workloads shared the host. CPU is cumulative process time for the server and Chrome. Memory is physical footprint after the last edit. The last Vue run overlapped a Rust compile. Treat the timing differences as observations. Run alternating trials on a dedicated host before attributing them to a single change.

The React example re-ran its entry and logged a duplicate `createRoot` warning during hot updates. Vue logged a blocked external request. Both also occurred in the baseline. Both applications showed the computed label without a manual reload. This check does not establish that every component retained its state.

The start clock runs from launching LivePage through a visible application label and two animation frames in Chrome. Chrome is already running. The first edit writes a helper and changes the component to import and call it. Further edits change the calculation in the component. The repeat ZIP uses the same saved revision. The runner validates each archive outside the measured interval.

Network values come from the frame's Resource Timing entries after the visible check. They cover completed, same-origin subresources, including timing estimates for headers. The React API uses a local Playwright response. Request interception disables browser caching there. Vue uses a local proxy to block external requests and can reuse Chrome's HTTP cache. Compare each project with itself.

## Where the time went

The worker synchronized the final edit in under 2 ms at the median on each project. Vue spent most of server setup in configuration. One-shot builds include configuration in `vite-build-compile`. In a local development session this exposed a missing owner identifier, which had disabled the existing production builder cache.

| Stage (ms) | React | Vue |
| --- | ---: | ---: |
| `vite-import` | 667.6 | 895.8 |
| `vite-snapshot` | 11.8 | 9.8 |
| `vite-config` | 387.4 | 9,185.8 |
| `vite-create-server` | 483.9 | 10,394.3 |
| `vite-graph` | 888.5 | 724.7 |
| `vite-sync` | 1.9 | 1.2 |
| `vite-build-import` | 836.5 | 421.4 |
| `vite-build-snapshot` | 12.6 | 16.3 |
| `vite-build-config` | — | — |
| `vite-build-compile` | 1,105.9 | 6,082.7 |
| `vite-build-encode` | 1.5 | 0.9 |

A separate run with the Node CPU profiler showed native library loading and Oxc transforms in the React worker. The Vue development and production workers both spent CPU samples reading modules, compiling JavaScript and checking package paths in `mlly`. A CPU sample cannot measure all disk wait time. The Vite config and hook timings overlap and must not be added to total startup time.

## Production builds after a saved edit

A local `dev --vite` session now owns its production builder. Vite can keep one builder during a burst of edits to existing JS, TS and Vue modules. Changes to the base URL, workspace, config or file set require a new build tree. The worker starts fresh for a new tree. We found that the old fallback could emit a valid Vue ZIP without the edited route when a framework module remembered the previous working directory.

| Project | Reuse | Initial ZIP (ms) | Changed source to ZIP (ms) | Builder syncs |
| --- | --- | ---: | ---: | ---: |
| TanStack/query | Disabled | 611.8 | 547.9 | 0/6 |
| TanStack/query | Enabled | 650.5 | 163.3 | 6/6 |
| antfu/vitesse-lite | Disabled | 3,335.5 | 3,078.5 | 0/6 |
| antfu/vitesse-lite | Enabled | 3,089.2 | 324.0 | 6/6 |

These separate trials compare two settings in the final release. The disabled setting includes the new worker restart that prevents stale routes. Each project ran with reuse disabled and enabled, then in the reverse order. Each session made four consecutive source edits. The initial column is the median of two first exports. The changed-source column is the median of six further exports measured from starting the CLI after the save to ZIP completion. No sample reused an unchanged ZIP.

For each run, launch `livepage dev --vite` with `LIVEPAGE_BUILD_REUSE=0` or `1` and `LIVEPAGE_PROFILE=1`. Replace the [visible label](../bench/checks.mjs) with a different text marker via `PATCH /v2/source`. Immediately run `livepage build --vite --zip` with a destination outside the checkout. Repeat without restarting the session. We verified every archive's CRC, entry point and compiled JavaScript. All 32 archives passed. Each contained the new marker in compiled JavaScript. Later revisions omitted the previous marker. An idle interval can release the worker, so a later export can still pay for a full build.

## Agent commands on a prepared Vue checkout

Two additional runs used Vitesse Lite with browser prewarming disabled. Each used a disposable checkout and verified a visible label and a valid PNG. The host was running other tests. These small samples show where the work happens. They do not establish a latency target.

| Operation | Observed wall time | Follow-up |
| --- | ---: | --- |
| First `serve --prepare --vite` | 22.7–37.9 s | Run while provisioning the template. |
| Repeat preparation | 17–41 ms | Preserve the read-only output and matching dependency installation. |
| `dev --vite -d` to URL | 59–228 ms | Track visible content separately. |
| `preview` status | 14–25 ms | Use status for a revision check, without opening Chrome. |
| First sandbox DOM check | 1.99–9.57 s | Prewarm Chrome within the sandbox budget. |
| Repeated sandbox DOM check | 31–85 ms | Keep the same browser for a burst of checks. |
| Full PNG capture | 78–1,129 ms | Use a selector to limit the captured area when possible. |
| ESLint on `src/pages/index.vue` | Two agent checks reached the 30 s tool limit. | Running ESLint directly took 51.8 s. A subsequent LivePage run took 16.8 s. Both completed runs reported one warning. |
| Stop | 15–1,185 ms | Measure worker and browser shutdown independently. |

The command sequence used `livepage preview --sandbox --expect 'Vitesse Lite' --wait 5000`, `livepage preview --screenshot preview.png` and `livepage lint src/pages/index.vue --tool eslint`. Each series ran one first and five repeated status and DOM checks, then four PNG captures. The client measured each command from spawn to exit.

## What to try next

| Operation | Next experiment | How to judge it |
| --- | --- | --- |
| Template preparation | Follow [Rspack's build-dependency tracking](https://rspack.rs/config/cache). Record config, lockfile, environment and resolver inputs on an immutable template. | Count reads on a cache hit. Change each tracked input and require a miss. |
| First navigation | Compare the current graph walk with a short list of critical imports from a prior successful load, as in [Vite warm-up](https://vite.dev/config/server-options.html#server-warmup). | Measure visible content, CPU and wasted transforms on unvisited routes. |
| Reload | Evaluate private browser caching of versioned dependencies following [Vite's dependency cache](https://vite.dev/guide/dep-pre-bundling.html). LivePage currently revalidates the proxy response. | Check 304 traffic, dependency changes, workspace switches and logout before relaxing revalidation. |
| Save and HMR | Follow the [Sandpack client](https://sandpack.codesandbox.io/docs/advanced-usage/client) update flow. Compare one complete edit batch with separate filesystem events. Use [Vite Inspect](https://github.com/made-in-common/vite-plugin-inspect) to locate repeated transforms. | Require a visible computed label after adding, changing and deleting an import. Count reloads and stale frames. |
| Inspection | Use separate server and error events like [WebContainers](https://webcontainers.io/api). Confirm visible content in the browser. Reuse a clean sandbox tab while the agent is active. | Time DOM reads and screenshots separately. Verify the user's selected tab remains read-only. |
| Lint | Compare one warm project checker per active rule set with a fresh ESLint process. | Compare diagnostics after changing config and dependencies. Cap idle time and memory. |
| Production ZIP | Extend the builder comparison to a new dependency and a CSS edit. [esbuild's rebuild API](https://esbuild.github.io/api/#rebuild) describes reuse of unchanged inputs. | Check a clean build against the incremental result. Keep configuration changes, SSR and the public asset tree in the test. |

## Reproduce

Use Node 24, a release build, Chrome and the [installed evaluation corpus](evaluation.md). The runner verifies the source trees, creates disposable copies and links their installed dependencies. Run one matrix at a time.

```sh
node bench/matrix.mjs "$CORPUS" TanStack/query antfu/vitesse-lite \
  --deps "$DEPS" --mode cold --engine vite --edits 20 --logic --local --zip
```

Read `stages`, `firstTraffic`, `repeatTraffic`, `editsMs` and `archive` under `cold` in each JSON record. Repeated stage names retain their last observation. [Stage definitions](startup.md#profile-a-checkout) distinguish worker sync from actual browser rendering. For CPU analysis, run separately with `NODE_OPTIONS="--cpu-prof --cpu-prof-dir=$PROFILES"` and an existing absolute directory. Profiles contain local paths. Keep them private.

# LivePage preview performance

Measured 27 December 2026 on an Apple M1 Mac with 16 GiB RAM, external T7 storage, Chrome 159.0.8154.113 and Node 24.22.2. All 7 Miaoda templates and 30 pinned public apps built and displayed the expected change. This includes five production previews, four SDK outputs and two apps that still reported errors.

**First edit met the 100 ms goal. Startup missed it.** The final pass on 15 pooled apps recorded 300 first edits across fresh workspaces. The combined p95 was **223.6 ms to visible content** and **63.1 ms from first save to the visible change**. At the individual app level, 9/15 met the startup goal and 15/15 met the edit goal. Other rows use different workflows and are excluded from these percentiles.

## Where time and memory changed

- **Workspace creation** took 2.6 ms p95. **Saving the edit** took 10.5 ms p95. These are included in the end-to-end times. Percentiles cannot be subtracted to measure browser work.
- **Avoiding dev server initialization** had the largest measured effect on the React starter. In a separate 20-workspace comparison with the same component and import change, requesting an editing worker started 21 Vite servers including warm-up. Prepared workspaces started 0. Startup p95 changed from 6106.1 to 114.9 ms and first edit from 512.7 to 83.0 ms. CPU time changed from 70.8 to 4.3 seconds and combined footprint from 359.5 to 214.1 MiB. This comparison includes worker creation, graph loading and browser work. All 300 final pooled trials used the prepared or native path.
- **Chrome retention** fell from 1099.3 to 424.3 MiB at dashboard visit 100, a 61% reduction versus the previous expression-edit run. Chrome started at 279.6 MiB. Combined server and Chrome footprint ended at 433.1 MiB. A separate 100-workspace component-and-import run ended at 444.5 MiB for Chrome and 456.5 MiB combined. The final Chrome document count was 25 versus 177 previously. This tests a reused local tab. It does not establish a memory ceiling for concurrent tabs or remote origins.
- **Stock Vite** completed comparable trials on 14 pooled apps. LivePage had lower startup p95 on 14 and lower edit p95 on 14. Median paired differences were 104.3 ms at startup and 220.1 ms at edit. Median resource differences per series were 19.2 CPU seconds and 298.6 MiB. The machine was shared. Server choices and host load both affect these differences.
- **Run variation** was material. The earlier pool pass measured 378.1 / 152.7 ms. During checkout cleanup the same checks measured 277.6 / 182.4 ms and save p95 was 137.9 ms. The final pooled pass ran after the builds, other benchmark jobs, tests and bulk cleanup. The final stock Vite pass followed, one project at a time. The framework and SDK checks ran separately under variable load. Use the per-app numbers as observations on this host.

## Results by application

Read each latency pair as **startup / first edit**. Times are p95 unless labeled otherwise. A positive saved value favors LivePage. Paths and exceptions are explained below.

| App | Path · Vite | Build s | Prepare s | LivePage ms | Vite ms | Saved ms | LP CPU s / MiB | Vite CPU s / MiB | Edit or caveat |
|---|---|---:|---:|---:|---:|---:|---:|---:|---|
| Miaoda 01 · React UI | pool · 8.3.8 | 7.1 | 11.0 | 82.3 / 34.3 | 188.7 / 244.7 | +106.4 / +210.4 | 4.2 / 220.4 | 23.1 / 630.2 | component + import |
| Miaoda 02 · React starter | pool · 8.2.1 | 2.1 | 6.2 | 98.2 / 34.2 | 138.9 / 190.5 | +40.7 / +156.3 | 3.8 / 217.2 | 16.1 / 448.0 | component + import |
| Miaoda 03 · React dashboard | pool · 6.4.6 | 13.6 | 22.1 | 166.7 / 40.5 | 493.0 / 458.4 | +326.3 / +417.9 | 8.0 / 381.2 | 46.9 / 883.4 | component + import |
| Miaoda 04 · game canvas | SDK · 8.4.0 | 107.0 | — | 209.4 / 21722.8 | 215.5 / 22371.3 | +6.1 / +648.5 | 2.7 / 215.3 | 3.0 / 256.5 | static output |
| Miaoda 05 · Taro H5 | SDK · 8.4.0 | 73.4 | — | 150.4 / 52565.6 | 249.7 / 53100.0 | +99.3 / +534.4 | 3.1 / 242.2 | 3.5 / 273.8 | static output |
| Miaoda 06 · mini program web | SDK · 8.4.0 | 27.2 | — | 167.7 / 6981.5 | 388.0 / 7452.8 | +220.3 / +471.3 | 4.0 / 334.0 | 6.3 / 367.1 | static output |
| Miaoda 07 · Expo Web | SDK · 8.4.0 | 101.3 | — | 151.0 / 26099.0 | 231.1 / 26863.2 | +80.1 / +764.2 | 4.9 / 385.0 | 4.5 / 391.8 | static output |
| gabrielecirulli/2048 | pool · 8.4.0 | 0.059 | 0.033 | 83.1 / 34.7 | 126.4 / 197.1 | +43.3 / +162.4 | 5.0 / 242.6 | 14.1 / 280.8 | HTML |
| bradtraversy/50projects50days | pool · 8.4.0 | 0.013 | 0.016 | 67.5 / 34.5 | 121.2 / 181.5 | +53.7 / +147.0 | 3.6 / 197.0 | 12.8 / 247.8 | HTML |
| doublespeakgames/adarkroom | pool · 8.4.0 | 0.113 | 0.124 | 144.7 / 77.4 | 236.5 / 213.4 | +91.8 / +136.0 | 9.3 / 302.3 | 33.4 / 501.8 | JS |
| simonw/tools | pool · 8.4.0 | 0.049 | 0.059 | 81.3 / 49.8 | 117.0 / 132.7 | +35.7 / +82.9 | 3.9 / 217.1 | 13.7 / 259.5 | HTML |
| tastejs/todomvc | dev ×1 | 6.6 | — | 132.0 / 6354.4 | — / — | — / — | 4.8 / 336.3 | — / — | project server |
| hakimel/reveal.js | dev ×1 | 42.6 | — | 368.9 / 360.1 | 368.9 / 360.1 | — | 4.8 / 767.6 | — / — | same Vite process |
| midudev/aprendiendo-react | pool · 4.1.1 | 0.517 | 0.294 | 66.1 / 33.5 | 112.9 / 131.4 | +46.8 / +97.9 | 3.5 / 210.5 | 13.7 / 278.0 | component + import |
| alan2207/bulletproof-react | dev ×1 | 20.9 | — | 1054.7 / 383.0 | 1054.7 / 383.0 | — | 8.4 / 891.3 | — / — | same Vite process |
| usememos/memos | pool · 8.3.8 | 80.9 | 62.2 | 218.1 / 46.6 | 936.3 / 1060.8 | +718.2 / +1014.2 | 11.7 / 429.7 | 140.2 / 1612.5 | component + import · Vite hook error |
| excalidraw/excalidraw | dev ×1 | 248.1 | — | 9038.3 / 431.3 | 9038.3 / 431.3 | — | 39.3 / 2153.6 | — / — | same Vite process |
| TanStack/query | pool · 8.3.8 | 1.2 | 0.727 | 98.5 / 34.6 | 200.8 / 264.4 | +102.3 / +229.8 | 4.2 / 203.9 | 23.7 / 556.9 | component + import |
| gothinkster/react-redux-realworld-example-app | pool · 8.4.0 | 2.2 | 0.446 | 98.8 / 35.3 | — / — | — / — | 4.0 / 211.0 | — / — | component + import · no root HTML |
| taniarascia/takenote | release | 106.4 | — | 591.6 / ~131000 | — / — | — / — | 6.7 / 579.7 | — / — | estimated rebuild |
| shadcn-ui/taxonomy | release | 250.0 | — | 495.3 / 255847.4 | — / — | — / — | 14.6 / 1097.0 | — / — | rebuild ×1 · external error |
| vercel/commerce | dev ×1 | 87.5 | — | 954.4 / 3354.3 | — / — | — / — | 16.7 / 1158.1 | — / — | API error |
| tldraw/make-real | dev ×1 | 114.0 | — | 5818.2 / 15907.2 | — / — | — / — | 55.2 / 1852.8 | — / — | image error |
| remix-run/indie-stack | release | 15.3 | — | 701.9 / 12720.2 | — / — | — / — | 4.7 / 365.1 | — / — | rebuild ×1 |
| antfu/vitesse-lite | pool · 8.2.2 | 17.1 | 11.8 | 100.5 / 35.0 | 215.9 / 299.5 | +115.4 / +264.5 | 3.9 / 200.7 | 19.2 / 445.0 | component + import |
| antfu/vitesse | pool · 8.3.3 | 48.4 | 21.0 | 82.2 / 35.1 | 229.9 / 316.3 | +147.7 / +281.2 | 4.6 / 220.0 | 26.7 / 637.5 | component + import |
| CorentinTh/it-tools | pool · 4.4.9 | 588.7 | 224.5 | 233.5 / 45.5 | 681.5 / 319.7 | +448.0 / +274.2 | 11.1 / 527.7 | 55.0 / 1002.4 | component + import |
| louislam/uptime-kuma | pool · 8.1.7 | 26.0 | 11.7 | 249.0 / 32.4 | 559.2 / 546.7 | +310.2 / +514.3 | 8.7 / 377.3 | 62.5 / 1029.4 | component + import |
| PanJiaChen/vue-element-admin | dev ×1 | 50.9 | — | 655.8 / 1485.0 | — / — | — / — | 36.0 / 1536.3 | — / — | project server |
| vuejs/docs | dev ×1 | 30.2 | — | 1721.9 / 83.8 | — / — | — / — | 7.5 / 603.1 | — / — | project server |
| nuxt/hackernews | dev ×1 | 29.1 | — | 1093.8 / 6588.8 | — / — | — / — | 19.6 / 1019.6 | — / — | project server |
| elk-zone/elk | release | 597.0 | — | 556.3 / 309615.1 | — / — | — / — | 7.9 / 456.6 | — / — | rebuild ×1 · external error |
| sveltejs/realworld | dev ×1 | 18.1 | — | 733.1 / 7463.4 | 733.1 / 7463.4 | — | 8.1 / 565.0 | — / — | same Vite process |
| solidjs/solid-docs | release | 404.2 | — | 827.9 / ~726000 | — / — | — / — | 6.3 / 405.3 | — / — | estimated rebuild |
| preactjs/preact-www | dev ×1 | 40.9 | — | 1211.7 / 3048.0 | 1211.7 / 3048.0 | — | 11.0 / 681.5 | — / — | same Vite process |
| satnaing/astro-paper | dev ×1 | 47.7 | — | 679.2 / 1307.0 | — / — | — / — | 16.4 / 910.8 | — / — | project server |
| gothinkster/angular-realworld-example-app | dev ×1 | 35.2 | — | 554.1 / 8988.5 | — / — | — / — | 22.7 / 1261.5 | — / — | project server |

## How to read the table

Saved time is Vite minus LivePage, in milliseconds. A dash means the path or a comparable measurement was unavailable. The version after the path identifies the stock Vite installation. Build and prepare columns show elapsed seconds for separate commands. Some builds ran concurrently on a busy machine. The build durations reflect that load.

- **Pool** starts at the workspace creation request. It includes a fresh origin, navigation and two animation frames with the expected rendered text. The server, template and Chrome are already running. The first edit starts before submitting source and ends when the computed result survives two frames. The runner verifies saved revision 1. One warm-up precedes 20 measured workspaces. Values use nearest-rank p95, sample 19 of 20.
- **Stock Vite** uses the installed project version, or the benchmark installation for plain HTML. It starts once, warms its dependency cache and receives the same source bytes through disk writes. Its timer starts at navigation on the running server. Each change is undone between trials. Browser setup, server startup, preparation and undo fall outside both warm clocks. Vite can reuse an origin. LivePage uses a new workspace per sample. Differences include process, browser cache, file watcher and transport costs. The stock trials use a fresh tab in one browser context so an outstanding reload cannot interrupt undo. The pool reuses a single tab. The difference cannot identify the cost of one compiler change. IT Tools missed hot updates in two earlier Vite runs. The final runner waits six seconds before a recovery reload and includes the wait in the edit time.
- **dev ×1** records one warm navigation and the first of two direct source edits. LivePage runs the project's foreground script. For projects whose script launches Vite, the Vite columns repeat that same observation. No independent speedup was measured. The remaining framework servers own routing, SSR or application compilation and have no equivalent generic Vite entry here. The legacy Redux app returned an HTTP error at the root.
- **Release** runs the installed production build, then a project server or static file server. Startup is p95 across 20 warm page loads. A source edit requires another build and a new page. Single rebuilds have no p95. A tilde marks an estimate from the rebuild log creation and completion times plus a separately timed page load. The static server test lost its final timing record on shutdown, so the edited output was verified again. These checks do not establish working upstream development servers.
- **SDK** uses the platform toolchain and a separate edited build. Startup is p95 over 20 loads of the generated files. Edit time adds one measured rebuild and the first verified page load of the new output. For this comparison Vite runs its static preview server on the same generated files. Both edit figures include the same SDK rebuild cost. The game check uses a canvas and a small API fixture. It checks pixels and the changed share title. The mini program uses a local feed fixture. These are browser checks only.
- **CPU / MiB** gives cumulative CPU seconds and physical footprint of the running server and Chrome process trees at the end of the timed series. It includes browser startup and warm-up. It excludes separate build commands and the Node measurement driver. Footprint is an endpoint sample. CPU totals for different trial counts are not comparable.

## What changed

- **First edit** — A prepared React build keeps references to its existing imports. Rust uses SWC to compile an eligible default function component and an adjacent named helper. Vue can evaluate a self-contained interpolation with a new setup import. The measured edit adds a new module, executes a branch in that module and uses the result in the component. HTML edits change a visible string. A Dark Room uses a computed JS expression. Unsupported changes still need Vite. A replaced React component remounts.
- **Startup** — A prepared template reuses output across workspaces. The startup column includes browser parsing, component execution and rendering. The build and prepare columns expose work paid before a cache hit.
- **Memory** — Rotating the local site after six new workspaces gives Chrome opportunities to discard old renderers. A workspace keeps one origin while it is alive. Results depend on the browsing pattern and Chrome's process model.
- **Compatibility** — Memos uses a prepared component before the React compiler rewrites the source. The test provides an anonymous instance with local API fixtures. Solid and TakeNote now check content on their actual initial routes. LivePage serves their generated static files. Remix uses its built server, Taxonomy uses Next.js start, and Elk uses Nitro. Remix and Taxonomy need generated clients and their matching local query engines. TakeNote used Node 22 with the legacy OpenSSL option, Dart Sass and PostCSS 8.5.26. The SSR checks use inert development values. Taxonomy requested a Vercel analytics script that returned HTML, and Elk could not fetch its Mastodon instance through the offline proxy. Their timings include those errors. Separate checks of the edited output passed with analytics disabled and a local anonymous Mastodon fixture. Commerce still raised a backend error and Make Real reported an image decoding error despite displaying the checks. Stock Vite reported an invalid hook call on Memos even though the checked content appeared. These timings record visible content and do not certify full application health. External data and authentication flows were outside this test.

## Reproduce

Use the [pinned public applications](bench/projects.json) and [dependency setup](docs/evaluation.md). Use disposable checkouts with dependencies installed. Test one project at a time. Add `--editing` to the LivePage trial to request a live worker from the start. Use `--edits 100` to collect the longer retention series. Keep the dependency and environment prerequisites of the chosen project. Private template identifiers and source are excluded.

```sh
cargo build --release --locked
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode evaluation --logic --edits 20
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode stock --logic --edits 20
node bench/matrix.mjs "$CORPUS" nuxt/hackernews --deps "$DEPS" --mode evaluation --edits 2
node bench/matrix.mjs "$CORPUS" remix-run/indie-stack --deps "$DEPS" --mode release --local
```

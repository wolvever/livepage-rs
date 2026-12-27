# LivePage preview and deployment performance

27 December 2026 · Apple M1, 16 GiB RAM, external T7 storage, Chrome 159.0.8154.113, Node 24.22.2. All seven Miaoda templates and 30 pinned public projects built, displayed a source change and produced ZIPs. The measurements cover three different workflows. Only the 15 pooled apps support the same repeated workspace test.

**The direct startup goal is still open.** All six previously slow apps passed 100 ms p95 when an editor had already loaded the preview. Only Vitesse Lite passed from a new workspace on the cached pool. For fast direct edits and lower memory use, keep one managed tab. For a predictable next page, warm one frame in the editor.

See the [Vite operation profile](docs/vite-profile.md) for separate direct-development measurements on two pinned projects, including network traffic, first and repeated ZIPs, and the remaining bottlenecks.

## What the editor waits for

- **A fresh workspace on a cached pool** took **215.8 ms p95** to show actual app content. The first saved edit appeared in **64.4 ms p95**. 8/15 apps passed the 100 ms startup target and 14/15 passed the edit target. The clock includes workspace creation (2.9 ms p95) or the save (11.6 ms p95) respectively.
- **An editor with a ready frame** took **53.9 ms p95** from open to visible content and **106.7 ms p95** for the first saved edit. 15/15 and 12/15 apps passed. Preparing the frame took 375.2 ms p95. Starting with no ready frame and waiting through reveal took **416.5 ms p95**. Preloading helps when the host can start work during template selection or before the agent opens the preview.
- **The six previous misses** were the dashboard, A Dark Room, Memos, Vitesse Lite, IT Tools and Uptime Kuma. 1/6 passed on direct navigation, 6/6 passed on reveal and 4/6 passed on the following edit. Their combined p95 was 233.5 ms direct, 78.9 ms to reveal and 167.4 ms to edit a revealed page.
- **Component logic and imports** accounted for 220 trials in each pass. Edit p95 was 46.8 ms direct and 82.2 ms after reveal. The other 80 trials changed HTML or plain JS. A Dark Room reloaded the page after changing an external script. Uptime Kuma and the Redux example also exceeded 100 ms p95 for edits in the embedded test. Neither pass needed a Vite development server during workspace use.

### Why the previous p95 was 223.6 ms

The [previous run](https://github.com/wolvever/livepage-rs/blob/3a88c217425722ce179861481674829c3ebf4700/PERF.md) reused a compiled template. Every workspace still opened a new origin and ran the app. Across the 120 trials for the six slower apps, creation took 2.3 ms p95 and the document was ready at 36.5 ms p95. The measured interval from DOM readiness to visible content was **206.0 ms p95**. These are independent percentiles. A Dark Room loaded 75 resources. Memos and Uptime Kuma transferred about 2.9 and 2.8 MB. Script execution, data requests, rendering and the two-frame check all run on this path.

One first visit before sampling took 10.1 seconds for A Dark Room. The outer DOM was ready at 31.0 ms. The page attempts an external jQuery request and has a local fallback. The test blocks external traffic. The timing trace alone cannot identify the full cause of that delay.

LivePage starts multi-file HTML during parsing and skips an extra HTML fetch when a script edit needs a reload. The [editor slot](docs/api.md#preload-an-embedded-preview) starts the live app once, keeps it mounted and removes stale frames. The visible check still runs after reveal. The slot runs app code and makes requests before open. Use it only for a selected workspace. Keep direct navigation when the choice is uncertain or memory is tight.

### Chrome and CPU

The dashboard test opened 100 new workspaces after one warm-up and made a component and import edit in each. Each line gives Chrome footprint after the warm-up and after the last edit.

- Standard Chrome with one reused tab measured 291.9 → 441.6 MiB in Chrome, 454.5 MiB combined at visit 100.
- Managed Chrome settings with one reused tab measured 215.2 → 338.1 MiB in Chrome, 352.1 MiB combined at visit 100.
- One persistent editor and its cross-site frame measured 237.3 → 716.2 MiB in Chrome, 726.7 MiB combined at visit 100.
- One managed browser with a fresh context for each editor measured 245.1 → 247.6 MiB in Chrome, 260.2 MiB combined at visit 100.

For that last series, p95 was 454.3 ms to create the context, initialize the editor and load the frame, 38.9 ms to reveal it and 34.7 ms to show the first edit. The full request through reveal took 490.7 ms p95. The dashboard's persistent editor took 227.0 ms p95 through reveal in the 100-workspace series. Use disposable contexts for sandbox automation when the editor can prepare in advance. This is a Playwright lifecycle comparison. LivePage never closes a user's own Chrome context.

The managed tab used 23.4% less Chrome memory at visit 100 than standard Chrome on the same build. The previous direct run ended at 444.5 MiB in Chrome and 456.5 MiB combined. This comparison measures browser settings. The service already used these settings for sandbox checks. Managed Chrome uses a single raster thread, small disposable caches and V8 size optimization. Those settings apply to the controlled browser only. A host embedding the preview pays for the editor and may retain a separate renderer. Chrome memory continued to grow across repeated frame replacements. Explicitly switching a discarded frame to a blank document gave 729.6 MiB at visit 100, so the editor removes the frame directly. The test closes the frame and deletes each workspace. It does not measure concurrent tabs or establish a memory ceiling.

Across the 14 paired pooled apps, the median series used 4.1 CPU seconds and 223.3 MiB for direct previews, 3.8 CPU seconds and 299.8 MiB for the editor and 27.5 CPU seconds and 564.5 MiB for stock Vite. LivePage recorded lower direct startup p95 on 14/14 apps and lower edit p95 on 14/14. Other builds, tests and disk activity overlapped part of the Vite pass. Use the table for observed times on this shared machine. It cannot isolate the speed gain from one code change.

## Deployment files

- **Existing output** took a median **43.0 ms** to package across 37 apps. 22/37 took under 100 ms. Each app value is the median of three CLI runs. The slowest took 2433.0 ms. LivePage streams the output once, stores files without compression and publishes a completed ZIP atomically. This works for any tool that produces a deployment directory.
- **Edited workspace** exports across 15 apps took a median **4359.4 ms** on first request and **19.2 ms** on repeat. 12/15 repeats took under 100 ms. The seven native or HTML projects had a median first export of 19.7 ms. The eight prepared Vite projects had a median of 23.9 seconds. A changed Vite app needs its production compiler. The server reuses that output for the same saved revision and base. The CLI now allows five minutes for large builds.
- Every ZIP from an output directory was checked for exact entry names, file bytes and relative link targets. Both workspace downloads passed ZIP integrity and entry-point checks. Next.js and Remix used staged server files and manifests. Reveal included its root HTML. SDK outputs require their target environments. SSR projects can require a runtime, installed dependencies, configuration and services. The checks did not start production services or publish to a CDN.

## Results by app

All preview and ZIP times are milliseconds. Build and prepare times are seconds. CPU is cumulative process time in seconds. Memory is the summed physical footprint in MiB of the server and Chrome process trees at the end of a series. These samples exclude exited workers and the build step. They do not measure peaks. A dash means no comparable path was measured.

**Navigate / edit** includes direct startup and the first source change. **Preload / open / edit** separates background preparation, reveal and the first edit. **Pack** starts with existing deployment files. **First ZIP / repeat** starts from an edited live workspace and ends when the CLI has written the file.

| App | Path | Build s | Prepare s | Navigate / edit ms | Preload / open / edit ms | Vite start / edit ms | LP CPU s / MiB | Preload CPU s / MiB | Vite CPU s / MiB | Pack ms | First ZIP / repeat ms | Check |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| Miaoda 01 · React UI | pool · 8.3.8 | 6.8 | 8.4 | 82.1 / 33.7 | 61.8 / 33.9 / 35.1 | 707.8 / 722.8 | 3.9 / 221.4 | 3.7 / 287.0 | 27.1 / 727.2 | 13.9 | 4984.2 / 14.0 | component + import |
| Miaoda 02 · React starter | pool · 8.2.1 | 5.3 | 6.3 | 82.0 / 48.8 | 88.0 / 32.2 / 35.1 | 729.8 / 485.4 | 3.7 / 224.7 | 3.6 / 281.9 | 20.6 / 461.9 | 15.5 | 4359.4 / 19.2 | component + import · Vite reload |
| Miaoda 03 · React dashboard | pool · 6.4.6 | 23.6 | 26.6 | 198.0 / 47.8 | 276.2 / 87.5 / 73.5 | 892.1 / 898.1 | 7.9 / 368.2 | 8.5 / 468.1 | 57.9 / 1272.6 | 30.6 | 30701.4 / 30.7 | component + import |
| Miaoda 04 · game canvas | SDK · 8.4.0 | 75.5 | — | 159.8 / 18534.9 | — | 214.1 / 19107.8 | 2.6 / 219.3 | — | 2.9 / 262.4 | 13.7 | — | SDK rebuild |
| Miaoda 05 · Taro H5 | SDK · 8.4.0 | 46.7 | — | 167.0 / 40032.1 | — | 240.1 / 40540.9 | 2.7 / 222.7 | — | 3.4 / 265.1 | 13.2 | — | SDK rebuild |
| Miaoda 06 · mini program web | SDK · 8.4.0 | 33.0 | — | 424.0 / 16949.9 | — | 575.7 / 18153.7 | 4.6 / 309.7 | — | 6.2 / 324.3 | 43.0 | — | SDK rebuild |
| Miaoda 07 · Expo Web | SDK · 8.4.0 | 170.6 | — | 246.3 / 33934.4 | — | 212.2 / 34580.4 | 3.9 / 349.1 | — | 4.4 / 398.4 | 78.2 | — | SDK rebuild |
| gabrielecirulli/2048 | pool · 8.4.0 | 0.054 | 0.020 | 83.8 / 39.2 | 103.4 / 37.4 / 54.9 | 695.7 / 1175.9 | 4.6 / 247.9 | 4.6 / 335.9 | 16.2 / 282.7 | 16.7 | 471.0 / 28.0 | HTML |
| bradtraversy/50projects50days | pool · 8.4.0 | 0.015 | 0.014 | 87.9 / 33.5 | 180.6 / 50.2 / 90.1 | 216.4 / 265.4 | 3.4 / 192.1 | 3.3 / 244.6 | 13.6 / 247.0 | 15.6 | 18.1 / 15.0 | HTML |
| doublespeakgames/adarkroom | pool · 8.4.0 | 0.327 | 0.119 | 169.6 / 134.4 | 435.6 / 68.9 / 199.2 | 521.5 / 384.3 | 10.0 / 301.2 | 9.6 / 325.4 | 35.6 / 492.8 | 70.7 | 26.9 / 46.6 | JS |
| simonw/tools | pool · 8.4.0 | 0.023 | 0.012 | 68.5 / 34.9 | 49.4 / 35.7 / 50.1 | 266.7 / 335.4 | 3.6 / 222.0 | 3.7 / 285.0 | 13.5 / 265.9 | 16.0 | 30.8 / 47.8 | HTML |
| tastejs/todomvc | dev ×2 | 11.2 | — | 148.2 / 6199.6 | — | — | 5.1 / 329.8 | — | — | 17.4 | — | project · reload |
| hakimel/reveal.js | dev ×2 | 31.1 | — | 433.4 / 549.6 | — | 433.4 / 549.6 | 5.4 / 788.0 | — | — | 130.9 | — | same Vite |
| midudev/aprendiendo-react | pool · 4.1.1 | 0.297 | 0.504 | 66.9 / 34.2 | 50.1 / 28.9 / 34.5 | 293.0 / 392.2 | 3.3 / 209.4 | 3.1 / 270.5 | 15.2 / 323.8 | 20.1 | 12.2 / 12.7 | component + import · Vite reload |
| alan2207/bulletproof-react | dev ×2 | 26.6 | — | 633.1 / 292.2 | — | 633.1 / 292.2 | 8.5 / 871.7 | — | — | 33.4 | — | same Vite |
| usememos/memos | pool · 8.3.8 | 49.9 | 137.6 | 232.2 / 58.9 | 194.2 / 44.2 / 49.7 | 2709.4 / 5299.9 | 11.8 / 436.1 | 10.6 / 553.2 | 157.2 / 1935.0 | 332.3 | 57353.8 / 327.7 | component + import · Vite error |
| excalidraw/excalidraw | dev ×2 | 165.4 | — | 6633.9 / 223.2 | — | 6633.9 / 223.2 | 40.9 / 2349.5 | — | — | 1036.2 | — | same Vite |
| TanStack/query | pool · 8.3.8 | 0.597 | 0.469 | 100.8 / 34.7 | 86.4 / 36.0 / 33.9 | 1046.0 / 721.5 | 4.0 / 205.1 | 3.6 / 255.5 | 28.0 / 597.7 | 12.8 | 19.7 / 13.2 | component + import |
| gothinkster/react-redux-realworld-example-app | pool · 8.4.0 | 0.325 | 0.317 | 117.6 / 34.7 | 173.4 / 52.3 / 107.4 | — | 3.9 / 207.4 | 3.7 / 273.9 | — | 13.0 | 14.2 / 13.3 | component + import · no Vite entry |
| taniarascia/takenote | dev ×3 | 110.4 | — | 116.1 / 2436.6 | — | — | 35.2 / 1434.0 | — | — | 316.9 | — | incremental |
| shadcn-ui/taxonomy | dev ×3 | 213.5 | — | 1281.8 / 3044.3 | — | — | 36.3 / 1940.1 | — | — | 552.3 | — | incremental |
| vercel/commerce | dev ×2 | 35.7 | — | 882.1 / 1978.8 | — | — | 16.8 / 1132.5 | — | — | 331.2 | — | project · error |
| tldraw/make-real | dev ×2 | 140.7 | — | 10754.2 / 21342.9 | — | — | 61.0 / 2120.9 | — | — | 204.5 | — | project · reload · error |
| remix-run/indie-stack | dev ×3 | 7.1 | — | 98.7 / 986.1 | — | — | 6.8 / 644.1 | — | — | 21.4 | — | incremental |
| antfu/vitesse-lite | pool · 8.2.2 | 7.2 | 13.0 | 96.9 / 35.0 | 111.9 / 37.6 / 51.0 | 335.8 / 326.7 | 3.7 / 204.1 | 3.5 / 271.8 | 20.0 / 531.4 | 13.9 | 11406.5 / 16.5 | component + import |
| antfu/vitesse | pool · 8.3.3 | 21.1 | 19.2 | 82.9 / 34.8 | 56.5 / 34.3 / 34.8 | 268.1 / 384.2 | 4.3 / 215.6 | 3.9 / 312.5 | 29.0 / 746.2 | 15.1 | 46548.4 / 18.4 | component + import |
| CorentinTh/it-tools | pool · 4.4.9 | 137.2 | 239.2 | 233.9 / 43.9 | 498.8 / 80.2 / 87.8 | 955.3 / 704.6 | 10.6 / 545.6 | 10.9 / 523.0 | 98.7 / 3254.9 | 340.2 | 272988.5 / 647.1 | component + import |
| louislam/uptime-kuma | pool · 8.1.7 | 8.5 | 43.6 | 264.2 / 33.9 | 423.7 / 76.3 / 115.3 | 619.1 / 599.0 | 8.2 / 381.0 | 8.3 / 477.3 | 64.6 / 1137.1 | 218.4 | 17183.9 / 230.4 | component + import |
| PanJiaChen/vue-element-admin | dev ×2 | 100.0 | — | 434.3 / 960.3 | — | — | 35.1 / 1620.6 | — | — | 299.6 | — | project |
| vuejs/docs | dev ×2 | 40.8 | — | 869.5 / 121.7 | — | — | 6.7 / 623.1 | — | — | 727.0 | — | project |
| nuxt/hackernews | dev ×2 | 17.2 | — | 822.9 / 1323.1 | — | — | 14.1 / 939.0 | — | — | 45.1 | — | project |
| elk-zone/elk | dev ×3 | 312.7 | — | 6538.3 / 390.0 | — | — | 55.2 / 2703.9 | — | — | 2433.0 | — | incremental · warm deps |
| sveltejs/realworld | dev ×2 | 9.1 | — | 601.5 / 7219.9 | — | 601.5 / 7219.9 | 7.1 / 612.6 | — | — | 41.8 | — | same Vite · reload |
| solidjs/solid-docs | dev ×3 | 200.3 | — | 3285.1 / 14415.5 | — | 3285.1 / 14415.5 | 34.0 / 2047.4 | — | — | 1707.1 | — | incremental · same Vite · reload · hydration warning |
| preactjs/preact-www | dev ×2 | 24.0 | — | 810.9 / 2094.8 | — | 810.9 / 2094.8 | 10.5 / 684.5 | — | — | 541.2 | — | same Vite |
| satnaing/astro-paper | dev ×2 | 39.7 | — | 565.7 / 507.9 | — | — | 15.9 / 945.4 | — | — | 383.8 | — | project |
| gothinkster/angular-realworld-example-app | dev ×2 | 22.2 | — | 505.6 / 4515.5 | — | — | 21.0 / 1436.2 | — | — | 20.6 | — | project |

## How to read the results

- **Pool** uses one running template service and browser per app. Each series has one warm-up and 20 new workspaces with distinct origins. P95 uses nearest rank across individual trials. The test checks actual app text on two animation frames. It submits the source at revision zero, checks saved revision one, then verifies the computed result. Chrome launch, service startup and template preparation happen before the clock starts. A warm-up still opens a real workspace and makes a real source change. A new import adds a helper module and calls it from a React or Vue render expression. More complex module changes can still start a Vite worker.
- **Vite** uses the installed version shown in the path, or the benchmark installation for plain HTML. The stock server stays up. Each trial opens a new tab in one browser context, loads the page and writes the same changes to disk. It restores the files after each trial. The pool reuses a tab. Stock Vite can reuse the origin and must detect a filesystem change. The harness waits six seconds before a recovery reload and includes both in edit time. The stock Memos run includes dependency initialization effects and an application error. A missing Vite entry means the app requires a different setup.
- **Dev** means one warm navigation and the first of two or three real file edits with the app's own development script. The count appears in the path column. These are individual measurements. A repeated Vite value in a dev row denotes the same running server. A reload means the browser test reloaded the page to confirm at least one edit.
- **SDK** uses the platform build tool and 20 browser loads of generated files. Vite serves the same files. Each edit time adds one measured SDK rebuild to the first verified load of its new output. Game canvas checks use a browser harness and the mini program uses a local feed. These rows cover browser behavior only.

### Five apps that previously rebuilt

Each app kept its development server running for three direct file changes. No production build ran between edits. The three measured edit times in milliseconds were as follows.

- Remix Indie Stack used `remix dev --manual` and took 986.1 / 1132.5 / 799.7.
- TakeNote used the webpack frontend with Node 22, Dart Sass 1.98 and PostCSS 8.5.35 and took 2436.6 / 2359.4 / 2544.0.
- Taxonomy used `next dev` with local environment fixtures and took 3044.3 / 2549.6 / 2556.0.
- Elk used `nuxt dev --no-fork` and took 390.0 / 241.8 / 2360.1. The first run displayed all edits and reported a dynamic import failure during dependency optimization. The table uses the repeat with warm dependencies.
- Solid Docs used the [MDX test configuration](bench/solid.config.ts) and took 14415.5 / 12833.7 / 13776.3. It loads the theme component explicitly and precompiles two transitive CommonJS dependencies. The test allowed 13 seconds before a recovery reload. It needed 2 recovery reloads. Chrome logged a hydration mismatch. This case verifies incremental compilation and updated text only.

LivePage runs an installed frontend directly with `dev --project -- BIN ARGS`. The benchmark chooses the tool from [the project checks](bench/checks.mjs). The host must install the project's dependencies and provide its configuration. This path preserves framework routing and file watching. A dev server can reload a whole document or need a restart for a configuration change.

**Coverage limits.** Commerce and Make Real displayed their edits and reported service errors. Stock Vite reported an invalid hook call on Memos. Selected apps use local API responses with external network access disabled. These checks do not cover login, external APIs or every route. Private template sources and installation data stay outside this repository.

## Reproduce

Use the [pinned public corpus](bench/projects.json) and [dependency instructions](docs/evaluation.md) with disposable copies. Install tools before timing and run one project at a time. The ZIP flag runs after preview sampling. Use the output directory command after the production build finishes.

```sh
cargo build --release --locked
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 20
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 20 --preload --zip
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode latency --logic --edits 100 --preload --fresh-context
node bench/matrix.mjs "$CORPUS" antfu/vitesse-lite --deps "$DEPS" --mode stock --logic --edits 20
node bench/matrix.mjs "$CORPUS" remix-run/indie-stack --deps "$DEPS" --mode browser --edits 3 --local
livepage build --dist dist --zip site.zip
```

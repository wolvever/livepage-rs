# First cross-stack evaluation

Run on 26 December 2026 on an Apple M1 with macOS 26.5.1, T7 storage, Chrome 159.0.8154.113, Node 24.22.2 and Bun 1.3.13. This is a local workstation run. See the [method and commands](evaluation.md) and [engine proposal](engine-design.md).

**Scope.** All 30 pinned source trees passed integrity and input checks. They contain 20,345 regular files and 332,929,296 bytes. Livepage attempted 30 builds. Eight emitted files. Ten stopped at missing packages, one at missing local config imports, nine at entry discovery, one at the source limit and one at Angular syntax. These are setup and routing diagnostics. They do not give a compatibility percentage.

**Interactive checks.** Five repositories had browser checks. Across all engine combinations, 21 of 28 trials completed 20 direct edits each. The other seven did not finish. React used the Follow Card project, React 18.2.0 and Vite 4.1.1. Vue used Vitesse Lite with Vite 8.2.2. Preact WWW used Vite 7.1.7. These three used their pinned dependencies. The cards test used Expanding Cards from 50 Projects in 50 Days, with Vite 8.4.0 in the Vite trial.

**Where time went.** Across projects the median full read was 17.112 ms and the median single-file read was 0.0305 ms. On TanStack Query they were 351.83 ms and 0.049 ms. A process restart with the dependency cache in place still took 647 ms for React and 3,145 ms for Vue under Node. Reopening the page on an already running worker took 101 ms and 262 ms. These are different operations. Repeated navigation already has a live module graph. Neither includes Chrome launch.

**Failures to keep in the comparison**

- Livepage automatic mode missed the Vue first page. Explicit Vite mode passed three times after fixing the initial URL for history routing.
- Livepage with Vite omitted local config imports from the Preact snapshot. Direct Vite loaded the same site. The home page's optional repository list was stubbed in the browser.
- Bun's HTML server could not resolve `/vite.svg` or `/favicon.svg` on the untouched React and Vue entries. Neither page reached the content check.
- Vite 4.1.1 running under Bun displayed the React page three times. Each trial timed out on the first file change. Vite under Node passed all three trials. This result applies to this version and filesystem.

Livepage's React Vite startup varied from 1.14 to 5.23 seconds. Three samples are too few to infer tail latency or attribute startup differences solely to the runtime. Each row below shows the number of complete trials. Failed runs are excluded from timing percentiles.

## Chrome results

All times are milliseconds. The startup and navigation columns are medians of completed trials. The restart keeps Vite’s on-disk cache at the same path. Edit percentiles pool 20 direct writes per completed trial. Memory is median server-tree physical footprint in MiB at the end of edits. Chrome and the driver are excluded. A single trial is a smoke check.

| App | Engine | Completed | Start to page | Restart to page | Repeat page | Edit p50 | Edit p95 | MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| vitesse-lite | bun | 0/1 | — | — | — | — | — | — |
| vitesse-lite | bun-vite | 3/3 | 3470.2 | 2877.9 | 243.7 | 99.5 | 145.8 | 349.5 |
| vitesse-lite | livepage | 0/1 | — | — | — | — | — | — |
| vitesse-lite | livepage-vite | 3/3 | 3923.7 | — | 266.4 | 68 | 100.6 | 387.7 |
| vitesse-lite | vite | 3/3 | 3935.3 | 3145.1 | 262.3 | 66.5 | 82.3 | 379.2 |
| 50projects50days | bun | 1/1 | 182.8 | — | 78 | 150.1 | 167 | 27.6 |
| 50projects50days | livepage | 1/1 | 437 | — | 91.4 | 66.3 | 68.1 | 4.4 |
| 50projects50days | vite | 1/1 | 1132.4 | 1265.6 | 98 | 183.4 | 200.3 | 67 |
| 2048 | livepage | 1/1 | 362.2 | — | 97.8 | 66.7 | 133.8 | 5.4 |
| aprendiendo-react | bun | 0/1 | — | — | — | — | — | — |
| aprendiendo-react | bun-vite | 0/3 | — | — | — | — | — | — |
| aprendiendo-react | livepage | 1/1 | 1523.5 | — | 60 | 50 | 67.8 | 6.4 |
| aprendiendo-react | livepage-vite | 3/3 | 4368.2 | — | 113.1 | 100 | 116.4 | 118.2 |
| aprendiendo-react | vite | 3/3 | 1162.9 | 646.9 | 101.4 | 100 | 116.9 | 114.4 |
| preact-www | livepage-vite | 0/1 | — | — | — | — | — | — |
| preact-www | vite | 1/1 | 5155.3 | 3066.1 | 252.2 | 747.9 | 801.6 | 418 |

## Source reads and build attempts

The source-only measurements use the full repository. Each build starts in the app directory from the [manifest](../bench/projects.json). Only React Follow Card, Vitesse Lite and Preact WWW had dependencies installed. The HTML cases used no package installation. All other results measure what Livepage does in a fresh source checkout. An output time only means the CLI emitted files. No release is certified by this table.

| Pinned repository | Stack | Files | MiB | Read all ms | One file ms | Build result |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| [gabrielecirulli/2048](https://github.com/gabrielecirulli/2048/tree/478b6ec346e3787f589e4af751378d06ded4cbbc) | HTML | 34 | 0.58 | 2.63 | 0.029 | Output 64.1 ms |
| [bradtraversy/50projects50days](https://github.com/bradtraversy/50projects50days/tree/c92b0bc3a87fc95d44b89552b7b6a2eeb36ca481) | HTML | 167 | 0.53 | 10.19 | 0.049 | Output 14.6 ms |
| [doublespeakgames/adarkroom](https://github.com/doublespeakgames/adarkroom/tree/1fada4620b6c66bd07bf15a3f1eb8223df8bc1d7) | HTML | 231 | 9.80 | 17.05 | 0.049 | Output 163.6 ms |
| [simonw/tools](https://github.com/simonw/tools/tree/61cd816bcc99e85819307543f1c5fb52def631f3) | HTML | 696 | 37.28 | 46.50 | 0.029 | Source limit |
| [tastejs/todomvc](https://github.com/tastejs/todomvc/tree/ff43b02e59dfa604386bb382034b2cd07c2bcd8a) | Webpack | 4,477 | 86.95 | 359.48 | 0.049 | Output 17.9 ms |
| [hakimel/reveal.js](https://github.com/hakimel/reveal.js/tree/e240e175232fa2de660a02bc0d7bf5f655b159bb) | Vite | 230 | 11.22 | 17.17 | 0.047 | Missing import |
| [midudev/aprendiendo-react](https://github.com/midudev/aprendiendo-react/tree/10d39f943ab91aa70f4d1942515b44830bae2613) | React/Vite | 308 | 1.26 | 20.89 | 0.030 | Output 285.0 ms |
| [alan2207/bulletproof-react](https://github.com/alan2207/bulletproof-react/tree/9506629ed003a561c6627735480cce4994244bb4) | React/Vite | 535 | 2.52 | 39.08 | 0.020 | Missing import |
| [usememos/memos](https://github.com/usememos/memos/tree/d45e355dfd0b7c292b8e25dfdbf005816b562613) | React/Vite | 1,572 | 16.67 | 81.63 | 0.017 | Missing import |
| [excalidraw/excalidraw](https://github.com/excalidraw/excalidraw/tree/c2afe49b0c37eef1983e65fc6a4a15d873a1fd0c) | React/Vite | 1,482 | 57.11 | 83.00 | 0.031 | Missing import |
| [TanStack/query](https://github.com/TanStack/query/tree/591530f5225c75c7a2383fcab4a7fed61736a0cf) | React/Vite | 5,586 | 35.00 | 351.83 | 0.049 | Missing import |
| [gothinkster/react-redux-realworld-example-app](https://github.com/gothinkster/react-redux-realworld-example-app/tree/ee72eba4056392c95a27bc48d385d3f54ba38a18) | React/CRA | 45 | 0.16 | 1.24 | 0.016 | No entry |
| [taniarascia/takenote](https://github.com/taniarascia/takenote/tree/e0eddbb9a21ae4cf4c4c7c183f29cfd666e08331) | React/Webpack | 178 | 4.23 | 10.25 | 0.017 | No entry |
| [shadcn-ui/taxonomy](https://github.com/shadcn-ui/taxonomy/tree/298a8857c7128a0d121e7f699dfd729f23b3966d) | Next | 188 | 2.06 | 9.42 | 0.046 | No entry |
| [vercel/commerce](https://github.com/vercel/commerce/tree/f7521d57d29f0eb3d23c1399cf9bb299d61fcd21) | Next | 78 | 0.47 | 4.23 | 0.046 | No entry |
| [tldraw/make-real](https://github.com/tldraw/make-real/tree/928c4c4176fbe84fef4e4c3573e325d12cddbe4d) | Next | 68 | 2.08 | 4.44 | 0.047 | No entry |
| [remix-run/indie-stack](https://github.com/remix-run/indie-stack/tree/56abb93bf81f635b574d9ca23eed05602699458a) | Remix | 69 | 0.10 | 4.60 | 0.029 | No entry |
| [antfu/vitesse-lite](https://github.com/antfu/vitesse-lite/tree/0b352977755e1f7f6399698e308777760409ca71) | Vue/Vite | 39 | 0.30 | 2.56 | 0.017 | Output 5252.3 ms |
| [antfu/vitesse](https://github.com/antfu/vitesse/tree/a8785264f83c2ebe1b3cf689296775a4949957c8) | Vue/ViteSSG | 81 | 0.62 | 5.00 | 0.018 | Missing import |
| [CorentinTh/it-tools](https://github.com/CorentinTh/it-tools/tree/d505845f918e946ec300af7b36efc107e2f66e9e) | Vue/Vite | 498 | 1.53 | 31.14 | 0.016 | Missing import |
| [louislam/uptime-kuma](https://github.com/louislam/uptime-kuma/tree/90ad84f78c9f4ae9a00b0dc38cc90496694e6b73) | Vue/Vite | 981 | 9.16 | 43.39 | 0.046 | Missing import |
| [PanJiaChen/vue-element-admin](https://github.com/PanJiaChen/vue-element-admin/tree/6858a9ad67483025f6a9432a926beb9327037be3) | Vue/CLI | 307 | 1.33 | 21.26 | 0.045 | Missing import |
| [vuejs/docs](https://github.com/vuejs/docs/tree/f66b5825d64a722ea6abc6eaae9974aa09c0c109) | VitePress | 515 | 5.56 | 26.33 | 0.016 | Output 112.6 ms |
| [nuxt/hackernews](https://github.com/nuxt/hackernews/tree/c2454270057f71fe93c6a12b8a7139d5d29f676d) | Nuxt | 43 | 0.40 | 2.40 | 0.046 | No entry |
| [elk-zone/elk](https://github.com/elk-zone/elk/tree/8b6ffc779891afa4282fd50545e90719a5e575b7) | Nuxt | 576 | 6.53 | 33.32 | 0.020 | No entry |
| [sveltejs/realworld](https://github.com/sveltejs/realworld/tree/df796708040f5200ec572b28ab7f88ecee5794dd) | SvelteKit | 62 | 0.19 | 3.68 | 0.018 | Output 18.4 ms |
| [solidjs/solid-docs](https://github.com/solidjs/solid-docs/tree/6c3aad68785afde886478ad9a33a8e9fac1712ca) | SolidStart | 418 | 10.62 | 28.26 | 0.046 | Missing import |
| [preactjs/preact-www](https://github.com/preactjs/preact-www/tree/9bf32a4f9070875ce909139da30069700daae297) | Preact/Vite | 640 | 7.05 | 38.00 | 0.050 | Missing import |
| [satnaing/astro-paper](https://github.com/satnaing/astro-paper/tree/217c4e3362aa481951a6e1cc8ebde4a468f1074c) | Astro | 153 | 5.81 | 8.04 | 0.018 | No entry |
| [gothinkster/angular-realworld-example-app](https://github.com/gothinkster/angular-realworld-example-app/tree/a7a19c511b0b25aab1d929a4c0fe6ba55aaeff5c) | Angular | 88 | 0.37 | 6.39 | 0.047 | Syntax error |

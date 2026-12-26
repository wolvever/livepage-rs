# Choosing a preview engine for an arbitrary checkout

The compatibility target is the behavior of the app's own development and release commands. A fast first frame that omits the user's route, generated CSS or event handlers is a failed preview. Treat the following as a design proposal. The [current modes](web-preview.md) and [evaluation](evaluation.md) describe the implementation.

## Keep the Rust service. Limit the compiler.

| Component | Responsibility |
| --- | --- |
| Rust service | Template index, revision ownership, file events, durable saves, streaming drafts, process budgets, preview URLs, diagnostics, browser sessions and artifact delivery |
| Native renderer | Standalone HTML, DOM and measured React or Vue cases with known entry, imports, mounts and styles. Keep the in-browser editor for these cases. |
| Project Vite | Load the installed version and real config for Vite apps. Let Vite own resolution, dependency optimization, module invalidation and hot updates. |
| Framework command | Use the chosen workspace's own command for Next, Nuxt, Astro, SvelteKit, Angular, Webpack and other framework servers. Use the matching production command and preserve static output versus server runtime requirements. |
| Bun | Respect projects that already depend on Bun. Test running Vite under Bun as a separate change from selecting Bun's HTML server. |

Select a package root, workspace, lockfile, runtime and scripts together. A transitive dependency on Vite does not mean an app can run `vite` directly. Recognize framework-owned scripts before looking for a generic HTML entry. Return a concise reason and a missing requirement if the project needs a database, secrets, a generated SDK or another service. Never install packages or run third-party scripts just to identify the stack.

Promote a template to a faster path only after comparing the first route, a second route, interactions, styling, browser errors, a source edit and release output against the project baseline. Reevaluate when an agent changes the toolchain or starts using unsupported syntax. If the fast path diverges, retain the current workspace and reopen it with the project server. Report the change to the agent. Do not silently replace a failed project command with a different app.

## Minimize sandbox filesystem work

1. **Prepare once per template version.** Read the repository and lockfile once on a builder. Install frozen dependencies for the target OS and runtime. Record a path index and file hashes. Start the actual project, resolve its config, visit the first route, finish dependency optimization and capture the requested module list. Save a preview of that exact revision separately from any release artifact.
2. **Mount on demand.** Use an immutable lower layer for sources, dependencies and reusable cache files. Give each workspace its own writable upper layer. Keep absolute paths stable inside the sandbox for tools that embed them. Prefer a filesystem overlay over a virtual source API for arbitrary projects. Config readers, Sass, glob imports, symlinks and generated routes often bypass module load hooks.
3. **Warm by demand.** Start one worker for the active app while returning an exact cached preview. Reuse one Chrome process per sandbox with separate browser contexts for independent checks. Share passive files, never a mutable Vite graph, HMR socket, browser session or credentials between independent workspaces. Set concurrent preparation limits from CPU quota. Track total cgroup memory including browser, helper processes and file cache. Evict idle workers before crossing the memory budget.
4. **Handle changes once.** Collect direct writes and API saves into the same revision stream. Coalesce atomic saves and duplicate watcher events. Keep incomplete drafts in memory. Commit completed changes durably before reporting success. Update the affected private files, invalidate importers and refresh the visible page. Distinguish “saved” from “rendered”. Preserve the last good revision on a syntax error. Reconcile the affected subtree after a dropped watcher event. A normal edit should scale with changed bytes and affected imports.
5. **Build on request.** Reuse a validated artifact for an identical revision, mode, target and public base. Otherwise run the project's release pipeline, hash outputs and reuse identical asset blobs. Vite dev transforms cannot stand in for a production bundle. Serve static files or report required server runtime outputs explicitly.

A template key needs the source revision, dependency graph and patches, OS, architecture, runtime and compiler versions, config and its imports, mode, public environment inputs, base URL and workspace path assumptions. Keep secrets out of shared artifacts. Separate dependency and source keys so an ordinary text edit keeps the dependency layer. Some configuration reads arbitrary files or runs nondeterministic code. Share only artifacts with known inputs. Publish completed entries atomically and let each workspace write new optimizer output privately.

## Programmable Vite

The [JavaScript API](https://vite.dev/guide/api-javascript) exposes the dev server and module transformations. Modern Vite already uses [Rolldown and Oxc](https://vite.dev/guide/why). A second implementation of the whole compiler would duplicate work. In [Vite's request handler](https://github.com/vitejs/vite/blob/main/packages/vite/src/node/server/transformRequest.ts), transformed modules are held by the live module graph. [Optimized dependencies](https://vite.dev/guide/dep-pre-bundling) can survive on disk. Measure both layers independently.

```js
// Illustrative adapter for a project version that supports server.warmup.
// The app provides Vite, root, the private cache view and the measured entry list.
const server = await vite.createServer({
  root,
  cacheDir: privateCacheView,
  server: {
    host: '127.0.0.1',
    open: false,
    warmup: { clientFiles: firstRouteFiles }
  }
})
await server.listen()
```

Use a short [warmup list](https://vite.dev/guide/performance) learned from successful visits. Older versions can prefetch individual URLs with `transformRequest`. For SSR warm only the server modules that service the first route. Include repeatedly discovered late dependencies in [optimizeDeps.include](https://vite.dev/config/dep-optimization-options) when the project supports it. Keep discovery enabled for new code. Honor each project's hooks, aliases and asset paths. Move optional linting, type checks, diagnostics and release work out of the keystroke path.

The current [snapshot adapter](../scripts/snapshot.mjs) materializes selected files into a new directory. The [Vite worker](../scripts/vite-dev.mjs) keeps the optimizer cache in the project's `.livepage/vite` directory across restarts. The [startup measurements](startup.md) show why the disk cache alone cannot replace a running server. A [mounted workspace](cli.md#prepared-previews) lets local workers reuse the prepared tree and write only changes. Preserve the server's conditional requests, asset caching and hot-update connection when routing previews. Keep Livepage authorization separate from project requests.

Bun offers an [integrated HTML server](https://bun.com/docs/bundler/fullstack) and can [run Vite's CLI](https://bun.com/guides/ecosystem/vite). Its [incremental graph](https://github.com/oven-sh/bun/blob/main/src/runtime/bake/dev_server/incremental_graph.rs) tracks changed files and edges and accounts for graph memory. Reuse the design of targeted invalidation and per-component memory measurement. Selecting Bun's HTML server bypasses Vite-specific transforms, implicit public assets and framework behavior. Make the choice from project evidence and measured equivalence.

# LivePage CLI

Run `livepage` or `livepage dev` in a trusted project. Open the printed URL and edit files directly. The [migration guide](migration.md) covers removed commands.

On Unix, a cached project can serve its first page while it registers the CLI session. Use `livepage preview --json` to read session details. The CLI waits for registration if needed. An edit still requires a matching `savedRevision` to confirm persistence.

## Start from a prepared folder

Install dependencies once in a trusted starter and leave it in place.

```sh
livepage cache ./starter --vite
livepage dev --template ./starter ./shop --vite -d
livepage -C ./shop preview --after src/App.tsx --role heading --expect Welcome --wait 5000
```

Use a new folder outside the starter. For a short name such as `miaoda-react`, set `LIVEPAGE_TEMPLATES` to the parent directory. An existing local path takes precedence. The new project gets its own source files, session and build directories. Copy-on-write depends on the filesystem. LivePage skips Git metadata, dependency folders, dist and npmrc files. It copies only public `VITE_*` assignments from root `.env` files, including local, development and production overrides. Source symlinks are rejected. Check other files for secrets before publishing.

On Unix, package links point to the starter's installed packages. Treat the starter as read-only. To change dependencies, stop the preview, move the generated node_modules aside, install privately with the project's package manager, then restart. Other platforms need a private install. Local Vite reads the starter's default prepared page only if the inputs and Vite path still match. Prepare a new version after dependency changes.

### Reuse dependencies across separate checkouts

On Unix, start from a trusted, single-package checkout with a lockfile and no `node_modules`. Keep the cache outside the project.

```sh
livepage cache ./starter --deps /data/livepage/deps --vite
livepage cache ./another-checkout --deps /data/livepage/deps --vite
livepage dev --template ./starter ./shop --vite -d
```

Only `cache --deps` can install packages. An npm lockfile selects `npm ci`. A pnpm lockfile selects `pnpm install --frozen-lockfile`. Both use `--prefer-offline` and can run package install scripts. The store must be private to trusted projects with the same registry and system configuration. Choose a different store after changing system libraries or user-level package manager settings. Use a private install for monorepos, local packages, patches and root install scripts.

If the manager reports that the lockfile and manifest are out of sync, LivePage retries once in a new temporary directory with `npm install` or `pnpm install --no-prefer-frozen-lockfile`. An explicit pnpm frozen lockfile policy still applies. The project manifest and lockfile stay unchanged. LivePage stores the result under a separate key and reports `dependencies.reconciled: true` on both installs and hits. Update the project lockfile to pin this resolution for other machines. Other install failures do not trigger a retry.

Each key includes the manifest, lockfile, project npmrc and pnpm settings, Node and package manager versions, platform, architecture, NODE_ENV and npm/pnpm configuration environment variables. Same-key installers serialize. Only a successful install publishes a dependency tree. Package links and the bin directory are local. Treat the shared targets as read-only. Keep the store mounted while links exist. An existing private install or mismatched links cause an error. Move them aside before retrying. JSON reports `dependencies.manager`, `dependencies.key` and `dependencies.hit` separately from the page cache.

To reuse compiler work across trusted checkouts, set the same absolute cache path before starting LivePage.

```sh
export LIVEPAGE_CACHE_DIR=/data/livepage/cache
livepage cache ./starter --deps /data/livepage/deps --vite --build --json
livepage dev --template ./starter ./shop --vite -d
livepage -C ./shop build --zip ../shop.zip
```

The package store holds read-only installations. The cache directory holds generated files and a private working directory while Vite runs. Keep both outside the source tree. Give separate tenants separate paths. With no shared path, Vite uses the project's `.livepage` directory.

A local preview and a production build can reuse Node compiler bytecode. Vite can reuse optimized packages across sequential checkouts with the same managed installation, root configuration and public environment. A busy or abandoned working directory forces a private fallback. Custom optimizer hooks and unresolved local includes also skip shared optimizer output. A package hit alone does not supply a rendered page or a production bundle.

### Prepare imports for future React edits

Run `livepage cache DIR --vite` once on the installed starter. The prepared React preview includes split chunks for common installed packages such as Lucide, date-fns and Streamdown. It also looks for UI components in `src/components/ui` and `src/components/common` and their direct package imports. If a source file already imports named Lucide or date-fns exports, LivePage keeps those imports small. List extra names in `livepage.imports` to prepare them. Otherwise a new name can start Vite. Sandbox Chrome warms selected libraries on the starter. A user's browser loads optional imports on demand. This increases cache size and preparation time. If optional modules break the build, LivePage retries without them.

Save new private JS or TS helpers and a plain CSS file under `src/` first. Save the default React component that imports them last. Relative paths work, as does `@/` when Vite maps it to `src/`. Helpers can use React and type imports. A change to the new stylesheet keeps the component mounted. For an existing stylesheet, LivePage can swap a linked asset if Vite preserved its source. If PostCSS added prefixes, it can append plain rules after a complete block. LivePage uses Vite for CSS modules, URLs, `@import`, new Tailwind utilities outside the prepared set, or deeper import graphs. Apps with glob imports skip automatic preparation.

To include specific named exports on the initial page, list them in the starter's `package.json` before running `cache --vite`.

```json
{
  "livepage": {
    "imports": {
      "date-fns": ["format"],
      "lucide-react": ["CalendarDays", "FileText"]
    }
  }
}
```

Choose installed, side-effect-free exports. Vite resolves them during the prepared preview build. They add to the initial page, so keep the list short. An eligible default React component can then add these imports and change its logic in one edit. Missing exports fail preparation. An import outside the prepared set can start Vite development. Production builds use the actual app imports. Vue and plain HTML retain their existing preview behavior.

## One process, several projects

```sh
mkdir -p scratch
livepage dev -d ./shop ./scratch
livepage -C shop preview
printf '%s\n' '<h1>Start</h1>' > scratch/index.html
livepage -C scratch preview h1 --expect Start
livepage -C scratch preview h1 --screenshot heading.png
livepage -C scratch build --zip site.zip
livepage stop scratch
livepage stop shop
```

The text output gives each folder its own URL, preview command and stop command. Each folder gets a loopback port, watcher and warm cache. The default foreground process stops on Ctrl+C. `-d` leaves the process running. Use `--port N` with one folder, or `--entry src/main.tsx` for an explicit entry. A blank folder waits for the first supported file. Existing dev sessions can be reused by path. Protect `.livepage/session.json` and keep it out of version control.

`-C DIR` selects a local project and makes output paths relative to that directory. Without it, `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` select a service workspace for remote requests. See [the reference](reference.md#cli) for all seven commands.

### Restart a preview

Repeat the same `dev -d` command to get the running URL. This also works with a matching `--entry` or a prepared `--vite` session. Use `stop` before changing the entry or switching from Rust to Vite.

After a stop, `dev` checks the editable checkout for changes. On Unix, the local index in `.livepage/cache/.sources` can supply unchanged source, config and public file contents. Keep it private. Removing it forces a new scan. An explicit `LIVEPAGE_CACHE_DIR` keeps automatic index updates out of the shared cache. To measure reuse, start in the foreground with `LIVEPAGE_PROFILE=1 livepage dev DIR`. The checkout line counts content reads and hits, excluding directory checks, compiled caches, dependencies and session recovery.

For many independent previews of one fixed revision, keep `livepage serve DIR --pool` running. New workspaces reuse the in-memory source and first page. Reopening a saved ID also checks the journal.

## Check a page in the sandbox

```sh
livepage preview --sandbox h1 --json
livepage preview --sandbox main --expect Welcome --wait 2000
```

This checks the sandbox page even when the user has a different state open in Chrome. Use `--viewer ID` separately to inspect that tab. One browser starts with `dev` or `serve`. Look for `inspectorReady:true` in `preview --json` before timing a check. Repeated checks can see timers and storage from the same page. Switching workspaces discards this state. See [browser lifetime and resource limits](sandbox.md).

For repeated actions, reuse one server. Send a fill, click and expected result together. LivePage talks directly to Chrome over the DevTools pipe. The built-in inspector needs no Playwright installation.

```sh
livepage preview --sandbox main
livepage preview output --steps '[{"fill":"#name","value":"Ada"},{"click":"#save"}]' --expect Ada
```

An external [agent-browser](https://github.com/vercel-labs/agent-browser) session can open the printed preview URL with `agent-browser open "$URL"`. Run `agent-browser snapshot -i` and use its own references for clicks. Each browser has separate state. Pass only the page URL. Keep session files and pairing links private.

## Connect a Chrome tab

```sh
livepage preview --connect
livepage preview --json
livepage preview h1 --viewer ID --expect Welcome
livepage preview --disconnect ID
```

Open the one-use link in Chrome. Use the printed commands to inspect or disconnect that tab. Keep the invitation private. The owner controls pairing. Agents can inspect a connected viewer with their workspace credential. See [Claude Code and Codex](agents.md#claude-code-and-codex).

## Short results and visual checks

```sh
livepage preview
livepage preview h1 --expect Welcome --wait 2000
livepage preview main --route / --json
livepage preview --screenshot page.png
livepage lint src/App.tsx --ignore TS6133
livepage build
```

For example, `livepage preview` prints the current link and the commands available for that session.

```text
http://127.0.0.1:5178/?preview=…  r1 saved
Inspect  livepage preview --sandbox
Capture  livepage preview --screenshot preview.png
Connect  livepage preview --connect
```

If a user has connected Chrome, the last line selects a tab by ID. A blank project lists entry files to create. Guidance keeps the project selected by `-C`. Use `--json` for scripts that parse output.

A sandbox inspection can show a button reference and an example action.

```text
http://127.0.0.1:5178/?preview=…
r1 /  Save
Chrome 159.0.8154.113  1280x720
1 controls  @f0311a42-1 Save
Example  livepage preview --steps '[{"click":"@f0311a42-1"}]'
```

Run a step only when the task calls for it. Use the reference from the current inspection. A stale reference requires a fresh inspection. If a selector or expected text is missing, the suggested inspection stays in the same sandbox or user tab.

A plain preview uses the current session. Add a selector to inspect the first match, `--viewer ID` to select one open tab, or `--expect TEXT` to wait for a substring. Use `--wait MS` up to 5,000 ms. A screenshot captures the sandbox page. It may differ from a user's signed-in tab. Use `--json` for structured results. Failed checks exit with a nonzero status.

After a direct edit use `--after FILE` with the relative source path. LivePage hashes the current text and waits for that revision. If the local watcher falls behind, LivePage checks that one file against the hash. It skips this check in pools and while a draft is open. Use `--mobile` for 390×844 or `--viewport 1440x900` to check responsive layouts. These options set the sandbox viewport. They leave the browser identity and input devices unchanged. Each call defaults to 1280×720. After actions, run `preview --reload --expect TEXT` within 30 seconds to check persistence. Switching workspaces or memory pressure can discard sandbox state earlier. Screenshots with `--json` include the path, byte count and inspection fields.

On a prepared React page, write new helpers and plain CSS first. Write the component that imports them last, then run `preview --sandbox --after src/Page.tsx` with that component's path. The local watcher can group up to eight new JS, TS or CSS paths under `src/`. It waits up to 200 ms after each new path. Duplicate notifications do not extend the wait. An existing file, component or matching `--after` ends the wait. The browser can check the page during the FULL sync. Check that `savedRevision` equals `revision` before relying on the save. For a guaranteed single revision, send one `changes` map to `POST /v2/editor/draft`.

For quick feedback use `lint --changed` after a clean lint. A live worker can narrow Biome and ESLint to changed scripts under src. Full checks run on a cold worker, after errors, deletions or rule changes, and for large trees. TypeScript checks the project and reuses incremental state with installed tsgo. Project tools take precedence over nested Miaoda devkit tools. Run `lint` before release.

## Actions and project development

```sh
livepage dev -d --vite ./shop
livepage -C ./shop preview --sandbox
livepage -C ./shop preview --steps '[{"fill":"#search","value":"tea"},{"click":"#apply"}]' --expect Tea
livepage -C ./shop preview --screenshot result.png
livepage -C ./shop build --zip site.zip
```

Use `--vite` for a trusted local project with an installed Vite and `index.html`. LivePage uses the prepared page when available and starts the development server for unsupported changes. The [engine table](web-preview.md) explains how the automatic choice works. Stop the running session before switching to Vite development.

`--steps` runs in the sandbox. It accepts a unique CSS selector, a visible role such as `role:button=Save` or an `@` reference from a recent sandbox inspection. For Markdown, try `role:strong` or `role:emphasis`. LivePage waits for missing, disabled, hidden or covered controls before acting. Use `--wait MS` for the entire sequence, including the final expectation. If the reference expired, inspect again. Avoid repeating a click when checking the result of a previous action. Use `--expect` or `--route` on a read.

Inspect `started` and `completed` even on `stale_revision`. A click may have run before a later edit arrived. Null means the outcome is unknown. Check the current page before retrying. Role matching covers common HTML controls, headings, strong text and explicit roles in the app document. It does not implement the full accessibility tree.

A local Vite production builder stays available for up to 5 idle seconds. Edits to existing scripts, Vue components and CSS under src can reuse its working directory and builder. A compatible incremental Vite graph can also follow up to eight new JS or TS helpers imported by a changed module. Changes to configuration, ambiguous import resolution and file discovery can require a clean build. LivePage keeps development and production output separate. Repeat the same build on an unchanged revision to reuse the release. Use `build --vite --zip site.zip` for the current release. Use `build --dist dist --zip site.zip` to include every file already in the output folder, including earlier hashed assets.

### Cached previews

For local Vite files, use `livepage dev DIR --cache FILE`. Supply one mounted file, `s3://bucket/key` or `bos://bucket/key`. LivePage checks the checkout before it reuses the page. See [local and remote cache inputs](vite-workspaces.md#start-a-local-checkout-with-a-published-cache).

To export an exact Vite revision from the same disk, NFS or object address, use `livepage build DIR --cache FILE --zip site.zip`. The directory needs matching dependencies. See [preview and export](vite-workspaces.md#preview-and-export-the-same-revision). Omit `--cache` to build your current edits.

Use `livepage cache DIR --build` to include the default Vite production output. Run this once where the dependencies are installed. It can reuse a matching preview and adds time and space for the production build. The CLI prints an export command. With `--json`, check for `"build":true` and use the returned `path`. An imported file retains its production output. Use `--from` separately, without `--build`. After a dependency replacement, run `livepage cache DIR --build --refresh`.

### Build after preview

For a pool, use `livepage cache ./shop --vite --build --refresh` once after upgrading. The builder can run a second production pass for a single React entry with static imports. It keeps the original output and a separate set of compressed production chunks. The pool shares these bytes across workspaces. An unchanged preview does not expand the extra chunks.

When an edit retains the original imports and their order, the default relative ZIP can reuse these chunks. Rust compiles the changed entry and its private JS or TS functions during preview. Export uses the production bindings, environment and CSS. It never runs the preview runtime in the exported app. This path can change chunk names, tree shaking and ZIP size. For a different public base, new package imports, changed CSS, new environment keys or other component edits, allow time for Vite. Set `LIVEPAGE_BUILD_REUSE=0` to disable reuse when preparing and serving. Set `LIVEPAGE_PROFILE=1` to check for `livepage production graph reused` in stderr.

Choose when Vite should compile the production files.

| Goal | Command | When compilation runs |
| --- | --- | --- |
| Preview and edit | `livepage dev ./shop -d` | On the first export if production output is missing |
| Export an unchanged starter | `livepage cache ./starter --build` | Once on the builder. A matching `dev --template` session can reuse it |
| Export after local edits | `livepage dev ./shop --build -d` | After a saved Vite preview settles |
| Export after edits in a pool | `livepage serve ./shop --pool --cache FILE.lp --build` | After the user or agent previews the saved workspace |

```sh
livepage dev ./shop --build -d
livepage -C ./shop preview --sandbox body
livepage -C ./shop preview --json
livepage -C ./shop build --zip ../site.zip
```

Use `--build` only with trusted projects. Vite can run project code on each displayed revision. The browser must report a successful preview or an agent must inspect it. The first view and compiled previews wait for 250 ms to combine related writes. After editing with a running Vite dev server, the delay is 750 ms because the browser can still be loading modules. A newer revision cancels pending work. A compile already in progress can finish only for its own revision. A status query alone cannot start a build. Saving a displayed draft makes it eligible. Native rendering and `--project` scripts have separate build paths.

`buildReady: true` means the default relative-base Vite release is in memory. You can request a ZIP at any time. A request during the quiet period starts immediately. A request during compilation shares its result. A new revision, another base URL or the web preset can require another build. An explicit `--cache FILE.lp` on the build command selects the original cache contents, even after edits.

LivePage runs one background build at a time per service. It reserves capacity for foreground work and skips preparation under memory pressure. The production worker is separate from the editor and can stay idle for 5 seconds. A compatible export can reuse it before the next background build starts. A background request times out after 30 seconds. A failed or skipped attempt leaves the ordinary export available.

Unclaimed output shares a 48 MiB budget. Small prepared ZIPs share a separate 4 MiB budget. The first request can still pay for packing a large ZIP. A published production cache avoids the first compile for that exact source. It does not start a production compiler for later edits.

### Private workspaces

For private edits against the default cache, run `livepage cache DIR` once and open a workspace.

```sh
livepage cache ./shop
livepage serve ./shop --workspace
```

The cache defaults to `.livepage/cache`. The cache command prints the path and a reuse command. JSON output includes `path` and `hit`. Vite also reports the file digest and byte count. Native builds report module and dependency reuse. An ordinary source folder can be a template. A workspace holds its own changes. Read `workspace.previewUrl` from the private startup record. For an unassigned pool, use `--pool`.

LivePage detects Vite from the local installation, lockfile, index.html and a Vite configuration or standard dev script. Use `--vite` to force Vite or `--entry FILE` to choose a native entry. Repeat that choice on the serve command. The server checks the project for changes when it uses a cache directory. Use `cache DIR --refresh` after changing external inputs. The Vite preview uses the `/site/` prefix. Use a separate build for deployment.

To store the cache elsewhere, use `cache DIR --outDir PATH`. To open one exact Vite revision without scanning the source, pass its `.lp` file to `serve DIR --cache FILE`. This opens a workspace by default. Omit `--workspace` whenever you specify `--cache`. For a remote file use [local prefetch](vite-workspaces.md#prefetch-before-the-first-workspace). Use `dev DIR --vite` to work directly on a checkout.

In a Vite pool, both `{}` and `{"files":["src/App.tsx"]}` serve the prepared page. The latter also returns a private directory. A new standalone JS or TS helper can save without a reload. LivePage checks syntax, module names, imports and Vite configuration. It uses Vite for uncertain cases such as file discovery by glob. For work that needs Vite from the start, set `"editing":true` on the [workspace request](api.md). This starts the project's installed Vite, warms up to 32 modules from the HTML entries and loads the development page on the first navigation. Changes that Vite can hot-update stay in that frame. Config edits or changes without an accepting module can still reload the app.

The pool creates one source layer on first use. Each worker gets a private tree. Files share disk blocks where the filesystem supports reflinks. Other filesystems copy the bytes. LivePage sends only changed files after startup. Compatible JavaScript, TypeScript and Vue reads can use a bounded memory cache. The on-disk tree remains complete for tools that read files directly. Custom loaders and file watchers take precedence.

Each worker slot has an exclusive dependency cache. Sequential workspaces can reuse a running graph after a clean reset. A fresh process at the same absolute path can also reuse validated optimized dependencies. Concurrent slots have separate writable caches. A worker without viewers releases its process after about 15–25 seconds of inactivity or sooner under memory pressure. A later request restores the session from its current revision.

Prepared previews start without a Vite development process by default. Set `LIVEPAGE_VITE_WARM=1` to reserve one worker ahead of the first editor. Workers stop after 15 idle seconds before assignment. Previews above 64 output files or 4 MiB skip speculative startup. Set `LIVEPAGE_PROFILE=1` to log configuration, server startup, graph warmup and individual hooks taking at least 5 ms. For tests on Vite 8.1 and later, `LIVEPAGE_VITE_BUNDLED=1` requests experimental bundled development. Verify that edits become visible before using that option on a project.

A prepared React 18+ or Vue 3 page can update one marked text child in place. For a first component edit, LivePage can also compile a default React function component against its original imports. The component remounts. Local state inside it resets. Vue supports plain setup components and can reuse unchanged scoped styles and CSS modules. Both frameworks can reuse the prepared result of a static dynamic import, glob, asset URL or worker expression when the same module keeps that expression unchanged. A different dependency can start the development server. A save can add several adjacent JS or TS files that export independent named functions. Use explicit extensions. Later saves can change those functions. A change outside these limits can start Vite. Deployment builds always use source files.

A browser can retain many old documents when a tab visits different ports on the same site. The local pool alternates batches between `127.0.0.1` and `localhost` so Chrome can release the previous renderer. Use the returned URLs unchanged. Each workspace keeps the same host for its lifetime.

Prepared projects can reuse a separate default relative-base production build across process restarts. This cache only applies to the initial disk revision. An edited workspace generates its own release. Preparation with `--refresh` clears the shared release. Keep `.livepage/cache` private. It can include source, assets, executable project code and build products.

`LIVEPAGE_MAX_FRAMEWORKS` limits live framework workers per process. The default is the smaller of four and the worker count. On cgroup v2, admission checks current free memory and concurrent reservations against the smaller finite memory limit. The default framework allowance is 512 MiB per worker. Change it with `LIVEPAGE_FRAMEWORK_MIB`. With a reservation of 512 MiB or less, pooled Vite processes favor smaller heaps and use 4 MiB V8 semi-spaces unless `NODE_OPTIONS` sets their size. A larger reservation keeps the Node defaults and can reduce latency. This setting does not cap RSS. `LIVEPAGE_BROWSER_MIB` sets the startup allowance for the inspector. The default is 96 MiB for Headless Shell and 224 MiB for full Chrome. A service that warms Chrome reserves 224 MiB by default for admission. Close unused workspaces to free slots. A parked browser closes after another 15 idle seconds. These controls cannot enforce a per-process maximum.

For a local Vite preview in a sandbox, add `--layer /templates/shop` to `livepage cache ./shop`. Use a new path outside the source tree. Mount that directory read-only as the lower layer of a fresh writable overlay. Set `LIVEPAGE_VITE_MOUNT` to its private merged directory for one `dev --vite` run. Livepage checks the file index and writes only changes. The sandbox must create and remove the mount. A second worker cannot claim the same view. Without the mount, Livepage uses a temporary copy. Pool workers use private working directories.

### Project scripts

```sh
livepage dev ./shop --project
livepage dev ./shop --project -- next dev
livepage build ./shop --project
livepage preview ./shop --project
```

Use these commands for a trusted checkout when the framework owns routing, transforms or the server. Development and builds run the project's npm scripts in place. They can execute arbitrary project code. Install dependencies first. Livepage uses the first of `dev`, `start`, `serve` and the first of `build`, `build:prod`. The server runs in the foreground. Set `--port` for a fixed port in a framework config. The returned URL opens the project's own server. It has no Livepage API, browser connection or template pool. Edit files directly. The build uses the project's output paths.

When a combined script starts an unrelated backend or a mock server, use `dev --project -- BIN ARGS`. The local CLI starts the installed tool from `node_modules/.bin` with development settings. It passes arguments directly without a shell. Put LivePage options such as `--port` before the separator. The checkout must be trusted. Use the framework's own hot update path while editing. A change to a route or server module may still reload the page.

After a build, `preview --project` runs a Nitro server from `.output/server/index.mjs` if present. A built Next.js project prefers the start script. Otherwise LivePage selects the first available script from `preview`, `start` and `serve`. For a static site, use `preview --dist DIR`. Rebuild after changing source files and restart the server for server-side changes.

## Files, ZIPs and Vite

```sh
livepage build
livepage build --outDir release --base /shop/
livepage build --zip site.zip --base https://cdn.example/shop/
livepage build --vite --outDir dist
livepage preview --dist dist
livepage build --dist dist --zip site.zip
livepage build ./shop --project --zip site.zip
```

A static build prints the absolute entry file path first. It also gives commands to open the built site and package those files. For example, `livepage build` in a directory named `/work/shop` can print the following.

```text
/work/shop/dist/index.html
5321 B  4 changed  memory
Preview  livepage preview --dist /work/shop/dist
ZIP      livepage build --dist /work/shop/dist --zip /work/shop/dist.zip
```

The CLI suggests a ZIP command only if the destination does not exist. An archive build prints the archive path. Outputs without a root `index.html` report the output directory when known. Use the project's own server for SSR.

Use `cache DIR --layer PATH` to also create a read-only source layer for a Vite worker.

Use `build --dist DIR --zip FILE` to package an existing deployment directory from any tool. LivePage streams files into a temporary ZIP and replaces the destination only after the archive is complete. Store the archive outside the input tree. All regular files are included, so use a dedicated output directory. Relative links within the output are preserved. External links and special files stop the export. Files use the ZIP store method to reduce CPU cost. Run this after the build finishes. Edits to source require fresh output.

For a project with one static output directory, `build --project --zip FILE` first runs its build script and requires a top-level `index.html` in the detected output. For SSR, package the complete server deployment directory with `--dist`. A runtime and its external services may still be required.

The first command writes `dist/`. A live session supplies a snapshot of the saved revision. Without a session the CLI builds from disk. A draft blocks a live export. The native component build reuses compiled modules, CSS and npm code. It writes hashed JS and CSS, supported public assets and finally `index.html`. It skips identical files and leaves other files in place. Reserve custom output folders for builds. Livepage records these folders under `.livepage/outputs` so their contents stay out of source scans. Use a fresh directory or a ZIP for an exact file set. No command uploads files.

```text
dist  891878 B  16 changed  memory
dist  891878 B  0 changed  memory
```

`--base` sets generated asset URLs. Root-relative URLs written inside app code still point at the root. For apps that use browser history, set the deployment path with `--base /` or `--base /shop/`. Serve the entry HTML for client routes. Reload a nested route to check that the scripts and styles still load. The default relative paths can resolve under the nested route. The preview's **Download ZIP** link remains tied to the displayed revision. The CLI adds deployment filenames and base options.

Use `--vite` for the installed project's Vite configuration. The first compile reads the current source snapshot and asks Vite for in-memory output. Repeating the same build reuses the last result for that revision and base. A changed revision requires a new Vite build. Restart after changing configuration, dependencies, environment or binary assets. Vite uses the project’s `build.assetsInlineLimit` or its own default. Large imports can become separate hashed files. Deploy the whole directory or ZIP. LivePage omits source maps. It does not reproduce every custom build script.

In a Vite release, the browser can show fallback text while the standard Miaoda font catalog or a Google Fonts stylesheet with `display=swap` loads. For relative output, a single matching leading CSS import can move to the document head. LivePage keeps the original CSS file for any other references. It writes a sibling stylesheet with its own content hash and preserves the relative asset base.

LivePage skips this change for pages with an explicit content security policy in the head, integrity attributes, a base element, a template or a `noscript` block. The deployed host can also set response headers. A policy that blocks inline event handlers can prevent the font swap. If the host needs the original link markup, use the project's build script and package that directory with `build --dist`.

Inspecting a page with `preview` requires a live session. Use `preview --dist DIR` to serve files, including output from `vite build`. The Rust server supports local static files, extensionless SPA routes and single byte ranges for media seeking. It streams responses larger than 128 KiB. Use the project's Vite server when it needs custom middleware or proxies. Livepage does not install a `vite` alias, change npm scripts or reserve Vite's ports.

For a coding assistant, add this instruction to the project workflow if desired.

> Use `livepage dev` for previews. Edit files directly, then run `livepage preview body` and `livepage lint`. Use `livepage preview --screenshot page.png` for layout. Use `livepage build --vite` when deployment needs the project's Vite configuration.

Use `build ROOT --entry ENTRY --outDir OUT --mode MODE` for a [local output mode](workspaces.md#build-and-review). Use `--target browser` for a [browser-only editor](../README.md#browser-only-editing).

## Production web builds

```sh
livepage build --web --outDir web-release
livepage build --web --base /public/app/ --zip app.zip
```

The default native build reuses compact JS modules, CSS and the browser runtime from the preview. Use `--web` to run a fixed Vite build from an installed web project with an HTML entry. The preset ignores the project Vite config, targets ES2022 and maps `@` to `src`. It uses installed React or Vue support, named SVG components, and optional source and error-reporting transforms. Output remains in memory until requested. The revision, preset and base URL determine reuse. Each frame retains up to two Vite results for different presets or base URLs. Use `--vite` when a project needs its own config. Both modes can execute installed code. Neither performs deployment.

## Platform builds

```sh
livepage build --target expo-android --outDir android-export
livepage build --target taro-h5
livepage build --target cocos --outDir game
livepage build --target native --outDir native-release
```

Use these local commands on a saved project with its SDK installed. Choose a new or empty directory. A `build:NAME` script in package.json takes precedence. It receives `LIVEPAGE_TARGET` and the absolute `LIVEPAGE_OUT_DIR`. The CLI checks for generated files and reports the byte count. It never accepts SDK commands from the HTTP API.

| Target | Behavior without a matching script |
| --- | --- |
| expo, expo-web, expo-android, expo-ios | Run installed `expo export` for all platforms or the selected platform. These are JS bundles and assets. |
| taro, taro-h5, taro-weapp | Run installed `taro build` for H5 or WeChat using the default dist directory. |
| web, game, cocos, native, android, ios | Require a project script to select the installed SDK, export settings and artifacts. |

Taro H5 sometimes writes tab icons under `static/images/` and keeps the original `assets/` URL in JavaScript. The H5 target restores missing literal `iconPath` and `selectedIconPath` URLs from images that Taro emitted with the same file name. It leaves existing files intact. Use `build --dist dist --zip site.zip` after this step to package the result. The packaging command alone preserves its input exactly.

Use `--target web` for a project’s `build:web` script and `--target game` for `build:game`. Use `--web` for the built-in Vite preset. Expo exports use the LivePage worker limit. A simple `echo` placeholder in a `--project` script reports an error.

For immutable toolchains, set `LIVEPAGE_SDK_REVISION` to a fingerprint of the installed dependencies, SDK, external files and build environment. Change it whenever any of those inputs change. Leave it unset if you cannot track them. The `expo-web`, `taro-h5`, `web` and `game` targets combine the fingerprint with a digest of local inputs. LivePage skips dependency and generated cache directories. It bypasses reuse on unsupported links or inputs above 64 MiB and stores at most 32 MiB of artifacts per target. A hit restores files into an empty output directory and reports `source=sdk-cache`. A changed source requires an SDK build. This does not provide native hot updates.

The CLI does not install SDKs, sign applications, publish files or emulate devices. Keep project scripts inside the sandbox. Write ordinary files and directories to the requested output. Symlinks are rejected.

## Fresh Chrome and an empty folder

See [current save, file edit and browser measurements](persistence.md). The table below records the earlier baseline at `c52cd5d`.

Each sample used a new Chrome 159 process, blank page, Livepage process, port and empty folder. A trial starts when the harness launches Livepage, after Chrome opens the blank page. Browser startup can still overlap the test. The timer excludes launching Chrome itself. The harness opens the preview and writes source concurrently. It measures two animation frames after the expected heading appears. The machine was a 16 GiB M1 Mac with a T7 SSD. Other processes were active.

| Five-run median | Previous direct file | Direct file at `c52cd5d` | v1 API draft | v1 save complete |
| --- | ---: | ---: | ---: | ---: |
| React | 201.0 ms | 120.6 ms | 92.0 ms | 660.7 ms |
| Vue template | 205.0 ms | 107.5 ms | 97.5 ms | 643.4 ms |
| HTML | 233.3 ms | 122.2 ms | 95.7 ms | 567.2 ms |

The previous binary was `247fc02`. The v1 test uses `livepage serve ROOT`, sends a complete first file as an in-memory draft and immediately calls save. It checks the saved revision and source on disk. The last column measures from launch to the save response, including disk sync. A normal edit without `draft:true` waits for persistence before responding. The direct test uses `livepage dev` and an ordinary file write.

All three API medians reached the 100 ms target. Twelve of the 15 individual API samples were below 100 ms. The slowest took 114 ms. Direct writes missed the target. Filesystem latency varied while Chrome initialized its profile on the same drive. The first direct React sample on the previous binary took 2.74 seconds and is included.

The server now registers a new empty project's CLI session in the background on Unix. Small initial frames can render in the document while the socket connects. A matching receipt avoids resending the first frame. Small standalone HTML fragments can load in the preview frame without another HTTP request. The build embeds the bare React and Vue runtimes when prepared by `npm ci`. Projects with installed dependencies retain their own versions.

Run each command five times, changing `react` to `vue` or `html`. Use the same timer for each binary.

```sh
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs . - - react --api
```

## Empty-folder latency

There are three different clocks. **URL** starts before spawning `livepage dev`. **Launch to display** starts at the same time, then opens the URL and writes the first source file in parallel. **First edit** starts at the file write with a preview tab already open. Display is the second animation frame after the expected heading appears in the DOM. This approximates when a user sees the edit.

The following earlier comparison ended at `247fc02`. Each trial used a fresh project, port, server process and page. One Chrome 159 process served five rounds on an M1 Mac with 16 GiB of RAM and an external SSD. The table shows medians. The reference binary was `0ff566a`. Neither binary had a project cache or local dependencies in the new folders.

| Entry | URL | Previous launch to display | New launch to display | Previous first edit | New first edit |
| --- | ---: | ---: | ---: | ---: | ---: |
| React component | 18 ms | 115 ms | 80 ms | 37 ms | 34 ms |
| Vue template | 16 ms | 287 ms | 80 ms | 215 ms | 55 ms |
| Vue setup, typed ref and scoped CSS | 18 ms | 329 ms | 81 ms | 245 ms | 63 ms |
| HTML | 16 ms | 135 ms | 93 ms | 62 ms | 52 ms |

These medians met the 100 ms target in this setup. Individual launches took longer. The very first React run took 409 ms.

**A new Chrome process for every trial gives different results.** In the earlier 644 ms React run, 482 ms elapsed before the URL appeared. Opening the URL and displaying the edit took another 161 ms. A new project initialized SQLite on disk. A prepared project reused its journal. Paired traces of the previous binary showed additional waits between creating the journal and announcing the URL. Browser startup and disk contention varied across runs.

Running the original `bench-start.mjs` harness again produced medians of 164 ms for React, 279 ms for Vue and 178 ms for HTML across three launches each. The earlier medians were 644, 771 and 757 ms. The timer excludes launching Chrome itself but starts immediately after opening a new browser page. Background initialization can overlap the measurement. With the preview already open, the first Vue edit took 62 ms in that harness, down from 199 ms.

### How it works

- An empty local project can accept connections before creating the SQLite journal. Existing projects still recover before serving. Files saved by an editor can appear while history is being written. Wait for `savedRevision` before relying on that checkpoint. Completed API edits still return after persistence.
- A small preview starts the client in the first document. Its socket can deliver a runtime of up to 256 KiB with the first change. Larger dependencies and shared templates keep their separate HTTP resources. An HTML preview loads the initial document once.
- Run `npm ci` before `cargo build --release`. The build embeds the official Vue component compiler as QuickJS bytecode. A native base64 decoder handles its HTML entity table. The worker releases the compiler after an idle burst. Browser exports use the same JavaScript adapter. A binary built without the prepared compiler uses the existing Node path.

Run the comparison from the checkout with Chrome installed. The first command reuses a browser across independent servers. The next two start fresh browsers.

```sh
node scripts/bench-cold.mjs 5
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs . - - vue
```

## Earlier application and export measurements

These measurements used `0ff566a` and a prepared React project with npm dependencies and Tailwind 3. Adding a module and updating the parent import took 463 ms from launch or 37 ms with an open preview. Later changes took 33 ms at p50 and 34 ms at p95. Vite dev took 212 ms for the first change and 100 ms at p50 for subsequent changes.

A native file export took 23 ms for 16 files, 14 ms for a repeat and 14 ms for a ZIP after the first export. The Vite build took 2.78 s initially and 18 ms on the same revision. Serving the same Vite-built files through the Rust server took 135 ms from launch to two frames, versus 2.22 s for `vite preview` on this configuration. Both rendered the same heading, font size and SVG count. This comparison measures startup and serving, with compilation already complete.

To reproduce, provide a disposable React project with a unique literal heading. The script changes the file during the run. Use `vite` in place of `native` to measure Vite dev. Use `react`, `html` or `vue` to measure new temporary folders. Use the same built directory for both static servers.

```sh
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' native
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' native --immediate
node scripts/bench-start.mjs . - - react --immediate
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' static dist
node scripts/bench-start.mjs /path/to/copy src/Home.tsx 'My heading' preview dist
```

# Vite workspaces on local and remote storage

## Choose the working set

Use one LivePage pool per trusted project revision and dependency image. Browsers get distinct workspace origins. Open a new workspace with `{}` to use the prepared page. Add `"files":["src/App.tsx"]` to expose a writable file and keep the same preview. If an edit needs a custom transform, request `{"editing":true}` to start Vite early. Use the preview URL and wait for application content before sending the first edit.

For a single sandbox, start `livepage serve DIR --cache FILE.lp` once. Use the returned `workspace.previewUrl`. This overlaps journal setup with page load. For multiple workspaces, keep one `--pool` process running. The first Vite workspace starts opening the shared journal in the background. Use `LIVEPAGE_STORE` on fast local persistent storage. A native pool can defer this work until a write or a request for a private directory.

Optional timing logs go to stderr. Set `LIVEPAGE_PROFILE=1` to separate cache read, parse, graph setup, pool setup and file creation from rendering and persistence. On the first save, check `journal-open` and `journal-first-sync`. Later saves report `journal-wait`, `journal-write` and `journal-sync`. The journal times are part of `edit-save` when the edit initializes storage. Do not add them twice.

```text
builder             one immutable object         sandbox
checkout + Vite  ─────── cache    ──────────▶  Rust pool + local dependencies
                                                  ├─ shared page and source
                                                  ├─ workspace edits and local journal
                                                  └─ exclusive Vite worker per active editor
```

A worker owns its Vite server and private directory. Rust sends only changes relative to the source. Deleting a workspace closes that lease, disconnects old sockets, writes the original source bytes and invalidates the affected modules. One clean worker can wait for another editor. Reusing the worker preserves the module graph and dependency optimizer. Active editors never share a writable root.

Recycling is conservative. New or removed files, edits outside loaded source modules, unexpected watched writes, experimental bundled development, a failed reset or memory pressure can force a fresh worker. On an unedited project the worker accepts generated type declarations, public directories and hashed font files. After an editor changes source, those same writes retire the worker. Idle workers expire after about 15 seconds. An old HTTP request carries the previous workspace host. The HMR connection must come from the current origin. A custom Vite extension can retain arbitrary application state in its process. Only pool mutually trusted code with compatible extensions. Separate pools are needed for different trust domains.

## Which work can stay warm

* A pool can mount one unused origin in the sandbox Chrome session. The first unnamed workspace can claim it once, including requests for writable files. When the last inspected workspace closes, the pool can prepare another clean origin. Simultaneous opens, named workspaces, edits that start Vite and new user tabs still pay for their own page loads. Set `LIVEPAGE_BROWSER_WARM=0` for a viewer-only service. Avoid preparing pages with side effects on load.
* The prepared Vite preview marks simple static text in React 18+ JSX and Vue 3 templates. A single edit to a marked child can replace it with text or a closed expression such as `{6 * 7}` or `{{ Math.round(41.8) }}`. Rust validates the source context and expression. The browser runs a small script and the framework renders the new value in the current document. The saved source remains authoritative. A marked React component or Vue interpolation can also use a new sibling JS or TS helper with named function exports. Save both files together. Further edits to the same pair can reuse the original compiled page. The socket carries updates up to 128 KiB with their revision. Larger updates, page reloads and pages with a content security policy in a meta tag fetch a script. Unsupported imports, effects and other changes start Vite.
* React projects with the standard SVG loader and Miaoda tagger can reuse compiled bindings for labels, component logic and supported imports. This works for both file writes and remote edits. A component can import a sibling helper with named function exports, including an existing file outside the initial graph. Unknown transforms, unresolved imports or unsafe replacements start Vite.
* For a component edit, Vite can keep lazy imports, glob maps, worker construction and local asset URLs in the original chunk. Rust checks the module name and the exact expression before reusing each reference. A new expression needs fresh resolution. Vue replacements can use the original scope ID and CSS module names while the style block remains unchanged.
* Repeated React and Vue component edits can reuse the original module's imports and marker. LivePage checks the owning chunk before each replacement. When that chunk changes, it discards the saved information. A new local React JSX or TSX child can reuse dependencies and utility styles already present on the page. The fast path checks the requested exports. A different component owner, missing export, or new style can require the project compiler.
* Local and pooled sessions can keep one [Vite builder](https://vite.dev/guide/api-javascript.html) and its private directory for a burst of production exports. For the same workspace, preset, base URL and file list, Rust sends only changed files. The worker can apply edits to existing JS, TS, JSX, TSX, Vue and CSS files under `src/`. A batch may add up to eight JS or TS helpers with an explicit relative import in a changed module. A regular Vite 8.2–8.4 builder still resolves and links the app again. It can reuse its config and private checkout. Other additions, deletions, renames, changes to config dependencies or a worker restart require a full checkout. An export always uses the production pipeline with preview bindings disabled. Use `LIVEPAGE_BUILD_REUSE=0` for configurations that keep mutable state or read other files during config evaluation.
* For Vite 8.4 and Rolldown 1.3, the first compatible client export starts a production graph in the worker. Further builds reuse it for changes to known JS, TS, JSX, TSX and Vue modules. The worker checks the exact input of each changed module, captures the whole output in memory and serves it only after the build finishes. A missing input, a delayed or incomplete notification, or a compiler error sends the job back to the regular builder. Library and server builds, multiple outputs, manifests and unrecognized hooks use the regular builder. After an explicit local export, an idle worker can start the next build at the first durable save of up to 256 KiB of known source modules. It accepts at most one such update per export. It skips drafts, pooled sessions, busy workers and memory pressure. The next export must match the exact saved delta, owner and options. Otherwise it starts fresh. The graph expires after 5 idle seconds or under memory pressure.
* A literal virtual module, filename-based string replacement or literal PostCSS declaration replacement can reuse the graph. Tailwind 3.4 can reuse it for script edits when the PostCSS configuration uses only stock utilities and literal content paths. A change to a utility or stylesheet requires a fresh worker. A custom processor, custom layer or computed transformation stays on the regular path.
* LivePage can ask Vite 8 to import a standalone declarative `vite.config.mjs` directly. It keeps the default loader for local imports, computed configuration and ambiguous config files. For a simple configuration with at most one style preprocessor input it can run that work in the existing process. Explicit CSS settings take precedence.
* For a small local prepared preview, the first component edit can load Vite and the relevant Vue compiler in the background. For a closed Vue edit, this can start while the embedded compiler checks the change. The embedded compiler has its own queue so later preview edits can proceed during a production build. This step skips the project config and build hooks. It requires a spare worker slot, leaves one slot for the editor and expires after 1.5 idle seconds without an export. Set `LIVEPAGE_VITE_WARM=0` to skip speculative imports. Setting it to `1` warms the development server instead.
* For a standalone declarative configuration on Vite 8.4 and Rolldown 1.3, a named Lucide React import can enable Rolldown’s lazy barrel optimization. It skips unused side-effect-free re-exports. Explicit build or environment settings, mixed Vue trees and unrecognized configuration keep the project defaults.
* The selected source entry is part of the cache key. Run `livepage cache --vite` once after upgrading. On the same revision, exporting to several base URLs keeps the default relative build available. LivePage can retain a small ZIP during background preparation or after a second download. The process shares a 4 MiB limit across workspaces. The CLI compares existing output bytes and skips unchanged files.
* To test bundled development on Vite 8.1 or later, set `LIVEPAGE_VITE_BUNDLED=1` and request editing mode. This is experimental. LivePage discards the server after each lease in this mode.

For repeated exports of one starter, include production output with `livepage cache ./shop --build`. Recreate the cache after upgrading LivePage. The preparation code is part of its identity. A private checkout started with `dev --template` can reuse that output while the starter and dependencies match. To prepare new builds as the app changes, see [build after preview](cli.md#build-after-preview).

## Create a reusable cache

Use one source folder with installed dependencies and a lockfile. LivePage detects a standard Vite project. Use `--vite` on both commands for a custom Vite setup.

```sh
livepage cache ./shop
livepage serve ./shop --workspace
```

The cache lives in `./shop/.livepage/cache/`. Use `LIVEPAGE_CACHE_DIR` for both commands to keep it elsewhere. A command-line path takes precedence. Use `cache --outDir DIR` to write and `serve --cache DIR` to read. The CLI prints the path and a reuse command. With `--json`, read `path`, `digest`, `bytes` and `hit` for Vite.

The cache holds the source, assets and compiled first page. New caches separate the preview from the source. A pinned build verifies the entire file and reads the source without expanding the preview. Refresh older caches with `--refresh` to use this layout. The directory index maps inputs to an immutable file. Repeated commands validate the project and reuse unchanged output without starting Node. Inputs include source, entry, lockfile, dependency path, Vite version, LivePage adapter, `NODE_ENV` and `VITE_*`. Use `cache ./shop --refresh` when other build inputs change. To skip scanning the project and use an exact revision, pass the file from `path` to `serve ./shop --cache FILE`.

### Start a local checkout with a published cache

Choose the command based on where edits should go. The same cache reference works in each mode.

| Command | Source of truth | Completed edits |
| --- | --- | --- |
| `livepage dev ./shop --cache FILE` | Local Vite checkout. Reuse the compiled page on a source match. | Local files |
| `livepage serve ./shop --cache FILE` | Source in the Vite cache. Skip the checkout scan. | Private workspace journal |
| `livepage build ./shop --cache FILE --zip site.zip` | Source in the Vite cache. Export the pinned revision with local dependencies. | No edits |
| `livepage serve ./shop --workspace` | Current checkout with its default cache | Private workspace journal |

With `--cache`, omit `--workspace`. Add `--pool` to `serve` only if the host wants to allocate workspaces later. Use `dev` for direct file edits.

```sh
# Pick one source for the cache. The NFS path must be mounted.
livepage dev ./shop --cache /mnt/nfs/shop.lp
livepage dev ./shop --cache s3://templates/shop.lp
livepage dev ./shop --cache bos://templates/shop.lp
```

Both object schemes select one file. LivePage runs [AWS CLI](https://docs.aws.amazon.com/cli/latest/reference/s3/cp.html) or [Baidu BCE CLI](https://bce-cdn.bj.bcebos.com/doc/pdf/BOS.zh.pdf#page=929) with the configured account and endpoint. It passes `bos://bucket/key` to `bcecmd` as `bos:/bucket/key`. Keep credentials in the client configuration. A download uses temporary disk space. Put `LIVEPAGE_CACHE_DIR` and `TMPDIR` on local storage. With a pinned digest and a writable cache, concurrent readers take a lock per digest on a miss. One client downloads the object. Waiting processes check the published file again. The downloader verifies a private staging file and renames it into place on the same filesystem. Cache hits do not acquire the lock.

For `dev`, use one directory with installed dependencies. A source change invalidates the cached page and the project runs through its installed Vite. An incompatible lockfile, environment or Vite version fails the import. The cache never replaces the checkout. To work without the published cache, run `livepage dev ./shop`.

### Preview and export the same revision

A local or mounted source tree works with `livepage dev DIR` and `livepage build DIR`. For a slow mount, prepare the cache on the builder. Store one immutable file on disk, NFS, S3 or BOS. An object address names a single cache file. LivePage does not list a bucket or synchronize a prefix.

```sh
# Builder with the original checkout
livepage cache ./shop --vite --outDir ./published --json

# Sandbox with matching node_modules in /app. Set DIGEST from the builder.
export LIVEPAGE_CACHE_DIR=/scratch/shop/cache
export LIVEPAGE_CACHE_DIGEST="$DIGEST"
export LIVEPAGE_STORE=/data/shop
CACHE="s3://templates/shop/$DIGEST.lp"
# Or use /mnt/nfs/shop.lp, /local/shop.lp or bos://templates/shop.lp
livepage serve /app --cache "$CACHE"

# Another terminal with the same environment
livepage build /app --cache "$CACHE" --outDir dist
livepage build /app --cache "$CACHE" --zip site.zip
```

Keep the cache and temporary files on fast local storage. Use a durable path for the journal. The first command that needs the object verifies it and stores a local copy. A valid pinned copy skips the remote read. A preview-only cache runs the project compiler on first export. Subsequent exports with the default base can reuse those release files. Keep a separate cache directory per project to avoid eviction. Detached public assets still need their object directory.

To pay the production build cost on the builder, use the following command before publishing the cache.

```sh
livepage cache ./shop --build --outDir ./published --json
```

Use the new `path` and digest. The extra build uses the project's production configuration and the default base `./`. It contains no viewer code. An unchanged workspace or a fresh CLI process can export these files without starting Vite. A different base, a different build mode or an edited workspace requires a separate build. Use `--refresh --build` after replacing dependencies or changing external build inputs. Keep a preview-only cache when you rarely export the original project.

An explicit `build --cache` always exports the immutable revision. To export edits, call `POST /v2/build` on that workspace. For a local `dev` session, run `livepage build DIR` without a cache argument to use the active page.

### Where the files go

| Data | Location and lifetime |
| --- | --- |
| Builder input | A normal source folder. `cache` reads it and writes only the selected cache directory. Use `--outDir` for a separate directory. |
| Vite cache | One immutable `DIGEST.lp` per output plus the directory index. Keep the cache private because it includes source. |
| Pool | The Rust process loads one revision. Unchanged sources and preview output are shared in memory. The pool does not create a Git worktree. |
| Draft and save | Drafts stay in memory. A completed edit records the changed bytes or deletion in the workspace journal under `LIVEPAGE_STORE`. The default directory is `.livepage-workspaces` beside the app, which can be on NFS if the parent is mounted there. |
| Direct file editing | Request paths with `PUT /v2/editor/files`. Edit the returned private directory under the store. Only selected files need disk copies. The watcher records saved changes. The directory is temporary. Reopen the saved ID to restore the changes. |
| Vite development | A worker can need a full private working tree. It can share file blocks on a filesystem with reflinks. Otherwise it copies files. Keep worker scratch local. |

This copy-on-write behavior applies to pools. Ordinary checkout sessions write completed edits to the project. A sandbox-local journal survives process restarts. To recover after pod deletion, put the journal on durable storage with SQLite locking and sync support. See [recovery](workspaces.md#shared-projects).

### Prefetch before the first workspace

For an NFS mount, put the trusted digest in the pod configuration. The app directory needs the matching installed dependencies and lockfile. It can omit the checkout source. Run the first command during pod initialization and the second when the service starts.

```sh
export LIVEPAGE_STORE=/data/livepage
export TMPDIR=/scratch/tmp
mkdir -p "$LIVEPAGE_STORE" "$TMPDIR"
export LIVEPAGE_CACHE_DIR=/scratch/templates
export LIVEPAGE_CACHE_DIGEST="$DIGEST"
livepage cache /app --from /templates/shop.lp
livepage serve /app --cache /templates/shop.lp
```

Read `workspace.previewUrl` from the first JSON line and keep all credentials private. Add `--pool` for a pool without an assigned workspace.

Both commands check the local file first. With the digest set and a valid local copy, the mounted file can be offline. Without a digest the cache command must read the source to identify it. For a stream, use `livepage cache /app --from -` and then serve `"$LIVEPAGE_CACHE_DIR/$DIGEST.lp"`. Stdin is always consumed. Prefetch checks the cache file, local Vite environment and available lockfiles before publishing. An explicit cache write failure returns an error. If you use detached public objects, keep their directory available for later reads.

## Publish the cache once

Use a trusted build job. Read the digest from the JSON output before uploading the file.

```sh
livepage cache ./shop --outDir ./out --json
aws s3 cp "./out/$DIGEST.lp" "s3://templates/shop/$REVISION.lp"
```

Include the same installed dependencies and lockfile in the sandbox image under `/app`. Set `VITE_*` and `NODE_ENV` as on the builder. Pass the digest from the cache command through a trusted deployment manifest. Treat cache files as private executable source. The embedded checksum alone detects damage. It does not authenticate a publisher.

```sh
export TMPDIR=/scratch
export LIVEPAGE_STORE=/data/workspaces
export LIVEPAGE_CACHE_DIGEST="$DIGEST"
export LIVEPAGE_CACHE_DIR=/scratch/livepage
livepage serve /app --cache "s3://templates/shop/$REVISION.lp"
```

Use a configured S3 client for MinIO, RustFS or Ceph RGW. Credentials and endpoints stay with that client. The same input works from a mounted file on NFS, CephFS or GlusterFS.

```sh
livepage serve /app --pool --cache /templates/shop.lp --json
```

For repeated starts from a mount or object store, set `LIVEPAGE_CACHE_DIR` to a private directory on node-local storage. Set `LIVEPAGE_CACHE_DIGEST` to the expected revision from the deployment manifest. For example, a pod can run this command.

```sh
LIVEPAGE_CACHE_DIR=/scratch/livepage LIVEPAGE_CACHE_DIGEST="$DIGEST" \
  livepage serve /app --pool --cache /templates/shop.lp --json
```

On a hit the reader verifies the local checksum and pinned digest before opening the pool. A miss or damaged entry triggers a fresh read from the configured source. A successful read replaces the cache file atomically. Each digest uses one `<digest>.lp` file. A remote fill can also leave a small `.<digest>.lock` file. Leave it in place while readers are active. The host can delete old revisions to bound disk use. Use a separate directory for the remote source and the local cache. A cache write failure leaves the verified in-memory page usable. A stream on stdin always consumes the supplied object. For a pinned local hit, LivePage skips the storage client and mount entirely.

The preview, source graph and optional production output are compressed separately under one digest. A pool loads the page and sources. It shares the compressed production output until export. A pinned export skips preview decoding. Large pools can decode them in parallel when workers and memory permit. Public assets share the input buffers. Run `livepage cache` again when you upgrade the preview runtime. Its version is part of the cache identity.

The reader makes one sequential pass over the object. It checks the format, checksum, Vite package metadata, environment and available local lockfiles, then constructs the source graph in memory. It does not traverse the builder checkout. The 192 MiB encoded size limit applies before parsing. Allow extra space during decoding. The image owner must ensure the installed packages match the lockfile. A cache file omits dependencies and workspace history. The host still needs Node for Vite editing and new builds.

* Put the dependency image on a read-only layer. Use node-local disk for `TMPDIR`. Each worker can clone the private lower tree once on filesystems that support reflinks. Other filesystems copy the tree once per worker. Reused graphs write changed files only.
* Put `LIVEPAGE_STORE` on a durable volume with local filesystem semantics and one writer host. Preserve the entire directory across restarts. A local preview can leave a [write-ahead log](https://www.sqlite.org/wal.html) beside the database after shutdown. Keep the `-wal` file with its database. Local previews [skip the checkpoint on close](https://www.sqlite.org/c3ref/c_dbconfig_defensive.html#sqlitedbconfignockptonclose) and check for a checkpoint at 256 pages during writes, or 1,000 pages when pinning a build. Pools keep their existing 8192-page threshold. Completed edits keep FULL synchronization. A pod-local temporary directory loses data on pod removal.
* [S3 Mountpoint](https://docs.aws.amazon.com/AmazonS3/latest/userguide/mountpoint.html) has limited file operations. Upload complete immutable cache files and release archives. Avoid placing mutable worker trees or the journal on an object mount.
* Keep the dependency root stable when restoring stored workspaces. The journal identity includes the root and cache digest. A different cache revision gets a different history.
* For a checkout with a real overlay mount, see [the layer instructions](cli.md). Direct filesystem editing requires a local checkout or an exported workspace directory. Object updates are explicit transfers. LivePage has no background object synchronization.

## Fetch large public assets on demand

Set `LIVEPAGE_OBJECTS` to a local directory when preparing the cache file. Public binary assets with at least 256 KiB of base64 data move into files named by their BLAKE3 digest. Publish the files before the cache file. Mount that directory read-only in each sandbox and set the same variable to its mount path. Without the variable at preparation time the cache file remains self-contained.

The pool verifies the length and digest on first use. It shares verified bytes across workspaces and retries failed reads on later requests. A missing or damaged object returns HTTP 503. The index accepts at most 64 MiB of decoded assets. Creating a Vite source tree or exporting the project can read all assets. Keep object files until all cache files that reference them retire. A mounted directory is required for these reads, even if the cache file itself arrives over stdin.

## Findings from open source

| Project | Useful design | LivePage now | Remaining work |
| --- | --- | --- | --- |
| [Vite](https://vite.dev/guide/api-environment-instances) | The environment owns a module graph and transform cache. | Hold one server across clean sequential leases. Bound the static import walk. | A fresh browser origin still requests and executes the application. Test [bundled development](https://vite.dev/blog/announcing-vite8-1) per framework as it matures. |
| [esbuild](https://esbuild.github.io/api/#rebuild) | A long-lived build context retains incremental state. | Reuse development graphs and a separate production builder. | Measure the module work Vite repeats on each production build. |
| [Sandpack](https://sandpack.codesandbox.io/docs/advanced-usage/client) | An editor sends sandbox updates to the running preview. | Send file deltas. Preserve the iframe during accepted hot updates. | Correlate each HMR completion with a visible application change. A framework acknowledgement alone cannot prove paint. |
| [WebContainers](https://webcontainers.io/guides/working-with-the-file-system) | Mount an initial file tree in one operation. | Open a packed checkout and verify large assets as needed. | Measure mounted object reads under contention. |
| [Turborepo](https://turbo.build/repo/docs/core-concepts/remote-caching) and [JuiceFS](https://juicefs.com/docs/community/guide/cache/) | Share immutable results and separate metadata costs from file data. | Verify a pinned snapshot and keep the editing path local. | Test cache misses, failover and slow metadata operations on real cluster volumes. |

## Measure the complete path

Use the [project matrix](evaluation.md) with `--expressions` and again with `--editing`. Compare the same checkout, dependencies, browser, CPU quota, storage and application action. Inspect `serverStarts`, `resets`, `create`, `start`, `save`, `edit` and `close`. The first sample includes initialization. The following samples use new workspaces. Closing a workspace includes its reset cost. Compare CPU for the full run and memory with Chrome attached. A small creation time alone says little about the user experience.

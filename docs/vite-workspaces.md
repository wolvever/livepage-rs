# Vite workspaces on local and remote storage

## Choose the working set

Use one LivePage pool per trusted template revision and dependency image. Browsers get distinct workspace origins. Open a new workspace with `{}` to use the prepared page. For changes to imports, state or component structure, request `{"editing":true}` to start Vite early. Use the preview URL and wait for application content before sending the first edit.

```text
builder             one immutable object         sandbox
checkout + Vite  ─────── snapshot ──────────▶  Rust pool + local dependencies
                                                  ├─ shared page and source
                                                  ├─ workspace edits and local journal
                                                  └─ exclusive Vite worker per active editor
```

A worker owns its Vite server and private directory. Rust sends only changes relative to the template. Deleting a workspace closes that lease, disconnects old sockets, writes the original source bytes and invalidates the affected modules. One clean worker can wait for another editor. Reusing the worker preserves the module graph and dependency optimizer. Active editors never share a writable root.

Recycling is conservative. New or removed files, edits outside loaded source modules, unexpected watched writes, experimental bundled development, a failed reset or memory pressure can force a fresh worker. On an unedited template the worker accepts generated type declarations, public directories and hashed font files. After an editor changes source, those same writes retire the worker. Idle workers expire after about 15 seconds. An old HTTP request carries the previous workspace host. The HMR connection must come from the current origin. A custom Vite extension can retain arbitrary application state in its process. Only pool mutually trusted code with compatible extensions. Separate pools are needed for different trust domains.

## Which work can stay warm

* A template pool can mount one unused origin in the sandbox Chrome session. The first new workspace can claim it once. When the last inspected workspace closes, the pool can prepare another clean origin. Simultaneous opens, named workspaces, edits that start Vite and new user tabs still pay for their own page loads. Set `LIVEPAGE_BROWSER_WARM=0` for a viewer-only service. Avoid preparing pages with side effects on load.
* The prepared Vite preview marks simple static text in React 18+ JSX and Vue 3 templates. A single edit to a marked child can replace it with text or a closed expression such as `{6 * 7}` or `{{ Math.round(41.8) }}`. Rust validates the source context and expression. The browser runs a small script and the framework renders the new value in the current document. The saved source remains authoritative. A marked React component or Vue interpolation can also use a new sibling JS or TS helper with named function exports. Save both files together. Further edits to the same pair can reuse the original compiled page. The socket carries updates up to 32 KiB with their revision. Larger updates, page reloads and pages with a content security policy in a meta tag fetch a script. Unsupported imports, effects and other changes start Vite.
* Production builds always read the source without preview bindings. Both local Vite sessions and template workspaces can keep one [Vite builder](https://vite.dev/guide/api-javascript.html) and its private directory for a burst of exports from one workspace with the same base URL. Changes to existing JS, TS, JSX, TSX or Vue files under `src/` update that directory. File additions, deletions and other input changes discard it. When a build needs a new private directory, LivePage also replaces the worker so framework modules cannot keep the old directory. Vite still runs a production build. Use `LIVEPAGE_BUILD_REUSE=0` for configurations that keep mutable build state.
* To test bundled development on Vite 8.1 or later, set `LIVEPAGE_VITE_BUNDLED=1` and request editing mode. This is experimental. LivePage discards the server after each lease in this mode.

## Create a reusable cache

Run this on a trusted checkout with installed Vite dependencies and an app lockfile.

```sh
livepage cache ./shop --outDir /scratch/templates
```

The first line is the absolute path of a snapshot. The last line is a command to serve that exact revision. The command exits after caching. With `--json`, read `path`, `digest`, `bytes` and `hit`. A hit means a valid snapshot already existed at the destination. The directory comes from `--outDir`, then `LIVEPAGE_SNAPSHOT_CACHE`, then `.livepage-cache` in the app. Use a private local directory for a read-only or network checkout.

Each snapshot contains the source, assets and prepared first page. All workspaces in the pool share the template. An unchanged checkout reuses the snapshot without starting Node. The command still reads the checkout to detect changes. A small hidden `.ref` file maps the input fingerprint to the snapshot digest. The fingerprint covers the entry, source and build inputs, lockfile, installed dependency path, Vite version, LivePage adapter, `NODE_ENV` and `VITE_*`. Keep dependencies frozen. If external inputs change outside these checks, prepare in a fresh directory. Prior snapshots remain usable until you remove them. A missing or damaged entry is rebuilt on the next preparation.

### Where the files go

| Data | Location and lifetime |
| --- | --- |
| Builder input | A normal source folder. `cache` reads it and writes only the selected cache directory. Use `--outDir` for a separate directory. |
| Reusable snapshot | One immutable `DIGEST.lp` per output. New snapshots use LZ4 and a binary record. Existing JSON snapshots still load. Use a new cache directory to build the smaller format for an unchanged checkout. Keep snapshots private because they include source. |
| Pool | The Rust process loads one revision. Unchanged sources and preview output are shared in memory. The pool does not create a Git worktree. |
| Draft and save | Drafts stay in memory. A completed edit records the changed bytes or deletion in the workspace journal under `LIVEPAGE_STORE`. The default directory is `.livepage-workspaces` beside the app, which can be on NFS if the parent is mounted there. |
| Direct file editing | Request paths with `PUT /v2/editor/files`. Edit the returned private directory under the store. Only selected files need disk copies. The watcher records saved changes. The directory is temporary. Reopen the saved ID to restore the changes. |
| Vite development | A worker can need a full private working tree. It can share file blocks on a filesystem with reflinks. Otherwise it copies files. Keep worker scratch local. |

This copy-on-write behavior applies to pools. Ordinary checkout sessions write completed edits to the project. A sandbox-local journal survives process restarts. To recover after pod deletion, put the journal on durable storage with SQLite locking and sync support. See [recovery](workspaces.md#shared-templates).

### Prefetch before the first workspace

For an NFS mount, put the trusted digest in the pod configuration. The app directory needs the matching installed dependencies and lockfile. It can omit the checkout source. Run the first command during pod initialization and the second when the service starts.

```sh
export LIVEPAGE_STORE=/data/livepage
export TMPDIR=/scratch/tmp
mkdir -p "$LIVEPAGE_STORE" "$TMPDIR"
export LIVEPAGE_SNAPSHOT_CACHE=/scratch/templates
export LIVEPAGE_SNAPSHOT_DIGEST="$DIGEST"
livepage cache /app --snapshot /templates/shop.lp
livepage serve /app --workspace --snapshot /templates/shop.lp
```

Read `workspace.previewUrl` from the first JSON line and keep all credentials private. Use `--template` in place of `--workspace` for a pool without an assigned workspace.

Both commands check the local file first. With the digest set and a valid local copy, the mounted file can be offline. Without a digest the cache command must read the source to identify it. For a stream, use `livepage cache /app --snapshot -` and then serve `"$LIVEPAGE_SNAPSHOT_CACHE/$DIGEST.lp"`. Stdin is always consumed. Prefetch checks the snapshot, local Vite environment and available lockfiles before publishing. An explicit cache write failure returns an error. If you use detached public objects, keep their directory available for later reads.

## Store the template once

Run preparation in a trusted build job. Use a new file on local storage outside the checkout.

```sh
livepage serve ./shop --prepare --snapshot ./shop.lp --json
aws s3 cp ./shop.lp "s3://templates/shop/$REVISION.lp"
```

Include the same installed dependencies and lockfile in the sandbox image under `/app`. Set `VITE_*` and `NODE_ENV` as on the builder. Pass the digest from the preparation JSON through a trusted deployment manifest. Treat snapshots as private executable source. The embedded checksum alone detects damage. It does not authenticate a publisher.

```sh
export TMPDIR=/scratch
export LIVEPAGE_STORE=/data/workspaces
export LIVEPAGE_SNAPSHOT_DIGEST="$DIGEST"
aws s3 cp "s3://templates/shop/$REVISION.lp" - |
  livepage serve /app --template --snapshot - --json
```

Use a configured S3 client for MinIO, RustFS or Ceph RGW. Credentials and endpoints stay with that client. The same input works from a mounted file on NFS, CephFS or GlusterFS.

```sh
livepage serve /app --template --snapshot /templates/shop.lp --json
```

For repeated starts from a mounted snapshot, set `LIVEPAGE_SNAPSHOT_CACHE` to a private directory on node-local storage. Set `LIVEPAGE_SNAPSHOT_DIGEST` to the expected revision from the deployment manifest. For example, a pod can run this command.

```sh
LIVEPAGE_SNAPSHOT_CACHE=/scratch/livepage LIVEPAGE_SNAPSHOT_DIGEST="$DIGEST" \
  livepage serve /app --template --snapshot /templates/shop.lp --json
```

On a hit the reader verifies the local checksum and pinned digest before opening the pool. A miss or damaged entry triggers a read of the mounted file. A successful read replaces the cache file atomically. Each digest occupies one `<digest>.lp` file. The host can delete old revisions to bound disk use. Use a separate directory for the remote source and the local cache. A cache write failure leaves the verified in-memory template usable. A stream on stdin always consumes the supplied object. To reuse a download from S3, mount the object or stage the pinned file locally before launch.

The reader makes one sequential pass over the object. It checks the format, checksum, Vite package metadata, environment and available local lockfiles, then constructs the source graph in memory. It does not traverse the builder checkout. The 192 MiB encoded size limit applies before parsing. Allow extra space during decoding. The image owner must ensure the installed packages match the lockfile. A snapshot omits dependencies and workspace history. The host still needs Node for Vite editing and builds.

* Put the dependency image on a read-only layer. Use node-local disk for `TMPDIR`. Each worker can clone the private lower tree once on filesystems that support reflinks. Other filesystems copy the tree once per worker. Reused graphs write changed files only.
* Put `LIVEPAGE_STORE` on a durable volume with local filesystem semantics and one writer host. Preserve it across restarts. SQLite [WAL requires same-host coordination](https://www.sqlite.org/wal.html). Completed edits keep FULL synchronization. A pod-local temporary directory loses data on pod removal.
* [S3 Mountpoint](https://docs.aws.amazon.com/AmazonS3/latest/userguide/mountpoint.html) has limited file operations. Upload complete immutable snapshots and release archives. Avoid placing mutable worker trees or the journal on an object mount.
* Keep the dependency root stable when restoring stored workspaces. The journal identity includes the root and snapshot digest. A different snapshot gets a different history.
* For a checkout with a real overlay mount, see [the layer instructions](cli.md). Direct filesystem editing requires a local checkout or an exported workspace directory. Object updates are explicit transfers. LivePage has no background object synchronization.

## Fetch large public assets on demand

Set `LIVEPAGE_OBJECTS` to a local directory when preparing the snapshot. Public binary assets with at least 256 KiB of base64 data move into files named by their BLAKE3 digest. Publish the files before the snapshot. Mount that directory read-only in each sandbox and set the same variable to its mount path. Without the variable at preparation time the snapshot remains self-contained.

The pool verifies the length and digest on first use. It shares verified bytes across workspaces and retries failed reads on later requests. A missing or damaged object returns HTTP 503. The index accepts at most 64 MiB of decoded assets. Creating a Vite source tree or exporting the project can read all assets. Keep object files until all snapshots that reference them retire. A mounted directory is required for these reads, even if the snapshot itself arrives over stdin.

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

# Save, preview and memory measurements

26 December 2026. The active editor met the 100 ms target. Launching a new Chrome profile on the same external SSD still caused slow first saves.

## Where the 600 ms went

The [previous measurement](cli.md#fresh-chrome-and-an-empty-folder) timed service launch through the response to a separate save request. It included opening the project, compiling the first draft, creating a database, enabling WAL, creating tables, recording the original source, syncing and renaming a temporary file and committing the revision.

In one instrumented run of `c52cd5d`, the save itself took 785 ms. SQLite setup used 623 ms, including 90 ms to open the store, another 275 ms to enable WAL and 259 ms for the schema. The undo record took 29 ms, file preparation and rename took 90 ms, and commit took 42 ms. Those rounded numbers describe one slow trace. Device contention varied across runs.

The new local path creates the schema with the first record and uses a persistent rollback journal on a fresh database. The service prepares and syncs the source concurrently with the undo record. Both must finish before replacement. The final transaction commits history and clears the undo record. Direct writes only need a history checkpoint. The watcher filters unrelated events and batches local writes for 1 ms. Pool workspaces share one watcher and can create their private directories concurrently.

## One open Miaoda workspace

The React app used 40 cached modules, React 18.3.1, Tailwind 3.4.17, React Router 7.9.5, Lucide 0.576.0 and Supabase JS 2.103.1. The test changed a heading in an 8,346-byte TSX file. Chrome rendered the 30 px heading and 42 SVGs. Each path used a fresh writable checkout and a new local database with full synchronization. The first edit followed the initial render. The next 30 edits ran sequentially.

| Path | First save | First two frames | Saved p50 / p95 | Two frames p50 / p95 |
| --- | ---: | ---: | ---: | ---: |
| Normal API edit | 40.83 ms | 48.35 ms | 13.79 / 17.39 ms | 32.97 / 34.73 ms |
| Direct file write | 28.73 ms | 28.85 ms | 18.80 / 21.91 ms | 33.14 / 48.86 ms |

The API used a single exact replacement without a draft. The direct test started before the filesystem write and polled the saved revision. Both tests checked the file bytes after each save, killed the service and recovered revision 31. The tests cover process loss. They do not simulate a power cut.

## Empty folder

Five-run medians on a 16 GiB M1 Mac with a USB T7 SSD, Node 24 and full Chrome 159. Each sample started a new Livepage process and empty folder. Timers start when the harness launches Livepage. The API sent a complete in-memory draft, then immediately called save. Direct writes used `dev` and the normal file watcher. The harness checks source on disk and a saved revision. Polling includes session discovery. Display uses two animation frames after the expected heading appears, an approximation of paint.

| New tab in an existing Chrome process | API display | API saved | Direct display | Direct saved |
| --- | ---: | ---: | ---: | ---: |
| React | 73.85 ms | 36.62 ms | 84.71 ms | 39.18 ms |
| Vue template | 96.34 ms | 62.14 ms | 86.45 ms | 62.13 ms |
| Vue script setup | 86.50 ms | 71.64 ms | 85.29 ms | 63.32 ms |
| HTML | 66.67 ms | 36.08 ms | 78.48 ms | 38.15 ms |

All 40 new-tab saves finished under 100 ms. Of the 40 displays, 37 finished under 100 ms. With an already open preview, the first direct writes took 21.60, 46.89, 47.81 and 19.31 ms respectively to reach a checkpoint. The save request alone took 12–13 ms at the median for each entry.

| New Chrome process and profile per trial | Previous API saved | API display | API saved | Save request alone | Direct display | Direct saved |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| React | 660.74 ms | 77.95 ms | 384.56 ms | 360.22 ms | 107.25 ms | 294.67 ms |
| Vue template | 643.35 ms | 106.39 ms | 294.44 ms | 228.56 ms | 152.67 ms | 284.14 ms |
| HTML | 567.18 ms | 82.98 ms | 341.71 ms | 319.47 ms | 112.92 ms | 238.69 ms |

The new-process timer excludes starting Chrome itself. The test starts as soon as its blank page is ready. Profile initialization can still overlap file writes. For continuity, the display column waits for both the initial write and the frame signal. The editor's React and Vue write callbacks alone arrived 107 and 108 ms after service launch at the median. A browser can render before the callback arrives. Other processes were active. Use a connected tab for interactive editing.

## 1,000 workspaces

The same read-only template served 1,000 WebSocket clients and **one** real Chrome tab. The driver ran 16 operations concurrently. Each run verified the edited module, browser output, all checkpoints, no journal change for 1,000 transient drafts, the unchanged template snapshot and recovery of all 1,000 saved sources after SIGKILL. A patch time includes the save and WebSocket delivery to the protocol client. It excludes paint. CPU covers saves and verification. Each row is the median of three runs. The baseline used `c52cd5d` and its original Chrome options.

| Path | Create all | Saved patch p50 / p95 | Server + Chrome CPU | Reopen all |
| --- | ---: | ---: | ---: | ---: |
| Previous API | 302 ms | 12.24 / 19.03 ms | 0.96 s | 343 ms |
| API | 302 ms | 11.30 / 17.91 ms | 0.94 s | 291 ms |
| Previous files | 605 ms | 12.46 / 17.19 ms | 1.06 s | 375 ms |
| Files | 540 ms | 11.54 / 16.99 ms | 1.05 s | 335 ms |
| API with FULL | 320 ms | 10.93 / 19.53 ms | 1.00 s | 353 ms |
| Files with FULL | 553 ms | 14.97 / 26.67 ms | 1.16 s | 323 ms |

The pool default is SQLite WAL with NORMAL synchronization, unchanged from the previous release. A host power failure can lose recent commits. Use `LIVEPAGE_SYNC_FULL=1` for full SQLite synchronization in the pool. Standalone projects always use FULL.

| Physical footprint in MiB | Idle service | After saves, service | Chrome | Combined | With Node driver | Combined with 1,000 drafts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Previous API | 13.4 | 60.1 | 198.5 | 258.9 | 620.4 | 292.4 |
| API | 13.4 | 60.1 | 183.1 | 243.2 | 613.7 | 258.6 |
| Previous files | 14.5 | 60.0 | 198.4 | 258.4 | 640.3 | 292.8 |
| Files | 14.8 | 60.3 | 182.4 | 242.7 | 599.6 | 258.9 |
| API with FULL | 13.3 | 59.7 | 178.0 | 237.3 | 605.3 | 257.4 |
| Files with FULL | 14.5 | 60.5 | 182.4 | 243.0 | 612.6 | 259.9 |

The harness sums physical process footprints before taking medians. These samples can miss peaks. The last column excludes the driver. With the driver, the default draft samples totaled 638.6 and 629.8 MiB. With FULL they totaled 634.9 and 632.8 MiB. The median p99 patch times with FULL were 26.0 and 34.3 ms. Differences between runs include system load. Full Chrome launched by Livepage uses low-memory settings, software compositing and a smaller V8 configuration. An attached user's Chrome keeps its own settings. Graphics-heavy workloads can have different CPU costs.

## Reproduction

Run in the checkout with a release build, prepared browser dependencies and a disposable project. Supply a unique heading that appears once in the TSX file. Repeat each fresh command five times per entry and each pool command three times. Set `LIVEPAGE_SYNC_FULL=1` for the separate pool durability runs.

```sh
node scripts/bench-cold.mjs 5 --api
node scripts/bench-cold.mjs 5
node scripts/bench-start.mjs . - - react --api
node scripts/bench-start.mjs . - - react --immediate
export LIVEPAGE_BROWSER=chrome
livepage warm "$APP" src/main.tsx
node scripts/bench-pool.mjs "$APP" src/main.tsx "$MODULE" "$HEADING" 1000
node scripts/bench-pool.mjs "$APP" src/main.tsx "$MODULE" "$HEADING" 1000 --files
```

# LivePage pool review

These 20 rounds cover four areas. Each row records the failure or cost, which
module now owns the fix, and how to check it. The [benchmark](../../PERF.md)
compares the combined changes with `b99dbb2`. It does not isolate the effect of
each change.

| Round | Finding | Change | Check |
| ---: | --- | --- | --- |
| 1 | Two requests could begin restoring the same ID. Canceling a request could free its slot while the checkout still ran. | Move pool membership into `server/pool.rs`. Hold the name and capacity through blocking work. Report failures to clean up a partial CLI checkout. | Race two opens, abort a blocking checkout, and retry after a failed checkout. |
| 2 | A pending preview could retain a deleted workspace for five seconds. | Race read-only previews against closure in `server/control.rs`. Preserve action receipts. | Both omitted steps and null steps return HTTP 410 on close. |
| 3 | Every workspace started an idle monitor even with no Vite server. Repeated status reads rebuilt the page list. | Start the monitor on first server use. Cache sorted links per frame. Format identifiers in one buffer. | Check lease reuse, task pages and idle footprint across pool sizes. |
| 4 | The first edit in each copy scanned the same JavaScript for the same binding. | `prepared/binding.rs` caches up to 1,024 verified markers on the shared, immutable starting frame. It retains no misses. | Check a second build with the marker only in JSON. Measure one first save per workspace. |
| 5 | Concurrent saves serialized one FULL sync per request. A late preparation error could follow a successful commit. | `store/group.rs` shares transactions among already queued pool saves, up to 64 per commit. Finish statement preparation before committing. | Force eight writers to roll back together, retry, read through a separate connection, and reject a stale writer independently. |
| 6 | Overlapping ZIP downloads could allocate identical large archives. | `release.rs` shares the bytes of a live transfer by weak reference. The existing retention budget still applies. | Check buffer identity during overlap and release after the last large transfer. |
| 7 | Pinned output loaded duplicate bytes and held the journal during validation. | Group by content hash and encoding. Decode outside the journal lock. | Reopen duplicate paths in both encoding orders. |
| 8 | The background build budget counted shared public files and missed spare allocation capacity. | Charge additional output capacity in `Release::retained_bytes`. | Check shared assets and a buffer with unused capacity. |
| 9 | Preparing cached output created an idle worker thread. | Start the temporary worker in `tools.rs` only on first use. | Verify that a fresh temporary worker has no channel or thread. |
| 10 | A cached build could remain unavailable with only one compiler slot. | Check spare capacity when launching a compiler. Skip work for an already prepared frame. | Export a prepared app with one slot and inspect readiness. |
| 11 | An explicit empty source hash disabled the precondition. | Validate every supplied hash in `server/edit.rs`. | Reject an empty hash without changing the file. |
| 12 | Dry runs, saved edits and watcher updates disagreed about excluded paths. | Use `Workspace::editable` for all three. | Try excluded paths through both preview and save requests. |
| 13 | The watcher retained closed workspaces until another filesystem event. | Give each checkout a registration that removes itself on drop. | Close without a file event while another handle keeps the directory alive. |
| 14 | Copying an unchanged starter file left it outside later mirror updates. | Register matching files in `App::refresh` and update only newly tracked paths. | Copy, edit via HTTP, and read back the checkout and original. |
| 15 | Discard opened the journal and undo revisited unchanged files. | Restore drafts from memory. Restore only paths changed since the saved checkpoint. | Verify lazy discard, changed paths, undo, and crash recovery. |
| 16 | A rejected screenshot crop discarded interactive state. | Distinguish invalid crop errors inside the inspector. | Type, request an invalid crop, then read the same control. |
| 17 | Canceled checks could displace a live workspace or disconnect the user viewer. | Skip stale jobs and consume replies for canceled viewer probes. | Queue a closed workspace and cancel a viewer probe. Inspect the original tab again. |
| 18 | A closed workspace could retain the browser until the interactive timeout. | Wake the inspector for the current owner and recheck ownership before retiring the tab. | Check on-demand Chrome exit and a different workspace remaining active. |
| 19 | A transparent parent left its child eligible for an action. | Use browser visibility checks for controls in `web/socket.js`. | Verify hidden controls are absent and cannot be clicked. |
| 20 | UTF-8 and JSON escaping could overflow diagnostics. | Trim oldest reports against the encoded 16 KiB budget. Keep the latest issue and the separate DOM response. | Send escaped errors and verify the newest issue and DOM reply. |

## Reproduce the checks

Use the repository toolchain, installed JavaScript dependencies and Chrome.
The JavaScript suite reads the release binary from `CARGO_TARGET_DIR` or `target`.

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets --all-features -- -D warnings
cargo test --release --locked
cargo build --release --locked
node --test --test-concurrency=2 tests/*.test.mjs
```

See [the pool driver instructions](README.md#scale-a-shared-pool) for workload
selection and [the measured samples](scale.jsonl) for the timing distribution.

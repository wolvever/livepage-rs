# Migrate to Livepage v2

Upgrade the binary, browser runtime and control client together. Restart the service and obtain fresh workspace credentials. Old command names, v1 routes and unversioned control routes have been removed. Bookmarks for previous sessions expire on restart. Keep saved workspace IDs and project paths.

## One cache per project

Run `livepage cache DIR` to rebuild in `.livepage/cache/`. Keep the workspace journal. Previous cache directories are disposable. Restart pools with the new binary. A Vite file built with an older adapter can require a rebuild. Keep the previous project revision and journal if you need to recover its edits.

| Previous interface | Current interface |
| --- | --- |
| `.livepage-cache/` | `.livepage/cache/` |
| `serve DIR --prepare` | `cache DIR` |
| `serve DIR --template` | `serve DIR --pool` |
| `serve DIR --prepare --snapshot FILE` | `cache DIR --outDir FOLDER --json`, then read `path` |
| `serve DIR --template --snapshot FILE` | `serve DIR --pool --cache FILE` |
| `cache DIR --snapshot FILE` | `cache DIR --from FILE` |
| `LIVEPAGE_SNAPSHOT_CACHE`, `LIVEPAGE_SNAPSHOT_DIGEST` | `LIVEPAGE_CACHE_DIR`, `LIVEPAGE_CACHE_DIGEST` |

## Commands

| Before | Now |
| --- | --- |
| `daemon DIR...`, `warm DIR ENTRY` | `dev -d DIR...` warms on startup. For offline preparation use `cache DIR --entry ENTRY` |
| `state`, `page CSS`, `screenshot FILE` | `preview`, `preview CSS`, `preview --screenshot FILE` |
| `preview --outDir DIR` | `preview --dist DIR`. A missing live session never serves an old build |
| `check` | `lint` |
| `build ROOT ENTRY OUT MODE`, `browser ROOT ENTRY OUT` | `build ROOT --entry ENTRY --outDir OUT` with `--mode MODE` or `--target browser` |
| `pool ROOT ENTRY`, `serve ROOT ENTRY` | `serve ROOT --entry ENTRY` with `--pool` for a pool |
| `edit`, `inspect`, `files`, `source` | Write files directly. Use optional remote source access or owner export when needed |
| `verify`, `locate`, `save`, `restore`, `diff`, `comments`, `pair`, `unpair` | [Owner API](api.md#editor) for editing and viewer control |

## Clients

- Use `POST /v2/preview`, `POST /v2/lint` and `POST /v2/build` with the workspace `agentToken`. Send `{}` for defaults. CLI commands accept flags instead of JSON arguments.
- Use `preview` to check a revision. Send `after:{path,sha256}` to wait for a specific file write. Use `expect` for text and `viewer` to select a connected tab.
- Replace `known` hash maps with `since` set to the last build ID from this workspace session and mode. Use `manifest:true` to request file metadata. Fetch files from `reviewUrl` or download the archive at `downloadUrl`. For a deployment ZIP in one request, use `Accept: application/zip`.
- Use `mcp --source` with `sourceToken` only for remote file access. `GET /v2/source` and `PATCH /v2/source` implement reads and exact replacements. The owner handles streaming and visual edits under `/v2/editor/`.
- Move the pool API to `/v2/workspaces`. Use the pool token only on its administrator port. Replace pair and unpair with `POST /v2/viewers` and `DELETE /v2/viewers/{id}`.

## Size

The CLI went from 24 command names to 7, excluding help. The default MCP list went from 18 tools to 3. Its compact JSON fell from 6,269 to 1,484 bytes. The optional source profile has 5 tools and uses 2,378 bytes. These figures measure the serialized `tools` array, excluding the JSON-RPC envelope.

See the [CLI](cli.md), [HTTP API](api.md) and [framework support](reference.md).

# Livepage v2

Run `livepage serve ROOT` for one workspace or `livepage serve ROOT --pool --entry src/main.tsx` for a shared project. Read the first JSON line on a private channel. The `url` is a loopback address ending in `/`. Send `Authorization: Bearer TOKEN` on control requests and `Content-Type: application/json` with JSON bodies. Keep credentials out of browsers and logs. Call these routes from a trusted process in the sandbox.

Use `serve ROOT --workspace` to open the first anonymous workspace from the default cache. With an explicit cache, `serve ROOT --cache FILE` already opens that workspace. Add `--pool` to defer allocation. The first JSON line has the same top-level `url` and `token` as a pool. Its `workspace` field contains the same response as `POST /v2/workspaces` with `{}`. It counts toward the pool limit. Use its ID with the normal close and reopen operations. Use the HTTP request for a specific ID, direct file selection or eager Vite development.

| Credential | Scope |
| --- | --- |
| Workspace `agentToken` | Preview, lint and build |
| Workspace `sourceToken` | Same operations plus read and exact replacement of source |
| Workspace `token` | All workspace requests including the editor and viewer management |
| Pool `token` | Create or close workspaces on the pool port |

## Three operations

The default MCP tools use the same inputs as HTTP. Send `{}` for defaults. A successful HTTP request can still report an application error. Check `error` and `ok`. An explicit `base` pins the request to a revision. A stale base can return HTTP 409 with `code:"stale_revision"`, `base`, `revision` and `savedRevision`. Refresh the preview before trying again.

| Request | Optional fields | Result |
| --- | --- | --- |
| POST `/v2/preview` | `base`, `selector`, `expect`, `viewer`, `sandbox`, `viewport`, `reload`, `steps`, `route`, `screenshot`, `waitMs`, `after` | Live URL, revision, browser state and errors. DOM requests add text, controls, bounds, style and issues |
| POST `/v2/lint` | `base`, `path`, `changed`, `tools`, `config`, `ignore`, `severity`, `limit` | Saved source diagnostics and tool failures. See [filters](inspection.md#check-source-code) |
| POST `/v2/build` | `base`, `mode`, `since`, `manifest` | Build `id`, `revision`, `changed`, `removed`, `previewUrl`, `reviewUrl` and `downloadUrl` |

`buildReady: true` indicates that the default Vite production output for this saved revision is in memory. The field is optional. A missing field also covers an active build or a cache that has yet to be decoded. Send `POST /v2/build` with `Accept: application/zip` and `{"base":7}` to download it. Replace `7` with the numeric `savedRevision` returned by `preview`. A prepared small ZIP can transfer directly. Larger outputs may still need packing. A matching request can join an active build without polling. The JSON manifest and the viewer download link can also write a durable copy. See [build after preview](cli.md#build-after-preview).

A plain preview reads status. A mounted frame reports `engine` as `rust`, `html`, `vite` or `vite-dev`. `pages` lists up to 100 HTML and task links when available. It does not request a DOM check. On Unix, `inspectorReady:true` means the shared inspector has a page for this workspace. This field is independent of `ready`. It does not guarantee that the app has mounted or that the latest edit has rendered. `revision` tracks the current source. `savedRevision` tracks the committed checkpoint. `displayed` tracks a viewer receipt. `ready` requires a receipt for the current revision. A connected page can have no heading. `waiting` indicates a missing entry.

Pass `viewport:[390,844]` to size the sandbox. Each dimension must be 1–4096 with at most 8 million pixels in total. Use `selector:"role:heading"` or a step such as `{"click":"role:button=Save"}` to target visible app content. Steps report `started` and `completed` even when a revision changes during execution. Null means the outcome is unknown. Inspect before repeating a write. For faster local lint, `changed:true` allows changed-file checks after a clean run. See [CLI details](cli.md#actions-and-project-development).

After a direct file write, pass `after:{"path":"src/App.tsx","sha256":"…"}` with the full SHA-256 of the bytes written. The service waits for the matching source and pins that revision. A timeout returns 409. Use `expect` to wait for a substring of the first match. Without a pinned revision this assertion follows edits. The default wait for `expect` or `after` is 2,000 ms. The maximum is 5,000 ms. Browser startup and image capture can add time. A screenshot captures the sandbox page and cannot select a user tab. The limit is 8 million pixels, 16,384 pixels per side and 8 MiB for the encoded DevTools response. HTTP returns a base64 `png`, MCP returns an image and the CLI writes a file.

```js
// session is the private workspace response. Use the scoped credential.
async function call(token, path, input, method = 'POST') {
  const response = await fetch(session.url + 'v2/' + path, {
    method, headers: {authorization: 'Bearer ' + token, 'content-type': 'application/json'},
    body: JSON.stringify(input)
  })
  if (!response.ok) throw Error(response.status + ' ' + await response.text())
  const result = await response.json()
  if (result.error || result.ok === false) throw Error(JSON.stringify(result))
  return result
}
const page = await call(session.agentToken, 'preview', {selector: 'h1', expect: 'Home'})
const first = await call(session.agentToken, 'build', {base: page.revision})
// After the next edit, use its receipt or wait for its hash before building.
const next = await call(session.agentToken, 'build', {since: first.id, manifest: true})
```

The default mode is `client`. Other modes are `chunks`, `static`, `hydrate`, `vite` and `web`. Keep the last ID for each workspace session and mode. Without `since`, the result lists every file as changed. With `manifest:true`, `files` contains sizes and hashes. Resolve asset paths against `reviewUrl`. Download the pinned ZIP from `downloadUrl`. Both URLs are session secrets. A new listener requires new links.

To receive a deployment ZIP directly, send `Accept: application/zip` on the same build route. Its body accepts `base`, `baseUrl` and either `web:true` or `vite:true`. This is the CLI deployment path. Lint and build require a complete saved revision.

### Sandbox actions

```json
{"base":3,"sandbox":true,"steps":[{"fill":"#name","value":"Ada"},{"click":"#save"}],"expect":"Saved"}
```

Send 1–16 steps. The sequence and any final expectation share one `waitMs` budget. It defaults to 750 ms for actions alone or 2,000 ms with an expectation. Missing, covered, hidden or disabled targets can become ready within that time. Only the lookup repeats. Each step accepts a unique CSS selector, a role such as `role:button=Save` or a control `ref` from the current sandbox DOM. The maximum target length is 512 bytes. Fill values can have up to 4,096 bytes. Password and file inputs cannot be filled. An ambiguous selector, detached control, new revision or new browser context invalidates the action. Inspect again. Use `completed` to see how many steps ran. A failed step stops the sequence. Earlier actions can have side effects and are never retried automatically. Actions require `sandbox:true` and reject `viewer`. They use DOM events. They do not emulate trusted keyboard input, file dialogs or a complete browser test runner.

## Remote source access

Use normal filesystem tools in a checkout. With no checkout, launch `livepage mcp --source` with `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` set to the workspace URL and `sourceToken`. MCP adds `read` and `edit`. `GET /v2/source` lists files and entry. `GET /v2/source?path=App.tsx&offset=0` returns up to 16,000 characters. Follow `next` for the next character offset. Every page includes the full file hash.

### Exact source edits

`PATCH /v2/source` and MCP `edit` accept the exact inline UTF-8 form of Tool Worker's `fs.edit`.

```js
const file = await call(session.sourceToken, 'source?path=App.tsx', undefined, 'GET')
const result = await call(session.sourceToken, 'source', {
  path: file.path, if_sha256: file.sha256,
  edits: [
    {old: 'Home', new: 'Welcome'},
    {old: '<h1>', new: '<h1 className="title">', replace_all: true}
  ]
}, 'PATCH')
```

Each request edits one existing source file. Send either `old` and `new` or 1–100 entries in `edits`. Every entry matches the original text. Use a nonempty `old`, an empty `new` to delete text and `replace_all:true` for repeated matches. A missing, ambiguous or overlapping match cancels the entire edit. The response includes `path`, `edits_applied`, `replacements`, byte `size`, `sha256` and the Livepage revision fields.

The optional `if_sha256` checks the whole source under the workspace lock. HTTP 409 includes `code` for `sha_mismatch`, `no_match`, `ambiguous_match` and `edit_overlap`. Read again before retrying. A remote replacement must compile and save. It cannot take over a pending editor draft. Use the owner API to create files, preview a change or stream unfinished source.

Only `match_mode:"exact"` is supported. Use Tool Worker directly for relaxed matching, artifact references, encoded paths or its observation tokens (`if_revision`). Livepage rejects unsupported fields. In a checkout, direct Tool Worker writes also trigger the preview watcher.

## Editor

These routes require the owner credential. Use the current revision as `base` for changes.

| Method and route | Purpose |
| --- | --- |
| POST `/v2/editor/draft` | Send `{base,changes}`, a visual edit, or an exact source edit. Use `draft:true` to stream or `dryRun:true` to inspect the effect |
| GET `/v2/editor/draft` | Compare the draft with saved source |
| PUT `/v2/editor/draft` | Save a completed batch with `{base}` |
| DELETE `/v2/editor/draft` | Discard with `{base}` or restore a checkpoint with `{base,revision}` |
| POST `/v2/editor/targets` | Locate a source element by path, tag and zero-based index |
| POST `/v2/editor/actions` | Read, click or locate an element in an open viewer, or retrieve a user selection |
| PUT `/v2/editor/files` | Expose selected `paths` in a private writable directory |
| POST `/v2/editor/comments` | List comments with a pinned `base`. Add `comment:{text}` to append one |
| GET `/v2/editor/source.zip` | Download saved source files |

```js
// First file in an empty workspace. Use the call helper above.
const draft = await call(session.token, 'editor/draft', {
  base: 0, draft: true,
  changes: {'App.tsx': 'export default () => <h1>Home</h1>'}
})
await call(session.token, 'editor/draft', {base: draft.revision}, 'PUT')
```

Omit `draft` to save a complete change automatically. An invalid draft can advance the revision while the previous frame remains visible. See [storage and recovery](workspaces.md).

### Visual edits

Use `POST /v2/editor/actions` with `{"base":1,"action":"locate","selector":"video","viewer":"ID"}`, or `POST /v2/editor/targets` with `{"base":1,"path":"App.tsx","tag":"video","index":0}`. Pass the returned `target` unchanged to `POST /v2/editor/draft` with `base`, `field` and `value`. Use `dryRun:true` to review the source delta first.

| Field | Value |
| --- | --- |
| text | One literal text node |
| style, class | Replacement class list |
| link, href | Relative or HTTP(S) link |
| image, src | Relative or HTTP(S) image or resource URL |
| video | A URL or a JSON object with `src` and optional `poster` |
| map | An iframe URL or a JSX Map component option object with `address`, `lat`, `lng` and optional `zoom` |
| icon | Image URL. Replaces a selected icon with an image. Review the source delta when replacing a component. |
| copy, delete | Duplicate the selected node next to itself or remove it. Omit `value`. |

A changed revision or source hash invalidates the target. Repeated elements require `scope:"all"` for a shared template change. In a direct React array map, `action:"locate"` can also find a unique string literal for the selected text. The response then includes `location.kind:"data"` with a one-based line and column. Send the same target with `scope:"one"` and `field:"text"` to change just that value. Ambiguous or computed values require a source edit. Conditional attributes, spreads and expressions can require a source edit. Copy rejects an explicit ID or key. Use the file API for structural changes beyond these operations.

## Preload an embedded preview

Use [previewSlot](../web/preview.js) in an editor that knows which page the user will open. Give the container a size and `position: relative`. Allocate the workspace on the host and pass only its preview URL to the browser.

```js
import {previewSlot} from './web/preview.js';
// Start the first navigation when the host receives the workspace URL.
const preview = previewSlot(document.querySelector('#canvas'), previewUrl);
openButton.onclick = () => preview.open();
closeButton.onclick = () => preview.close();
```

The optional second argument starts navigation immediately. Use `warm(nextUrl)` for another selection. Call `open()` to show the pending preview, or `open(url)` to select a specific URL. The slot keeps at most one pending frame beside the active one. A new selection or a `pagehide` event drops any unused frame. Selecting the active preview keeps its state. Calling `open` during loading reveals the same frame. `warm` resolves when the prepared Vite page has run its initial modules or the frame loads. It returns false if cancelled. Apps can still be waiting for data. Check the rendered content separately when the task requires it.

To warm the next page before selection, bind the editor control to its preview URL. Pointer entry or keyboard focus starts loading. Moving away releases an unused frame when the control has neither focus nor a pointer over it. The editor controls when to show it. Keep the returned function and call it when removing the control.

```js
const unbind = preview.bind(nextButton, nextUrl);
nextButton.onclick = () => preview.open(nextUrl);
// Call unbind() when removing this control.
```

Preload only for the current user. The page runs scripts, uses storage and makes requests immediately. Cross-origin embedding requires the app to permit framing. Closing the frame releases the document. The host must also delete its workspace. Skip preloading if there is no likely next page or the sandbox has little free memory.

For a sandbox that owns Chrome, keep one browser process and give each workspace its own browser context. Close the context when its workspace ends. This releases the editor and the preview together. Start a new context during template selection when startup time matters. The sandbox inspector already changes contexts on workspace switches. Keep a user's connected Chrome tab under user control.

## Workspace lifecycle

On the pool port, `POST /v2/workspaces` accepts `{}` or a body such as `{"id":"demo","files":["src/App.tsx"]}`. It returns workspace credentials, ID, preview URL and an optional private directory. `DELETE /v2/workspaces/{id}` closes the listener. Reuse the ID to reopen saved history. A local `dev` session instead supports owner-only `DELETE /v2/session` via `livepage stop`.

To open multiple anonymous workspaces in one request, post `{"count":1000}` to the same pool endpoint. The response is an array of independent workspace credentials, even for a count of one. Each workspace has its own origin and uses one pool slot. The first item gets the prepared page if one is available. Use an integer from 1 to 1,024 and omit `id`, `files` and `editing`. Invalid counts or combinations return 400. Insufficient capacity returns 503 without admitting part of the batch. Keep the response private.

For a cached Vite pool, send `{}` for a compiled preview. The compiled preview accepts supported component logic and import changes as well as edits to marked JSX or Vue children. For a React entry that mounts through `react-dom/client` without exports, adding a local JS or TS helper can reuse the compiled imports. The entry remounts in a fresh preview frame. Reordering existing imports or adding CSS that needs processing can start Vite. For changes that need custom transforms or fresh module resolution, send `{"editing":true}` at creation to start Vite early. LivePage leases a private development server before returning credentials. Deleting the workspace releases the lease and can [reuse its graph](vite-workspaces.md) after restoring the template. A request with `files` now keeps the compiled preview by default. For an eager development server, include `"editing":true` alongside `files`. Native templates ignore this option. The URL can load modules and attach HMR after the HTTP request returns. Wait for the actual app in Chrome before timing an edit. A full worker budget returns HTTP 503. Retry after an editor closes or a worker goes idle.

## Select the browser for a check

Send the same input to `POST /v2/preview` or the MCP `preview` tool.

| Input | Behavior |
| --- | --- |
| `{}` | Read workspace status, active viewer IDs and the latest available `diagnostics` by viewer ID |
| `{"sandbox":true,"selector":"h1"}` | Read the sandbox page in the service. The response includes `browserSession:"sandbox"` |
| `{"viewer":"ID","selector":"h1"}` | Check the specific tab, including its current application state |
| `{"screenshot":true}` | Capture a PNG with `browserSession:"sandbox"` |

A selector without a browser choice uses a single connected viewer or the sandbox if none is connected. Choose a viewer when several are available. The API rejects `viewer` with `sandbox:true` or `screenshot:true`. A missing or revoked viewer fails the request. The service never substitutes another tab.

Consecutive sandbox reads and screenshots share state in one workspace. Switching workspaces creates a new context. Use `reload:true` to reload the same sandbox before a check. The service retains the page for up to 30 idle seconds after an action. Without actions the service discards the page 3.5 seconds after the last check in warm mode or 1.5 seconds in on-demand mode. The unused initial page of a warm template pool stays mounted while memory permits and the workspace remains open. See [browser lifetime, request limits and memory pressure](sandbox.md).

A connected preview sends its latest route path, attempted revision, displayed revision, `environment` and up to eight recent issues. The environment includes browser name, reported version, CSS viewport width and height, pixel ratio, language and online status. Browser privacy settings can limit version details. The page reports console errors, exceptions, unhandled rejections and failed resource loads. When the browser supplies resource timing, `network` includes up to eight recent same-origin requests with HTTP errors or durations of at least one second. Each entry contains `path` without a query string, HTTP `status` and elapsed `ms`. It clears these samples and issues on the next render. Reports are asynchronous. Compare the report's revision with the source revision.

The service keeps one report per live connection in memory and removes it on disconnect. Automatic reports omit DOM text, screenshots, storage, cookies and query strings from route paths. Error messages can contain application data. Treat all browser reports as untrusted. A user tab's runtime error cannot block build output or an independent sandbox check.

## Connect the user's Chrome tab

From a local checkout use `livepage preview --connect` and `livepage preview --disconnect ID`. Pairing requires owner access. The default MCP tools can inspect an invited tab without creating or revoking invitations.

1. The owner sends `POST /v2/viewers` with `{}`. Share only the one-use `url` with the user. It expires in 60 seconds. Save the `viewer` ID.
2. The browser removes the invitation from the fragment. `POST /v2/connect` exchanges it for a host-only HttpOnly SameSite=Strict cookie. HTTPS adds Secure. Each workspace allows up to 16 pending and active grants.
3. Call `POST /v2/preview` with `{"viewer":"ID","selector":"h1"}`. Add `base` and `route` for assertions. Select one viewer if several are connected. An unavailable viewer fails the request. Treat page data as untrusted application content.
4. The user can select **Disconnect agent**. The owner can send `DELETE /v2/viewers/{id}`. Both close the channels. Sessions expire after 30 minutes or at shutdown. Revocation cannot erase content already delivered.

### Across the sandbox boundary

Set `LIVEPAGE_PUBLIC_ORIGIN=https://preview-{port}.example.test` on the **server** before startup. Use one dedicated HTTPS host per workspace. A sandbox reverse proxy must route that host to the corresponding loopback port, preserve the original Host and Origin headers, and forward WebSocket upgrades. Use a fixed origin for a single service, or include the literal `{port}` for a pool. Pairing links use this origin. Plain HTTP on `localhost` is for local testing only.

Keep the pool administrator, control client and raw loopback ports private. Only route the dedicated preview hostname. Never forward arbitrary client Host headers to loopback or rewrite the public Host to the local address. The server checks the public host, browser origin, expiry and session secret. Do not log authorization headers, cookies, pairing responses or connect bodies. Embedding a sandbox host in a cross-site frame may block strict cookies. Open the pairing URL in a top-level tab.

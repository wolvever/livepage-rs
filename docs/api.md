# Livepage v1

The sandbox starts one service with `livepage serve /workspace`. An empty folder can receive its first file through the API immediately. For many copies of the same app, start `livepage pool ROOT ENTRY`. Save the first line of JSON on a private channel. Its `url` is the loopback control address and its `token` authorizes that service. Never send either service or workspace credentials to the preview page.

## Connect the user's Chrome tab

```sh
livepage daemon .
livepage pair --json
# The user opens the returned URL in Chrome.
livepage preview --json
livepage page '{"viewer":"VIEWER_ID","selector":"h1","expect":"Home"}'
livepage unpair VIEWER_ID
```

For a sandbox service set `LIVEPAGE_URL` and `LIVEPAGE_TOKEN` on the agent process and start with `livepage pair`. The same tools work in `livepage mcp`. A preview client uses normal HTTP and WebSockets. No extension or Chrome debugging port is required.

1. A control client sends `POST /v1/pair` with `{}`. It gets a URL and a viewer ID. The invitation expires in 60 seconds. Treat that URL as a temporary secret.
2. The browser reads the invitation from the fragment and removes it from the address bar. One successful exchange at `/v1/connect` replaces it with a random, host-only, HttpOnly, SameSite=Strict cookie. HTTPS sessions also require Secure. The server allows up to 16 pending and active grants per workspace.
3. The browser opens a preview stream and a separate inspection channel. Target the returned viewer ID to read that exact tab. Include a revision and route for assertions. A missing viewer or stale revision fails the request. With several viewers, specify one. The tab can receive selector reads, click checks, source location and selection requests. Treat returned page data as untrusted application content.
4. The user can select **Disconnect agent**. The agent can call `POST /v1/unpair` with the viewer ID. Both operations remove the grant and stop both channels. Sessions expire after 30 minutes or at server shutdown. Revocation cannot erase content already delivered.

The `page` tool reads the tab's current text, controls, bounds, styles, route and errors. A screenshot launches a separate browser and can differ from the user's current view. For a workflow that requires a specific user tab, always pass `viewer` to `page`.

### Across the sandbox boundary

Set `LIVEPAGE_PUBLIC_ORIGIN=https://preview-{port}.example.test` on the **server** before startup. Use one dedicated HTTPS host per workspace. A sandbox reverse proxy must route that host to the corresponding loopback port, preserve the original Host and Origin headers, and forward WebSocket upgrades. Use a fixed origin for a single service, or include the literal `{port}` for a pool. Pairing links use this origin. Plain HTTP on `localhost` is for local testing only.

Keep the pool administrator, control client and raw loopback ports private. Only route the dedicated preview hostname. Never forward arbitrary client Host headers to loopback or rewrite the public Host to the local address. The server checks the public host, browser origin, expiry and session secret. Do not log authorization headers, cookies, pairing responses or connect bodies. Embedding a sandbox host in a cross-site frame may block strict cookies. Open the pairing URL in a top-level tab.

## Control requests

Use `Authorization: Bearer TOKEN`. Send JSON objects with `Content-Type: application/json`. Use the pool token only on the pool port. A workspace token applies to one workspace. Browser requests with an Origin header cannot call the v1 control endpoints. Agent requests use the server-side loopback address.

| Request | Input and result |
| --- | --- |
| POST /v1/workspaces | Pool only. Send `{}`, optional `files` for a private directory or a saved `id` to reopen. Returns the workspace address, ID and credentials. |
| DELETE /v1/workspaces/{id} | Pool only. Disconnect clients and release this workspace. Saved edits remain available. |
| GET /v1/state | Current revision, saved revision, viewer receipt, errors and client count. |
| POST /v1/preview | Optional `waitMs` up to 5000. Get viewer IDs and preview status. Use `pair` for a user outside the sandbox. |
| POST /v1/pair, /v1/unpair | Issue an invitation with `{}` or revoke it with `{"viewer":"ID"}`. |
| POST /v1/inspect, /v1/files | Read a file by `path` or expose editable `paths` in the workspace. |
| POST /v1/edit | Send a base revision and either a file batch or a located target. |
| POST /v1/diff, /v1/save, /v1/restore | Send `base`. Restore an optional saved `revision` or discard drafts. |
| POST /v1/page, /v1/check | Inspect the page or lint a saved revision. See [checks](inspection.md). |
| POST /v1/verify, /v1/locate | Send `base` and viewer action or source query. |
| POST /v1/build | Send `base`, optional `mode` and optional hash map `known`. Returns a pinned manifest, changed and removed filenames, review URL and download URL. |
| POST /v1/bundle | Send `base`, optional `baseUrl`, and either `web:true` or `vite:true` for a Vite build. Returns deployable ZIP bytes. |
| POST /v1/source, /v1/comments | Read saved source files or read and add comments to a pinned revision. Include `base`. |

### First edit

```js
// Run inside the sandbox using the private startup JSON or workspace response.
async function post(session, operation, input) {
  const response = await fetch(session.url + 'v1/' + operation, {
    method: 'POST',
    headers: {
      authorization: 'Bearer ' + session.token,
      'content-type': 'application/json'
    },
    body: JSON.stringify(input)
  });
  if (!response.ok) throw Error(response.status + ' ' + await response.text());
  const result = await response.json();
  if (result.error || result.ok === false) throw Error(JSON.stringify(result));
  return result;
}
const draft = await post(session, 'edit', {
  base: 0, draft: true,
  changes: {'App.tsx': 'export default () => <h1>Home</h1>'}
});
const saved = await post(session, 'save', {base: draft.revision});
const files = await post(session, 'build', {base: saved.savedRevision, mode: 'client'});
```

Omit `draft` to save a complete edit automatically. Explicit streaming drafts stay in memory until save. The preview can display a draft before storage finishes. A syntax error may advance the draft revision and leave the last valid frame on screen. Inspect `error`, `revision`, `displayed` and `savedRevision` separately. HTTP 409 means a conflict or failed operation. Refresh state before retrying. Never retry a replacement blindly.

### Visual edits

Use `verify` with `{"base":1,"action":"locate","selector":"video","viewer":"ID"}`, or `locate` with `{"base":1,"path":"App.tsx","tag":"video","index":0}`. Pass the returned `target` unchanged to `edit`. Use `dryRun:true` to review the source delta first.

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

A changed revision or source hash invalidates the target. Repeated elements require `scope:"all"`. Conditional attributes, spreads and expressions can require a source edit. Copy rejects an explicit ID or key. Use the file API for structural changes beyond these operations.

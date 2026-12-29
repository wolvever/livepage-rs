# Compare preview and export inside one sandbox

Use a dedicated Linux sandbox with cgroup v2, Node 24, Chromium and Python 3. Run each test as the same non-root user. Install the application dependencies first. Keep the same CPU, memory, filesystem and network settings for each run. Avoid simultaneous benchmarks in the sandbox.

Give each run an unused output directory outside the project. A run creates private launcher logs and `samples.jsonl`. Keep the logs private. The benchmark uses a fresh browser profile and cleans it up on exit.

## Supply a fixture

Keep the application and fixture outside this repository. Supply a local ES module that exports the project-relative file name, selector, initial label and a function to generate a complete replacement for each edit. For example, a test component can render `<h1>Inbox</h1>` and have a sibling `format.ts` with `export function format(n:number){return "Imported "+n}`. Include that unused helper in the original project before preparing either cache.

```js
export const file='src/App.tsx',selector='h1',label='Inbox';
export function edit(original,kind,n){
  const value=n+(kind==='remove'||kind==='readd'?1000:0);
  const imported=kind==='import'||kind==='readd';
  const text=kind==='text'?'New '+n:(imported?'Imported ':'Count ')+value;
  const child=kind==='text'?text:imported?'{format('+value+')}':"{'Count '+("+value+")}";
  const source=(imported?"import {format} from './format';\n":'')+
    original.replace('>Inbox<','>'+child+'<');
  return {text,source};
}
```

## Run

```sh
# Use the returned path as preview.lp below. Keep each .lp file under its digest.
./livepage cache app --vite --refresh --json
node sandbox.mjs fixture.mjs app result-live ./livepage preview.lp
node sandbox.mjs fixture.mjs private/app result-baseline --vite-sandbox private/server
# Use the new path as prepared.lp. Time preparation separately.
./livepage cache app --build --json
STEPS=prebuilt node sandbox.mjs fixture.mjs app result-prepared ./livepage prepared.lp
STARTS=1 SAMPLES=100 STEPS=preview node sandbox.mjs fixture.mjs app more ./livepage preview.lp
node sandbox-slot.mjs fixture.mjs app editor ./livepage preview.lp
# Run each export against the same service that served its preview.
STEPS=immediate node sandbox.mjs fixture.mjs app direct ./livepage preview.lp
STEPS=immediate node sandbox.mjs fixture.mjs app packed ./livepage prepared.lp
STEPS=idle node sandbox.mjs fixture.mjs app idle ./livepage preview.lp
STEPS=toolbar node sandbox.mjs fixture.mjs app toolbar ./livepage prepared.lp
STEPS=pool node sandbox.mjs fixture.mjs app pool ./livepage prepared.lp
```

The vite-sandbox command requires a separate installed copy of the comparison server with `index.js` and an expendable copy of the application. It starts the proxy in development mode on port 18082 and uses the installed launcher. The proxy may modify the project's configuration. The harness replaces the selected source file and restores its original bytes after editing.

Set `STEPS=preview,edit` for only navigations and edits or `STEPS=build` for ordinary production exports. The default runs all three. For a quick check, set `STARTS=1 SAMPLES=1`. Set `CHROME` to the browser executable if the command is not `chromium`.

## Exports from the visible workspace

Except for `pool`, each sample starts a new service with an empty journal and release directory. `immediate` requests a ZIP as soon as the expected label is visible. `idle` starts the service with `--build`, polls for `buildReady` every 50 ms, downloads the ZIP, saves one text change, checks the result in Chrome and repeats the wait and download. `toolbar` reads the actual link from the viewer and downloads it with an HTTP GET after preparation. `pool` repeats the toolbar test with one service. It closes the previous workspace and creates a new one for each download. The first download uses an empty journal. The other two modes use the authenticated ZIP API. The timer includes the transfer to a Node buffer and excludes validation. Use a fixture whose initial label and edited text are literals in the production JavaScript. The driver verifies the ZIP CRC, index and expected label. Compare the SHA-256 values of the unedited ZIPs before publishing only the numeric samples.

## Interpretation

- The process runs one Chromium instance. The three service starts include server readiness, creating a writable workspace, navigating to the page and checking visible text. The next 20 opens start from a blank tab with the server running. The probe checks exact text, visibility and positive layout width via a private CDP pipe, immediately and once per animation frame. It does not measure scanout.
- The optional editor test uses a same-origin host and the repository's `web/preview.js`. It measures a new slot load to visible application text behind the cover, then removes the cover and waits one frame. It checks the same DOM node and hit-tests the application through both frame boundaries. The final frame must receive a real edit. The test discards the frame between samples. The application needs a visible, clickable target with no overlay.
- The driver writes and syncs the file. It records write acknowledgement, visible text and the time to complete all checks. LivePage also has to report the saved revision. The 20 samples for each operation cover static text, local logic, calls to an imported helper and 20 pairs removing and adding the import. A 65 ms pause separates edits.
- The browser and server stay up for production exports. Each of the 20 first LivePage exports uses the same immutable preview input, a fresh CLI process, empty release directory and new ZIP path. The next 20 processes reuse the last release and destination. The `prebuilt` run requires a separately prepared input containing production output. Record its preparation time separately. It measures first export only. All production tests start from the original application. The comparison uses 20 stock Vite builds followed by an uncompressed ZIP in Python. The driver also records time to the Vite directory alone. Every archive gets an entry and CRC check outside the timed interval.
- Times are milliseconds. Compute p95 by sorting and taking sample `ceil(n*0.95)`, counting from one. Use a range for three starts. `cpuMs` is the change in cgroup CPU time for the operation. `totalMiB` samples cgroup memory including file cache. `anonMiB` samples anonymous memory. Both include the browser, service, runner and other activity in the same cgroup. Samples are taken before, after and every 25 ms during the operation. Short peaks can be missed and concurrent work can distort the results.

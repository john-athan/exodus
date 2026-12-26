# Exodus on the web

`crates/platform-web` is the web layer: the application compiled to WebAssembly
(`wasm32-unknown-unknown`) and served as one static page at [exodus.kaleve.dev](https://exodus.kaleve.dev).
Open a project with the picker or drop it on the page. **Try Example** opens a private copy
of the bundled Urbach project on Graph15. The landing screen and its guide are HTML. Project
windows use the same Rust [workspace](interface.md) as the desktop apps. Files are read in
the browser. The page policy includes `connect-src 'none'`.

No wasm-bindgen, no npm, no crate. The Rust side declares `extern "C"` imports and exports in
`platform-web/src/ffi.rs` (the only file with `unsafe`); `web/exodus.js` is a plain ES module
that provides the imports and calls the exports. `crates/app/src/platform.rs` picks the crate on
`wasm32`, so the app has the same code path as on the Mac and Windows.

## Build and check

    rustup target add wasm32-unknown-unknown      # rustup's cargo, not Homebrew's
    tools/build-web.sh                            # web/dist, ignored by git
    bun tools/web-single.mjs                     # optional offline target/Exodus.html
    CHROME=... bun tools/web-check.mjs            # serves web/dist, drives Chrome for Testing

`wrangler.jsonc` (repo root) uploads `web/dist` as `exodus-web` on exodus.kaleve.dev. Deploy is
the owner's step: `../toolbox/scripts/deploy.ts`, run in the repo root (`--dry-run` shows what it would send).

`tools/validate.sh` lints the workspace for wasm32 (skipped with a message if the target is
missing) and runs the web build and browser check when `$CHROME` is set. `web-check.mjs` serves the
page with the headers from `web/_headers` and drives Chrome. It captures the landing screen,
the offline example, the workspace, touch gestures, selection announcements, contrast,
comparison, export and save sheets in `$EXODUS_WEB_SHOTS`. It checks actual PNG downloads
and exercises save success, cancellation, denial, write and close failures, retry, a later
edit and undo using simulated file handles. It also writes a copy through real file handles
in Chrome's temporary origin-private filesystem, reopens it after Save As and Save, and checks
the original byte for byte both times. Console errors and policy violations fail the run.

## Open a single HTML file offline

After running `tools/build-web.sh`, run `bun tools/web-single.mjs`. Double-click
`target/Exodus.html` in a desktop browser. It contains the same WebAssembly, editor,
example, icon and opening illustrations as the hosted version. It works on the first
launch without a network or local server. To update the file, repeat both build steps.

The portable file uses a page policy with hashes for its own script and stylesheet and
`connect-src 'none'`. It sits outside `web/dist`, has no install manifest and needs no
service worker. Use the hosted build for installation and file associations. Picker,
clipboard and download behavior depend on the browser. The saving rules below still apply.

The local browser check also builds this file in a temporary directory, disables the
network and checks both opening illustrations and the example’s linked worksheet values.

## How it fits

| Part | How |
|---|---|
| Event loop | the page forwards pointer, wheel, key, text and composition input, resize, appearance and focus as calls; `requestAnimationFrame` runs only while the app asks for a frame (`animating`) or something changed |
| Drawing | the scene's paths, fills, strokes, text, clips and images become calls on a Canvas 2D context, sized by `devicePixelRatio`; offscreen canvases hold reusable graph pages and animated axis layers |
| Text | measured with canvas `measureText`, system fonts only: UI `system-ui, -apple-system, "Segoe UI"`, figures Helvetica / Times / Menlo stacks. No web fonts |
| Time and threads | `exodus_model::host`: `Instant` from `performance.now()`, no threads (the threaded reads run inline). Mac and Windows use `std` as before |
| Files in | drop or `<input type=file>`, the bytes are copied into wasm memory, `Viewer::from_bytes` opens them. Where `showOpenFilePicker` exists the pick button and `getAsFileSystemHandle()` keep the file handle |
| Files out | Rust verifies project bytes. The browser reports the result of the picker, write and stream close, or starts a download. See below. |
| Menu | Open the menu by the project name or in the compact toolbar. It omits desktop window management, Open Recent, Import and Quit. |
| Input | Touch can scroll tables, select a measurement, pinch a figure and drag a divider or line width. Cancelling a drag restores its starting value. |
| Access | F6 and Tab navigate drawn controls. A live status region describes focus and selected values, including the displayed offset. The canvas has no complete per-control accessibility tree. |
| Keys | Ctrl and Cmd both are the command key. `preventDefault` only for a shortcut the app took; Cmd/Ctrl+W, T, N, R, L, Q are never taken. Copy, Cut and Paste ride the page's clipboard events |
| Policy | `default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' blob: data:; connect-src 'none'`; no inline script or style. The policy is on `/` and `/index.html`, the other security headers on `/*` |

Because `connect-src 'none'` also blocks `fetch`, the module cannot be fetched: `build-web.sh`
writes its bytes into `exodus-wasm.js` (base64, about a third larger before compression), which
the page imports. **Try Example** imports the similarly packaged `example-data.js` on demand.
The social preview lives outside the offline cache. The opening guide includes the project
credit and license. The icon and both appearance
backgrounds are local assets.

## Saving from a tab

- The toolbar's **Save** shows the destination. With a writable file handle, Save can update
  the current file. **Save a Copy** rejects the open file itself. When there is no handle,
  a picker or download is offered. The bundled example always starts without a destination.
- `Viewer` holds the candidate file, operation ID and edited revision. `exodus.js` keeps the
  previous handle until the new stream has closed successfully. A failed operation leaves
  the changes in the tab. Cancellation also keeps the original file and handle.
- A successful write acknowledges only the revision handed to the browser. Editing during
  a save keeps the newer revision unsaved. Undoing to the delivered revision clears the mark.
  Repeated saves and project replacement wait for the pending operation.
- A download can only report that it started. For a changed project, verify the downloaded
  file before choosing **I Kept the Copy**. This switches to that copy and detaches the old
  handle. **Keep Editing** keeps the unsaved work in the tab. A partial copy always leaves
  the full project open. Exporting a figure never acknowledges a project save.
- Desktop backups and checks for external changes require filesystem access beyond what this
  page uses. Keep a separate original when exchanging projects. A session-only graph also
  triggers the browser's close guard, even when the project itself has no edits.

## Install, offline, file association

- **Install.** `manifest.webmanifest` (name, icons 192 and 512 plus a maskable 512, standalone) makes
  the page installable in Chromium (Chrome, Edge, Brave; Safari adds it to the Dock or Home Screen
  from the share menu). Where `beforeinstallprompt` fires, an "Install Exodus" button appears in the
  opening screen and goes away once installed.
- **Offline.** On HTTPS or localhost the page registers `sw.js` after boot. The worker
  precaches the application, both local backgrounds and one copy of the example data.
  Try Example and the Guide download use the same local bytes. The page decodes them
  on demand. A direct request for `example.opju` can still fetch the raw file.
  The worker only serves same-origin GET requests. Its version comes from the distribution
  files and worker template. A new build takes over on the next launch, then removes the
  previous cache. The browser test takes the local server offline too.
- **File association (Chromium only).** The manifest's `file_handlers` register `.opj` and `.opju`
  for the installed app; "Open with" in Finder or Explorer launches Exodus, and `launchQueue`
  hands the file handle to the open path, so Save writes back into that file in place. The first
  file wins, one window shows one project. Safari and Firefox support neither file handlers nor
  `launchQueue`: there the page opens by drop or pick as before. Firefox desktop cannot install a
  site, but the page works.
- `web-check.mjs` checks the manifest, `Page.getInstallabilityErrors`, the worker's activation, a
  reload with the network off that still draws the example, and a launch through a stubbed
  `launchQueue` followed by an edit and Ctrl+S written through the handle.

## What does not work

- **PDF and TIFF export**: a page cannot read the fonts' outlines (the PDF writer embeds none),
  and has no TIFF encoder. SVG and PNG export work (PNG is encoded here, fixed Huffman with runs).
  Copy Graph puts the PNG on the clipboard.
- **Import (CSV, XLSX)**: it reads from paths; dropping a data file on an open project is not wired.
- **Open Recent, Show in Finder, window management**: no meaning on a page. File type registration is the installed app's, Chromium only (above).
- **Layout and graph companion files** (`.exodus-layout`, graphs made in Exodus): there is no
  folder beside the file, so the arrangement is not remembered, and a graph made with the Plot
  strip lasts until the page closes.
- **In-place save** needs Chromium (File System Access API). Elsewhere Save downloads a copy.
- The command-line modes (`--png`, `--script` ...) are not in the web build.
- Browser automation uses touch emulation. Physical phones and tablets still need hands-on testing.

# Exodus on the web

`crates/platform-web` is the web layer: the application compiled to WebAssembly
(`wasm32-unknown-unknown`) and served as one static page, planned for https://exodus.kaleve.dev.
A visitor drops an `.opj` or `.opju` on the page (or picks one) and views it. The file is read in
the browser and goes nowhere: the page has no network code, and its policy says so
(`connect-src 'none'`).

No wasm-bindgen, no npm, no crate. The Rust side declares `extern "C"` imports and exports in
`platform-web/src/ffi.rs` (the only file with `unsafe`); `web/exodus.js` is a plain ES module
that provides the imports and calls the exports. `crates/app/src/platform.rs` picks the crate on
`wasm32`, so the app has the same code path as on the Mac and Windows.

## Build and check

    rustup target add wasm32-unknown-unknown      # rustup's cargo, not Homebrew's
    tools/build-web.sh                            # web/dist, ignored by git
    CHROME=... bun tools/web-check.mjs            # serves web/dist, drives Chrome for Testing

`wrangler.jsonc` (repo root) uploads `web/dist` as `exodus-web` on exodus.kaleve.dev. Deploy is
the owner's step: `toolbox/scripts/with-cf wrangler deploy`.

`tools/validate.sh` lints the workspace for wasm32 (skipped with a message if the target is
missing) and runs the two scripts above when `$CHROME` is set. `web-check.mjs` serves the page
with the headers of `web/_headers`, drops the example project, waits for the frame, saves
screenshots (`EXODUS_WEB_SHOTS`), opens the menu, saves twice (a download, and an in-place write
through a stubbed `showSaveFilePicker`, because headless Chrome has no one to answer the dialog)
and fails on any console error, exception or policy violation.

## How it fits

| Part | How |
|---|---|
| Event loop | the page forwards pointer, wheel, key, text and composition input, resize, appearance and focus as calls; `requestAnimationFrame` runs only while the app asks for a frame (`animating`) or something changed |
| Drawing | the scene's paths, fills, strokes, text, clips and images become calls on a Canvas 2D context, sized by `devicePixelRatio`; kept layers (axis glide) are offscreen canvases |
| Text | measured with canvas `measureText`, system fonts only: UI `system-ui, -apple-system, "Segoe UI"`, figures Helvetica / Times / Menlo stacks. No web fonts |
| Time and threads | `exodus_model::host`: `Instant` from `performance.now()`, no threads (the threaded reads run inline). Mac and Windows use `std` as before |
| Files in | drop or `<input type=file>`, the bytes are copied into wasm memory, `Viewer::from_bytes` opens them. Where `showOpenFilePicker` exists the pick button and `getAsFileSystemHandle()` keep the file handle |
| Files out | Save and Save As go through `save::write_atomic`, which on wasm calls `deliver`: into the opened file through its handle (`createWritable`, `write`, `close`; a failed write aborts and leaves the file as it was), else a download. The app says which: "Saved to name" or "Downloaded name: this browser cannot write to the original file". Save As uses `showSaveFilePicker`. The bytes pass the same checks as on disk before the page gets them; an unedited project is byte-identical |
| Menu | no menu bar: one button at the left of the title strip opens the app's own menu, built from `menu_bar` (Quit, Open Recent, Import, Window and Help left out) |
| Keys | Ctrl and Cmd both are the command key. `preventDefault` only for a shortcut the app took; Cmd/Ctrl+W, T, N, R, L, Q are never taken. Copy, Cut and Paste ride the page's clipboard events |
| Policy | `default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' blob: data:; connect-src 'none'`; no inline script or style. The policy is on `/` and `/index.html`, the other security headers on `/*` |

Because `connect-src 'none'` also blocks `fetch`, the module cannot be fetched: `build-web.sh`
writes its bytes into `exodus-wasm.js` (base64, about a third larger before compression), which
the page imports. The example project is a plain download link next to the page's attribution
(Zenodo record 19114867, CC BY 4.0), to be dropped back on the page.

## Install, offline, file association

- **Install.** `manifest.webmanifest` (name, icons 192 and 512 plus a maskable 512, standalone) makes
  the page installable in Chromium (Chrome, Edge, Brave; Safari adds it to the Dock or Home Screen
  from the share menu). Where `beforeinstallprompt` fires, an "Install Exodus" button appears in the
  line under the empty window, and goes away once installed.
- **Offline.** `sw.js` precaches every file of `web/dist` under a cache named by a hash of those
  files (`build-web.sh` writes the version and the file list into the dist copy), answers same-origin
  GETs cache first, and never touches other origins. It is registered after boot, on https or
  localhost only. There is no `skipWaiting`: a new build takes over at the next launch, and the old
  cache is deleted then. The precache is the whole dist, about 13 MB, mostly the example project.
  The worker only loads Exodus's own files from exodus.kaleve.dev; the page itself cannot send anything.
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
- Not run on a phone; touch has one-finger pan, tap and two-finger pinch, untested on a device.

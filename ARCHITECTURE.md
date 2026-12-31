# Architecture

Exodus is a fast native replacement for Origin Pro. Its users put its numbers and figures
into papers, so every boundary below exists to make one kind of silent error impossible.

## Crates

| Crate | Owns | Depends on |
|---|---|---|
| `model` | Projects, workbooks, columns, graphs: plain data, no I/O | `scene` (vector pictures) |
| `scene` | The display list (paths, rich text, clips) and the text-metrics trait | nothing |
| `fit` | Nonlinear and linear least squares, statistics | nothing |
| `signal` | Curve maths, smoothing, Fourier methods, baselines, peak finding and multi peak fitting as pure functions over slices ([docs](docs/signal.md), "In the app") | `fit` |
| `image` | Image and matrix processing as pure functions over a grid of values: profile, statistics, filters, background, threshold, objects, geometry, Fourier power spectrum | `model`, `signal` |
| `stats` | [Statistics](docs/statistics.md): descriptive values, tests, comparisons, distribution checks, relations, control charts, ROC, survival; pure functions | `fit` |
| `expr` | Formulas: parsing, evaluation, symbolic derivatives; user fit models and column formulas | `model`, `fit` |
| `opj` | Reading and writing `.opj` and `.opju` | `model`, `scene` |
| `plot` | Graph in the model to a scene: axes, ticks, plots, legends; SVG export | `model`, `scene` |
| `shell` | What every platform shares: the `App` trait, events, requests, actions, the menu outline; no unsafe, no OS calls | `scene` |
| `platform-mac` | Window, input, drawing a scene with CoreGraphics and CoreText | `scene`, `shell` |
| `platform-win` | Window, input, drawing with Direct2D and DirectWrite, Win32 menus, dialogs, clipboard, PNG and PDF; hand-written FFI to system DLLs | `scene`, `shell` |
| `platform-web` | The app as WebAssembly in a page: events in from `web/exodus.js`, a scene out to a Canvas 2D context, files, clipboard, PNG; imports and exports are hand-written, no wasm-bindgen | `scene`, `shell`, `model` (the clock) |
| `app` | The application: windows, editing, undo | all of the above |

The [workspace](docs/interface.md) uses the same scene and system font paths on all three
hosts. The desktop welcome view uses that path too. The web welcome view uses semantic HTML.
Menus, text input and file dialogs use the host where available. The [second design
study](docs/design/v2/README.md) records the design decisions and original visual targets.

- `layout`, `toolbar`, `sidebar` and `inspector` give painting, keyboard focus, pointer
  handling and the script runner the same control positions. `studio` keeps presentation
  state separate from a folder's tabs, splits and zooms.
- `plot::layout_with_samples` reports the layer, plot, worksheet row and placed point during
  layout. `trace` resolves those identities to unambiguous columns. `probe` and `sourcedock`
  display the original cells separately from the graph's display offsets.
- `App::window_frame` can reuse a rendered graph at the screen's backing scale. `pagecache`
  keys it by layout serial and placement. A regular `frame` remains complete. Exports always
  start from the graph scene, without selection, interface colours or screen caches.
- An asynchronous project write retains its operation ID and history position. Only a
  matching receipt can mark that revision saved. See [browser delivery](docs/web.md).

Each OS has its own `platform-*` crate (Linux later). The application reaches it through one
module, `crates/app/src/platform.rs`, which picks the crate by `cfg(target_os)` and gives the
same names; nothing else in `app` knows which OS it runs on. How the Windows build is made and
tested from a Mac: [docs/windows.md](docs/windows.md). The web build: [docs/web.md](docs/web.md).

## Rules every crate keeps

- **Zero dependencies.** std only, also in tests. The platform crate links system frameworks
  and nothing else.
- **No unsafe** outside the platform crates' `ffi` modules (`platform-mac/src/ffi.rs`,
  `platform-win/src/ffi.rs` and `platform-web/src/ffi.rs`); every platform crate `deny(unsafe_code)` everywhere else.
- **Lossless round trip.** The codec keeps every byte it does not understand. Reading and
  writing an unchanged project reproduces the file byte for byte; an edit changes only the
  records it touches. Values are kept as stored: Origin's missing value is the double
  `-1.23456789e-300`, and the model keeps that exact double (`model::MISSING`) instead of
  turning it into NaN or `None`.
- **Windows by id, not name.** Origin lets two windows share a name, so every window has a
  `WindowId` (the reader numbers them in file order) and every `ColumnRef` carries its book's.
  The app, the plots and the writer resolve by id; names are for display and for files.
- **Fail loudly.** A fit that did not converge, a record the codec cannot place, a value it
  cannot decode: each is an error or a flagged result, never a plausible default.
- **No locale.** Numbers are parsed and printed in one fixed format. Text from a file is
  decoded with the code page the file declares, never the machine's.
- **Deterministic output.** The same project gives the same scene, the same SVG and the same
  file bytes on every machine.

## Tests

- `tools/validate.sh` runs fmt, clippy (deny all) and every crate's tests. CI runs it, and so
  does every agent before reporting.
- The corpus of real Origin files lives outside the repo (licences, and one private project):
  `EXODUS_CORPUS`, default `~/Downloads/opju-corpus`. Corpus tests skip with a printed notice
  when it is absent; `tools/validate.sh --corpus` makes its absence a failure.
- The format notes are in `docs/format/`. A claim there names the corpus file it was seen in.
- `docs/features.md` lists every feature against Origin with its status; a change that adds or
  refuses a feature updates its row in the same commit.

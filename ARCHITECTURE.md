# Architecture

ordinate is a fast native replacement for Origin Pro. Its users put its numbers and figures
into papers, so every boundary below exists to make one kind of silent error impossible.

## Crates

| Crate | Owns | Depends on |
|---|---|---|
| `model` | Projects, workbooks, columns, graphs: plain data, no I/O | nothing |
| `scene` | The display list (paths, rich text, clips) and the text-metrics trait | nothing |
| `fit` | Nonlinear and linear least squares, statistics | nothing |
| `expr` | Formulas: parsing, evaluation, symbolic derivatives; user fit models and column formulas | `model`, `fit` |
| `opj` | Reading and writing `.opj` and `.opju` | `model` |
| `plot` | Graph in the model to a scene: axes, ticks, plots, legends; SVG export | `model`, `scene` |
| `platform-mac` | Window, input, drawing a scene with CoreGraphics and CoreText | `scene` |
| `app` | The application: windows, editing, undo | all of the above |

The whole interface is drawn through `scene`, like the figures: no native widgets except the menu bar, file dialogs and text input. Look: functional and utilitarian, the figure first, chrome that recedes, the page white like paper in light and dark (decided 2026-12-05; mockup: https://claude.ai/artifact/6HnXB5FwJhbtDEFGPqhYDn).

Windows and Linux get their own `platform-*` crate later. Nothing above the platform crate
knows which OS it runs on, so adding one touches no other crate.

## Rules every crate keeps

- **Zero dependencies.** std only, also in tests. The platform crate links system frameworks
  and nothing else.
- **No unsafe** outside the platform crate's `ffi` module.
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
  `ORDINATE_CORPUS`, default `~/Downloads/opju-corpus`. Corpus tests skip with a printed notice
  when it is absent; `tools/validate.sh --corpus` makes its absence a failure.
- The format notes are in `docs/format/`. A claim there names the corpus file it was seen in.
- `docs/features.md` lists every feature against Origin with its status; a change that adds or
  refuses a feature updates its row in the same commit.

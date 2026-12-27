# Single-window files

Origin saves one window on its own as `.ogg`/`.oggu` (graph), `.ogw`/`.ogwu` (workbook) and
`.ogm`/`.ogmu` (matrix). The extensions with `u` are written by Origin 2018 and later.

## The container

It is the project container. The first line is `CPYA` (`.ogg`, `.ogw`) or `CPYUA` (`.oggu`,
`.ogwu`), and the records that follow are those of `.opj` or `.opju`. Differences seen:

| What | Seen in |
|---|---|
| One window of the named kind. A graph file also carries the data it plots, as datasets without a window, so those workbooks have no stored column designation (the reader warns and takes Y) | `21497591__Fig2_d.oggu` (Graph33 and 4 books) |
| The project tree lists no window. The reader puts the window in the root folder and does not warn | every sample |
| The version line may carry text after the `#`: `CPYA 4.3598 154 W64 #MALDI Import` | `17826682__Figure_5_DSC_GZr_5-16-5M_5-16-2h.ogg` |

## Samples

80 files from Zenodo, listed with their licences in `tools/re/window_samples.tsv` and fetched
with `tools/re/fetch_windows.py`: 40 `.oggu`, 19 `.ogg`, 15 `.ogw`, 6 `.ogwu`. They are not in
the repository. All open, all are written back byte for byte unedited, and a changed cell reads
back in every file that holds a numeric column (`crates/opj/tests/window_files.rs`,
`EXODUS_WINDOW_CORPUS`). So a window file is saved like a project, under its own extension.

No `.ogm` or `.ogmu` sample was found (Zenodo file search by extension, 2026-12-27), so matrix
window files are untested. The app cannot edit matrix cells, and an unedited file is not
rewritten.

`.ogg` is also the extension of Ogg audio, and `.ogm` of Ogg video. A file that does not
start with `CPY` is refused. The Mac bundle offers Exodus for these two in Open With and never
makes it their default program.

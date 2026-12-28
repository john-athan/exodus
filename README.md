<div align="center">

<img src="assets/icon.png" width="96" alt="The Exodus icon: four glass peaks, one behind the other">

# Exodus

**Open, edit and save Origin projects for free on Mac, Windows and the web.**

[Open in the browser](https://exodus.kaleve.dev) · [Downloads](https://github.com/john-athan/exodus/releases/latest) · [Workspace tour](docs/interface.md)

<img src="assets/window.png" alt="Graph15 in Exodus with the 120 K trace, its two source columns and row 770 selected" width="720">

</div>

Exodus reads and writes OriginLab's `.opj` and `.opju` project files, and files with a single graph,
workbook or matrix (`.ogg`, `.oggu`, `.ogw`, `.ogwu`, `.ogm`, `.ogmu`). It is a native app for
macOS and Windows, and the same app compiled to WebAssembly at
[exodus.kaleve.dev](https://exodus.kaleve.dev), written in Rust with no dependencies beyond the
standard library and the system's own frameworks.

Project data stays on your device. Each save is read back and checked before it is handed to
the filesystem. If an edit cannot be written safely, Exodus explains why. Browsers with permission
can save to the original file. Other browsers download a copy and ask you to check it.

Choose **Try Example** and click a point on Graph15. **Source** shows the worksheet values and
the offset used to draw the curve. **Compare** puts the drawing next to the saved Origin preview.
Choose **Overview** to see the other windows of the folder where Origin left them. The **Grid**
button puts them side by side.

## Get Exodus

- **Browser**: open [exodus.kaleve.dev](https://exodus.kaleve.dev) or download **Exodus.html** from the [latest release](https://github.com/john-athan/exodus/releases/latest) for a fully offline first launch.
- **Mac**: the release includes an Apple silicon app for macOS 13 or later. It is ad hoc signed and has no Apple notarization. macOS may block a downloaded app. The web version needs no installation.
- **Windows**: extract the x64 archive and open `Exodus.exe`. The console executable `exodus-cli.exe` supports scripts. The Windows builds are unsigned.

## What works

- **Read** graphs, worksheets, matrices, notes, layout pages and 3D surfaces, and search all of
  them (Cmd-F, Ctrl+F on Windows). Graphs that cannot be drawn can show a saved Origin preview
  when the file contains one.
- **Worksheets**: cells, rows, columns, labels, formulas and cell links, dates, masked points.
  Change column widths and short names, show hidden columns. Sort, find and replace, fill, reduce, transpose, import CSV, TSV and Excel files.
- **Figures**: plot styles and types, axes, ticks, grids and breaks, texts and their fonts,
  legends, lines and shapes, reference lines, significance brackets, one style for several figures.
  New graphs from columns with point labels and transparency, heatmaps and contour plots from
  matrices or XYZ columns, a second Y axis, insets, several panels in one figure, graphs combined
  into one. Export to PDF, SVG, PNG and TIFF by journal column width, with a transparent
  background if you like.
- **Analysis** with a live preview: curve fits with built-in and typed models (checked against the
  NIST StRD reference suite), peaks and baselines, smoothing, derivatives, integrals and spectra,
  statistical tests with their assumptions beside the result, control charts and process
  capability, line profiles and filters for images.
- **Project**: rename, move, duplicate and delete windows, sheets and folders. Fits and new graphs
  are saved in the project file where it can take them, otherwise in a file beside it, and Exodus
  says which. Unsaved edits survive a crash.
- Unchanged projects are written back byte for byte.

<img src="assets/interface/analysis.png" alt="The Peaks tab of Exodus with a Gauss fit over the 120 K spectrum, its residuals and the fitted position, area and width" width="720">

The web version exports PNG and SVG only and does not import files. It writes no file beside the
project and no crash journal, so a graph the project file cannot hold (a new heatmap) lasts until
the page closes ([web limits](docs/web.md#what-does-not-work)).

Every feature against Origin, with what is missing: [`docs/features.md`](docs/features.md).
How far Exodus is and where it deliberately differs: [`docs/parity.md`](docs/parity.md).

## Build

```sh
tools/bundle.sh --no-install # build target/bundle/Exodus.app without installing it
tools/bundle.sh              # build Exodus.app and install it to ~/Applications
tools/validate.sh            # every check
tools/validate.sh --corpus   # also require the corpus of real Origin files
tools/build-windows.sh native # build and check both x64 executables on Windows
tools/build-windows.sh gui   # Windows app for Explorer, cross-built with mingw-w64
tools/build-windows.sh       # Windows console build for scripts
tools/build-web.sh           # the hosted web version in web/dist
tools/screenshots.sh         # retake the pictures in assets/
bun tools/web-single.mjs    # optional, package web/dist into target/Exodus.html
```

Windows and the web: [`docs/windows.md`](docs/windows.md), [`docs/web.md`](docs/web.md).

The tests run against a corpus of published Origin files; [`docs/corpus.md`](docs/corpus.md)
lists each one with its source and license. See [ARCHITECTURE.md](ARCHITECTURE.md) for the
rules every part keeps.

## License

GPL-3.0-or-later, see [`LICENSE`](LICENSE).

Origin and OriginPro are trademarks of OriginLab Corporation. Exodus is an independent project,
not affiliated with or endorsed by OriginLab. It reads and writes their file format for
interoperability; it contains no OriginLab code. The bundled example and screenshots use
[Urbach.opju](https://zenodo.org/records/19114867) by Mirjana Dimitrievska and Lara Kim Linke
(2026), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The
screenshots show Exodus renderings and selections. The example file is unchanged.

<div align="center">

<img src="assets/icon.png" width="96" alt="The Exodus icon: four glass peaks, one behind the other">

# Exodus

**Open, edit and save Origin projects for free on Mac, Windows and the web.**

[Open in the browser](https://exodus.kaleve.dev) · [Downloads](https://github.com/john-athan/exodus/releases/latest) · [Workspace tour](docs/interface.md)

<img src="assets/window.png" alt="Graph15 in Exodus with the 120 K trace, its two source columns and row 770 selected" width="720">

</div>

Exodus reads and writes OriginLab's `.opj` and `.opju` project files. It is a native app for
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

- **Browser** — open [exodus.kaleve.dev](https://exodus.kaleve.dev) or download **Exodus.html** from the [latest release](https://github.com/john-athan/exodus/releases/latest) for a fully offline first launch.
- **Mac** — the release includes an Apple silicon app for macOS 13 or later. It is ad hoc signed and has no Apple notarization. macOS may block a downloaded app. The web version needs no installation.
- **Windows** — extract the x64 archive and open `Exodus.exe`. The console executable `exodus-cli.exe` supports scripts. The Windows builds are unsigned.

## What works

- Browse graphs by thumbnail, search worksheets and notes, or arrange tabs and split panes.
  Graphs that cannot be drawn can show a saved Origin preview when the file contains one.
- Worksheets: cells, rows, columns, labels, Set Column Values, formulas and cell links, dates,
  masked points.
- Graphs: plot styles and types, adding plots by dragging a column, axis ranges, scales,
  formats, ticks, grids and breaks, texts and the legend.
- New graphs from columns, curve fits with built-in and typed models (checked against the
  NIST StRD reference suite), import of CSV, TSV and Excel files, export to PDF, SVG, PNG and
  TIFF by journal column width.
- Search across the whole project (Cmd-F, Ctrl+F on Windows) and right-click menus everywhere.
- Unchanged projects are written back byte for byte.

The web version exports PNG and SVG only, and does not import CSV or Excel files
([web limits](docs/web.md#what-does-not-work)).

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

<div align="center">

<img src="assets/icon.png" width="96" alt="Exodus: a peak curve with data points on two axes">

# Exodus

**Open, edit and save Origin projects natively and for free: on the Mac, on Windows and in the browser.**

[Try it in the browser](https://exodus.kaleve.dev): the file stays on your computer.

<img src="assets/window.png" alt="Exodus showing a folder of an Origin project: graphs, a worksheet and the inspector side by side" width="720">

</div>

Exodus reads and writes OriginLab's `.opj` and `.opju` project files. It is a native app for
macOS and Windows, and the same app compiled to WebAssembly at
[exodus.kaleve.dev](https://exodus.kaleve.dev), written in Rust with no dependencies beyond the
standard library and the system's own frameworks. The web version sends nothing anywhere; in
Chrome and Edge it saves back into the file you opened, elsewhere it downloads the saved copy. Every save is read back and compared before the original file is replaced; what
Exodus cannot write correctly, it refuses with a reason instead of guessing.

## What works

- Folders with every window side by side: worksheets, matrices, notes and graphs drawn from
  the file. Graphs Exodus cannot draw yet show Origin's own stored preview.
- Worksheets: cells, rows, columns, labels, Set Column Values, formulas and cell links, dates,
  masked points.
- Graphs: plot styles and types, adding plots by dragging a column, axis ranges, scales,
  formats, ticks, grids and breaks, texts and the legend.
- New graphs from columns, curve fits with built-in and typed models (checked against the
  NIST StRD reference suite), import of CSV, TSV and Excel files, export to PDF, SVG, PNG and
  TIFF by journal column width.
- Search across the whole project (Cmd-F, Ctrl+F on Windows) and right-click menus everywhere.
- Unchanged projects are written back byte for byte.

Every feature against Origin, with what is missing: [`docs/features.md`](docs/features.md).
How far Exodus is and where it deliberately differs: [`docs/parity.md`](docs/parity.md).

## Build

```sh
tools/bundle.sh              # build Exodus.app and install it to ~/Applications
tools/validate.sh            # every check
tools/validate.sh --corpus   # also require the corpus of real Origin files
tools/build-windows.sh       # exodus.exe, cross-built with mingw-w64
tools/build-web.sh           # the web version into web/dist
```

Windows and the web: [`docs/windows.md`](docs/windows.md), [`docs/web.md`](docs/web.md).

The tests run against a corpus of published Origin files; [`docs/corpus.md`](docs/corpus.md)
lists each one with its source and license. See [ARCHITECTURE.md](ARCHITECTURE.md) for the
rules every part keeps.

## License

GPL-3.0-or-later, see [`LICENSE`](LICENSE).

Origin and OriginPro are trademarks of OriginLab Corporation. Exodus is an independent project,
not affiliated with or endorsed by OriginLab. It reads and writes their file format for
interoperability; it contains no OriginLab code. The project in the screenshot is
[record 19114867](https://zenodo.org/records/19114867) on Zenodo, CC BY 4.0.

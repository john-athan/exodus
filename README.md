# ordinate

A fast native app for scientific plotting and curve fitting that reads and writes Origin
projects (`.opj`, `.opju`). No dependencies: Rust's standard library and the system's own
frameworks. Work in progress; macOS first.

## What works

- A macOS app that opens `.opj` and `.opju` projects: folders with every window side by side,
  worksheets, matrices, notes and graphs drawn from the file.
- Editing worksheets (cells, rows, columns, labels, Set Column Values, live cell formulas and
  links, dates) and saving back into the same file. Every save is read back and compared with
  the window before the original is replaced; what cannot be written is refused with a reason
  ([`docs/saving.md`](docs/saving.md)).
- New graphs from selected columns (Cmd-P), fits with built-in and typed models, checked
  against the full NIST StRD reference suite.
- Unchanged projects are written back byte for byte.

## What it does not do yet

- Save new or deleted graph objects and fits into the file (axis edits of the file's graphs
  are saved), edit graph texts, styles and plot types in the window, export from the window, or
  run on Windows and Linux.

Every feature against Origin, done, partial or missing: [`docs/features.md`](docs/features.md).

## Develop

```sh
tools/validate.sh            # every check
tools/validate.sh --corpus   # also require the corpus of real Origin files
```

See [ARCHITECTURE.md](ARCHITECTURE.md) for the rules every part keeps.

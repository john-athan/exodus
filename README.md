# ordinate

A fast native app for scientific plotting and curve fitting that reads and writes Origin
projects (`.opj`, `.opju`). No dependencies: Rust's standard library and the system's own
frameworks. Work in progress; macOS first.

## What works

- Reading and writing `.opj`, byte-identical for unchanged projects (124 of 124 real files).
- Fitting and statistics checked against the full NIST StRD reference suite.
- Graph layout and SVG export; a native macOS drawing layer.
- `.opju`: the format is being worked out in [`docs/format/opju.md`](docs/format/opju.md).

## What it does not do yet

- Open `.opju` files, edit in a window, or run on Windows and Linux.

## Develop

```sh
tools/validate.sh            # every check
tools/validate.sh --corpus   # also require the corpus of real Origin files
```

See [ARCHITECTURE.md](ARCHITECTURE.md) for the rules every part keeps.

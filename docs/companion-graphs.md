# Graphs made in exodus: the companion file

Exodus can make a graph from worksheet columns (Plot menu, Cmd-P). Save writes it into the
`.opj` / `.opju` ([format/new-graphs.md](format/new-graphs.md)). Until then, and for a graph
the file cannot take, it is kept next to the project in `<project file>.exodus-graphs`, for
`R0-2.opju` that is `R0-2.opju.exodus-graphs`. Code: `crates/app/src/graphstore.rs` (format),
`crates/app/src/newgraph.rs` (what a new graph holds), `crates/app/src/plotstrip.rs` (the
window side).

## Plot from the sheet

Select columns, or cells across columns, then Plot > Plot Selected Columns... (Cmd-P), or
"Plot..." in the header or cell menu. A strip opens over the work area: six types (Line,
Scatter, Line + Symbol, Column, Bar, Box), each drawn at once with the real data. `1` to `6` or
the arrows pick a type, Return or Create makes the graph, Esc or Cancel leaves the sheet as it
was.

Which column does what:

| Rule | Why |
|---|---|
| Each Y column is one curve, against the nearest X to its left among the selected | Origin's Plot does the same |
| No X selected: the sheet's nearest X left of the first Y, else row numbers | Origin falls back the same way |
| A yEr or xEr column belongs to the Y on its left | Origin pairs error columns that way |
| An X of text puts its cells on the axis as category names | Origin plots text X as categories |
| Label, Z and disregarded columns are left out, with a note in the strip | they are not data for a 2D plot |
| Text and mixed cells in Y count as missing | Origin plots them as gaps |
| Box: one box per Y, positions 1 to n, named by the plot crate from the columns | Origin's box chart |

The graph becomes `Graph<n>`, the first number free in the whole project (names compare
without case), in the folder of the sheet (from the Fits folder: the root). It opens in a pane
split to the right of the focused one and is selected in the tree. Making it is one undoable
step: Cmd-Z removes the graph and its pane, Shift-Cmd-Z brings both back.

## Defaults, and where they come from

Origin's default template, measured over the corpus (`~/Downloads/opju-corpus`, 241 files,
1466 graphs). "Most common" means the value most graph layers in the corpus carry.

| Setting | Value | Evidence |
|---|---|---|
| Page | 771.84 x 590.76 pt | 788 of the graphs |
| Layer frame | x 138.12, y 68.52, 526.32 x 424.08 pt | most common frame (116 layers) |
| Colours, in order | 515151 F14040 1A6FDF 37AD6B B177DE CC9900 00CBCC 7D4E4E 8E8E00 FB6501 6699CC 6FB802 | the order in all 26 layers with 12 plots |
| Symbols, in order | square, circle, triangle up, triangle down, diamond, triangle left, triangle right | Origin's increment order, ranked by corpus counts |
| Line width, symbol size | 0.5, 9 | most common |
| Axis title, tick labels | 22, 18 | most common |
| Ticks | out, one minor between majors; opposite axes hidden | 830 layers |
| Axis titles | long name, then units in parentheses; else the short name | Origin's `%(?X)` title |
| Legend | `\l(n) %(n)` per plot, at 0.8, 0.03 of the frame, size 16 | most common legend text; the legend names a plot by comment, else long name, else short name |
| Axis ranges | the data extent (error bars included) widened by 8 % on each side, rounded outward to half the major step the tick rule gives the data | reproduces 503 of 3050 corpus axes from the data alone, the best of the rules tried |
| Column and bar | the value axis includes 0 | bars stand on the axis |

## The file

Text, UTF-8, one statement per line, two spaces of indent per level. The first line is
`exodus-graphs <version>`; lines starting with `#` and blank lines are comments. A graph:

```
exodus-graphs 2
graph
  folder "Data" "Run 2"
  name "Graph1"
  label ""
  width 771.84
  height 590.76
  layer
    frame 138.12 68.52 526.32 424.08
    axis x
      from -2.0
      to 17.0
      scale linear
      side bottom
      ...
    end
    axis y
      ...
    end
    plot
      name "NdR3C_F"
      kind line-symbol
      x "NdR3C" 3 "Sheet1" "A"
      y "NdR3C" 3 "Sheet1" "F"
      y-error "NdR3C" 3 "Sheet1" "G"
      ...
    end
    legend
      text "\\l(1) %(1)"
      ...
    end
  end
end
```

`folder` names the folders from the root (none: the root). A layer holds, in this order:
`frame`, `axis x`, `axis y`, any number of `plot`, `text-label` and `shape` blocks, then
`legend` or `no-legend`. Every field of the model is written, in a fixed order; reading
expects exactly that order, so a file says everything or is refused. Three lines of a plot
are left out when they carry nothing, so older files stay valid: `symbol-edge <width>` (an open
symbol's own edge), `function "<formula>"` with `function-points x y x y ...` (a function
plot's computed points, at most 100 000), and the last field of `point <row> <colour> <fill>
[hollow]`, an open or filled single point in a series of the other kind.

| Values | Written as |
|---|---|
| Numbers | Rust's shortest round-trip form (`0.5`, `1e-300`, `inf`, `NaN`) |
| Optional numbers | the number or `none` |
| Strings | in double quotes; `\"`, `\\`, `\n`, `\r`, `\t`, `\u{hex}` |
| Column references | book name, the book's window id (a whole number, `0` for none), sheet, column short name |
| Colours | four integers, red green blue alpha |
| Choices | lower-case names (`line-symbol`, `triangle-up`, `bottom`, `log10`) |

## Versions and damaged files

Version 2 (2026-12-06) writes each column reference's book with its window id, so a graph
plotting from one of two books of one name keeps plotting from that one. The id is the one the
reader gives the window (windows numbered in file order); on load it is kept only while the
window of that id still has the name written, otherwise the book is found by name. A version 1
file, which names books by name only, is still read: each reference finds the first book of its
name, and when several books have that name the status bar says so. The next write is version 2.

The version is checked before anything else. A file of a newer version is refused whole, with
"written by a newer Exodus (version 3)", never half read. A damaged file is refused with the
line at fault. Either way Exodus opens the project without those graphs, says why on the
status line, and does not write the file again in that session, so nothing in it is lost.

Reading is bounded: at most 64 MiB, 10 000 graphs, 1000 layers per graph, 100 000 plots,
labels or shapes per layer, 1000 axis breaks, 256 dash entries, 1 000 000 category names,
folder paths 256 deep, strings of 1 MiB. Past a ceiling the file is refused, not cut.

## Examples and browser sessions

Creating a graph in the desktop example prompts for a copy on close. A successful save
writes the companion beside the new file. Undoing the last new graph before saving removes
the need for a companion. See `ui5-new-graph-copy` in [testing.md](testing.md).

Browser tabs cannot write this companion. Creating a graph there guards the tab against
accidental closure. Export a figure before closing. A desktop window with an unreadable
companion also warns that new graphs in this session have no writable destination.

## Load, merge, write

- On open, the file is read before the window layout, and each graph goes into its folder in
  the tree. A folder that no longer exists puts the graph at the root; a name the Origin file
  already uses gets the next free `Graph<n>`.
- The tree marks these graphs with a small ring on the right of the row; hovering it says
  "Made in Exodus: Save writes it into the file" and names the companion file.
- The file is written whenever Exodus saves its window layout and the text changed (a graph
  made, edited, undone), through a temporary file renamed over the old one, and only while
  graphs made in Exodus exist. Undoing the last of them deletes the file.
- The round trip is tested over every graph of the corpus: 1466 graphs from 241 files are
  written and read back equal (`graphstore::tests::every_corpus_graph_survives_the_round_trip`,
  run under `tools/re/memcap.sh 4096`).

## Not yet

A template for a similar graph.

## Matrices made here

A matrix made from the Image panel or imported from a picture is written into the Origin file
by Save where the file holds a matrix window to copy
([format/new-windows.md](format/new-windows.md)). Where it does not, the matrix is kept beside
the project in `<file>.exodus-matrices`, written by Save
only (not while working, unlike the graphs file) and read when the project is opened. The
journal of recovery carries the steps that were not saved.

The file is binary so that every value comes back bit for bit. Numbers are little endian,
lengths are 8 bytes, a text is its length and its UTF-8 bytes.

| Part | Content |
|---|---|
| Start | the line `exodus-matrices 1` |
| Count | number of matrix windows |
| Each window | folder names from the root (count, texts), window name, label, number of sheets |
| Each sheet | name, rows, columns, x from and to, y from and to, then rows x columns values of 8 bytes, row by row |

A file that cannot be read is named in the warnings and never written over. A window whose name
the Origin file now uses gets a new name. Sizes are checked against the bytes present before
anything is allocated; the limit is 1 GB (`crates/app/src/matrixstore.rs`).

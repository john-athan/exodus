# Saving: what the writer guarantees

`exodus_opj::ProjectEdit` saves edits back to `.opj` and `.opju`. There is no Origin to test
against, so every guarantee below is a property the code checks and a test proves. The format
rules it relies on are in `docs/format/opju.md`, section "Writing".

## The edits

| Edit | API |
|---|---|
| A column's values: numbers, texts, mixed, the missing value kept exact | `set_values` |
| Rows of a sheet: grow, shrink, insert, delete | `set_values`, `set_rows`, `insert_rows`, `delete_rows` |
| Masked cells of a column | `set_mask` (see [format/mask.md](format/mask.md)) |
| Designation, long name, units, comments | `set_designation`, `set_label` |
| Add a column at the end of a sheet | `add_column` |
| Delete a column | `delete_column` (the file's last dataset only) |

## The guarantees

1. **Nothing is re-serialized.** The writer keeps the bytes it read and replaces only the records
   an edit touches: the dataset header, data record and value blob of a changed column, its
   column record and label, the sheet's layer header. Every other byte is copied, unknown records
   included. In a changed column, a cell the edit leaves as it was keeps its stored form (an empty
   cell stays empty, a formula stays a formula), but only when that form already is the cell
   the edit sets (see "Empty cells and missing values").
2. **No edit, no change.** A file opened and written without an edit is the same bytes: 262 of
   262 corpus files (124 `.opj`, 138 `.opju`).
3. **Every offset and checksum is rewritten.** `.opju`: the `PrvwOPJU` table offset, every
   thumbnail table entry, the search index offset, and each data record's blob length and
   checksum. A structure whose checksum cannot be computed is not written.
4. **Checked before it is written.** `to_bytes` reads its own output back and refuses it unless
   every record equals the original or the edited one, the tables after the project tree point
   at the same thumbnails, the project the reader returns equals the edited project (cell for
   cell in the edited columns, unchanged everywhere else), and the warnings are the same.
   A cell the file stores as a cell formula or link is compared by its stored text, not by its
   value: the file holds no value for it, and Origin computes it on open from the cells it
   reads, in its own book or another. After an edit of those cells the reader (like Origin)
   gives the new result, so `5004700__3._Figure_4BC.opj` MG16BOXPLOT, which links cells of
   GROWMG1655SDS, reads back with new values after a value edit there and is still the same
   bytes. The app takes those recomputed cells into its window after the save (`save::finish`,
   `Built::shown`); before the save it shows the values as read.
5. **The original is never truncated.** `save` writes to a new file in the target's folder,
   flushes it to disk, reads it back, checks it again (4) and only then renames it over the
   target in one step. On any failure the temporary file is removed and the target is as it
   was.
6. **What it cannot do right, it refuses**, with the reason, before anything is written:

| Refused | Why |
|---|---|
| Columns whose texts are in a string set (codec 04), complex or integer layouts | the encoding is not known well enough |
| Changing, moving or removing a cell formula or link; inserting or deleting rows in a sheet with one | Origin recomputes them from row references |
| Inserting or deleting rows in a sheet that a cell formula or link of another sheet or book reads by name (`=Spectra!B[D2]`, `cell://[GROWMG1655SDS]Sheet1!A[3]`) | the reference names a row: the rows under it would move, and whether Origin rewrites such references when it moves rows is not known |
| In a date column (blob segments of kind 3): a run of fewer than four dates (it would be single items), or any edit when the column also stores plain numbers | how Origin stores a single date is not known; a changed cell's form could not be told |
| New workbooks and sheets: a file with no worksheet to copy, or a sheet name a record repeats in a form the writer cannot resize | see [format/new-windows.md](format/new-windows.md) |
| Text edits (labels, text cells, new columns, new workbooks and sheets) in a file with the search index | the index lists names and labels; how Origin rebuilds it is not known |
| A column formula in a file with the search index, in a sheet made in the same session, or in a file with no formula whose layout to copy | see [format/column-formula.md](format/column-formula.md); Set Column Values then keeps the formula for the session and says so |
| Deleting any dataset but the file's last, or one a graph plots | every dataset id after it would move |
| Labels over 1 MiB, or with a NUL, `@${`, or a line break outside comments | they could not be stored or read back as given |
| Text the `.opj` code page (Windows-1252) or cell size cannot hold | it would come back changed |
| Labels, designation and row edits on a column without a worksheet window | there is no column record; only its values exist |
| More than 2^22 rows | the reader reads no more |
| An edit that names its book by name only (`ColumnRef` without a window id) when the file has several workbooks of that name; the reason counts them | the name cannot say which one is meant |
| An edit in a book that holds two sheets of one name (old `.opj` files with unnamed sheets) | the writer finds a sheet by its name within the book |
| In the app: a change to a column whose name its sheet holds twice (`17713921__Master_Origin_data.opju`, data6pwaveA) | the writer finds a column by its name within the sheet |

## Empty cells and missing values

Origin keeps two kinds of "no value" apart, and so does the writer. Both are in the corpus in
both formats:

| Layout | Empty cell | Missing value (`--`, the double `-1.23456789e-300`) |
|---|---|---|
| `.opj` text and numeric cell | an empty text `01 00 00 ...` (310 303 cells in 8 076 datasets) | `00 00 <missing value>` (1 010 006 cells) |
| `.opju` items blob | an empty text item (16 120 185 cells in 58 681 datasets) | value code `65` (2 566 587 cells) |
| numbers only (`.opj` doubles, `.opju` numbers blob) | none: the layout cannot hold one | the double |
| texts only | an empty text | none: the layout cannot hold one |

The model reads them as `Cell::Empty` and `Cell::Number(MISSING)`, in both formats: the `.opj`
reader turns an empty text of a text and numeric cell into `Cell::Empty` as the `.opju` reader
does with an empty item (until QA round two it gave `Cell::Text("")`, so a saved empty cell came
back as an empty text). An empty text in a mixed column is not a cell Origin stores: the writer
stores it as the empty cell, and the model after the edit holds the empty cell. A column
of numbers only (`ColumnData::Numeric`) has no empty cell, so there the missing value stands for
both; a column of texts only (`ColumnData::Text`) has no missing value, so there the empty text
stands for both.

| Rule | Why |
|---|---|
| A new cell is stored as what the edit set: an empty cell as Origin's empty cell, the missing value as the missing value; only a layout that cannot hold one stores the other | the file then says what the window said |
| A kept cell keeps its stored form only if that form is the cell the edit sets; a missing value never stays an empty cell, nor the reverse | QA found both (`20181598__I-V.opju` Book2 B row 101, `7393845__Fig.4b.opj` pre1h row 2) after rows moved |
| Verification compares them strictly: in a mixed column an empty cell, an empty text and the missing value are three different cells, and any mismatch refuses the save (the writer's `same_cell`, the app's `save::same_data`) | the read back is the proof, so it must not be more forgiving than the window |
| Rows inserted into a text and numeric column are empty cells | that is what an inserted row is in Origin |

Proof: `tests/write.rs` `empty_cells_and_missing_values_stay_apart`,
`inserted_rows_are_empty_cells` and `empty_cells_read_back_as_empty_cells` on the two QA files
(each fails on the `.opj` reader before this rule), the app scripts `q1-empty-cells-opj` and
`q1-empty-cells-opju`, and proof b below, whose check compares cells by the same rule.

## A new column's layout

`add_column` places the new column after the sheet's last column and takes its records (dataset
header, column header) from a column stored the way its data is: for numbers only, the sheet's
last numeric column (`.opj` doubles, `.opju` numbers blob), else the file's first; for text and
numeric cells, a text and numeric one the same way; otherwise the sheet's last column. The
dataset name still comes from the sheet's last column. Origin's own default for a new column is
Text & Numeric, and most corpus files hold no numeric worksheet column at all (`1482093__R0-2.opj`,
`20181598__I-V.opju`): there a new numeric column is written as Text & Numeric, its cells the same,
and the `.opj` reader gives it back as a mixed column of numbers. No numeric header is made up
from a text and numeric one: which of the fields that differ (data type at `0x16`, `0x18..0x1A`,
value size at `0x3D`; byte `0x1E` and the type copy at `0x24` of the column header) Origin checks
is not known. Proof: `tests/write.rs` `a_new_column_is_stored_as_its_kind` (layouts read back in
both formats, before QA round two the numeric column took the text and numeric layout) and the
app scripts `q5-new-column-opj` and `q5-new-column-opju`.

The app asks the writer first (`ProjectEdit::new_column_stores_numbers`, the same template
choice): where the file will store a new column as Text & Numeric, Insert Column and a paste past
the last column create it mixed in the window too, so window and file agree after Save. Proof:
`a_new_column_stores_numbers_only_where_a_numeric_column_is_there` and the script
`q14-new-column-mixed-opj`.

## The proofs

| Proof | Result | Where |
|---|---|---|
| a. No edit, same bytes | 262 of 262 files | `tests/write.rs` `every_corpus_file_writes_back_unchanged` |
| b. Edits read back as edited, every other column and warning unchanged | 12 edits on the first and last column of every corpus file (522 columns): 4 434 written and read back as edited, 1 830 refused with a reason, 0 wrong; counts below | `corpus_edits_read_back_as_edited` (checked by the test itself, not only by guarantee 4) |
| c. Encoders give Origin's bytes | 31 265 of 31 267 value blobs byte for byte, 2 with the same cells; 31 473 of 31 474 checksums; all 71 741 header token records | `encoders_reproduce_origin_bytes` |
| d. liborigin reads our `.opj` | 105 edited `.opj` files (cell changed, two rows added, long name and units, a new column): liborigin reads all 105; 98 read the same as ours, the 7 others differ exactly as their originals do | `examples/write_edits.rs`, then `tools/oracle.sh` with `EXODUS_CORPUS` set to its output |
| e. Crafted cases | empty column, all missing, 10^6 rows, UTF-8 text and labels, a column added at the end of a sheet and deleted again (original bytes), the file's last column, rows inserted and deleted, string-set columns refused, `save` | the other tests in `tests/write.rs` |

Corpus tests run under `tools/re/memcap.sh 4096`. Proof b covers every corpus file in a release
build (`cargo test --release -p exodus-opj --test write`) and every eighth file in a debug
build, which is what `tools/validate.sh` runs.

## What acceptance by Origin still rests on

No file the writer produced has been opened in Origin. The evidence is indirect: every
structure written is one Origin itself writes (the same token and blob encoders reproduce
Origin's bytes, the checksum reproduces Origin's on 31 473 records, new records take forms found
in thousands of Origin-written files), liborigin reads the edited `.opj` files, and this crate's
reader reads every written file back to the edited project. A field Origin checks that no reader
uses (an absolute offset or count not yet known) would still go unnoticed. A scan of all 138
`.opju` files for 8-byte values equal to a record start, record end or thumbnail offset found
325 outside the known tables: 165 inside value blobs (data), the others in storage records,
window tails and coded headers, not all of them explained.

Proof b on 2026-12-06 (release build, 571 files, cells compared by the rule of "Empty cells and
missing values"): 9 555 edits written and read back as edited, 3 837 refused with a reason, 0
wrong; proof a 562 of 571 (9 not opened for editing). The table below is the run of 2026-12-05.

Proof b by edit (release build, all 262 files, 2026-12-05):

| Edit | Written | Refused |
|---|---|---|
| change one cell | 468 | 54 |
| grow by 3 rows with a missing value | 476 | 46 |
| shrink by one row | 474 | 48 |
| set texts (UTF-8, 300 bytes, a number, an empty cell) | 204 | 318 |
| designation | 460 | 62 |
| label in Windows-1252 | 441 | 81 |
| label beyond Windows-1252 | 223 | 299 |
| clear label | 441 | 81 |
| insert 2 rows | 390 | 132 |
| delete a row | 390 | 132 |
| add a column | 427 | 95 |
| delete the column | 40 | 482 |

Most refusals: columns of books without a worksheet window (301), string-set columns (272),
deleting a dataset that is not the file's last (332) or is plotted (87), text that a fixed
`.opj` cell or Windows-1252 cannot hold (443), files with the search index (109).

## Graphs

The file's own graphs take value edits: fields the reader already decodes at known places, each
written into the one record that holds it (`crates/opj/src/write/graph_edit.rs`). A graph is
named by its window id, then a layer, an axis, a plot by its place in `Layer::plots`, a text
by its place in `Layer::texts`.

| Edit | API | Record and bytes |
|---|---|---|
| Axis From, To | `set_axis_range` | layer header f64 at 0x0F and 0x17 (x), 0x3A and 0x42 (y) |
| Axis scale | `set_axis_scale` | layer header u8 0x38 (x), 0x63 (y): 0 linear, 1 log10, 2 probability, 4 reciprocal, 7 ln, 8 log2 |
| Major step, minor ticks | `set_axis_step`, `set_axis_minor` | layer header f64 0x1F / 0x4A, u8 0x37 / 0x62 |
| Axis title text | `set_axis_title` | the title object's block 2 (`XB`, `XT`, `YL`, `YR`: the one the reader shows) |
| Tick label size, number format, decimals | `set_axis_label_size`, `set_axis_notation`, `set_axis_decimals` | the near tick label record, [format/axis.md](format/axis.md) |
| Axis title size | `set_axis_title_size` | the title object's block 1, byte 0x04 |
| Divide by factor | `set_axis_factor` | the factor object's text; refused where the file has none |
| Tick direction, length, opposite axis | `set_axis_line`, `set_axis_tick_length` | the axis line records |
| Grid lines (major, minor) | `set_axis_grid` | the grid records: shown, one of Origin's 24 colours, style, width |
| Axis breaks | `add_axis_break`, `remove_axis_break` | 0x2D byte break records; the axis format section of the inspector disables what is refused, with the reason (`ProjectEdit::axis_support`) |
| Plot colour | `set_plot_color` | curve header 0x16A (line), and 0x132 (symbols) for scatter plots, box charts and line and symbol plots whose symbols follow the line; `r g b 01` |
| Line width, line style | `set_plot_line_width`, `set_plot_line_style` | curve header u16 0x15 in 1/500 pt divided by the layer's element factor (f64 0x8B); u8 0x12, codes 0 to 7 |
| Symbol shape, size, colour | `set_plot_symbol`, `set_plot_symbol_size`, `set_plot_symbol_color` | curve header u8 0x17, u16 0x19 (as the width), 0x132 |
| Fill of columns, bars, boxes | `set_plot_fill` | curve header 0xC2; areas are not written (no field is known) |
| Edge width of open symbols | `set_plot_symbol_edge` | curve header u8 0x136, percent of half the symbol size |
| Error bar colour, width, cap | `set_plot_error_bars` | the error curves of the plot: u16 0x15 width, u16 0x19 cap (both 1/500 pt before the layer's element factor), 0x16A colour (`f7`: the plot's) |
| Draw order | `move_plot` | two neighbouring curve headers change places; refused where the curves' other records differ |
| A plot's X, Y and y error column | `set_plot_data` | curve header u16 0x04 (y) and 0x23 (x); the error curve's 0x04 (error) and 0x23 (the plot's y) |
| Hide a plot | `hide_plot` | curve header byte 0x26, bit 0x40 cleared (Origin's "Show" unticked) |
| Text of a free text, of the legend | `set_text`, `set_legend_text` | the text object's block 2 |

**Texts.** A text's block 2 holds the text and a NUL. In `.opju` it is a raw record
(`<varint n> <n bytes> 0a`, all 29 314 texts, titles and legends of the corpus, each ending
with its NUL), so a longer or shorter text is a record of another length and nothing else
changes. In `.opj` the record is framed by its size like every record, and the text's
header holds that size again: u16 at 0x25 (5 398 of 5 398 texts in the `.opj` files; byte 0x27
is 0 and 0x28 the attachment byte). The writer sets both. A text that fits keeps the record's
size, padded with NULs (4 889 `.opj` texts are stored padded), a longer one ends with its NUL
(1 107 are). No field of a `.opju` text header holds the length (no offset matches it in more
than 652 of 29 314 texts).

**What the model shows is what is stored.** Before a text is written, its stored text must be
the one shown: the reader renumbers plots in legends (`\l(n)`, `%(n)`: Origin counts curves,
error bars and plots the model leaves out included), drops legend lines of plots it does not
draw, and fills in `%(page.longname$)` and `$(x)`. The writer numbers the new text back the
file's way (`\l(1)` of the model becomes `\l(2)` where an error bar is the layer's first curve)
and refuses a text whose stored form differs otherwise.

**Sizes read back rounded.** A width or size is stored in 1/500 pt and divided by the layer's
element factor; the edited project holds the value the file reads back as (`2.5` pt in a layer
with factor 0.26 reads back as 2.4999...), and the dash pattern and an open symbol's edge, which
the reader derives from them, with it.

**The proof.** As for sheets, `to_bytes` reads the written file back: every record that no edit
touched must be the original bytes, and the project read back must be the edited one, every
field of every graph (function plots' points excepted: the reader computes them from the
formula over the x range, the file holds none). Warnings of an edited graph may change (a line
style the reader did not know is now known).

`crates/opj/tests/graph_write.rs` runs 14 edits over every graph of the corpus (4 002 graphs),
one written file per file and edit, each read back and checked for the edit itself, for the
rest of the graph and for every record outside the edited ones:

| Edit | Written and read back | Refused with a reason |
|---|---|---|
| Axis range | 11 122 | 58 |
| Axis scale | 11 122 | 58 |
| Major step and minor ticks | 11 180 | 0 |
| Axis title, same length / longer | 8 605 / 8 605 | 2 575 / 2 575 |
| Plot colour | 22 681 | 38 |
| Line width | 22 681 | 38 |
| Line style | 20 147 | 2 572 |
| Symbol shape and size | 5 793 | 16 926 |
| Symbol colour | 2 689 | 20 030 |
| Free text, same length / longer | 7 558 / 7 590 | 491 / 459 |
| Legend text | 2 714 | 266 |
| Hide the last plot | 861 | 2 754 |
| All | 143 348 | 48 840 |

None was refused by the read back, none read back wrong. Most refusals are edits that do not
apply (symbols of a line plot, a title where the graph has none, a hidden plot that legends
name by number).

**liborigin.** `write_graph_edits` (example) wrote edited copies of 8 `.opj` files (every 20th
of the corpus): x ranges, x titles, plot colour, width and dash, a free text in every graph.
liborigin (`crates/opj/tools/oracle_dump.cpp`) reads each copy without error, with the same
number of lines as the original, and the only lines that differ are the edited layers' `LAYER`
lines, holding the new range and title (`7393125__Fig8.opj` Graph7: x 0 to 2000 became 500 to
1500, the title gained " (edited)").

**Refused, with the reason:**

| Refused | Why |
|---|---|
| A range or scale change on an axis with a break | the reader places and drops breaks by the range and scale |
| An automatic major step where the file has a step | how Origin marks a step as automatic is not known |
| A title on an axis that has no title object; a legend where there is none; an empty free text | that is a new or deleted object, not a value |
| A text whose stored form differs from the one shown, or that would read back otherwise (`%(page.longname$)`, `$(`, a font that names its own code page, characters Windows-1252 lacks in `.opj`) | writing it would lose what the file holds |
| Texts in a layer that stores another number of texts than it shows (point labels) | which object is meant cannot be told |
| A text inside a group of objects (`.opj`) | the group's framing is not known well enough |
| Symbol edits on a plot that draws none (line, column); a symbol colour of a scatter plot (it is the plot colour) | the reader ignores the stored symbol there |
| A symbol shape on a plot whose points have their own styles | a point's open or filled state follows the plot's shape |
| Style edits of colour-mapped plots and box chart line styles | their style is stored elsewhere |
| Point labels made in Exodus | where Origin stores a plot's data labels is not known; offered for graphs made in Exodus, which stay beside the file ([format/opju.md](format/opju.md) "Point labels") |
| Transparency of a plot's line, symbols or fill | where Origin stores it is not known; offered for graphs made in Exodus, which stay beside the file while they use it. Drawn lines, box fills and text backgrounds are written ([format/graph-objects.md](format/graph-objects.md)) |
| Hiding the layer's only plot, a function, in a layer with styled points or a colour map; showing a plot with error bars | the plot numbers of single points, the colour scale's place, and the error bars that would come back |
| A record framed otherwise than Origin frames it there (an LZ4 text block) | none in the corpus; the writer writes only the frames Origin uses |

**Not written:** turning a text to an angle other than a quarter turn, fonts of texts, the axis
fields the inspector does not edit. Structural edits and plot edits follow.

**What Origin would see.** No file written this way has been opened in Origin, and that cannot
be tested here. Origin would see, per edit and nothing else:

| Edit | Bytes that change |
|---|---|
| Axis range, scale, ticks | 8 or 1 bytes of the layer header; in `.opju` the layer header's token record is re-encoded (its length may change) |
| Plot colour, width, style, symbol, hide | 1 to 4 bytes of the curve header (two colour fields for a colour); in `.opju` its token record re-encoded |
| Any text | the block 2 record, of the new length; in `.opj` also the 2 bytes at 0x25 of the text's header |
| `.opju` only, every edit | every absolute offset after the edited records: the `PrvwOPJU` field, the thumbnail table entries, the search index offset (as for sheet edits) |

Not changed: the window's PNG thumbnail (Origin's preview of the graph keeps showing the graph
as it was until Origin saves the file again), the window tail, every other record. The token
encoder reproduces Origin's bytes for every graph layer header and curve header of the corpus
and the raw encoder for the 24 631 texts at a layer's top level (`graph_records_re_encode_to_origins_bytes`), so an
edited record is framed the way Origin frames it.

### Plot edits

The colours of a colour-mapped plot are written into the colour fields of the level block in
its curve data record; the levels and the number of bands stay
([heatmaps.md](heatmaps.md), test `color_map_write`).

`plot_edit.rs`, layouts in [format/plots.md](format/plots.md). All patch curve header bytes (a
new curve is a copy of the layer's last plot of the prevailing type), and the edited project holds
the style the reader derives from the patched bytes.

| Edit | API | Written (40-file sample) | Refused with a reason |
|---|---|---|---|
| Plot type: line, scatter, line + symbol, column, bar, area | `set_plot_kind` | 41 to 73 per target type | 7 of 73 bars (the reader drops x on a category axis) |
| Line off, steps, splines | `set_plot_connect` | 60 and 60 | none |
| Open and solid symbols | `set_plot_hollow` | 29 and 5 | none |
| Hide (first plot, error bars, numbered legends allowed) | `hide_plot` | 46 first, 51 last | 2 to 7: styled points |
| Hidden plots listed, shown | `hidden_plots`, `show_plot` | 40 hide and show again, identical to the original | 13: error bars would return, styled points |
| Plot added from columns | `add_plot` | 21 | 3: styled points, no plot to copy |

`add_plot` plots no column the file does not hold yet. Whatever plots one (a column added
now, a fit's workbook, a result of Process or Peaks, a spectrum's graph) waits for a second
pass: Save writes the data, reads those bytes back and then adds the plots, with the layer
texts (`save.rs` `apply`). The read-back check compares the result of both. A plot takes the
Y offset of the curve it came from (`add_plot_offset`). Origin itself has not opened such a
file.

`crates/opj/tests/plot_edit.rs` runs them (40 files, 3 graphs each, `tools/re/memcap.sh 8000`): 0
wrong, every record outside the layer's curves identical, every curve data record untouched.

### Saved fits

A fit is ordinary Origin data, written with `add_workbook` and `add_plot_offset`:

* one workbook per fit, `FitCurve1`, `FitCurve2`, ..., with the sheets **Parameters** (name,
  value, standard error, 95 % limits, free / fixed / at a bound, start, bounds; then N, DOF,
  ChiSq, RedChiSq, R2, AdjR2, AIC, BIC), **Curve** (X, Fit, LCL, UCL, LPL, UPL) and
  **Residuals**;
* the curve and the chosen bands as line plots in the source layer, with the source plot's
  vertical offset;
* the model, weights, source columns, rows, x range, bands and global sharing as `key: value`
  lines in the comments of the first Parameters column, under the line `Exodus fit 1`.

The workbook goes into the folder of the graph that draws it. Its plots wait for the second
pass described above. On opening,
`fitsave::restore` looks for such workbooks whose curve a graph draws, runs the fit again from
the saved values and shows the card; if the result differs, the card says the data changed. The
file is not modified by this. The residual graph and the report are made again and not stored.
The model compared with before a switch is not stored. A fit on a graph made in Exodus is written in the same Save as the
graph; its residual graph is not written. A curve is refused, with the reason, where `add_plot`
refuses the layer (styled single points, no plot to copy, texts that show filled-in values, a
categorical axis, where Origin ignores x values).

Removing a fit takes its workbook with it, in the same undo step; Undo brings both back. Save
removes the curve's record from the graph (`delete_plot`) and then the workbook (the same
deletion as in the tree). Undo after that Save is an unsaved change, and the next Save writes
the workbook and the curve again. The workbook stays, and the message says why, when a graph, a
formula, a link or a table uses it, when it holds sheets, columns or formulas Exodus did not
write for the fit, or when the writer cannot take it out: it tries the deletion on a copy of the
file at the moment of the removal. A file that holds books of data with no window loses no
window, and a file whose own stored settings name `FitCurve1` (the bundled example does) keeps
that one. Then the curve is only hidden. The crash journal keeps fit steps with their settings
([recovery.md](recovery.md)).

Tests: scripts `fit-saved`, `fit-new-graph`, `fit-recovery`, `ui6-fit-and-copy`; `fitsave.rs` and `recovery_tests.rs` unit tests; `plot_edit.rs` (three
added plots, one with an offset, over the corpus sample). No such file has been opened in Origin.

Measured 2026-12-27 (`fits_of_corpus_graphs_save_and_restore`: about 80 corpus files up
to 4 MB, one linear fit in up to three graphs each): `.opju` 97 saved and restored, 15 refused;
`.opj` 43 saved and restored, 16 refused. No wrong file. Refused: a sheet header too short for a
sheet index, so a book cannot hold the three sheets (`.opj` 7); a categorical axis (6); a
template sheet with objects (7); styled single points (3); the search index (2); no plot to
copy (2); a book with values only and no window (2); a workbook that names itself in its
records (1) and a sheet with no name (1).

### Structural edits

**New workbooks and new sheets** are written in `.opj` and `.opju` (`write/newwin.rs`, layout in
[format/new-windows.md](format/new-windows.md)): a copy of a worksheet window of the file, with
the name, ids, long name, sheet names, columns, datasets and the tree entry set. In the app Save
writes a workbook made in the window (an import, a fit curve book) and a sheet added to a file's
workbook; the window then takes the ids the file gave. Not written: date formats of imported
date columns (they come back as day numbers and Save says so). Test:
`crates/opj/tests/new_windows.rs`, the script `n1-new-workbook-saved`. Origin itself has not
opened such a file.

Written (`structure.rs`, record layouts in [format/graph-objects.md](format/graph-objects.md)):
adding a text or a legend (from a text, a legend or an axis title of the file), deleting either,
moving (the rectangle and the stored copy by the same step) and resizing either, and deleting a plot, in
`.opj` and `.opju`. A new object is a copy of a plain object of the same file; the records of
everything else stay byte for byte, and the read-back check compares the record trees and the
model. Refused with a reason: no object to copy, a layer with groups, a text at an angle other
than a quarter turn, stored
positions that disagree with the model, plots with error bars, functions, colour scales or styled
points, a layer's only plot. Test: `crates/opj/tests/graph_struct.rs` (40 files, each edit, 0
wrong); the app script `y1-text-and-legend`. Origin itself has not opened a file with such
edits; the object counter at header 0x67 is written 0 for new objects (the corpus has 0 on
some).

Layers: a layer added in the window is appended to the graph, and the last layer can be removed
([format/new-graphs.md](format/new-graphs.md) "Linked layers"). Not written: removing another
layer of a graph in the file, or changing what a layer is linked to. Moving a further plot onto
a right axis the file already holds may be refused (legend text, axis colour, row range). Plot changes are under "Plot edits" above.
What would settle the rest, on corpus pairs (one project saved by Origin
before and after the object was deleted):

- whether a layer header counts its curves or objects. No layer header byte or u16 equals the
  number of curves or objects in more than 921 of 4 445 `.opju` and 568 of 1 743 `.opj` graph
  layers, so the lists look closed by their empty record alone, but that is a survey, not a
  pair;
- what else names a curve by its place: legends (`\l(n)`), the axes' automatic colour (the
  first plot), error bars (the curve before them), colour scales, and the window's
  `PlotDetails` blobs in the tail;
- whether Origin keeps a deleted curve's dataset or its book column link.

The corpus holds no such pair today.

For a layer the same holds, and more is open. In 9 535 graph windows of the corpus (8 047 with
one layer, 515 with two, 350 with three) no byte of the window header equals the number of
layers, and no byte of a layer header follows the layer's place. So the layers look closed by
their structure alone. Adding one would need a whole layer block (header, axis lists, curves,
objects) inserted into the window, which the writer cannot frame, and a read-back would only
show that our reader accepts it, not that Origin does. Unknown as well: how linked axes,
`\l(L.n)` legends and page objects name a layer. A pair of files saved by Origin before and
after one layer was added or deleted would settle it.

### Figure edits

`graph_edit/figure.rs` and `graph_edit/layerframe.rs` write text colour, box, angle and place,
drawn lines, arrows, rectangles and ellipses (changed, added, deleted), layer frames and the page
size ([format/graph-objects.md](format/graph-objects.md)). `tests/graph_figure.rs` writes each
kind into 90 corpus files and reads it back: nothing is read back wrong; what is refused is
refused before writing, with a reason.

Each of these steps is also kept in the recovery journal (`recovery.rs`), and a restored
session saves the same bytes as the uninterrupted one (`tests/recovery_figure.rs`). Undoing a
step a save has written is an unsaved change.

## New graphs

A graph made here that the file does not hold is a step of its own, planned last, so it may
plot columns the same save adds (`crates/app/src/savegraph.rs`, `Step::NewGraph`,
[format/new-graphs.md](format/new-graphs.md)).

| Rule | Why |
|---|---|
| A graph the file cannot take does not stop the save | it is safe in the companion file; the save sheet and the message after Save name it and the reason |
| A written graph leaves the companion file and is shown as the file holds it | one place holds each graph |
| Undoing the creation of a graph after it was saved deletes the graph at the next save | [format/tree-edit.md](format/tree-edit.md); where the file does not let it be deleted, the save is refused with the reason |
| The window keeps its window ids; they are renamed into the file's for every comparison with the file | the file numbers windows, then notes, then books without a window |
| An automatic major step is sent as the step the window draws; automatic labels beyond 1e6 or below 1e-3 are sent as scientific | the file has no automatic for them here |

The save sheet tries the save to learn which graphs stay behind.

## In the app

`crates/app/src/save.rs` (rules, pure) and `crates/app/src/saveview.rs` (window, sheets).

**Save in the toolbar** reviews the file, destination and pending work. **Save a Copy**
keeps the original and switches the window to the verified copy. It requires a different
destination. The bundled example starts with no destination. On desktop its first save
creates companion files beside the chosen copy. The File menu and Cmd-S still save directly.

**What is unsaved.** Cell, row, column, label, plot style, text and axis edits participate
in the save mark. Undoing past a save marks the document edited. Redoing back clears the
mark. Creating an imported workbook or sheet also guards closing, even before any cell
edit. Creation itself is outside the undo history. Each successful full write acknowledges
the imports it contains and later edits on those sheets use the normal undo mark.

A failed graphs companion write keeps the window edited. A native example with a new graph
also prompts for a copy. Browser graphs and graphs made while a damaged companion file is
protected last for the session. A partial copy keeps the window on the original project with all edits
still available. Return on a session-only close question keeps the window open.

**Browser saves.** The app holds a pending document and history mark until the browser
reports the matching operation. Only a successful write and stream close, or explicit
confirmation of a changed download, adopts that revision. Errors, cancellation and old
callbacks cannot acknowledge later edits. A partial download keeps the unsaved original.
See [Saving from a tab](web.md#saving-from-a-tab) for file handles, downloads and limitations.

**Save (Cmd-S)** does not replay the history. It compares each worksheet with the same worksheet
as the file holds it and turns the net difference into `ProjectEdit` calls:

| Net change | Edit |
|---|---|
| Imported workbook or new worksheet | `add_workbook` or `add_sheet` when the file has a compatible worksheet and destination |
| One block of rows inserted into or deleted from every column that reaches it | `insert_rows`, `delete_rows` |
| A column's cells differ (after the row block) | `set_values` with the whole column |
| Designation; long name, units, comments | `set_designation`; `set_label` with only the changed parts |
| Columns after all kept ones | `add_column`, then `set_label` |
| A column gone | `delete_column`, last dataset first, retried while one more goes |
| A column moved, or added before a kept one | refused: no edit for it |
| An axis of a graph the file holds: range, scale, major step, minor ticks, title | `set_axis_range`, `set_axis_scale`, `set_axis_step`, `set_axis_minor`, `set_axis_title` (a graph is one unit for "a copy without": a refused axis change leaves its whole graph as the file has it) |

Cells compare bit for bit; in a Text & Numeric column an empty cell, an empty text and Origin's
missing value are three different cells. Only where one side is a column of numbers only (or
texts only), whose layout cannot tell them apart, do they compare equal (see "Empty cells and
missing values"). Books are matched by window id
([`WindowId`](../crates/model/src/lib.rs)): the reader numbers the windows in file order, so a
file read twice gives the same ids, and two books of one name (12 corpus files;
`10715905__Fig2b.opju` has a book of loose datasets /Book1 and a worksheet /Folder1/Book1) are two
books. Every step and every writer call carries the id, so a change reaches its own book only
(`d1-books-named-alike`). A change to a sheet whose name its book holds twice is still refused.
An imported date format that the writer cannot preserve is listed before a full save.

Before anything is written, the edited bytes are read back by a fresh reader and compared with
the window sheet by sheet; a sheet that differs is refused like any other change.

**Open is not an edit.** Save writes what differs between the window and the file, so the
window must hold what the file holds until the person edits it: what the file stores is what
Save keeps. Every corpus file is checked for it (2026-12-07, release build, all 550 files): the
window right after open equals `read_project` of the same bytes strictly (cells bit for bit and
of the same column kind, labels, designation), recomputing its computed cells as after any edit
changes none, and Save then says "has no changes to save", leaves the bytes and makes no backup
(`saveview.rs` `corpus_files_opened_and_saved_without_an_edit_stay_the_same`). The run found
two files that broke this, both fixed:

| File | What differed | Cause | Fix |
|---|---|---|---|
| `17713921__Master_Origin_data.opju` | Save saw "cell values" and "long name, units" of Column A in data6pwaveA unedited, and refused every Save of the file (a graph edit included) with "verification failed" | that sheet holds two columns named A (A, C, A, B); Save paired each file column with the first window column of its name, so the empty second A was compared with the first (`save.rs` `sheet_plan`) | columns are paired by name and by which of that name they are; a change to a column whose name the sheet holds twice is refused (the writer finds a column by name) |
| `22828403__Solubility Data.opju`, 55 books | not at open: after any edit, the window recomputed Calibration C (`=numberValue(Spectra!B[D2]$)`, 0.2885 as read) and Solubility_Output D, G to L as missing | the window's recompute does not have the columns' user parameter rows (`D2`), and the evaluator read an absent parameter row as missing (`cellformula.rs` `param`) | without the parameter rows such a cell cannot be computed and keeps the value read (`docs/worksheet.md`, "Formula and link cells") |

Neither reached a file: the first was refused by the read-back check, the second only showed,
since Save compares computed cells by their stored text. Origin recomputes cell formulas and
links on open; the file stores only their text (`docs/format/opju.md`, "Cell formulas"), so
there is no stored value a recompute could overwrite. Column formulas are read and
none is recomputed on open: the window shows the values the file stores, and only an edit of
the cells a formula reads computes it again, where Exodus reproduces those values
([worksheet.md](worksheet.md), "The formula stays with the column").

| Rule | Why |
|---|---|
| Any refused change: nothing is written, a sheet lists each change and its reason | a file half saved is a file silently changed |
| A copy without the refused changes only on request, and it leaves out each sheet with a refusal whole. Its message counts what the sheet counted, the changes that cannot be written, and names the sheets kept as the file has them (`q9-copy-without-count`) | rows refused in one column but written in the next would shift against each other; one count keeps one meaning |
| A partial copy keeps the original open with all its edits. Save a Copy switches to the complete copy. | A refused edit must stay available in the window. |
| On desktop the file on disk must still be the bytes read, otherwise nothing is written | another program's version is never overwritten |
| Before the file is first overwritten, and only when no backup exists: `<file>.exodus-backup`, written after the new bytes are verified; never replaced. To keep a newer state, delete the backup and the next save makes a new one. The save's own message names it and goes with the next action (`q12-backup-note`) | the backup is the file as it came, not Exodus's own earlier output |
| A read-only file is not replaced | renaming over it would bypass its permissions; a replaced file keeps its permissions |
| No net change: nothing is written, no backup | opening and saving never rewrites a file |
| Save As writes the document's own extension (`x.opj` chosen for an `.opju` becomes `x.opj.opju`) | no conversion between formats |
| Save As moves the window to the new file and writes its layout and graphs files there fresh (a stale graphs file of that name is removed; an unreadable one of the document is copied unchanged) | the companion files belong to the document |
| Save As refuses a file another window shows | two windows would write one file |

**Proofs.** `saveview.rs` `saving_corpus_copies_writes_every_edit_or_nothing` edits a copy of
each corpus file as a person would (a cell, two rows inserted, long name and units, a new column
with three cells), saves, reads the file back and compares it with the window; then undoes past
the save, saves again and compares with the original. Release build, all 550 corpus files
(2026-12-06, books by window id): 381 saved and read back equal, then equal to the original
after the undo; 151 refused with nothing written and no backup; 18 without an editable sheet.
Refusals: 62 labels in books without a worksheet window, 33 string-list columns, 29 labels in
files with the search index, 13 new columns in old `.opj` sheets, 8 cell formulas, 5 sheets the
writer finds no columns for. Before window ids, 6 sheets were refused because their book's name
was held twice. The writer's own test `edits_by_id_reach_only_their_book` edits each of the
books named alike in 11 corpus files (a cell, two rows, a new column): 57 edits written and
read back with every other book unchanged, 3 refused for other reasons (a string set, the search
index). On the 241 files of 2026-12-05,
liborigin read all 81 saved `.opj` files, found the written long name in 81, and differs from our
reader in exactly the columns it already differed in on the originals.

Edits not yet saved are also journalled for [crash recovery](recovery.md).

## Refused before saving

The rows limit, the code page and the label rules are also checked while the person types or
pastes ([worksheet.md](worksheet.md)), through the writer's own `blob::MAX_ROWS`,
`write::cell_text_refusal` and `write::label_refusal`, so the editor never holds what Save would
refuse for those reasons.

After a Save, undoing the step that added a sheet (Insert Sheet, a "Peaks" sheet) makes the
next Save delete that sheet from the file, as Delete Sheet does. Where the writer cannot, the
Save is refused and names it.

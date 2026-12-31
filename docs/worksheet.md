# The worksheet as an editor

A workbook's sheet takes typing, pasting and structure edits. People put these numbers into
papers, so one rule comes first: a value changes only when the person typed or pasted into its
cell, a number keeps every bit (a value shown rounded is stored exactly, and editing it shows
every digit), and Origin's missing value stays the exact double `MISSING`.

Code: the rules are pure and unit-tested in `crates/app/src/sheetedit.rs` (reading text, cell
and structure operations, paste), `gridsel.rs` (selection, keys, paste extent) and `stats.rs`
(column statistics). `sheetview.rs` joins them to the window: mouse, keys, inspector, context
menu, drawing.

## Typing into a cell

| Input | Stored as |
| --- | --- |
| `1.5`, `-2`, `1e-3` | that number, read without locale |
| `--` or nothing | missing (`MISSING`) |
| `1,5`, `1,000.5` | refused: "decimals take a point (1.5), no thousands separators" |
| `1e309`, `-1e-400` | refused in numeric and Text & Numeric columns: no double holds it, and storing it as text (or as 0) would hide that |
| `peak` in a numeric column | asked first, see below |
| `peak` in a Text & Numeric column | text |
| anything in a Text column | the text as typed |

A click selects a cell, a double-click or typing starts editing it in place. Return stores and
moves down, Tab moves right (Shift goes back), Up and Down store and move, Esc cancels. Return on
a selected cell starts editing it with every digit of its value. Retyping the same value (equal
bit for bit) records nothing. The empty row after the last one takes typing too: writing there,
or past the end of a shorter column, pads with missing values.

**Text in a numeric column needs intent.** The first Return shows the reason under the cell;
a second Return with the same text stores it and makes the column Text & Numeric, as one
undoable step labelled "Edit B[4] (B now Text & Numeric)". Changing the text drops the question.
Only a second Return answers the question: Tab, an arrow key, a click elsewhere, Plot, Set Column
Values or Save never do (QA round three found Save, a click, the plot strip and Set Values storing
it). Tab and the arrows ask again; a click elsewhere, Close Tab (Cmd-W) on the tab that shows the
field, and switching the sheet drop the typed text and say so in a workspace message ("B[2] not
changed: ..."), a note that stays until the next stored edit, so the second press of a double
click or the typing into the next cell never clears it before it is seen (QA round four). Save
and Save As stop with the field still open and say why ("Not saved: A[1] holds typed text the
cell has not taken"). Closing the window asks first and names the cell ("B[1] holds "peak",
not stored"): Return and Esc mean Keep Editing; only Close Without It drops the text, then the
usual question follows if other changes are unsaved. The note about graph changes lasting for
the session appears only when there are some. Undo Typing (Cmd-Z in the field) takes the
question back with the text. So nothing typed is stored or lost behind the person's back. Origin's own columns are mostly Text & Numeric already; those take
text directly.

**What the file cannot hold is refused while typing**, in the writer's words, with the field left
open: a sheet over the 2^22 rows the reader reads (`exodus_opj::blob::MAX_ROWS`; typing, paste,
inserted rows and formulas alike), and in an `.opj` a text cell or a long name, units or comments
with characters outside its code page (`exodus_opj::write::cell_text_refusal`,
`label_refusal`). An `.opju` holds UTF-8. The cell size of a particular `.opj` column is still
checked only when saving.

**Cell names** are the column name and the row in brackets, `B[4]`, `E.Y2[1]`: column names may
end in digits, so `E.Y21` could be either.

**How a cell is drawn follows what it holds**, never how its text looks: numbers in figures on the
right, text in the proportional face on the left, so the text `1.5` and the number 1.5 never look
alike. Numbers show seven significant digits; -0 shows as `-0` (it differs from 0 bit for bit).
The row-number column widens to the largest row number.

Each stored edit is one undoable command. Graphs that plot from the sheet lay out again at once;
a fit whose data changed is marked stale in a workspace message.

## Formula and link cells

Origin computes some cells when it opens a project: cell formulas (`=2*B1`) and cell links
(`cell://[Book1]Sheet1!Y[4]`). The file stores only their text. The window reads it again on
open (`exodus_opj::cellformula::formula_cells`) and recomputes every such cell after each
edit, undo and redo with the reader's own evaluator (`cellformula::recompute`), in its book and
in any other, so a link never shows a value its source no longer has. A formula the evaluator
cannot compute shows its text, as on open; one that read a column's parameter row (`B[D2]`, not
in the model) keeps the value read, as does one that reads such a cell. Without the parameter
rows the evaluator refuses such a cell rather than read the row as missing: before
2026-12-07 any edit in `22828403__Solubility Data.opju` turned Calibration C (0.2885 as read)
and Solubility_Output D, G to L of all 55 books into missing values. Code: `links.rs`.

They are drawn with a small muted triangle in their top right corner (at the left it sat against the right-aligned numbers of the column before and read as theirs). The writer cannot change them,
so the window refuses at edit time: typing into one ("B[1] not changed: this cell is a link to
[v5Disp7BEnv1]Sheet1!Y[4]; Exodus cannot write it"), a paste, clear or Set Column Values over
one, and inserting or deleting rows where the writer refuses it (asked of the writer itself) or
where they would move. Save compares them by their stored text; the file written gives their
new values.

## Report links

A fit, statistics or test report sheet is a tree of results (Origin's analysis report); its cells
and the tables that point at it are links: `cell://[Book14]FitLinear1!Parameters.Intercept.Value+Error`,
`...!Notes.Equation.row_label`, `...!RegStats.C1.RSqCOD`, or without book and sheet
(`cell://Notes.Description`, the sheet the cell sits in). The file stores the link text in the
cell and the tree itself as XML (`<OriginStorage><Calculation AnalysisName="FitLinear"
Label="Linear Fit (16/02/2023 15:55:10)">` with `Notes`, `Input`, `Parameters`, `RegStats`, ...)
in records of its own: plain text in an `.opj`, runs in an `.opju` (`crates/opj/src/report.rs`
has the framing). The report sheet is the one whose records hold the tree's label with its
time stamp.

| Rule | Proof |
|---|---|
| In an `.opju` the label may stand packed in an LZ4 block: every block is expanded when a label is found nowhere as written | `19151575__Fig3.opju` Book4 FitNL1 to FitNL4, Chinese labels whose characters repeat |
| Sheets that share a label (reports of one batch within a second, copied books) show the tree only when the file stores one copy per sheet and all copies say the same: each sheet's own copy is then read. Otherwise none shows it | `19450268__Data.opju` MRR, ToolRa and TWR FitPolynomial1; `20425941__MDC_fits_set2.opju`: the Lorentz curves of 14 sheets give their tree's R-square on their own data to ten digits |
| Two copies that differ only in an embedded graph's `Picture` number are one report | `20425941__MDC_fits_set2.opju`, `Graph1/Picture/Picture_Col` |

Of 417 linear fit sheets of the public corpus, 275 give the tree's slope and intercept when
recomputed from the report's own input range, weights and fixed parameters
(`21805010__fit calib_METAD1.opj` Book1: slope 0.141435472863, R-square 0.998787840042). For
10 the tree holds no result, for 21 the data moved or was rescaled after the fit, for 33 the
input is gone, and 78 no longer follow from the data as it is now: the sheet shows the stored
report, as Origin does until it recalculates.

What the grid shows (display only, the cell keeps its stored text and Save writes it back
byte for byte; the inspector shows the link text of the selected cell):

| Link ends in | Shows | Example |
|---|---|---|
| `.row_label` | the node's label (`Label`, else its `SubHeader0`, else its name) | `Equation`, `Intercept`, `R-Square (COD)` |
| `.Value+Error` | value and standard error, error to two digits | `8.07 ± 0.38` |
| `.col_label`, `.col_label2` | the two lines of a column's heading | `Intercept` over `Value` |
| a node (`Notes.Equation`, `RegStats.C1.RSqCOD`) | its text, a number to seven digits | `y = Intercept + B1*x^1`, `0.9963945` |
| a table entry with a label, no text and no `DataID` (`ANOVAs.Error1.FValue`) | nothing: Origin's cell is empty | |

`RegStats.SSR.row_label` (no input column) is the label of `RegStats.C1.SSR`. The cell keeps the
triangle of a computed cell. A sheet name with a space stands in quotes
(`[BookFig2]"Fig 2B FitLinear1"!Notes.Weight`). When the value is not found the cell shows a
short muted form in the secondary ink, `FitLinear1 · Intercept`, never the URL. Of 181 490
report links in the public corpus 171 162 resolve. Most of the rest are in two files whose
reports are stored in an older binary form with no XML tree (7 174 links,
`8161216__Deconvolution_*.opju`), in cells that hold a report's embedded graph
(`Graph10001.Label_Row1.Label_Col1`), in entries whose value is in a dataset named by
`DataID`, and in X-function reports (t-tests) whose tree has no label.

The reader reads the trees too, once per file and only when a book, graph text or graph table
links into them: a link whose value is shown is not reported as a cell left as text, and a
formula that reads it gets its number. The model keeps the link, since the file is saved with
it. A link to a sheet the project does not hold (a deleted report) is a note. Proof: scripts
`a6-report-links` (`shown R C` logs the text, `(muted)` for the stand-in),
`crates/opj/tests/report_links.rs`.

## Dates

A column holds dates when the file stores its numbers as dates (`.opju` blob segments of kind
3, `exodus_opj::write::date_columns`) or a graph plots it as X on an axis labelled with dates
(`24531040__10_haikui.opju` Book2 and Book3 A; the file's own column format is not decoded).
Its cells are Origin's day numbers (2451544 is 2000-01-01, the fraction the time of day) and
show as `2023/9/1`, `2023/9/1 12:30` or with seconds; a column whose dates fall in one year
leaves the year out in the grid (`9/1 12:30`) so the time fits. When any row of a column has a time of day, every row shows it, `00:00` included (`8/31 00:00`, `8/31 00:01`); a column of whole days shows none. The inspector and the edit
field show the whole date when it gives the value back bit for bit, else every digit. A typed
or pasted `yyyy/m/d [hh:mm[:ss]]` is stored as its day number; a number is still a number. The
year always has four digits (`0999/12/31`), shown and typed alike, so `23/9/1` is never read as
the year 23. Text meant as a date that is none says why in a date's terms ("2023/2/30" is no
date: February 2023 has 28 days; hours go from 0 to 23; seconds are typed whole; a date needs its
year; dates take slashes), and its second Return says it makes the date column Text & Numeric;
a paste with such a cell is refused whole. Copy gives a date column's dates as text with the
year (`2023/8/31 00:01`), which Paste reads back to the same day numbers. The grid's columns are
made as wide as the widest date shown. On a date axis From and To take dates the same way, and
an Auto major step is a calendar unit that suits the range (seconds, minutes, hours, days,
weeks, then 1, 2 or 5 times a power of ten days: an hour is ticked every 10 minutes); ticks
between midnights show the time, the first and those at midnight with the date
(`date_step` in `crates/plot/src/ticks.rs`). The statistics of a date column show Mean, Minimum, Maximum and Median as dates in the same format (`2023/8/31 00:01`, with the time when the column has one), SD and SE of mean as a duration of at most two units (`2 h 15 min`, `2 d 14 h`), and Sum as n/a; the tooltip still has the day number. Code: `dates.rs`, the day origin from
`exodus_plot::civil_date`.

## Finding a cell from a graph

Choose a trace and **Source**, or click a sample in a focused figure. This table is a
read-only view. It labels X and Y, keeps those columns visible and shows the original
numbers independently of display offsets. When you select a different curve, the nearest
available X can be on a different row. A formula, matrix plot or ambiguous source can
prevent the app from resolving the columns. See the [example walkthrough](interface.md).

Choose **Open Workbook** to select the cells in the editable sheet. The return action in
the toolbar restores the graph and its selection. The `ui1-linked-source` regression
covers both directions.

## Sheets

A multi-sheet book has a strip of tabs below the last full visible row. When the strip
overflows, use the arrows to step through the sheets or the numbered control to choose
one from a list. A click on a tab, a book inspector row or Ctrl-Page Up and Ctrl-Page Down
changes the sheet, resets its viewport and selects the first cell. A book keeps the
sheet last shown when the selection leaves it. Undo and Redo select the sheet they change.
A book initially opens on its first sheet. See `sheettabs.rs` and `q4-sheet-tabs`.

## Column widths

A column is as wide as the file says ([format/opju.md](format/opju.md) "Column width"); one
without a width shares the pane with the others. Dragging the right edge of a header resizes
the column, a double click on the edge fits it to its header and cells (the first 5000 rows).
Both are one undo step and are saved. No column gets narrower than 48 points, and a column of
dates never narrower than its dates.

## Column names

A double click on a column's header, or Rename Column in its menu, types the short name there.
Return renames; a refused name stays in the field with the reason
([format/tree-edit.md](format/tree-edit.md) "Column short name").

## Hidden columns

A column the file marks hidden is not shown; the caption says how many there are. Show Hidden
Columns in a header's menu shows them until it is chosen again. Clear, Paste and Delete Column
do nothing where they would reach into a hidden column that is not shown. Copy, Sort and the
row commands work on the whole sheet, hidden columns included. Copy and Cut name the hidden
columns they take. A hidden column that is shown is fainter, and its header's tooltip says
that it is hidden in Origin.

## Selection

| Gesture | Selects |
| --- | --- |
| click, drag, Shift-click | a cell, a range |
| header click (Shift extends) | whole columns |
| row number click | whole rows (also marks the points in linked graphs) |
| corner, Cmd-A | the whole sheet |

A selection always names something on screen: a window opened in place of a book takes the
book's cell selection with it, and Cut, Copy, Paste and Clear never reach a book that is not
shown (QA round three pasted into a hidden book).
| arrows, Home/End, Page Up/Down | moves the cell; Shift extends |
| Cmd-arrows | to the sheet's edges |

## Copy and paste

Copy puts any selection on the pasteboard as tab-separated values: numbers as the shortest text
that reads back as the same double, missing values empty. Paste reads the same format, as one
undoable command, and selects what it wrote.

| Selection | Paste |
| --- | --- |
| one cell | the whole block, starting there |
| a range | allowed when the block fits inside it, or reaches only past the end of the columns |
| refused | when it would overwrite existing cells outside the selection; the message names both sizes and how many cells |

Pasting past the last row grows the sheet; past the last column adds columns (Text & Numeric if
the block holds text there). A paste never turns a numeric column into text and never takes a
locale number: it is refused whole, naming the first such cell, and nothing changes.

## Export and Copy With Labels

File > Export Sheet as CSV (or TSV) writes the focused sheet, or the selection when more than
one cell is selected (the menu title says which). The same items are under Export in the menu
of a cell, a column header and a sheet tab. Edit > Copy With Labels puts the selection, tab
separated and with the header rows, on the pasteboard. `exodus --csv <file> <outdir>` writes
every worksheet and matrix sheet of a project as `Book_Sheet.csv` with all header rows.

| Cell | Written as |
| --- | --- |
| number | every digit (the shortest text that reads back as the same double), decimal point |
| empty, missing | nothing |
| date | `2023/8/31 00:01`, as Copy gives it; the day number where the text would not give it back |
| text | as it is, UTF-8; CSV quotes it where needed, TSV turns tabs and line breaks into spaces |
| link into an analysis report | the value the file holds, in full (`8.07... ± 0.38...`); the link text where the file holds none |

The header rows are long names (the short name where a column has none), units and comments;
units and comments are written only when a column has any. Which rows are written is chosen in
the Export menu (Header Row: ...) and kept in `~/Library/Application Support/Exodus`. Empty
rows at the end of a whole sheet are left out; a selection is written as selected. A matrix has
no header rows. Code: `sheetexport.rs`, `sheettools.rs`; script `sh1-export-sheet`.

## Structure

The context menu (right-click or Ctrl-click on a header, a row number or a cell) inserts and
deletes rows and columns, sets the designation (X, Y, Z, X Error, Y Error, Label, Disregard) and
clears cells. With a column selected the inspector edits its designation, long name, units and
comments. New columns take the next free letter that no graph still refers to, so a graph whose
column was deleted never reattaches to unrelated data.

Deleting a column a graph plots asks nothing: the message names each graph that lost its data
("Graph2 lost the data of B (Cmd-Z brings it back)"), and undo restores the column with every
value.

## Statistics

For a selected column or range the inspector shows, per column (up to three side by side): N,
missing, mean, SD (sample, N - 1), SE of mean, minimum, maximum, sum, median. Text cells and
missing values are counted apart, never as numbers. Sums are compensated and the variance is
computed in two passes, so large, close values keep their digits. Values show with seven
significant digits; hovering one shows it with every digit. Results are cached until the sheet
changes. The numbers are those of `exodus_stats::describe`; Describe and Compare, the other two
views of the same switch, are in [statistics.md](statistics.md) "In the app".

## Set Column Values

With one column selected, the inspector's "Set Column Values..." button or the same item of the
header's context menu replaces the column's fields with a form: a formula, the first and last
row (empty means the first and the last row of the sheet), Apply and Cancel. Return applies,
Tab moves between the fields, Esc closes. The formula is compiled by `exodus-expr`
(`ColumnFormula`) as you type: a mistake shows under the field and its span is underlined in
it. Apply writes the values through `sheetedit::set_cells`, so it is one undoable command with
the rules of a paste, graphs that plot from the column lay out again, and Cmd-Z restores the
old cells bit for bit.

| In a formula | Means |
| --- | --- |
| `col(A)`, `col("Time")`, `col(2)` | that column in the same row (short name, long name, position) |
| `col(A)[k]` | its row `k` (past the end: missing) |
| `i` | the 1-based row number |
| any missing, NaN or infinite result | stored as missing, shown `--` |

A text cell of a Text & Numeric column reads as missing; a Text column cannot be read or
written. A column may read itself: every row is computed before anything is written.

As in Origin, a column can also be written without `col(...)` (`B-D`, `This/10`, `wcol(2)`,
`cell(3, 2)`; `This` is the column itself), and these functions read whole columns. Missing
values are left out of the statistics.

| Function | Gives |
| --- | --- |
| `mean` (`average`), `sd` (`stddev`, N - 1), `min`, `max`, `median` | one value for every row (`min` and `max` of two or more values work row by row) |
| `total(A)` | the sum of the column |
| `sum(A)` | the running sum, as Origin's `sum` in a column formula |
| `diff(A)` | `A[k+1] - A[k]`; the last row is missing |
| `data(a, b, step)` | a, a + step, ... up to b |
| `interp(x, X, Y)` | the line through the neighbours of x, beyond the ends through the last two points; missing when two points share an x |

### The formula stays with the column

Apply stores the formula with the column in the same undo step, the inspector shows it as
F(x) with its state, and Save writes it into the file
([format/column-formula.md](format/column-formula.md)). An empty formula field removes it and
keeps the values. Where the file cannot take it (a search index, a sheet made in this session,
no formula in the file to copy the layout from) the form says so: the values are saved, the
formula lasts as long as the project is open.

A column **recalculates** when cells it reads change, in the same undo step as the edit, in the
order the formulas read each other. That holds for formulas set here and for formulas of the
file that give exactly the stored values when Exodus evaluates them (within a relative 1e-12).
Every other formula column is "computed by Origin": its values are never changed. A column that
reads itself is computed when applied and not again. A formula that would close a loop is
refused; a loop already in the file is reported and computes nothing. A value typed into a
computed column stays until the cells the formula reads change, and the window says so. A
formula that names a column by position stops recalculating when columns are added or removed.
Not followed: a formula that reads a cell formula of another book that the same edit changes.
Formula steps are in the crash journal ([recovery.md](recovery.md)), with whether the column is
computed, so a restored formula recalculates again (`r2-column-formula-recovery`).
Code: `formula.rs`, `colcalc.rs` (pure, tested), `valuesview.rs`, `colformview.rs`.

### Sort, duplicates, fill, replace and paste over formula columns

A **live** formula column is not moved or written by these: its values are computed again after
the step, in the same undo step, so `col(A)*2` follows its row and `i*10` stays 10, 20, 30. Its
mask moves with the rows. As a sort key its values from before the sort count. Fill, Replace and
Paste leave it out and say "column K is computed from its formula". This differs from typing
into one cell, which is stored until the inputs change. Remove Duplicate Rows does not compare
live columns; they lose as many rows at their end.

A formula column that is **not live** moves with its row only when the formula reads nothing but
that row (no `i`, no other row, no function of a whole column). Otherwise sort and Remove
Duplicate Rows are refused and the column is named. The same holds for a live formula that fills
only some rows while the other rows hold values. Code: `sheetlive.rs`; scripts
`sh9-formulas-sort`, `sh10-formulas-duplicates`.

### Reduce Rows and Transpose

**Reduce Rows** (the column header menu) adds one column per selected column at the end of the
sheet, in one undo step: the mean of every 2, 5, 10 or 100 rows, or every 2nd, 5th, 10th or
100th row. The new column takes the long name, units and designation, and its comment says how
it was made ("Mean of every 5 rows of B"). A mean leaves masked, missing and text cells out;
every nth row keeps the picked rows' masks.

**Transpose into New Book** (header menu and Data menu) makes a book with rows and columns
exchanged. A first column that is X or text names the new columns; the new first column holds
the old names. It is refused before the book is made when the file could not hold the book (an
`.opj` text cell shorter than a column name, a file with datasets that have no window), above
1000 rows, or with masked cells. Like an imported book it is not taken out by Undo; it is in the
crash journal. Code: `sheetreshape.rs`; scripts `sh11-reduce-transpose`, `sh12-transpose`,
`sh13-reduce-recovery`.

### Move columns

**Move Column** (header menu: To First, Left, Right, To Last) is one undo step. Plots, formulas
and links name columns, so they follow. Save writes the column records of the sheet in the new
order, after every other change; no data moves. Refused, with the reason, when something names a
column by its place: a sheet with cell formulas or links, a heatmap over the sheet, a column
formula anywhere in the project that uses `col(2)`, a file with the search index, a sheet whose
records are not all columns. Code: `write/colorder.rs`; script `sh14-move-columns`.

## Speed

A paste is read column by column straight from the pasted text (`sheetedit::Tsv`), on several
threads for a large block, without copying the sheet; a copy writes the rows on several threads.
Measured with `exodus --script` (release, Apple silicon): pasting 1,000,000 x 20 cells (178 MB)
takes 0.33 s and 0.54 GB peak for the whole run (was 2.7 s and 1.6 GB; QA saw 3.4 s and 4.9 GB
with the old binary under its harness), copying 1,000,000 x 20 cells 0.15 s (was 1.9 s). Both are
below a second, so no progress is shown; either applies whole or not at all.

Only the rows and columns on screen are drawn, however long the sheet. Measured with
`EXODUS_UI_ONLY=sheet exodus --ui <file> <dir>` (release build, Apple silicon, 1440 x 900
window) on a sheet of 1,000,000 rows by 20 columns, scrolling a new screenful every frame:
building a frame takes 2.6 ms (p95 2.9 ms), drawing it offscreen at 2x 4 to 5 ms; statistics of
a million-value column take about 35 ms once, then come from the cache.

## Sort, find, mask, fill

| Command | Where | What it does |
|---|---|---|
| Sort Sheet, Sort Column Alone | column header menu | by the selected columns, left to right, ascending or descending; stable; numbers before texts; missing values last in both directions; masks move with their rows (`sheetsort.rs`) |
| Sort Selected Rows | cell and row menu, Data menu | the selected rows, by the column of the cursor |
| Find and Replace in Sheet (Cmd-Alt-F) | Edit menu | a bar over the sheet; ignores case; Find matches the full precision text and the shown text; Replace changes a number only whole (as shown or as a value), never a run of its digits; texts are replaced where they match; a numeric column takes only numbers; Replace All is one undo step (`sheetfind.rs`) |
| Go to Row (Cmd-L) | Edit menu | selects the row and scrolls to it |
| Mask, Unmask | cell, row and header menus, Data menu; a data point's menu on a graph | the selected cells, or the y cells of the selected points (`sheetmask.rs`) |
| Fill Down, Fill Series | cell and row menus, Data menu | repeats the first cell of each column, or counts on by the step between the first two |
| Remove Duplicate Rows | header menu, Data menu | rows equal in every column and mask; the first stays (`sheetfill.rs`) |

Sort and Remove Duplicate Rows are refused, with the reason in the status bar, when something
names rows by number: cell formulas or links in the sheet or reading it, a point label, styles of
single points, or a plot of some of the rows whose values would change. A cell too narrow for its
text shows it whole on hover; an unresolved report link says why it shows no value.

## Sheet changes and fits

A fit made on selected points stores their row numbers (`rows:` in the `Parameters` sheet of its
`FitCurveN` workbook). A sort or Remove Duplicate Rows that would put other values into those
rows of the fit's columns is refused and names the fit, before and after Save. A fit of the whole
plot, or of an x range, follows the values and is not affected. Moving columns keeps their names,
so fits still find them. Columns cannot be renamed yet.

## Comments that say how a column was made

Process and Reduce Rows write a comment such as "Savitzky-Golay, 21 points, order 2, of column B"
or "Mean of every 5 rows of B". The comment records what was done. It is left as written when a
column is later moved.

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
undoable step labelled "Edit B4 (B now Text & Numeric)". Changing the text drops the question.
Clicking elsewhere while a question or refusal is open drops the typed text and says so in the
status bar. Origin's own columns are mostly Text & Numeric already; those take text directly.

Each stored edit is one undoable command. Graphs that plot from the sheet lay out again at once;
a fit whose data changed is marked stale in the status bar.

## Selection

| Gesture | Selects |
| --- | --- |
| click, drag, Shift-click | a cell, a range |
| header click (Shift extends) | whole columns |
| row number click | whole rows (also marks the points in linked graphs) |
| corner, Cmd-A | the whole sheet |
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
| refused | when it would overwrite existing cells outside the selection; the status bar names both sizes and how many cells |

Pasting past the last row grows the sheet; past the last column adds columns (Text & Numeric if
the block holds text there). A paste never turns a numeric column into text and never takes a
locale number: it is refused whole, naming the first such cell, and nothing changes.

## Structure

The context menu (right-click or Ctrl-click on a header, a row number or a cell) inserts and
deletes rows and columns, sets the designation (X, Y, Z, X Error, Y Error, Label, Disregard) and
clears cells. With a column selected the inspector edits its designation, long name, units and
comments. New columns take the next free letter that no graph still refers to, so a graph whose
column was deleted never reattaches to unrelated data.

Deleting a column a graph plots asks nothing: the status bar names each graph that lost its data
("Graph2 lost the data of B (Cmd-Z brings it back)"), and undo restores the column with every
value.

## Statistics

For a selected column or range the inspector shows, per column (up to three side by side): N,
missing, mean, SD (sample, N - 1), SE of mean, minimum, maximum, sum, median. Text cells and
missing values are counted apart, never as numbers. Sums are compensated and the variance is
computed in two passes, so large, close values keep their digits. Values show with seven
significant digits; hovering one shows it with every digit. Results are cached until the sheet
changes.

## Set Column Values

With one column selected, the inspector's "Set Column Values..." button or the same item of the
header's context menu replaces the column's fields with a form: a formula, the first and last
row (empty means the first and the last row of the sheet), Apply and Cancel. Return applies,
Tab moves between the fields, Esc closes. The formula is compiled by `ordinate-expr`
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
written. A column may read itself: every row is computed before anything is written. Nothing
recalculates by itself. The formula last applied to a column is kept in the app for the session
(not in the project file, which has no place for it) and is in the field when the form opens
again. Code: `formula.rs` (pure, tested), `valuesview.rs` (form, keys, drawing).

## Speed

Only the rows and columns on screen are drawn, however long the sheet. Measured with
`ORDINATE_UI_ONLY=sheet ordinate --ui <file> <dir>` (release build, Apple silicon, 1440 x 900
window) on a sheet of 1,000,000 rows by 20 columns, scrolling a new screenful every frame:
building a frame takes 2.6 ms (p95 2.9 ms), drawing it offscreen at 2x 4 to 5 ms; statistics of
a million-value column take about 35 ms once, then come from the cache.

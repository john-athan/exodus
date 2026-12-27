# Masked data points

Origin lets a person mask points: they turn red, stay out of fits and statistics. The mask
belongs to a column, one flag per row, and graphs that plot the column show it (no separate
mask of a graph's data range was found in the corpus: every set flag of every file is in a
dataset's mask block, 6 925 of 6 925). Corpus: 17 of 571 files have masked rows, 2 `.opj` and
15 `.opju`, 97 columns, 6 925 rows; no block of another form.

## The block

`DatasetRec::mask` in `.opj` is the record after the data block. In `.opju` it is the third of the
four raw records after the value blob (`DatasetNode::extras[2]`), token coded; expanded, the
same bytes as in `.opj`. Empty for a column that never had a mask. Otherwise:

| Bytes | Content |
|---|---|
| 0..4 | an address of the writing process: differs from file to file, no meaning |
| 4..8 | `u32` the block's own length, head included |
| 8..44 | zeros in `.opj`; in `.opju` bytes 10, 11 and 40..44 are sometimes set (not understood, kept) |
| 44.. | one byte per row of the header's row count (`u32` at 0x19): 1 masked, 0 not |

Proof: all 181 `.opju` blocks and all 9 `.opj` blocks have length `44 + header rows`, say so in
bytes 4..8, and hold only 0 and 1. The header's row count can exceed the cells the column holds
(a blank column of 20 001 rows): bytes past the cells mark nothing and are dropped. Example:
`21914369__KPFM Data (Figure 6).opj`, Book116 sheet 2 column E has 45 rows, rows 8, 12, 16, 19,
22, 29, 33 (from 1) masked; they are the points of a histogram a person left out of a fit.

## What the reader does

`exodus_opj::mask::read` returns the masked rows, or why the block is not certain: shorter
than 44 bytes, a length field that is not the block's length, fewer rows than the column has,
a byte other than 0 or 1. Then the column's mask is `Mask::unreadable()`, a warning names the
column ("the mask block is not understood (...); masked points, if any, are drawn and fitted
as ordinary points") and the inspector says so for the column.

## What the app does with a mask

| Where | Rule |
|---|---|
| Graph | a masked row (in the x or the y column) is drawn red, as a symbol, only by plots that have symbols; it is left out of lines, bars and boxes like a missing value; Origin's own default is red, no setting that hides masked points was found in the files |
| Worksheet | the cells of masked rows show red text; the inspector says how many rows are masked |
| Statistics | masked cells are left out of every figure and counted in "Masked" |
| Fits | rows masked in the x, y or (with weights) error column are left out; the report says "N points masked, excluded" |
| Row edits | inserting or deleting rows moves the masked rows with their cells, and undo brings them back |

## Saving

`ProjectEdit::set_mask` writes the masked rows of a column; `insert_rows`, `delete_rows` and a
new value set move or grow the block with the column. The head of an existing block is kept, the
length at 4..8 and the row bytes are written: `44 + header rows` bytes, as every block has.
A column that never had a block gets one with zeros at 8..44 (a head seen in both formats) and
the address `0x105deed0` at 0..4: that word differs from file to file, so it has no meaning for
a reader, and every block seen holds a non-zero one. In `.opju` the block is token coded as
Origin codes it: all 181 blocks of the corpus re-encode to their stored bytes. No byte of a
dataset header or column record was found that marks a column as masked. An unedited file is
written back byte for byte, and a block whose rows and mask stay the same is not touched.

Refused: a column whose block is of an unknown form cannot be masked or change its row count,
and the masked cells of a workbook or sheet made in the window are not written yet. Columns in
codec 04 cannot be opened for the edit.

Proof: `crates/opj/tests/mask.rs`. `corpus_masks_set_and_cleared_read_back` (release) masks two
rows of the first and last worksheet of each corpus file, reads them back and unmasks them:
770 columns in 508 files written and read back, 135 refused (texts in a string set), 0 wrong.
No file with a mask written here has been opened in Origin.

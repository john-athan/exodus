# New workbooks and sheets

New graph windows: [new-graphs.md](new-graphs.md).

How `ProjectEdit::add_workbook` and `add_sheet` (`crates/opj/src/write/newwin.rs`) make a window
the file does not hold. Nothing here was opened in Origin; the proof is the read-back and, for
`.opj`, liborigin's layout.

## The rule

A new window is a **copy of a worksheet window of the same file**. Every field the writer
understands is set; every other field is the copy's. When the file holds no worksheet that can be
copied, the edit is refused with the reason. Nothing is made from a built-in template.

A worksheet layer can be copied when it has no axis records (`.opju`), no storage record, the
plain extra record (`01 09 _SEPD 04 02 04` and zeros, 16 bytes) and only the annotations
`_LGS2 SCT __WIPR __WIOTN Update __LayerGridStyle __LayerInfoStorage _SEPD`. A window whose
storage records hold its own name is not copied.

## Fields set

| Where | Field | Value |
|---|---|---|
| window header 0x02 | short name, 25 bytes | the new name (`Book4`; a letter, then letters, digits, `_`, at most 18) |
| window header 0x93 | window id | one above every id (window and layer) in the file |
| 0x73, 0x7B | created, modified | now, as a Julian day number (f64) |
| 0x32 bit 0-1, 0x69 bit 3 | state, hidden | cleared |
| `.opju` label record / `.opj` header from 0xC3 | long name | UTF-8 with NUL / Windows-1252 up to the first NUL |
| layer header 0x12D | sheet index | 0, 1, ... (an added sheet takes the count) |
| layer header 0x101 | layer id | next free id |
| layer header 0x2B, 0x151 (u16) | column count | the new count |
| layer header 0x52 (u32) | rows | 0, then `set_values` grows it |
| `.opj` layer header 0xD2 | sheet name, 32 bytes | the sheet name |
| `.opju` layer name record | sheet name | the sheet name |
| `_LGS2` block 2 | sheet name after `e0 12 <len>` | renamed; block 1 holds its size as u16 at 5; the block is rewritten as a literal-only LZ4 record (`81 d c`) |
| another annotation | the sheet name as `<len> name` | only a name of the same length (`Sheet1` to `Sheet2`), where it stands once; else refused |
| curve header 0x04, 0x11, 0x12 | dataset id, designation, short name | as `add_column` |
| dataset header 0x58 | dataset name | `Book4_A`, `Book4_A@2` for the second sheet |

Dataset ids follow the file's datasets (`n_datasets + k`); the writer's existing column machinery
writes the data and labels.

## Window ids and the tree

Ids are positions: windows in file order (`id = index + 1`), then notes. A new window goes after
the last window, so each note's id moves up by one (the reader's numbering; the tree's note
entries index notes, not windows, and need no change). The tree gets one entry
(`u32 kind 0`, `u32 window index`) at the end of its folder's entries:

* `.opj`: a `LeafRec` pushed on the folder's `files`.
* `.opju`: the entry count (`2n`) is rewritten and `00 token 00` inserted after the last entry
  (`FolderNode::leaf_count`, `leaves_end`). The thumbnail table, the end trailer and the
  PrvwOPJU field after the tree move by the shift the byte offsets give.

Books of datasets with no window are numbered by the reader after the windows and notes, so a
new window moves them up by one as well; the file stores none of these numbers. Their datasets
are not touched, a new window may not take one of their names, and the writer renumbers its
columns for them, so the same edit can go on. Test `a_workbook_beside_books_without_a_window`:
16 `.opj` and 64 `.opju` files of the corpus, everything but the new window equal on read-back.

A layer's extra record that holds entries of its own sheet (`01 <n> <name> ...`: import
settings, sparklines, a digitized picture) is not copied: the new sheet gets the plain record.

In `.opj` the annotation `__LayerGridStyle` names the sheet once, as an MFC string (length
byte, then the name) after `b0 04 00 00` and before `08 00 00 00`, and its first block holds the
size of the second as u32 at 5. Where both hold, a name of any length is put in and the size
rewritten (seen with names of 6 to 32 bytes). Origin has not opened such a sheet.

Refused: a file with the search index (see saving.md), a window with a deleted column in the same edit, a
folder named twice on the path, and the last folder of an `.opju` whose entries run into the
thumbnail table (the walker's end of entries is then one byte past the table).

## Matrix windows

`ProjectEdit::add_matrix` (`crates/opj/src/write/newmatrix.rs`) copies a matrix window of the
same file in the same way. The values are stored as doubles, the only type the corpus matrices
with numbers use (41 matrix datasets; the four image matrices hold one integer zero).

A window can be copied when its first sheet has one data record and only the annotations
`_LGS2 __WIOTN __LayerGridStyle __LayerInfoStorage X1 X2 Y1 Y2 IMAGE1 MASK1`, its values are
doubles that the file holds, its window header has room for the comment (0xC3; two files of the
corpus have 131 bytes), and no record names the window. To hold an XY mapping other than
columns and rows 1..=n it needs all four of `X1 X2 Y1 Y2`.

| Where | Field | Value |
|---|---|---|
| window header and label | name, comment (long name), id, dates | as for a workbook |
| layer header 0x2B, 0x151 (u16) | columns | 0x151 only where the copy repeats the count there |
| layer header 0x52 (u16) | rows | |
| layer header 0x101 | layer id | where the header is long enough |
| sheet name | as for a workbook | |
| `X1 X2 Y1 Y2` text | positions of the first and last column and row | the shortest text that reads back bit for bit |
| curve header 0x04 (u16) | dataset number | |
| curve header 0x0B (u32) | number of values | |
| dataset header 0x58 | `Name`, `Name@2`, ... | |
| dataset header 0x19, 0x1D, 0x21 (u32) | count, 0, count | |
| dataset header 0x35, 0x39 (u32) | index of the first smallest and first largest value | seen to be so in the matrices of `23399263`, `22643708`, `4012308` and `18378642`; some files leave 0 |

Left out: `IMAGE1` (the image view), `MASK1` and the dataset's mask, the curve record's data
(in some files a picture of the old values), the sheet's own settings, the window's tail.

Corpus, 14 files with a matrix: 10 take a new matrix (7 of them with an XY mapping of its own),
4 are refused (two image matrices without numbers, two older files without room for the
comment), none reads back differently (`crates/opj/tests/new_matrices.rs`, which also renames
and deletes the new window). Deleting is refused in `labplot__origin8_test_tree_import.opj`,
which holds books without a window. Origin has not opened such a file.

## Proof

`crates/opj/tests/new_windows.rs`: 40 to 60 corpus files; a two-sheet workbook with numeric, text
and mixed columns, long names, units and comments, in the root and in the first folder; a sheet
added to the first workbook; each written, read back and compared to the model, and every old
window still named alike. `verify` compares the record trees too. The app script
`n1-new-workbook-saved`.

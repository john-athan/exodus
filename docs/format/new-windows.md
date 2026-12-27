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

## Proof

`crates/opj/tests/new_windows.rs`: 40 to 60 corpus files; a two-sheet workbook with numeric, text
and mixed columns, long names, units and comments, in the root and in the first folder; a sheet
added to the first workbook; each written, read back and compared to the model, and every old
window still named alike. `verify` compares the record trees too. The app script
`n1-new-workbook-saved`.

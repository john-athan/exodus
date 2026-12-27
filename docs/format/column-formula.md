# Column formulas (Set Column Values, F(x))

A column's formula is an **object of its worksheet layer**, the same kind of record as a text
object or a button. It is not part of the column's header or label record: in the 1 085 sheet
layers checked that mix formula and plain columns, the column headers differ only in id and
name. Both formats store it the same way (`opj/src/colformula.rs`).

| Field | Where |
|---|---|
| Object type | header bytes 2 and 3 are `06 00`. Other objects named like columns (dialog controls, `5f` or `23 5f` there) are not formulas |
| Column | the column's short name, NUL ended, header offset `0x46`, 41 bytes |
| Text length | `u32` at header `0x23`: the length of the text block (all 4 706 objects) |
| Text | NUL ended, in a block of at least 20 bytes (bytes after the NUL are ignored). `.opj`: Windows code page, block 1. `.opju`: UTF-8, block 1 (a token record, 3 264 objects) or, with block 1 empty, block 2 (a classic record, 1 118 objects) |

Header bytes `0x13..0x22` are two doubles that vary from object to object (a place on the
page); the rest of a header is the same across a file's formula objects.

## The text

`<formula>`, then optionally `;\r\n#` and the Before Formula Script, then optionally
`;\r\n#$[first:last]`, the rows the formula fills (from 1; a last row of 0 means to the end).
A single space is a cleared formula. Examples:

| Stored | File |
|---|---|
| `col(e)*col(a)` | `18039167__all_data_3.opj` `Book8` |
| `Col(I)/113` | `16936200__selectivity.opj` |
| `log(col(b))`, `col(a)-1.23` | `18861732__Tafel slope on Ni felt.opj` |
| `100*This*463.96*54.75/851.59` | `19151575__Fig4.opju` (text in block 2) |
| `Round((A/numberValue(B[D1]$)),5)` | `22828403__Solubility Data.opju` |

## Recalculate mode

Not identified. No column header flag, object or string was found that separates columns set to
recalculate from others. The `<CSETVALUE>` XML in `20426478__Fig12-16.opju` is the dialog's
remembered settings, not a per column setting. So Exodus does not read a mode: it decides from
the values whether it computes a column (`docs/worksheet.md`).

## Writing

`ProjectEdit::set_column_formula`:

* An object that exists keeps its record framing. Its text record and the length at `0x23` are
  replaced; the block keeps its size while the text fits. Clearing writes a single space.
* A column without one gets a copy of a formula object without a script (of the same sheet, else
  the first of the file), with the name, length and text replaced, after the sheet's last
  object. A file that holds no formula object to copy is refused: its layout is not guessed.
* Deleting a column drops its object, so a later column of the same name does not inherit it.
* Refused: files that end with the search index (as label edits are), sheets of workbooks made
  in the same edit, a name that does not fit 40 bytes, a text the `.opj` code page cannot hold.

## Measured on the corpus

`cargo test --release -p exodus-opj --test column_formula` (2026-12-27): 165 files hold 4 646
formulas on worksheet columns. In 154 of them, 4 425 formulas were replaced, 154 cleared and
130 added, and each file read back as intended with the same warnings. Not written: 78
attempts in files with the search index, and columns of books without a worksheet window.
Whether Origin opens the written files is not verified (no Origin here).

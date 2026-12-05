# Saving: what the writer guarantees

`ordinate_opj::ProjectEdit` saves edits back to `.opj` and `.opju`. There is no Origin to test
against, so every guarantee below is a property the code checks and a test proves. The format
rules it relies on are in `docs/format/opju.md`, section "Writing".

## The edits

| Edit | API |
|---|---|
| A column's values: numbers, texts, mixed, the missing value kept exact | `set_values` |
| Rows of a sheet: grow, shrink, insert, delete | `set_values`, `set_rows`, `insert_rows`, `delete_rows` |
| Designation, long name, units, comments | `set_designation`, `set_label` |
| Add a column at the end of a sheet | `add_column` |
| Delete a column | `delete_column` (the file's last dataset only) |

## The guarantees

1. **Nothing is re-serialized.** The writer keeps the bytes it read and replaces only the records
   an edit touches: the dataset header, data record and value blob of a changed column, its
   column record and label, the sheet's layer header. Every other byte is copied, unknown records
   included. In a changed column, a cell the edit leaves as it was keeps its stored form (an empty
   cell stays empty, a formula stays a formula).
2. **No edit, no change.** A file opened and written without an edit is the same bytes: 262 of
   262 corpus files (124 `.opj`, 138 `.opju`).
3. **Every offset and checksum is rewritten.** `.opju`: the `PrvwOPJU` table offset, every
   thumbnail table entry, the search index offset, and each data record's blob length and
   checksum. A structure whose checksum cannot be computed is not written.
4. **Checked before it is written.** `to_bytes` reads its own output back and refuses it unless
   every record equals the original or the edited one, the tables after the project tree point
   at the same thumbnails, the project the reader returns equals the edited project (cell for
   cell in the edited columns, unchanged everywhere else), and the warnings are the same.
5. **The original is never truncated.** `save` writes to a new file in the target's folder,
   flushes it to disk, reads it back, checks it again (4) and only then renames it over the
   target in one step. On any failure the temporary file is removed and the target is as it
   was.
6. **What it cannot do right, it refuses**, with the reason, before anything is written:

| Refused | Why |
|---|---|
| Columns whose texts are in a string set (codec 04), complex or integer layouts | the encoding is not known well enough |
| Changing, moving or removing a cell formula or link; inserting or deleting rows in a sheet with one | Origin recomputes them from row references |
| Text edits (labels, text cells, new columns) in a file with the search index | the index lists names and labels; how Origin rebuilds it is not known |
| Deleting any dataset but the file's last, or one a graph plots | every dataset id after it would move |
| Labels over 127 bytes, or with a NUL, `@${`, or a line break outside comments | this crate's reader could not read them back |
| Text the `.opj` code page (Windows-1252) or cell size cannot hold | it would come back changed |
| Labels, designation and row edits on a column without a worksheet window | there is no column record; only its values exist |
| More than 2^22 rows | the reader reads no more |

## The proofs

| Proof | Result | Where |
|---|---|---|
| a. No edit, same bytes | 262 of 262 files | `tests/write.rs` `every_corpus_file_writes_back_unchanged` |
| b. Edits read back as edited, every other column and warning unchanged | 12 edits on the first and last column of every corpus file (522 columns): 4 434 written and read back as edited, 1 830 refused with a reason, 0 wrong; counts below | `corpus_edits_read_back_as_edited` (checked by the test itself, not only by guarantee 4) |
| c. Encoders give Origin's bytes | 31 265 of 31 267 value blobs byte for byte, 2 with the same cells; 31 473 of 31 474 checksums; all 71 741 header token records | `encoders_reproduce_origin_bytes` |
| d. liborigin reads our `.opj` | 105 edited `.opj` files (cell changed, two rows added, long name and units, a new column): liborigin reads all 105; 98 read the same as ours, the 7 others differ exactly as their originals do | `examples/write_edits.rs`, then `tools/oracle.sh` with `ORDINATE_CORPUS` set to its output |
| e. Crafted cases | empty column, all missing, 10^6 rows, UTF-8 text and labels, a column added at the end of a sheet and deleted again (original bytes), the file's last column, rows inserted and deleted, string-set columns refused, `save` | the other tests in `tests/write.rs` |

Corpus tests run under `tools/re/memcap.sh 4096`. Proof b covers every corpus file in a release
build (`cargo test --release -p ordinate-opj --test write`) and every eighth file in a debug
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

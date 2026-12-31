# The .opju format: what is known

No public reader parses `.opju`. liborigin accepts the header line and then fails;
every other tool found (convert-opju, originpro) drives an installed Origin.
Everything here was read from the corpus (`tools/re/`), and each claim names the
file it was seen in.

## Layout

```
'CPYUA <version> <build>\n'          no '#' and no 'W64' as in .opj; version written in the writer's locale: '4.3268' or '4,3268'
<u8 N> <N bytes preamble> '\n'       preamble holds the project description string (NUL-terminated)
'PrvwOPJU' <u64 LE offset T>         T is the absolute file offset of the thumbnail table;
                                     0 when there is none (see below)
  <an .opj-style record stream, see below; it ends 2 bytes (00 00) before T>
<thumbnail table at T>               u64 n, u32 0, u32 16 n, then n pairs (u64 offset, u64 length)
<raw record>                         the storage tree with <OriginStorage> XML: analysis
                                     operations with their input and output ranges
[search index section]               11 files only, see "Writing"
```

## The record stream inside PrvwOPJU

It opens like `.opj`: `<u32 N> '\n'`, the global header of N bytes (123, 132 or 146), the
`<u32 0> '\n'` end mark. After that comes the whole `.opj` record tree (datasets, windows with
layers, annotations and curves, parameters, notes, project tree), with other framings. The
walker is `crates/opj/src/opju_tree.rs`; `tools/re/grammar.py` is the same grammar in Python
(it has no blob decoder, so it stops at the first blob without a length).

**Framings.** The first byte tells which, except in slots that only ever hold raw records:

| Bytes | Record |
|---|---|
| `<u32 n> '\n' [<n bytes> '\n']` | classic, as in `.opj`; `00 00 00 00 0a` is the empty one |
| `80 <varint n> <n token bytes>` | token coded (below) |
| `81 <varint d> <varint c> <c bytes>` | an LZ4 block of `d` bytes; stored as is when `c == d` |
| `<varint n> <n bytes> '\n'` | raw |
| `00` | empty |

**Tokens.** `0x00..=0x7F`: that many literal bytes follow. `0x80..=0xBF`: `(b & 0x3F) + 3` zero
bytes. `0xC0..=0xFF`: `(b & 0x3F) + 3` copies of the next byte. Proof: the folder property
`01 47 c0 11 01 01 9c` expands to `G 11 11 11 01` and 31 zeros, the 36 bytes the `.opj` record
holds; window headers start `c1 ff` (four `ff`). The earlier reading (`0x80 | k` is `k + 3` zeros
followed by one count) only held for column headers, and only while the span length fit one
byte; `framing.rs` reads the true rule since 2026-12-05 (`80 <varint LL>`, zero runs of at most
66 in the encoder).

**Raw slots.** A raw record whose length is 128k or 128k + 1 starts with `80` or `81` too
(`80 54` is a raw record of 10 752 bytes, the window tail of `10056580__..._truncated_and_fit`).
Slots that only hold raw records are read as raw: window storage, extra and tail, layer storage
and extra, curve storage, data and extra, annotation storage and block 3, note contents,
dataset extras. The window, layer and curve slots among them do not try the classic
framing either: no corpus file has a classic record there, and a raw record of three bytes
(`03 02 41 00 0a`, the column label `A`) reads as a classic head whenever a `0a` happens to
stand where its first four bytes point (`20425941__Ultrafastrdynamics_Bi2212.opju` at
2008480, once an edit had moved a byte). In any other slot a token or LZ4 reading that fails is retried as raw
(`20767290__Origin_dataset_TbAl2Ge2.opju`).

**Names.** `<varint n> <n bytes> '\n'`, the newline also when `n` is 0 (`00 0a`, a graph
layer); a lone `00` without the newline is an absent name (a window label). Names are UTF-8:
`2θ` is `32 ce b8` in `23931668__Scherrer_Analysis_Default_Template.opju`.

**Lists** end with `00` and the classic end mark: `00 00 00 00 00 0a`.

```
datasets until list end, then 00
  dataset:  T header (the .opj column header, 147 bytes or more)
            data: R24 trailer (u64 24, u64 blob length, u64 checksum of the blob) or 00
            the value blob
            4 raw records (attribute trees: SYSTEM, FitCurve, _MSER_STRINGS_PSET, ...; or 00)
windows until list end
  window:   T header (195 or 199 bytes; name at 2, 25 bytes)
            label (name slot): "long name\r\ncomments"
            raw storage, raw extra
            layers until list end
            raw tail: a 24-byte head and a PNG thumbnail of the window
  layer:    T header (worksheet 385 or 409 bytes, graph 361)
            sheet name (name slot; 00 0a in graph layers)
            raw storage, raw extra
            annotations until list end, curves until list end
            4 lists: axis breaks, x, y, z axis parameters, any framing
            one record, any framing (00)
  annotation: T header, raw storage, block 1 (any), block 2 (any), raw block 3,
            then 2 raw records, 3 when block 1 is empty
  curve:    T header (519 bytes in worksheets: dataset id u16 at 4, designation at 0x11,
            name at 0x12), raw storage, raw data, raw extra
            worksheet data: <varint n> "long name\r\nunits\r\ncomments\0"
00, parameters: lines "name\n<f64>\n", then 00 0a and the classic end mark
00, notes until list end
  note:     T header (88 or 104 bytes), name, raw contents, raw extra
00, <u32> 0a, a T16 record, then the root folder
  folder:   header (T32), 00, name (classic), varint 2p and p properties of 2 records,
            varint 2e and e entries [00, T8 (u32 kind, u32 index; kind 0x100000 = note), 00],
            varint 2f and f subfolders
```

How each rule is proven:

| Rule | Proof |
|---|---|
| The grammar | it walks all 138 public corpus files from the global header to the end of the project tree: 32 992 datasets, 2 409 windows, 4 242 layers, 38 749 curves, 154 notes |
| Annotation tail 2 or 3 | of 20 895 annotations in the first 112 files walked, 470 have 3 records after block 3, and those 470 are exactly the ones whose block 1 is empty |
| Blob without a length | trailer missing (`00`) or length `22 22 ... 22`: the blob ends where its layout ends (`blob::decode`); when that fails, at the place from which its 4 records land on the nearest next dataset header, column record or list end (`17853876__Figure_4_IOP_origin_flie.opju`, 4 such blobs in a row) |
| Leaf end mark | written `00` or `00 00 00 00 0a` (`11234499__Figure_3_ALL_Parameters.opju.opju`) |
| `PrvwOPJU` field 0 | no thumbnail table and no PNG anywhere in the file; the record stream runs from the global header to the storage records at the end. Five files, all `CPYUA 4.3268 195` (`23336664__data.opju`, `22284074__Raw data_Figure 1_Panel d_Left_Origin File.opju` and three more of 22284074 and 22284598); they read and edit like the others, and the writer leaves the field at 0 |
| Column records found in one pass | `opju.rs` looks for column records at every `80` byte. Each claims a token span; reading every span in turn cost the length it claims (megabytes in compressed values), 25 s for `19914117__dataset1.opju`. Now O(1) checks (`span_at`: the span ends in a zero-run token byte, then `00 05` or a 24-byte trailer whose blob fits and ends `ce fa`) and one sweep over the block decide every span: token chains that meet are merged (union-find), so each byte is visited once. Same model, warnings, placements and thumbnails in 570 of 575 corpus files (hash of each, before and after; the 5 others are the files above, refused before); 0.085 s for that file, 3.2 s for the whole corpus instead of 35.5 s |
| LZ4 | block 2 of large text annotations; `10715905__FigureS6` stores one with `c == d` |
| Window label, sheet name, column label | the project of `13959907__NF_GapRadDam_Data.opju` (workbooks `Rhcontlattic1` "Fig3a", graphs, 7 CIF notes) and the Scherrer template (units `\f:m(°)`) |

Not read: the global header past the version, the 16-byte tree head and count, the
storage and extra records (attribute trees and `<OriginStorage>` XML; only the string sets
below are read), the window thumbnail, and 58 to 76 bytes after the project tree in every
file (kept, a warning names the offset).

**Columns found without the walk.** `crates/opj/src/opju.rs` also finds column records by
validating candidates (a token span, a trailer `u64 24`, `'\n'`, a blob that ends in `ce fa`),
as before the grammar was known: 32 766 records (180 more than with the old rule, whose
one-byte span length missed spans of 128 token bytes or more). The walk uses them to resync after a blob
without a length.

## Embedded images

Every window ends in a raw tail record: a 24-byte head and then one PNG (200 px wide), Origin's own thumbnail of the window (workbooks and graphs alike). The PNG is
exactly `signature .. IEND` (chunk lengths walked, none past the file end), and the tail
record that holds it is the one the grammar walk assigns to that window header, so the
image to window association is structural, not guessed. `exodus_opj::read_thumbnails`
(`crates/opj/src/opju_thumbs.rs`) takes them from the Rust walk, which also reads the files
the Python grammar stops on (a raw record of 128k bytes, the raw retry); bounds: the PNG ends
inside its record, every chunk length is checked against the bytes left, at most 10 000
images. `cargo run --release -p exodus-opj --example thumbs <file> <outdir>` writes
`<NNN>_<window>.png` (the same names `tools/re/thumbs.py` wrote: identical files for
`13959907__NF_GapRadDam_Data.opju`); `tools/re/compare.sh <file> <outdir>` puts them next to our
`--png` render (`side/<window>.png`, Origin left, ours right). Proof:
`13959907__NF_GapRadDam_Data.opju` has 97 windows and 97 PNGs, each inside its own window
tail; `Fig6b_Rh_Rh3d` shows the `(b) [Rh(COD)Cl]2 / Rh 3d` graph that window holds.

## As a project

`exodus_opj::read_project` reads `.opju` (first line `CPYUA`) through
`crates/opj/src/opju_project.rs`: the walk becomes the `.opj` record types and the `.opj`
decoder reads them with the UTF-8 code page, so workbooks, matrices, graphs (`graph.rs`),
notes and folders come out the same way. What is bridged: the label goes where `.opj` keeps
it (window header 0xC3, layer header 0xD2), its comments line is dropped; a curve's label
block loses its length varint; column values are decoded from the blob and put in place by
column reference; a matrix gets its values as doubles. Two things the `.opj` decoder refuses
are made readable, each with a warning: a column whose dataset is named for another book
(`data6pwaveBB_A` in book `data6pwaveA`, three times in `17713921__Master_Origin_data.opju`)
reads under the book's name; a matrix whose values do not decode keeps its window with empty
sheets (1 left: `MBook1` of `20995634__Fig2.opju`, value size 4, a layout not seen twice).
Columns are filled by the window that holds the column record (dataset index to window), so
two windows of one name each get their own values. A matrix finds its data by window name
only; when another window has its name, the matrix is left empty with a warning rather than
given the other window's data.
A matrix whose data block holds fewer values than its layer's rows times columns is shown
empty with a warning, in `.opj` too (`17879999__TiO2 DHQ 457nm_final.opj`: three matrices of
643 x 642 whose block is one zero int32).
8 of the 9 corpus matrices decode since their blobs are read as "numbers without items"
(below): `22643708__AlGaAs_data.opju` `MBook31` is 190 x 523 smooth simulated values with
maximum exactly 1, `4012308__data.opju` `Fig4bmatrix` 507 x 31 values of 5 digits.

Public corpus: all 138 files open, with 454 folders, 1 759 workbooks, 3 420 sheets,
32 955 columns, 9 matrices (8 with values), 1 106 graphs (1 507 layers, 6 802 plots) and 16 notes (the
other 138 note records are the Results Log, which is not a window). 337 windows are not in the
project tree (`Table1` in `11181663__LocakThickness.opju`); they go to the root folder.

## Folder header: which folder was current, not which were open

The header of each project-tree folder (T32 in `.opju`, 32 bytes in `.opj` too) holds: byte 0
a flag set (`0x04` on 245 of 1 471 folders, `0x30`, `0x34`, `0x38` on four more; meaning not
decoded), byte 2 the flag **current folder**, bytes 16 to 31 two doubles (dates). Checked on
all 535 `.opj` and `.opju` files of the corpus that have a tree (1 471 folders, read with
`exodus_opj::read_records`):

| Finding | Evidence |
|---|---|
| Byte 2 is `01` in exactly one folder of every file | 535 of 535 files, 535 folders; the root in 20 of them (`11234499__Figure_3_ALL_Parameters.opju.opju`), a leaf three deep in `13959907__NF_GapRadDam_Data.opju` (`/Figure3/Rh_gaps_lebail_3s`) while its parents are `00` |
| It is not "expanded" | the ancestors of the current folder do not carry it, and it sits on leaf folders that have nothing to expand |
| No other bit follows the ancestors of the current folder or the folders that have subfolders | byte 0 `0x04` on 4 of 447 folders that are ancestors, on 16 of 94 with subfolders |
| The folder properties hold no tree state either | the records are `FolderLastUsed` (an `<OriginStorage/>` blob, empty in most files), `__COMMENTS` and an `<OriginStorage/>` blob |

So the files do not say which folders were open in Project Explorer. Exodus collapses every
folder when a project opens, except the ancestors of the folder on screen (`folders.md`). The
current-folder byte is read (`ProjectFile::current_folder`), and the project opens there.

## Window placement

`exodus_opj::read_placements(bytes)` (`crates/opj/src/opju_placement.rs`) gives, for every
window and note of an `.opj` or `.opju`, its rectangle, state, hidden flag, title mode, dates
and folder path. The window header fields are those of `.opj` (liborigin,
`getWindowProperties`), checked on the corpus:

| Field | Where | Proof |
|---|---|---|
| Rectangle | four `i16` at 0x1B: left, top, right, bottom, pixels of the MDI client area | `10056580__..._truncated_and_fit`: 16 workbooks in two columns (left 37 to 62 and 906 to 1121), each about 800 wide and 650 to 715 high; negative tops for windows scrolled above the area |
| State | low bits of 0x32: `01` minimized, else `02` maximized; the rest is the window type (`50` workbook, `54` and `56` matrix, `10` graph, `18` layout) | .opju: 1 664 normal, 375 minimized, 370 maximized; .opj: 615, 163, 130 |
| Hidden, title | 0x69: `08` hidden; `01` label, `02` name, neither both | 327 of the 337 windows the project tree does not list are hidden (`Table1` in `11181663__LocakThickness`, a fit report table); 143 hidden windows are listed |
| Created, modified | `f64` Julian days at 0x73 and 0x7B | all 2 409 .opju and 908 .opj windows: plausible dates, created never after modified (2023-07-07 in `10056580__...`) |
| Note rectangle and dates | a note header has its own layout: four `i32` at 0, dates at 0x20 and 0x28 | the CIF notes of `13959907__NF_GapRadDam_Data` sit at left 72, 96, 120, 168, 273, 275, each about 240 x 200; 140 of 154 .opju notes carry dates |

What Windows stores for a minimized or maximized window is the rectangle it returns to, not
the icon or the full area: the maximized `Graph2` of `10056580__...` keeps 144, 144, 1160,
842. The MDI area's own size is not located (0x23 and 0x25 hold 1920 x 1080 in workbooks, the
page size in graphs). Note state and hidden flag are not located.

**The order of the window list is the window stack**, back to front, so the last window of the
current folder is the one that had the focus. Two facts show it:

- The list is not in creation order. In `19114867__Urbach.opju` `Book1` was created first and
  `TemperaturePL` before most graphs, and both stand near the end, among windows made on a later
  day. A new window opens on top, which is why untouched windows do stand in creation order.
- Only the active window of an MDI area can be maximized. Over the corpus, 244 folders show a
  maximized window beside others, and it is the last one listed in all 244 (choosing at random
  would find about 67). The latest modification date is a poor guide: it found 25 of 69 in a
  sample. The test `file_order_is_the_window_stack_over_the_corpus` checks every file.

Notes are a list of their own, so their place among the windows is not known.

## Column values

The value blob after a column header (implemented in `crates/opj/src/blob.rs`):

```
05 <varint rows>                         codec 05; rows equal the header's
<items until the rows are covered>
ce fa                                    right after the last item, nothing between
```

| Item | Cells |
|---|---|
| `ff ff <varint count> <u8 kind> <runs>` | a segment of `count` cells; kind 0 numbers, kind 1 text, kind 3 dates (numbers as in kind 0: Origin's day numbers; the writer keeps kind 3 for a column read so, `encode::items_blob_as`) |
| `00 00 <value code>` | one number |
| `01 00 <varint len> <bytes>` | one text |

A run is `<varint x>`. Odd `x` stores `(x + 1) / 2` cells one after another, even `x` stores
one cell that repeats `x / 2` times. In kind 0, several stored cells are `<u8 level>` and an
FPC stream; every other number (a run of one, a repeat, a single item) is a value code. In
kind 1 every text is `<varint len> <bytes>`, and an empty text is an empty cell.

A value code is one byte:

| Code | Value |
|---|---|
| `9n + 8`, n = 1..8 (`11 1a 23 2c 35 3e 47 50`) | the top `n` bytes of the double follow; the low bytes are zero |
| `64` | `+0.0` |
| `65` | the missing value `-1.23456789e-300` |

Example, `11043571__Figure_3.opju` column `Book1_C` (290 rows, a 12-bit detector):

```
05 a2 02  ff ff a2 02 00            rows 290, one kind 0 segment of 290
9d 01 0c <FPC>                      x 157: 79 values, level 12
0c 23 fe af 40                      x 12: 6 times 4095.0 (3 bytes 40 af fe)
ef 01 0c <FPC>                      x 239: 120 values
08 23 fe af 40                      x 8: 4 times 4095.0
a1 01 0c <FPC>                      x 161: 81 values
ce fa
```

**FPC** (Burtscher and Ratanaworabhan, "FPC: A High-Speed Compressor for Double-Precision
Floating-Point Data", IEEE Transactions on Computers 58(1), 2009). Per value a 4-bit code: bit
3 picks the predictor (0 FCM, 1 DFCM), bits 0 to 2 the number of stored residual bytes (0, 1,
2, 3, 5, 6, 7, 8). Two codes per byte, the first value in the low nibble, then the residual
bytes of both, little-endian. Residual = value XOR prediction. Hashes as in the paper:
`fhash = ((fhash << 6) ^ (val >> 48)) & mask`, `dhash = ((dhash << 2) ^ (stride >> 40)) & mask`,
table size `2^level`; level 12 in every file. Decoder: `tools/re/fpc.py`.

How each rule is proven (`tools/re/layout.py`, `tools/re/truth.py`, over a dump written by
`tools/re/dump_columns.rs`; the corpus tests in `crates/opj/tests/opju.rs` check each one on
the file named):

| Rule | Proof |
|---|---|
| FPC | `15485514__Abs_Spectrum_of_LAB_...opju` `Book1_A`: the wavelengths 190 to 1100 nm, 911 values |
| Items, runs, end marker | the items cover every codec 05 blob of the public corpus (30 983) exactly: `ce fa` follows the last item, and where a trailer announces the length, the blob ends there; one wrong length would shift every later byte |
| A run of one is a value code, two or more FPC | all 30 runs of one start with a value code, all 94 889 longer stored runs with level `0c` |
| Value code `9n + 8` | 9 363 repeat runs carry the same 64 bits as the FPC value just before them (Origin often leaves the run's first cell in the FPC piece); 6 444 single items of 4 or more bytes have their exact bits in an FPC cell of the same file, e.g. Tm 70.0302925682178 in `10056580__Gtf2b_..._truncated_and_fit.opju` `Book4A_F@4` row 2 and `Book4A_E@3` row 52 |
| `64` is `+0.0` | 893 runs follow an FPC `+0.0`, none an FPC missing value; rounded XPS intensities fall 0.1, 0.1, then `64` (`12706180__Data_Access_-_Stability_Paper.opju` `XPS24hours1_I`) |
| `65` is the missing value | 70 runs follow an FPC missing value, 14 an FPC `+0.0`; the code fills columns whose header (u32 at `0x21`, the used rows) says 0 (`13879849__UV-Vis.opju` `Book1_C`), and the missing value's 8 bytes never appear behind code `50`, the most common code |
| Kind 1 text | the 11 link strings of a fit report column, `cell://Notes.Description` ... `cell://Notes.DataFilter`, then 14 empty cells (`10056580__..._truncated_and_fit.opju` `Book1_C@2`) |

The model gets `Numeric` when no cell is a non-empty text (an empty text is
`model::MISSING`, as in `.opj`), `Text` when no cell is a number, and `Mixed` otherwise. Texts
are UTF-8 like every other `.opju` string; a text that is not UTF-8 is a skip. Proof: `500 °C`
is `35 30 30 20 c2 b0 43` (`24147135__OB_data_for_Li_and_Mg_salts.opju` `Book1_B`), the codec
04 string set of `24455445__Figure_3d_3rd_layer_retention.opju` `Book5_B` holds `오전 1:06:00`
(a Korean time stamp, `ec 98 a4 ec a0 84`), and all 22 texts the ASCII-only rule refused
decode as UTF-8.

**Columns without items.** The items above are the layout of a "text and numeric" column: bit
`0x100` of the data type (u16 at `0x16` of the dataset header, the bit liborigin reads the
same way in `.opj`). Every item blob of the corpus has it, and no blob without it reads as
items. Without it the header names one of these layouts (`blob::Layout::of_header`):

| Data type, value size (at `0x3D`) | Blob | Seen in |
|---|---|---|
| bit `0x80` set (`0x60b1`, `0x20b1`, `0x60a4`, `0x60a5`) | `05 01` and a formula, or `_virtual_series`: a function, values computed by Origin, a skip that says so; or a virtual matrix, see "Heatmaps of worksheet cells" | `20767290__Origin_dataset_TbAl2Ge2.opju` `F1` (`0.08593*x-0.26664`), `21819240__Raman_data.opju` `VM1` |
| size 8 (`0x6001`, `0x5001`, `0x0401`, `0x0001`) | `05 <rows>`, then the runs of one kind 0 segment over all rows (odd `x` stored, even `x` repeated, as above); no `ce fa` | `10715905__Fig2b.opju` `Book1_B.Y2`: `05 32 09 0c <FPC 5 values> 5a 65`, 5 values and 45 missing; 8 matrices |
| size 16 (`0x0601`) | the same runs, two doubles per cell (complex): read for the length, a skip | `17853876__Figure_6_Keratinization_origin_file.opju` `CS_1`: `07 0c` and FPC of 8 doubles for 4 cells, then `de 44 65 64`, 4 399 repeats of (missing, `+0.0`) |
| size above 16 (`0x5021`, `0x6021`; 50 or 28) | `05 <rows>`, then every row `<varint len> <bytes>`; no `ce fa` | `15300633__Carbon_Trends_Paper_Data.opju` `Book1_A@3`: `06 YP-80F` 6 times, `00`, `09 AWC 2-700` ... 34 rows |
| text type (`0x6021`) of size 2 | not proven: read as the size above 16 it gives 94 texts but ends one byte (`02`) before the next record; the column is left out with a warning, the file reads | `18760052__thesis.opju` `Book1_B` (rich text labels); its other nine `0x6021` columns are size 50 or 102 and decode |

Each layout ends exactly where the next raw records land on the next dataset header: the walk
measured these blobs by that landing before (`blob_len`), and the layouts give the same ends.
In the project the 154 "unknown segment" skips of the public corpus all decode; 30 functions
and virtual matrices and 45 complex columns (all in loose `CS_` workbooks) are named as such.

A codec 04 blob without a length used to be measured by that landing too, which could take the
next records into the blob and lose the string set (`24455445__Figure_3d_3rd_layer_retention.opju`
`Book5_B`, 1 725 bytes instead of 1 703); `blob::blob_len` now reads its indices without the
set. With that, all 41 codec 04 blobs "with no string set" find theirs.

Validation scan result (138 files, 32 766 column records, codec 05 only): 31 157 columns decode,
19 958 numeric and 11 199 text (51.9 million cells); the canonical encoder reproduces 32 585 of
the 32 766 stored heads. Left out, with the reason:

| Count | Reason | Seen in |
|---|---|---|
| 1 608 | codec byte `04` (the project path decodes them, below) | `20425941__MDC_fits_set2.opju`, `10056580__..._truncated_and_fit.opju` `Book1_B@4` |
| 1 | row count in the blob differs from the header (a false record named `\x01`) | `21494326__Fig5_6_7_8_9_11_12.opju` |

- **Codec 04** (`blob::decode_with`, `opju_strings.rs`): the same items, but a text cell is
  `<varint index>` into the column's string set, which the first record after the blob holds
  as the node `_MSER_STRINGS_PSET`: `05 01 <varint c> 00 <u32 d>`, then an LZ4 block of `c - 4`
  bytes expanding to `d`: 16 bytes not understood, `u32 n`, `u32 count`, `n` bytes of `count`
  NUL-ended strings. Index 0 is an empty cell, any other is a string's byte offset plus one;
  an index that does not hit the start of a string is a skip. Proven on `10056580__..._truncated_and_fit.opju`
  `Book1_B@4` (indices `1, 0, 0`, 13 times `0`: `Bigaussian` and 15 empty cells),
  `11043571__Figure_3.opju` `Book1_A@2` (indices 1, 7, 14, 21, 28: `1 min`, `27 min`,
  `35 min`, `60 min`, `24 hrs`, the time column of panel c) and `11181663__LocakThickness.opju`
  `Table1_A` (`cell://` links). 1 586 of the 1 649 codec 04 blobs the walk places decode this
  way (in the project; the validation scan of `opju.rs` still reports them as skips); the 41
  without a length and the 22 with UTF-8 strings decode since 2026-12-05 (above).
- Decoder bounds (each has a crafted test in `blob.rs`, `opju.rs` or `tests/opju.rs`): rows at
  most 2^22 (a repeat has no byte cost, so this is a decoder limit, not a format fact), a
  segment count and every run at most the cells left and never zero, FPC level 1..=24, FPC
  count at most twice the remaining bytes, a text length at most the remaining bytes, varints
  at most 10 bytes, a blob length at most the rest of the block, a block size at most the rest
  of the file, a span of at most 255 bytes. The decoded values of one file may take at most
  1 GiB (`blob::MAX_FILE_BYTES`; the largest public file takes about 100 MB): a repeated text
  is charged its length once per cell before it is built, and a column over the budget is a
  skip. Above level 16 the FPC tables are sparse so level 24 does not allocate 128 MiB per
  table.

## Cell formulas and links

A worksheet cell may hold a formula (`=2*B1/(0.005*0.0088)`) or a link
(`cell://"Performance Values, 1.0 V"!H[7]`). The file keeps the text only: the
`_Storage_Cell_Ref_Data_` node after such a column lists the cells, and no record holds the
value Origin shows, so a reader that keeps the text has a text column where Origin plots
numbers. 55 plots in 13 public files named such columns or text x columns and failed to lay
out (`[PdMocompariso]Vergleich 160°C_OhneWOx!A` in `19818494__Hydrogenolysis-PG_Data.opju`).
`crates/opj/src/cellformula.rs` evaluates the grammar the corpus uses (14 858 formula cells,
40 shapes): numbers, `+ - * / ^`, signs, parentheses, `B1` and `$B$1` in the same sheet,
`mean`, `stddev` (the sample deviation, as Origin's LabTalk reference defines it) and `sum`
over a block, `="text"`, `=`, and links to a cell of another sheet of the same book. A missing
operand, a division by zero and a cell typed `--` give the missing value, and statistics leave
missing cells out. `sqrt` of one expression is read too (of a negative number: missing), and a
run of `=` (`===`, `18861732__EIS on Ni felt.opj`) is a divider somebody typed, not a formula.
A link into an analysis report (`cell://Parameters.xc.Value`) keeps its text; its value lives
in the report tree (`docs/worksheet.md`, "Report links"), is shown from there, and formulas
that read the cell use it. Anything else stays text, with one warning per book and reason; a
link to a sheet the project does not hold is a note.

Since 2026-12-06 also: a cell of another sheet (`"Calibration"!col(B)[5]`, `Sheet1!B3`), a
column indexed by a user parameter row (`B[D2]`, `col(B)[D2]$`), `numberValue(...)`, `list(v,
Col)`, `max` and `min`, and links to a cell of another book (`cell://[Book]Sheet!Col[row]`,
resolved to that cell's stored value first). A link names its book by name only: when several
books share that name (case ignored; 12 corpus files hold two books of one name, none links to
one), the link stays text with a warning, never the first book of the name. Parameter rows
belong to their column by book id. A user parameter row is a string of the column's
SYSTEM attribute node, tag `0x132` (type 6, a counted list of strings, D1 first; 1 302 such
nodes in the corpus): `22828403__Solubility Data.opju` `Book1BAAHN` B has "PBI-G M1" in D1 and
`=max(B300:B1400)` in D2. A row that names itself (`B[D1]` in D1) is refused by a depth bound.
Left: `if(...)` and an index that is itself a lookup (`B[(list(A[D3],round(A,1)),B)]`).

| Rule | Proof (`tools/re/compare.sh`, Origin's thumbnail beside our render) |
|---|---|
| `=100*B1/0.0035` row by row | `17948755__Data_and_Graphs.opju` Figure8a: the three CV loops coincide with Origin's, -30 to 40 mA/g |
| Links and `mean` leaving out `--` | `15300633__Carbon_Trends_Paper_Data.opju` Figure5: every bar of Origin's four panels appears with the same heights; bars whose average spans a `--` cell were missing while `--` was refused |
| `=(9.9154*L1)+30.748` | `22106814__All_Data_and_Graphs.opju` Graph13: both fit lines lie where Origin draws them |
| User parameter rows, other sheets | `22828403__Solubility Data.opju` Graph2AHN: the calibration points appear (Calibration C was `numberValue` text before) |
| Links to other books | `20426478__Fig12-16.opju` `ErrorsFIGURE` B holds numbers, its error bars draw |

**Text x columns.** A plot whose x column holds text (`C20`, `C25`, ... in
`24713672__C-Yield.opju` Graph1) is categorical in Origin: the plot runs over the row numbers
and the texts label the ticks. The plot gets `x` none (row numbers 1, 2, 3, the stored x axis
range of `15300633` Figure5, 1.1 to 6.9, holds exactly rows 2 to 6, the bars Origin draws) and
the axis gets the column as `Categories::Column`; tick `k` shows row `k`. Texts that read as
numbers stay names: the five bars over `1.5 3 5 7 10` of `19818494` BET_DeltaS stand evenly
spaced in the thumbnail. A text error column has its bars left out. A Text & Numeric column
plots its numbers and treats text and empty cells as missing, with a warning naming the count
(206 such warnings over the public corpus, e.g. `14919799` FigS11 `[Raw2]Sheet1!B`, 1 cell).

## Legends

A legend names plots per layer by curve record, from 1, the records the model leaves out (plot
kinds 232, 243 and hidden curves; 206 box, 213 stacked column and 220 and 226 colour maps are in the model) included; `\l(L.n)` names plot `n` of layer
`L`. `\l(p,i)` is point `i` of plot `p`, not layer and plot: `15300633` Graph8 has one layer
of two plots and names `\l(1,3)` to `\l(2,6)`, rows 3 to 6 of its x categories, and Graph9
names rows 10 to 13, the 1.2 V block of the same sheet; the thumbnail colours the entries per
point. The 404 legend entries the public corpus leaves out are of two kinds, checked against
the curve records of each layer: 118 name a plot past the layer's last curve (stale lines
Origin keeps in the text but does not draw: `13879849__ABDA_8.6.24.opju` Graph4 shows 17
entries for 17 plots and stores an 18th; `10056580__..._truncated_and_fit.opju` Graph2 has a
layer with no curve at all and 24 entries), and the rest name a plot of a kind the model does
not hold. None names a plot under a different numbering.

A legend line `%(n)` with no option shows the column's comments (first line), else its long
name, else its short name: `15275780` jCOvsE shows "Area del electrodo", the comment, where the
long name differs (also `14016517` Graph3, `13959907` Graph21). `@LG` is long name, else short
name; `@LL` long name, `@LC` comments, `@LU` units, `@C` short name, `@D` dataset name. Other
options keep the text with a warning.

## Graph details checked against the thumbnails

Each .opju window holds a 200 px PNG Origin drew (`tools/re/compare.sh` puts it beside ours).
Rules proven that way, with the bytes:

| What | Where | Proof |
| --- | --- | --- |
| Axis line shown | axis record r3 (near side) and r5 (far side), byte 0x26 != 0 | `15275780` jCOvsE: r5 0x26 = 0, no top or right line |
| Tick direction | r3 and r5 byte 0x25: bits 4-5 major, bits 6-7 minor; 0 none, 1 in, 2 out, 3 both | `15275780` ticks out, `14919799` in |
| Fixed decimals | label record r2 or r4: 0x25 bit 0x80 set, then the low nibble of 0x26 | `17948755__ALD` y: b0 42, "0.00"; `15300633` Graph8: 00 41, "100" (count kept, not set) |
| Small values | written as decimals down to 1e-5 | `15275780` labels in steps of 0.00005 |
| Tick-indexed labels | label record 0x1F = 0x16, u16 0x23 the label dataset; positions from the dataset named in block 1 of the `_X?UserTicks` annotation. With 0 in the u16 the byte means nothing and the values are labelled (`17568142__FigS4` Graph1, top axis) | `19055200` Graph1 top axis: labels 1 .. 21 from `Fraction`, at column L |
| Vertical line objects | annotation kind 0x32, block 1 double at 0x20 (x); `$(name.x, fmt)` resolves to it, format `x` = 4 significant digits | `13959907` Fig6b: "313.8 eV" |
| Line connection | curve header 0x11: 0 none, 1 straight, 2 / 3 segments, 8 B-spline, 9 spline, 11 to 14 steps, 15 Bezier | `10715905` FigureS6 stores 8 and Origin's curves bend smoothly |
| Box chart | curve type 206; colour at 0x132 (symbol colour), fill at 0xC2 | `11234499` Figure_3 Graph1: grey, red, red, black boxes at 1 .. 4 named after the columns |
| Stacked column | curve type 213; fill RGB at 0xC2 (byte 3 = 1) | `19818494` Pd_Mo_160C_190C: navy, blue, olive stacks, totals 70, 61, 46 |
| Tick label display | label record r2 or r4 byte 0x25 bits 4 to 6: 0 decimal, 1 scientific, 2 engineering, 3 decimal with thousands commas, 4 scientific with E (`1.14E+9`); 5 seen, not known (warned, drawn decimal: `21872405__Figure3abc` Graph1 writes "0 0.2 ... 1" with each label's own decimals, `20328786` Graph16 "0.0 5.0 ... 40.0", `18803775` TestA "0,15 0,00", all with 0x26 = 0x40). A log axis in decimal writes each decade with its own decimals | `19055200` Graph16 layer 1: 1, "10^0" to "10^4"; `21496582__Fig._3h` Graph14: "60.0k"; `20995634__Fig2` Graph2: "-250,000"; `18551232` Graph2: "5.0x10^-3"; `24104431__Agg-SSDPRollout_Fig7` Graph3: 0x25 = 0xC0, 0x26 = 0x42, "1.14E+9" to "4.50E+9" |
| Symbol size | the size (curve header u16 0x19, /500) is the square's side and the circle's diameter; triangles, diamond, pentagon, hexagon and star are inscribed in the circle of radius size/sqrt(2) around that square | `21966320__ProteinDenat` Graph8 and Graph9 legends, measured at 0.518 px/pt |
| Axis colours | axis record byte 0x0F: the line (r3 near, r5 far) and the tick labels (r2, r4); a palette index (24 indexed colours, no RGB in 10 814 axes), or `f7` with 0x10 `ff` or `7f` for automatic: the line takes the layer's first plot colour, labels and title take the line's. The title's own colour is header 0x33 of its `XB` / `YL` annotation, `f7` automatic | `22643708` figure4a and figures2a: blue and red y axes of a double-y graph, labels and titles in the axis colour; `21346161` Graph1 |
| Plot row range | curve header u32 0x07 and 0x0B: rows `begin..end`, from 0, end exclusive; end 0 means every row | `22106814` Graph8: three curves on one pair of columns, rows 0..11, 11..22, 22..33, one group each in the thumbnail; `15300633` Graph8 rows 1..6, Graph9 8..13 |
| Single points in their own colours | annotation kind 0x47 (`Style`, `Style1`, ...), block 1 laid out like a curve header from 0x2C: u32 0x00 the curve's index in the layer, u32 0x04 the row, 0x96 the fill, 0x106 the symbol colour, `f7` for none | `24713672` Graph1: four columns in four greens and browns; `22937353` Graph33; `15300633` Graph9 scatter points, and `\l(n,k)` legend samples in the same colours |
| Hidden plots | curve header byte 0x26 bit 0x40 clear: kept in the layer, not drawn (2 170 of 112 755 corpus curves) | `10056580` ..._truncated_and_fit Graph3: five fitted peaks stored, only data and cumulative fit drawn; `19055200` Graph3, `22106814` Graph12, `13959907` Rh_Rh3d_cont_gap lose exactly those curves |
| Colour maps | curve types 220 (image) and 226 (contour fill) of a matrix; the curve's data record holds a tagged block `76 11 11 11` (u32 size before the tag, u32 0x60 at +0x0C): colour count n at +0x14, entries of 0x40 bytes from +0x146 (below colour, n bands, last level with the above colour), fill at +0x28, level f64 at +0x30. The layer's `_220` / `_226` annotation holds a token-coded block of the same shape whose levels are not the plot's. The colour scale is the `SPECTRUM1` annotation (kind 0x23), its header rectangle in page units | `22643708` figure4c1: 30 colours blue, white, red over 0..1; `4012308` Fig4b -0.059 to 0.194 and Graph1 0 to 2.14e-9, the ends of their scales |
| Heatmaps of worksheet cells | curve type 105, a colour map as above, over a virtual matrix: dataset `VMn` with axis parts `VMn__0` (x) and `VMn__1` (y), no values of its own. Its blob node `_virtual_series` holds an id and the x, y and z titles; the token-coded record after the thumbnail table names, per id, the sheets and the X, Y and Z ranges (`r1, c1, r2, c2`; row -2 the comments, -4 the long names). `crates/opj/src/virtual_matrix.rs` has the layout and the proofs. An axis labelled from an axis part shows the texts of that range. Curve header 0x174 bit 0x10 prints the values in the cells: warned, not drawn | `21819240` Graph5 (70 columns by 401 rows, time from the comments); `20405232` Graph24 ("Dust", "Dew" ... from the long names); `20121878` Graph6 of both files, cell for cell |
| Line and arrow objects | annotation kind 0x22 (kind 0x32 is a vertical or horizontal line); header 0x28 low nibble: 0 frame, 1 page, 2 axis scales; block 1 (120 bytes) f64 0x20 and 0x28 begin and end x, 0x40 and 0x48 begin and end y (axis values, or fractions of the frame or page from the top-left); byte 0x12 the dash style, u16 0x13 the width x 500; header 0x33 the colour; heads u32 0x60 (begin) and 0x6C (end): 0 none, 1 filled, 3 open, 7 bar, then width and length x 500 | `22937353` Graph33: `Line21` (frame) 0.4876 to 0.8616 of the frame lands on its header rectangle 415 to 596; `Line2` (page) 0.3724 to 0.8096 of the 709 unit page on 264 to 574; `22106814` Graph24 bars, `22643708` figure4a filled heads |
| Rectangle and ellipse objects | annotation kind 0x21 (0x31 the integration range of the peak tools); block 1 (130 bytes) byte 0x00 the shape (0 rectangle, 2 ellipse), u16 0x05 the border width x 500, byte 0x08 the dash style, 0x42 the fill colour (`fc ff ff ff` none); header 0x33 the border colour (`fc` none); header 0x6F the transparency in percent, of the fill, or of a line object as a whole; the place is the header rectangle | `13959907` Graph21: light yellow range behind the data; `19342723` Graph4: filled circles and squares as the legend's markers |
| Symbol colour of a line and symbol plot | curve header 0x132 the symbol colour, 0x16A the line's; 192 of 1 967 corpus line and symbol curves store a symbol colour (not automatic) that differs from the line's | `19160428` C_T_H0: blue (3) symbols on a black line, blue points in the thumbnail; `10779480` Figure_5_stability Graph2 grey symbols |
| Text box | text block 1: u16 0x28 the outline width x 500 (0 none), 0x2A the outline colour, 0x1A the fill (`fc ff ff ff` none). A tab in the text starts a column that lines up across the lines | `13959907` Graph33 "Results" (500, black, white over the data, label and value columns); `15300633` Graph1 "1.0 V" (500, framed) and Graph11 (100, no fill); `10715905` FigureS6 Graph2 legend (0, none: no box) |
| Text anchor | text header 0x28 low nibble the attachment (0 frame, 1 page, 2 axis scales; 7316 scale, 7007 frame, 1105 page in the corpus); f64 0x13 and 0x1B the anchor in that system. The stored rectangle is where Origin last drew the text and is what we use | `13959907` Graph33 `%(?X)` at x 199.5, rect 3282 |
| Colour scale title | `SPECTRUM` (kind 0x23) block 2: tag `69 11 11 11`, u16, u16, u32 n, n bytes, u32 m, m token-coded bytes; the first token record is a length byte, a title length byte, the text, `01`, then `00 02`. A title `%(?R,@LM)` is the z title of a virtual matrix; over any other plot it is warned, not drawn. Side, direction, label levels, number format, factor and formula of the labels: table in `crates/opj/src/scale_labels.rs` | `22643708` figure4c1 to figures2c3 "\\b(Intensity (a.u.))"; `4012308` Graph1 "power (W)" |
| Tick label formula | annotations `FB`, `FT`, `FL`, `FR` (kind 6), block 1 the formula as typed, `x` the tick value (233 in the corpus, all active in the thumbnails). A multiple of `x` (`x/1000`, `1000*x`, `-x*3`) is a label factor; any other formula that parses is computed for each label, the largest with four digits (`Axis::label_formula`); one that does not is warned and the values are labelled. A project with decimal commas stores them in formulas and factors (`18746519` Graph28 `1,299`, Graph7 `0,000001`, Graph29 `X+1,877`). A factor `OB`, `OT`, `OL`, `OR` with `x` in it divides nothing (`22106814` Graph12 `x/1.2`). On the far side (`FT`, `FR`) with both label records shown and the far line shown, the formula labels the far side at the near side's ticks (5 significant digits), under the far title `XT` / `YR` | `17948755` Figure7c and 7d `x/1000` (1.0 where the data say 1000); `18667820` Fig5_Anth_HBC_IR `1000*x`; `24349047` Graph3; `22106814` Graph7; far side: `18667820` Graph44 `(10^7)/x`, "23529 22222 21053 20000 19048" under "Wavenumber (cm-1)", `6623361` Graph6a "Estimated Depth (nm)", `21128824` Graph21 |
| Column fill pattern | curve header byte 0xCE: 0 plain, 2 and 5 both diagonals, 3 rising lines; colour at 0xCA (`f7 ff ff ff` automatic, grey in the thumbnails). 1 and 4 show no lines at thumbnail size and stay plain. Line curves keep 0 (all 13 294) | `22010537__MOD_inks` Graph46 "used" columns (3); `15300633` Graph3 NaCl columns (2); `20426478__Fig12-16` Fig16 first and third of each group (2 and 5); `22852285` Graph_All_50 (1 and 4) |
| Text in the Symbol font | private-use characters U+F020 to U+F0FF (Symbol font text saved from Unicode) are the Symbol code of their low byte; `\(xHHHH)` a character by hex code; `\[...\]` LaTeX like `\q(...)`; `\img(...)` a picture from a file, not drawn (warned); `\f:Name(...)` in another font ends Greek | `19550276` Graph4A the square root; `18769834` Graph13 the mean lifetime and "ns" labels |
| Rounding of fixed decimals | half away from zero | `15110945` Graph44 labels -1, 0, 1 for -0.5, 0, 0.5 with no decimals |
| Integrated area | `RectIntegArea`, kind 0x33, block 2: record `12 11 11 11` at 0x34 whose data at 0x40 is the fill colour; record `14 11 11 11` at 0x90, u32 0xA0 the count n, then n `(x, y)` f64 pairs in axis values, the curve from the start of the range closed back to the baseline | `13959907` Graph21 to Graph61 (all 34 of the corpus): palette 18 light grey, 240 to 342 pairs, Graph33's first x 193.20383 as its Results box says, the last at y 0 |
| Embedded PNG pictures | kind 0x23 or 0x33 `CVIMG`: block 2 a `6e 11 11 11` record holding a whole PNG (signature found inside it); the place is the header rectangle (i16 0x03, 0x05, 0x07, 0x09, page units). Decoded by our own bounded inflater and PNG reader (8-bit grey, RGB, palette, grey alpha, RGBA; others refused with a warning), reduced to at most 4 Mpixel | `19114867__PL` Graph143: two plots pasted as pictures side by side, as in the thumbnail; `20184819__Ashok PL ` Graph1 the CIE diagram inset; `20356360__DATA` fig7 the ellipses; `18760052__thesis` holds one of 2763 x 2864 |
| Objects not decoded | kind 0x23 or 0x33 `EMF`, `TemplateEMF`, `BMP`, `DIB` (embedded pictures), `Table` (a worksheet table, 470 in the corpus), `LaTeX`, `Bracket`, `Polygon`, `Polyline`: warned, not drawn. The rest of kind 0x23 (`__BCO`, `3D`, `__FRAMESRCDATAINFOS`, `ZCOLORS`, ...) holds settings | `15110945` Graph4: the inset is an `EMF`, not a layer; `14016517` Graph3 `Table5`, a grid with its own token-coded cells |
| Text escapes | `\c<n>(...)` indexed colour n - 1 (counted from 1: `19055200` SizeintPOPC `\c2` red, `\c4` blue; zero, negative or unknown indices keep the colour); from 2^24 to 2^25 an RGB colour, `n - 2^24` as `0xBBGGRR` (`19055200__SEC_Data_Figure_6_` Graph4 legend `\c20724987` red 251, 60, 60, `\c16833537` green 1, 220, 0; 799 corpus escapes in this range, none between 25 and 2^24); `\=(a,b)` subscript a and superscript b on one place (`18565723__Fig. 4d` C₂O₄²⁻, drawn one after the other); an escape around nothing (`\^()`, 16 384 in the legend of `19643025__Load Displacement` Graph1) draws nothing; `\f:Name(...)` a font, its family (serif, sans, mono) kept; `\q(...)` LaTeX; `\sep:N` and `\z(N)` layout only, drawn as nothing | `22643708` figure4a serif titles; `22106814` Graph24 legend lines `\sep:-20`; `13959907` Graph21 `\z(0)\z(12)` buttons |
| Accents | `\ab(x)` a bar, `\ad(x)` a dot, `\at(x)` a tilde over the last character: U+0304, U+0307, U+0303 appended | `19343327__Figure 5 ...stepped leader` Graph1 `\ab(V)\-(L-cloud)`, a mean velocity; `20356360__DATA` fig7 (13 texts) |
| Page long name | `%(page.longname$)` in a title, legend or text is the window's label up to its first line break | `22828403` Graph2AHN: "PBI-G Calibration" |
| Tick label type | label record r2 or r4: low nibble of 0x25 the value type, 0 numeric, 1 text from a dataset, 2 time, 3 date, 6 column heading, 10 categorical; u16 0x23 the dataset. Type 1 or 10 with a dataset makes the axis categorical over that column and its plots lose their x (295 of 331 such corpus axes store half-row ranges like 0.5 to 13.5) | `17272468__all_statistics` Slitarea_figure: bars labelled 25 to 37 from `[Slitarea]Sheet1!A` |
| Dates | value type 3; the low nibble of 0x26 the format: 0 `2023/7/27` (`24531040` doksuri and haikui, the author's short date), 3 `6/1`; others warned. A value is Origin's day number: 2451544 is 2000-01-01, the fraction the time of day. A stored step ticks from the axis start, not from multiples of the step | `24531040__09_doksuri` Graph1 axis 2460152 to 2460155.33, labelled 2023/7/27 ...; `23487298__FA_AA_FIRST_SECOND` TRHsummer from 2460096 in steps of 7, 6/1, 6/8, 6/15 |
| Stacked area | curve type 214; fill at 0xC2 as type 213; each plot stacks on the sum of the stacked areas before it | `20907345__EDX_nano CuO` Graph1 to Graph5 (template StackArea), Graph4 the red filled spectrum; `23487298` winterTS |
| Edge of open symbols | curve header 0x136: the edge width in percent of half the symbol size, `ff` default | `19228511` Graph34 triangles: size 16, 0x136 = 100, an edge of 8 |
| Open single points | `Style` annotation block 1 0x0E the shape and 0x0F the interior, copies of curve header 0x17 and 0x18 (523 of 602 corpus points agree) | `19228511` Graph34: two open squares in a filled series, rows 2 and 3 |
| Log axis labels | a log axis in decimal writes `1E-16` style below 1e-3 and from 1e6 | `19550276` Graph10: 1E-18 to 1E-12 |
| Labels on the far side | label record r2 hidden (0x26 bit 0x40 clear) and r4 shown: the axis title and labels go to the top or right | `18667820` Fig5_Anth_HBC_IR: wavenumber axis and title on top |
| Plots on a categorical axis | every plot on an axis with category labels stands at row numbers, also when its own x is another column | `17272468__all_statistics` Graph4, Material, Graph1, Graph2, SI2_9R_bars and `17598552` Graph12: x 25 to 40 on an axis of 0.5 to 7.5 |
| Box chart legend | `%(1,@V"Box_R")`, `Box_W`, `Box_MDL`, `Box_M`, `Box_O` name the parts: "25%~75%", "Range within 1.5IQR", "Median Line", "Mean", "Outliers" | `17853876__Figure_4_IOP` IOPgraph thumbnail; `5004700__3._Figure_4BC.opj` Figure4C |
| Legend samples described in place | `\l(O Style:L, LineStyle:Dash, LineColor:19)` or `\l(O Shape:Circle, Interior:Solid, Style:S, EdgeColor:2, Size:12.0)`: Style `L`, `S` or `LS`, colours indexed from 1 or `#RRGGBB` (39 in the corpus) | `18667820` Graph5 black line; `20729971__4-RA-AF correlation` TS2jiti red dot; `20328786` Graph16 pink dashes |
| Polar layers | layer header byte 0xAA bit 0x01 (0x08 marks 3D layers); the curve type stays 200 to 202. The x axis is the angle in degrees (header 0x0F to 0x17, step 0x1F), the y axis the radius; the full circle is inscribed in the layer frame, also when the angle range spans a quarter. Bit 0x20: 0 at the top, turning clockwise; bit 0x40: the plots' x is the radius and their y the angle | 28 layers, all circles in their thumbnails: `19567069__Original_Project` REV_E_Z (rings 0 to 12 by 2, spokes every 15 degrees), `19114867__PL` Graph173, `19914117__dataset1` Graph80; `19151575__Fig4` Graph7 (0x21, a quarter circle, 0 at the top, 90 at the right, the frame 437 pt square reaching off the page with its centre at the quarter's corner); `21872405__Figure3abc` Graph3 (0x41: x 10 to 35 pm, y 240 to 320 degrees, the points low right of the centre) |
| Polar grid and radius axis | rings are the y axis's grid lines, spokes the x axis's (same records as in a rectangle). A y axis with an offset from the frame (Origin's percent) stands that fraction of the frame width left of a full circle, ticks and labels from the centre up and, with the opposite axis shown, down | `19114867__PL` PL_polAC, `19567069__Original_Project` REV_E_Z (previews) |
| Cyrillic text | in a Windows-1252 file, the contents of `\f:<font> CYR(...)` are Windows-1251 | `23555251__LACOSAMIDE_new_2026.opj`: 48 titles in `Times New Roman CYR`, "Распределение частиц ..." |
| Inside of open symbols | interior 1 to 7 (0x18) with an RGB colour at 0x12E fills the symbol inside its edge (0x132); `f7` or `fc` leaves it empty (674 of 735 open corpus curves) | `17272468` Graph21 blue circles with a black edge (`1e 3c ff 01`), Graph22 teal, light grey and dark grey symbols |

Box whiskers are drawn at 1.5 IQR (the legend of `17853876` Graph1 says "Range within 1.5IQR");
where a file stores another rule is not found. Box charts drawn as bars or points in Origin
(`17948755__ALD` Graph1, `19549171` Fig6a, `22106814` Graph9, `22937353` Graph28 and Graph33,
`10056580` Graph21) keep the box, and the data points Origin draws over a box (`11234499`
Figure_3 Graph1, `15110945` Sn2_histogram, `17853876` Graph1) are not drawn: across eight
labelled graphs no byte or bit of the 519-byte curve header separates box only, box and data,
data only and bar; the bytes that differ (0x2B to 0x2E, 0x1E2, 0x1E3) differ between graphs of
one kind too. Curve header byte 0x142 is 1 only in the data-only charts of `22937353` and 0x196
only in the bar charts of `15300633` and `19549171`, one author each, so neither is proof. Origin also stores
each box's percentiles 1, 2.5, 5, 10, 25, 50, 75, 90, 95, 97.5, 99 and their values in the
curve's extra record. Round six looked further and found nothing either: the layer's `_206`
annotation (kind 7) is the curve header's layout from 0x2C (its 0x96 is the header's fill at
0xC2) and is absent in `22106814` Graph9 and `15110945` Sn2_histogram, so it cannot carry the
mode; the curve header's 0xD2 is a second colour (equal to the fill in `17948755__ALD` Graph1);
and byte 13 of the layer's `__BCO2` text (2, 6 or 0x0B) is 2 both in the bars of `22106814`
Graph9 and in the data-only chart of `22937353` Graph28.

The decimal separator is found one way only: a version line written with a comma (`CPYUA
4,3268`, 6 files of the corpus) comes with comma tick labels (`18746519__source data` Graph29
"0,2" to "0,8", `18565723__Fig. 4d` "0,0" to "2,0"), but a point there says nothing
(`18803775__QCM_Polymerization` writes `4.3683` and labels TestA "0,15"), so the other files
keep the point. Not found in the file: the default font a text without a font
field was drawn in (`22643708` figure4c1 draws a serif x title; see
[graph-objects.md](graph-objects.md#fonts)), the colour map of contours from XYZ columns (type 243), the scale labels' own format
(ours label every few levels with the fewest decimals that show them; levels below 1e-3 or
from 1e6 are written as `2.1406E-09`, as `4012308` Graph1 shows), and the dark page of three thumbnails (`14016517` Fig8a and
Fig8b, `14919799` Graph5), which Origin drew in its dark mode: the stored colours are black on
white (`20907345__EDX_nano CuO` Graph4 is a fourth).

Graph windows without curves (round nine, 50 in 239 files): some show an embedded picture, a
`CVIMG` annotation whose block 2 holds a PNG in a `6e 11 11 11` record (`19114867__PL`
Graph143, drawn since round eleven) or a `BMP` whose block 2 is a 32 bpp DIB with a 40-byte
header, 408 x 298 (`19914117__dataset1` Graph34; not drawn). Others have layers with no curve record at all and
a legend naming plots (`19114867` Graph37C and 532_rt, 37 entries and a QuickFit gadget;
`10056580` Graph2): nothing in storage, extras or the layer points to the data, so the plots
were deleted or never saved and only the thumbnail keeps them. The same holds for
`18551232` Graph2, 8, 50 and 79 (their neighbour Graph9 stores nine curves, and the sheets they
would plot are still there), so such a layer is noted as storing no curve, not as having deleted
plots: 24 layers in the corpus, 158 legend entries. The curve list of such a layer is there and empty: in Graph8 the annotations are
followed at once by the end marks of the curve list and the axis break list and then the x axis
records, where Graph9 has nine curve records. Its window, layer and annotation records are
otherwise those of Graph9 and name no dataset. `18667820` AnHe1-8 layers 6 and 7 store none
either, while its preview shows curves in those panels: a preview can hold curves the window no
longer stores, and it is no proof that a curve with bit 0x40 of 0x26 clear is drawn
(`19228511` Fig3 Graph30 shows points over such a curve at heights its data no longer have;
Graph32, hidden the same way, shows none).

Round ten. A function dataset (`F1`, `F33`: no `_` in the name, data type bits 0x81) holds no
values: the dataset header has u32 0x21 the point count, f64 0x25 the first x and f64 0x2D the
step, and its blob is `05 01` and the formula, NUL-terminated (`20114138` Graph4: `x` and
`x/2`, the two blue reference lines; `17568142` FIG2 legend "y = 3.33-0.68*x"). A first x of
`0e 2c 13 1c fe 74 aa 81` (about -1e-300) means "span the x axis". The formula is computed
with `+ - * / ^`, parentheses, `x`, `pi` and `sqrt exp ln log sin cos tan asin acos atan abs`;
any other is warned. Imported `.dat` books whose columns hold one value while the plot range
names thousands of rows (`19470708__Figures 1-6` Graph2 and Graph3 rows 0 to 16 907,
`20339374` Graph3) were not saved with the project: warned, not drawn.

Round eleven, not found. `17598552` Graph2 and Graph6 legends: the label record of column J
says "4-arm PLA_OH 1" while the thumbnail shows "PENT-PLA 1", the `<L0>` of the book's
`ColComment` storage node (LZ4, name length byte 2n - 1). Across the corpus `L0` equals the long
name 22 560 times and differs 141 times in 21 files, so which one is stale is not settled;
the label record is kept. `17598552` Graph24 right labels run 100 to 0 with no `FR` formula
and no byte found, and `19550276` Graph4A flags far labels Origin does not draw: far labels are
drawn only with a formula. `22828403` (10 graphs): x 250 to 850 by 200, Origin labels 300, 550,
800; neither 250 nor 300 is stored elsewhere (layer header 0x2B = 8, 0x2E = 0, but `14919799`
has 0x2E = 0 and ticks from its start). `23257341` D3 Graph1 draws its second plot on a right
y scale of -8 to 10 inside one layer; where that scale is stored is not found. Column widths
when each plot shows one row (`22010537` Graph46: six plots at six x, wide columns in pairs in
the thumbnail): ours split a 24 pt slot six ways; one data unit wide did not match either, so
the rule is open. Polar angle labels carry a degree sign in `19567069` REV_E_Z and none in
`19114867` PL_polAC, `19914117` Graph80 and `21872405` Graph3, with identical label records;
ours always write it. The radius scale Origin draws as a separate vertical axis left of the
circle (offset differing per graph) is drawn by us along the upward spoke. Legend boxes drawn as
rectangle objects (`20426478` Fig16) keep their pattern unread. Contours of XYZ columns (type
243, `22685540` Graph4 to Graph6), vector plots (`21872405` Graph2) and fit result tables stay
warned.

## Axis breaks and loose columns

The break record (`layer.axis_breaks`, 0x2D bytes): byte 0x02 the axis (2 x, 4 y; bit 0x10
hidden), f64 0x0B from, 0x13 to, 0x1B the major step after the break, 0x23 the position in
percent of the axis length, byte 0x2B a log scale after the break (0 in every corpus break,
warned otherwise), byte 0x2C the minor ticks after the break. A position of exactly 50 % is
Origin's automatic one: the axis keeps one scale across the break (each segment's share is its
span in axis units) and the segment after it keeps the axis's step and minor ticks
(`19114867` Graph187, `22304099` SULT4A1_PFF, `24349047` Graph1 at 57.5 % of the length,
`23487298` summerTS, `19818494` Inductionperiod with step 5 after the break though 10 is
stored). Any other position is used as stored, with the stored step and minor count
(`6623361` Graph7b at 30 % with step 25 after a step of 1, `22304099` Graph2 at 75 %,
`22937353` Localdocking at 25 %). Origin draws no tick or label at the inner edges of a break.

A zero-length break (from equal to) has no span to be proportional to, so its stored percent,
50 included, is its place, with the stored step after it, and the two segments touch (no gap, no
break marks). Origin's tutorial "Column and Bar Charts - Zero Length Break to Change Axis Scale"
stores 0..0 at 50 % with step 10 on a -180000..80 axis; Origin's thumbnail draws the positive
bars above the break and the negative ones below it. Stacked columns stack positive values up
and negative ones down from zero, which is why that graph's second plot stands on zero.

A break the axis cannot show (its range not strictly inside the axis range, overlapping the
previous one, or a position outside 0 to 100 %) is dropped with a warning instead of failing
the graph; the 9 breaks of the public corpus are all inside their axes.

A dataset without a window (a loose column) has no designation anywhere: the dataset header
was checked over the 32 102 windowed columns of the corpus, and no byte or bit predicts the
designation better than 76 % (bit 5 of `0x17`, which follows the number format). It stays Y.

Its labels are kept, though: the first record after a dataset's blob is an attribute tree whose
`SYSTEM` node (`0b "SYSTEM" 03 00 8e 02 01`, then `<varint tag> <u8 type> <value>` in rising
tag order up to tag 0; type 3 a string `<varint n> <n bytes>`, type 6 a list of them) copies
the column's labels: tag 0x126 long name, 0x128 units, 0x12A comments, 0x130 short name, 0x148
and 0x14A the book's name and long name, 0x14C the sheet. Of the 2 432 windowed columns with
labels in both places 2 423 agree; the 9 that differ are stale copies (`22937353` `Book15_A`
"Wavelenght" against the column's "Wavelength"), so windowed columns keep their label record.
2 727 loose datasets in 36 files have labels only here: `24688792__TGA_DTG_with_KOH` Graph13
plots five of them, and the thumbnail titles it "DTG [µV/mg]" and "Temperature [°C]" with the
legend "P0 P10 P20 P40 P100", the comments (55 corpus graphs in 15 files name such columns
through `%(...)`). Parser: `crates/opj/src/opju_attrs.rs`.

## Legend samples

A legend's first extra record (after block 3) may hold a `SYSTEM` node (`01 0b "SYSTEM" 03
00`, then `<varint tag> <u8 type>`: type 1 opens a node, type 2 an f64, tag 0 closes a node).
Node 0x74 entry 0x98 is the line sample's length and node 0x76 entry 0x98 its line width, in
percent of the usual and stored negative. 2 110 of 2 249 corpus legends have no node, 69 store
-100. Measured on the thumbnails (pt per px = page width / 200):

| Graph | Stored | Font | Sample in the thumbnail |
| --- | --- | --- | --- |
| `22106814__All_Data_and_Graphs` Graph24 | none | 30 pt | 9 px of 5.79 pt: about 2 font sizes |
| `15300633__Carbon_Trends_Paper_Data` Graph10 | -60, -150 | 20 pt | 7 px of 3.86 pt: 0.6 of 40 pt plus the line's ends |
| `24688792__TGA_DTG_with_KOH` Graph13 | -20, -500 | 36 pt | 6 to 7 px of 4.64 pt, 3 px thick: 0.2 of 72 pt plus 15 pt of square ends |

The gap from sample to text is about half the font size, the space after `\l(n)` included
(Graph24: 3 to 4 px; Graph10: 2 to 3 px). Entry 0x8a of node 0x74 (-100 everywhere), node
0x1A8 entry 0x98 (-100, -90, -80, -70, -60, -50) and node 0x1AC entry 0x62 (30, 40, 50, 100)
are not known. Parser: `legend_sample` in `crates/opj/src/graph.rs`.

## Point labels

A text made with Origin's annotation tool or the data reader shows `$(x)` and `$(y)` of the
point it is attached to and has a leader line to it. The link sits in the graph window's
storage record (the raw record after the window header): a `Connectors` node
(`13 "Connectors" 04 01 <varint c> <u8> <u32 d>`, an LZ4 block of `c - 4` bytes expanding to
`d`) of tagged records. A connector (`3a 11 11 11`) holds two ends (`39 11 11 11 02 00 01 00`,
u32 object, u32 row, u32 curve): the point (the layer's id, layer header u32 0x101; the row
from 0; the curve record's index in the layer from 0, hidden ones counted) and the text (its
id, text header u32 0x67; row and curve `ff ff ff ff`); record `14 11 11 11` holds the line
as drawn, u32 0x0C = 4 values from 0x14: both ends as frame fractions from the top-left.
Values are written with 5 decimals, trailing zeros dropped. Proof: `17598552__Figure S3 +
Figure 4` Graph41 rows 9083, 12804, 15929 of `PENTPLAOHL33A` J and K are "(3010, 527.24557)",
"(4065.46, 68423.01474)", "(5074.77, 103645.49901)"; `15485514__Abs_Spectrum_...` Graph5
labels 22 peaks over two layers, curve 0 hidden (row 25 of curve 1 is 215, "215");
`20443906__Figure 6 _ DSC` Graph2 "180.5". A vertical line's `$(name.x1)` and `.x2` are its x
(`21372558__电荷分布Z-q` Graph2 "5.5" and "18"). Parser: `crates/opj/src/graph_points.rs`.
`$(@D,D0)` is the current date; the reader writes the day the graph window was made (f64 at
0x73 of its header), year first, which is the day Origin's stored thumbnails read
(`8161216__Deconvolution_sediments` GreenRiverseddecon and Sinornithosaurusseddecon).

Label variables not decoded and warned: `$(%([Book]FitPeaks1,@WL,...))`
(fit report cells), `%(n,@V"...")`.

**Not written.** The data labels of a whole plot (Origin's plot "Label" tab) are not decoded.
A new point label of the linked kind would need two things that are not established: the id
Origin gives a new text (header u32 0x67, which a new object is written without), and a
`Connectors` node in a window that has none (three files of the corpus have one). Labels made in
Exodus are therefore kept beside the file.

Negative result: `19055200__All_Other_Data_All_Other_Figures_` Graph4 panel B plots
`DMPCMDSData` A against B to E. Origin's thumbnail shows them over 150 to 450 s and 0 to 1;
the stored values are 0 to 12.06 (row 1 is 0.012687372216666883, 0.76124233300001298 / 60:
minutes) and 0 to 42.6 and 0 to 100, while the layer's axes are 0 to 700 and 0 to 1. No record
of the window (curve headers included) holds 60, 1/60, 100 or 0.01 as a double,
and the sheet has no column formula. The thumbnail most likely predates a change of the
columns' units; we draw the values as stored.

## Writing

`crates/opj/src/write.rs` (`ProjectEdit`) edits in place: it keeps the bytes it read, replaces
the records an edit touches and copies every other byte. What has to stay consistent, and the
proof for each rule (counts over the 138 public `.opju` files, `tests/write.rs`):

| Structure | Rule | Proof |
|---|---|---|
| `PrvwOPJU` field | absolute offset of the thumbnail table; moves with every byte inserted before it | 138 of 138 files: the table sits there and the record walk ends 2 bytes before it |
| Thumbnail table | `u64 n`, `u32 0`, `u32 16 n`, n pairs `(u64 offset, u64 length)`; each pair is a PNG inside a window tail, not always in file order; every offset moves | 138 of 138 files, every pair ends in `IEND` |
| Window tail head | `u64 24`, `u64` length of what follows, 8 zero bytes: relative, nothing to fix | all window tails |
| Data record | `u64 24`, `u64` blob length, then a checksum: the blob as little-endian u32 words (the last one padded with zeros), `s1 += w`, `s2 += s1`, both mod 2^32, stored as `s1` then `s2` | reproduced for 31 473 of 31 474 records; the one other (`19055200__SEC_Data_Figure_6_.opju`, blob at 1410605, 77 259 bytes) is also the one blob our encoder writes differently; 52 records hold `22` in all 16 bytes (no length, no checksum) and 1 466 datasets have `00` instead |
| Search index section | `"10_3and\0"`, `u32 1`, `u32 0x4000`, `u64` length; then `10 00 00 00 'aaaa'` and groups `18 00 00 00, u32 kind, u32 count, u32 0, u64 bytes`, each with sorted NUL-ended strings (window, sheet and long names, units); then 24 bytes: `de fa be fa de fa be fa`, the section's absolute offset (moves), the length to the end of the file | the 11 files that have it: `20767290`, `21496582`, `21938902` (2), `22304099`, `22937353`, `23931668` (3), `24147135` (2) |
| End of file | no checksum or length over the whole file | none of the 138 files has one |
| Dataset header | rows u32 at 0x19; first and last used row u32 at 0x1D and 0x21 | first and last follow one of three rules per column: first and last cell with a value (30 129 of 31 158 item blobs), first and last non-empty cell, or the whole column; the writer keeps the rule the column had, and a range it cannot explain stays as it was |
| Worksheet layer header | sheet rows u32 at 0x52; column count u16 at 0x2B and again at 0x151 | the count matches the stored columns in 2 666 of 2 766 sheets; the writer adds or deletes a column only where both match |
| Worksheet column | dataset id u16 at 0x04 (1-based place in the dataset list), designation at 0x11, short name at 0x12 | as read; graph curves name datasets by the same id (y at 0x04, x at 0x23) |
| Column label | raw record holding token-coded text `long \r\n units \r\n comments \0`, then more bytes or `@${` sigils kept as they were | 33 931 raw curve data records (labels) re-encode to Origin's bytes |
| Graph layer header, curve header | token records, as every header (3 937 graph layer headers, 20 616 graph curve headers); no checksum, no length elsewhere | every one re-encodes to Origin's bytes (`graph_write.rs` `graph_records_re_encode_to_origins_bytes`) |
| Text of a graph text, title or legend (annotation block 2) | a raw record `<varint n> <text> 00 0a`: 29 314 of 29 314 such records in the corpus end with the text's NUL; the header holds no length (no offset of the 133 to 161 byte headers matches it in more than 652 texts) | the 24 631 at a layer's top level re-encode to Origin's bytes; a longer text is a longer record and nothing else |
| `.opj` text (annotation header) | u16 at 0x25 is the size of block 2, in 5 398 of the 5 398 `.opj` texts of three characters or more (`6194713__Figure_2_XRD.opj` PDMA: each title and the legend); byte 0x27 is 0 and 0x28 the attachment byte; 4 889 texts are padded with NULs to their size, 1 107 end at their NUL | the writer sets it with the record (`write/graph_edit.rs`) |
| Number of curves or annotations of a graph layer | no layer header byte or u16 equals either count in more than 921 of 4 445 `.opju` and 568 of 1 743 `.opj` graph layers; the lists end with the empty record | why adding or deleting an object is still refused: [saving.md](../saving.md) "Structural edits" |

**Encoders.** `crates/opj/src/encode.rs` follows Origin's own choices: token records reproduce
all 32 992 dataset headers and 38 749 column headers byte for byte; value blobs (codec 05)
reproduce 89 431 blobs of the grown corpus byte for byte, and the one other (the SEC blob
above) decodes to the same cells: from its value 967 Origin takes DFCM where both residues are
equal, and four times where FCM's is smaller, which no rule over the stream's state explains. Not encoded: 1 649 blobs
in codec 04 (texts in a string set), 76 with a layout the writer does not write. The blob rules:
`05 <rows>`; cells grouped by kind, a group of fewer than 4 as single items, 4 or more as one
segment; a run of 4 or more equal cells is a repeat, but a stored piece before it keeps at least
3 cells; two equal cells alone are a repeat of 2; three equal cells that end a segment right
after a repeat (or start it) are a repeat of 3 (31 blobs, e.g. `R4 R3` in
`15275780__24_07_05_Exp3_300mV`); one stored cell is a value code (0x64 for +0,
0x65 for the missing value, else `9n + 8` and the top n bytes), more are FPC at level 12, with
DFCM chosen only when its residue is smaller.

**Forms the writer uses, each one Origin wrote:** a token record for every header; the data
record with length and checksum where the original had one (also where it had the `22`
placeholder), `00` where it had none; four `00` extras for a new dataset (10 529 datasets have
them) and `00` storage and extra for a new column (11 074 columns have them); a label token-coded
as Origin codes it (all 33 931 raw curve data records of the corpus re-encode to Origin's bytes).

**Labels read as tokens since 2026-12-05.** `label_block` in `opju_project.rs` used to read the
first token as a length, which cut a label at its first run of 3 equal bytes and at 127 bytes:
774 of 32 955 corpus columns now read another long name, units or comments (235 long names, 304
units, 144 comments, the rest several at once), all of them longer: `mu = 0.` is
`mu = 0.000000` (fit tables), `2.` is `2.00001666666667` (`21819240__Raman_data.opju`, 262
columns), `[Cr(` is `[Cr(III)]` (`14919799__2025_02_25_Cr_Paper_Iwamatsu_Figures_Final.opju`).
Origin's own worksheet thumbnail of `EukMDSinDLS` (`19055200__All_Other_Data_All_Other_Figures_.opju`)
shows column D's long name as `WM164 DD...`: the new reading `WM164 DDDG`, not the old `WM164 `.

**Not written:** columns in codec 04, complex and computed layouts, cell formulas, text in a
file with the search index (how Origin rebuilds it is not known), a dataset that is not the last
one deleted (every id after it would move, and not every field that holds an id is known).

## Traps already seen

| Trap | Where |
|---|---|
| Version in the header with a decimal comma | 22 of 266 corpus files |
| Strings in a Windows code page, not UTF-8 (`Glättungsfaktor` as one byte for `ä`) | XML after the block, German project |
| The zlib streams in a file are the PNG preview, not project data | every `.opju` |
| A table size read from the file drove an allocation: a misread byte took all memory | `tools/re/fpc.py`, 2026-12-05; every size from a file is now bounded first |
| A raw record of 128k bytes starts with `80` and reads as a token record | window tails, note contents; raw-only slots and a raw retry fix it |
| The first resync point after a blob without a length can skip datasets | `17853876__Figure_4_IOP_origin_flie.opju`; the nearest landing point wins |
| A thumbnail drawn before the data changed | `15300633` Graph8: Origin's points sit at 0.89 times the stored numbers of `Average Values` I and K, which are plain stored numbers; compare shapes and structure, not exact values |
| A raw record of three bytes reads as a classic head when a `0a` stands where its first four bytes point | `20425941__Ultrafastrdynamics_Bi2212.opju` after an edit; window, layer and curve slots no longer try classic |
| Research scripts built on the old token rule | deleted 2026-12-05 (`span.py`, `tokens.py`, `walk_opju.py`, `scan_records.py`, `survey_records.py`, `items.py`, `span_ends.py`); `expand.py` fixed; use `grammar.py` |

Walker bounds (crafted tests in `opju_tree.rs` and `opju_strings.rs`): a token or LZ4 record
expands to at most 64 MiB, an LZ4 size above 255 times its input is refused before any
allocation, every length and count is checked against the bytes left, folders nest at most
64 deep, a varint has at most 10 bytes. Values share the 1 GiB file budget of `blob.rs`.

## Column order

A sheet's column order is the order of the column records in its worksheet layer. It is apart
from the order of the datasets: in 823 of 9 846 worksheet layers of the corpus the two differ
(`11126499__glyceric-acid.OPJ` Data1; `10715905__Fig2b.opju` Book1). Moving a column is moving
its record (`.opj`: the column header and label records; `.opju`: header, storage, label and
extra, as one run of bytes). Not opened in Origin yet.

## Column width

The u16 at 0x4A of the worksheet column header (`.opj` and `.opju`) is the column's width; `0`
stores none. Its unit is a screen pixel of the machine that saved the project: the default width
is 67 at 100 % display scaling and 84, 101 and 134 at 125, 150 and 200 %. Proof: the worksheet
thumbnails of `.opju` files. Over the single-sheet books with at least two different widths, 261
of 299 fit every column edge of the thumbnail within 1.5 px with one factor for the book (the
thumbnail is drawn at half of 100 % scaling, so 67 is 34 px at factor 2 and 101 is 34 px at
factor 3). `19151392__Fig1e，f.opju` Book1 (67, 155: 34 and 77 px) is one. No field holding
the scaling was found, so Exodus takes it from the commonest of the four default widths in the
project. Written and read back in 476 corpus files (`crates/opj/tests/column_width.rs`); not
opened in Origin.

## Hidden columns

A worksheet column is hidden when bit 0x40 of the byte at 0x26 of its column header is clear,
the same bit that hides a curve of a graph; `.opj` and `.opju`. In
`19160428__ErSbTe-graphs.opju` the columns C, F, I and L of `Book1` have it clear (`21`), and
the book's preview shows A, B, D, E, G with those left out. The first column of an analysis
report's curve sheets has it clear too (`01`, width 0;
`10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_truncated_and_fit.opju`, `20394635__data_QCM2.opju`).
Exodus keeps the mark as it is, and clears it in a column it makes by copying another's header.

## Column display format (not established)

The column header holds bytes at 0x1E, 0x1F, 0x25 and 0x26. In the corpus 0x1F is 0 or 3 to 11
in numeric columns, which fits liborigin's "decimals = 0x1F - 3", but no file proves what Origin
shows: `22685540__Hardness 210,211,212 .opju` Book4 C has 3 (no decimals) over values such as
64.9, and no file uses the scientific or engineering codes. Exodus therefore neither reads nor
writes a column's number format. Proof needs a project saved by Origin with known settings.

### The project that would settle it

One new book, one sheet, fifteen columns. Give each column the long name in the first cell of the
table, type the same five values into every column (`0`, `64.9`, `-1234.5678`, `0.000012345`,
`123456789`), then set the column under Column > Properties (double click the header), tab
Properties, Options. Leave the data Type at Numeric and change nothing else. Save the project
twice, as `numberformat.opj` and `numberformat.opju`. This takes about five minutes.

| Long name | Format | Digits | Value |
| --- | --- | --- | --- |
| `auto` | Decimal:1000 | Default Decimal Digits | |
| `dec0` | Decimal:1000 | Set Decimal Places = | 0 |
| `dec2` | Decimal:1000 | Set Decimal Places = | 2 |
| `dec9` | Decimal:1000 | Set Decimal Places = | 9 |
| `sig2` | Decimal:1000 | Significant Digits = | 2 |
| `sig6` | Decimal:1000 | Significant Digits = | 6 |
| `sci2` | Scientific:1E3 | Set Decimal Places = | 2 |
| `sci4sig` | Scientific:1E3 | Significant Digits = | 4 |
| `eng2` | Engineering:1k | Set Decimal Places = | 2 |
| `sep2` | Decimal:1,000 | Set Decimal Places = | 2 |
| `custom` | Decimal:1000 | Custom, format `.3*` | |
| `int` | Data Type `long(4)` | | |
| `float` | Data Type `float(4)`, Decimal:1000 | Set Decimal Places = | 3 |
| `textnum` | Format Text & Numeric, Decimal:1000 | Set Decimal Places = | 2 |
| `untouched` | (no change) | | |

With the two files in the corpus, the header bytes 0x1E, 0x1F, 0x25 and 0x26 of the fifteen
columns can be compared with what Origin was told, and `untouched` shows the value of each byte
when nothing was set. A screenshot of the sheet fixes how each setting is shown.

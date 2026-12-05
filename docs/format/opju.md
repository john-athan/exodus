# The .opju format: what is known

No public reader parses `.opju`. liborigin accepts the header line and then fails;
every other tool found (convert-opju, originpro) drives an installed Origin.
Everything here was read from the corpus (`tools/re/`), and each claim names the
file it was seen in.

## Layout

```
'CPYUA <version> <build>\n'          no '#' and no 'W64' as in .opj; version written in the writer's locale: '4.3268' or '4,3268'
<u8 N> <N bytes preamble> '\n'       preamble holds the project description string (NUL-terminated)
'PrvwOPJU' <u64 LE size S>           S covers 79 % (16 MB project) to 99 % (12 KB project) of the file
  <S bytes: an .opj-style record stream, see below>
<rest>                               offset table (pairs of u64), then <OriginStorage> XML:
                                     analysis operations with their input and output ranges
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
dataset extras. In any other slot a token or LZ4 reading that fails is retried as raw
(`20767290__Origin_dataset_TbAl2Ge2.opju`).

**Names.** `<varint n> <n bytes> '\n'`, the newline also when `n` is 0 (`00 0a`, a graph
layer); a lone `00` without the newline is an absent name (a window label). Names are UTF-8:
`2θ` is `32 ce b8` in `23931668__Scherrer_Analysis_Default_Template.opju`.

**Lists** end with `00` and the classic end mark: `00 00 00 00 00 0a`.

```
datasets until list end, then 00
  dataset:  T header (the .opj column header, 147 bytes or more)
            data: R24 trailer (u64 24, u64 blob length, 8 bytes unknown) or 00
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

## As a project

`ordinate_opj::read_project` reads `.opju` (first line `CPYUA`) through
`crates/opj/src/opju_project.rs`: the walk becomes the `.opj` record types and the `.opj`
decoder reads them with the UTF-8 code page, so workbooks, matrices, graphs (`graph.rs`),
notes and folders come out the same way. What is bridged: the label goes where `.opj` keeps
it (window header 0xC3, layer header 0xD2), its comments line is dropped; a curve's label
block loses its length varint; column values are decoded from the blob and put in place by
column reference; a matrix gets its values as doubles. Two things the `.opj` decoder refuses
are made readable, each with a warning: a column whose dataset is named for another book
(`data6pwaveBB_A` in book `data6pwaveA`, three times in `17713921__Master_Origin_data.opju`)
reads under the book's name; a matrix whose values do not decode (9, none in the corpus
decodes: their blobs have a layout not yet known) keeps its window with empty sheets.

Public corpus: all 138 files open, with 454 folders, 1 759 workbooks, 3 420 sheets,
32 955 columns, 9 matrices (empty), 1 106 graphs (1 507 layers, 6 802 plots) and 16 notes (the
other 138 note records are the Results Log, which is not a window). 337 windows are not in the
project tree (`Table1` in `11181663__LocakThickness.opju`); they go to the root folder.

## Window placement

`ordinate_opj::read_placements(bytes)` (`crates/opj/src/opju_placement.rs`) gives, for every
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
page size in graphs). No z-order field is known (liborigin reads none); the modification date
is the closest stored order. Note state and hidden flag are not located.

## Column values

The value blob after a column header (implemented in `crates/opj/src/blob.rs`):

```
05 <varint rows>                         codec 05; rows equal the header's
<items until the rows are covered>
ce fa                                    right after the last item, nothing between
```

| Item | Cells |
|---|---|
| `ff ff <varint count> <u8 kind> <runs>` | a segment of `count` cells; kind 0 numbers, kind 1 text |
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
`model::MISSING`, as in `.opj`), `Text` when no cell is a number, and `Mixed` otherwise. Every
text in the corpus is ASCII (49 500 non-empty texts); a text with a byte above `0x7F` is a skip
until its encoding is seen.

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
  way (in the project; the validation scan of `opju.rs` still reports them as skips). Left:
  41 with no string set (`14780459__Transport_Data.opju`), 22 whose strings are not ASCII
  (`17864264__carrier_Zenodo.opju`; the strings are probably UTF-8, but the cell decoder keeps
  ASCII only until that is proven).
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

## Traps already seen

| Trap | Where |
|---|---|
| Version in the header with a decimal comma | 22 of 266 corpus files |
| Strings in a Windows code page, not UTF-8 (`Glättungsfaktor` as one byte for `ä`) | XML after the block, German project |
| The zlib streams in a file are the PNG preview, not project data | every `.opju` |
| A table size read from the file drove an allocation: a misread byte took all memory | `tools/re/fpc.py`, 2026-12-05; every size from a file is now bounded first |
| A raw record of 128k bytes starts with `80` and reads as a token record | window tails, note contents; raw-only slots and a raw retry fix it |
| The first resync point after a blob without a length can skip datasets | `17853876__Figure_4_IOP_origin_flie.opju`; the nearest landing point wins |
| Research scripts built on the old token rule | deleted 2026-12-05 (`span.py`, `tokens.py`, `walk_opju.py`, `scan_records.py`, `survey_records.py`, `items.py`, `span_ends.py`); `expand.py` fixed; use `grammar.py` |

Walker bounds (crafted tests in `opju_tree.rs` and `opju_strings.rs`): a token or LZ4 record
expands to at most 64 MiB, an LZ4 size above 255 times its input is refused before any
allocation, every length and count is checked against the bytes left, folders nest at most
64 deep, a varint has at most 10 bytes. Values share the 1 GiB file budget of `blob.rs`.

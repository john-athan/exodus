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

- It opens exactly like `.opj`: `<u32 N> '\n'` + the global header of N bytes (123, or 132 in `15485514__Abs_Spectrum...`) (version
  double 9.6 for build 4.3330 at the same offset as in `.opj`), then the `<u32 0> '\n'` end mark.
- After that, records are **zero-run encoded**, one token after another:

  | Byte | Meaning |
  |---|---|
  | `n` < `0x80` | `n` literal bytes follow |
  | `0x80 \| k`, then `n` | `k + 3` zero bytes, then `n` literal bytes |

  Runs of fewer than 3 zeros stay literal. Found by lining the tokens up against the `.opj`
  column header: every zero gap (3, 3, 9, 7, 9, 6) lands where `.opj` has it.
- A column record is `80 <LL>` + `LL` bytes of tokens + one count byte `n` + `n` literal bytes.
  Correction of the earlier reading: the `LL` bytes end exactly on a zero-run opcode (32 or 30
  zeros, `9d` or `9b`), and the byte after the span is that token's literal count. The expanded
  tokens are the column header: 147 bytes in most files, 149 in `10715905__Fig2b.opju`, so the
  length is not fixed and `LL` frames it (the name is at `0x58`, rows `u32` at `0x19`, value size
  at `0x3D`: all as in the `.opj` column header, and the `.opj` header decoder reads them).
  `n` is 24 or 0, no other value in the 31 631 records of the 138 public corpus files:
  - `n = 24`: the literals are a trailer (`u64 24`, `u64` blob length, 8 bytes that look like a
    checksum), then `'\n'`, then the blob.
  - `n = 0`: no trailer, no newline, the blob follows at once and ends where its own layout
    ends (`ce fa`). Seen in `14780459__Transport_Data.opju`, `17853876__Figure_3_Central_cor...`.
- Blob length checked in `15130472__Figure4_c_.opju` (81 and 80 bytes). The checksum is still
  unidentified.
- **There is no fixed record order after the first column.** Between two column records sit
  either four zero bytes (an empty mask block, 9 782 of 31 216 gaps, measured with `tools/re` style scripts) or an
  attribute record that starts `<varint L> 01 0b 'SYSTEM' 03 00 8e 02 01 ...` (seen in
  `8415267__Data_Rathnarajan_and_...`, with `Fitted Curves Plot`, `FitCurve`, `_Storage_Cell_Ref_Data_`
  strings) and ends `0a 00 00 00`, or `00 00 00 00` after it. The gap's own structure is not
  worked out. The crate therefore finds columns by validating candidates: a token span that ends
  in a zero-run opcode, a trailer `u64 24`, `'\n'`, a blob length that fits the block, a blob that
  ends in `ce fa`. The `80` marker is first-byte only, so candidates are tried at every `0x80`
  byte between records. A record without a trailer (`n = 0`) counts only when its blob decodes
  by the layout below, since nothing else gives its length. Across the 138 public corpus files
  this finds 32 586 column records where walking record after record from the global header
  reaches only 446.
- The expanded header with a canonical encoder (zero runs of 3 or more as tokens, the rest
  literals, `n` after the final run) reproduces the stored bytes for 32 585 of 32 586 record
  heads, so Origin's encoder is that greedy one; the other differs in where a run is cut.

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

Public corpus result (138 files, 32 586 column records): 30 982 columns decode, 19 818
numeric and 11 164 text (51.9 million cells). Left out, with the reason:

| Count | Reason | Seen in |
|---|---|---|
| 1 603 | codec byte `04` | `20425941__MDC_fits_set2.opju`, `10056580__..._truncated_and_fit.opju` `Book1_B@4` |
| 1 | row count in the blob differs from the header (a false record named `\x01`) | `21494326__Fig5_6_7_8_9_11_12.opju` |

- **Codec 04 is open.** Same items, but a kind 1 run holds varints instead of texts: 1 411 of
  the 1 603 blobs parse exactly to `ce fa` that way, 155 more carry kind 0 FPC segments, the
  rest start with single items. The numbers look like positions in a string set stored after
  the blob: `Book1_B@4` above holds `1, 0, 0` and 13 repeats of `0`, and the record after it
  carries `_MSER_STRINGS_PSET` with the one string `Bigaussian`; others hold rising numbers
  (`1, 16, 31, 46, ...` in `17948755__Data_and_Graphs.opju` `Book1_C@3`). Until that string set
  is read, the column is a skip.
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

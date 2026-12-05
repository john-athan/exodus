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
  byte between records. Across the corpus this finds 34 674 column records where walking
  record after record from the global header reaches only 446.
- The expanded header with a canonical encoder (zero runs of 3 or more as tokens, the rest
  literals, `n` after the final run) reproduces the stored bytes for 31 625 of 31 631 record
  heads, so Origin's encoder is that greedy one; the six others differ in where a run is cut.

## Column values: FPC

The value blob after a column header holds the values **compressed with FPC** (Burtscher and
Ratanaworabhan, "FPC: A High-Speed Compressor for Double-Precision Floating-Point Data", IEEE
Transactions on Computers 58(1), 2009). Proven on `15485514__Abs_Spectrum_of_LAB_...opju`: a
wavelength column 190 to 1100 nm decodes to exactly those 911 doubles and ends exactly at the
blob's `ce fa` end marker. Decoder: `tools/re/fpc.py`.

- Per value a 4-bit code: bit 3 picks the predictor (0 FCM, 1 DFCM), bits 0 to 2 the number of
  stored residual bytes (0, 1, 2, 3, 5, 6, 7, 8). Two codes per byte, the first value in the
  low nibble, then the residual bytes of both, little-endian. Residual = value XOR prediction.
- Hash updates as in the paper: `fhash = ((fhash << 6) ^ (val >> 48)) & mask`,
  `dhash = ((dhash << 2) ^ (stride >> 40)) & mask`, table size `2^level`, level 12.
- Blob layout (implemented in `crates/opj/src/blob.rs`): `05 <varint rows>`, then segments
  `ff ff <varint count> <u8 kind> <varint k> [payload]`, then an optional `00` and `ce fa`.
  Kind 0 with `k = 2*count - 1`: `<u8 level>` + FPC stream of `count` doubles (level 12 in
  every file). Kind 1 with `k = 2*count` and nothing after it: `count` empty cells
  (`model::MISSING`). In every complete layout the FPC stream ends exactly on `ce fa`; the
  corpus test asserts that for all of them.
- Corpus result (139 files, one private, 34 674 column records): 15 356 columns decode
  (23.1 million cells); the others are left out with the reason:

  | Count | Reason | Seen in |
  |---|---|---|
  | 13 630 | segment is not `ff ff`: cells stored raw as `00 00 50 <8 bytes>` or `00 00 1a ...` (prefix then 8-byte double), or a `01 00 00` prefix | `10056580__Gtf2b...`, `14016517__Diffusion-related...`, `11043571__Figure_2.opju` |
  | 3 345 | kind 0 with `k != 2*count - 1`: values in several pieces | `11043571__Figure_3.opju` |
  | 1 753 | codec byte `04` instead of `05` (small integer-like columns, `05 ... 04 20 ff ff 20 01 09 01 07 0e ...`) | `11043571__Figure_3.opju` (`Book1_A@2`) |
  | 589 | kind 1 followed by a payload (`cell://...` link strings) | `20425941__MDC_fits_set2.opju` |
  | 1 | row count in the blob differs from the header | corpus |

- Pieces (`11043571__Figure_3.opju`, column `Book1_C`): the header segment says count 290, kind 0,
  `k = 157`. FPC decodes `(k+1)/2 = 79` values, then comes `0c 23 fe af 40` (the byte is `0c` or
  `08`, the other four are the same in every piece of the column), then `<varint k2> <level> <FPC
  stream>` again: 79 + 120 + 81 = 280 values and then `ce fa`, but the header says 290 rows. The
  ten missing cells and the place of each piece are unknown, so nothing is decoded. Open.
- The 13 630 raw-cell columns look like 8-byte doubles with a 3-byte prefix per cell (`00 00 50`,
  `00 00 1a`); not decoded because the prefix meaning is unknown. Open.
- Decoder bounds (each has a crafted-file test): FPC level 1..=24, FPC count at most twice the
  remaining bytes, a segment count at most the rows left, rows at most 2^22 (a run of empty
  cells has no byte cost, so this one is a decoder limit, not a format fact), varints at most
  10 bytes, a blob length at most the rest of the block, a block size at most the rest of the
  file, a span of at most 255 bytes. Above level 16 the predictor tables are sparse so level 24
  does not allocate 128 MiB per table.

## Traps already seen

| Trap | Where |
|---|---|
| Version in the header with a decimal comma | 22 of 266 corpus files |
| Strings in a Windows code page, not UTF-8 (`Glättungsfaktor` as one byte for `ä`) | XML after the block, German project |
| The zlib streams in a file are the PNG preview, not project data | every `.opju` |
| A table size read from the file drove an allocation: a misread byte took all memory | `tools/re/fpc.py`, 2026-12-05; every size from a file is now bounded first |

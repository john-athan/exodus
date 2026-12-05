# The .opju format: what is known

No public reader parses `.opju`. liborigin accepts the header line and then fails;
every other tool found (convert-opju, originpro) drives an installed Origin.
Everything here was read from the corpus (`tools/re/`), and each claim names the
file it was seen in.

## Layout

```
'CPYUA <version> <build>\n'          version written in the writer's locale: '4.3268' or '4,3268'
<u8 N> <N bytes preamble> '\n'       preamble holds the project description string (NUL-terminated)
'PrvwOPJU' <u64 LE size S>           S covers 79 % (16 MB project) to 99 % (12 KB project) of the file
  <S bytes: an .opj-style record stream, see below>
<rest>                               offset table (pairs of u64), then <OriginStorage> XML:
                                     analysis operations with their input and output ranges
```

## The record stream inside PrvwOPJU

- It opens exactly like `.opj`: `<u32 123> '\n'` + the 123-byte global header (version
  double 9.6 for build 4.3330 at the same offset as in `.opj`), then the `<u32 0> '\n'` end mark.
- After that, records are **zero-run encoded**, one token after another:

  | Byte | Meaning |
  |---|---|
  | `n` < `0x80` | `n` literal bytes follow |
  | `0x80 \| k`, then `n` | `k + 3` zero bytes, then `n` literal bytes |

  Runs of fewer than 3 zeros stay literal. Found by lining the tokens up against the `.opj`
  column header: every zero gap (3, 3, 9, 7, 9, 6) lands where `.opj` has it.
- A column header record is `80 <LL>` + `LL` bytes of tokens (the 147-byte `.opj` column
  header, same layout: the name is at `0x58` in 137 of 138 corpus files) + one more literal run
  of 24 bytes (`u64 24`, `u64` byte length of the value blob that follows, 8 bytes that look
  like a checksum) + `'\n'`. `LL` frames it, so a count byte of 10 is never mistaken for the
  `'\n'`: in all 123 files whose first record is a plain column header, the encoded length is
  `LL + 25`. The other 15 files open with a longer record of another kind. Open.
- The blob length was checked in `15130472__Figure4_c_.opju` (81 and 80 bytes). If the
  checksum can be identified, it proves any value decoding right or wrong.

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
- Blob layout so far: `05 <varint rows>`, then segments `<u16 flag> <varint count> <u8 kind>
  <varint k> [payload]`, then `ce fa`. Kind 0: `<u8 level>` + FPC stream of `count` values.
  Kind 1 with nothing after `k`: `count` empty cells (seen at the end of
  `10715905__Fig2b.opju`). But kind 1 can also carry payload: `05 1d ff ff 1d 01 05 22
  'cell://Summary.R1...'` in `20425941__MDC_fits_set2.opju` holds link strings, so kind 1 is
  not simply "empty". `ff ff` is the flag of plain cells; `k` is `2*count-1` (kind 0) or
  `2*count` (kind 1), meaning unknown.
- 81 of 101 corpus files with a standard first column decode completely (all rows, finite).
  Open variants: a `01 00 00` prefix before the first flag, 8-byte cells with no flag
  (`05 07 0d 0c ...`), codec `04` (looks like integers or text), and blobs where the level
  byte is not where expected.
- `05 1d ff ff 1d ...` seen earlier is this same layout (29 rows).

## Traps already seen

| Trap | Where |
|---|---|
| Version in the header with a decimal comma | 22 of 266 corpus files |
| Strings in a Windows code page, not UTF-8 (`Glättungsfaktor` as one byte for `ä`) | XML after the block, German project |
| The zlib streams in a file are the PNG preview, not project data | every `.opju` |
| A table size read from the file drove an allocation: a misread byte took all memory | `tools/re/fpc.py`, 2026-12-05; every size from a file is now bounded first |

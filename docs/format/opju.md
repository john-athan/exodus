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

## Column values

- `05 1d ff ff 1d` is a general object tag, not a compressor header: `05 1d ff ff 1d 01 <u8>
  <len> 'cell://...'` carries strings, `05 1d ff ff 1d 00 <u8> 0c <control> <double> ...`
  carries numbers. Only 11 numeric blobs of that kind exist in the whole corpus, so most column
  values are stored some other way. Open.
- In those blobs the **first value is a literal little-endian double** (127.266 and 1.349 in
  `15130472__Figure4_c_.opju`, 88.93 in `20592622__Lead_Removal_Studies.opju`); the rest is
  bit-packed at about 2.7 bytes per value. Ruled out: deflate, zlib, LZ4 block, LZF, and
  Gorilla XOR coding (MSB and LSB bit order, 5 and 6 leading-zero bits).

## Traps already seen

| Trap | Where |
|---|---|
| Version in the header with a decimal comma | 22 of 266 corpus files |
| Strings in a Windows code page, not UTF-8 (`Glättungsfaktor` as one byte for `ä`) | XML after the block, German project |
| The zlib streams in a file are the PNG preview, not project data | every `.opju` |

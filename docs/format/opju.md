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
- After that, records are **zero-run encoded**: a token is `<0x80 | zeros> <count> <count
  literal bytes>` (`zeros` zero bytes, then the literals). A record ends at a `'\n'` where a
  token byte is expected; the decoded record is padded with zeros to its `.opj` size.
  Checked on the two column headers of `15130472__Figure4_c_.opju`: both decode to 147 bytes
  with the column names at the `.opj` position.
- Each zero-run record is prefixed by `0x80 <u8>`; the second byte is not yet understood (57
  and 63 there; it is not the record length).

## Column values

- Value records in `15130472__Figure4_c_.opju` start `05 1d ff ff 1d 00 11 0c`, then a control
  byte (`e7`, `d7`), then the **first value as a literal little-endian double** (127.266 and
  1.349). Later values are not literal: Origin's own compression, likely XOR or delta against
  the previous value. deflate, zlib, LZ4 block and LZF do not decode it.
- In the 16 MB project only 26 value records carry that prefix (variant `05 1d ff ff 1d 01`),
  so most columns there use another layout. Open.

## Traps already seen

| Trap | Where |
|---|---|
| Version in the header with a decimal comma | 22 of 266 corpus files |
| Strings in a Windows code page, not UTF-8 (`Glättungsfaktor` as one byte for `ä`) | XML after the block, German project |
| The zlib streams in a file are the PNG preview, not project data | every `.opju` |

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

- The decoded `.opju` column header is **not** the `.opj` layout: in
  `15130472__Figure4_c_.opju` the known values sit at other offsets (`fa 00` at 3 instead of 6,
  `21 61 03` at 16 instead of 22). Its fields have to be learned on their own. It holds the row
  count (`18`, 24 rows), the byte length of the compressed value blob that follows (`51` = 81
  and `50` = 80, both checked against the blob) and 8 bytes that look like a checksum of the
  values (`e4 3e 74 f8 c2 5b c5 df`). If that checksum can be identified, it proves any value
  decoding right or wrong.
- Open: in `PAPER BILDER Materialpaper3.opju` (build 4.3380) the first record after the global
  header reads `80 35 03 00 00 81 80 01 fa 80 03 a0 0f ...`; after the `80 35` prefix comes `03`,
  which is not a token. Either the prefix is longer there, or a byte without the high bit is a
  plain literal count. The meaning of the `80 <u8>` prefix is still unknown.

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

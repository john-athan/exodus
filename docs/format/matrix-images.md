# Matrices and image matrices

What a matrix holds, and what an image window is in the corpus. Code: `decode.rs` (values and
positions), `matrix_picture.rs` (pictures).

## Values

| Fact | Seen in |
|---|---|
| A matrix sheet is one dataset named after the window (`Name`, `Name@2`, ...), row-major, row 1 first. Value types: double `0x6001`, float `0x6003`, 32 bit integer `0x6801`, 16 bit `0x6803`, 8 bit `0x6821` | `4012308__data.opju` (`Fig4amatrix`, 1000 x 31), `22643708__AlGaAs_data.opju`, `Ropj__test.opj` |
| The layer header has the column count at 0x2B and the row count at 0x52 | `18378642__Magnon_square_a=350nm.opj` (60 x 19) |
| The XY mapping is four annotations `X1`, `X2`, `Y1`, `Y2` whose text is a number: the positions of the first and last column and row. They may run backwards | `18378642__Phonon_hexagonal_a=350nm.opj` (`X1` 2100, `X2` 400), `22207821__origin_fields.opju` (`Y1` 10, `Y2` 1) |
| Without the four annotations the matrix maps to 1..=n | `22099964__fumonisins.OPJ` |
| A matrix window in image view keeps an `IMAGE1` annotation with a grey ramp. Exodus does not read it | `18378642__Magnon_square_a=350nm.opj` |

## Image matrices

Four matrices of the corpus show an imported picture and hold no numbers. Their window keeps the
picture as a PNG behind the name `LeadBitmap`.

| File | Windows | Picture |
|---|---|---|
| `17879999__TiO2 DHQ 457nm_final.opj` | `MBook1` to `MBook3`, value block one zero int32 | from `TiO2.jpg`, PNG 642 x 643, 8 bit RGB; the layer says 643 rows of 642 columns |
| `20995634__Fig2.opju` | `MBook1` | from `S3-3.png`, PNG 12864 x 9846, 8 bit RGB; the positions run 0 to 12863 and 0 to 9845 |

In the `.opj` the PNG is in the data block of the matrix layer's curve record, after the text
`LeadBitmap|<bytes>|<number>]}`. The first number is the length of the escaped text; the second
is not decoded. The bytes are escaped as text: `\0` to `\9` and `\A` to `\V` stand for 0 to 31,
`\Z` for 0xFF, `\\` for a backslash, every other byte for itself. The escaping is proven by the
CRC of every one of the 73 PNG chunks of `MBook1`; `\Z` is the only value of the 256 for which
they all hold.

In the `.opju` a curve record of the layer holds, after `LeadBitmap`: the bytes `04 03`, a
varint `n`, the byte `02`, then `n` bytes: the unpacked size as four bytes (little endian) and
one LZ4 block that unpacks to the PNG. In `20995634__Fig2.opju`: `n` = 439531, size 829167.

`read_matrix_pictures` returns a picture only when every chunk passes its CRC. A project is not
changed by reading it, and Save keeps the records byte for byte.

`LeadBitmap` also occurs in `22207821__origin_fields.opju` and `23399263__velocity
distribution.opju`, as palette pictures the size of matrices that do have values (101 x 2403,
500 x 500). Exodus draws those matrices from their values and does not read the pictures.

# Graph objects: texts, legends and curves as records

What the writer (`crates/opj/src/write/graph_edit/structure.rs`) relies on when it adds, moves,
resizes and deletes a text or legend and deletes a plot. Everything here comes from surveys of
the corpus (about 5 900 graph layers); nothing comes from a pair saved by Origin before and after
the edit, so the whole of it is "the reader and the records agree", not "Origin agrees".

## A text or legend (annotation)

Records per object, in the layer's list: header, storage (empty), block 1, block 2, block 3
(empty), and two extras (empty). In `.opj` the same without the storage and extras.

| Where | Field | Use |
|---|---|---|
| header 0x03..0x0B | four i16 | rectangle in page units, left, top, right, bottom |
| header 0x13, 0x1B | two f64 | position as fractions of the layer frame; equals the model's x, y |
| header 0x25 | u16 | `.opj` only: size of the text record |
| header 0x28 | byte | attach: low nibble 0 frame, 1 page, 2 axis scales; 0x10 hidden |
| header 0x33 | `r g b 01` | colour (`f7` automatic) |
| header 0x46 | 33 bytes | name, NUL padded; the u32 at 0x67 is a project-wide counter, 0 in 125 texts and 51 legends of 18 files |
| block 1 0x02 | i16 | rotation in tenths of a degree |
| block 1 0x04 | u8 | font size; the model's size is this times the layer factor (f64 at layer header 0x8B), 1 for page-attached texts |
| block 1 0x1A | 4 bytes | fill colour, `fc ff ff ff` none |
| block 1 0x28 | u16 | outline width |
| block 2 | bytes + NUL | the text |

The layer frame in page units is four i16 at layer header 0x71..0x77. The model's position is
`(left - frame left) / frame width`, so a position written is stored rounded to a whole page unit
and reads back rounded.

Sizes of header (111 to 161) and block 1 (62 to 111) vary with the Origin version, so a new
object is a copy of a plain object of the same file (same layer, else graph, else file): storage
empty, block 3 empty, extras empty, not hidden, text without `$(`. The copy's fields above are set;
all others stay as that object has them. No such template: refused.

**Stored position fractions.** Header 0x13 and 0x1B are Origin's copy of the position the rectangle
gives. They equal it in 46 % of the 3 017 sampled texts and legends; the rest differ by a constant:
1 page unit in both axes in 427 (rounding of the frame), 23 and 24 units for 36 legends with a box,
and 6 to 12 units vertically for others, from an earlier layout of the text box (the object's
rectangle grew or shrank after the user placed it). Bit 0x20 of the attach byte is set on every
legend and on 717 of the disagreeing objects, so it does not explain them. Which of the two Origin
takes is not known, so a move changes both by the same step: the rectangle lands where asked and the
copy keeps its offset (before: 17 of 36 text moves and 36 of 53 legend moves refused; now 0).

**Templates.** A new object copies a plain object of the file. When the layer, the graph and the
file hold none of the wanted kind it copies one of the other kind (a text and a legend share the
layout; the bytes that tell them apart are set: attach 0x20, block 1 0x09 = 0x40, fill
`11 00 00 00`, 0x28 = 0xFA for a legend), else a shown axis title (before: 29 of 80 texts and 19 of
27 legends refused for want of one; now 7 and 3). The header lengths seen are 107 to 161 and block 1
62 to 111 bytes, all bytes outside the fields above zero except 0x3F = 0x10, the name at 0x46,
0x29 and the legend bytes; header 0x2A to 0x31 (i16 +a, +b, -a, -b) and block 1 0x12 to 0x15 follow
the text's size and are copied from the template.

Not written: moving a rotated text (anchored at another corner), objects in a group (`.opj`), a
text with `$(`, deleting where point labels make the stored and shown texts differ.

## A plot (curve)

Records per curve: header (515 bytes mostly), storage, data, extra. Deleting removes the four
records. Origin stores no count in the layer header (no u8 or u16 matched the curve count in more
than 921 of 4 445 `.opju` layers). What names a curve by place, and how the writer treats it:

| Names the curve | Treatment |
|---|---|
| legend and text lines `\l(n)`, `%(n)` | lines naming it are dropped, later numbers move down, in every legend and text of the graph |
| axes' automatic colour (first plot) | when plot 0 goes, axes in automatic colour take the new first plot's colour |
| error bars, colour scale, point styles (annotation 0x47), function plots | deleting is refused |
| the layer's only plot | refused |

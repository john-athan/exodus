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

Not written: moving a rotated text (anchored at another corner), a text whose stored fractions
disagree with the model (about a third of the legends: Origin's own copy and the rectangle differ,
which one Origin takes is unknown), objects in a group (`.opj`), a text with `$(`, deleting where
point labels make the stored and shown texts differ.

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

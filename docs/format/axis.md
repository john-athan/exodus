# Axis format records

What the writer (`crates/opj/src/write/graph_edit/axis_edit.rs`) reads and writes for the format
of an axis. Layout found in liborigin and checked on the corpus with
`crates/opj/tests/graph_axis_write.rs` (35 to 40 files, every setter on every axis, read back).

**Axis parameter records.** Each layer holds six records per axis (`layer.axis_params[k]`, k 0 x,
1 y), the same layout in `.opj` and `.opju`:

| Index | Record | Fields used |
|---|---|---|
| 0 | minor grid | 0x0F colour (Origin palette index, 0xF7 none), 0x12 style 0 to 7, 0x15 width u16 in 1/500 pt divided by the layer's element factor, 0x26 shown (0x40 on) |
| 1 | major grid | as record 0 |
| 2, 4 | tick labels, near and far side | 0x0F colour (palette index, 0xF7 automatic: the line's), 0x15 font size (u8, divided by the element factor), 0x25 format: low nibble the kind (0 plain number; other kinds are dates, text, headings), bits 4 to 6 the notation, bit 7 "decimals set"; 0x26 low nibble the decimal places |
| 3, 5 | axis line, near and far side | 0x0F colour (palette index, 0xF7 automatic: the first plot's), 0x15 width of line and ticks, u16 in 1/500 pt before the layer's element factor, 0x25 ticks: bits 4 to 5 major, 6 to 7 minor direction (0 none, 1 in, 2 out, 3 both); 0x26 shown (0x40); 0x4A tick length u16 in tenths of Origin's unit (8 draws as 5 pt) |

Record 5 holds its own colour and width: the frame's top and right lines are not black hairlines.
In 43 of the sample graphs that store a preview the drawn top line is as wide as record 5 says
(median 0.94 of Origin's, 0.65 while Exodus drew every one 1 pt wide), and in most graphs it equals
record 3. The model keeps the opposite line's look only where it differs, so an edit of the axis
takes the whole frame along (`Axis::settle_opposite`), in the window and in the file.

Notation codes (bits 4 to 6 of 0x25): 0 decimal, 1 scientific, 2 engineering, 3 decimal with
thousands separator, 4 scientific with E. Automatic is no stored value. Decimals: `Some(d)` sets
bit 7 and the low nibble of 0x26 (0 to 15), `None` clears them.

**Which record is "near".** The reader draws an axis on the side whose line is shown. The own line
(3) can not be hidden without moving the axis to the other side, so its shown flag is never
written; the opposite line (5) is shown or hidden and the writer checks that the reader then
draws the axis on the same side as before, else it refuses.

**Title size.** Byte 0x04 of the title object's block 1, in points. Where the file stores no title
object for the axis there is nothing to write.

**Divide by factor.** The factor is text in a separate object (`OB`, `OT`, `OL`, `OR`), at most
19 characters (a number as the reader parses it). The writer rewrites that text; it refuses where
the file has no such object, and where the same side has a tick label formula, which scales the
labels too.

**Axis breaks.** A layer's break list holds records of 0x2D bytes (all 407 of the corpus; every
byte outside the fields is 0): 0x02 the axis, 0x0B from f64, 0x13 to f64, 0x1B step after f64,
0x23 percent f64 (the place along the axis), 0x2C minor ticks after. A break added by the writer
takes the automatic place and the axis's step. It is refused outside the axis range, overlapping
another break, or on an axis whose range edit would move a break (the range and scale of an axis
with breaks are refused as before). In `.opju` an empty list is only an end marker (6 bytes), so
a first break is inserted there.

**Reverse** is From and To swapped (`set_axis_range`); the writer refuses it with a break, which
follows the range.

**Proof.** `ProjectEdit::axis_support` dry-runs every setter on an axis and returns the reason each
is refused (`AxisSupport`); the app disables those controls with the reason as the tooltip.
Every setter writes into a copy and `to_bytes` reads the file back and compares projects.
**Axis colours.** Only the 24 colours of Origin's palette are written for a line and its
numbers (no axis record of the corpus holds an RGB value). A title's colour is its title
object's header 0x33 and takes any opaque colour. Changing a line's colour first writes the
present colour into numbers and a title that follow it automatically, so only the line
changes.

**Font.** The u16 at 0x17 of record 2 or 4 names the font of the tick labels
([graph-objects.md](graph-objects.md#fonts)).

**Not established.** Prefix and suffix of tick labels: no tick label record of the corpus
(22 752) holds any text. Not offered.

Not stored: the labels of the opposite side as a toggle,
the shown flag of the own line, a factor or title object where the file has none.

## Tick label angle

The i16 at 0x13 of record 2 (near side) or 4 (far side) is the angle of the tick labels in tenths
of a degree, counter-clockwise, stored from 0 to 3600; -12345 stands for the automatic angle.
Checked against Origin's own picture: `17948755__Data_and_Graphs.opju` Figure7a holds 3400 and
its labels fall by 20 degrees, `18760052__thesis.opju` Graph23 holds 450 and they rise by 45.

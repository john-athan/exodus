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

**Major step.** Layer header f64 at 0x1F (x) and 0x4A (y). On a reversed axis it is negative
(all 335 reversed axes of the corpus, none other): `23984126__Raman TO-TM nova.opju` Graph8 runs
2000 to 100 with -200, and its thumbnail labels every 200. The model holds the size; the writer
gives it the sign of the range.

**Reverse** is two things that cancel. From may lie above To, and a layer header byte holds
Origin's "Reverse" box: bit 0x08 of 0x2D (x) and 0x58 (y). The box mirrors the axis on screen, so
the axis runs downwards when exactly one of the two holds. The model's From and To are as drawn,
so a reader swaps them when the box is ticked, and the writer swaps them back. Ten layers of the
corpus have the box ticked, and nine graphs with a stored preview or data agree with it:
`22010537__MOD_inks.opju` Graph1 (930 to 973, ticked, drawn 973 to 930),
`21913898__Figure.opju` Graph6 (95 to 205, ticked), `17878083__Fig.S8.opju` Graph9 (y -1.2 to 0.1,
ticked), `19550276__Figures_v19.opju` Graph22 (x 2e-12 to 1e-17, ticked: drawn upwards).

A ticked axis also moves the layer's other axis across the frame: Graph6 keeps its y axis in the
right side's records and draws it at the left, and Graph22 keeps a left y axis moved by -100 %
and draws it at the left too. An axis with no labels and both lines looks the same on either side
and is left where its records put it (`22010537__MOD_inks.opju` Graph1). The writer picks records
by what they hold, not by the drawn side. The writer refuses a range change on an axis with a
break, which follows the range.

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

## Right Y axis in one layer (`.opju`)

Origin 2023 and later can give one layer two Y axes with their own scales, without a second
linked layer. Two things say so:

- The plot: bit 0x10 of byte 0x17B of the curve data record (after token decoding) puts it on
  the right.
- The scale: the layer's extra record holds a property `_cart_object`: `05 01`, the
  compressed length (varint, counting the size field), `00`, the expanded size (u32), an LZ4
  block. In the expanded bytes the right axis stands as `00`, From, To, Step, `00 01`, with a
  property tag 0x13 a few bytes on. Each number is a tag 8 + 9n followed by the n highest bytes
  of the f64 (the others are zero); 0x64 stands for a From of zero.

Exodus draws a right axis only where both are there: the bit is also set in layers without the
property, where it changes nothing that was found. Line style, colour, ticks and labels are
those of the Y axis's far side (records 4 and 5), the title is the `YR` object. The scale type
of the right axis is not found in the bytes; it is drawn linear, with a warning when the left
axis is not linear. Proof against the previews: `23257341__D3.opju` Graph1 (-8 to 10) and
Graph4 (0 to 300), `20394635__data_QCM.opju` Graphkin1 and Graphkin2, `23731328__figure5.opju`
Graph4, `19100422__Supplementary.opju` Graph10, `21700028__Figure1_Fvegice.opju` Graph3.
Saving keeps the axis as the file has it; editing it, or writing it into a new graph, is not
done.

## Trellis panels (`.opju`)

The same `_cart_object` property names the columns a trellis plot splits its layer into panels
by: each as a byte 1, a length byte and the dataset name. It is present in three graphs of the
corpus, `18760052__thesis.opju` Graph23, Graph24 and Graph25 (`Book1_B`, `Book1_C`). The panels
are not drawn; the reader says so.

## Exchanged X and Y axes

Bit 0x40 of byte 0x68 of the layer header is Origin's "Exchange X-Y axes": X runs up the frame,
Y along it, and every plot turns with them. Six layers of the corpus have it
(`19151392__Fig4.opju` Graph15, `17598552` Graph21, four `20405232` `*-sandian` histograms).
The model keeps each axis under its own name (`Layer::exchanged`), so an edit of the X axis
writes the X records; the app's hit testing does not know the turn yet.

## Tick label table

Bit 0x40 of byte 0x34 of record 2 sets the labels out in two ruled rows. Eight graphs of the
corpus have it, and every one with a preview shows a table.

| Kind (0x25) | Inner row, at each position | Outer row, once over each run of equal names |
| --- | --- | --- |
| 1, text from a dataset | the column after the named one | the named column: `20995634__Fig2.opju` Graph1 to Graph4, `22010537__MOD_inks.opju` Graph69 |
| 6, column headings, under boxes | the units of each box's column | its long name: `17853876__Figure_4_IOP_origin_flie.opju` IOPgraph, `..._Central_corneal_thickness_origin_file.opju` Graph1 |

Bit 0x04 alone (`19055200__SEC_Data_Figure_6_.opju`) is no table. Not read: the size and angle
Origin gives the inner names to fit their cells.

## Tick label angle

The i16 at 0x13 of record 2 (near side) or 4 (far side) is the angle of the tick labels in tenths
of a degree, counter-clockwise, stored from 0 to 3600; -12345 stands for the automatic angle.
Checked against Origin's own picture: `17948755__Data_and_Graphs.opju` Figure7a holds 3400 and
its labels fall by 20 degrees, `18760052__thesis.opju` Graph23 holds 450 and they rise by 45.
Not established: `17948755__ALD_Growth_rate.opju` Graph1 holds 1100 (the only such value) and
Origin's picture shows about 20 degrees. It is drawn as stored.

## Ticks and labels Exodus does not place as Origin does

- A label formula whose results are not multiples of the step (-1.123, -0.623): Origin may put the
  ticks elsewhere (`18746519__source data.opju` Graph29 labels -1.0, -0.5, 0.0). Its anchor tick
  is not read, and a warning says so.
- Labels too close to show all are thinned to every n-th. A round step stays round where a stride
  under twice the smallest one allows it (0.005 is labelled every 0.1, not every 0.07).

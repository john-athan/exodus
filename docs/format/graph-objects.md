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

Not written: an angle that is not a quarter turn, objects in a group (`.opj`), a
text with `$(`, deleting where point labels make the stored and shown texts differ.

## Text style

Colour is header 0x33. The box is block 1: fill at 0x1A, outline width (u16, points times 500)
at 0x28, outline colour at 0x2A. A record too short for the fill refuses a box (2 of 56 sampled
files). The angle is the i16 at block 1 0x02; the rectangle and the position fractions give the
corner where the text starts, turned around that corner. The writer changes an angle only in
quarter turns, because the rectangle of a text at another angle does not tell the upright size.
A part of a text takes its font from Origin's `\f:Name(...)` escape; the font of a whole
object is a field, below.

## Fonts

A u16 names the font. No list of font names was found anywhere in a file: two of the Times
graphs this was found on (`22077956__layout4.opju`) hold no font name at all.

| Record | Font id at | Two bytes that go with it |
|---|---|---|
| a text, legend or axis title: block 1 | 0x06 | 0x00 |
| tick labels: axis records 2 and 4 | 0x17 | 0x11, which holds the dataset instead for labels read from one |

The layout is the same in `.opj` and `.opju`.

| Id | Font | Evidence |
|---|---|---|
| `0` | the default font, not stored | Arial in most files, see below |
| `0x45B3` (with `0x6E69` mostly) | Times New Roman | 130 files |
| `0x2220` (with `0x6CE9` mostly) | Arial, chosen by name | 108 files |

How the two were told apart:

* **Pictures.** 144 graphs from 144 files, one each, were sorted into serif and not by eye
  before the field was known. All 35 graphs that hold `0x45B3` in a shown text or tick label
  are serif (one of them was first noted wrongly and checked again). 88 graphs hold only `0`
  and `0x2220`: 4 of them are serif.
* **Text box widths.** A text's rectangle is as wide as its font sets it. For plain one-line
  texts, box width divided by font size was compared with the advance widths of the fonts.
  With `0x45B3`, 42 of 48 files fit Times New Roman, none Arial and 6 neither. With `0x2220` all 12
  files with such a text fit Arial's widths (digits, spaces and words). With `0`, 1 809 texts
  give a median error of 0.2 % against Arial.

**The default is not always Arial.** `17568142__Fig1.2.S1.S2.opju` FIG1 and
`19914117__dataset1.opju` Graph36 hold `0` and Origin drew them in Times New Roman;
`19914117__dataset1.opju` Graph1A looks like a Chinese system font. 10 of 190 files with a
measurable text have box widths that fit Times better than Arial with id `0`. This looks like
the author's own default in Origin; where it is stored, if in the file at all, is **not
established**. Exodus draws `0` in the sans family.

**Other ids** name fonts that are **not established**. Exodus draws them in the default font
and warns. The ids are not a CRC, FNV or multiply-and-add hash of the name in 8 or 16 bit text
(tried). The ids the corpus holds, counted over its graphs:

| Id | Texts | Tick label records | Files |
|---|---|---|---|
| `0` (default) | 27 047 | 34 684 | 535 |
| `0x45B3` (Times New Roman) | 2 474 | 1 394 | 130 |
| `0x2220` (Arial) | 542 | 1 340 | 108 |
| `0x3002` | 35 | 13 | 8 |
| `0x51C2` | 0 | 24 | 7 |
| `0x1C01` | 110 | 96 | 4 |
| `0x3312` | 8 | 2 | 3 |
| `0x0641` | 33 | 4 | 3 |
| `0x2C02` | 33 | 24 | 3 |
| `0x3233` | 12 | 6 | 3 |
| `0x3020` | 3 | 0 | 2 |
| `0x197F` | 0 | 1 | 1 |
| `0x1C13` | 0 | 11 | 1 |
| `0x16D9` | 2 | 0 | 1 |
| `0x2C0F` | 3 | 2 | 1 |
| `0x3620` | 0 | 1 | 1 |
| `0x3516` | 1 | 0 | 1 |

The fonts of colour scales, worksheet tables on graphs and 3D axes are not read; they are drawn
in the default font.

**Writing.** A text or a graph that Exodus writes gets the id of its font, and the inspector
changes the font of a text, the legend, an axis title and the tick labels of an axis to the
default, Arial or Times New Roman. Over the corpus 19 231 such changes were written and read
back with nothing else of the graph changed, 1 218 refused, none wrong
(`corpus_fonts_read_back_as_set`). No pair saved by Origin before and after a change of font was
seen, so that Origin opens a changed file with the new font is **not verified**.

## Drawn objects

Annotation kind 0x22 is a line or arrow, kind 0x21 a box (`22871430__6.opju`,
`22932706__fig.6.opju`, `15779140__Force-Deflection-Cyclic.opju`,
`13959907__NF_GapRadDam_Data.opju`; page-attached boxes in `19114867__Urbach.opju`). Block 2 is
empty, in `.opju` written as the empty frame `00 00 00 00 0a`. Block 3 is empty or `01 00`; a
box with a script there is not copied.

| Block 1 of a line (120 bytes) | |
|---|---|
| 0x00 | flags; low five bits are the point count, 2 for a plain line |
| 0x12 | line style code |
| 0x13 | width, u16, points times 500 |
| 0x20, 0x28 | x of both ends, f64 |
| 0x40, 0x48 | y of both ends, f64 |
| 0x60, 0x64, 0x68 | head at the start: code (0 none, 1 filled, 3 open, 7 bar), width, length |
| 0x6C, 0x70, 0x74 | head at the end |

| Block 1 of a box (130 bytes, older `.opj` 94) | |
|---|---|
| 0x00 | 0 rectangle, 2 ellipse |
| 0x05 | outline width |
| 0x08 | line style |
| 0x0A | four f64: x, y, dx, dy as fractions of the frame (attach 0) or page (attach 1) |
| 0x42 | fill colour |

Header 0x6F is the transparency in percent (0 to 100). It sees through a line or arrow as a
whole, through a box's fill but not its outline, and through the fill of a text's or legend's box
but not its outline or letters (`20412964__FIGURE 1.opju` Graph6, two texts with 80 over a fill,
pale in the stored preview; `17948755__Material_characterization.opju` Figure3a, a pale region
with 80; `19343327__Figure 5 - Statistics for stepped leader.opju` Graph1, texts with 80 and no
fill, whose letters are not faded). Exodus writes it from the alpha of that colour; the colours
themselves stay opaque.

An outline stays opaque around its pale fill, except on a box of the second family (kind 0x31):
there it fades with the fill (`20848516__raw data.opju` Graph2, 90 percent, no black edge in the
preview).

A legend that is longer or wider than the page does not make the page grow: it runs off, as in
Origin's preview (`21819240__Raman_data.opju` 350C_Ox), and a note says so.

**Where a plot keeps its transparency is not known.** No curve record of the corpus showed a
field that goes with see-through fills or symbols in the stored previews: no header byte of the
curve records holds percent values in a way that fits, and no preview with an evenly see-through
plot was found to compare against. Exodus therefore writes none: a plot's transparency is kept
only for graphs made in Exodus, beside the file. Header 0x6B repeats the colour of a line (1 466 of 1 582 plain lines); 0x13 and 0x1B repeat the x and y of a box's place.
Box header 0x23 is 0x88 (0x68 in the old boxes), a line's 0x90. Kinds 0x31 and 0x32 are a
second family (quick fits, integration tools) and are not written.

### A new object without one to copy

A new object is a copy of one of the same kind in the file. When the file holds none, the
record is built from what the corpus shows (`graph_edit/shape_record.rs`). Plain objects
compared: 543 lines and 119 boxes in `.opj`, 1 039 lines and 347 boxes in `.opju` (for example
`22871430__6.opju`, `22932706__fig.6.opju`, `19114867__Urbach.opju`).

The layout follows the program version: every annotation of a file has a header of one length,
and no version of the 72 in the corpus shows two. A layout is built only for the lengths a
plain object of the kind was seen with:

| | lines | boxes |
|---|---|---|
| `.opj` | 111, 115, 123, 131, 133, 138, 155 | 103, 111, 123 (block 1 of 94 bytes) |
| `.opju` | 133, 137, 138, 154, 155, 159, 161 | 133, 137, 138, 155, 159, 161 (block 1 of 130 bytes) |

Any other version keeps the refusal. In the 90 file test this leaves 5 of 84 files without
lines and 15 without boxes.

| Bytes | What the corpus shows |
|---|---|
| constant | header 0x23, 0x29-0x31, 0x3F, 0x71; block 1 point count, default head sizes 2500 and 5000, in boxes the factors 1.0 at 0x2A, 0x36, 0x62, 0x66 |
| following a field | rectangle, attachment, colour and its copy, name, box place, transparency |
| identifier | header 0x67, written 0 |
| no known meaning | line block 1 0x01-0x11 and 0x15-0x1F (left unset or set as most records of the layout have them), box block 1 0x01-0x04, 0x07, 0x35, 0x3D-0x41; header 0x89 |

Built against Origin's own, with the object's own fields taken over (`shape_record.rs` test):

| | records | header equal | block 1 equal | block 1 equal but for unknown bytes | block 3 equal |
|---|---|---|---|---|---|
| `.opj` lines | 543 | 500 | 28 | 531 | 543 |
| `.opj` boxes | 119 | 118 | 0 | 80 | 119 |
| `.opju` lines | 1 039 | 776 | 398 | 998 | 784 |
| `.opju` boxes | 347 | 317 | 0 | 102 | 280 |

The remaining differences: headers at 0x89 (233 records), 0x71, 0x75-0x7A; `.opju` box block 1
at 0x46, 0x48, 0x5A-0x5D and 0x72; block 3, which is `01 00` or empty. Origin has not opened a
file with a built record.

## Layer frame and page

The frame is four i16 at layer header 0x71..0x77, the page size u16 pairs at window header 0x23
and 0x25 in units of 72/dpi points (dpi at 0x57). Moving or sizing a frame moves the layer's
objects that are not page-attached: inside the frame they keep their fraction, outside they keep
their distance to the edge. Texts keep their size. Layers with grouped objects are refused. A new
page size changes only the page; the app resizes the layer frames with it.

Adding and deleting layers is not written: which counts and references a new layer record needs
is not known (see [saving.md](../saving.md)).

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

## Tables

A table on a graph is an annotation of kind 0x23 (0x33 alike) named `Table<n>`. Its cells are not
in it: they are the hidden workbook window of the same name (in `20425941__MDC_fits_set2.opju`
the window `Table78` has columns A to C of `cell://` report links). Block 2 is the grid object
(`37 11 11 11`), in an `.opj` as it is and in an `.opju` behind a length prefix with compact
numbers. Read from it (`graph_table.rs`):

| What | Layout | Seen in |
|---|---|---|
| row heights | count, then pairs of row and height in 1/100 grid pixel; row 0 is the grid's own header, not shown. `.opju`: seven-bit varints. `.opj`: u16 count, u32 pairs | `20425941__MDC_fits_set2` Graph14 (row 1 26.08, the others 25.1 px), `21805010__fit calib_METAD1.opj` Graph1 |
| column widths | the same form, right after the rows; column 0 is the row numbers, not shown. A table whose columns were never resized lists only column 0 | Graph14: 150, 167, 167 px; `8161216__Deconvolution_experiments_and_fossils` Black200Cdecon |
| merged ranges (`.opju`) | before the rows: `<2n>`, then `top left bottom right 00` from 1, with a byte 01 before each range after the first | Graph14: the Model, Equation and statistics rows |

The grid is stretched into the header rectangle (page units), each axis on its own: Graph14's
484 by 252 grid pixels fill 7041 by 4077 page units, as its thumbnail shows. A table whose
rectangle lies outside the page is not on Origin's picture (`14780459__Transport_Data` lnR_plot).

Not read: cell fonts, colours, borders and number formats (drawn with Origin's usual look; a
table with a title or unit row is marked approximate), which label rows are shown (taken to be
every label some column has, but not the placeholder title `Enter title here`), merged ranges of
an `.opj` grid. A table whose workbook is not in the file is not drawn.

## Report values in texts

A text on a graph names a value of an analysis report (`docs/worksheet.md`, "Report links") as
`%([Book6]FitPeaks12,@WL,RegStats.C1.N)`: book, sheet, `@WL`, node. With a number format it is
`$(%([Book6]FitPeaks12,@WL,RegStats.C1.SSR), %9.5E)`, C's format. Both are read in
`graph_codes.rs`; the peak analysis graphs of `19114867__PL` (Graph76C to Graph105A) show the
values in Origin's preview. A `$(...)` of numbers and operators only, such as `$(%(1)*1000)` once the plot's name stands for `%(1)`, is computed (`19550276__Figures_v19` Graph_Rxx shows 270). A code whose report cannot be found is left out of the picture and
warned; the stored text is kept. So is `$(@D,D0)`, the date of showing, which no file holds.

Appending one project to another renames windows with an added letter and leaves references as
they were (`19114867__PL`): the table `Table118` on `Graph95A` is the workbook `Table118A`, and
`[Book6]` in its texts is the book `Book6A`. A table takes its graph's letter when no workbook
has the written name. A report link takes a book with one more letter when no report is in a
book of the written name and one such book has the sheet.

The label of a sheet's report, which ties the report to the sheet, stands in an LZ4 block
(`81`, expanded size, stored size) where a repeated run of it can be stored as a copy: the
FitPeaks12 sheet of `Book6A` in `19114867__PL` holds "13:13:10" as "13:" and a copy, and its
label is found only in the expanded block (`report.rs` `packed_labels`).

## Polygons and polylines

Annotation kind 0x23 named `Polygon<n>` or `Polyline<n>`; block 2 is the same in `.opj` and
`.opju` (`graph_poly.rs`). Corners are placed as header 0x28 says (0 layer frame, 1 page,
2 axis scales).

| What | Where in block 2 | Seen in |
|---|---|---|
| line style, width / 500 pt, colour | byte 0x19, u16 0x1A, colour field 0x1C (`fc ff ff ff` none) | `16882143__F5_A.opj` Graph2 |
| polygon fill | record `12 11 11 11` at 0x34, colour field at 0x40 | `19114867__PL` Graph136: see-through orange and violet |
| polyline arrow heads | record `16 11 11 11` at 0x34; at 0x54 (begin) and 0x64 (end): code byte (the next three are not set), width, length, as for lines | `19818494__Hydrogenolysis-PG_Data` Pd_Mo_160C_190C |
| corners | after the tag `14 11 11 11`: u32 count at tag + 16, then `(x, y)` f64 pairs | `19151575__Fig4` Graph2 |

Arrow head codes: 0 none, 1 filled, 2 chevron (LabTalk's `arrowhead` shapes; the preview of
`14919799__2025_02_25_Cr_Paper_Iwamatsu_Figures_Final` Graph2 shows the V). Codes 11, 12 and 13
occur only in `.opj` files without previews; they are drawn filled and warned.

A bracket (`Bracket`, `67 11 11 11`) has the style, width and colour at the same places. The
u16 at 4 is 0 (`20412964__FIGURE 1` Graph6, three) or 3 (`22852285__Static_mechanical_tests`,
495); both hold the bar's y at 0x30. The two feet are counted (u32 2) and stored as `(x, y)`
pairs at 0x40 for kind 0 and at 0x58 for kind 3. It is drawn as leg, bar, leg; the stars over
it are ordinary texts. A bar between its feet, as a bracket on its side might store, was not
seen and is refused.

A polyline is drawn as its straight pieces. A polygon white in both line and fill is not drawn
and stays reported: `19533297__BandAlignment` Graph12 shows such polygons in colour.

Figure editing does not write either kind: a change to a polyline's piece is refused, and a
polygon cannot be picked.

## Reference lines (`.opju`)

The reference lines of the axes and the shading between them are not annotations: the `RLX1`,
`RLY1` objects of a layer are only their labels. The lines are in the layer's extra record,
entry `_cart_object` `05 01 <varint stored> <u8> <u32 expanded>` and an LZ4 block. In it each
line is a record `<length> <tag> 04 <tag> 01 04 80 02 c0 01 ... f8 00 00 03 04` followed by:

| Field | Form |
|---|---|
| line style | varint; 0 solid, `0x40000` and `0x2000000` dashed |
| line colour | varint: palette index, `0x01BBGGRR`, or `fffffff7` automatic |
| line width | varint, 1/500 pt |
| own format | u8, 1: the line is drawn; then up to 4 zero bytes |
| value | tag `9 n + 8` and the top `n` bytes of the f64; `64` or nothing for 0 |
| (unknown) | varint |
| shaded up to | zigzag varint: index of a line of the same axis, -1 none |
| opacity | u8, 0 to 255 |
| fill colour | varint, as the line colour |
| kind | u8: 2 axis begin, 4 axis end, 0 the user's |

Then `.. 00 03 "All" 00`. The begin and end lines start each axis's list. Lines without a
format of their own are not drawn (none of them shows in Origin's thumbnails). Proof:
`22004599__hydrualic_gradient.opju` Graph2 (0 to 30 red, 30 to 100 blue, opacity 25),
`17864264__carrier_Zenodo.opju` Graph35 (two shaded windows) and Graph68 (dashed blue line at
15.8), `24531040__09_doksuri.opju` Graph1. Read as shapes anchored to the axis values; where
they are stored in `.opj` is not known.

A line across the layer, and a shading that ends at the axis's begin or end, stands on the frame:
the model holds it as an infinite value, so a later range edit does not move it.

## Linked labels

A column's long name, units or comments may be a link to a label of another column of the same
sheet: `cell://B[L]`, `[U]`, `[C]`. Axis titles (`%(?X)`, `%(?Y)`) and legends show the label it
points at (`24685760__average_data_zenodo.opju` Graph2); the worksheet keeps the link.

## Labels of straight lines

A straight line (`vline`, `hline`) may carry a text named after it (`vline1Text`, content such as
`$(vline1.x1, x)`). Bit 0 of byte `0x19` of the text's first block hides it: `22852285` Stepped
graphs and `21372558` Graph2 show no label in their previews, `19114867__Urbach.opju` Graph2 and
`14780459` Graph9, with the bit clear, show theirs.

## Embedded pictures

Annotation kind 0x23 named `EMF<n>`, `BMP<n>`, `DIB<n>`, `CVIMG<n>` or `LaTeX`; on a layout
page block 1 byte 0 is 4 (bitmap) or 7 (metafile). What block 2 holds is told by its first
bytes (`picture.rs`). The place is the header rectangle in page units.

| Block 2 begins | Holds | Seen in |
|---|---|---|
| `01 00 00 00`, ` EMF` at 40 | a whole enhanced metafile, nothing before or after | `15110945__XRD` Graph4 |
| `28 00 00 00` | a device independent bitmap without its file header; 32 bits may name the usual colour masks | `19533297__BandAlignment` Graph12 |
| `6e 11 11 11` | a pasted picture: a PNG somewhere in the record, or at 0x100 behind a header whose u32 at 0xE0 is 0x1002 (a JPEG file) or 2 (pixels) | `19114867__PL` Graph143, `21510529__Origin data` Graph7, `20829855__Origin data` Figure5Graph |
| `71 11 11 11` | a formula: its LaTeX source, then MathJax's SVG with a u32 length before it | `20328786__DATASET SOLMAT` Graph2 |

Plain pixels (flags 2): u32 height, width, channels and row bytes at 0xE4, 0xE8, 0xEC and 0xF0;
rows from the top, blue first. PNGs up to 9648 x 7385 occur (`20394635__data_QCM2`); such a one
is reduced to 4 Mpixel while it is decoded.

**Metafiles** are played by `emf.rs` into paths, texts and bitmaps in the device pixels of the
header's frame. Every EMF+ stream of the corpus is "dual", with the same drawing in plain
records, so the EMF+ comments are passed over. A picture with a clear ground is drawn there as
two bitmaps, `SRCPAINT` of a black and white mask and then `SRCAND` of the picture
(`19550276__Figures_v19` Graph2): white is let through, which is exact over a white page. Text
is placed word by word at the advances the record stores, so it sits where Windows put it
whatever font is at hand. Records that are not played are named in a warning.

**Formulas.** The SVG (`svg_in.rs`) is outlines in `<defs>`, placed by `<use>` in groups with
transforms, and `<rect>` rules. It names no colour and Origin's preview shows it black, though
header 0x33 of `20328786__DATASET SOLMAT` Graph2 says red.

Not read: a graph window placed on a graph page (`19151392__Fig1e，f` Graph10), and a
progressive JPEG.

## A text scaled down as a whole

A line written entirely at a smaller size (`\p32(350 Hz)`) keeps the baseline of the object's
own font size, so it stands at the foot of its rectangle (`18746519__source data.opju`
Graph28). Five texts of the corpus are such lines.

## An empty layer over a picture

`19914117__dataset1.opju` Graph34 has a second layer without plots over the picture of the
first; its preview shows none of that layer's axes. Which byte hides it is not found, so the
reader warns.

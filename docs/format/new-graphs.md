# New graph windows

How `ProjectEdit::add_graph` (`crates/opj/src/write/newgraph.rs`) writes a graph the file does
not hold. Ids, the folder tree entry, offsets and the thumbnail table are as in
[new-windows.md](new-windows.md).

## The copy

There is no built-in template. The new window is a copy of a 2D graph window of the same file,
and every field the writer understands is set from the wanted graph. Every other byte stays as
the copied window has it. Candidates are 2D graph windows with no polar axes or colour scale
(every layer of the new window is a copy of the first layer of the candidate); an exact layer count, titles and a legend, and few objects
rank first, and up to eight are tried.

| Part | From |
|---|---|
| Window header: page size, name, ids, dates, long name | the wanted graph |
| Layer header: frame, ranges, scales, major step, minor ticks, element factor 1, layer id | the wanted graph |
| X and y axis records: lines, ticks, position, labels, categories, grids, colours | the wanted graph |
| Axis breaks | none |
| Z axis records, layer storage, layer tail | the copy |
| Annotations | the copied layer's hidden page state, then titles, legend and texts built from objects of the file |
| Curves | one record per plot and error bar, copied from a curve of the same file |
| Thumbnail | none |

A window without a thumbnail ends in an empty raw tail record and has no entry in the
thumbnail table. The corpus stores graph windows that way: of the graph window tails of every
third corpus file, 979 hold a PNG and 39 are empty. The copied window's thumbnail would show
another graph, so it is never kept.

The hidden annotations kept from the copied layer are `3D`, `_202`, `_203`, `_206`, `_208`,
`_220`, `_226`, `_231`, `_232`, `__BCO2`, `__FRAMESRCDATAINFOS` and `__LayerInfoStorage`; none
names a book. Every other object of the copied layer is dropped.

A title is copied from an axis title object of the same name (`XB`, `XT`, `YL`, `YR`), the
copied layer's first. Old `.opj` files store these with a 26 byte first block; their text,
size, colour and place are all the writer sets there. A legend or free text is copied from a
plain text, legend or title of the file.

A numeric axis with names at chosen values (`Categories::AtValues`, Origin's tick-indexed
labels) is written as the reader found it: byte 0x1F of the tick label record is 0x16, u16
0x23 the dataset of the names, the type in 0x25 is 1, and a hidden object of kind 6 named
`_XBUserTicks` (`_YLUserTicks`) holds in its first block the dataset whose values are the
tick places. The writer builds that object on a copied text object's framing. Both columns must
be on one sheet. Proof of the layout: `19055200__SEC_Data_Figure_6_.opju` Graph1, the only
file of the corpus whose tick places the reader resolves (four graphs, each on the top axis of
an empty layer). On a bottom axis with plots it is read back here and not yet seen in Origin.
The far side is refused. `tests/new_graphs.rs`: 44 written, 8 refused for want of a copy, 0 wrong.

## Linked layers

A graph layer header holds these fields, read from the corpus (graph windows fully decoded,
5 444 layer rows):

| Offset | Meaning | Seen in |
|---|---|---|
| 0x2E, bit 0x08 | X axis linked 1:1 to the parent: in 320 of 321 `.opju` and 39 of 39 `.opj` layers with value 9 the two X ranges are equal | `20181598__I-V.opju` Graph1, `5771137__SP_20171121_1-800eV_positions.opj` Graph7 |
| 0x67 | unit of the frame: 0 % of page, 6 % of the linked layer (490 of 535 linked `.opju` and 87 of 110 linked `.opj` layers) | `14919799__2025_02_25_FigureForSupFinal.opju` FigS7 (0) and FigS5 (6) |
| 0x71 | frame in page units, also for linked layers | |
| 0xAB | number of the parent layer from 1, 0 for none; it always names an earlier layer | the files above, layer 2 |
| 0x101 | unique id of the layer | |
| 0x12D | number of the layer in its window | |

Bit 0x40 of 0x2E is set on some linked layers (`18163766__Fig.4.opj` Graph1, value 65); its
meaning is not known and it is not written.

`add_layer` appends a copy of one of the window's layers and sets it like a layer of a new
graph; `delete_layer` removes the last layer (refused while another layer's text names its
plots). Both read the file back and compare. When the new layer takes curves over, the legend
of its parent is rewritten and the old lines of those curves, which are no longer shown, go.
Test: `crates/opj/tests/layers.rs`. Over 321 corpus files with a graph (7 `.opj`, 314 `.opju`,
files up to 40 MB): layers added 6 `.opj` and 639 `.opju`, refused 10 and 146, wrong 0; removed
6 and 639, wrong 0; new double Y and four panel graphs 242 and 247 each written, refused 79 and
74, wrong 0. Refusals: a search index the writer cannot update, no axis title object or curve
to copy, and read-back differences (factor, label position, axis side, name case, sample
length). Origin itself has not opened a file written this way.

## Refused

Before anything is written, with the reason:

- no 2D graph to copy;
- no curve to copy for the plot type (line, scatter, column, bar and area records serve each
  other; a box chart needs a box chart);
- no error bar curve of the same direction (233 is an x error, 231 a y error);
- no axis title object of the wanted side;
- function plots, colour maps and heatmaps, polar axes, pictures, colour scales, single point
  styles, text at an angle other than a quarter turn, formula tick labels, date axes, names
  given directly or by matrix cells as axis labels, transparency;
- a drawn line or box when the file holds none of its kind to copy (33 of 157 corpus files
  refuse for a line, 7 for a box);
- an axis or grid colour outside Origin's 24 (the first plot's colour is the automatic one);
- a plotted column of a dataset without a worksheet window;
- the cases [new-windows.md](new-windows.md) refuses for any new window (a name search index
  and others). Books of datasets without a window are not refused: their ids are positions
  after the notes, and nothing in the file holds them.

## Drawn objects and turned texts

The window is written without them, then each is added as it is to a graph the file held
(`add_shape`, `set_text_place`, [graph-objects.md](graph-objects.md)), and the result is read
back against the wanted graph. The tick label angle is set in the copied axis record
([axis.md](axis.md)). `tests/new_graphs.rs` over 157 corpus files: drawn objects 6 written,
151 refused, 0 wrong; turned text and angled labels 123 written, 34 refused, 0 wrong.

## The check

The written file is read back. The new graph is compared with the wanted one field by field
(`graph_differs`); fields the file stores rounded match within that rounding (page units,
1/500 pt, whole font sizes). A field with no stored form of "automatic" takes what the file
holds: the major step (the app sends the step it draws; else 1, 2 or 5 times a power of ten),
the title distance, the decimal separator. Every other window must compare equal to the
model, and the records of every other window must be byte for byte the ones before.

## Measured

`crates/opj/tests/new_graphs.rs`, over corpus files of at most 8 MB that hold a worksheet
window with two number columns: 7 `.opj` and 100 `.opju` files, a line, scatter, line and
symbol and column graph each.

| | written | refused | wrong |
|---|---|---|---|
| `.opj` | 28 | 0 | 0 |
| `.opju` | 316 | 84 | 0 |
| scatter with y error bars | 8 | 69 | 0 |

The refusals are, most often: no 2D graph to copy, a file ending in a search index, and for
error bars no error bar curve to copy. Origin has not opened any of these files: there is no
`tools/oracle.sh` in this repository, so the proof is Exodus's own reader.

# Curve header: plot type, line, open symbols, hidden plots, added plots

What the writer (`crates/opj/src/write/graph_edit/plot_edit.rs`) reads and writes besides colour,
width and size (those are in [graph-objects.md](graph-objects.md) and `docs/saving.md`). Surveyed
on a 137-file sample of the corpus (13 000 curves); nothing here comes from a pair saved by Origin
before and after an edit, so the proof is "the reader and the records agree", not "Origin agrees".

| Field | Where | Values |
|---|---|---|
| Plot type | curve header 0x4C | 200 line, 201 scatter, 202 line and symbol, 203 column, 204 area, 215 bar (others: stacked, box, colour map, error bars 231, 233, 254) |
| Connection | 0x11 | line kinds: 0 none, 1 straight, 2 and 3 segments, 8 B-spline, 9 spline, 11 to 14 steps, 15 Bezier. Scatter plots store 0 (797 of 797); columns store 0x60 or 0x61 (75 and 86 of 161) |
| Symbol shape | 0x17 | lines and areas store 0 (4 511 of 4 511); scatter and line and symbol plots 1 to 20 |
| Interior | 0x18 | 0 solid, 1 to 7 open (the reader's "hollow"), 8 to 11 half filled |
| Inside of an open symbol | 0x12E, colour field | `f7 ff ff ff` automatic: left empty |
| Edge of an open symbol | 0x136 | percent of half the size, `ff` the usual thin edge |
| Colour | 0x16A line, 0x132 symbol | a scatter plot is drawn in 0x132 unless automatic, every other type in 0x16A; the writer sets both on a type change |
| Fill | 0xC2 colour field, 0xCE pattern | read for columns and bars; 0, 1, 4 mean plain |
| Show | 0x26 bit 0x40 | clear: kept in the layer, not drawn (hidden plot) |
| Datasets, rows, offset | 0x04 y id, 0x23 x id (0: row number), u32 0x07 and 0x0B rows (end 0: all), f64 0x1CA | |

**Type change.** The writer sets 0x4C and the fields above so that the plot keeps its colour, width
and dashes, and derives the model's new style by running the reader's own function on the patched
bytes (`graph.rs` `derive_plot_style`). The window follows one rule for the same change
(`exodus_model::plotkind::restyle_for_kind`); when the two disagree the edit is refused with the
field named. A column's connection byte is copied from a column of the file, else 0x61.

**Curve records.** In `.opju` a graph curve is header, storage (empty in 3 652 of 3 801 sampled line
curves), data and extra. The data record is a 493 to 2 400 byte token block of style settings,
present in every curve and identical for plots of one layer; it holds no dataset id. A plot added
copies the storage, data and extra records of the layer's last plot of the prevailing type and
sets the header fields above. In `.opj` a curve is header and data.

**Hidden plots.** 2 170 of 112 755 corpus curves. The reader keeps them as `Decoded::hidden_plots`
(curve place, number of plots drawn before it, the plot as it would read) and drops what decoding
them would warn about. Showing sets the bit; hiding clears it. The reader leaves a hidden plot's
error bars out and renumbers `\l(n)` and `%(n)` in legends of the layers, so the writer shows the
legend text renumbered and refuses only where that empties a legend, where the layer styles single
points (they name curves by number) or has a colour map, and where a plot with error bars shares
its data with a drawn plot. Showing a plot with error bars is refused (they would come back).

## Error bar curves (types 231 and 233)

An error bar is a curve of its own; its x dataset (0x23) names the y dataset of its plot. Its
own style:

| Offset | Field | Seen in 988 error curves of 102 files |
|---|---|---|
| 0x15 | u16 line width, 1/500 pt | 250 (0.5 pt, Origin's default) in 451 |
| 0x19 | u16 cap length, 1/500 pt | 4000 (8 pt, Origin's default) in 696 |
| 0x16A | colour, `f7 ff ff ff`: the plot's | automatic in 829, black 42, red 22 |

Both sizes are drawn times the layer's element factor. Proof of the colour:
`20623862__Fig. 1a.opju` Figure1a stores automatic, red, black and black for the bars of its
black, red, blue and green plots, and Origin's thumbnail shows grey bars on the blue and green
points and red ones on the red.

## Box charts

A box chart curve (type 206) stores what it draws in its data record, not in its header. After
the tag `75 11 11 11` stand a u16 count, a u16 one, a u32 size and that many bytes of percentile
symbol settings, then `01 00 00 00`, `00`, a u32 item count (2 to 4) and `02 00 00 00`, a range
code and a type code. Records without these items are drawn as a plain box. Those of them with the shortest
symbol list (size 0x2c: `17853876__Figure_4_IOP`, `23487298__FA_AA`) keep the colour of
coloured lines, and are warned. Origin's preview of some `23487298__FA_AA` graphs shows mean lines with error bars
instead; the setting that says so is not found.

| Range, type | Drawn as | Seen in, against Origin's preview |
|---|---|---|
| any, 3 (fill set) | column to the mean, whisker mean + SD (divided by the count) | `15300633__Carbon_Trends_Paper_Data` Figure5a, Figure5c |
| any, 3 (no fill, `fc` at 0xC2) | the values | `22937353__AchE_docking` Graph34 |
| 0, 0 | the values | `22937353__AchE_docking` Graph27 |
| 0x14, 0 or 8 | mean symbol with SD whiskers | `17948755__Data_and_Graphs` Figure7e |
| 1, 0 | box | `17864264__carrier_Zenodo` Graph65, Graph66 |
| other, 0 or 8 | mean symbol | `17948755__ALD_Growth_rate` Graph1 |
| 5, 1 | box, whiskers at mean +- SD | `23946069__Electrical_parameters` Graph1 |
| other, 1 | box, whiskers within 1.5 IQR | `11234499__Figure_3_ALL_Parameters`, `17864264__carrier_Zenodo` Graph54 |

**Percentile rule.** The byte at 380 of the data record says how a percentile between two values
is taken. 0 is Origin's default, empirical distribution with averaging: the preview boxes of
`20412964__FIGURE 1` Graph1A, `17853876__Figure_4_IOP` IOPgraph and `17864264__carrier_Zenodo`
Graph66 fit it, and it is what most small boxes of the corpus fit when the candidates (empirical,
with averaging, nearest, weighted average right and left, Tukey's hinges, linear) are compared.
1 is "weighted average right", position `(n + 1) p`: `20328786__DATASET SOLMAT` Figr and Graph27,
the only graphs that store it. Another value is warned on a box.

**Drawing choices that are ours, read from previews.** A turned category label that would leave
the page is broken at the space nearest its middle, as `20412964__FIGURE 1` Graph1A shows (when
Origin breaks a label is not read), and the page grows for a broken one that still hangs over. An x axis
stored far off the frame is drawn at y = 0 when that lies inside the frame (Graph1A stores -7.5;
what the number means is not known: Graph2A of the same file has its axis near 0.18). A y axis
stored far off stays on the frame (`22089154` P_gsdbr1), and a turned text beside it moves clear
of the tick labels.

Each of these is warned. Not decoded: whether values are drawn over a box (no byte of the
curve header or data record separates the graphs that show them, such as
`11234499__Figure_3_ALL_Parameters` Graph1 and `15110945__UPS`, from those that do not, such as
`17864264__carrier_Zenodo` Graph54), the mean mark, the line joining means (header 0x11 bit
0x01 is set in the graphs of `17948755` that show it, but the plots it joins are not read), the coefficient of an SD whisker (the legend of `23946069` says 2 SD, its
preview shows 1), and Origin's sideways spread of values (ours is fixed by row).
A filled box whose colour is automatic is outlined in black.

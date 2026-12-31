# Curve header: plot type, line, open symbols, hidden plots, added plots

What the writer (`crates/opj/src/write/graph_edit/plot_edit.rs`) reads and writes besides colour,
width and size (those are in [graph-objects.md](graph-objects.md) and `docs/saving.md`). Surveyed
on a 137-file sample of the corpus (13 000 curves); nothing here comes from a pair saved by Origin
before and after an edit, so the proof is "the reader and the records agree", not "Origin agrees".

| Field | Where | Values |
|---|---|---|
| Plot type | curve header 0x4C | 200 line, 201 scatter, 202 line and symbol, 203 column, 204 area, 215 bar (others: stacked, box, colour map, error bars 231, 233, 254) |
| Connection | 0x11 | line kinds: 0 none, 1 straight, 2 and 3 segments, 7 and 10 Modified Bezier and Akima Spline (which is which is not known; both drawn as an Akima curve, as the previews of `19979908__1-Closing Ovalisation Curves` and `20356360__DATA` fig7 show), 8 B-spline, 9 spline, 11 to 14 steps, 15 Bezier. Scatter plots store 0 (797 of 797); columns store 0x60 or 0x61 (75 and 86 of 161) |
| Symbol shape | 0x17 | lines and areas store 0 (4 511 of 4 511); scatter and line and symbol plots 1 to 20 |
| Interior | 0x18 | 0 solid, 1 to 7 open (the reader's "hollow"), 8 to 11 half filled |
| Inside of an open symbol | 0x12E, colour field | `f7 ff ff ff` automatic: left empty |
| Edge of an open symbol | 0x136 | percent of half the size, `ff` the usual thin edge |
| Colour | 0x16A line, 0x132 symbol | a scatter plot is drawn in 0x132 unless automatic, every other type in 0x16A; the writer sets both on a type change |
| Automatic colour | `f7 ff ff ff` | black for lines and symbols, wherever the plot stands in its layer (`21494326__Fig5_6_7_8_9_11_12` Fig9, second of three; `21966320__ProteinDenat_Analysis` Graph6, eighth). Not established for columns, bars and boxes, which warn |
| Scatter edge without colour | 0x132 byte 0 `fc` | the symbols are drawn all in the colour at 0x12E (`19160474__DySbTe_graphs` Graph2) |
| Fill | 0xC2 colour field, 0xCE pattern | read for columns and bars; 0, 1, 4 mean plain |
| Show | 0x26 bit 0x40 | clear: kept in the layer, not drawn (hidden plot) |
| Datasets, rows | 0x04 y id, 0x23 x id (0: row number), u32 0x07 and 0x0B rows (end 0: all) | |
| Sampling interval | with x id 0, row `i` stands at `first + i * step`: f64 0x25 and 0x2D of the y dataset's header, 1 and 1 (row numbers) unless "Set Sampling Interval" was used | `23333679__Bi2Se2Te` xx_77K (0.0163, 4.9e-6), its preview's 1/B axis; `23820352__TBD2itcB` B8ITBD2CCBBASE (5, 7.67 over 337 rows, the 2 580 s of the raw trace) |
| Loose dataset | a y dataset without `_` that no matrix window holds: a curve of it draws its stored values over those of its x dataset, a second loose one (`Clipb1` over `Clipb2`, `22131617` Graph1H), or with x id 0 along the sampling interval; kept as a `FunctionCurve` whose formula is the name | the baselines of the `RawITC` graphs of `23820352` and `16814276`; on `TBD2itcB` it runs along the trace |
| Offsets and factor | f64 0x1AA added to x, f64 0x1C2 multiplying y (0: none), then f64 0x1CA added to y | `22131617__All plots` Graph2B lays five runs side by side by 0x1AA (31, 90, 0, 119, 62 s), as `15779140__Force-Deflection-Cyclic` does; `19114867__Urbach` Graph11 stores factors near 0.0137. No x factor is read: no corpus file has one that is not 1 |
| Follower of a plot group | a curve with bit 0x10 of byte 0x06 (bit 0x20: head of the group) and x id 0, under a head that names an x, is read against the nearest X column left of its y | `5082192__3._Figure_4_DSC` TgPEO columns E and H; `24685760__average_data_zenodo` Graph15, whose preview takes x from column P, not the head's B |
| Category rows without name and value | take no place on the category axis where the stored axis ends at the count of the other rows (single rows between groups only); else they stay as gaps | gaps kept: `22106814` Graph16; a run of empty rows ends the list: `18760052__thesis` Graph20 |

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

A hidden box chart keeps its place on the category axis, and its name: `22106814` Graph9 and
Graph16 set their groups apart so, and `17948755` Graph3 puts its last box at the ninth
position (`Plot::skipped`; boxes and names both count by `Plot::box_columns`).

A plot can be read and still draw nothing: its columns store no values (`20339374__Figures 1-3 and 7+8 MALDI` Graph3, one row per column, where the preview draws spectra), or every point lies off the axes. Both are said in a note on the graph.

## Error bar curves (types 231 and 233)

An error bar is a curve of its own; its x dataset (0x23) names the y dataset of its plot. A
legend entry that names the error bar's curve takes that plot's sample (`20767290` Graph11,
plot 30 "Cp(T)"). Its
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

## Area fill and bands

| Offset | Field |
|---|---|
| 0x1C | bit 0x02: the area under the curve is filled; bit 0x01 draws drop lines ("Drop lines"), 0x04 is not read (warned) |
| 0x1E | bit 0x40: fill to the next curve of the layer; else bit 0x04: close on the straight piece between the two ends; else fill to zero |
| 0xC2 | fill colour; `f7` the plot's |
| 0x11E | u8 transparency of the fill, 0 to 255 |

Proof: `19055200` background panels (area plots to zero), `20812208__Figure_2.opju` Graph8
(to the next curve), `23111554__Fig8.opju` Graph2 and Graph61 (baseline at -0.33, no fill to
zero in Origin's thumbnail: closed on the ends). To the next curve, outside its x range the
area goes down to zero; where the next curve coincides with this one, or there is none, the
fill goes to zero (`21494326` Fig8); a next curve that is an error bar gives no fill
(`18746519` Graph32).

An error bar curve with the same switch is a filled band from y - error to y + error, and with
the line colour `fc` no bars are drawn (`24685760` Graph2, `19114867__PL` Graph130A,
`18746519` Graph32). Open: an automatic fill colour with transparency shows paler in some of
Origin's thumbnails than here (`19114867__PL` Graph130A).

## Stacked columns

A column plot (type 203) with bit 0x80 of 0x38 stands on the columns below it, like type 213.
On a stacked column, bit 0x80 of 0x37 shows each row's stack in percent of its total, positive
and negative values apart. Proof: `24713672__XPS_AC_second_wash.opju` Graph1 and Graph2 (203,
both bits), `17853876__Figure_6_Keratinization_origin_file.opju` (213, percent).

Column width: the f32 at 0x2F of a column or bar curve is half the share of the category
spacing its group takes, so Origin's gap is `1 - 2f` (0.4, the usual, is a 20 % gap; 0.5 none).
Proof: `20592622__TOC_TN_P_and_K_Analysis.opju` Graph1 (0.1: columns a fifth of the spacing),
`18565723__Fig. 2S.opju` Graph1 (0.2), `21346161__UNTITLED.opju` Graph7 (0.15),
`20995634__Fig2.opju` Graph1 (0.333, four grouped). Values outside 0.05 to 0.5 (0.002 to 0.048,
16, 40, 80, 200 in some files) are not understood and drawn at the usual width. The subset gap
is not read. On a linear axis the spacing is the smallest over all columns of the layer.

## Drop lines

Bit 0x01 of the curve header's switch byte `0x1C` drops a line from each point of a line,
scatter, line and symbol or area plot to the x axis
(`20907345__edx_nano Cu.opju` Graph1: a spectrum that stands filled by its drop lines).

| Offset | Holds |
|---|---|
| `0xA2` | line style code, as at `0x12` |
| `0xA4` | u16 width in 1/500 pt (`21128824__Phen_Anth_VIS_repository.opju` Graph12: 5 pt sticks) |
| `0xA6` | colour field; `f7` automatic is the symbol colour, else the plot's (`24349047__SCBO_Figs_and_data.opju` Graph1: light blue sticks on black lines) |

Bit 0x04 is not read and keeps a warning; only two test files set it, neither with a preview.

`0x84` = 3 ends each drop line at the next curve's point of the same x instead of the axis
(`17568142__Fig1.2.S1.S2.opju` FIG1 and FIGS1, squares to crosses). Curves without drop lines
carry 3 too and it is the only file with both, so the plot is warned about.

## Transparent columns and boxes

The byte at `0x11E` of a column, bar or box curve says how far its fill is seen through, 0 to 255
(`20328786__DATASET SOLMAT.opju` Graph27: 204 on the boxes before the treatment, pale in the
preview, 77 on those after it). The outline stays opaque. Writing a fill colour writes its
transparency there.

The automatic fill under a line looks paler in some previews than its stored transparency gives
(`20767290__Origin_dataset_TbAl2Ge2.opju` Graph11); no rule for that is known.

## Labels

The labels of a plot (Plot Details, tab "Label") are read from the curve header. Proof: the
previews of `20592622__TOC_TN_P_and_K_Analysis` Graph1 to Graph5, `17948755__Data_and_Graphs`
Figure7a and 7b, `24713672__XPS_AC_first_wash` Graph2 and `17568142__Fig1.2.S1.S2` FIG1.

| Where | Holds |
|---|---|
| `0x83`, bits 0x08 and 0x20 | the values are shown (0x20 on two stacked column graphs) |
| `0x174`, bit 0x10 | the label column the curve's storage record names (`<len> 32\|Book_Column`) is shown; a box chart uses the same entry for its grouping column |
| `0x7A`, u16 | font size, in the units of the page's other texts |
| `0x7E` and `0x80`, i16 | offset to the right and upward, in percent of the font size |
| `0x86`, colour field | label colour |
| `0x78`, u16 | rotation in tenths of a degree (`22106814__All_Data_and_Graphs` Graph9: 900) |
| `0x7C`, u16 | font, the id texts and tick labels use ([graph-objects.md](graph-objects.md#fonts)); the two bytes at `0x76` are its companion |
| data record, block `51`, u32 length at 8 and text | number format: `.0`, `.1` are decimals (`17948755__Data_and_Graphs` Figure7a and 7b, `22106814` Graph9). Empty: as the column shows its cells |

Before the offset a label stands in the middle of a stacked segment, beside a box chart's mean
symbol, else on top of the column or point. Columns, bars, stacked columns and box chart means
say their value. Scatter and line plots with the bit set are warned: `24688792__FTIR` labels its
points with X, and no byte was found that says X or Y.

Warned once a graph, and not read:

- A format that is not a count of decimals, a font id that is not known (0x0641, 0x1C13).
- An empty format on values with more than two decimals: `24713672` Graph2 shows `30.1`. The
  column's display digits are not read (the byte at `0x1E` of the worksheet column record is
  `59` there and `09` where Origin writes all decimals; two files, not enough to read it).
- Leader lines (bit 0x10 at `0x1A6`).
- A second way of switching labels on. `17948755__Data_and_Graphs` Figure7e and the `.opj`
  graphs LL, LNNL and NL of the compressive strength file show them without either bit of
  `0x83`. All hold a number format, so a column or box plot with one and no bit is warned;
  `17948755__ALD_Growth_rate` Graph1 and Graph3 hold one too and show nothing. Its header and
  data record differ from Figure7e's in colours and offsets only.

## Gradient fills

Columns and boxes: byte `0xC8` of the curve header is 0x20 for Origin's one-colour gradient, and
byte `0xDA` is the HSL lightness in percent of the second colour. The fill colour stands at the
top, the second colour at the bottom (`15300633__Carbon_Trends_Paper_Data` Figure6b: blue to navy
at 25, green to light green at 63; `24713672` Graph2 at 74 to 87). Every graph of the corpus with
the byte at 0 is drawn flat by Origin, among those with a preview. Other values (0x28, 0x29,
0x40, 0x49: other directions or two colours) and horizontal bars are warned and drawn flat.

## Box charts

Where the axis has no labels of its own, a box stands over the name of its column. The names of
boxes in a further layer over the same X range continue them: `17948755__ALD_Growth_rate.opju`
Graph1 has four boxes on its labelled layer and five on the other, and Origin names all five
positions ("20 cycles" to "100 cycles").

A box chart curve (type 206) stores what it draws in its data record, not in its header: a row
of blocks tagged `XX 11 11 11`, of which `75` holds the box chart settings and `51` the drawing
style. Offsets below count from the tag byte. In the settings block, the u32 at 8 is the size of
the percentile symbol list that follows at 12; after it come `01 00 00 00`, `00`, a u32 item
count (2 to 4), `02 00 00 00`, a range code and a type code. Records with default settings have
no item.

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
| no item, list 0x2c (older form), bit 0x10 at 96 of block `51` set | box | `17853876__Figure_4_IOP` IOPgraph |
| no item, list 0x2c, that bit clear | mean and its standard error | the `summer_diurnal` graphs of `23487298__FA_AA_FIRST_SECOND` (hour 1 of IFAAA: 1.875, SE 0.171, the preview's 1.70 to 2.05) |

In the older form the whisker range is not read and 1.5 IQR is drawn, which `19140089` Graph2 says in its legend. `23487298__FA_AA_FIRST_SECOND` summer_diurnal_BOXFAAA is different: its whiskers end at the 5th and 95th percentile of the values and no outliers show. No field that tells the two apart has been found, so such plots warn.

A fill pattern 1 (byte 0xCE) with a colour of its own on a white fill is drawn as rising lines in that colour (`19549171__Small_Science_Paper` Fig6a to 6d, `15300633__Carbon_Trends_Paper_Data` Figure5a).

The byte at 96 is the one before `42 10 00`: `30` for the box, `20` for the interval.

**Mean mark and joined means.** Boxes carry a square at the mean, Origin's default; range 2 has
none (`17864264__carrier_Zenodo` Graph54 shows none, Graph65 and Graph66 show it, as does
`11234499__Figure_3_ALL_Parameters`). Bit 0x01 of the byte at 45 of the settings block joins the
means of the layer's boxes with a line (`17948755__ALD_Growth_rate`, `23487298__FA_AA_FIRST_SECOND`).
The previews draw that line dotted where the plot's dash is solid: the join has its own dash code (below). Its own width is not read; it is drawn at the outline's, at least 1 pt. The mean marker's own size is not read either.

**Percentile rule.** The byte at 232 of block `51` says how a percentile between two values is
taken. 0 is Origin's default, empirical distribution with averaging: the preview boxes of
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

Not decoded, and warned once a graph with boxes: whether its values are drawn over it (no byte of the
curve header, data record or extra record separates the graphs that show them, such as
`11234499__Figure_3_ALL_Parameters` Graph1 and `15110945__UPS`, from those that do not, such as
`17864264__carrier_Zenodo` Graph54). Every byte and bit of the header, of each block of the data
record and of the extra record was ranked over 64 boxes with points against 131 without; the
best tells apart 61 %. The settings block `75` of one graph with points and one without is the
same byte for byte.

**Violins** (`20405232` Graph10 to Graph14, one file) are drawn as plain boxes. A violin is a box
chart with a distribution curve, and no setting that turns the curve on was found: with a single
file, its theme cannot be told from the feature. The value 7 at `0x14` of the curve header
occurs in these and in no other box chart, so such a box is warned as a possible violin. Blocks
`7a` of the extra record are no marker: many box charts hold computed bins. Block `7a` of the extra record holds the bins:
f64 begin, end and size at 16, 24 and 32 bytes, u32 count at 40 (Graph14: -220, 260, 20, 24).
Curve type 219 (a distribution curve with a data rug, or a histogram) is not decoded and is
warned. Also not read: the coefficient of an SD whisker (the legend
of `23946069` says 2 SD, its preview shows 1) and Origin's sideways spread of values (ours is
fixed by row).

## Colours in the data record

| What | Where | Proof |
|---|---|---|
| The colour of a series of a grouped chart of mean symbols, where header 0x132 and 0x16A are both automatic | block `51`, 8 bytes after its first -1.23456789e-300 | `17948755__ALD_Growth_rate` Graph3, `17948755__Data_and_Graphs` Figure7a and 7e: grey, blue and green series as in Origin's preview |
| Columns coloured point by point: header 0xC2 is `65 00 08 00` | the first block `63` with `01 00 01 00`, a u32 count and that many RGB colours | `22852285__Static_mechanical_tests` Graph_s02_Stepped (orange gradient) |
| Columns without fill (0xC2 `fc`) but with a pattern (0xCE) | the pattern's colour at 0xCA, else the list above | the same file, Graph_All_50A (grey, red, blue) and Graph_Emod50 (greys): drawn as a pale fill; the pattern lines are not drawn and this is warned |

A grouped chart that joins means holds one series a layer. A legend's `\l(n)` is drawn in the
header fill (0xC2) of plot n of the legend's layer, the n-th entry of the group's colour list, and
names series n. A series takes entry n when its record holds no colour
(`17948755__Data_and_Graphs` Figure7e, `17948755__Material_characterization` Figure3b) or one the
legend does not show (`17948755__ALD_Growth_rate` Graph1). The join's dash code is byte 56 of the
longer settings block `75`: 2, dot, in all 71 joined curves of the corpus (three files), whose
previews show dotted joins.

A colour change of such a plot goes to its line and symbol colour; 0xC2 stays, it belongs to the
legend. For a patterned column without fill the colour is written to 0xCA.

## Size and colour from a column

A scatter symbol size (u16 at 0x19) of 101 to 199 names a column: that many minus 100 places
right of the y column. The f32 at 0x56 is the factor, in points per unit
(`19228511__Fig2 metal_MoS2_fatband` Graph1 to Graph9). A symbol colour (0x132) `6x 00 40 00` names
a column the same way; its values take the colours of the levels in the data record
(`22219801__fig2` Graph1 to Graph6). A colour scale object of the layer shows the levels of such a plot.
The plot keeps the column and the rule; sizes and colours are worked out when it is drawn.

## Text plots (type 232)

A text plot names a Label column as its y dataset (0x04) and, at 0x23, the y dataset of the plot
whose points carry the texts (`21257118__Figure5_PWM_Airflow_Velocity` Graph1, "CV=1.64%"; the
digitizer graphs, `14016517__rhodamine_diffusion1` DigiPlot). Read as data labels of that plot,
with the colour at 0x16A; the labels' own place and size are not read.

## Contour fill, lines and labels (types 103, 226 and 243)

In the level block (the one that holds the levels), byte 0x4A bit 0x10 fills the bands. The
line and label of level `i` stand in entry `i + 2`, ahead of that entry's own colour and level:

| In entry `i + 2` | Meaning |
|---|---|
| u16 at +0x0A | width of the line, 1/500 point |
| +0x0C | its colour |
| +0x12, bit 0x02 | no line at this level (how "major levels only" is stored) |
| +0x12, bit 0x01 | the level is written on its line |

`22685540` Sample212 draws every level and labels 55 and 60; 211-1 and 211-3 draw the major
levels only; `22065770` Graph35 has lines and no labels; `4012308` Fig4b and `22643708`
figure4c1 have none; `22207821` shows hairlines at its major levels. Byte 0x4B does not decide
it (0x00 in Graph35, which has lines). The lines of a 3D surface are not drawn.

## Contour from XYZ columns (type 243)

The curve names the z dataset at 0x04, the y dataset at 0x23 and the x dataset (1-based) at
0x4D. Its data record holds the level block of a heatmap. Drawn filled, from the Delaunay
triangulation of the points sampled on 100 x 100 (`22065770__Yang_et_al` Graph35,
`17695314__displacement` Graph3, `22685540__Hardness 210,211,212 ` 210-1). Not read, and warned:
a boundary set in the graph (the same file's Sample212 is L-shaped in Origin's preview, filled
to the hull here), the contour lines and the level labels.

A filled box whose colour is automatic is outlined in black.

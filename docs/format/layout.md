# Layout pages

A layout page is a window that shows other windows: graphs, worksheet tables, pictures, texts
and drawn objects on one page. It is stored like a graph window with one layer that has no
plots. The reader is `crates/opj/src/layout.rs`. The corpus of 9 615 windows holds 25 layout
pages in 13 files:

| File | Layout pages |
|---|---|
| `18746519__source data.opju` | Layout4, Layout5, Layout6, Layout6A, Layout7 |
| `19114867__PL.opju` | Layout1, Layout2, Layout6 |
| `22304099__20260901_SULTs_amyloid-tracers_dataset.opju` | Layout1, Layout2, Figure1 |
| `22937353__AchE_docking.opju` | Layout1, Layout2, Layout3 |
| `17598552__Figure S3 + Figure 4.opju` | LayoutFigure4, LayoutFigureS3 |
| `23059953__STObare_PLV399_Fig6.opju` | Layout5, Layout6 |
| `23059953__Trilayer-withPZT_PLV406-set2_FigS7.opju` | Layout5 |
| `20412964__FIGURE 1.opju`, `22077956__layoutS3.opju`, `23953876__Single  body comparison.opju`, `24104431__Agg-SSDPRollout_Fig7.opju` | Layout1 |
| `22077956__layout4.opju` | Layout2 |
| `21914369__KPFM Data (Figure 6).opj` | Layout5 |

## The window

| Where | What | Seen in |
|---|---|---|
| window header 0x32, two low bits cleared | `0x18`: a layout page. It agrees with the template name (header 0x45, `LAYOUT` or `Layout`) in all 9 615 windows | `19114867__PL.opju` Layout1 (`Layout`) and Layout6 (`LAYOUT`) |
| header 0x23, 0x25 | page width and height, u16, in units of 72/dpi points (dpi at 0x57), as a graph's | all |
| layer header 0x71 to 0x77 | the layer frame, four i16. It may be the page or a part of it | `22077956__layout4.opju` (page), `18746519__source data.opju` Layout5 (a part) |

On a page of more than 32 767 units the i16 values wrap around
(`23953876__Single  body comparison.opju` Layout1 is 44 608 units wide). The far edge of a
rectangle is the near edge plus the difference modulo 65 536. Which turn the near edge is in
follows from the position fractions.

## Objects

The layer's annotations, in the order stored. Each has the rectangle at header 0x03 to 0x0B
(left, top, right, bottom in page units) and the position of its corner as two fractions, f64 at
0x13 and 0x1B: of the layer frame when the low nibble of the attach byte 0x28 is 0, of the page
when it is 1. Attach 8 (`23059953__STObare_PLV399_Fig6.opju`) stores the rectangle only as
far as this reader needs it.

| Kind (header 0x02) | What |
|---|---|
| `0x00` | a text ([graph-objects.md](graph-objects.md)) |
| `0x21`, `0x22`, `0x32` | a box, a line or arrow ([graph-objects.md](graph-objects.md)) |
| `0x23` | a placed window or picture: byte 0 of block 1 says which |

| Block 1 byte 0 of kind `0x23` | What | Seen in |
|---|---|---|
| `6` | a window. Block 2 starts with its short name, NUL padded (the name field is at least 25 bytes; 107 references, every one the name of a graph window of the file) | `22077956__layout4.opju` Layout2: `Graph18`, `Graph17`, `Graph16` |
| `4` | a bitmap: block 2 is a device independent bitmap (40 byte header, palette, rows from the bottom), 4, 8, 24 or 32 bits, uncompressed; the fourth byte of 32 bits is alpha where any pixel has it set | `18746519__source data.opju` Layout7 |
| `7` | an enhanced metafile (EMF), played as in a graph ([graph-objects.md](graph-objects.md) "Embedded pictures") | `17598552__Figure S3 + Figure 4.opju` LayoutFigureS3 |
| `8` | a PNG (`CVIMG`, as in a graph) or settings (`__LayerInfoStorage`) | `22304099__...` Layout2, `21914369__KPFM Data (Figure 6).opj` |

A placed window is named, not numbered: no field of the object was found to hold the window's
place or id (u32 at window header 0x93) in the file.

**The name can be out of date.** `18746519__source data.opju` Layout5 names `Graph29A`, but
Origin's preview shows the graph now named `Graph29`; another graph is `Graph29A` today. How
Origin finds it is **not established**. The sign Exodus can see is the shape: the place is 2.0
wide per 1 high, the named graph's page 0.83. Where the shapes differ by more than 2 %, the
named graph is drawn and a warning says it may not be the one Origin shows. The object's own name (`Graph`, `GPage`, `LinkGraph`, `BMP`) does not say
what it holds.

No layout page of the corpus holds a worksheet table, so how one is named is **not
established**. A name that turns out to be a workbook's is drawn as a frame with that name.

## How a placed graph looks

The rectangle holds the graph's whole page: in 99 of 107 placements the rectangle has the
page's shape to within 0.5 %. In the other 8 (`19114867__PL.opju` Layout1: Graph131A_lowtemp,
a 4 800 x 6 600 page in a 1 350 x 1 033 rectangle) Origin's preview shows the picture filling
the rectangle, stretched. Exodus scales the graph's page to the rectangle in both directions,
and its texts and lines by the mean of the two factors. A legend past the graph's page edge
is shown whole, as in Origin's preview (`22077956__layout4.opju` Graph18).

Block 1 of a placed window repeats its size (u16 at 0x01 and 0x03) in ten thousandths of the
layer frame's width and height. It is not read.

## What Exodus does not draw

| What | Shown as |
|---|---|
| a picture that cannot be read | a dashed frame with the object's name and `(not drawn)`, and a warning |
| a window that is not a graph, or a name no window has | a dashed frame with the name, and a warning |
| the order between pictures and drawn objects | placed windows and pictures first, then lines, boxes and texts |

## Compared with Origin's preview

All 25 pages were exported and set beside Origin's stored preview, at the preview's size (about
200 pixels, so only places and large differences can be judged). `21914369__KPFM Data
(Figure 6).opj` stores no preview. `18746519__source data.opju` Layout7 and
`22077956__layout4.opju` Layout2 store a preview of another shape than the page, so their numbers
say nothing. Visible differences:

| Page | Difference |
|---|---|
| `18746519__…` Layout6 | the row of captions `a) … d)` above the pictures is missing: it is drawn above the page's top edge. A text wholly in `\p32(…)` is placed at the top of a rectangle sized for the full font; not fixed, because the same rule places texts on graphs |
| `18746519__…` Layout5 | the graph named `Graph29A` is not the one Origin shows (see above) |
| `18746519__…` Layout6A | the colour maps of the four placed contour graphs are empty: the graphs are not decoded on their own either, and the page warns about each |
| `23059953__Trilayer…` | one curve is light grey where Origin's is black; lines are thinner |
| `22304099__…`, `22937353__…` | legends and axis titles that pass a graph's page edge end in `…`, where Origin shows them whole |

## In the app

A layout page is a window in the tree, captioned "Layout page". It opens like a graph, exports to
PNG, SVG, PDF and TIFF, and draws each placed graph from the graph as it is now, so an edit of the
graph shows on the page. A double click on a placed graph opens it. Its own texts, lines and boxes
are edited and saved as on a graph. It takes no plots, and its page size stays.

In the tree it moves and its long name changes. Its short name changes unless the name is stored
inside the page itself (`22077956__layout4.opju` Layout2). The short name of a placed graph does
not change, because the page holds that name. No window or sheet of a project with a layout page
is deleted, and a layout page is not duplicated.

**Moving and resizing a placed window is not offered.** The rectangle and the fractions are read,
but block 1 holds the size a second time and block 2 holds fields that are not understood. Which
of them Origin reads after a change cannot be told from the corpus.

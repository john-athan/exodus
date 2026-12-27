# 3D layers

What Exodus reads of a layer with a 3D surface, and how each claim was checked. The reference is
Origin's stored preview (`cargo run --release -p exodus-opj --example thumbs`). The previews are
200 pixels wide, so nothing here is finer than about one preview pixel.

Short names for the sample files:

| name | corpus file |
|---|---|
| fig7 | `22932706__fig.7.opju`, two graphs named Graph5 |
| Yang | `22065770__Yang_et_al_PRC_Source_Data_v1.opju`, Graph2, 3, 4, 6, 8, 9, 10, 11 |
| fig6 | `22932706__fig.6.opju`, graph `total` |
| Fig10 | `21295826__Figure 10.opju`, graphs Ferrite, Graph6, Graph1, Graph2 |
| thesis | `18760052__thesis.opju`, Graph22 |
| water | `23555251__LACOSAMIDE_new_2026.opj`, all3d, Graph1, Graph2 |

## What the corpus holds

19 graphs with a 3D layer in 6 of the 575 files (3D pies not counted).

| kind | curve type | graphs | files | drawn by Exodus |
|---|---|---|---|---|
| colour-mapped surface from XYZ columns | 103 | 10 | fig7, Yang | yes |
| 3D bars | 242 | 5 | Fig10, thesis | no: Origin's preview |
| waterfall (template `glWater3D`) | 204 | 3 | water | flat, with a warning |
| 3D scatter | 240 | 1 | fig6 | no: Origin's preview |

No wall plot, trajectory or ribbon, and no surface made from a matrix.

## The `__O3DGL` block

A 3D layer has an annotation `__O3DGL`. Its second block is a list of records, each starting
`tag 11 11 11`. Read: the view record (tag `53`) and the six axis sides.

### View record

Offsets from the start of the record. All numbers are f64 unless said.

| offset | meaning | proof |
|---|---|---|
| 0x0c, 0x14, 0x1c | z from, to, step | fig7 0.081, 0.31, 0.04: the preview's labels are 0.12 to 0.28 |
| 0x35 (u8) | z scale, 0 linear | by analogy with the layer header; only 0 is read |
| 0x4c | perspective | 10 in all surface graphs; other values are refused |
| 0x54 | azimuth in degrees | fig7 310, Yang 307.0 |
| 0x5c | elevation in degrees | fig7 15.8, Yang 41.39 |
| 0x64 | roll in degrees, clockwise | Yang 358.97: the other sign turns the floor 2 degrees off |
| 0x84 | zoom | 1.0, Yang 0.797 |
| 0x9c, 0xa4 | middle of the box, fractions of the layer frame from left and bottom | fig7 |
| 0xb4 | viewport height, fraction of the layer frame | fig7 0.822, fig6 0.789 |
| 0x1af, 0x1b7 | length of the z edge, twice, with x and y 1 | Yang 0.797 (the floor keeps its place), fig7 1.0 |

The record the surfaces have is 591 bytes long. Other lengths are refused, because the places
past 0xee move.

### Projection

With azimuth `a` and elevation `e`, box coordinates from -0.5 to 0.5:

```
eye   = (cos a cos e, sin a cos e, sin e)
right = (-sin a, cos a, 0)
up    = (-cos a sin e, -sin a sin e, cos e)
u, v  = right . p, up . p        then turned by the roll
k     = 0.5745 * frame height * zoom / viewport / (1 - 0.22 * eye . p)
page  = middle + k * (u, -v)
```

The two constants are fitted on fig6 and fig7. Box corners and floor corners of fig7, Yang
Graph2 and Yang Graph8 lie within 1.4 preview pixels of Origin's.

### Axis sides

Six records hold `05 00 01 00 03 00 00 00`, a two letter name (`XB` `XT` `YL` `YR` `ZF` `ZB`),
a zero byte, the packed size (u32), the unpacked size (u32) and an LZ4 block of
`<OriginStorage>` XML. The stated sizes count a few bytes after the block's last sequence.

| NodeID | meaning | proof |
|---|---|---|
| 116 | 1: the side shows its labels and title | Yang has only `XT` and `YR`: far edges labelled, no z axis, no walls |
| 121 | title font size in points | Yang, fig7 |
| 619 | title, rich text; `%(?X)` `%(?Y)` `%(?Z)` are the columns' long names | fig7 |

## Surface plots

Curve type 103. The z column's dataset id is at 0x04 of the curve header, y at 0x23, x at 0x4d
(fig7, Yang). Byte 0x1c bit 0x80: the surface is drawn flat on the floor (fig7's second curve,
Yang Graph6, 8, 9, 10, 11). The colour levels are in the curve's data block, as for a 2D colour
map. The x and y axes are the layer header's, as in 2D.

The columns must form a grid: every pair of x and y at most once, and at least half of the pairs
present. Points outside the x and y axes are cut at the box (Yang: x runs -0.63 to 0.63, the axis
-0.2 to 0.5). A surface is not cut at the top of the z axis: Yang Graph4 reaches 48.8 on an axis
that ends at 40, and its preview shows the whole tip above that height. Below the start of the z
axis it is cut; no corpus graph shows what Origin does there. The colour levels are drawn as flat
bands, as the previews of Graph6 and Graph8 show them. A grid of more than 10 000 cells is thinned and the graph says so.

## Not established

These are not read, and the graph's warning says which parts may differ.

* Which walls and grid lines Origin shows. Exodus draws walls when a z side is shown.
* Contour lines and mesh lines on a surface (fig7 has contour lines).
* Smooth shading and lighting.
* The tick label font size (Exodus uses 0.7 of the title's).
* Drawn lines and shapes on a 3D layer (fig7's dashed lines): left out, with a warning.
* 3D bars and scatter: error columns, per point colours and symbol shapes.
* The waterfall's view (perspective 15, elevation 90).
* The orthographic setting, and a logarithmic axis.
* The preview pictures of Yang Graph10 and Graph11 do not have the page's aspect ratio,
  so they were made before a later change and do not serve as reference.

## Turning

A drag on a 3D graph changes azimuth and elevation (0 to 90 degrees) for that window only. It is
not an undo step and Save does not write it: Exodus does not write the `__O3DGL` block, which
also holds a second copy of the default view at 0xee. A double click goes back to the file's
view. Export from the window shows the turned view.

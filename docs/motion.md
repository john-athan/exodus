# Motion

Animations in Exodus explain what changed and then get out of the way: 120 to 200 ms, never
in the way of the next input, never decoration. Phase 1 (this document's first half) is built;
phase 2 wires it into the window.

## Rules

| Rule | Why |
|---|---|
| Input acts on the target state at once; motion is only how the display catches up. | A click during a transition is a click on the new state. Undo, saving, export and tests never see an in-between value. |
| At rest the drawn value is the target, bit for bit. | A `Timeline` holds only running animations; a key without one is drawn from the model. An axis range at rest is the range in the file, not a float that came close. |
| A retarget starts from the current value and velocity. | Zooming twice quickly bends the first glide into the second; nothing jumps. Springs keep their velocity; an ease-out blends from it (cubic Hermite). |
| Axis ranges move in the axis's own scale. | Linear axes in value, log axes in log, reciprocal in 1/x. Every in-between range is one the axis could show, so its tick labels are real numbers. A change of scale, or a log bound that is not positive, is shown at once. |
| Colours blend in linear-light sRGB, premultiplied. | Mixing light is what the eye expects; premultiplied so a fade in from transparent shows no stray hue. Oklab would hold lightness steadier, which does not show at these durations. |
| Time is the display's clock. | Frames are stamped with when they reach the screen (`targetTimestamp`), events with `media_time()` on the same clock. Pure functions of those times: same inputs, same frames. |
| Reduce Motion: movements arrive at once, fades become a 100 ms linear dissolve. | Apple's guidance: replace motion with dissolves. An undo highlight still shows what changed, without anything sliding. |
| Zero cost at rest. | The clock runs only while `App::animating` is true; a paused display link calls nothing. |

## What is built (phase 1)

**Frame clock** (`crates/platform-mac/src/ffi.rs`, `Clock`). Each window makes its clock on the
first request: `NSView.displayLink(target:selector:)` on macOS 14 and later, which follows the
window to whichever screen it is on and runs at that screen's rate (120 Hz on ProMotion). macOS
13 (the bundle's minimum) has no view display link; there a 60 Hz `NSTimer` stands in. Not
`CVDisplayLink`: deprecated since macOS 15, it calls back on its own thread and would need a hop
to the main thread for every frame. Both are added to the main run loop in the common modes, so
frames keep coming during live resize and while a menu is open. The window asks
`App::animating()` after every event, menu action, tick and draw; true starts or unpauses the
clock, false pauses the link (or invalidates the timer). Closing the window invalidates it.

Measured with `cargo run -p exodus-platform-mac --example clock` on a 120 Hz screen: 73 ticks
in the 0.6 s glide, mean interval 8.33 ms; in the 2 s at rest after it, 0 ticks and 0 draws.

**App API** (`crates/shell/src/lib.rs`), all default methods, so nothing changes until the
app uses them:

- `App::animating(&self) -> bool`, `App::advance(&mut self, now) -> Redraw`: one call per
  display frame while animating; `now` is the frame's display time in seconds.
- `media_time()`: the same clock, for stamping input.
- `reduce_motion()` and `Event::ReduceMotionChanged(bool)`: sent once when a window opens and
  again whenever the setting changes (`NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification`).
- `App::layers() -> Vec<Layer>`, `Layer::Keep` / `Layer::Reuse`, `Mapping`, `LayerCache`,
  `render_layers_rgba`: kept bitmaps for heavy graphs, below.

**Motion module** (`crates/app/src/motion.rs`, pure, no platform types):

- Curves as pure functions: `spring` (critically damped, parameterised by settle time: within
  1e-4 of the move at `settle`, exactly on target from then), `ease_out_cubic`, `linear`,
  `hermite`.
- `Animatable` values: `f64`, `Point`, `Rect`, `Opacity`, `Color`, `AxisRange { from, to, warp }`
  with `Warp::{Linear, Log, Reciprocal}`. `replay_map` gives the stretch of a kept plot bitmap
  for an in-between range.
- `Anim<T>`: `value(now)`, `velocity(now)`, `retarget(now, to, curve)`, `settled(now)`.
- `Timeline<K, T>`: `go(key, shown, target, now, curve)`, `tick(now) -> needs_another_frame`,
  `shown(key) -> Option<T>` (None at rest), `shown_or`, `moving()`, `set_reduce_motion`.
  A `now` in the future delays the start (hold, then fade).
- Durations: `FAST` 120 ms, `NORMAL` 160 ms, `SLOW` 200 ms, `REDUCED_FADE` 100 ms.

## Phase 2: the window (built)

`crates/app/src/animate.rs` holds `Motion`: one `Timeline` per kind below, the rules for when
each starts, and the pure tests. `crates/app/src/animview.rs` connects it to the viewer:
`Viewer::handle` notes the pane targets, inspector width, hover and selection before an event,
lets the handler act on the targets, and starts transitions from the difference
(`motion_after`); menu actions go the same way through `App::perform`. `App::animating` is
`Motion::animating` (any timeline not idle), `App::advance` ticks all of them and redraws while
something moves or has just arrived. `Event::ReduceMotionChanged` sets every timeline.
Hit testing, undo, saving and the layout file read targets only (`pane_views`); drawing reads
`pane_views_at(true)`.

| Transition | Key, value | Curve | How |
|---|---|---|---|
| Split, close a pane, drop a tab or window on an edge, maximize and back, folder re-arranged for a new window size | `PaneId`, `Rect` | Spring, 160 ms | From the rect shown before the step to the workspace's layout after it. A new pane grows from the edge it shares with the pane it came out of; a closed one collapses into the pane that takes its space, drawn blank in its own ground. The pane's content is laid out for its rect each frame (the figure is a scaled scene, so this is cheap). A resize animates only a change of arrangement, from where the old arrangement sits at the new size. |
| Desktop: a window opens, is minimized or fetched back, fills the area and returns; the switch between desktop and grid | `PaneId`, `Rect` | Spring, 160 ms | `move_windows`: every window goes from where it was drawn to where it lies now. A minimized one shrinks into its chip on the shelf and grows out of it. Raising a window moves nothing. |
| Project sidebar, inspector and Source dock | `Slide`, position | Ease-out, 190 ms | `transitions.rs` resizes the page as a panel opens, closes or reverses. Input uses the destination bounds. |
| Trace and view selection | `Slide`, position | Ease-out, 185 ms | The selected background moves to the new row or toolbar segment. Reduce Motion uses the final geometry immediately. |
| Tabs making room | `(PaneId, tab)`, x offset | Spring, 120 ms | A tab dragged out of its strip leaves a gap that the others close; any change of a tab's offset in a strip of unchanged width slides. |
| Zoom rectangle, double click reset, inspector From/To, the X range carried to linked graphs, undo and redo of any of these | `AxisId`, `AxisRange` | Ease-out, 200 ms | `glide_changes` from each `Change`'s before to after (or back). Each frame lays the graph out at the shown ranges (`glide_view`), so tick labels are real; a change of scale, an axis with a break, a graph not on show, or a heavy graph jumps. |
| Folder switch | `()`, `Opacity` | Linear, 120 ms | `switch_folder` draws the old folder's work area once into a snapshot of scene items; it is drawn over the new folder with every colour's alpha scaled. Per item, not as one layer: overlapping items of the old folder show through each other a little while it fades. |
| Undo/redo highlight | `Mark` (axis, curve book, cells), `Opacity` | Ease-out, 200 ms after a 400 ms hold | From the `Command`: its axis changes, the fit records the swap changed, the worksheet ops (a splice's rows, a whole column for the others). No field had to be added. Axis: the line and the band of its labels; curve: a wash along it; cells: a tint. |
| Hover (tree rows, tabs, the Link X badge, grid rows, axis handles, figure hints) | `HoverKey`, `Opacity` | Linear, 120 ms in, 160 ms out | |
| A selection made with the pointer | `()`, `Opacity` | Ease-out, 120 ms | Rows and cells of grids, rings, axis and plot washes. Keys do not animate it. |

Not animated: typing, scrolling, divider drags and anything else during a drag (a drag that moves
panes ends the springs that run), pinch and scroll zoom of the page, axis handle drags. The
first frame of a window shows its arrangement at once.

Offscreen renders (`exodus --ui`) switch motion off, so they show targets as before. With
`EXODUS_UI_AT_MS=60,100,500` they render only moments of transitions instead, on a fixed
clock: `motion-split`, `motion-inspector`, `motion-zoom`, `motion-undo-zoom`, `motion-folder`
and `motion-undo-cell`, light and dark. `EXODUS_UI_ONLY=glide` prints what one frame of a
glide costs for every graph of a file.

**Frame cost.** One frame of a glide is a layout plus the figure geometry. The budget is 6 ms
(`GLIDE_BUDGET_MS`); it is measured on every layout of a graph (`Motion::frame_cost`), so a
graph over it jumps, and a graph that comes in under it later glides again. Measured over the
corpus (206 files, 1445 graphs, release build, Apple silicon): median 0.12 ms, 95th percentile
1.6 ms, 150 000 points 3.2 ms. 23 graphs exceed 6 ms and jump, all with 180 000 to 740 000
points: in `23333679__Bi2Se2Te.opju` and its `1st_revision` (Graph1, Graph4, Graph5, Ps, PsNeg,
Pos, PosNeg, raw_data, 6.2 to 13.9 ms), `7393172__Fig2.opj` DVT_fit (17.2),
`7393172__Fig3.opj` fading_fit (12.8), `17864264__carrier_Zenodo.opju` Graph28 (6.0) and
Graph50 (17.9), `22643708__AlGaAs_data.opju` figure5 (13.0),
`6623361__6623361_Dataset_2022.165847.opju` Graph7a and Graph8 (10.4).

## Reusing a figure page

The live window calls `App::window_frame`. The app can mark a dense page for reuse
through `pagecache.rs`. A document layout serial, page bounds and display scale identify
the drawing. The host must also confirm the layer still exists. Changes to the data or
style, undo and changes of pixel density trigger a fresh rendering.

When only the pointer, selection or inspector text changes, the platform can composite
the unchanged page again. During a panel transition it scales the previous page, then
renders at the exact final size. A window budgets 12 million pixels for these layers and
limits either side to 8190 pixels. Oversized pages draw directly. A complete `frame` is
still available for offscreen screenshots. Export uses the document scene.

Sidebar thumbnails have a separate, bounded cache. When a graph has no stored preview,
a small graph may be drawn on demand without retaining its full scene. The thumbnail
uses a minimum visible stroke on a copy. The document geometry stays unchanged.

## Heavy graphs and axis changes

Large range changes can still jump. One possible extension would cache individual plot
layers during an axis glide and redraw the axes on every frame. This differs from the
whole-page reuse above. The proposed sequence follows.

1. When a glide starts, the frame marks the plot's items (inside the layer frame's clip) with
   `Layer::Keep { key, items, clip }`. The platform draws them once into a bitmap at the
   window's pixel density, kept under `key`, and draws it in their place.
2. Each frame of the glide lays out only the axes (ticks and labels at the in-between range,
   which are cheap) and names `Layer::Reuse { key, at, clip, map }`, with `map` from
   `motion::replay_map(kept, shown, p0, p1)` per axis. The scene need not contain the plot.
   Exact for linear and log axes; reciprocal is close.
3. The frame after the glide settles lays the plot out sharp at the target and drops the key,
   which frees the bitmap.

Zooming in stretches the bitmap, so it softens until the last frame: acceptable for 200 ms, and
the final frame is sharp. Points outside the kept range are missing while zooming out; the plot
layout could keep a margin (lay out at 1.5x the range once) if that shows.

The original Mac implementation used `Layer`, `Mapping`, `LayerCache`, the drawing in
`draw.rs`, `render_layers_rgba` for offscreen checks, and tests in
`crates/platform-mac/tests/layers.rs` (kept part matches direct drawing to 1/255; moved,
stretched, clipped; dropped when unnamed; bad ranges and unknown keys refused). `scene` did not
need to change: the layers ride beside the scene, not in it, so SVG export never sees them.

Still needed for this, from `crates/plot` (owned elsewhere): a layout that returns, beside the
scene, the item range of each layer's plot content (inside its frame clip) and the frame
rectangle, and a way to lay out a layer's axes (lines, ticks, tick labels, titles) without its
plots, for given ranges. With both, a heavy graph's glide keeps its plots once
(`Layer::Keep`), lays out only the axes per frame and names `Layer::Reuse` with
`replay_map`; the app side is `Viewer::layers` plus a branch in `glide_view`.

## What remains

- Keep individual plot layers during axis-range changes on heavy graphs. Whole-page caching only helps unchanged drawings.
- Cmd-=, Cmd-- and Cmd-0 page zoom do not glide yet (`Zoom`, `Placement`).
- Tab reordering within a strip does not exist; tabs make room only when one leaves.
- The folder cross-fade fades items one by one; a layer opacity in `platform-mac` would make it
  a true group fade.
- macOS 13's timer fallback is written but not run (only macOS 27 here).

# Motion

Animations in ordinate explain what changed and then get out of the way: 120 to 200 ms, never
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

Measured with `cargo run -p ordinate-platform-mac --example clock` on a 120 Hz screen: 73 ticks
in the 0.6 s glide, mean interval 8.33 ms; in the 2 s at rest after it, 0 ticks and 0 draws.

**App API** (`crates/platform-mac/src/app.rs`), all default methods, so nothing changes until the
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

## Phase 2: wiring

The `Viewer` gets one `Motion` struct with a `Timeline` per kind below, and implements
`animating()` as "any timeline not idle" and `advance(now)` as "tick all; redraw if any
`moving()`". Each input handler that changes a target calls `go` with the value currently shown
and the new target, stamped `media_time()`. `Event::ReduceMotionChanged` sets every timeline.
Offscreen `--ui` renders never tick, so they show targets, as now.

| Transition | Key, value | Curve | Notes |
|---|---|---|---|
| Split a pane, close a pane, drop a tab on an edge, divider double click, maximize | `PaneId`, `Rect` from `Workspace::layout` | Spring, 160 ms | `shown` is last frame's rect. A new pane grows from the edge it was dropped on; a closing pane's sibling grows into its space. Content is laid out at the target size and drawn clipped to the moving rect, so no relayout per frame. |
| Tab drag within a strip | `(PaneId, tab)`, `f64` x offset | Spring, 120 ms | The neighbours make room; the dragged tab follows the pointer with no animation. |
| Option-drag zoom, double click reset, X range carried to linked graphs | `AxisId`, `AxisRange` | Ease-out, 200 ms | From `Change.before` to `Change.after`, so linked graphs glide together. |
| Undo and redo of an axis change | `AxisId`, `AxisRange` | Ease-out, 200 ms | Same path as zoom: undo is a change too. |
| Pinch, scroll and keyboard zoom of the page (`Zoom`, `Placement`) | `(PaneId, graph)`, `Rect` of the page | Spring, 120 ms | Pinch and trackpad scroll follow the fingers directly; only Cmd-=, Cmd--, Cmd-0 glide. |
| Folder switch | folder, `Opacity` | Linear, 120 ms | Crossfade: draw the old folder's last frame (kept bitmap) over the new one, fading out. No sliding: folders are not places side by side. |
| Undo/redo highlight of what changed: cells, axis, curve | `(kind, id)`, `Opacity` 1 to 0 | Ease-out, 200 ms, starting 400 ms after the step | A tint on changed cells, the axis line and labels, the refitted curve. Appears at once, holds, fades. `moving()` is false during the hold, so no redraws. |
| Hover in, hover out (tabs, rows, chips, badges) | `Hover`, `Opacity` | Linear, 120 ms in / 160 ms out | Never delays the click: hit testing uses the target. |
| Selection appears (rows, cells, points) | `Selection` key, `Opacity` | Ease-out, 120 ms | Moving a selection with arrows does not animate: each step is input. |
| Inspector show/hide (Cmd-Opt-I) | `Rect` of the inspector | Spring, 160 ms | The graph pane's rect follows through the pane timeline. |

Not animated: typing, scrolling a grid, dragging a divider, Option-drag's rectangle, anything
during a drag. Those already move with the hand.

## Heavy graphs

A plot with 10^5 points cannot be laid out 120 times a second. During an axis-range glide the
plot layer is drawn from a bitmap:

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

Built in phase 1 in `platform-mac` only: `Layer`, `Mapping`, `LayerCache`, the drawing in
`draw.rs`, `render_layers_rgba` for offscreen checks, and tests in
`crates/platform-mac/tests/layers.rs` (kept part matches direct drawing to 1/255; moved,
stretched, clipped; dropped when unnamed; bad ranges and unknown keys refused). `scene` did not
need to change: the layers ride beside the scene, not in it, so SVG export never sees them.

Phase 2 needs from the app: a way to lay out a graph's axes without its plots (in `plot`), and
the item range of the plot layer in a laid-out scene.

## What remains after phase 2

- macOS 13's timer fallback is written but not run (only macOS 27 here).
- The resume path of the clock (paused link started again by a later event) is exercised by the
  app in phase 2; the example covers start, run and pause.

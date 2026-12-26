# Folders are workspaces

Each folder of an Origin project is a workspace of its own. Clicking a folder in the tree
shows that folder's panes and tabs; the other folders' windows leave the work area but stay in
the tree. Switching back brings a folder back exactly as it was left: split tree, tabs, focus,
zoom and scrolling per pane. Linked X axes belong to the graphs and hold in every folder. The
project name and icon at the top of the sidebar lead to the root. A disclosure
triangle folds or unfolds a folder. The rest of the folder row visits its workspace.
On open, the active branch unfolds down to and including the current folder. Neither the
Origin file nor the layout companion remembers tree disclosure. Other folders stay folded.
The first visible graphs receive priority in the sidebar. Window IDs disambiguate names.

A window belongs to exactly one folder, as in Origin. Data are shared: a graph in one folder may
plot a book in another. Subfolders inherit nothing from their parent.

**Overview** shows the windows of the current folder, on the desktop or as a grid (next
section). Click a window in the sidebar to
focus it, switching folders first when necessary. From the grid this enlarges that pane;
on the desktop it brings the window to the front, and a double click enlarges it. Overview
brings the other windows back. A manual split stays available. Cmd-click opens a
window as a tab in the current workspace. The empty-folder surface offers child folders or
project search. Navigation leaves the edit history alone. See `ui3-workspace-sizes` and
`f1-fit-pane-and-folder-switch`.

## Desktop and grid

A folder is shown in one of two views, and one button in the toolbar (or **V**) switches
between them for the whole project. The button names the view it leads to.

- **Desktop** is the default: windows float where Origin left them, in Origin's stacking order,
  with Origin's front window in front and in focus.
- **Grid** puts every window side by side without overlap ("The first arrangement of a folder").

Each folder keeps an arrangement per view. Switching back brings the other one back as it was,
with the same window in focus, and zoom, scrolling and tabs carry over because a window keeps its
pane number. What Origin saved is described in [format/opju.md](format/opju.md) ("Window
placement"): the order of the windows in the file is the stack, and the folder marked as current is
the one the project opens in.

**From Origin's canvas to the desk.** The windows' bounding box is scaled to fit the work area
and centred, never above the size it had in Origin. A window is at least 236 x 172 points. Where
windows are enlarged to that, their middles move apart by as much, as far as there is room, so
they cover each other no more than in Origin. No part of a window leaves the desk, at any size of
the app's window; the frames themselves stay in Origin's pixels, so a small app window does not
lose the arrangement. A folder of which Origin stored nothing opens its first graph alone.

**Working on it.**

| Do | Get |
|---|---|
| Click a window, or its row in the sidebar | it comes to the front; nothing else moves |
| Drag the title | it moves; its edges snap to other windows and to the edge of the desk |
| Drag an edge or a corner | it is resized, never below its least size |
| Esc during a drag | it is back where it was |
| Double-click the title, or the button on its right | it fills the area; Overview shows the desk again |
| The minus button | it goes to the shelf along the bottom, the next window has the focus |
| Click a chip on the shelf | the window is back in front, where it was; `+5` lists the chips without room |
| Ctrl-Tab, Shift-Ctrl-Tab | the next or the previous window of the stack |
| Point at a sidebar row | an outline shows where its window lies, through those on top of it |
| Drop a sidebar row or a tab on the desk | the window opens there |

Windows minimized in Origin start on the shelf, hidden ones stay in the tree only. Split Right and
Split Below work on a window that fills the area and show the two side by side on the desk.

Scripts: `dk1-desktop`, `dk2-desktop-remembered`.

## A graph pane shows its page fitted

A graph pane scales its page to contain it: the whole page is visible and touches the pane's
width or height, with an 8 point margin (`layout::PAGE_MARGIN`), centred. It is recomputed
whenever the pane changes size (grid, split, window resize) as long as the user has not zoomed
that pane. At the fit there is no scroll or pan inside the pane and no stale offset: a zoom
that ends at or below the fit is dropped, so the page is centred again. Scrolling over it moves
the grid. Only zoomed in past the fit does the page pan; zooming out to the fit, or Cmd-0,
returns to the fitted state. The floating zoom control shows Fit or the current percentage.

## The first arrangement of a folder

This is the grid. The first time it shows a folder (without a saved arrangement), its panes come
from where Origin left its windows. In Origin, users pile windows on a large canvas and they
overlap heavily; they still think of them as many windows side by side. So:

- **One pane per window.** Every normal or maximized window gets a pane of its own, however
  much it overlaps others. Nothing is merged into tabs.
- **Reading order.** The panes follow the windows' places on Origin's canvas: rows by top edge
  (a window joins a row when its top is less than half the height of the row's first window
  below that window's top), each row left to right. A cascade reads in the order it was
  cascaded. Windows without a placement, or with an empty rectangle, come after, in folder
  order.
- **Up to nine windows** use a balanced grid. The last row shares the available width.
  If a multi-pane area is narrower than 760 points or shorter than 390 points, the grid
  uses a target minimum of 300 × 298 points and scrolls as needed.
- **More than nine** use rows at least 405 points tall. Columns aim for at least 372
  points of width. A narrower viewport uses one column. The example's 16 views at
  1440 × 900 form a three-column grid with two rows visible at a time.
- **Minimized windows** become tabs of the last pane, behind its own window. **Hidden windows**
  stay in the tree only.
- **Focus.** The frontmost window's pane has the focus; a scrolling workspace starts scrolled
  so that pane is in view. Choose Overview to return from a maximized pane.
- Without any placement the folder's first graph opens alone (else its first window, else an
  empty pane): a folder of ninety windows as ninety panes would help nobody, and the tree lists
  them all.

An automatic overview follows window and panel sizes. Reflow changes the shape around
the existing panes while preserving their tab selections and focus. A divider drag or a
manual split fixes the arrangement. The [layout file](layout-file.md) records which grids
can still reflow. The layout stores ordinary panes and tabs in both cases.

## Scrolling a folder of many windows

A workspace of more than nine panes is a grid taller than the work area. Scrolling moves the
grid or what is inside a pane by these rules (`crates/app/src/gridscroll.rs`):

| Where the gesture starts | What it moves | Why |
|---|---|---|
| A graph shown whole | the grid | A page that fits its pane has nothing to pan; the grid does (when the grid fits too, nothing moves). |
| A graph the user zoomed into | the page pans, as before | Until it is shown whole again (zoomed back out to the fit or past it, or Cmd-0), then the grid. |
| Cmd over a graph | zooms the page around the pointer | Unchanged. |
| A worksheet, note or fit report | its content, until its edge in that direction | The gesture that reaches the edge stops there; the next gesture pushing further at that edge moves the grid. |
| Gaps, dividers, tab bars, pane headers, empty panes | the grid | They scroll nothing of their own. |
| Anywhere, with Option held | the grid | Option-scroll did nothing before; Option-drag still draws a zoom rectangle. |

A gesture chooses its target at its first moving event and keeps it to its end, the glide
after the fingers included, as browsers and nested macOS scroll views do: the grid moving
under a still pointer never hands the gesture to the pane that slides under it, and a fling
that ran a sheet to its end never spills into the grid. A trackpad tells gestures apart by
`NSEvent.phase` (`ScrollPhase` in `platform-mac`); a wheel, which has no phases, starts a new
gesture after a pause of 300 ms or a change of modifier. A glide that finds no gesture moves
nothing.

When the grid fits the work area (for example a maximized pane), worksheets and notes
keep their own scrolling; a graph shown whole never pans.

**The scroll bar.** While the grid overflows, an overlay bar sits at the work area's right
edge: a faint lane and a thumb 8 points wide, as long as the share on show. The strip 16
points wide along the edge takes the pointer: drag the thumb, or click in the lane above or
below it to move one page (the work area's height less 40 points). Option-Page Up and
Option-Page Down page the grid from the keyboard while no field takes keys.

**Focus is kept in view.** Moving the focus with Ctrl-Tab or Cmd-Option-arrows, or opening a
window from the tree, scrolls its pane into view.

**Motion.** Scrolling, a drag of the thumb, a click in the lane and the page keys move the
grid at once, with the hand. Only a scroll into view for a focus change glides, through the
panes' springs (`docs/motion.md`); with Reduce Motion it arrives at once.

The grid never gets wider than the work area: it takes as many columns of the target width
as fit, one if none does, so there is no horizontal scrolling of the grid; horizontal
gestures go to sheets as before.

In the code the workspace has a least row height (`Workspace::row_min`): the tree is laid out
in an area as many such rows high as its deepest stack of panes, moved up by the scroll.
Ratios, dividers and drops work in that area unchanged. Proof:
`crates/app/tests/scripts/g1-folder-grid-scrolls.txt` (Folder1 of `19114867__Urbach.opju`,
16 views).

The project opens in the folder Origin had open when it was saved. Without that mark it opens in
the folder that holds its first graph. The bundled example opens on Graph15.

## Where it lives in the code

- `crates/app/src/folders.rs`: `arrange`, `reading_order` and `grid_rows`, pure and tested on
  synthetic placements (cascades of 1376 x 562 windows 32 apart, scattered windows).
- `crates/app/src/folderview.rs`: the shown folder, the shelf of the others, switching.
  `Viewer::placement_of` is the seam for Origin's window placement: it looks the window up by
  name in what `exodus_opj::read_placements` gave when the project was read
  (`folders::from_origin`). The order of the windows in the file is the stack, the last one in
  front; notes are listed apart and lie behind. A hidden flag beats any state; a maximized window's stored rectangle is the
  one it returns to, and the area it fills is the whole work area.
- `crates/app/src/split.rs`: the split tree, and the scrolling of a workspace with a least row
  height.
- `crates/app/src/desk.rs`: the desktop, pure and tested: frames, stack and shelf, the way from
  Origin's pixels to the screen and back, hit tests, snapping. `Workspace::desk` holds it.
- `crates/app/src/deskview.rs`: the desktop in the window: the switch, drags, title buttons, the
  shelf and its drawing.
- `crates/app/src/gridscroll.rs`: which gesture moves the grid, the scroll bar's geometry;
  `Viewer::scroll_by` and `Viewer::scroll_target` in `view.rs` act on it.
- Arrangements the user changed are saved per folder in the layout file, see
  `layout-file.md`; a folder left as arranged is not saved, so it is arranged by the current
  rules every time.

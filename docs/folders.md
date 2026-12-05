# Folders are workspaces

Each folder of an Origin project is a workspace of its own. Clicking a folder in the tree
shows that folder's panes and tabs; the other folders' windows leave the work area but stay in
the tree. Switching back brings a folder back exactly as it was left: split tree, tabs, focus,
zoom and scrolling per pane. Linked X axes belong to the graphs and hold in every folder. The
`PROJECT` heading stands for the root folder, which is a folder like any other. A folder row's
disclosure triangle only folds it; the rest of the row switches to it. The folder on show has
an accent tint and bar in the tree, and its name in the title strip.

A window belongs to exactly one folder, as in Origin. Data are shared: a graph in one folder may
plot a book in another, and a window of another folder opened from the tree (Cmd-click for a new
tab) comes in as a tab of the current workspace, without moving in the tree. Subfolders inherit
nothing from their parent.

## The first arrangement of a folder

The first time a folder is shown in a session (and it has no saved arrangement), its panes come
from where Origin left its windows, by these rules:

Hidden windows stay in the tree only. Normal and maximized windows tile by their rectangles:
two that overlap by at least half the smaller one share a pane as tabs (a cascade becomes one
pane), and the rest are cut apart, recursively, where the gap between them is widest, each split
keeping the share the rectangles had (at least 12 %), so a large window gets a large pane.
Minimized windows and windows with an empty rectangle become tabs of the largest pane. In each
pane the frontmost window is the tab shown, and the frontmost window overall has the focus. A
maximized window is shown in its pane and that pane fills the area alone (double-click its tab
to see the others). There are at most six panes; past that the smallest joins its nearest
neighbour as tabs. Without any placement the folder's first graph opens alone (else its first
window, else an empty pane), as ordinate did before folders: a folder of ninety windows as
ninety tabs would help nobody, and the tree lists them all.

The project opens in the folder that holds its first graph.

## Where it lives in the code

- `crates/app/src/folders.rs`: `arrange`, pure and tested on synthetic placements.
- `crates/app/src/folderview.rs`: the shown folder, the shelf of the others, switching.
  `Viewer::placement_of` is the seam for Origin's window placement: it looks the window up by
  name in what `ordinate_opj::read_placements` gave when the project was read
  (`folders::from_origin`). Origin stores no stacking order, so the window modified last counts
  as the front; a hidden flag beats any state; a maximized window's stored rectangle is the
  one it returns to, and the area it fills is the whole work area.
- Arrangements are saved per folder in the layout file, see `layout-file.md`.

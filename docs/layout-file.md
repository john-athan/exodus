# The layout file

ordinate keeps the arrangement of a project's window in a small text file next to the project:
for each folder the user rearranged, its panes, their tabs, which pane has the focus and which
is maximized; which folder is shown; which graphs have their X axes linked. Folders are
workspaces, see `folders.md`. The project file itself is never written for this.

## Name and place

For `/data/R0-2.opj` the layout file is `/data/R0-2.opj.ordinate-layout`: the project's full
file name plus `.ordinate-layout`. The extension stays in the name so that `R0-2.opj` and
`R0-2.opju` in the same folder keep separate layouts.

The window reads it when the project opens and writes it whenever what it records changed
(after a split, a tab move, a divider drag, a link toggle, a switch of folder). Opening and
closing a project without changing anything never writes it. It is written to
`<name>.ordinate-layout.tmp` and renamed, so a crash never leaves half a file.

## Format, version 4

UTF-8 text, one statement per line. Leading spaces are ignored (they only show the nesting),
as are empty lines and lines starting with `#`.

```
ordinate-layout 4
active /Figures
link-x 7 Graph1
link-x 8 Graph2
folder /
  focus 0
  pane 0
    tab 1 Book1
folder /Figures
  focus 2
  maximized 0
  max-group 1
  row 0.37
    pane 0
      tab 7 Graph1
      tab 1 Book1
    column 0.5
      pane 0
        tab 8 Graph2
      pane 1
        tab 9 Graph3
        tab 10 Notes
folder /Runs
  focus 1
  row-min 320
  column 0.5
    pane 0
      tab 11 Run1
    pane 0
      tab 12 Run2
```

| Line | Meaning |
|---|---|
| `ordinate-layout <version>` | First line, always. This document describes version `4`. |
| `active <folder>` | The folder shown. Optional; absent means the folder the project opens in. |
| `link-x <id> <name>` | A graph whose X axis is linked with the others named this way. Any number. |
| `folder <folder>` | Starts one folder's arrangement; any number (none too), each folder at most once. |
| `focus <n>` | The folder's focused pane, counted in tree order from 0 (first `pane` line is 0). Optional, default 0. |
| `maximized <n>` | The folder's pane shown alone, same counting. Optional; absent means none. |
| `row-min <points>` | The least height of a row of panes: the folder's workspace scrolls (`folders.md`). Optional; absent means it fits the area. |
| `row <ratio>` | Two children side by side; the first gets `ratio` of the width (0 < ratio < 1). |
| `column <ratio>` | Two children stacked; the first gets `ratio` of the height. |
| `pane <active>` | A pane; `active` is the index of its shown tab among the `tab` lines that follow. |
| `tab <id> <name>` | A window shown as a tab of the pane above it, by window id and name. It may belong to another folder. |
| `max-group <n> ...` | The panes split off the maximized one and shown with it, same counting. Optional. |

`active` and `link-x` come first. Each `folder` line is followed by its `focus`, `maximized`, `max-group` and
`row-min` lines in any order, then its tree in prefix order: a `row` or `column` line is followed by its first child,
then its second; each child is a `pane` (with its `tab` lines) or another split. Splits nest at
most 64 deep.

A folder is written by its names from the root: `/` is the root folder, `/Raw/Spectra` the
folder `Spectra` inside `Raw`. Only folders the user rearranged are written: split, moved, closed or
added a tab, dragged a divider, maximized a pane. Looking (switching tabs, moving the focus,
scrolling, zooming) is not rearranging. A folder still in its automatic arrangement is left
out, so it gets the first arrangement (`folders.md`) of whichever ordinate opens it, and a
change of those rules reaches it. Windows are named by their Origin short name (`Graph1`,
`Book1`), not by position, so the file keeps its meaning when the project gains or loses
windows. In a name a backslash is written `\\`, a line feed `\n`, a carriage return `\r`; in a
folder name also a slash is written `\/`. No other escape exists.

A window is found by its id when the window of that id still has that name, else by its name
(first in the folder, then anywhere). Origin lets two windows share a name, so before version 4
a pane showing the second `Book1` came back showing the first (QA round three); and before
`max-group` a graph split off a maximized pane was hidden after reopening.

## Older versions

Version 3 is read as version 4 without ids and `max-group`: windows by name.

Versions 1 and 2 were written while a folder's automatic arrangement merged overlapping windows
into tabs (at most six panes), and saved every folder visited, rearranged or not. Read now, they
would bring the tabs back. So a file of version 1 or 2 is recognised and not used: the folders
get today's arrangement and the status bar says once `Saved arrangement is from an older
ordinate: folders arranged afresh`. The file is replaced by version 3 the next time something
worth saving changes. Linked axes and the folder shown from such a file are not kept either.

## When the file cannot be used

A file that does not start with `ordinate-layout`, names an unknown version, or breaks any
rule above is ignored as a whole: the project opens with the default layout and the status bar says
`Layout file ignored:` with the reason and line number. The file is left as it is until the
layout changes and a new one is written.

A window name the project no longer has is left out; a pane that loses all its tabs stays
empty so the split looks as saved. A folder the project no longer has is left out with its
arrangement. The status bar names the missing windows and folders.

The code is `crates/app/src/layoutfile.rs` (format, with round-trip tests),
`crates/app/src/interact.rs` (reading and writing) and `crates/app/src/folderview.rs` (the
folders).

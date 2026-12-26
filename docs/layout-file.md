# The layout file

Exodus keeps the arrangement of a project's window in a small text file next to the project:
whether folders are shown on the desktop or as a grid; for each folder the user rearranged, the
windows of its desktop with their places and stacking, and the panes of its grid, their tabs, which pane has the focus and which
is maximized; which folder is shown; which graphs have their X axes linked; and, for each
imported book, sheet or run of appended columns, the file it came from and how it was read
(see "Imported sheets remember their file"). Folders are
workspaces, see `folders.md`. The project file itself is never written for this.

## Name and place

For `/data/R0-2.opj` the layout file is `/data/R0-2.opj.exodus-layout`: the project's full
file name plus `.exodus-layout`. The extension stays in the name so that `R0-2.opj` and
`R0-2.opju` in the same folder keep separate layouts.

The window reads it when the project opens and writes it whenever what it records changed
(after a split, a tab move, a divider drag, a link toggle, a switch of folder). Opening and
closing a project without changing anything never writes it. It is written to
`<name>.exodus-layout.tmp` and renamed, so a crash never leaves half a file.

## Format, version 4 (version 5 adds `source` blocks, version 6 the desktop)

UTF-8 text, one statement per line. Leading spaces are ignored (they only show the nesting),
as are empty lines and comments. The optional overview marker below has meaning to newer readers.

```
exodus-layout 4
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
| `exodus-layout <version>` | First line, always. This document describes versions `4`, `5` and `6`. |
| `active <folder>` | The folder shown. Optional; absent means the folder the project opens in. |
| `view grid` | Folders are shown as a grid. Optional; absent means the desktop. Version 6. |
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

A folder may have the comment `# exodus automatic overview` immediately below its
`folder` line. It marks a saved grid that may reflow at the available width. The actual
pane tree, tabs and focus are still present. Earlier readers skip this comment and use
the saved tree. An older layout without the marker keeps its original splits. Changing
a divider or creating a manual split also preserves the custom arrangement.

A folder is written by its names from the root: `/` is the root folder, `/Raw/Spectra` the
folder `Spectra` inside `Raw`. Only folders the user rearranged are written: split, moved, closed or
added a tab, dragged a divider, maximized a pane. Looking (switching tabs, moving the focus,
scrolling, zooming) is not rearranging. A folder still in its automatic arrangement is left
out, so it gets the first arrangement (`folders.md`) of whichever Exodus opens it, and a
change of those rules reaches it. Windows are recorded by ID and Origin short name so that duplicate names remain distinct. In a name a backslash is written `\\`, a line feed `\n`, a carriage return `\r`; in a
folder name also a slash is written `\/`. No other escape exists.

A window is found by its id when the window of that id still has that name, else by its name
(first in the folder, then anywhere). Origin lets two windows share a name, so before version 4
a pane showing the second `Book1` came back showing the first (QA round three); and before
`max-group` a graph split off a maximized pane was hidden after reopening.

## The desktop of a folder

Version 6 adds, after `link-x` and before the `folder` blocks, one block for each folder whose
desktop the user rearranged (`folders.md`, "Desktop and grid"):

```
exodus-layout 6
view grid
desktop /Figures
  area 0 0 1900 900
  usual 640 480
  minimized 300 40 640 480 9 Book1
  window 10 20 640 480 7 Graph1
  window 420 180 800 600 8 Graph2
```

| Line | Meaning |
|---|---|
| `desktop <folder>` | Starts the desktop of a folder; each folder at most once. |
| `area <x> <y> <w> <h>` | The part of Origin's canvas that is fitted into the work area, in Origin's pixels. Required, first. |
| `usual <w> <h>` | The usual size of a window there, which decides how far small windows move apart. Optional; absent means the area. |
| `window <x> <y> <w> <h> <id> <name>` | A window and its place on that canvas. The lines run from the back to the front; the last one has the focus. |
| `minimized <x> <y> <w> <h> <id> <name>` | The same for a window on the shelf, in the shelf's order. |

Numbers are finite, sizes above 0. A window that fills the area is not recorded: the folder opens
on its desktop. Version 6 is written only when the file holds a desktop or `view grid`, so a
project without either stays readable for earlier versions of Exodus.

## Imported sheets remember their file

A book, sheet or run of columns made by File > Import remembers where it came from, so Exodus
can offer to read the file again when it changes (`docs/parity.md`, "Import that watches
instead of Data Connectors"). This is one `source` block per imported sheet, between the
`link-x` lines and the first `folder`. A file that has any is written as **version 5**; one
without stays version 4, so an older Exodus keeps reading it. Version 5 is version 4 plus
`source` blocks.

```
exodus-layout 5
source 7 Book1
  sheet messung
  kind book
  path /data/run 1/messung.csv
  stamp 1234 1700000000123456789
  table 0 messung
  col A
  col B
  encoding Latin-1
  delimiter Semicolon
  decimal Comma
  headers 2
  roles longname units
  skip-comments no
  type 1 text
folder /
  ...
```

| Line | Meaning |
|---|---|
| `source <id> <name>` | Starts a block: the book the data went into, as a `tab` line names a window. Any number. |
| `sheet <name>` | The sheet of that book. Required. |
| `kind book\|sheet\|columns` | A new book, a new sheet of an existing book, or columns appended to a sheet. Required. |
| `path <path>` | The file, as the person chose it. Required. |
| `stamp <size> <mtime>` | The file's size in bytes and modification time in nanoseconds since 1970 when it was read. Required. |
| `table <n> <name>` | Which table of the file this is: the sheet of a workbook by number and name; `0` and the file's name for a text file. Optional. |
| `col <name>` | A column of the sheet that this import made, in the order of the file's columns; any number. A re-import writes the file's columns into these by name. |
| `encoding`, `delimiter`, `decimal`, `headers`, `roles`, `skip-comments`, `type <n> <type>` | The import settings, each only when the person (or a script) set it; one left out was guessed anew for each reading. `encoding` is `UTF-8`, `UTF-16 LE`, `UTF-16 BE` or `Latin-1`; `delimiter` `Comma`, `Tab`, `Semicolon` or `Whitespace`; `decimal` `Point` or `Comma`; `roles` a list of `longname`, `units`, `comments`, `skip`, one per header line; `skip-comments` `yes` or `no`; `type` sets column `n` (from 0) to `numeric`, `text` or `date`. |

Strings are written as window names are (`\\`, `\n`, `\r` escaped). A source whose window the
project no longer has is left out when the layout is read. The remembered stamp is the file as
last read into the sheet: after the file changes, it stays until Re-import (or Undo of it)
changes it, so the offer is there again after a restart. An unsaved new project keeps its
sources in memory only. Nothing of this is written into the Origin file.

## Older versions

Version 3 is read as version 4 without ids and `max-group`: windows by name.

Versions 1 and 2 were written while a folder's automatic arrangement merged overlapping windows
into tabs (at most six panes), and saved every folder visited, rearranged or not. Read now, they
would bring the tabs back. So a file of version 1 or 2 is recognised and not used: the folders
get today's arrangement and the status bar says once `Saved arrangement is from an older
exodus: folders arranged afresh`. The file is replaced by version 3 the next time something
worth saving changes. Linked axes and the folder shown from such a file are not kept either.

## When the file cannot be used

A file that does not start with `exodus-layout`, names an unknown version, or breaks any
rule above is ignored as a whole: the project opens with the default layout and the status bar says
`Layout file ignored:` with the reason and line number. The file is left as it is until the
layout changes and a new one is written.

A window name the project no longer has is left out; a pane that loses all its tabs stays
empty so the split looks as saved. A folder the project no longer has is left out with its
arrangement. The status bar names the missing windows and folders.

The code is `crates/app/src/layoutfile.rs` (format, with round-trip tests),
`crates/app/src/reimport.rs` (the sources, the check and the refresh),
`crates/app/src/interact.rs` (reading and writing) and `crates/app/src/folderview.rs` (the
folders).

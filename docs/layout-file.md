# The layout file

ordinate keeps the arrangement of a project's window in a small text file next to the project:
for each folder visited, its panes, their tabs, which pane has the focus and which is
maximized; which folder is shown; which graphs have their X axes linked. Folders are
workspaces, see `folders.md`. The project file itself is never written for this.

## Name and place

For `/data/R0-2.opj` the layout file is `/data/R0-2.opj.ordinate-layout`: the project's full
file name plus `.ordinate-layout`. The extension stays in the name so that `R0-2.opj` and
`R0-2.opju` in the same folder keep separate layouts.

The window reads it when the project opens and writes it whenever the layout changed (after a
split, a tab move, a divider drag, a link toggle, a switch of folder). It is written to
`<name>.ordinate-layout.tmp` and renamed, so a crash never leaves half a file.

## Format, version 2

UTF-8 text, one statement per line. Leading spaces are ignored (they only show the nesting),
as are empty lines and lines starting with `#`.

```
ordinate-layout 2
active /Figures
link-x Graph1
link-x Graph2
folder /
  focus 0
  pane 0
    tab Book1
folder /Figures
  focus 2
  maximized 0
  row 0.37
    pane 0
      tab Graph1
      tab Book1
    column 0.5
      pane 0
        tab Graph2
      pane 1
        tab Graph3
        tab Notes
```

| Line | Meaning |
|---|---|
| `ordinate-layout <version>` | First line, always. This document describes version `2`; version `1` is still read. |
| `active <folder>` | The folder shown. Optional; absent means the folder the project opens in. |
| `link-x <name>` | A graph whose X axis is linked with the others named this way. Any number. |
| `folder <folder>` | Starts one folder's arrangement; at least one, each folder at most once. |
| `focus <n>` | The folder's focused pane, counted in tree order from 0 (first `pane` line is 0). Optional, default 0. |
| `maximized <n>` | The folder's pane shown alone, same counting. Optional; absent means none. |
| `row <ratio>` | Two children side by side; the first gets `ratio` of the width (0 < ratio < 1). |
| `column <ratio>` | Two children stacked; the first gets `ratio` of the height. |
| `pane <active>` | A pane; `active` is the index of its shown tab among the `tab` lines that follow. |
| `tab <name>` | A window shown as a tab of the pane above it. It may belong to another folder. |

`active` and `link-x` come first. Each `folder` line is followed by its `focus` and `maximized`
lines, then its tree in prefix order: a `row` or `column` line is followed by its first child,
then its second; each child is a `pane` (with its `tab` lines) or another split. Splits nest at
most 64 deep.

A folder is written by its names from the root: `/` is the root folder, `/Raw/Spectra` the
folder `Spectra` inside `Raw`. Only folders visited are written; the others get their first
arrangement (`folders.md`) when shown. Windows are named by their Origin short name (`Graph1`,
`Book1`), not by position, so the file keeps its meaning when the project gains or loses
windows. In a name a backslash is written `\\`, a line feed `\n`, a carriage return `\r`; in a
folder name also a slash is written `\/`. No other escape exists.

## Version 1

Version 1 kept one arrangement for the whole window: `focus`, `maximized` and `link-x` lines in
any order, then one tree, with no `active` or `folder` lines. ordinate still reads it, as the
arrangement of the folder the project opens in, and writes version 2 the next time the layout
changes.

## When the file cannot be used

A file that does not start with `ordinate-layout`, names another version, or breaks any rule
above is ignored as a whole: the project opens with the default layout and the status bar says
`Layout file ignored:` with the reason and line number. The file is left as it is until the
layout changes and a new one is written.

A window name the project no longer has is left out; a pane that loses all its tabs stays
empty so the split looks as saved. A folder the project no longer has is left out with its
arrangement. The status bar names the missing windows and folders.

The code is `crates/app/src/layoutfile.rs` (format, with round-trip tests),
`crates/app/src/interact.rs` (reading and writing) and `crates/app/src/folderview.rs` (the
folders).

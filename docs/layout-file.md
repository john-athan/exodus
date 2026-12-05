# The layout file

ordinate keeps the arrangement of a project's window (panes, their tabs, which pane has the
focus, which graphs have their X axes linked) in a small text file next to the project. The
project file itself is never written for this.

## Name and place

For `/data/R0-2.opj` the layout file is `/data/R0-2.opj.ordinate-layout`: the project's full
file name plus `.ordinate-layout`. The extension stays in the name so that `R0-2.opj` and
`R0-2.opju` in the same folder keep separate layouts.

The window reads it when the project opens and writes it whenever the layout changed (after a
split, a tab move, a divider drag, a link toggle). It is written to
`<name>.ordinate-layout.tmp` and renamed, so a crash never leaves half a file.

## Format, version 1

UTF-8 text, one statement per line. Leading spaces are ignored (they only show the nesting),
as are empty lines and lines starting with `#`.

```
ordinate-layout 1
focus 2
maximized 0
link-x Graph1
link-x Graph2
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
| `ordinate-layout <version>` | First line, always. This document describes version `1`. |
| `focus <n>` | The focused pane, counted in tree order from 0 (first `pane` line is 0). Optional, default 0. |
| `maximized <n>` | The pane shown alone, same counting. Optional; absent means none. |
| `link-x <name>` | A graph whose X axis is linked with the others named this way. Any number. |
| `row <ratio>` | Two children side by side; the first gets `ratio` of the width (0 < ratio < 1). |
| `column <ratio>` | Two children stacked; the first gets `ratio` of the height. |
| `pane <active>` | A pane; `active` is the index of its shown tab among the `tab` lines that follow. |
| `tab <name>` | A window shown as a tab of the pane above it. |

The header lines (`focus`, `maximized`, `link-x`) come before the tree. The tree is written in
prefix order: a `row` or `column` line is followed by its first child, then its second; each
child is a `pane` (with its `tab` lines) or another split. Splits nest at most 64 deep.

Windows are named by their Origin short name (`Graph1`, `Book1`), not by position, so the file
keeps its meaning when the project gains or loses windows. In a name a backslash is written
`\\`, a line feed `\n`, a carriage return `\r`; no other escape exists.

## When the file cannot be used

A file that does not start with `ordinate-layout`, names another version, or breaks any rule
above is ignored as a whole: the project opens with the default layout and the status bar says
`Layout file ignored:` with the reason and line number. The file is left as it is until the
layout changes and a new one is written.

A window name the project no longer has is left out; a pane that loses all its tabs stays
empty so the split looks as saved. The status bar names the missing windows.

The code is `crates/app/src/layoutfile.rs` (format, with round-trip tests) and
`crates/app/src/interact.rs` (reading and writing).

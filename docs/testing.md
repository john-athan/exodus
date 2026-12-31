# Testing the app by script

`exodus --script <file.opj|example:|synth:ROWSxCOLS> <script.txt> <outdir>` opens the file (or a
generated sheet or bundled example) in an offscreen window and replays a script through the same event handler the
real window uses: clicks, drags, keys, typed text, menu items, pastes. `shot NAME` renders
`<outdir>/NAME.png`; every line is timed into `<outdir>/log.txt`, a handler or frame over 16 ms
marked `SLOW`. Nothing touches the screen, the pasteboard or another application. The commands
and targets are listed at the top of `crates/app/src/script.rs`.

`save PATH` writes the sheet edits to another path through `ProjectEdit` and reads them back.
`open corpus:NAME` copies a corpus file into the output folder and opens the copy; `filesave`,
`filesaveas`, `panel PATH`, `button NAME`, `verify` and `reopen` then drive File > Save on that
copy and compare the file read back with the window. `$DIR` in a line is the output folder.
`recovery DIR` keeps a [crash journal](recovery.md) in `DIR` and `crash` kills the process.
Every command that writes refuses a path under `~/Downloads`; the corpus is only read.

## Comparing with Origin's thumbnails

An `.opju` stores a picture of each graph window, at most 200 px. `exodus --compare FILE OUTDIR`
draws every graph that has one, scores how far the two differ and prints one tab separated line
per graph: file, graph, score (0 alike, about 100 worst), the sub-scores, badge level and reason
(with the layout's warnings), the offset that laid our drawing over theirs, flags and the picture
written, if any. Ours is on the left, Origin's on the right; pictures are written from score 12,
for every graph with `--pictures`. To rank many files:

```sh
cargo build --release -p exodus-app
tools/re/thumbcheck.sh list.txt out    # out/ranking.tsv, worst first; 6 files at a time
```

The corpus takes well under two minutes. The score (`crates/app/src/thumbcheck.rs`) compares ink
by hue, grey ink and filled area on a coarse grid, and asks which coloured, dark or shaded pixels
have no counterpart within two pixels, over the page and in the worst of twelve tiles. It ranks,
it does not judge. Look at the picture before believing a number:

- Thin lines come out paler in Origin's small picture than in ours. Such graphs score up to
  about 60 with nothing wrong.
- A thumbnail can show a zoomed part of the page, be older than the data (`blank-thumb`,
  `data-moved`) or carry Origin's own "Speed Mode is On" and lock icons.
- `dark` means Origin's dark mode was turned back to black on white.
- Small but real faults score low: an error band drawn as error bars, or one exchanged panel,
  scores between 15 and 30, among many graphs that only differ in type.

## Mac window and system dialogs

Use separate disposable copies of `web/example.opju` in a temporary directory. Leave the
bundled example and corpus files alone. Run the app from `tools/bundle.sh --no-install`.

1. Open a copy. Choose Book2 and change A1 from 80 to 218.125. Press Return. The window
   should show an edited dot. Cancel Close, Quit and File → Save As in turn. The dot and
   the new value must remain after each cancellation.
2. Close again and choose Save. Reopen the file and verify the value. Compare its
   `.exodus-backup` with the original example using `cmp`. They should be identical.
3. Edit another disposable copy and use Save As to create a fresh file. Verify the window
   title changes and the dot clears. Reopen the new file and check A1. Compare the file
   you saved from with the example. It should still be identical.
4. Choose Graph15 and export a PNG at 114 mm and 600 dpi. Check that the system panel
   proposes a PNG name. The file should measure 2693 × 2154 px. Repeat in dark appearance
   and compare the two PNG files. The selection markers belong only to the window.

## Regression scripts

`crates/app/tests/scripts/*.txt` replay in `cargo test` (`script::tests`). The first line names
the project. Use `# file: example:` for the bundled document and its real Save a Copy path,
`# file: synth:RxC` for a generated worksheet or `# file: corpus:NAME` for a real project.
A missing corpus skips its cases unless `EXODUS_REQUIRE_CORPUS` is set. `expect TEXT` looks
at the latest command output and window state. `expectnot TEXT` checks the state.

To reproduce the source and keyboard workflow without a private project, run

```sh
cargo build -p exodus-app
target/debug/exodus --script example: crates/app/tests/scripts/ui1-linked-source.txt "$(mktemp -d)"
```

Use `motion off` for still captures. `contrast on` and `opaque on` exercise display preferences.
Use `cancelpointer` during a held drag to simulate interrupted input. `tool:`, `trace:`,
`sample:`, `panel:` and `dock:` address controls through the same geometry used to draw them.
Layer, plot and source row indices in script targets are zero-based. The interface displays
row numbers starting at one. The `describe` command prints the focus or selection description.
[Browser checks](web.md) cover DOM input, canvas rendering, offline launch, touch and
asynchronous saves.

| Script | Finding |
|---|---|
| `ui1-linked-source` | Select a sample and follow its X/Y cells through a trace change, two row steps, the full workbook, a return to the figure and the sheet picker. |
| `ui2-figure-style` | Drag the line width, cancel and undo. Check the example’s save sheet, export dimensions and a drawing report. |
| `ui3-workspace-sizes` | Project and inspector drawers, landscape Source, desktop Overview and a short inspector with scrolling controls. |
| `ui4-paged-import` | Page through a narrow import table and change the type of the intended column. |
| `ui5-new-graph-copy` | Create a graph in the example, cancel a close, undo, redo, save a copy and reopen its companion. |
| `st1-compare-groups` | Compare on groups, two factors and paired rows: recommended test, another one, Add to project, undo, redo, save and reopen. |
| `st2-compare-values` | A column against a typed value, relation, correlation matrix, counts, Copy, save and reopen. |
| `st3-analysis-graphs` | PCA, k-means, survival, ROC, histogram and Q-Q plot with their graphs, save and reopen. |
| `st4-describe-sample` | Welch ANOVA and Describe on the sample's photoluminescence columns. |
| `st5-analysis-recovery` | Added results come back after Restore; Undo after a save counts as unsaved and Redo does not. |
| `qc1-quality` | individuals chart of the NIST flow rates, subgroups named by a column, specification limits, the warnings, Add as one step with three graphs, save into the file and reopen; screenshots light and dark |
| `qc2-brackets` | brackets on a graph of three groups, saved into the file and reopened with brackets and group names, the density curve with each bandwidth, the histogram added and saved |
| `qc3-matrix` | the correlation matrix as colours, light and dark |
| `qc4-recovery` | control charts and a histogram come back after Restore, save and verify; Undo after that save counts as unsaved |
| `ui6-fit-and-copy` | A style edit and a fit of a stacked plot save together and read back. |
| `fit-saved` | Fits with bounds, x range, bands, a further function, a global fit and a fit of all plots, each saved, reopened and verified; screenshots light and dark. |
| `fit-saved-legend` | A saved fit keeps its line in the legend, in a graph whose stored legend text is not the one shown. |
| `fit-new-graph` | A graph made here and a fit on it in one Save; reopened live; the fit removed again, which is a change and says which workbook stays. |
| `fit-recovery` | The same graph and fit, lost in a crash, restored and saved. |
| `ui7-measurement-copy` | Edit a measurement from Source in its workbook. Check the figure readout through undo, redo, Save a Copy and reopening. |
| `d2-numbers-and-text` | text that looks like a number, `1e309`, -0, cell names |
| `d4-writer-limits`, `d4-rows` | what the writer refuses is refused while typing and pasting |
| `p4-paste-copy` | a large paste and copy, whole and undoable |
| `i5-import` | the import sheet: guesses, overrides, UTF-16, Latin-1, xlsx sheets, append, save refusals |
| `n1-new-workbook-saved` | an imported workbook and sheet both guard close, edits undo to their saved state, and the reopened file matches every cell |
| `i1-click-after-refusal` | a click lands on the field that was on screen |
| `i2-i3-splits` | a split of a maximized pane, the least pane size |
| `i4-fit-messages` | division by zero, more parameters than points |
| `w1-w2-axis` | a log axis step, no stale status after menu Undo |
| `q1-empty-cells-opj`, `q1-empty-cells-opju` | an inserted empty cell is still one after Save and reopen |
| `q5-new-column-opj`, `q5-new-column-opju` | a new numeric column is written numeric and reads back so |
| `q9-copy-without-count` | Save a Copy Without counts what the refusal sheet counted |
| `q12-backup-note` | the backup note goes with the next action |
| `q14-new-column-mixed-opj` | in a file without a numeric column a new column is mixed in the window and in the file |
| `d1-books-named-alike` | of two workbooks named Book1, a typed cell, an inserted row, undo and redo and Save reach the one edited only |
| `r1-paste-into-hidden-book` | Cmd-V and Cmd-X never reach a book that is no longer on screen |
| `r2-layout-two-books-one-name` | a layout names windows by id: the second of two books named alike comes back |
| `r3-new-graph-hidden-after-reopen` | the panes shown with a maximized one come back after reopening |
| `r4-save-commits-refused-edit` | Save, a click, Tab never answer the question of a refused cell; Save stops and says why |
| `a3-links-follow-edits`, `a3-opj-formula-link` | link cells follow the cells they read at once, through undo and Save; typing into them is refused |
| `a4-date-cells` | date columns show, take and save dates as Origin's day numbers |
| `a5-date-display` | a date column with a time on any row shows it on every row (`shown R C` logs a grid cell's text) |
| `q4-r1-close-tab-drops-refused-text`, `q4-r2-double-click-drops-silently` | text a tab close or a double click drops is said, and the note lasts until the next edit |
| `q4-r3-undo-leaves-stale-refusal` | Undo Typing takes the question back with the text |
| `q4-r4-close-question-hides-typed-text` | closing names the cell with typed text; Return keeps editing, only Close Without It drops it |
| `q4-d1-paste-dates-into-date-column`, `q4-d2-invalid-date-message` | pasted dates are day numbers; text meant as a date says why it is none |
| `q4-date-copy-width-axis` | Copy gives dates that paste back bit for bit, date columns are wide enough, an hour axis on Auto ticks in minutes (`texts` logs a graph's texts) |
| `q4-sheet-tabs` | every sheet of a book is reachable by tab, inspector and Ctrl-Page Up/Down; edits, undo and Save reach the right sheet |
| `q4-t1-hash-in-expect-is-a-comment` | a quoted `#` in a script line is not a comment |
| `q4-v1-strip-and-tree-name-alike` | the plot strip and the tree number windows of one name |
| `g1-folder-grid-scrolls` | the grid of a folder of many windows scrolls over graphs shown whole, tab bars, sheets at their end, by its bar and Option-Page Down; a gesture keeps its target through its glide (`scroll ... begin\|fingers\|momentum`, `gridbar:` targets) |
| `f1-fit-pane-and-folder-switch` | a graph pane is fitted (8 pt margin) and neither scrolls nor pans at the fit; clicking a window of another folder switches to that folder, a root window alone |
| `m2-motion-overlays` | with motion on, the export sheet and a context menu are sampled mid fade (`overlay NAME mid`, amount strictly between 0 and 1), at rest and idle (`animating no`); a click during a close acts at once; Reduce Motion gives no slide (`overlay export noslide`) |
| `f2-fit-touches-pane` | `fitcheck`: every unzoomed graph page touches its pane's drawing area on width or height, 8 pt margin, centred (1 pt), wide, tall and square pages, grid and single pane, after resizes, with motion |
| `a6-report-links` | report links show the stored report's values (row label, value ± error, statistic) or a muted `Sheet · Node`; the model keeps the link text, `verify` finds no difference |
| `x2-axis-format` | the axis format section: number format, decimals, label size, tick direction and length, opposite axis, grid, reverse, rescale, a break; one undo step each; Save and reopen read them back (`axisinfo` logs the axes, `axfmt:CTL` targets) |
| `v1-names-alike` | two windows of one name are `Book1 #1` and `Book1 #2` wherever a name shows |
| `u1-sheet-tabs-and-headers`, `u2-header-alignment` | the grid ends on a whole row above the sheet tabs, every tab is in the bar, a column fits its header, headers align with their cells, and a hint says columns continue right (`state` logs `grid layout`) |
| `u3-link-x-and-tree-dot-tips` | the Link X icon and the tree dot have tooltips (`tooltip T`) and the icon's state flips |
| `u4-inspector-graph` | ranges low to high with "reversed", per plot its points or why none (`graphinfo`) |
| `u5-note-wrap` | a note wraps to its pane (`noteinfo`) |
| `e1-export-graph` | the export sheet's chips, typed width, save panel request and `export` for each format; Copy Graph |
| `u6-warning-click` | a warning naming a window opens it, switching folders (`warnings`, `warning:K` targets) |
| `rc1-recovery`, `rc2-recovery-import` | [crash recovery](recovery.md): the question, Restore, undo across it, a save in between, a file changed on disk, an imported workbook restored and saved |
| `pr1-process` | every operation of Process previews on a PL spectrum of the example, Escape writes nothing, Apply is one undo step; even grid then spectrum into a new graph; a worksheet column; Save and reopen; Undo after Save is an unsaved change |
| `pr2-peaks` | the peak workspace: anchors dragged and removed, a peak added and removed, a fit that does not converge cannot be applied, a held position, the threshold, a peak outside the shown range, Apply, undo, Save and reopen, Undo after Save |
| `pr3-process-formulas` | a live formula column is smoothed; a formula that reads the result follows an edit of it, Undo and Redo |
| `t1-tree-edit`, `t2-tree-notes`, `t3-tree-sheets` | [structural changes](format/tree-edit.md): rename in place, new folder, move by menu and drag, duplicate, delete and Undo, note editing, sheet menu, refusals with reasons, Save, reopen, verify |
| `t4-graph-undo-duplicate` | a saved graph undone is an unsaved change Save writes; duplicate of a graph |
| `t5-graph-then-rename`, `t6-fit-then-rename`, `t7-analysis-undo-save`, `t8-delete-with-graphs`, `t9-delete-with-new-graph`, `fit-saved-rename` | structural steps beside a graph not yet written and a fit of the session, a saved analysis result undone and saved, deleting a workbook with its graphs |
| `rc2-recovery-tree`, `rc3-recovery-notes`, `rc4-recovery-names-alike` | structural steps restored from the crash journal, windows of one name told apart |
| `x1-plot-style` | a plot's colour, width, symbol and size change from the inspector, one undo, Save and reopen read them back (`plotstyle` logs the styles) |
| `m1-masked-points` | masked points: the graph inspector counts them (`graphinfo`), a fit leaves them out and its report says "N points masked, excluded" (`noteinfo` logs `note line:` each), cells of masked rows are red (`shown`) |
| `z1-plot-edit-opju`, `z1-plot-edit-opj` | plot type (scatter, line + symbol, step), hollow symbols, no line, a hidden plot shown (Undo and Redo), a plot hidden, a column header dragged onto a graph pane (`dragcol`, `hidden`, `hiddenrow:L,K`, `style:type:K`); one undo step each, Save and reopen read them back |
| `y2-add-text-menu` | Graph > Add Text is on with a graph pane and off with a worksheet; menu then click puts a text there and opens it like T; a text typed near the right or bottom edge or on a zoomed page is drawn inside its pane while its stored position stays (`objfield` logs the field against the pane); Undo removes it |
| `s1-project-search` | Cmd-F and the magnifier open the search; a query finds a folder, a window long name, a graph axis title and a cell; a click on a cell result of a window in another folder switches the folder and selects the cell in view; Up, Down, Return; Esc closes (`searchinfo` logs the query, the results and where the cell is) |
| `o1-origin-preview` | a graph Exodus cannot draw shows Origin's thumbnail with a badge and the inspector says "Not decoded: <reason>"; Export Graph and Copy Graph are off for it and `export png` writes the stored picture; a drawn graph has a toggle between the two (`origin`, `originbadge`, `origintoggle:`) |
| `t1-title-double-click` | a press on the title strip asks for a window drag, a double click for the System Settings action (`requests` logs them); a click below asks for nothing |
| `t2-folders-collapsed-on-open` | a project opens with every folder collapsed but the ancestors of the shown one (`folders` logs each); a row click shows a folder, the triangle folds it |
| `c1-tree-menus`, `c2-worksheet-menus`, `c3-sheet-tab-menu` | right-click menus of tree rows, cells, headers, row numbers and sheet tabs: items, shortcuts, enabled state, the items' effects (`rclick`, `ctxmenu`, `choose "Plot As > Scatter"`, `clip`; Copy and Paste run the menu bar's action with the script's pasteboard) |
| `c4-graph-menus`, `c5-text-legend-menus`, `c6-tab-menus`, `c7-origin-toggle-menu`, `c8-note-menu` | menus of the graph page, plots, axes, texts, the legend, pane tabs, the Origin comparison toggle and notes (`plotstyle` also logs the inspector's tab) |

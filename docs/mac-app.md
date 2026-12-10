# Exodus as a Mac app

Everything in the window is drawn through `scene`. Native are the menu bar, the open and save panels,
the alert for a file that cannot be opened, and text input.

## Menus

The menu bar is data in `crates/platform-mac/src/menu.rs`; AppKit builds it from there and
`exodus --ui` prints it with each item's state into `menus.txt`, since menus cannot be
rendered offscreen. Items that act on a window go to `App::menu_state` and `App::perform`
(`crates/app/src/menus.rs`).

| Item | Key | Does |
|---|---|---|
| Open..., Open Recent | Cmd-O | Open panel for .opj and .opju; the system's recent list |
| Import... | Cmd-I | Open panel for data files (.csv .tsv .txt .dat .tab .xlsx .xlsm .xls), then the import sheet |
| Save | Cmd-S | Writes the sheet changes into the file, or explains why nothing was written ([saving.md](saving.md), "In the app") |
| Save As... | Shift-Cmd-S | Save panel for the file's own extension; the window then shows the new file, its layout and graphs files copied beside it |
| Close Tab | Cmd-W | Closes the open tab; with none, the window (the title says so) |
| Close Window | Shift-Cmd-W | Closes the window |
| Undo, Redo | Cmd-Z, Shift-Cmd-Z | The history, titled with the step ("Undo X range of 2 linked graphs"); in a field, "Undo Typing" |
| Cut, Copy, Paste, Select All | Cmd-X, C, V, A | The open field; else, in a worksheet, Copy puts the selected cells, rows or columns on the pasteboard as tab-separated values (numbers as the shortest text that reads back as the same double, no locale, missing values empty), Cut copies and clears them as one undoable step, Paste writes a tab-separated block at the selection as one undoable step (rules in [worksheet.md](worksheet.md)), and Select All takes every cell of the focused grid |
| Export Graph... | Cmd-E | A sheet over the window for the focused graph, then the native save panel; see "Export" below |
| Copy Graph | Shift-Cmd-C | The graph as PDF (the page's own size) and PNG (3 pixels per point) on the pasteboard |
| Find in Project | Cmd-F | Opens the search field at the top of the sidebar and gives it the keyboard; open already, selects its text (see "Search") |
| Show/Hide Inspector | Cmd-Opt-I | |
| Plot > Plot Selected Columns... | Cmd-P | Opens the plot strip for the selected worksheet columns; the graph it makes is kept beside the project ([companion-graphs.md](companion-graphs.md)) |
| Fit Page, Zoom In, Zoom Out | Cmd-0, Cmd-=, Cmd-- | The focused graph's page (plain `0` still fits too) |

Cmd-W closed a tab before the menu bar existed, so it still does; the window has Shift-Cmd-W.

A split refuses to make a view narrower than 220 pt or shorter than 160 pt and says so in the
status bar. Splitting a maximized view splits only what is on screen: the new view shares the
area with it while the rest stays hidden; a double click on either tab shows every view again.

Scripted, offscreen checks of the window: [testing.md](testing.md).

## Context menus

Right click, Ctrl-click and a two-finger click open a menu for the item under the pointer, after
selecting it as a left click would (a tab becomes active, a plot, axis, text or the legend is
selected, cells and columns are selected unless the selection holds them). The menu is drawn by
the application (`ctxmenu.rs`), as the worksheet's menu always was: the same code lays it out
for scripts and PNGs, and it has submenus (a flyout, opened by hover, click or Right arrow),
check marks, shortcuts right-aligned, Up/Down/Return/Esc keyboard navigation, and it stays inside the window.
Every item runs the code of a command that exists: a menu bar action (Cut, Copy, Paste, Select All,
Export Graph, Copy Graph, Fit Page) through `Request::Perform`, so the platform reads and writes
the pasteboard exactly as the menu bar item does; an inspector control (`style_do`, `fmt_do`,
`object_button`); or a key (`split_focused`, `close_focused_tab`). Right click on a tree row does
not open the window (a left click does); the row is tinted while the menu is open.

| Target | Items |
|---|---|
| Tree, window row | Open; Open in New Tab; Open in Split Right; Open in Split Below; Show in Folder; for a graph Export Graph... (Cmd-E), Copy Graph (Shift-Cmd-C), off while Origin's picture shows |
| Tree, folder row and PROJECT | Open; Expand All Below; Collapse All Below (each off when nothing is left to do) |
| Worksheet cell | Cut, Copy, Paste, Clear; Plot...; Insert Row Above, Delete Row; Insert Column Left, Delete Column |
| Worksheet column header | Cut, Copy, Paste; Plot...; Plot As > Line, Scatter, Line + Symbol, Column; Set As > X, Y, Z, X Error, Y Error, Label, Disregard; Insert Column Left / Right, Delete Column; Clear Column; Set Column Values...; Statistics and Properties (the inspector) |
| Row number | Cut, Copy, Paste; Insert Row Above / Below; Delete Row; Clear Row |
| Sheet tab | Select All Cells; Copy Sheet |
| Pane tab | Close Tab (Cmd-W); Close Other Tabs; Maximize Pane or Show All Panes; Split Right (Cmd-\); Split Below (Shift-Cmd-\); Move to New Split Right / Below |
| Graph page | Add Text Here; Rescale All Axes; Fit Page (Cmd-0); Export Graph...; Copy Graph; Show Origin's Preview or Show Exodus's Drawing |
| Plot (line, point) | Style (the Style tab); Change Type > the seven types, the current one checked; Hide Plot; Fit... (the Fit tab); Select All Points |
| Axis (line, title) | Format... (the format section); Rescale to Data; Reverse (checked when reversed); Add Break... |
| Text, legend | Edit; Delete; Bigger Font; Smaller Font; Regenerate Legend (legend only) |
| Note | Copy Note Text |

A refusal of the file writer (a style or axis control it cannot store) shows in the status bar and
in the inspector, which opens. Left out because the command does not exist yet: rename, duplicate
and delete of windows, folders and sheets, New Workbook or Graph Here, sort, mask, fill, paste on a
graph, a note's Cut, Paste and Select All ([features.md](features.md)). Rescale All Axes is one undo
step per axis. Scripts: `rclick TARGET`, `ctxmenu`, `choose "Plot As > Scatter"`, `clip TEXT`
(`c1-tree-menus` to `c8-note-menu`, [testing.md](testing.md)).

## Title strip

The window has a full-size content view under a transparent title bar, so the application's
own title strip (the top 40 points: file name, zoom badge) takes every click and AppKit never
sees a double click on a title bar. The strip stands in for it: a double click outside the zoom
badge makes the application push `Request::TitleDoubleClick`, and the platform layer does what
System Settings says ("Double-click a window's title bar to": `AppleActionOnDoubleClick`
"Maximize" or "Fill" or missing zooms, "Minimize" miniaturizes, "None" does nothing; the old
bool `AppleMiniaturizeOnDoubleClick` counts only when the text is absent;
`TitleDoubleClick::from_defaults`, unit-tested). Any other press in the strip pushes
`Request::WindowDrag`, which calls `performWindowDragWithEvent:` with that press (`ffi.rs`).
The window buttons are AppKit's own. Proof: script `t1-title-double-click` logs the requests;
the harness cannot zoom or drag a real window, so the live behaviour is checked by hand.

## Export

Export Graph opens a sheet drawn by us (`exportview.rs`): format (PDF, SVG, PNG, TIFF), width
(single column 85 mm, 1.5 column 114 mm, double column 174 mm, or a typed width of 20 to 1000
mm) and, for PNG and TIFF, 300, 600 or 1200 dpi. The height follows the page's aspect. The sheet
says the size in mm and pixels and the size of the smallest text at that width ("Smallest text
6.2 pt"); under 6 pt it warns. Export... asks for the file in the native save panel, named after
the graph's long name, else its short name. The file is the page as laid out, on white, light
theme, no window chrome. PDF is written through a CoreGraphics PDF context (text stays text, fonts
embedded), SVG by the scene's own writer, PNG and TIFF through ImageIO with the dpi recorded.
Scripts: `export pdf|svg|png|tiff MM [DPI] PATH`, `menu ExportGraph`, `click exp:png|w114|d600|custom`
(`crates/app/tests/scripts/e1-export-graph.txt`). The live save panel has not been driven in a real
window yet.

## Import

File > Import... and a data file dropped on a window open the import sheet (`importview.rs`, reading
by the `exodus-import` crate). The sheet previews the first 2000 rows as they will land and shows
every guess as an outlined chip: encoding (UTF-8, UTF-16 with a byte order mark, Latin-1 read as
Windows-1252), delimiter (comma, tab, semicolon, whitespace), decimal point or comma, the header
lines with the role of each (long name, units, comments, skipped), and the type of each column
(numeric, text, date). A click sets one (filled chip); a second click gives the guess back. Import
goes into a new workbook, a new sheet of the focused book, or appended columns of the focused
sheet; several files make a workbook each or a sheet each in one workbook, with the same settings,
and the problems of each file are listed in the warnings panel (`W`). The whole file is read in a
stream (4 MiB longest line, 32 million cells, 256 MiB of text); a cut file says so. An `.xlsx` is
read by our own zip and XML readers, an `.xls` (Excel 97 to 2003, and Excel 5/95) by our own
compound file and BIFF readers; formulas show their cached value, and the sheet says so.
Return imports, Esc cancels. Scripts: `import`, `importset`, `importgo` (`i5-import`).

Re-import (`reimport.rs`): what an import makes remembers its file, the file's size and modification
time and every import setting, in the project's `.exodus-layout` file (`layout-file.md`; in memory for
an unsaved project). The window compares size and modification time when Exodus becomes the
active app again and after events, at most every 0.5 s (no thread, no watcher, no clock); when a file changed, a quiet bar over the book
reads "name changed on disk" with Re-import and Dismiss, and a missing file says so. Nothing is read
again by itself. Re-import runs the import code with the remembered settings and writes the new
data into the columns the import made, as one Undo step; graphs and fits follow. The book, tab and
sheet tab menus have Re-import from and Show Source (the inspector names the file). Not on the web.
Scripts: `sourcecheck`, `source:reimport`, `source:dismiss` (`i6-reimport`).

Saving: the file writer edits the windows a file holds and cannot create one yet, so a new
workbook, a new sheet and a date column imported here are session-only: Save lists each with its
reason and closing asks first. Columns appended as numbers or text save like any edit. The imported
file's name is the book's comment.

## Documents

Each file is its own window. More open from File > Open, Open Recent, the Finder, the Dock
icon and a file dropped on a window; a file that is already open brings its window forward.
From a shell, `exodus a.opj b.opju` opens both; a file that cannot be read stops the process
with its reason, as before. Started from the Finder with no file, the open panel asks for one.

Closing a window or quitting with unsaved sheet or graph axis changes asks first, in a sheet
drawn over the window: Save (Return), Don't Save (Cmd-D), Cancel (Esc). Changes that last only
for the session (fits) ask too, with Close and Cancel when there is nothing to save. Quitting asks
each such window in turn (`App::needs_asking`); Cancel, or a window showing why a save failed,
stops the quit, and so does a window list that cannot be read at that moment. The close button
shows AppKit's dot and the title strip says "Edited" while the file lacks a sheet change or
an axis change of one of its graphs (`App::edited`, `App::should_close`, `App::requests`).

## Text input

While a field has the keyboard (`App::text_field` answers its caret box), keys go through the
system's input methods (`NSTextInputClient` on the view): dead keys, Chinese and Japanese input
methods, the emoji picker. A composition arrives as `Event::Compose` and is drawn at the caret,
underlined, the clause being converted underlined heavily; committed text arrives as
`Event::Text`. Return, Tab, arrows and Escape still arrive as keys. Command and Control keys
never go to the input methods.

## Tooltips

The view has one native tooltip rect (`addToolTipRect:owner:userData:` in `ffi.rs`); AppKit asks
the view for the text under the resting pointer, and `App::tooltip` answers per point (`None`:
no tooltip). Today two controls answer (`Viewer::tooltip_at`):

- **The Link X icon** in a graph pane's tab bar. The tooltip says what it does (while on,
  zooming or typing this graph's X range sets the X range of every other graph with the link
  on) and whether it is on; the icon takes an accent tint when on. A click flips it.
- **The dot at the right of a tree row.** It means the window is open in a view other than the
  focused one. A name ends in an ellipsis before the dot (and before the ring of a graph made in
  Exodus that the file does not hold yet).

`tooltip T` in a script logs what the pointer at T would show. Offscreen runs cannot show the
native tooltip itself.

## Search

The field at the top of the sidebar (magnifier button, tooltip "Search the project (Cmd-F)"; Cmd-F;
Edit > Find in Project) searches the whole project, folders and windows alike, ignoring case and
diacritics ("uber" finds "über"). A match is a line that holds every word typed, as a
substring. Searched: folder names; window names and long names; sheet names; column names, long
names, units, comments; cells as the grid shows them (numbers in the grid's format, dates as
dates); note lines; axis titles, legend and text labels of graphs (escapes resolved); plot names.
Not searched: matrix values, cells that are report links, window comments (the model has none).

Typing filters the tree live: matches, the folders above them (open), and a count badge on each
window whose content matches. Under the tree a list groups the matches by window: a tag (cell
name, NOTE, AXIS, ...), a snippet with the match in the accent colour, a tooltip with the whole
text; "First 500 of N results" when more. A click on a result, or Up/Down and Return (the first
is highlighted), shows the window through the tree's own path (`open_row`, so another folder
comes on screen) and then the match: cell or column selected and scrolled to, graph text, axis,
plot selected, note line marked. A click on a window of the filtered tree also reveals its first
match. Esc clears and closes; Cmd-F again selects the text. The field takes input methods like any
other field.

Index (`search.rs`, `searchview.rs`): one folded text per window and one per worksheet column,
built when the field opens (columns on all cores) and rebuilt when the project changed and the
field is used again; an edit while the field is idle only marks it stale. At most 64 MB of cell
text is kept ("not all cells" shows beyond it). Measured (release, M-series): the 7.3 million
cell file `19151523__Figure3-Er-...opju` builds in 100 ms and answers one to three character
queries in about 40 ms, longer words in 10 to 15 ms; the 148 MB file builds in 420 ms. Scripts:
`searchinfo`, targets `search:field|button|hit:K|group:K`, `menu Find`
(`crates/app/tests/scripts/s1-project-search.txt`).

## Plot styles

Selecting a plot (click its line or legend entry, double-click a point, or click its row in the
graph inspector) shows the inspector's Style and Fit tabs. Style holds colour (default palette,
the graph's own colours, a hex field, line or symbols for line + symbol plots), line width and
style, symbol shape, size and fill, Hide plot and Match others. Each choice applies at once, is
one undo step and marks the project edited; Save writes it (`save.rs` `plot_steps`). Shift-click
more plots and one choice reaches all of them. A control the file writer cannot honour is dimmed
and its tooltip says why (`plotstyle.rs` `refusal`); a match or multi-plot choice names what it
left out under the controls. The rows of the graph inspector also select axes, whose fields
(range, step, minor ticks, scale, title) are then editable. Script targets: `style:CTL`,
`plotrow:L,P`, `axisrow:L,x|y`; `plotstyle` logs the styles.

## Zoom to a rectangle

Option-drag over a plot draws a rectangle; on release it becomes the X and Y range of the layer
the drag started in, one undoable step, the X range carried to linked graphs. A double click on
the empty plot area puts both back to the file's ranges, also undoable. Axes with a break or a
probability scale are not zoomed this way.

## Motion

Splits, closes, drops, maximize and the inspector move on a 160 ms spring; zooms, resets, typed
ranges, linked X and their undo glide 200 ms in the axis's scale with real tick labels; a folder
switch cross-fades 120 ms; undo and redo tint what they changed for 400 ms, then fade; hover
and a new selection fade in. Input always acts on the target state; with Reduce Motion on,
movements arrive at once and fades last 100 ms. The clock stops at rest. Details and measured
costs: [motion.md](motion.md).

Sheets and menus fade too. The export, import, save and plot-strip sheets open in 180 ms
(backdrop dims from 0, the sheet fades in and slides down 12 pt, the strip grows from 0.98) and
close in 140 ms, ease-in. A context menu pops in 100 ms from its click point and fades out 80 ms
when dismissed; choosing an item closes it at once. The warnings panel and the search results
fade 150 ms, a status message 120 ms in and 160 ms out, and the inspector's Style and Fit tabs
cross-fade 120 ms. Only drawing follows: a closed sheet is closed in the model, so a key or click
during its fade acts on what is underneath, and the closing frame is a copy of its last one
(`overlay.rs`, `Viewer::overlay`). With Reduce Motion these are 100 ms dissolves with no slide or
growth. Not animated: native tooltips (AppKit draws them), the Origin preview toggle (the scene's
pictures have no opacity), tree folder expand and collapse (rows have no per-row offset).
`motion on` scripts sample a frame with `overlay NAME mid|slide|noslide|rest` and `animating
yes|no`; see `m2-motion-overlays`.

## Custom fit model

The fit card's ninth chip, Custom, takes a formula in x, such as `y = y0 + A*exp(-x/t)`
(`customfit.rs`, `fitcustom.rs`). The independent variable is `x`; every other name is a
parameter, listed in the order it first appears, each with a start value (1 until typed over,
by name). The formula goes through `exodus_expr::FitModel`, so the fit uses the analytic
Jacobian. A mistake shows under the field with its span underlined. The result, the badge
("Converged, poorly determined" and the others), locks, report, residuals and undo are those of
the built-in models, because a typed model is the same kind of fit record. Rows with a missing
x or y are left out before the fit; the fit crate's refusal of a missing value
(`FitError::MissingInput`) is shown as a plain sentence if one ever got through. Editing the
formula of a fitted typed model fits again as one undoable step. Before a fit starts, more free parameters than
points are refused as underdetermined, and a model that is NaN or infinite at a point is refused
with that point named: when it stays so at other parameter values too, the reason blames the
formula (a division by zero, a log outside its range), else the start values.

## The bundle

`tools/bundle.sh` builds release, draws the icon with `exodus --icon` (an Exodus axis, a
peak and its points), packs it with `iconutil`, writes `Info.plist` (bundle id
`dev.kaleve.exodus`; .opj and .opju as imported types `com.originlab.opj` and
`com.originlab.opju`, role Viewer: saving works, but its close, quit and save panel paths have not been checked in a live window yet) and installs into
`~/Applications` through the fleet's `install-app.sh` from oss-kit.

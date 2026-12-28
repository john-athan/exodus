# Exodus as a Mac app

Everything in the window is drawn through `scene`. Native are the menu bar, the open and save panels,
the alert for a file that cannot be opened, and text input.

## Open a project

Launching without a document shows **Open Project**, **Try Example**, a starting guide and
an appearance switch. The example is embedded in the app and opens on Graph15. Saving it
first requires a destination. Dropping a project or choosing one in the picker opens its
own window. For a walkthrough, see [Follow a figure back to its data](interface.md).

## Menus

The menu bar is data in `crates/platform-mac/src/menu.rs`; AppKit builds it from there and
`exodus --ui` prints it with each item's state into `menus.txt`, since menus cannot be
rendered offscreen. Items that act on a window go to `App::menu_state` and `App::perform`
(`crates/app/src/menus.rs`).

| Item | Key | Does |
|---|---|---|
| Open..., Open Recent | Cmd-O | Open panel for .opj and .opju; the system's recent list |
| Import... | Cmd-I | Open panel for data files (.csv .tsv .txt .dat .tab .xlsx .xlsm .xls), then the import sheet; pictures (.png .jpg .jpeg .tif .tiff) become matrices at once |
| Save | Cmd-S | Writes supported project changes into the file, or explains why nothing was written ([saving.md](saving.md), "In the app") |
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

A split needs 220 pt of width and 160 pt of height per view. A message explains when there is too
little room. Splitting a maximized view shares the visible area between the two views. Double-click
either tab to show the other views again.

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

If the writer cannot store a style or axis change, a message appears over the workspace and
the inspector opens with the reason. Left out because the command does not exist yet: rename, duplicate
and delete of windows, folders and sheets, New Workbook or Graph Here, sort, mask, fill, paste on a
graph, a note's Cut, Paste and Select All ([features.md](features.md)). Rescale All Axes is one undo
step per axis. Scripts: `rclick TARGET`, `ctxmenu`, `choose "Plot As > Scatter"`, `clip TEXT`
(`c1-tree-menus` to `c8-note-menu`, [testing.md](testing.md)).

## Title strip and workspace

The native window buttons live above the sidebar. The toolbar identifies the focused window,
groups Figure, Source and Compare, and offers Undo, Redo, Save and Export as space allows.
Zoom controls sit below the page. Unoccupied title space still drags the window. Double-click
there to apply the System Settings action. `Request::WindowDrag` and
`Request::TitleDoubleClick` handle those presses. Script `t1-title-double-click` checks the
requests separately from the native action.

Press **F6** to focus the workspace controls, even in a worksheet. Tab and Shift-Tab move
between them, Return activates a choice and Esc dismisses it. **F** hides or restores both
panels, **I** toggles the inspector, **D** changes appearance, **W** opens Project Report
and **?** shows the guide. Text fields retain normal typing and editing keys.

The view exposes the current selection and focused action as an accessibility group value.
Its label follows the document name. A full control tree and VoiceOver walkthrough remain
open. Increase Contrast, Reduce Transparency and Reduce Motion affect the workspace.

## Export

Export Graph shows the drawing, fidelity warnings and output controls in a sheet
(`exportview.rs`). "Transparent background" (off by default) leaves out the page behind the
graph in all four formats. Choose the format (PDF, SVG, PNG, TIFF), width
(single column 85 mm, 1.5 column 114 mm, double column 174 mm, or a typed width of 20 to 1000
mm) and, for PNG and TIFF, 300, 600 or 1200 dpi. The height follows the page's aspect. The sheet
says the size in mm and pixels and the size of the smallest text at that width ("Smallest text
6.2 pt"); under 6 pt it warns. Export... asks for the file in the native save panel, named after
the graph's long name, else its short name. The file is the page as laid out, on white unless transparent, light
theme, no window chrome. PDF is written through a CoreGraphics PDF context (text stays text, fonts
embedded), SVG by the scene's own writer, PNG and TIFF through ImageIO with the dpi recorded.
Scripts: `export pdf|svg|png|tiff MM [DPI] [transparent] PATH`, `menu ExportGraph`, `click exp:png|w114|d600|custom|transparent`
(`crates/app/tests/scripts/e1-export-graph.txt`). The [Mac dialog checks](testing.md#mac-window-and-system-dialogs)
exercise the system panel separately from the export writer.

## Import

A PNG, JPEG or TIFF file becomes a matrix without a sheet: the stored samples, colour as three
sheets (`imageimport.rs`, `platform-mac/src/decode.rs`). Data files open the import sheet:

File > Import... and dropping a data file on a project open the import sheet. `importsheet.rs`
draws the paged preview, which scrolls separately from the footer. `importview.rs` applies
the choices using `exodus-import`. The sheet previews the first 2000 rows as they will land and shows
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

Imported workbooks and sheets are pending changes as soon as they appear. They can be saved
when the file has a compatible worksheet and destination. Imported date formats have a
separate refusal because they would reopen as day numbers. Appended numeric and text columns
follow ordinary undo and save rules.

## Documents

Each file has its own window. File > Open, Open Recent, the Finder, the Dock icon and drop
all bring an already open file forward. From a shell, `exodus a.opj b.opju` opens both.

Toolbar Save reviews the destination. Save a Copy keeps the original file and moves the window
to the copy after a successful write. Cmd-S uses the existing direct save path. If some
changes cannot be written, Save Partial Copy creates a separate file and keeps the original
project open with all its edits. See [the saving rules](saving.md#in-the-app).

The close button's dot and the sidebar show unsaved edits. Close and Quit ask each affected
window about its changes. Return saves project edits, Cmd-D discards and Esc cancels. A
question about session-only work defaults to keeping the window open. Unsaved typed text
gets its own choice first. A cancellation or failed save stops a pending quit.

## Text input

While a field has the keyboard (`App::text_field` answers its caret box), keys go through the
system's input methods (`NSTextInputClient` on the view): dead keys, Chinese and Japanese input
methods, the emoji picker. A composition arrives as `Event::Compose` and is drawn at the caret,
underlined, the clause being converted underlined heavily; committed text arrives as
`Event::Text`. Return, Tab, arrows and Escape still arrive as keys. Command and Control keys
never go to the input methods.

## Tooltips

The view registers a native tooltip area with AppKit. `Viewer::tooltip_at` supplies labels
for toolbar buttons, source rows, plot controls, the Link X icon and project and pane names.
A blue dot in Overview indicates a window open in another view. Amber takes precedence when
the graph has a drawing warning. The ring marks a graph created in Exodus. Moving over a
sample in Figure gives a separate in-page readout of its original X and Y values.

`tooltip T` in a script logs what the pointer at T would show. Offscreen runs cannot show the
native tooltip itself.

## Search

Click Search or use Cmd-F (Edit > Find in Project). The filter menu next to Search limits
the visible windows by type or drawing warning. The text search ignores case and diacritics ("uber" finds "über"). A match is a line that holds every word typed, as a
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

Select a plot in the drawing, the legend or the inspector. In a focused figure, miniature
traces and source columns identify the plot. A click on a sampled point opens Source.
Choose **Style** for the palette, width and connection controls. One slider drag creates one
undo step on release. Esc cancels it. Additional style controls cover dash, symbols, hide
and match. Choose **Fit** for models. Short windows let you scroll the detailed editor.
Shift-click more plots and one choice reaches all of them. A control the file writer cannot honour is dimmed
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

The project panel, inspector and Source dock resize the page over 190 ms. Selection highlights
move over 185 ms. Split, close, drop and maximize transitions have their own spring. Zooms, resets, typed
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

## Fit card

The plot inspector's Fit tab. Chips: the built-in models, Custom, and "More..." with further
functions under Origin's names. Below them: weights (none, instrumental, statistical, direct),
the x range, one row per parameter (click a value to start from it, lock it), the statistics
with AIC and BIC, the toggles Bounds, Conf. band and Pred. band, and for a layer with several
plots "Fit all N plots" and "Global fit". In a global fit every parameter has "share". A
prediction band needs an unweighted fit. A fit is saved with the file
([saving.md](saving.md) "Saved fits").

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

`tools/bundle.sh` builds release, creates the shared glass peak icon with
`exodus --icon`, packs it with `iconutil`, writes `Info.plist` (bundle id
`dev.kaleve.exodus`, with .opj and .opju imported as `com.originlab.opj` and
`com.originlab.opju` using the Viewer role) and installs into
`~/Applications` through the fleet's `install-app.sh` from oss-kit.

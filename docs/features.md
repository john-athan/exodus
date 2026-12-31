# Features: what Exodus does, half does, and lacks

One list of every feature, small and large, measured against Origin Pro. The areas follow
Origin's own menus and windows. Statuses:

| Status | Means |
|---|---|
| done | works in the app; "where" names the code, doc or test that proves it |
| partial | some of it works; the note says what is lacking |
| read-only | read from the file and drawn, but cannot be changed in the app |
| missing | not there at all |

Rows in **bold** matter most for the person this is built for: figures for papers, made from
`.opju` projects, where editing a graph and saving it back into the project is the centre.

## How this list is kept

- Every change that adds, extends or refuses a feature updates its row in the same commit:
  status, note, and where it is proven. A new gap seen while using the app becomes a new row.
- Each QA round checks a sample of rows against the app (`exodus --script`, see
  [testing.md](testing.md)) and corrects the ones that drifted.
- "Next" below is re-ranked whenever one of its items is done.

## Next

The 15 missing or partial items worth most, in order. [parity.md](parity.md) argues them.

1. **Open a saved file in Origin**: no file Exodus wrote was ever opened there.
2. **Fonts** other than Arial and Times New Roman, and those of tables, colour scales and 3D graphs.
3. **Point labels written into the file**: they can be made in graphs made in Exodus only.
4. **Transparency of a plot written into the file**: the field is not decoded.
5. Grouped and stacked columns, data points over box charts (box details in progress).
6. **Data filters** stored in files are not read, so a filtered sheet shows all rows.
7. Number display formats in worksheets.
8. Heatmaps and contours made in Exodus are not written into the project file; contour lines of a 3D surface in the file are not drawn.
9. Pie and ternary graphs, 3D bars and scatter.
10. New empty project, revert to saved.
11. Layout pages: move placed graphs, make new pages.
12. **Multi-panel figures**, what is left: templates, panels by group, extracting and rearranging panels, linked layers beyond a second Y axis and shared X.
13. Colour and size from a column, error bands.
14. "Like this graph" and batch plotting.
15. Run the Windows build on Windows.

## Project files (File menu)

| Feature | Status | Note |
|---|---|---|
| Open `.opj` | done | `crates/opj`; 124 of 124 real files byte-identical round trip ([saving.md](saving.md)) |
| Open `.opju` | done | `crates/opj/src/opju_project.rs`; [format/opju.md](format/opju.md) |
| Open single-window files (`.ogg`, `.oggu`, `.ogw`, `.ogwu`, `.ogm`, `.ogmu`) | partial | opened and saved as a project of one window ([format/window-files.md](format/window-files.md)); 80 public samples open and round trip byte for byte (`crates/opj/tests/window_files.rs`); no `.ogm` or `.ogmu` sample found, so matrix window files are untested |
| Open screen, Guide, Try Example | done | Open or drop a local project, or open a private copy of Urbach on Graph15. See the [workspace tour](interface.md), `welcome.rs` and `ui1-linked-source`. |
| **Save into `.opj` / `.opju`** | partial | Save compares and verifies worksheet, supported workbook and graph edits. Unsupported changes are named before writing. See [saving.md](saving.md). |
| **Save graph edits into the file** | partial | Axis and style fields, plots, labels and legends depend on the file. The inspector explains disabled choices. See `x1-plot-style`, `x2-axis-format`, `y1-text-and-legend` and `z1-plot-edit-opju`. |
| Save As (same format) | done | `saveview.rs` preserves the extension and moves the desktop companions. |
| Review and Save a Copy | done | Toolbar Save shows destination, changed state and limits. A full copy switches the document. The original remains intact. See `ui2-figure-style`, `ui5-new-graph-copy` and web checks. |
| Acknowledge browser writes | done | `web/exodus.js` and `saveview.rs` match completed writes to their revision. Cancellation, rejected writes and rejected close keep edits pending. A changed download asks for confirmation. See [web.md](web.md). |
| Save as the other format (`.opj` to `.opju` and back) | missing | refused by design today: no conversion |
| Save a copy without refused changes | done | Save Partial Copy keeps every change in the original window. See `q9-copy-without-count` and `ui6-fit-and-copy`. |
| Refusal sheet that lists what cannot be written and why | done | [saving.md](saving.md) table "Refused" |
| Backup before first desktop overwrite | done | `<file>.exodus-backup`, script `q12-backup-note`. The web app cannot create a sibling backup. |
| Detect external changes before a desktop overwrite | done | [Saving rules](saving.md#in-the-app). A browser handle lacks this desktop check. |
| Ask before closing with unsaved changes | done | Includes newly imported sheets and workbooks, session work and outstanding writes. See `n1-new-workbook-saved`, `ui5-new-graph-copy` and browser tests. |
| Edited indicator | done | The sidebar distinguishes pending edits, session changes and a save in progress. Desktop and web titles follow `App::edited`. |
| Double-click and drag on the title strip like a title bar | partial | does what System Settings says (zoom, minimize, none) and drags the window ([mac-app.md](mac-app.md) "Title strip"); the offscreen script proves the requests (`t1-title-double-click`), not a real window: check by hand |
| Open Recent | done | the system's list ([mac-app.md](mac-app.md)) |
| Open by drop on the window, Finder, Dock | done | [mac-app.md](mac-app.md) "Documents" |
| One window per file; bring an open file forward | done | [mac-app.md](mac-app.md) |
| New empty project | missing | no File > New: Exodus writes a project by copying records of an existing one and ships no start file ([format/tree-edit.md](format/tree-edit.md)) |
| New workbook, matrix, graph, note in a project | partial | New Workbook (Cmd-N) copies a plain worksheet of the file; New Note copies a note of the file; New Folder ([format/tree-edit.md](format/tree-edit.md); scripts `t1-tree-edit`, `t2-tree-notes`). A new graph from columns is written by Save, with its drawn lines and boxes where the file has one of the kind to copy ([format/new-graphs.md](format/new-graphs.md), `y6-draw-on-new-graph`). A new matrix (made or imported) is written by Save where the file holds a matrix to copy (`opj/tests/new_matrices.rs`); refused where the file holds nothing to copy |
| Append another project into this one | missing | Origin File > Append |
| Revert to saved | missing | only Undo back past the save |
| Crash recovery: unsaved edits restored after a crash | done | every run, undo and redo is journalled, fit steps with all their settings (test `fits_survive_a_crash_to_the_same_file`, script `fit-recovery`); the next open of the same bytes asks to Restore, Discard or Keep; desktop only; [recovery.md](recovery.md), `recovery_kill`, `rc1-recovery`, `rc2-recovery-import` |
| Project-level undo after reopen | missing | the history lasts for the session; the journal of [recovery.md](recovery.md) covers only a crash |
| Graphs made in Exodus kept beside the project | done | `<file>.exodus-graphs` ([companion-graphs.md](companion-graphs.md)) |
| **Graphs made in Exodus written into the `.opj` / `.opju`** | partial | Save copies a 2D graph window of the file and sets it from the new graph, verified by reading back ([format/new-graphs.md](format/new-graphs.md)); refused, and kept in the companion file, when the file has no graph, curve or error bar to copy; not checked in Origin |
| Window layout of each folder kept between sessions | done | layout file ([layout-file.md](layout-file.md)) |
| Project properties / description | missing | `Project::description` is read, not shown |
| Print, Page Setup, Print Preview | missing | no print path |
| Windows build | partial | `platform-win`: Direct2D, DirectWrite, Win32 menus and dialogs; built and linted from a Mac, never yet run on Windows hardware; gaps in [windows.md](windows.md) |
| Single-file offline app | done | After building the site, `bun tools/web-single.mjs` creates [a local HTML file](web.md#open-a-single-html-file-offline) with the full web editor and example. The browser check starts it offline. |
| Web build | partial | The shared workspace runs in WebAssembly and Canvas 2D with offline launch. File handles allow direct saves where supported. Other browsers download a copy. See [web.md](web.md) for export, import and session limits. |
| Linux build | missing | `platform-*` per OS planned (ARCHITECTURE.md) |

## Import and export

| Feature | Status | Note |
|---|---|---|
| Import CSV / ASCII / TSV into a workbook | partial | File > Import or drop on desktop. Preview encodings, columns, roles, decimal and header rows across several files. New workbooks and sheets and appended columns can be saved where the file supports them. Imported date formats cannot be preserved. See `i5-import`, `ui4-paged-import` and `n1-new-workbook-saved`. |
| Paste tab-separated values into a sheet | done | [worksheet.md](worksheet.md) "Copy and paste"; script `p4-paste-copy` |
| Import Excel (`.xlsx`) | partial | own zip and SpreadsheetML reader, no dependencies: shared and inline strings, dates by number format, 1900 and 1904 epochs, several sheets; formulas give their cached value and the sheet says so; encrypted and ZIP64 files are refused with a reason |
| Import Excel 97 to 2003 (`.xls`) | partial | own compound file (OLE2) and BIFF8 reader in `crates/import` (`cfb.rs`, `xls.rs`), no dependencies; same result as `.xlsx`, so the import sheet works unchanged: visible worksheets, shared strings (also split over CONTINUE records), cell strings, numbers, RK, booleans, dates by number format (1900 and 1904 epochs), formulas give their cached value and the sheet says so, merged ranges counted; Excel 5 and 95 (BIFF5) read with text taken as Latin-1; found by content (compound file magic), not only by extension; hidden, chart and macro sheets are left out and said; encrypted or password-protected files, BIFF 2 to 4 and web pages named `.xls` are refused with a reason; errors are read as empty cells and counted; no rich text, number formats beyond the date test, or macros |
| Excel workbook windows inside a project | missing | not handled by the reader: such a window is not shown as a workbook |
| Origin column data filters stored in files | missing | where a sheet stores a filter is not known, no corpus file holds one; a filtered column would show and plot all its rows ([format/filter.md](format/filter.md)) |
| Import other formats (`.dat`, instrument, HDF5, NetCDF, MATLAB) | partial | Delimited text in `.dat` files works. Binary instrument formats need separate readers. |
| Import images into a matrix | partial | PNG, JPEG and TIFF through File > Import or a drop, on the Mac: the stored samples (16-bit grey without loss), colour as three sheets, no question asked; palette images, partly transparent ones and builds other than the Mac are refused. Written into the file where it holds a matrix to copy, else kept beside it (`imageimport.rs`, `platform-mac/src/decode.rs`; script `im1-image-panel`) |
| Re-import / data connectors | partial | an imported book, sheet or run of appended columns remembers its file, size, modification time and import settings in the layout file; the window looks at them when Exodus becomes the active app again and after events (never on a clock, so an idle window stays asleep) and, when one changed, shows a bar "<file> changed on disk" with Re-import and Dismiss; also Re-import from and Show Source in the book, tab and sheet tab menus; the same import code writes the new data into the columns the import made (names, designations, formats kept; new columns appended, missing ones left empty with a note, masks past the new rows dropped), one Undo step; a missing file says so; no web (no paths), no folders or Data Connector dialog; script `i6-reimport` |
| Export a book or sheet as CSV / ASCII | done | File > Export Sheet as CSV or TSV (sheet or selection), sheet tab and cell menus, Edit > Copy With Labels, `exodus --csv` for every sheet; [worksheet.md](worksheet.md) "Export"; script `sh1-export-sheet` |
| **Export a graph as PNG from the window** | done | Toolbar Export or Cmd-E shows the page preview, print size, pixel dimensions, smallest text and drawing warnings. PNG defaults to 114 mm at 600 dpi. See `e1-export-graph`, `ui2-figure-style` and the light and dark browser exports. |
| **Export a graph as SVG from the window** | done | same sheet; width and height in mm, text stays text (`crates/plot/src/svg.rs`) |
| **Export a graph as PDF / EPS** | partial | PDF and TIFF through CoreGraphics and ImageIO, fonts embedded; no EPS (skip) |
| Export at a chosen size, DPI, transparent background | partial | journal widths 85, 114, 174 mm or custom, with pixel size and smallest text in pt; a transparent background for PDF, SVG, PNG and TIFF (switch in the sheet, off by default; script `tr5-export-transparent`); TIFF is uncompressed |
| Copy Graph to the pasteboard | done | Edit > Copy Graph (Cmd-Shift-C): PDF and PNG |
| Batch export of every graph | partial | `--svg` / `--png` export every graph of a project from the shell, no UI |
| **Copy a graph as an image (Copy Page)** | done | Copy Graph (menu bar, graph page menu, tree row menu) |
| Paste onto a graph page (text, image) | missing | no paste target on a graph; the page menu has none |
| Right-click menus of the graph: page, plot, axis, text, legend | done | `ctxmenu.rs`; scripts `c4-graph-menus`, `c5-text-legend-menus`, `c7-origin-toggle-menu`. Delete Plot is Hide Plot (the same step); no menu item for a note's Cut, Paste and Select All: notes are not editable or selectable |
| Copy a graph as an object to paste into Word or PowerPoint | missing | |
| Export a matrix as image or data | missing | |

## Edit menu, undo, clipboard

| Feature | Status | Note |
|---|---|---|
| Undo / Redo with named steps | done | `edit.rs` `History`; menu shows "Undo X range of 2 linked graphs" |
| Undo of graph, sheet and fit steps on one stack | done | `edit.rs` `Command` (sheet, graph, fit parts) |
| Undo highlight of what changed | done | 400 ms tint ([motion.md](motion.md)) |
| Cut / Copy / Paste in text fields | done | `menus.rs` |
| Cut / Copy / Paste of worksheet cells, rows, columns | done | [worksheet.md](worksheet.md) |
| Copy with full precision, no locale | done | [worksheet.md](worksheet.md) |
| Select All in a worksheet | done | `menus.rs` `Action::SelectAll` |
| Select All objects in a graph | missing | Cmd-A is disabled in a graph |
| Delete key on a selected graph object | done | Backspace or Delete removes the selected text, legend or drawn object (`objects.rs` `object_key`) and the selected plot |
| Duplicate a window | partial | Edit > Duplicate (Cmd-D) for workbooks and graphs ([format/tree-edit.md](format/tree-edit.md); scripts `t1-tree-edit`, `t4-graph-undo-duplicate`). A graph copy holds what Exodus reads of it; refused when the reader warns about it. Matrices and notes: no |
| Paste data onto a graph as a new plot | missing | |
| Paste an image into a graph | missing | |
| Find in project | partial | Cmd-F or Search covers folder, window, sheet and column names, units, comments, cells as shown, notes, graph titles, legends, texts, plot names; live filtered tree, counts, results list; matrix values and report-link cells are not searched; the index stops at 64 MB of cell text ([mac-app.md](mac-app.md) "Search"; `s1-project-search`) |
| Find in sheet, Replace | done | Edit menu, a bar over the sheet (`sheetfind.rs`, script `sh3-find-replace`) |
| Replace in sheet | done | one undo step for Replace All (`sheetfind.rs`, script `sh3-find-replace`) |
| Go to row | done | Edit > Go to Row (Cmd-L); [worksheet.md](worksheet.md) |

## View and window management

| Feature | Status | Note |
|---|---|---|
| Panes: split right / below (Cmd-\\, Shift-Cmd-\\) | done | `split.rs`; [mac-app.md](mac-app.md) |
| Tabs per pane, drag tabs between panes | done | `split.rs`, `view.rs` `Drag::Tab` |
| Maximize a pane by double-clicking its tab | done | [folders.md](folders.md) |
| Least pane size refused with a reason | done | script `i2-i3-splits` |
| Move focus between panes (Cmd-Opt-arrows, Tab, Ctrl-Tab) | done | `view.rs` `key` |
| Close tab (Cmd-W), close window | done | `menus.rs` |
| Folders as workspaces | done | [folders.md](folders.md) |
| First arrangement from Origin's window placement | done | `folders.rs` `arrange` |
| Desktop view: windows float where Origin left them, in its stacking order, the front one in focus; default | done | `desk.rs`, `deskview.rs`, [folders.md](folders.md) "Desktop and grid"; script `dk1-desktop` |
| One button (or V) between desktop and grid, an arrangement kept for each | done | `Viewer::switch_view`; script `dk1-desktop` |
| Move, resize, snap, raise, minimize to a shelf, fill the area and cycle windows on the desktop | done | script `dk1-desktop` |
| Desktop remembered with the project | done | layout file version 6 ([layout-file.md](layout-file.md)); script `dk2-desktop-remembered`; a window that fills the area is not remembered |
| Write moved windows back into the Origin file | missing | Origin's own window positions stay as they were |
| Overview of open views in a folder as a grid | done | Scroll through real panes, focus one and return to the same folder and selection. Automatic grids reflow when the window changes size. Manual splits keep their proportions. See `ui3-workspace-sizes` and [folders.md](folders.md). |
| Show or hide inspector | done | Toolbar, I or Cmd-Opt-I. On narrow screens the inspector opens over the page. Detailed editors scroll independently. |
| Resize the project tree by hand | missing | The responsive sidebar switches to a drawer when space runs out. |
| Hide the project tree | done | Project button. F hides and restores both panels in a focused workspace. |
| Resize the inspector | missing | |
| Full screen | partial | the system's green button only |
| Light and dark appearance | done | System setting, D or the appearance control. `theme.rs` changes the workspace around the original page. |
| Increased contrast and reduced transparency | done | Platform preferences feed `DisplayOptions` on Mac, Windows and supporting browsers. `theme.rs` tests contrast. The script commands `contrast` and `opaque` exercise both modes. |
| Reduce Motion respected | done | [motion.md](motion.md) |
| Sheets, context menus, warnings, search results, status message and inspector tabs fade instead of snapping | done | 100 to 180 ms, Reduce Motion gives a dissolve without slide ([mac-app.md](mac-app.md) "Motion"); script `m2-motion-overlays`; open: Origin preview toggle, tree folder rows, native tooltips |
| Zoom a graph page: Fit Page, Zoom In / Out, pinch, Cmd-scroll | done | `menus.rs`, `interact.rs` |
| Zoom percentage shown | done | The floating zoom control shows Fit or the current percentage. Choose it or press 0 to refit. |
| Type a zoom percentage | missing | the percentage is a label only |
| Zoom to 100 % (actual size) | missing | |
| Graph page fitted to its pane by default (contain, 8 pt margin, centred, follows resizes); no inner scroll or pan at the fit | done | `Placement::fit`, `view.rs` `placement`; scripts `f1-fit-pane-and-folder-switch`, `f2-fit-touches-pane` (`fitcheck` measures page against pane in grids, a single pane and after resizes; an installed build older than aff66e3 draws margin 28 and keeps zooms) |
| Pan a page | done | only after zooming in past the fit; at the fit scroll moves the folder grid (or nothing when it fits); zooming back to the fit or Cmd-0 centres it |
| Status and error messages | done | `toolbar.rs` draws a dismissible message over the workspace and retains persistent notes. |
| Dismiss a status note | done | Close control in the message, `Tool::Dismiss`. |
| Project Report | done | Warnings (what Exodus leaves out or approximates) come first and are what the counts and badges count. Notes about the file itself follow: legends that list deleted or hidden plots, text among numbers, values a log axis cannot show (`Severity` in `exodus-model`, script `u7-file-notes`). Format internals are listed only by `--svg` and `--png` on the command line. Open the sidebar report or press W for grouped issues. Open a drawing report from a figure warning or Compare. See `projectreport.rs` and `ui2-figure-style`. |
| Warnings that link to a window | done | `u6-warning-click` tests opening the correct folder and window. Ambiguous names have no arbitrary target. |
| Warnings: copy or filter | partial | an analysis report that says its input had a data filter is warned; nothing else shows a filter ([format/filter.md](format/filter.md)) |
| Window menu lists the open files | done | system Window menu |
| Keyboard shortcut list and help | done | Open Guide on launch, in the sidebar or with **?**. See [keyboard reference](interface.md#move-around-a-project). |
| Keyboard and accessibility support | partial | F6 and Tab focus workspace controls. The Mac window and browser expose textual selection summaries. Individual drawn controls lack a full accessibility tree. See `navigation.rs`, `accessibility.rs` and web checks. |
| Scroll the grid of panes: over graphs shown whole, chrome and sheets at their end, by its bar, Option-Page Up/Down; focus kept in view | done | `gridscroll.rs`, [folders.md](folders.md) "Scrolling a folder of many windows"; script `g1-folder-grid-scrolls` |

## Tooltips and discoverability

| Feature | Status | Note |
|---|---|---|
| **Hover tooltips on controls** | partial | `Viewer::tooltip_at` covers toolbar actions, plot and source controls, many disabled choices and project rows. Some advanced editors still use short labels. |
| **"Link X" in a graph pane header** | done | the link icon alone, accent tint when on, tooltip names what it does and its state (`draw.rs` badge, `view.rs` `tooltip_at`, `layoutfile.rs` `link-x`); script `u3-link-x-and-tree-dot-tips` |
| Designation chips X, Y, Z, xEr, yEr, L, N | partial | work; "L" (Label) and "N" (Disregard) are not explained |
| Sidebar markers | done | A blue dot in Overview marks a window open in another view. Amber takes precedence when a graph has a drawing issue. A ring marks a companion graph. See `sidebar.rs` and `u3-link-x-and-tree-dot-tips`. |
| Scale segment (Linear, Log10, Ln) | partial | rarer scales (Probability, Reciprocal, Log2) appear only when the axis already has one |
| Fit chips | done | hover shows each model's name and formula (`fitview.rs`); script `fit-saved` |
| Weights segment ("1/σ²: no yEr column") | done | says why it is disabled |
| Truncated project names | done | `sidebar.rs` builds the full name and folder path for the native and web tooltip. |
| Truncated pane tab titles | done | `Viewer::tooltip_at` exposes the full window name on hover. |
| Truncated cell text | partial | statistics have every digit on hover; grid cells do not |
| Inspector hints ("Click a value to change it ...") | done | `draw.rs` `inspect_axis` |
| Menu items explain why they are disabled | missing | e.g. Plot is grey with no reason |

## Project Explorer (tree)

| Feature | Status | Note |
|---|---|---|
| Tree of folders and windows | done | Graph thumbnails, type icons, names, descriptions and warning markers. A bounded cache draws small pages even for older projects without saved previews. Large unsupported rows can fall back to a graph icon. See `sidebar.rs`. |
| Project tree on open | done | The folder Origin had open is shown (`current_folder`). The active branch opens to the selected window. Other folders stay collapsed until requested. See `t2-folders-collapsed-on-open`. |
| Window long name beside its short name | done | tree row label |
| Windows of one name told apart (`Book1 #2`) | done | script `v1-names-alike` |
| Fold folders | done | disclosure triangle |
| Open in this pane, Cmd-click new tab, drag into a pane | done | `view.rs` `Drag::Tree` |
| Clicking a window of another folder switches the view to that folder (a root window is shown alone) | done | `view.rs` `open_row`; script `f1-fit-pane-and-folder-switch` |
| Graph made in Exodus marked | done | ring, tooltip ([companion-graphs.md](companion-graphs.md)) |
| **Rename a window or folder** | partial | long name, folder name, and short name in place in the tree (Return, double click or menu). A short name the file uses inside formulas, links or stored analyses is refused ([format/tree-edit.md](format/tree-edit.md); `t1-tree-edit`) |
| **Delete a window or folder** | partial | Backspace or menu, with Undo. When graphs plot it, "Delete with N graphs" as one step; refused with the reason when something else refers to it; only empty folders ([format/tree-edit.md](format/tree-edit.md); `t1-tree-edit`, `t2-tree-notes`) |
| New folder | done | File > New Folder (`t2-tree-notes`) |
| Move windows between folders (drag) | done | drag onto a folder or "Move to" (`t1-tree-edit`, `t2-tree-notes`); empty folders move in the writer, not yet by drag in the app |
| Reorder windows | missing | |
| Duplicate a window | partial | see "Duplicate a window" above |
| Search and filter the tree | done | Search with Cmd-F or Ctrl-F. The filter lists graphs, books and matrices, notes and reports, and graphs with warnings. See `searchview.rs`, `studio.rs` and `s1-project-search`. |
| Sort the tree (name, kind, date) | done | view only, from the tree's menu (`treeedit.rs`, `t3-tree-sheets`) |
| Show hidden windows / hide a window | partial | hidden windows are listed in the tree only; no hide or show command |
| Window properties (created, modified, size, comments) | read-only | in the inspector for the selected window |
| Right-click menu in the tree | done | Open, Open in New Tab, Open in Split Right / Below, Show in Folder, Export Graph, Copy Graph, Rename, Change Short Name, Duplicate, Move to, Delete, Sort; folders: Open, Expand / Collapse All Below (`ctxmenu.rs`, scripts `c1-tree-menus`, `t1-tree-edit`) |
| Keyboard navigation of the tree | done | Focus the project list with F6 or Tab. Arrows move through visible entries. Return opens a window. See `navigation.rs`. |

## Worksheet (Worksheet and Column menus)

| Feature | Status | Note |
|---|---|---|
| Every worksheet tab | done | `sheettabs.rs` pages a long strip and offers a sheet list. Switching sheets resets the viewport. See `ui1-linked-source`, `q4-sheet-tabs` and `u1-sheet-tabs-and-headers`. |
| Type into cells, number rules, missing value | done | [worksheet.md](worksheet.md) "Typing into a cell" |
| Text in a numeric column needs a second Return | done | [worksheet.md](worksheet.md) |
| Dates: show, type, paste, copy | done | `dates.rs`; scripts `a4-date-cells`, `a5-date-display` |
| Cell formulas and links: read, recomputed | done | `links.rs`; scripts `a3-*` |
| Report links (`cell://[Book]FitLinear1!Parameters.X.Value+Error`, `.row_label`, `C1.<stat>`) show the value from the report tree stored in the file; unresolved ones a short muted form; a shown one is no warning, a deleted report a note | done | `crates/opj/src/report.rs`, `sheetview.rs` `report_link`; [worksheet.md](worksheet.md) "Report links"; scripts `a6-report-links`, test `report_links`. Missing: the older binary report form, embedded graph cells, values held by `DataID`, t-test reports (10 328 of 181 490 links) |
| Cell formulas and links: edit | missing | refused at edit time: the file also lists these cells in a `_Storage_Cell_Ref_Data_` node whose rules are not established, and Origin is not here to check a change |
| Insert / delete rows and columns | done | context menu ([worksheet.md](worksheet.md) "Structure") |
| Right-click menus of the worksheet: cell, column header, row number | done | Cut, Copy, Paste (the menu bar's code), Clear, Plot, Plot As (Line, Scatter, Line + Symbol, Column in one go), Set As, Statistics and Properties; scripts `c2-worksheet-menus` |
| Right-click menu of a sheet tab | done | Select All Cells, Copy Sheet, Export, Insert, Rename, Duplicate and Delete Sheet; a book of one sheet has the menu on the sheet name above the grid (`c3-sheet-tab-menu`, `t3-tree-sheets`). Insert Sheet (also Data > Insert Sheet) adds an empty X and Y sheet at the end, saved; refused where the file cannot take a new sheet (`fw3-insert-sheet`, `fw4-insert-sheet-recovery`) |
| Sort a column or a range from its menu | done | sheet by columns, column alone, selected rows; refused where rows are named by number (`sheetsort.rs`, script `sh2-sort`) |
| Mask and unmask cells from the menu | done | cell, row, header and Data menus; saved (scripts `sh4-mask`, `sh5-mask-point`) |
| Fill a range with a series or a value from the menu | partial | Fill Down and Fill Series (step from the first two cells); no typed start and step (script `sh7-fill`) |
| Set designation | done | context menu, inspector |
| Long name, units, comments | done | inspector |
| Column parameter rows (user-defined, sparklines) | missing | `B[D2]` rows are not in the model |
| Sparklines in headers | missing | |
| Set Column Values (formula) | done | `formula.rs`, `valuesview.rs` |
| Set Column Values kept in the file (F(x)) | done | read, shown in the inspector, written by Save; refused in files with a search index, sheets made in the same session and files with no formula to copy the layout from ([format](format/column-formula.md)); `tests/column_formula.rs`, script `r1-column-formula` |
| Column formulas recalculate | partial | formulas set here, and file formulas that give exactly the stored values (1 644 of 4 646 corpus columns, 2026-12-27), recalculate in the same undo step; not: Before Formula Scripts, cells of other sheets, parameter rows, columns that read themselves; a recalculate mode of the file is not identified |
| Column statistics in the inspector | done | `stats.rs`, the numbers of `exodus_stats::describe` |
| Selection by click, drag, header, row number, keys | done | [worksheet.md](worksheet.md) "Selection" |
| Selected rows mark their points in graphs | done | `selection.rs` |
| Add a sheet | done | Insert Sheet in the sheet tab menu or Data menu; saved, refused where the file cannot take a new sheet (`fw3-insert-sheet`) |
| Rename a sheet | partial | refused where the file names the sheet inside formulas or stored analyses, which is common ([format/tree-edit.md](format/tree-edit.md); `t3-tree-sheets`) |
| Delete / move / duplicate a sheet | partial | Delete Sheet and Duplicate Sheet in the sheet tab menu, saved, refused with the reason ([format/tree-edit.md](format/tree-edit.md); `t3-tree-sheets`); sheets cannot be moved |
| Rename a column (short name) | partial | double click its header or Rename Column in its menu; 1 to 11 letters and digits, unique in the sheet; one undo step; the curves of graphs follow. Refused, with the reason, where a formula, saved fit, import link or stored text names the column, which is common ([format/tree-edit.md](format/tree-edit.md) "Column short name"; `cn1-column-rename`, corpus test `graphs_draw_the_same_after_a_column_rename_over_the_corpus`). Not opened in Origin |
| Move a column (drag, Move Left / Right) | done | header menu, "Move Column" first, left, right, last; no drag; refused where something names a column by its place (`write/colorder.rs`, script `sh14-move-columns`) |
| Swap columns | missing | |
| Resize column width | done | the file's width is shown (scaled by the display scaling it was saved at); drag a header's right edge, double click it to fit the content; one undo step, saved and journalled; date columns stay wide enough for their dates (`cw1-column-width`, `cw2-column-width-opj`, `column_width` over the corpus; [format/opju.md](format/opju.md) "Column width"). Not opened in Origin |
| Column display format (decimals, scientific, engineering) | missing | cells show seven significant digits |
| Column data type (Text & Numeric, Numeric, Text, Date, Time) | partial | Numeric becomes Text & Numeric on intent; no explicit choice |
| Sort column / sort worksheet | done | Data menu and header menu; 1 000 000 rows in about 0.15 s |
| Find and replace in a sheet | done | Edit menu, a bar over the sheet, one undo step for Replace All (`sheetfind.rs`, script `sh3-find-replace`) |
| Fill with row numbers, uniform or normal random numbers | missing | doable through Set Column Values `i` only |
| Transpose a sheet | partial | into a new book, up to 1 000 rows; refused where the file cannot hold the book (`sheetreshape.rs`, scripts `sh11`, `sh12`) |
| Reduce rows (every nth, mean of n) | partial | n = 2, 5, 10 or 100, into new columns with a comment (script `sh11-reduce-transpose`) |
| Move columns | done | header menu; refused where something names a column by its place (`write/colorder.rs`, script `sh14-move-columns`) |
| Normalize, unstack, stack, split | missing | |
| Mask cells | done | read from `.opj` and `.opju`, set and cleared in the window, saved ([format/mask.md](format/mask.md)); refused for a mask of unknown form and for new sheets |
| Hide columns | partial | the file's hidden columns have no width, the sheet caption counts them, the header menu shows and hides them on request, the cursor steps over them and Clear, Paste and Delete Column refuse to reach into one that is not shown; the mark is saved as it was (`hc1-hidden-columns`, [format/opju.md](format/opju.md) "Hidden columns"). Hiding or unhiding a column in the file is not offered |
| Freeze panes | missing | |
| Worksheet query, filter rows | missing | |
| Matrix: show its values | done | a picture with row and column positions and a value scale, grey or colour (`imageview.rs`), or the grid of numbers (`table.rs`, not editable). The pixels of an image matrix are drawn from the file ([format/matrix-images.md](format/matrix-images.md)); script `im1-image-panel` |
| Matrix: edit cells, set values, dimensions, XY mapping | missing | only the pixel size of a matrix made in Exodus can be typed |
| Matrix: convert to worksheet and back | missing | |
| Matrix with values not decoded | partial | left empty with a warning (`17879999__TiO2 DHQ 457nm_final.opj`) |
| Fit curve books from a fit | done | one workbook per fit, sheets Parameters, Curve, Residuals (`fitsave.rs`), also for a graph made here, in the same Save; a removed fit takes its workbook out of the file at the next Save (Undo brings it back), unless something uses it or the writer cannot, and Save says why; scripts `fit-saved`, `fit-new-graph`, `ui6-fit-and-copy`, `fw1-removed-fit`, `fw2-removed-fit-kept` |

## Plotting (Plot menu)

| Feature | Status | Note |
|---|---|---|
| Plot strip from selected columns: Line, Scatter, Line + Symbol, Column, Bar, Box | done | `plotstrip.rs`, `newgraph.rs` ([companion-graphs.md](companion-graphs.md)) |
| Origin's default template values (page, frame, colours, symbols) | done | measured over the corpus ([companion-graphs.md](companion-graphs.md) "Defaults") |
| Error bars from yEr / xEr | done | `newgraph.rs`, plot crate |
| A plot's columns: X, Y, y error | done | inspector Style tab, "Columns": the column before or after in the sheet; saved through `set_plot_data` (`y9-plot-columns`); refused with x error bars and fits; error bars cannot be added or removed |
| Draw order of plots | partial | "Backward", "Forward"; saved through `move_plot`, refused where the two curves keep different records of their own, grouped plots, styled points, colour scales |
| Transparency of drawn lines, box fills and text backgrounds | done | one slider in the object inspector, one undo step per drag, header 0x6F written and read back ([format/graph-objects.md](format/graph-objects.md); script `tr1-transparency-objects`) |
| Transparency of a plot's line, symbols and fill | partial | a slider per part in the plot's Style panel, drawn on screen and in exports; only for graphs made in Exodus, which then stay beside the file, because Origin's field is not decoded; refused for plots of the file (scripts `tr2-transparency-plots`, `tr3-transparency-columns`) |
| Error bar style: colour, width, cap | done | drawn as the error curve stores them; inspector Style tab; saved through `set_plot_error_bars` (x and y bars together) |
| Text X as categories | done | [companion-graphs.md](companion-graphs.md) |
| Sampling interval as x in analysis (fits, peaks, signal tools, traces, new plots) | done | the same x as the drawing; results over a sampled column get an x column; a saved copy of a column keeps the interval |
| Positions of hidden box charts | done | a hidden box keeps its place and name on the category axis (`22106814` Graph9 and Graph16, `17948755` Graph3); showing one in the app before saving counts it twice until reload |
| Box chart of a single value drawn as a column | missing | `22106814` Graph9 and Graph16; said in a warning |
| Missing-value colour of colour maps | missing | cells without a value, or outside levels without a read colour (said in a warning), are left blank; the `20121878` preview, older than its data, paints empty columns dark blue |
| Contour drawn as lines only, with level labels | done | `23399263`; [format/plots.md](format/plots.md) |
| Lines and labels on a filled contour | done | `22685540` 210-3, Sample212: each level its own line and label, "major levels only" included; one label a line where Origin repeats them; [format/plots.md](format/plots.md) |
| Concave boundary of an XYZ contour | missing | `22685540` Sample212: Origin's preview is L-shaped, Exodus fills the hull and warns that part of it holds no points |
| **Change the plot type of an existing plot** | done | inspector Style tab, "Plot type": line, scatter, line + symbol, column, bar, area, step (several plots at once, one undo step); saved through `set_plot_kind` and `set_plot_connect`; the style follows `restyle_for_kind`. The fill of columns, bars and boxes is its own choice (Color, "Fill") |
| Plot into an existing graph / layer | partial | drag a column header onto a graph pane (below); the plot strip always makes a new graph |
| Plot each Y in its own layer / stacked panels | partial | plot strip "Panels...": one panel per column in rows and columns, gap, shared X, letters (a), (b), journal widths, live preview; text shrinks with the panels unless Keep text size is on, room between panels follows their texts (`figfit.rs`) (`panels.rs`, `panelview.rs`; script `l4-panels`). Not Origin's templates |
| Plot templates: save and apply "like this graph" | missing | [companion-graphs.md](companion-graphs.md) "Not yet" |
| Plot setup dialog (pick X, Y, error columns by hand) | missing | the strip takes the selection's designations |
| Line | done | read, drawn, made |
| Scatter | done | read, drawn, made |
| Line + Symbol | done | read, drawn, made |
| Column / Bar | done | read, drawn, made |
| Stacked column | partial | read, drawn, written in new graphs, turned into another type (not back into a stack); curve type 213, or 203 with the stack bit (`crates/opj/src/graph_area.rs` `stacked`); positive values stack up and negative ones down, each from zero (`layout.rs` `stack_and_place`, test `stacked_columns_stack_positive_up_and_negative_down`) |
| Area / stacked area | read-only | curve types 204, 214 |
| Vertical drop lines | partial | read, drawn and kept in saved graphs; no control in the inspector, horizontal ones not read |
| 100 % stacked column | read-only | percent bit of the curve header (`layout/percent.rs`, test `area_fill_bands_and_percent_stacks`, [format/plots.md](format/plots.md) "Stacked columns") |
| Floating column, grouped bar | missing | |
| Column gap and overlap | partial | the group's width is read, drawn and written ([format/plots.md](format/plots.md) "Stacked columns"); no control in the inspector, subset gap and overlap not read |
| Box chart | partial | box, box with mean and SD whiskers, values only, mean symbols, mean columns and mean with standard error as the file says, the mean mark, lines joining means, percentiles by the stored rule (default or weighted average right) ([format/plots.md](format/plots.md) "Box charts"). Missing: whether values are drawn over a box, the SD coefficient, the sideways spread |
| Colours and sizes of single points from the file | partial | series colours of grouped mean symbols, columns coloured from a list, symbol size and colour from a column ([format/plots.md](format/plots.md) "Size and colour from a column"). Missing: pattern lines of unfilled columns, gradients |
| Histogram, distribution, probability plot | partial | histogram (bins as columns, optionally a kernel density curve) and Q-Q plot are made from Describe; Origin's own histogram graphs are not read, no other fitted distribution curve; scripts `st3-analysis-graphs`, `qc2-brackets` ([statistics.md](statistics.md) "In the app") |
| Violin, half box, raincloud | missing | a violin of the file is drawn as a box ([format/plots.md](format/plots.md) "Box charts") |
| Pie, doughnut | missing | warned "not decoded" |
| Heatmap / image plot of a matrix | partial | curve types 220 and 226 as `ColorMap`; New graph > Heatmap makes one of a matrix, kept in the companion file; of a heatmap of the file the colours change and are saved, its levels and way of drawing do not; script `hm2-heatmap-matrix-and-file` |
| Heatmap of worksheet cells | read-only | curve type 105 over a virtual matrix (`CellGrid`), follows edits of the cells; values printed in the cells are warned, not drawn |
| Contour of a matrix | partial | a graph made here draws cells, filled levels, contour lines or both, with values on the lines; a contour graph of the file is drawn with its bands, lines and labels |
| Contour from XYZ columns | partial | New graph > Heatmap from three columns: a grid as it stands, else linear interpolation in a Delaunay triangulation (named in the graph); kept in the companion file, not written into the Origin file; curve type 243 of a file is warned; script `hm1-heatmap-xyz`; [heatmaps.md](heatmaps.md). Read from a file: filled, with its levels and colours, out to the hull of the points; contour lines and level labels too; a set boundary is not read |
| Colour scale | read-only | `ColorScale` read and drawn: side, direction, title, labelled levels, number format; the bar's thickness is not read |
| 3D surface | partial | colour-mapped surfaces from XYZ columns are read and drawn as vectors in Origin's view ([format/graph3d.md](format/graph3d.md)); 10 corpus graphs; drag turns the view (not saved), double click goes back (script `g1-3d-surface`); no contour or mesh lines, lighting or wall settings; no matrix surface in the corpus |
| 3D scatter, 3D bars | missing | warned; Origin's preview is shown (6 corpus graphs) |
| 3D waterfall | partial | drawn flat with a warning (3 corpus graphs) |
| Polar | read-only | `Polar` in the model; rings and spokes as the axes' grid lines are stored (major and minor, colour, width, dash), the radius axis left of a full circle where its offset puts it, else labels along a spoke. Missing: the small hole at the centre of `19114867__PL` PL_polAC; script `pl1-polar-grid` |
| Ternary | missing | warned "ternary graph; not decoded" |
| Smith chart | missing | |
| Waterfall, per-plot offsets | partial | `Plot::x_offset`, `y_offset` and `y_factor` read and drawn (`docs/format/plots.md`); no waterfall plot type, no x factor, and the writer cannot give an added plot a factor |
| Vector XYAM / XYXY | missing | warned (`21872405` Graph2) |
| Statistical charts (QQ, Pareto, scatter matrix) | partial | Q-Q plot made from Describe, groups with significance brackets from Compare, control charts from Quality; no Pareto, no scatter matrix ([statistics.md](statistics.md) "In the app") |
| Significance brackets on a graph of groups | done | Compare, "Graph of the groups": ticked pairs, stars or p values, as a new graph or put on a box chart or groups graph that is there (`fw5-brackets-on-graph`, `fw6-brackets-on-saved-graph`, `fw7-brackets-recovery`); saved into the file with the group names as tick-indexed labels, checked by reading back, not in Origin; script `qc2-brackets`, `new_graphs` |
| Function plot (`y = f(x)`) | read-only | `FunctionCurve`: formula computed and drawn; cannot be made or edited |
| Hidden plots (Show unticked) | done | read, kept, listed in the graph inspector and shown again by its Show toggle |
| Multi-panel / multi-layer graph from a template | missing | |
| Plot a selected row range only | partial | `Plot::rows` read; strip takes whole columns |

## Graph: plots and layers

| Feature | Status | Note |
|---|---|---|
| Multi-layer graphs | partial | second Y axis (plot menu, or "Second Y axis" in the plot strip), panels, inset; layers are linked and Save writes them (`add_layer`, `delete_layer`; scripts `l1-double-y`, `l2-double-y-new`, `l3-inset`) |
| Two Y axes in one layer (Origin 2023) | partial | read and drawn from `.opju`; kept on Save while the left axis is edited; the right axis is not editable and a click on it says so; its plots cannot be hidden or removed; not written into a new graph, right scale type not read |
| Exchange X-Y axes of a layer | partial | read and drawn; clicking, dragging, zooming and the axis panel use the turned axes. Data shapes, brackets and the process and peak overlays are refused with a message |
| Trellis plot (panel columns) | missing | recognised in `.opju` and warned; panels lie on top of each other |
| Select a plot | done | Curve, legend or inspector list with miniature traces, layer and column identity. `trace.rs` links points by actual sample placement. |
| **Plot style: colour** | done | inspector Style tab: Origin's 12 default colours, the colours the graph uses, a hex field; line and symbol colour apart for line + symbol plots; one undo step, saved through `set_plot_color` (`plotstyleview.rs`, `plotstyle.rs`; script `x1-plot-style`) |
| Line connection types: straight, spline, B-spline, Bezier, steps, segments, Akima | read-only | read and drawn from the file (`model::Connect`, `crates/plot/src/layout.rs` `connect_run`); no way to choose one in the inspector |
| **Plot style, line width and connection** | done | A width drag previews the change and records one undo step on release. Interrupted drags restore the starting width. The advanced style editor has typed width, dash and symbol controls. See `ui2-figure-style`, `x1-plot-style` and `z1-plot-edit-opju`. |
| **Plot style: symbol shape, size, fill, edge** | partial | 16 shapes drawn, size stepper, Filled and Hollow (saved through `set_plot_hollow`; the inside and edge go back to automatic); edge width in whole percents of half the symbol size through `set_plot_symbol_edge` |
| Plot style: several plots at once, match | done | Shift-click plots (page or inspector rows), one choice reaches all; "Match others" copies style fields from the selected plot; what the file cannot hold is named, not dropped |
| Plot: delete (Delete key) | done | the plot leaves the window; Save deletes its curve (`delete_plot`, legend lines and numbers follow) or hides it; refused with error bars, colour scale, a layer's only plot |
| Plot: hide | done | "Hide plot" saved through `hide_plot`; refused (control off with the reason) for a layer's only plot, function plots, layers with styled points or a colour scale, graphs with fits; error bars, the first plot and legends naming plots are allowed |
| Plot style: area fill, hatch | read-only | area fill under and between curves and error bands are read, drawn, kept through edits and exports ([format/plots.md](format/plots.md) "Area fill and bands"); fine hatch on white columns is drawn in its colour; no control to change them |
| Per-point colours (`PointStyle`) | read-only | |
| Colour increment / plot group | missing | |
| **Delete a plot from a graph** | partial | Backspace, Delete or Hide Plot takes the selected plot off the page; Save hides it in the file, and deletes its record only where it cannot be hidden (`hide_plot`, `delete_plot`) |
| **Add a plot through Layer Contents** | missing | no dialog; dragging a column is the one way (next rows) |
| Reorder plots | partial | "Backward" and "Forward"; see "Draw order of plots" |
| Show / hide a plot | done | the graph inspector lists the layer's hidden plots with a Show toggle (undoable); Hide puts a plot into the list; Save shows or hides it in the file (`show_plot`, `hide_plot`); a type change of a plot that is then hidden is not written with it |
| **Add a plot by dragging a worksheet column onto a graph** | partial | drag a column header onto a graph pane: a plot of the layer's prevailing type in the next unused palette colour, x = the sheet's X column; one undo step; saved through `add_plot`. several added plots in one layer save (`plot_edit.rs`, three per layer), with a vertical offset |
| Change a plot's data columns | done | X, Y and y error step through the columns of the sheet; see "A plot's columns: X, Y, y error" |
| Move and resize a layer | done | Alt-click or Graph > Layer and Page selects it; drag, corner handles or typed millimetres; its objects follow; saved (`layerframe.rs`, `graph_figure` 84 written, 0 wrong; `y3-finish-figure`). Refused for a layer with grouped objects |
| Add / remove a layer | partial | adding by second Y axis or inset; Delete Layer in the layer inspector and graph menu (of a graph in the file only the last layer); no empty layer by hand |
| Layer frame size and position | done | see above |
| Page size, journal widths 85, 114, 174 mm | partial | layers scale with the page, texts keep their point size, so a large cut can crowd or clip titles. Saved; a graph with page-attached objects may be refused at Save (not covered by a test) |
| Draw lines, arrows, rectangles, ellipses (L, A, R, O) | partial | drawn by a drag, Shift constrains; saved where the layer in the file already holds an object of any kind, else the tool says so when picked (`shapes.rs`, `y4-draw-shapes`) |
| Select, move, resize, delete and restyle drawn objects | done | colour (Origin's palette), width, dash, fill, arrow heads; Shift-click edits several; saved (`finish.rs`, `figsave.rs`; `graph_figure`) |
| Snap dragged objects and frames to edges and centres | done | with a guide line; dragged texts snap too where their box is known (`shapes.rs`) |
| Insets (small layers) | done | "Add Inset" (graph menu or layer inspector): a linked layer in the corner with the most room, X range from a box dragged over points or where the curves change most, moved and resized by its frame; saved into the file |
| Merge graphs, extract layers | partial | right-click graphs in the sidebar, "Choose for Combining", then "Combine into One Figure": a new graph, the originals stay. No extract |
| Linked layers (Origin's layer linking) | partial | read and written: parent layer and 1:1 X link; an X range typed on one layer follows on the others. Other link kinds are read as unlinked |
| **Link X ranges across graphs** | done | `layoutfile.rs` `link-x`; undo as one step |
| Selected plot highlight | done | `draw.rs` wash along the line |
| Select points by click, drag box, Shift / Cmd | done | `selection.rs`, `bandzoom.rs` |
| Read a plotted measurement | done | Hover a sampled point to see its trace, row and source values. Click it for Source. See `probe.rs` and the placement tests in `figure.rs`. |
| **Source beside a figure** | done | `sourcedock.rs` keeps the X and Y roles visible with their source row. The inspector separates stored values and display offsets. Move through rows, open the workbook to edit and return. Ambiguous references have a reason. See `ui1-linked-source` and `trace.rs`. |
| Point labels | partial | the file's own are drawn: labels linked to points, the value labels of columns, bars and box chart means, and a plot's label column, with size, colour, offset, rotation, font and decimals; not other number formats, column display digits, leader lines or values on scatter and line plots (warned) ([format/plots.md](format/plots.md) "Labels"). Made in Exodus: Y, X, row number or a column's cells, position, size, colour, decimal places, avoid overlap, single points from the point menu |
| Gradient fill of columns and boxes | partial | the one-colour gradient from top to bottom of the file is drawn and kept; other directions and two colours are warned; none can be made or changed here |
| Mask points from a graph | partial | a data point menu masks the point or the selected points (y cells); no "hide masked points" setting found in the files |
| Remove bad points from a graph | missing | |

## Graph: axes

| Feature | Status | Note |
|---|---|---|
| Axis From / To | done | `edit.rs` `Field::From/To`; saved into the file ([saving.md](saving.md) "Graphs"; refused on an axis with breaks) |
| Drag an axis end | done | `interact.rs` handles |
| Option-drag zoom rectangle, double-click reset | done | [mac-app.md](mac-app.md) "Zoom to a rectangle" |
| Major step, minor tick count | done | `edit.rs` |
| Scale: Linear, Log10, Ln | done | inspector segment |
| Scale: Log2, Probability, Reciprocal | partial | read and drawn; offered only when already set |
| Scale: logit, offset reciprocal, custom formula | missing | |
| **Axis title: edit text** | done | inspector field or double-click on the page; saved into the file where it has a title object for the axis ([saving.md](saving.md) "Graphs") |
| Reference lines and shading of the file's axis dialog | partial | `.opju` only: lines with a format of their own and the shaded ranges, as shapes (`ref_lines.rs`, [format/graph-objects.md](format/graph-objects.md) "Reference lines"); their labels are not drawn; `.opj` not decoded |
| Reference line at a value | done | "Add line at value" in the axis menu and the axis format section (typed value); Mean, Median, +SD, -SD of the selected plot in its Style panel. An ordinary line object placed by axis values, written like any line; it does not follow later edits of the data; refused outside the axis range (scripts `rl1` to `rl3`) |
| Axis title shown when the title is a separate text label | partial | the X title of `19151575__Fig3.opju` Graph23 is a free text, so the Title field is empty though a title is drawn |
| **Tick label font, size, colour** | partial | size and colour done: inspector, saved (`axisformat.rs`, script `x2-axis-format`, [format/axis.md](format/axis.md)); font: default, Arial or Times New Roman, read, drawn, chosen in the inspector and saved (`fn1-fonts`, `fn2-font-inspector`). Open: other fonts are drawn in the default one |
| **Axis title size, colour, offset** | partial | size and colour: inspector, saved where the file has the title object; offset read-only |
| **Number format: decimals, scientific, engineering, comma** | done | notation segment (decimal, scientific, engineering, 1,000, E), decimals and divide-by steppers, saved; refused with a tooltip where the labels are dates or text or the file has no factor object. Prefix and suffix are not stored |
| Tick direction (in, out, both, none) and length | done | major and minor segments and a length stepper, drawn and saved (script `x2-axis-format`, [format/axis.md](format/axis.md)) |
| Axis line colour and width | done | inspector: colour swatches and a width stepper for the line (`axisformat.rs`); saved where the file allows, else the control says why |
| Opposite axes (top, right) on / off | done | Hidden / Shown segment for its line and ticks, saved; refused where the reader would then draw the axis on its other side |
| Axis position (at zero, offset) | read-only | `AxisPosition` |
| Tick label formula, factor | read-only | [format/opju.md](format/opju.md) tick label formula, a factor or any formula in x (`Axis::label_formula`); the formulas of the opposite axis' tick labels are read and drawn too (`OppositeLabels`, `crates/model/src/formula.rs`) |
| Axis breaks | partial | drawn, with a zero-length break (from = to) as two touching segments with their own range and step, at its stored percent (`axis.rs` `AxisMap::new`, test `a_zero_length_break_gives_each_side_its_own_scale_and_step`); labels of a segment are thinned to every n-th with a gap when they would touch; added and removed in the inspector (next row) |
| Add / edit an axis break | partial | add with From and To typed, remove with x; saved, refused outside the range or overlapping another; editing a break is remove and add |
| Categorical axis labels | read-only | level names that would touch are wrapped at spaces to their slot (`22852285` Graph_Stepped_SEA); box names continue from a further layer over the same X range (`17948755__ALD_Growth_rate` Graph1) |
| Tick label table, two rows | partial | drawn with its lines from the file's flag (`20995634__Fig2`, box charts of `17853876`); the inner names' size and angle are fitted by Exodus, not read; no control to make one ([format/axis.md](format/axis.md)) |
| Tick label angle above 90 degrees | partial | drawn as stored; Origin's preview of `17948755__ALD_Growth_rate` Graph1 (110 degrees) shows about 20, the only such axis in the corpus |
| Column display format on tick labels | missing | labels from a numeric column are written without the column's decimals; `17948755__Data_and_Graphs` Figure7e then shows them beside the author's typed row ([format/opju.md](format/opju.md) "Column display format") |
| Date axis ticks | done | `date_step`, [worksheet.md](worksheet.md) "Dates" |
| Grid lines (major, minor) | done | on / off, style and colour per family, drawn under the data and saved (`GridLine`; script `x2-axis-format`, [format/axis.md](format/axis.md)); polar layers draw rings and spokes (`layout.rs` "Grid: rings and spokes") |
| Reverse an axis (From > To, Origin's "Reverse" box) | done | both are read and drawn ([format/axis.md](format/axis.md) "Reverse"); the Reverse button swaps From and To, one undo step, saved (a ticked box stays ticked); off on an axis with a break |
| Rescale to data (Origin's Rescale, Ctrl-R) | done | the button sets the range to the layer's data, rounded outward (`newgraph::auto_range`); double-click still resets to the file's ranges |
| Edit the Y axis of a second layer / right axis | partial | each layer's X and Y; right and top axes are not selectable |
| Axis dialog keyboard flow (Return, Tab, Esc) | done | inspector hints |

## Graph: text, legend, drawing objects

| Feature | Status | Note |
|---|---|---|
| **Text labels: drawn** | read-only | `TextLabel`, rich text escapes ([format/opju.md](format/opju.md) "Text escapes") |
| **Insert a text label** | done | T or Graph > Add Text, then a click; the field is kept inside the pane while typing; saved where the file holds a text to copy |
| **Edit a text label's text** | done | double-click types in place, Cmd-B and Cmd-I wrap bold and italic escapes |
| **Move a text label** | done | drag; not written for rotated texts |
| **Delete a text label** | done | Backspace or the inspector |
| Text font, size, colour, rotation, frame | partial | inspector, saved (`finish.rs`, `y3-finish-figure`, `fn2-font-inspector`). Font: default, Arial, Times New Roman; turns in quarters |
| Rich text: sub-, superscript, Greek, bold, italic | read-only | `exodus_plot::parse_rich_text`; typed escapes work in axis titles |
| Rich text toolbar (buttons for sub/super/Greek) | missing | |
| Symbol font and private-use characters | done | [format/opju.md](format/opju.md) |
| LaTeX labels (`\[...\]`, LaTeX objects) | partial | `\q(...)` drawn; LaTeX objects drawn from the SVG stored beside their source ([format/graph-objects.md](format/graph-objects.md) "Embedded pictures"); the source is not typeset anew |
| **Legend: drawn** | read-only | `Layer::legend`, samples ([format/opju.md](format/opju.md) "Legends"); one stored partly past the page edge is shown whole (the scene grows to it, test `a_legend_hanging_over_the_page_edge_grows_the_scene_to_hold_it`) |
| **Legend: edit text, move, resize, frame** | partial | text, drag, size, delete and regenerate done; frame missing |
| Legend: rebuild / update from plots | partial | made automatically for new graphs; not for file graphs |
| Second legend in a layer | missing | warned "second legend not drawn" |
| Lines, arrows, rectangles, ellipses: drawn | read-only | `Shape` |
| Draw lines, arrows, rectangles, circles | partial | lines, arrows, rectangles and ellipses; see "Draw lines, arrows, rectangles, ellipses" |
| Move / resize / delete a drawn object | done | drag, handles, Backspace; saved (`finish.rs`, `figsave.rs`) |
| Brackets, polygons, polylines | partial | Polygons, polylines and Origin's brackets drawn ([format/graph-objects.md](format/graph-objects.md) "Polygons and polylines"); read only, a change to a piece of one is refused. A polygon stored white on white stays warned |
| Embedded PNG pictures | read-only | [format/opju.md](format/opju.md) "Embedded PNG pictures" |
| Embedded EMF, BMP, DIB and pasted pictures | read-only | metafiles played as vectors, bitmaps, PNG, baseline JPEG and plain pixels shown, on graphs and layout pages ([format/graph-objects.md](format/graph-objects.md) "Embedded pictures"); a graph placed on another graph is warned |
| Report values in graph texts (`%([Book]Sheet,@WL,node)`, `$(..., %9.5E)`) | done | [format/graph-objects.md](format/graph-objects.md) "Report values in texts"; script `gt2-report-texts`. The date stamp `$(@D,D0)` shows the day the window was made, year first. A report whose label is in no sheet is left out with a warning |
| Embedded worksheet tables on a graph | read-only | Grid sizes and merged cells from the object, cells from its hidden workbook, report links as their values ([format/graph-objects.md](format/graph-objects.md) "Tables"; test `graph_table`). Cell styles are not read; a title or unit row marks the graph approximate; a table without its workbook is not drawn. A cell edit in that workbook shows in the table; a report value is as read |
| Insert an image into a graph | missing | |
| Panel letters, date/time stamp, page title | partial | letters (a), (b) on figures made as panels, as texts you can edit (`panels.rs`); no date stamp or page title |
| Object grouping, alignment, z-order | missing | |
| Object properties dialog | missing | |
| Select an object on the page | done | a click selects a text, legend or drawn object (`Selection::Object`, `objects.rs`) |

## Graph: page, themes, templates

| Feature | Status | Note |
|---|---|---|
| Page size | partial | typed width and height in millimetres, or a journal width; saved (see "Page size, journal widths") |
| Graph inspector: wrapped titles, ranges low to high ("reversed" when stored high to low), and per plot the points drawn or why none (empty column, every value missing, text column, unresolved link) | done | `draw.rs` `inspect_window`, `range_text`, `plot_points`; script `u4-inspector-graph` |
| Worksheet grid: column wide enough for its header (up to 260 pt), header aligned with its cells, a fade and a bar when columns wait to the right | done | `view.rs` `grid_for`, `draw.rs` `grid`; scripts `u1-sheet-tabs-and-headers`, `u2-header-alignment` |
| Change page size / orientation | partial | width and height are typed in the inspector; no orientation switch |
| Page background colour | missing | page is drawn white |
| Graph themes (apply a look to many graphs) | missing | |
| Copy Format / Paste Format | missing | Origin's Edit > Copy Format |
| Save as template / apply template | missing | |
| Rename a graph, edit its long name | partial | see "Rename a window or folder" |
| Duplicate a graph | partial | Cmd-D; a copy of what Exodus reads, refused when the reader warns about the graph (`t4-graph-undo-duplicate`) |
| **Graph edits persist for graphs made in Exodus** | done | written to the companion file ([companion-graphs.md](companion-graphs.md) "Load, merge, write") |
| **Graph edits persist for the file's own graphs** | partial | axis range, scale, step, minor ticks and title are saved into the file, and so are fit curves ([saving.md](saving.md) "Graphs", "Saved fits") |

## Analysis: mathematics and data manipulation

| Feature | Status | Note |
|---|---|---|
| Column formula (Set Column Values) | done | `formula.rs`, `colcalc.rs`; functions of whole columns (`mean`, `sd`, `sum`, `total`, `diff`, `data`, `interp`) in `exodus-expr` |
| Simple column math (add, subtract, multiply two columns) | partial | through a formula; Process > Subtract and Divide work on curves with different X (`pr1-process`) |
| Normalize | done | Process > Normalize: maximum, range, area, value at X, Z score ([signal.md](signal.md), `pr1-process`) |
| Interpolate / extrapolate | partial | Process > Interpolate onto the X of another curve or an even grid: linear, monotone, natural spline, Akima; no extrapolation (`pr1-process`) |
| Differentiate | done | Process > Differentiate: central differences or a Savitzky-Golay derivative (`pr1-process`) |
| Integrate (area under curve) | done | Process > Integrate writes the running integral; selected points show the area above zero and above the chord (`pr1-process`). Integrated area objects of a file are warned, not drawn |
| Average multiple curves | done | Process > Average: mean and SD columns of the chosen curves on one grid; SE is engine only (`pr1-process`) |
| Subtract reference / straight line | done | Process > Subtract, and Process > Baseline with "subtract" for a straight line (`pr1-process`) |
| Translate, rescale, reduce points | missing | |
| Data manipulation: sort, frequency count, remove duplicates | partial | sort and remove duplicate rows done; frequency count missing |

## Analysis: signal processing, peaks, baseline

| Feature | Status | Note |
|---|---|---|
| Smoothing (Savitzky-Golay, adjacent average, FFT filter) | done | Process: Savitzky-Golay, moving average, median, LOWESS, low pass, with a live preview (`pr1-process`); percentile is engine only |
| FFT, IFFT | partial | Process > Spectrum: amplitude or power density into new columns and a new graph (`pr1-process`); phase and IFFT are engine only |
| Filtering, convolution, correlation | partial | low pass in Process; convolution, correlation and deconvolution are engine only |
| Peak finding | done | the Peaks tab: handles on the graph, a threshold in units of the noise, click to add, Backspace to remove (`pr2-peaks`); dips and shoulders are engine only |
| Baseline creation and subtraction | partial | Process > Baseline and the Peaks tab: constant, line, anchors dragged on the graph, polynomial, ALS, arPLS, rubber band, Shirley (`pr2-peaks`); no Tougaard |
| **Peak analyzer, multi-peak fit** | partial | the Peaks tab: baseline, peaks, fit and residuals live on one graph, per peak shape, held position and width, bounds, one width per shape; Apply writes columns and a sheet (`pr2-peaks`). The choices are not saved with the project and have no undo; an area cannot be held |
| Peak integration | partial | areas of fitted peaks in the Peaks tab; area of a selected range (`pr2-peaks`) |

## Fitting

| Feature | Status | Note |
|---|---|---|
| Fit a selected plot | done | fit card in the inspector (`fitview.rs`) |
| Linear fit | done | `fitmodel.rs`; NIST StRD checked (README) |
| Polynomial fit, chosen order | done | `ModelKind::Poly` |
| Exponential decay 1 and 2, Gaussian, Lorentzian, Boltzmann, Power | done | `fitmodel.rs` |
| Voigt, PsdVoigt1, GaussAmp, LogNormal, Logistic, DoseResp, Hill, ExpGro1, ExpDec3, Sine, Asymptotic1, Hyperbl (Origin's names and parameters) | done | the "More..." chip; `fitlib.rs`, derivatives checked against finite differences, start values found; not compared with Origin's output |
| Custom formula model with analytic Jacobian | done | `customfit.rs`, [mac-app.md](mac-app.md) "Custom fit model" |
| Built-in function library (Origin's 200+ functions) | missing | eight models, twelve more under "More..." and Custom |
| Parameter bounds (min / max) | done | "Bounds" on the fit card; the report says when a value sits at one; script `fit-saved` |
| Weights: instrumental, statistical, direct | done | four-way switch on the card; those that need the error column are faded without one |
| Fit on an X range typed in | done | "x from / to" on the card; script `fit-saved` |
| Residuals graph | done | "Residuals" button |
| Fit report | done | "Report" button; a note drawn as a report; says how many points were masked and left out |
| Parameter confidence intervals, covariance and correlation matrices | done | in the fit report and its tooltips (`fitview.rs`) |
| Masked points excluded from fits | done | rows masked in the x, y or (weighted) error column are left out; the report says "N points masked, excluded" (`fitting.rs` `points`, test `a_masked_point_is_left_out_of_the_fit_and_counted`) |
| Remove a fit | done | "Remove" button, undoable |
| Convergence badge, honest failures | done | `fitting.rs` `Status` |
| Tooltips with every digit of a fit number | done | `fitview.rs` `draw_fit_tooltip` |
| Global / shared-parameter fit over several datasets | done | "Global fit" then "share" per parameter; all source plots of the layer; script `fit-saved` |
| Fit several plots in one go (batch) | done | "Fit all N plots": every source plot of the layer, results in a workbook FitBatch1. No choice of a subset |
| Fit with X errors (orthogonal distance) | missing | |
| Fit compare, AIC / BIC / F-test | partial | AIC and BIC on the card; after a model switch on the same points, the difference and the F-test. No comparison of datasets; the earlier model is not saved with the file |
| **Fit results saved into the project** | done | workbook and curve plots saved; reopening restores the card from the Parameters sheet and says when the data changed ([saving.md](saving.md) "Saved fits"). Residual graph and report are made again, not stored. Not opened in Origin |
| Fits stored in the `.opju` read back (Origin's fit reports) | partial | the report tree values are read for link cells (above); no fit object is rebuilt from them |
| Fitting function builder / organizer | missing | the Custom chip takes one formula |

## Statistics

| Feature | Status | Note |
|---|---|---|
| Descriptive statistics of a column or range | done | inspector ([worksheet.md](worksheet.md) "Statistics") |
| Descriptive statistics written to a sheet | done | Describe, then Add to project; script `st3-analysis-graphs` ([statistics.md](statistics.md) "In the app") |
| Statistics on rows | missing | engine only, not in the app: `crates/stats` ([statistics.md](statistics.md)) |
| Frequency counts, histogram data | partial | histogram bins and counts are written with the histogram graph, and the kernel density curve (Scott, Silverman or a typed bandwidth); no frequency table of its own; script `qc2-brackets`, `kernel_density_against_scipy` ([statistics.md](statistics.md) "In the app") |
| t-tests (one, two sample, paired) | done | Compare, with variance tests; scripts `st1-compare-groups`, `st2-compare-values`, unit tests in `analysis.rs` ([statistics.md](statistics.md) "In the app") |
| ANOVA (one-way, two-way, repeated) | done | Compare, also Welch ANOVA and pairwise comparisons; scripts `st1-compare-groups`, `st4-describe-sample`, unit tests in `analysis.rs` ([statistics.md](statistics.md) "In the app") |
| Nonparametric tests | done | Compare: Mann-Whitney, Wilcoxon, sign, Kruskal-Wallis, Friedman, Dunn, two-sample KS; script `st1-compare-groups`, unit tests in `analysis.rs` ([statistics.md](statistics.md) "In the app") |
| Correlation coefficients | done | Compare: Pearson, Spearman, Kendall; the matrix as a table and as colours in the inspector (not as a graph: a colour map is not written into a new graph); chi-square and Fisher exact; scripts `st2-compare-values`, `qc3-matrix` ([statistics.md](statistics.md) "In the app") |
| Normality tests | done | Describe, "Distribution": four tests, Grubbs and Dixon outliers, Q-Q plot; script `st3-analysis-graphs` ([statistics.md](statistics.md) "In the app") |
| Linear regression with stats table | partial | the linear fit report; no ANOVA table output |
| Linear fit with a fixed intercept (through the origin) | done | type a value for the intercept: it is locked at it |
| Multiple linear regression (several X columns) | partial | `linear_fit` takes several columns; the app fits one X column |
| Principal component analysis, clustering | partial | Compare: PCA with a score plot, k-means with a graph of the first two columns; no hierarchical clustering; script `st3-analysis-graphs` ([statistics.md](statistics.md) "In the app") |
| Survival analysis, ROC | partial | Compare: Kaplan-Meier, log-rank by a group column, ROC with DeLong; no Cox regression, no comparison of two curves; script `st3-analysis-graphs` ([statistics.md](statistics.md) "In the app") |
| Control charts and process capability | partial | Quality: I-MR, X-bar R, X-bar S chosen by subgroup size, Nelson's rules, Cp, Cpk, Pp, Ppk with intervals, chart and histogram graphs saved into the file; no p, np, c, u charts, no unequal subgroups, no non-normal capability; scripts `qc1-quality`, `qc4-recovery`, unit tests in `quality.rs` ([statistics.md](statistics.md) "In the app") |

## Image, gadgets, notes

| Feature | Status | Note |
|---|---|---|
| Image: line profile, region statistics, histogram | done | Image panel of a matrix or of a graph that shows one; drag a line or a box; results added as workbooks, profile and histogram with a graph (`imagepanel.rs`, `crates/image/tests/known.rs`; script `im1-image-panel`) |
| Image: filters, background, threshold, objects, geometry, arithmetic, FFT | done | live preview; Apply makes a new matrix or a table that says how it was made, one undo step; the matrix read is never changed; missing values stay missing (`crates/image`; script `im1-image-panel` covers Gaussian and turn) |
| Image: keep made matrices in the Origin file | partial | a copy of a matrix window of the same file, values as doubles, read back bit for bit; 10 of 14 corpus files with a matrix ([format/new-windows.md](format/new-windows.md); scripts `im1-image-panel`, `im3-matrix-taken-back`). Else in `<file>.exodus-matrices` ([companion-graphs.md](companion-graphs.md); script `im2-matrix-beside`). Not opened in Origin |
| Image windows: hue, saturation, artistic filters, layers, video, DICOM | missing | not wanted |
| Gadgets: Quick Fit, Integrate, Statistics, Cluster, Rise Time | missing | a QuickFit gadget in a file is not drawn |
| Region of interest on a graph | partial | a drag box selects points; no persistent ROI |
| Notes windows: show text | read-only | `draw.rs` `note` |
| **Notes: edit text** | done | "Edit Text" or double click, Cmd-Return keeps it; saved (`t2-tree-notes`, `rc3-recovery-notes`) |
| Notes: scroll a long note | done | wheel; the editor follows the caret (`draw.rs` `note`, `treeedit.rs`) |
| Notes: create, rename, delete | partial | a new note copies one of the file, so a file with none gets none ([format/tree-edit.md](format/tree-edit.md)) |
| Notes: rich text / HTML | missing | plain text, wrapped by measured width to the pane (`draw.rs` `note_wrap`; script `u5-note-wrap`) |
| Layout pages (Origin's layout windows) | partial | a window of its own: placed graphs drawn live, embedded bitmaps, texts, lines, boxes; export; double click opens the graph; texts edit and save; the long name renames, delete and duplicate are refused. Missing: worksheet tables, moving or resizing a placed window, new pages ([format/layout.md](format/layout.md); corpus test `layout_pages`, script `lay1-layout-page`) |

## Scripting, batch, preferences

| Feature | Status | Note |
|---|---|---|
| LabTalk | missing | |
| Python / Origin C | missing | |
| Command window | missing | |
| Scripted offscreen UI driving (`--script`) | done | [testing.md](testing.md) (a test tool, not for users) |
| Batch processing with templates | missing | |
| Analysis templates / recalculate | missing | |
| Preferences window (fonts, defaults, units) | missing | |
| System-wide default fonts / page | missing | defaults fixed in code ([companion-graphs.md](companion-graphs.md)) |
| Number display preferences | missing | seven significant digits fixed |
| Input methods, dead keys, emoji in fields | done | [mac-app.md](mac-app.md) "Text input" |
| Keyboard shortcuts customisable | missing | |

## Reading fidelity (what the file shows that Exodus does not)

| Feature | Status | Note |
|---|---|---|
| Thumbnails of every window | done | `opju_thumbs.rs`; one PNG per window, 200 px at most (the largest in the corpus is 200 x 200; the table at `PrvwOPJU` points at the same PNGs, `.opj` stores none) |
| Origin's thumbnail where we cannot draw the graph | done | `fidelity.rs`, `originview.rs`: a graph is Faithful, Approximate (stand-ins), Incomplete (parts left out) or Unsupported (3D bars and scatter, pie, ternary, every plot dropped, undecoded axis scale); Unsupported shows the PNG scaled by a whole factor without smoothing, a badge "Origin preview: reason" and a tooltip with the reader's messages; script `o1-origin-preview`. Corpus (554 files, 4 109 graph windows, `examples/fidelity`): faithful 3 072 (2 173 with a thumbnail), approximate 187, incomplete 720, unsupported 130 (101 with a preview, 29 without, files with no thumbnail: `.opj` and five old `.opju`) |
| Compare with Origin’s saved preview | done | Side-by-side or adjustable divider. `compare.rs` distinguishes the exported drawing from the saved preview, lists omissions and links to the report. Export repeats the warning. See `ui2-figure-style`, `o1-origin-preview` and browser touch checks. |
| Decimal comma tick labels | partial | found from the version line only ([format/opju.md](format/opju.md)); factors and tick label formulas typed with a comma are read in such a project |
| Per-text font families | partial | `\f:Name(...)`, and the object's own font field for Times New Roman and Arial, read, drawn, chosen in the inspector and saved; other fonts warn and are drawn in the default one; fonts of colour scales, tables and 3D axes are not read ([format/graph-objects.md](format/graph-objects.md#fonts)) |
| Drawing compared with Origin's thumbnail | done | `exodus --compare FILE OUTDIR` and `tools/re/thumbcheck.sh` (`thumbcheck.rs`, `testing.md`): ranks graphs by how far our drawing is from the stored picture, to find wrong drawings that carry no warning. A development tool, not in the window; not in the web build |
| Origin's dark-mode thumbnails | missing | stored colours used |
| Imported `.dat` books not saved with the project | missing | warned, not drawn |
| Sheets of old `.opj` with two sheets of one name: edit | missing | refused ([saving.md](saving.md)) |
| Search index of `.opju`: text edits | missing | refused ([saving.md](saving.md)) |
| String-set columns: edit | missing | refused ([saving.md](saving.md)) |

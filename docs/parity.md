# Parity with Origin Pro: a judged list

Written 2026-12-07 against OriginPro 2027 (released about October 2026) and the 2023b to 2026b
releases before it, from originlab.com's release notes, version comparison, menu and help pages.
Every "exodus today" status holds for version 0.3.0. [features.md](features.md) tracks the
features in detail; this file judges them.

| Verdict | Means |
|---|---|
| **need** | a real capability users depend on, missing or partial in Exodus |
| **have** | Exodus has it, possibly done differently; the note says how |
| **rethink** | Origin's form is a workaround or legacy UI; the note names the better design |
| **skip** | niche, obsolete, or outside a fast, trustworthy, file-compatible tool; the note says why |
| **file-only** | Exodus must read it, draw it and keep it on save, even if it never offers editing |

"exodus today" is one of done, partial, read-only, missing, as in features.md. Pro marks a
capability that only OriginPro has.

## How far we are

**About 75 % of a typical Origin user's day, about 50 % of the catalogue rows that are not
skipped** (done counts whole, partial half, read-only a quarter).

Weights and shares are judgements, checked against the rows below.

| Daily activity | Weight | Exodus covers | Counts | Why |
|---|---|---|---|---|
| Open a project and read it as Origin shows it | 15 | 80 % | 12 | 2D graphs, sheets, masks, layouts and XYZ surfaces drawn; pie, ternary, 3D scatter and bars, EMF and data filters not |
| Enter and edit worksheet data | 12 | 88 % | 10.5 | typing, structure, formulas, sort, find, fill, masks, column widths and names; no number formats |
| Get data in from files | 8 | 75 % | 6 | CSV, text, Excel and images with a preview, re-import; no instrument or HDF5 formats |
| Make a 2D graph | 12 | 65 % | 8 | basic types, histogram, comparison and control charts, double Y, panels, insets; no grouped columns or templates |
| Edit a graph's look | 18 | 86 % | 15.5 | styles, axes, texts and their font, legend, objects, page, insets, reference lines; transparency and point labels of plots only in graphs made in Exodus |
| Get the figure out | 10 | 88 % | 9 | PNG, SVG, PDF, TIFF and Copy at journal widths, transparent background; no print |
| Fit curves | 10 | 85 % | 8.5 | NIST checked, bounds, bands, global and batch; no X errors |
| Process data | 7 | 80 % | 5.5 | smoothing, calculus, baselines, peaks, spectrum; several methods are engine only |
| Statistics beyond the descriptive | 4 | 70 % | 3 | the common tests, ANOVA, nonparametric, survival, ROC; no regression models |
| Save the work back into the project | 4 | 75 % | 3 | read back and compared; layers only through double Y and insets, and never opened in Origin |
| **Total** | **100** | | **81, taken as 75** | rounded down because no saved file was opened in Origin |

By rows of this file: 200 have, 160 need, 81 rethink, 57 file-only, 112 skip (610 rows).

Where Exodus is ahead of Origin: saves that are read back before they replace a file; several
projects open at once; honest fits (convergence badges, NIST checked); live statistics; a
worksheet that scrolls a million rows; selection shared between sheet and graphs; linked X
across graph windows; no locale in numbers; it runs on a Mac and in a browser.

### The 15 gaps that matter most, in order

"In progress" means someone is working on it now.

1. No file saved by Exodus was ever opened in Origin.
2. Fonts other than Arial and Times New Roman, and those of tables, colour scales and 3D graphs.
3. Point labels written into the file; they can be made in graphs made in Exodus only.
4. Transparency of a plot written into the file; Origin's field is not decoded.
5. Grouped and stacked columns, data points over box charts (box details in progress).
6. Data filters in files are not applied, so plots and fits can show rows Origin hides.
7. Number display formats in worksheets.
8. Heatmaps and contours made in Exodus are not written into the project file.
9. Pie and ternary graphs, 3D bars and scatter, EMF pictures.
10. New empty project: Exodus writes a project by copying records of an existing one. Revert to saved.
11. Layout pages: moving placed graphs, new pages.
12. Multi-panel figures, what is left: templates, panels by group, extracting and rearranging panels, linked layers beyond a second Y axis and shared X.
13. Colour and size from a column, error bands.
14. "Like this graph" and batch plotting.
15. The Windows app is tested by scripts on GitHub only, never by a person at a screen.

## File and project

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Open `.opj` | done | have | 124 of 124 corpus files round-trip byte for byte |
| Open `.opju` | done | have | `opju_project.rs`; LZ4/FPC values, thumbnails, search index all kept |
| Unchanged project written back byte for byte | done | have | Origin itself rewrites the whole file on every save |
| Save worksheet edits into the file | done | have | cells, rows, columns, labels, designations; read back and compared before replacing |
| Save graph value edits (axes) into the file | partial | need | axis, plot style, label and legend edits are written and read back; some fields depend on what the file holds, and the control says why |
| Save new and deleted graph objects (plots, texts, layers) | partial | need | plots, texts, legends and drawn objects are added and deleted; a second Y axis or an inset adds a layer; of a graph in the file only the last layer can be removed; refused where the file cannot take it |
| Save new graphs into the `.opju` itself | partial | need | Save copies a graph window of the file and sets it from the new graph ([format/new-graphs.md](format/new-graphs.md)); refused, and kept in `<file>.exodus-graphs`, when there is nothing to copy; not opened in Origin |
| Save fits (curve, report, parameters) into the project | partial | need | curve, bands and parameters are saved and come back as a live fit; the report note and the residual graph are made again |
| Save note, matrix edits | partial | need | note texts and new matrices are saved, the latter where the file holds a matrix to copy; matrix cells cannot be edited |
| Save verification (read back, refusal sheet with reasons) | done | have | Origin has nothing like it; a core reason to trust Exodus |
| Refuse to overwrite a file changed on disk | done | have | Origin overwrites silently |
| Backup before first overwrite | done | have | `<file>.exodus-backup` |
| Autosave / crash recovery (Origin: Autosave every n minutes, backup `.opju` in a temp folder) | done | have | every edit is journalled and offered again after a crash ([recovery.md](recovery.md)); desktop only |
| Save As, same format | done | have | companion files copied along |
| Save `.opj` as `.opju` | missing | need | `.opju` is Origin's current format; a one-way upgrade is enough |
| Save `.opju` as `.opj` | missing | skip | only Origin 2017 and older need `.opj`; Origin itself still opens both |
| Save as an older Origin version (`.opju` for Origin 2018) | missing | skip | Origin's own compatibility matrix; not worth chasing |
| Save a copy without the refused changes | done | have | `saveview.rs` |
| Revert to Saved | missing | need | cheap: reopen and drop history; the system's File > Revert fits |
| New empty project | missing | need | no File > New: too few records are understood to write a project without copying from one ([format/tree-edit.md](format/tree-edit.md)) |
| New workbook, matrix, graph, note inside a project | partial | need | workbook, note, folder, graph from columns and made matrix are saved; refused where the file holds nothing of the kind to copy ([format/tree-edit.md](format/tree-edit.md)) |
| Append project (File > Append) | missing | rethink | open both projects side by side and drag windows from one to the other |
| Several projects open at once | done | have | one window per file; Origin holds one project at a time |
| Open Recent | done | have | system list |
| Open by drop on window, Finder, Dock | done | have |  |
| Project Explorer folders and subfolders | done | have | new, rename, move by drag and delete, saved; only empty folders are deleted |
| Folder as workspace (show a folder's windows) | done | have | each folder keeps its own panes, tabs, zoom ([folders.md](folders.md)) |
| Window short name and long name | done | have | renamed in place; a short name used inside formulas or stored analyses is refused with the reason |
| Window comments, creation and modification time | read-only | file-only | shown for the selected window |
| Project description / properties (author, title) | missing | file-only | `Project::description` is read but not shown |
| Hidden windows | read-only | file-only | listed, never shown or toggled; keep the state |
| Window files `.ogwu`/`.ogw` (book), `.oggu`/`.ogg` (graph), `.ogmu`/`.ogm` (matrix) | partial | need | books and graphs open and save as one-window projects ([format/window-files.md](format/window-files.md)); no matrix sample has been found to test |
| Templates `.otpu`/`.otp`, `.otwu`/`.otw`, `.otmu` | missing | rethink | read a template only to take its look ("like this graph"), never as a document type |
| Project templates and Origin's Template Center (online) | missing | skip | an online library inside the app is a store, not a feature |
| Excel workbook windows embedded in `.opj`/`.opju` | missing | file-only | the codec keeps the bytes; show the cached values read-only, never run Excel |
| Linked external files (Data Connector sources, `.dat` books not saved with the project) | partial | file-only | such books are warned and not drawn |
| Embedded OLE objects (Word equation, Excel chart) | missing | file-only | draw the stored preview picture, keep the bytes |
| Analysis report sheets (fit, statistics trees) | partial | file-only | the report tree values are read for link cells; draw report sheets as tables |
| Project-level Results Log, Messages Log | missing | file-only | show as a read-only note; keep on save |
| Recalculate mode per operation (Auto, Manual, None) | missing | file-only | must be read so values stay as Origin left them; Exodus's own model is live recompute (see Rethinks) |
| Project search index in `.opju` | done | file-only | kept; edits to indexed text refused for now |
| Undo history after reopening | missing | rethink | keeping the edit journal across a reopen would give a persistent history |
| Print, Print Preview, Page Setup | missing | rethink | print through the system's dialog from the PDF export; no own preview |
| Origin Viewer (free reader) | done | have | Exodus opens and draws every project it can decode, for free, on a Mac |
| Quick Look and Spotlight preview of `.opju` in Finder | missing | rethink | `.opju` holds PNG thumbnails of every window; a Quick Look extension shows them with no parse cost |
| Project password / read-only project | missing | skip | rare; macOS file permissions do it |
| Windows and Linux builds | partial | need | built and driven by scripts on a Windows runner for every push, not used by a person yet ([windows.md](windows.md)); no Linux build; a web build runs anywhere |

## Worksheet and data

### Import

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Paste tab-separated data from the clipboard | done | have | 1,000,000 x 20 cells in 0.33 s, no locale |
| Import CSV / TXT / DAT (Import Single ASCII) | partial | need | File > Import or drop, with a preview; imported date formats are not kept on save |
| Import Wizard (delimiters, header lines, long name / units rows, partial import) | done | have | one sheet with a live preview; encoding, delimiter, decimal, header rows and types are guessed and changed by a click; no partial import |
| Import filters saved as `.oif` files | partial | rethink | the settings stay with the book for re-import, in the layout file |
| Import Multiple ASCII (many files into books, sheets or columns) | partial | need | several files in one go, into new books, sheets or appended columns |
| Drag a data file onto the window to import | done | have | desktop |
| Re-import / Data Connector with auto-update (file, folder, web) | partial | rethink | a changed source file shows a bar with Re-import; nothing re-imports silently; no folder or web sources, none in the web build |
| Data Connector to a folder (newest file) | missing | rethink | same check on a folder: not done, only single files are watched |
| Excel `.xlsx` import (Data Connector Excel) | partial | need | own reader, several sheets, dates; formulas give their cached value; encrypted and ZIP64 files are refused |
| Excel `.xls` (BIFF) import | partial | need | Excel 5 to 2003; same import sheet; encrypted files are refused |
| Open Excel inside Origin (Excel workbook window, OLE) | missing | skip | Windows OLE; import covers the need |
| LibreOffice `.ods` | missing | skip | rare among Origin users; export to `.xlsx` |
| JSON, HTML tables, web connectors | missing | skip | not lab data; a CSV export upstream is simpler |
| MATLAB `.mat` | missing | need | v5 is a simple format; v7.3 is HDF5 (row below) |
| HDF5 (`.h5`, `.hdf5`), NetCDF4 | missing | need | synchrotron, beamline and simulation output; one reader covers both |
| NetCDF3 (classic) | missing | skip | climate science niche |
| NI TDMS (LabVIEW) | missing | skip | instrument-specific; LabVIEW exports CSV |
| pCLAMP `.abf`, HEKA, Axon text | missing | skip | electrophysiology niche |
| Igor `.ibw` / `.pxp` | missing | skip | rival's format; migrate through CSV |
| JCAMP-DX (`.jdx`, `.dx`) | missing | need | plain text, the open spectroscopy format; cheap and in this user's field |
| Galactic SPC, Thermo, Bruker OPUS, Princeton SPE, Horiba | missing | skip | vendor spectroscopy formats; each one is a project; JCAMP-DX covers the open path |
| EDF/BDF (biosignals), WAV/sound files | missing | skip | outside the audience |
| SigmaPlot `.jnb`, KaleidaGraph `.qda`, Minitab, SAS, SPSS, Stata | missing | skip | rival tools; their users export CSV |
| ODBC / SQL databases, Database Import | missing | skip | not the scientific-figure workflow |
| Import images into a matrix (Image > Import) | partial | have | PNG, JPG and TIFF on the Mac, 16 bit gray without loss |
| Import video, sound | missing | skip | outside the audience |
| Partial import (rows, columns, every nth line) | missing | rethink | import whole, then a live row filter; files are small next to memory |

### Columns and sheets

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Show books, sheets, sheet tabs | done | have | `sheettabs.rs` |
| Type into cells, missing value `--` | done | have | text in a numeric column asks first; Origin converts silently |
| Column designations X, Y, Z, xEr, yEr, Label, Disregard | done | have | context menu and inspector |
| Group designation and subject designation (Origin 2020+ "Group", "Subject" for stats) | missing | file-only | read and keep; used by grouped box charts and repeated-measures tests |
| Long name, units, comments | done | have | inspector |
| User-defined parameter rows (`D1`, `D2`...) | missing | file-only | values in them feed cell formulas (`B[D2]`); show them read-only, keep them |
| Sparklines row | missing | rethink | a sparkline belongs in the inspector next to the column's statistics, not as a header row of every sheet |
| Column formula row F(x)= (stored Set Column Values) | done | have | read, shown, written and live ([format/column-formula.md](format/column-formula.md)); refused in files with a search index or with no formula to copy |
| Set Column Values with a formula | done | have | `col(A)`, `col("Time")`, `col(2)[k]`, `i`; compiled as typed with errors underlined |
| Set Column Values "Before Formula Scripts" (LabTalk pre-script) | missing | rethink | let-bindings inside the formula (`let m = mean(col(A)); col(A) - m`) instead of a second script language |
| Formula functions: Origin's few hundred LabTalk functions | partial | need | 32 math functions and 10 over whole columns (mean, sd, sum, diff, data, interp...); no random, date or string functions |
| Auto Recalculate of column formulas (green lock, Manual, Auto) | partial | rethink | formulas recompute with the edit, if set here or if they give the stored values; the file's own mode is not read |
| Cell formulas (`=A1*2`) and cell links (`cell://`): read and recompute | done | have | recomputed after each edit across books |
| Cell formulas and links: edit | missing | need | refused: the rules of a second record in the file are not known |
| Report links into analysis report trees | done | have | 150,094 of 174,177 corpus links resolve |
| Insert / delete rows and columns | done | have | context menu; graphs that lose data are named |
| Rename a column's short name | partial | need | graphs and texts follow; refused where a formula, a saved fit, a link or a search index names the column |
| Move columns, swap columns (Move to First/Last, Left/Right) | done | have | header menu; refused with the reason where something names a column by its place |
| Resize column width | done | have | the file's widths are shown; dragged, fitted by double click and saved |
| Hide / show columns | missing | file-only | read and keep; offering it is low value |
| Freeze panes | missing | rethink | pin the X and Label columns automatically when the sheet scrolls sideways |
| Column data type: Numeric, Text, Text & Numeric | partial | need | explicit choice missing; Numeric becomes Text & Numeric only on intent |
| Column data type: Date, Time, Month, Day of Week | partial | need | dates shown and typed as `yyyy/m/d`; Origin's custom date formats not decoded |
| Numeric storage types (double, real, int, short, byte, complex) | partial | file-only | keep the stored type; complex columns from FFT must at least show |
| Display format: decimals, scientific, engineering, thousands, custom | missing | need | cells show seven significant digits |
| Categorical columns (order of categories) | missing | need | box and bar charts take their order from it |
| Add, rename, delete, duplicate, move sheets | partial | need | insert, rename, duplicate and delete are saved, refused where the file depends on the name; no reordering |
| Duplicate a book | done | have | also graphs; not matrices or notes |
| Cell styles: colour, font, bold, merge cells (Origin 2018+ "Format Cells") | missing | file-only | show them; editing them is spreadsheet decoration |
| Conditional formatting, heat map cells, data bars | missing | file-only | show the colours; do not build a rule editor |
| Graphs and images embedded in cells | missing | file-only | draw the stored thumbnail |
| Rich text in cells and headers | missing | file-only | draw with the plot crate's rich text |
| Cell notes / comments | missing | file-only |  |
| Find in sheet, Replace | done | have | Cmd-Alt-F; a number is replaced only whole, never a run of its digits; Replace All is one undo step |
| Go to row | done | have | Cmd-L |
| Fill with row numbers | missing | rethink | Set Column Values `i`; make it a preset |
| Fill with uniform / normal random numbers | missing | rethink | add `rand()`, `normal(mu, sigma)` with a stored seed to the formula language |
| Fill Range with A/B/C patterns, repeat sequences | missing | rethink | formula presets with `i` and `mod` |
| Sort column, sort range, sort worksheet (nested keys) | done | have | by several columns, stable; masks and live formulas follow their rows; refused with the reason where something names rows by number |
| Normalize (to max, to range, z-score, by reference) | done | have | Process > Normalize writes a column whose comment says how it was made |
| Simple Column Math (A + B, A / B) | partial | rethink | already a one-line formula; offer it as presets, not a dialog |
| Transpose | done | have | into a new book, up to 1000 rows |
| Stack / Unstack columns | partial | rethink | statistics and tests take a group column; plots do not |
| Split worksheet / workbook by group | missing | rethink | same: a group column plus a live filter |
| Merge / join worksheets by key | missing | need | low priority |
| Remove duplicate rows, unique values | partial | have | whole rows; no list of unique values |
| Reduce rows (every nth, average every n, by X interval) | partial | have | every nth row and the mean of every n, for 2, 5, 10 and 100; not by X interval |
| Data Filter on columns (header filter, Origin 9.1+) | missing | file-only | filtered rows are left out of plots and analyses in Origin; must be read and honoured, then edited (row below) |
| Data Filter: create and edit | missing | need | a live, non-destructive row filter stored in the file |
| Worksheet Query (`wxt`), Extract Worksheet Data | missing | rethink | a row filter plus "copy visible rows to a new sheet" covers it |
| Masking cells and rows (Mask, Unmask, Swap Mask) | done | have | read, set, cleared and saved ([format/mask.md](format/mask.md)); left out of statistics and fits; no Swap Mask |
| Masking: set and clear | done | have | also from a data point's menu on a graph |
| Pivot Table | missing | skip | spreadsheet BI; grouped statistics cover the science case |
| Cross tabulation | missing | skip | survey statistics; see Statistics |
| Column statistics (Statistics on Columns report sheet) | done | have | live in the inspector; a sheet is written only when asked (Add to project) |
| Row statistics | missing | need | engine only |
| Formula bar / cell content editor | missing | rethink | the inspector already shows a selected cell's link text; let it edit too |
| Show or hide header rows (Long Name, Units, Comments, F(x), Sparklines) | missing | rethink | the inspector shows them for the selected column; the grid shows what the file shows |
| Worksheet / Workbook Organizer (tree of a book's metadata) | missing | rethink | the inspector of a selected book |
| Lock / protect a worksheet | missing | skip | rare in a single-user tool |
| Selected rows mark their points in graphs | done | have | Origin's Data Highlighter only goes the other way and only since 2020 |
| Copy with full precision, no locale | done | have |  |
| Copy with header rows (long name, units) for Excel | done | have | Copy With Labels |
| Very large sheets | done | have | 1,000,000 x 20 scroll at 2.6 ms a frame; the writer's ceiling is 2^22 rows per sheet, Origin's about 90 million |
| Undo of every worksheet edit | done | have | Origin's undo is shallow and skips many operations |

### Matrices

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Show matrix values | read-only | have | a picture or a grid of numbers |
| Matrices whose values are not decoded | partial | file-only | left empty with a warning; must be decoded |
| Edit matrix cells, Set Matrix Values | missing | need | low priority |
| Matrix dimensions and XY mapping | missing | need | read and drawn; only the pixel size of a matrix made here can be typed |
| Several matrix objects per sheet, image matrices (RGB) | partial | file-only | the stored picture of an image matrix is drawn |
| Convert worksheet to matrix: direct, regular XYZ | missing | need | a heatmap grids XYZ columns, but no matrix is made of them |
| XYZ gridding (random XYZ to matrix: Kriging, Shepard, Renka-Cline, TPS) | partial | need | triangulation with linear interpolation, for heatmaps only; no other method and no matrix as result |
| Convert matrix to worksheet (XYZ, columns) | missing | need |  |
| Virtual matrix (a worksheet range used as a matrix) | read-only | file-only | heatmaps of cells are drawn sharp and follow edits; making one is missing |
| Matrix operations: transpose, flip, rotate 90, shrink, expand, crop, inverse | partial | have | turn, flip, crop, bin; no inverse |
| Matrix interpolation, smoothing | partial | have | Gaussian, mean, median; no interpolation to more points |
| Matrix profiles (row, column, arbitrary line) | done | have | drag a line on the picture; with a width |

### Export of data

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Export a sheet as CSV / ASCII | done | have | CSV and TSV, sheet or selection, header rows to choose, every digit; `exodus --csv` for all sheets of a project |
| Export to Excel `.xlsx` | missing | rethink | CSV and Copy With Labels cover it; no xlsx writer |
| Export to MATLAB, other formats | missing | skip |  |
| Export a report sheet or note as PDF | missing | skip | print to PDF covers it |

## Graph types

Origin claims over 100 built-in types plus Apps. A type Exodus does not draw still has to
show something: see Rethinks, "Origin's own thumbnail as the fallback".

### 2D line and symbol

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Line | done | have | read, drawn, made from the plot strip |
| Scatter | done | have |  |
| Line + Symbol | done | have |  |
| Connection types: straight, spline, B-spline, Bezier, steps (H, V, centred), 2 and 3 point segments | partial | need | all drawn from the file; only straight and one step type can be chosen |
| Y error, XY error bars | done | have | from yEr / xEr columns |
| Error bars as a shaded band | missing | need | the usual look for many-point curves with errors |
| Vertical drop lines | missing | file-only |  |
| Row-wise line series | missing | file-only |  |
| Bubble (size from a column) | missing | need | size mapping is common in materials papers |
| Colour-mapped scatter / line (colour from a column) | missing | need | one of the most used modifiers; read-only first |
| Bubble + colour mapped | missing | file-only | follows from the two rows above |
| Shape, size and colour mapping by a label row or column | missing | need | "Set Plot Attributes"; grouped plots by colour are everyday |
| Lollipop | missing | skip | a drop-line scatter; covered once drop lines exist |
| Scatter with labels from a column (point labels) | partial | need | drawn from the file and follow the cells; made (Y, X, row or a column) in graphs made in Exodus, kept in the companion file |
| Density dots / colour dots for large data, hexbin, binned scatter (2027) | missing | need | 2D density of a million points; one hexbin type covers the family |
| Column scatter, beeswarm, jitter | partial | need | only as the graph of compared groups: a swarm of points and a mean bar |
| Rug plot | missing | skip | marginal decoration |
| Wilkinson / histogram / cumulative stacked dot plots (2025) | missing | skip | survey statistics |
| Before-after plot, population pyramid, bullet chart, kite diagram | missing | skip | presentation and demography niches |
| Stock: high-low-close, OHLC, candlestick | missing | skip | finance; outside the audience |
| Anomaly plot, phase-diagram fill | missing | skip | a fill between a curve and a value covers both (Graph editing, fill rows) |
| Line with direction arrows (2024b) | missing | skip | an arrow object at the end does it |

### Column, bar, pie, area

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Column, Bar | done | have |  |
| Stacked column / bar | read-only | need | make and edit; read today |
| 100 % stacked column / bar | missing | need |  |
| Grouped columns (subgroups, indexed by a label row) | missing | need | the commonest results chart in a paper |
| Floating column / bar, grouped floating | missing | skip | ranges are drawn as error bars or box charts in science |
| Column + error bar | done | have |  |
| Column + connected line, 2Ys stacked column + line | missing | skip | a column plot and a line plot in one layer covers it |
| Variable column width, width by sample size (2025) | missing | skip | rare |
| Bridge / waterfall (McKinsey) chart, Gantt | missing | skip | business charts |
| Radial bar, Nightingale rose, spiral bar | missing | skip | decoration |
| Area, stacked area | partial | need | Change Type turns a plot into an area; no stacked area |
| Fill area between two curves, 100 % stacked area | missing | need | fill between a plot and the next one is the general form |
| Pie, 3D pie, doughnut, pie of pie, bar of pie, half doughnut | missing | file-only | not decoded; Origin's preview is shown |
| Frequency chart (counts as column / pie, 2026) | missing | rethink | a histogram of a text column; same code as the histogram |

### Multi-axis and multi-panel

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Multi-layer graphs | partial | need | drawn and listed in the layer inspector; a second Y axis, panels and insets add layers, Delete Layer removes them; no empty layer by hand |
| Double-Y (right axis for a second plot) | done | have | from the plot menu or the plot strip; the layer is linked and saved |
| Double-X, Arrhenius top axis (2026) | read-only | have | opposite-axis tick label formulas are read and drawn (`OppositeLabels`); making one is part of axis editing |
| 3Ys, 4Ys, multiple offset Y axes | read-only | need | papers with three quantities over time |
| Vertical / horizontal stack of panels (shared X) | done | have | "Panels..." in the plot strip: one panel per column, shared X, letters, journal widths |
| Multi-panel M x N, 4-panel, 9-panel templates | partial | rethink | up to four panels side by side, rows as needed, from columns or graphs; no templates |
| Trellis plot (panels by group) | missing | rethink | the same canvas, panels made from a group column |
| Zoomed inset / zoom graph | done | have | Add Inset; a box dragged over points sets its X range |
| Stack lines by Y offset (offset spectra) | partial | need | `Plot::y_offset` drawn; no command to set offsets; this field stacks spectra daily |
| 2D waterfall (X and Y offset) | partial | need | Y offset only; the X shift and the hidden-line fill are missing |
| Scatter matrix | missing | need | low priority |
| Broken-axis panels | read-only | need | axis breaks drawn; see Graph editing |

### Statistical charts

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Box chart | partial | need | made and read, outliers drawn; whisker rule fixed, no data overlay or mean marker; details being worked on |
| Grouped box chart | missing | need | by a group column |
| Box + data points (jitter), half box, raincloud | missing | need | the modern default for small n |
| Violin, half violin, split violin | missing | need |  |
| Histogram (auto bins, bin options) | partial | need | from Describe, with three bin rules; written as a column graph, not Origin's histogram type |
| Stacked, grouped, overlaid histograms; histogram + distribution curve | partial | need | one histogram with a kernel density curve; no stacked or overlaid ones |
| Marginal histograms / marginal box | missing | skip | composition of two charts on the figure canvas |
| Kernel density, 2D kernel density | partial | have | over a histogram, three bandwidth choices; no 2D density |
| Probability plot, Q-Q plot, P-P plot, CDF plot | partial | need | Q-Q against the normal distribution |
| Interval plot, means plot, statistics bars | missing | rethink | a mean and SD/SE/CI plot by group; the graph of compared groups has mean bars only |
| Pareto chart (binned, raw, grouped) | missing | need | quality control is in scope |
| Control charts, run chart, multi-vari, variability, main effects, interaction plots | partial | have | individuals and moving range, mean with range or standard deviation, with Nelson's rules; no attribute charts, no unequal subgroups |
| Cause-and-effect, decision tree, stem-and-leaf | missing | skip |  |
| Bland-Altman | missing | skip | a scatter of differences; reachable through formulas |
| Dendrogram, cluster plot, biplot | missing | need | PCA scores and clusters are drawn as points; no dendrogram or biplot |
| Venn, UpSet, volcano, Manhattan | missing | skip | life-science genomics |
| Multiple comparisons plot, significance plot with brackets and stars (2027) | done | have | brackets with stars or p values, on a new graph of the groups or one already there |
| Forest plot, Taylor diagram, Youden, Gardner-Altman, Poincare | missing | skip | niche Apps |

### Contour, heatmap, image

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Heatmap / image plot of a matrix | partial | need | made from a matrix or XYZ, colours of file heatmaps edited and saved; a new one stays in the companion file ([heatmaps.md](heatmaps.md)) |
| Contour of a matrix, colour fill | partial | need | made and drawn; a new one stays in the companion file |
| Contour lines and contour labels | partial | need | drawn on heatmaps made in Exodus; those of the file are not read |
| Contour from XYZ columns (triangulation) | partial | need | scattered points are triangulated, nothing outside their hull; a file contour of this kind is still warned |
| Colour scale | read-only | need | editing levels, palette, log levels missing |
| Colour palettes (viridis family, diverging, Origin's palettes) | read-only | need | the file's levels are drawn; choosing a palette is missing |
| Heatmap with labels, split tiles, cell borders | missing | file-only |  |
| Heatmap from XY data with binning | missing | need | follows from the 2D histogram / hexbin row |
| Polar contour, polar heatmap, ternary contour | missing | file-only |  |
| Profile plots (contour profile, image profile) | done | have | see matrix profiles |
| Streamlines, vector overlay on contour | missing | skip | fluid dynamics niche |
| Heatmap with dendrogram, correlation plot | partial | rethink | correlation matrix as colours in the inspector; not yet a graph of the project |

### Specialized, polar, ternary, flow, maps

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Polar (theta r, r theta) | read-only | need | drawn with rings and spokes; the radius axis sits along a spoke, not at Origin's side |
| Polar log radius, cropped polar | missing | file-only |  |
| Radar / spider | missing | skip | presentation chart |
| Wind rose | missing | skip | meteorology |
| Ternary (scatter, line, contour) | missing | need | warned "not decoded"; materials and phase diagrams use it |
| Smith chart | missing | skip | RF engineering |
| Nyquist plot | done | have | it is a scatter of Re against -Im; nothing special needed |
| Vector XYAM, XYXY | missing | file-only | warned today; magnetisation and flow fields in files must draw |
| Piper, Durov, Stiff, Schoeller (hydrochemistry) | missing | skip | geochemistry Apps |
| Chromaticity diagram, colour spectrum, Hansen solubility | missing | skip | Apps for narrow fields |
| Wafer map | missing | skip | semiconductor fab |
| Sankey, alluvial, chord, parallel coordinates, parallel sets, edge bundling, network | missing | skip | flow and network charts are not this audience |
| Treemap, sunburst, circular packing | missing | skip |  |
| Maps: bar / pie / tile grid / Sankey maps, shapefiles, Google Map images | missing | skip | GIS is its own tool |

### 3D

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| 3D surface (colour map, mesh, wireframe, multiple surfaces) | partial | file-only | surfaces from XYZ columns with colour map and floor ([format/graph3d.md](format/graph3d.md)); no contour lines, light or mesh |
| 3D scatter, trajectory | missing | file-only | Origin's preview is shown |
| 3D bars, stacked, floating | missing | skip | Origin's preview is shown |
| 3D waterfall, ribbons, walls | partial | file-only | drawn flat, with a warning |
| 3D vector, tetrahedral, 3D ternary surface, isosurface | missing | skip | niche |
| 3D pie, 3D wind rose | missing | skip | chart junk |
| Surface with projection contour, additional planes, double Z | missing | skip | after a 3D renderer exists |
| Interactive rotation (OpenGL) | partial | rethink | drag turns a surface, double click goes back; exported as vectors; a turned view is not saved |

### Function plots

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| 2D function plot `y = f(x)` | read-only | need | computed and drawn from the file's formula; making one is easy since `expr` exists |
| 2D parametric function | missing | need | low priority |
| 3D function and parametric | missing | skip |  |
| Simulate curve from a fit model | missing | rethink | a function plot whose formula is a fit model with typed parameters; no separate tool |

### Plot-making tools

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Plot from selected columns by designation | done | have | the plot strip with six live previews, keys 1 to 6 |
| Plot Setup dialog (pick X, Y, error per plot, layers) | partial | rethink | drag a column onto a graph; the inspector changes a plot's columns; no drag onto an axis |
| Graph Maker (drag-and-drop, grouping, panels; new in 2026) | missing | rethink | the same drag model plus a group column on the figure canvas |
| Template Library (choose a template before plotting) | missing | rethink | the plot strip shows previews in the data's own numbers; add "like Graph 3" as a seventh choice |
| Plot into an existing graph or layer | done | have | drag a column header onto a graph pane |
| Plot a selected row range | partial | need | `Plot::rows` read and drawn; the strip takes whole columns |
| Batch plotting (same graph for many books) | missing | rethink | "like this graph" applied to each selected book in one step |
| Origin's default template values | done | have | measured over 1,466 corpus graphs ([companion-graphs.md](companion-graphs.md)) |

## Graph editing

### Plots

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Select a plot by clicking the curve or the legend | done | have |  |
| Plot colour | done | have | Style tab, saved |
| Line width, dash style | done | have | saved |
| Symbol shape, size, colour, fill, edge | done | have | also the edge width of open symbols; saved |
| Transparency of lines, symbols, fills | partial | need | drawn boxes, lines and texts: set and saved; plots: in graphs made in Exodus only, because where Origin stores a plot's percentage is not decoded |
| Area fill, hatch patterns | partial | need | fill of columns, bars and boxes is set and saved; area fill and hatching are read only |
| Single point styles (Edit Point) | read-only | file-only | drawn; editing single points is rare |
| Plot group increments (colour list, symbol list, dash list) | missing | need | changing one plot of a group re-colours the rest in Origin; Exodus must keep that rule when it edits |
| Colour lists and palettes (Color Manager) | missing | rethink | a short set of palettes (Origin's default, colour-blind safe, greys) chosen in the graph inspector; no colour manager window |
| Colour-blind-friendly default palette (2024b) | missing | need | offer it as a palette; keep Origin's default for new graphs so files look alike |
| Change the plot type of an existing plot | done | have | Style tab, saved |
| Show / hide a plot | done | have | inspector list and plot menu, saved |
| Delete a plot | done | have | Delete key or Hide Plot; Save hides the curve, or removes it where it cannot be hidden; refused for a layer's only plot |
| Add a plot to a layer (Layer Contents, drag a column) | done | have | drag a column onto the graph; saved |
| Reorder plots (draw order) | done | have | saved where the two curves' own records allow it, else refused with the reason |
| Change a plot's data columns | done | have | X, Y and y error step through the sheet's columns; saved; refused with x error bars and fits |
| Plot row range edit | missing | need |  |
| Group / ungroup plots | missing | rethink | grouping only matters for increments; show it as a toggle in the inspector |
| Skip points, speed mode for huge plots | missing | rethink | draw every point fast instead (decimation per pixel column keeps the envelope); no lossy mode to remember |
| Error bar style (caps, width, direction, colour) | partial | need | colour, width and cap set and saved; direction read-only |
| Box chart options (percentiles, whisker rule, mean, notch, data overlay) | partial | need | rule stored in the file not decoded |
| Histogram bin options | missing | need | with the histogram |
| Label data points from a column (Data Labels) | partial | need | in graphs made in Exodus |
| Plot Details dialog | missing | rethink | the inspector shows the selected thing's properties in place, live, undoable; no modal tree of tabs |
| Object Manager panel (list of layers and plots, show / hide) | done | have | the inspector lists layers, plots and hidden plots |
| Set Plot Attributes by label rows (colour by a column's comment, 2024) | missing | need | low priority; part of mapping |

### Axes

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Range From / To, typed or by dragging an axis end | done | have | saved into the file |
| Zoom rectangle, reset | done | have | Option-drag, double-click; undoable |
| Rescale to data (Ctrl-R) | done | have | button and context menu; no key |
| Rescale modes (Normal, Auto, Fixed, Manual, margin %) | missing | file-only | read so ranges stay as Origin shows them; Exodus's own rule is "range follows data until typed" |
| Major step, minor count | done | have |  |
| Major ticks by count, anchor tick, first tick | missing | rethink | one Step field plus "at nice numbers" covers it; read and keep Origin's settings |
| Scale Linear, Log10, Ln | done | have |  |
| Scale Log2, Probability, Reciprocal | partial | need | drawn; offered only when the axis already has one |
| Scale Probit, Logit, Offset Reciprocal, Weibull, custom formula | missing | file-only | the reader refuses an unknown scale code today ("graph not decoded"); draw them at least |
| Reverse axis | done | have | button and context menu, saved |
| Axis breaks (several, break symbol, scale per segment) | partial | need | drawn; added and removed in the inspector and saved; no break symbol or per-segment scale editing |
| Axis position: frame, at a value, offset | read-only | need |  |
| Opposite axes (top, right) on / off | done | have | saved |
| Tick direction, length, width; axis line colour and width | done | have | saved |
| Tick label font, size, colour, rotation, offset | partial | need | font (Arial, Times New Roman), size, colour and angle are saved; the offset is read only |
| Number format: decimal, scientific, engineering, thousands, decimals, prefix / suffix, factor | partial | need | all but prefix and suffix, saved; the factor only where the file has its object |
| Tick labels from a column, tick-indexed labels, categories | read-only | need |  |
| Tick label table (rows under the axis, 2020b) | missing | file-only |  |
| Date / time axis | done | have | calendar steps |
| Special ticks (a labelled tick at a chosen value) | missing | need | low priority; marking a transition temperature |
| Grid lines major / minor, line at zero | partial | need | major and minor with style and colour, saved; line at zero missing |
| Reference lines at values or statistics with fill between (2020+) | partial | need | at a typed value, or a plot's mean, median, mean plus or minus SD; saved like any line; no fill between |
| Axis title: edit text | done | have | inspector or double-click |
| Axis title size, colour, offset | partial | need | size and colour are saved; offset is read only |
| Axis title from column long name and units (`%(?Y)`) | done | have | new graphs; file titles keep their substitution |
| Linked axes between layers (Origin's link by formula) | partial | file-only | 1:1 X links are read, written and followed; other links are not; Exodus's own Link X spans graphs |
| Link X across graphs | done | have | Origin cannot link axes across graph windows |
| Axis dialog (tabbed, apply to all layers) | missing | rethink | the axis inspector with an "all axes like this" action |
| Arrows at axis ends | missing | skip | rare in papers |

### Layers and page

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Layer frame position and size | done | have | typed in the inspector, saved |
| Add / delete layers, add linked right Y or top X layer | partial | need | linked right Y layers and insets are added, layers deleted (in a file graph only the last); no top X layer, no empty layer |
| Insets (small layers) | done | have | Add Inset, moved and resized by its frame, saved; a box dragged over points sets its X range, else where the curves change most |
| Layer Management dialog (arrange M x N, gaps, sizes) | partial | rethink | columns and gap are chosen when a figure of panels is made; a typed panel size is taken by its column or row; no rearranging later, no numeric dialog |
| Merge Graph Windows | done | have | choose graphs in the sidebar, Combine into One Figure; a new graph, the originals stay; no layout page or 3D graph |
| Extract layers to new graphs | missing | rethink | drag a panel out of the canvas |
| Swap layers (2025) | missing | rethink | drag panels |
| Clip data to the frame | missing | file-only |  |
| Layer background, frame colour | missing | file-only |  |
| Page size, orientation, units | done | have | in mm, with journal widths; objects attached to the page scale with it, text keeps its size |
| Page background colour, gradient | missing | file-only | page drawn white; draw the stored colour |
| Dark-mode page export (2024) | missing | skip | figures for papers are on white |
| Graph protection (2025b) | missing | skip | single-user tool; undo covers mistakes |

### Legend and colour scale

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Legend drawn with samples | done | have |  |
| Legend: edit text, move, resize, frame, font size | partial | need | text, drag, size and delete are saved; no frame editing |
| Update legend from plots (auto legend) | done | have | Regenerate Legend, saved |
| Legend substitutions (`%(1)`, `@LL`, `@LC`) | partial | need | `\l(n) %(n)` handled; more `@` forms to decode |
| Legend in several columns, reversed order | missing | need |  |
| Second legend in a layer | missing | file-only | warned today |
| Bubble size legend | missing | file-only |  |
| Colour scale: edit levels, title, position | read-only | need |  |

### Text and annotation

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Text labels drawn with rich text escapes | done | have | sub, super, Greek, bold, italic, symbol font |
| Insert, edit, move, delete text labels | done | have | saved; refused where the file holds no text to copy |
| Text font, size, colour, rotation, frame, background | partial | have | font (Arial, Times New Roman), size, colour, box and quarter turns are saved |
| Rich text toolbar | missing | rethink | type `\+(2)` or use shortcut keys on a selection (Cmd-= superscript); show the escapes as their result while editing |
| LaTeX labels (built-in since 2023b, math escape 2025) | partial | need | `\q(...)` drawn; LaTeX objects warned; a small TeX-math subset drawn by the plot crate is enough |
| Dynamic text: `%(...)`, `$(...)`, text linked to a cell value | partial | need | some substitutions filled on read; fit values in a label are common |
| Panel letters (a), (b) (Add Panel Labels) | partial | need | automatic on figures made as panels; no command for a graph already there |
| Date / time stamp, page title | missing | skip |  |
| Unicode input, vertical writing | done | have | system input methods; vertical text skip |
| Sticky notes on windows (2027) | missing | skip | notes windows cover it |
| Graph Notes (2024b) | missing | file-only |  |

### Drawing objects

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Lines, arrows, rectangles, ellipses: drawn | done | have |  |
| Draw lines and arrows | done | have | keys and menu; saved, also in files that hold no line yet; refused for the program versions whose record was never seen |
| Draw rectangles, ellipses, polygons, polylines, freehand, arcs, curved and elbow arrows | partial | need | rectangle and ellipse done; the rest skip until asked |
| Brackets, asterisk bracket with stars (2025b) | partial | need | made from a group comparison, also onto a graph already there; not drawn by hand, and brackets stored by Origin are not drawn |
| More shapes (triangle to dodecagon, parallelogram, rounded rectangle, 2025b) | missing | skip |  |
| Polygons and polylines: drawn | read-only | file-only | drawn and kept; they cannot be selected yet |
| Move, resize, delete objects | done | have | saved |
| Align, distribute, group, z-order | missing | need | align and group first |
| Attach to page, layer or axis scale | read-only | file-only | `Anchor` read; keep it on edit |
| Object properties dialog | done | have | in the inspector: colour, width, dash, arrow heads, fill |
| Snap to grid, guides | partial | have | snaps to the frame and other objects while drawing and moving |
| Programming control (a script on an object, buttons) | missing | skip | LabTalk; draw the object, never run the script |
| Embedded PNG pictures | read-only | have |  |
| Embedded EMF, BMP, DIB, SVG pictures | missing | file-only | warned today |
| Insert an image or SVG into a graph | missing | need | low priority |
| Worksheet table on a graph | read-only | file-only | drawn, and follows the cells of its workbook |
| OLE objects (Word equation, Excel range) | missing | file-only | draw the stored preview |

### Styles, themes, templates

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Copy Format / Paste Format (all styles, or one kind) | partial | rethink | Match others copies a plot's style to the selected plots; nothing for axes or graphs |
| Theme Organizer, graph themes (`.oth`) | missing | rethink | named styles kept in one plain text file, applied by picking from a list of the user's own graphs |
| System theme for all new graphs | missing | rethink | "new graphs look like Graph 3" as one preference |
| Save as template / apply template (`.otpu`) | missing | rethink | "like this graph": take layout, axes and styles from any graph in any open project, map its plots to the new data |
| Graph Styles (2025) | missing | rethink | same as above |
| Template Center (online) | missing | skip |  |
| Set as default (Origin's Set Graph Defaults) | missing | rethink | one preference, same mechanism |

### Exploring data on a graph

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Data reader (value of a point) | done | have | hover a point for trace, row and source values |
| Screen reader (value at the pointer), crosshair, vertical cursor | missing | need | value at the pointer in axis units, with a crosshair |
| Distance, slope, angle annotations (2026b) | missing | need | low priority; a two-point readout covers most |
| Select points by click, drag box, Shift / Cmd | done | have |  |
| Selected points highlight rows in the sheet and in other graphs | done | have | both directions; Origin's Data Highlighter came in 2020 |
| Data Selector (range markers for analysis) | partial | rethink | a drag selection feeds fits and shows area, centroid and width; not every analysis |
| Mask points from the graph | done | have | from a data point's menu |
| Remove bad points | missing | rethink | masking with an undo is safer than deleting data |
| Data Slicer, filter plots on the graph (2025) | missing | rethink | the sheet's live row filter drives the plots; no second filter on the graph |
| Zoom, pan, scale-in, enlarger, magnifier tools | partial | have | pinch, Cmd-scroll, Option-drag, page zoom; no tool modes |
| Zoom region to a new graph or inset | partial | need | a box dragged over points, then Add Inset; no new graph from a region |
| Gadgets (Quick Fit, Integrate, Statistics, Differentiate, FFT, Cluster, Rise Time, Intersect, Quick Peaks, Profile, Data Extraction) | partial | rethink | selected points show numbers and can be fitted; no other region tools |
| Gadgets stored in a file (ROI rectangles on graphs) | missing | file-only | a QuickFit gadget in a file is not drawn today |
| Graph animation, Movie Creator | missing | skip |  |
| Trendline mini toolbar (2025b) | partial | have | the fit chips on a selected plot do the same in one click |

## Analysis

### Mathematics

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Set Column Values | done | have | see Worksheet |
| Set Cell / Matrix Values | read-only | need | cell formulas are read and recomputed; neither cells nor matrices can be set |
| Simple Column Math, Simple Curve Math (add, subtract, multiply curves on a common X) | partial | rethink | formulas for same-row math; Process subtracts and divides curves with different X; no adding or multiplying of them |
| Normalize (range, max, by reference, by group) | partial | have | maximum, range, area, value at X, Z score; not by group |
| Interpolate / extrapolate 1D (linear, spline, B-spline, Akima) | partial | need | Process: linear, monotone, natural spline, Akima; no B-spline, no extrapolation there |
| Trace interpolation, find Y from X, find X from Y | partial | need | `interp()` in formulas gives Y from X; no X from Y and no readout on the graph |
| 2D / 3D interpolation, Z from XY | missing | need | low priority; with XYZ gridding |
| Differentiate (derivative of a curve, with smoothing) | done | have | Process: central differences or Savitzky-Golay |
| Integrate a curve (area, cumulative) | done | have | Process writes the running integral; selected points show the area |
| 2D volume integration, surface area (Pro) | missing | skip |  |
| Polygon area | missing | skip |  |
| Average multiple curves (on a common X) | done | have | mean and SD on one grid |
| Subtract reference data, subtract straight line | done | have |  |
| Translate vertical / horizontal, multiply by a constant | missing | rethink | `Plot::y_offset` for display; a formula for data |
| Reduce XY data (by group, every n, even X) | partial | need | every nth row or the mean of n; interpolation onto an even grid; not by group |
| Matrix inverse, matrix analysis | missing | skip |  |
| Equation solver, optimization solver, Monte Carlo (Pro) | missing | skip | general numerics, not plotting |
| Propagation of error (Pro App) | missing | need | low priority; formulas could carry uncertainty through with the existing symbolic derivatives (`expr::deriv`) |
| Tangent, curvature, level crossing, Tafel (Apps) | missing | skip | narrow Apps |

### Fitting

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Fit a selected plot from the inspector | done | have | the fit card |
| Linear fit with full statistics | done | have | NIST StRD checked |
| Linear fit with fixed intercept or slope | done | have | type a value, it is locked |
| Polynomial fit, chosen order | done | have |  |
| Multiple linear regression (several X columns) | partial | need | `linear_fit` takes any number of columns; no UI |
| Linear fit with X errors (York), Deming, orthogonal regression (Pro) | missing | need | physics data often has X errors |
| Robust regression (Pro) | missing | skip | rare in this audience |
| Nonlinear fit, Levenberg-Marquardt | done | have | MINPACK-style; honest termination states |
| Built-in models: ExpDec1, ExpDec2, Gauss, Lorentz, Boltzmann, Allometric (power) | done | have | eight chips plus Custom |
| Origin's function library (about 200: Voigt, PseudoVoigt, Pearson VII, Asym2Sig, LogNormal, GaussAmp, Hill, DoseResp, Sine, Rational, Hyperbola, ExpGrow, Logistic, Michaelis-Menten...) | partial | need | 20 built in, twelve of them under "More..." with Origin's names and parameters; Pearson VII, Asym2Sig and rational functions are missing |
| Custom formula model with analytic Jacobian | done | have | better than Origin's numeric derivatives |
| Fitting Function Builder / Organizer (`.fdf` files, categories) | missing | rethink | a typed model saved with a name in the user's model list; no organizer window, no files to manage |
| Fit functions in Origin C or Python, fit with ODE or integral | missing | skip | needs a code runtime; out of scope |
| Start values, lock (fix) parameters | done | have |  |
| Automatic start values (Origin's parameter initialization code) | done | have | per built-in model, e.g. peaks from the data's extremum |
| Parameter bounds (lower, upper) | done | have | on the fit card; the report says when a value sits at a bound |
| Linear constraints between parameters, derived parameters | missing | need | low priority; derived values with propagated error matter (FWHM from w) |
| Weights: none, instrumental 1/sigma^2 | done | have |  |
| Weights: statistical, direct, arbitrary column | partial | need | statistical and direct are on the card; any other column is not |
| Fit on selected points | done | have |  |
| Fit on a typed X range | done | have |  |
| Masked points excluded from fits | done | have | the report says how many were left out |
| Residual plot | done | have |  |
| Residual analysis plots (histogram, normal probability, vs order, lag) | missing | need | low priority |
| Fit report (parameters, SE, t, p, CI, covariance, correlation, R^2, adj R^2, RSS) | done | have | rounding by the error's second digit; every digit on hover |
| Confidence and prediction bands on the graph | done | have | saved with the fit; a prediction band needs an unweighted fit |
| Find X / find Y from the fit curve | missing | need | standard-curve reading |
| Global fit with shared parameters over several datasets (Pro) | done | have | every plot of the layer; "share" per parameter |
| Fit several plots one by one with one model (batch) | partial | need | every plot of the layer, results in a workbook; no choice of a subset |
| Concatenate / replicate fit | missing | rethink | the global fit with every parameter shared |
| Implicit fit (circle, ellipse; Pro) | missing | skip | rare |
| Surface fit, XYZ and matrix (Pro) | missing | need | low priority; 2D Gaussian spots |
| Orthogonal distance regression (Pro) | missing | need | with the X-error row above |
| Fit compare: two models on one dataset, one model on two datasets; rank models by AIC, BIC, F-test (Pro) | partial | rethink | AIC and BIC on the card, and the F-test against the previous model after a switch; two datasets are not compared |
| Recalculate fit when data change (Auto, Manual) | partial | rethink | marked stale; no automatic refit |
| Fit results saved into the project as Origin's report sheet | partial | need | a workbook with parameters, curve and residuals, not Origin's report tree |
| Fits stored in the file read back as fits | partial | file-only | those made in Exodus come back live; Origin's own reports are read for link cells only |
| Simulate curve from a model | missing | rethink | function plot with a model (Graph types) |
| Dose-response, IC50 / EC50 lines, enzyme kinetics, standard curve (Pro, life science) | missing | skip | life-science GUI mode; the Hill model in the library covers the fit |
| Fit ODE, piecewise fit, sequential fit, neural network regression (Pro Apps) | missing | skip |  |
| Quick Fit gadget | done | have | the fit card on selected points |

### Peaks and baseline

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Peak Analyzer wizard (goals: integrate, find, subtract baseline, fit) | partial | rethink | the Peaks tab: baseline, peaks, fit and residuals live on the graph; its choices are not saved with the project |
| Baseline: anchor points by hand, end points, 2nd derivative, ALS / arPLS, XPS (Shirley, Tougaard), rubber band | partial | need | constant, line, anchors dragged on the graph, polynomial, ALS, arPLS, rubber band, Shirley; no Tougaard |
| Subtract baseline into a new column | done | have |  |
| Peak finding: local maximum, window search, 1st / 2nd derivative, residual method | partial | need | maxima by prominence in units of the noise, added and removed by hand; dips and shoulders are engine only |
| Peak integration: area, height, centroid, FWHM, % area | partial | need | position, height, area, FWHM of fitted peaks; centroid and area of a selected range; no % area |
| Multiple peak fit (Pro): several peaks of one function, shared widths, fit baseline with the peaks | done | have | baseline fitted with the peaks, shared widths, held values, bounds; checked against SciPy |
| Per-peak function (mix Gauss, Lorentz, Voigt) | done | have | Gauss, Lorentz, Voigt, pseudo-Voigt |
| Fourier self-deconvolution, 2D peak analysis, XRD analysis Apps (Pro) | missing | skip | specialist Apps |
| Batch peak analysis over many spectra | missing | need | with batch fitting |
| Align peaks (App) | missing | skip |  |
| Pick peaks reported in the file (Origin's peak reports) | missing | file-only | report trees of peak fits are among the muted links |

### Signal processing

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Smoothing: Savitzky-Golay | done | have | live preview, checked against SciPy |
| Smoothing: adjacent average, percentile, FFT filter, LOWESS / LOESS, binomial | partial | have | moving average, median, LOWESS, low pass; percentile is engine only; no binomial |
| FFT, IFFT (amplitude, phase, power; windows) | partial | need | amplitude and power density with windows; phase and IFFT are engine only |
| FFT filters: low, high, band pass, band block, threshold | partial | need | low pass; the others are engine only |
| Convolution, deconvolution | missing | need | engine only |
| Correlation (cross, auto) | missing | need | engine only |
| STFT, 2D FFT, IIR and FIR filter design, Hilbert, envelope, decimation, coherence (Pro) | partial | need | 2D FFT power of a matrix only; signal processing is in scope |
| Wavelets: CWT, DWT, denoise (Pro) | missing | skip |  |
| Rise / fall time gadget | missing | skip |  |
| SNR, power spectral density, EMD, ICA, DTW, rainflow (Pro Apps) | missing | skip |  |

### Data manipulation and time series

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Sort | done | have | see Worksheet |
| Frequency count, discrete frequency, 2D frequency (binning) | partial | need | histogram bins and counts only |
| Data binning by X with mean / sum per bin | missing | need | low priority |
| Moving average | done | have | in Process; not a formula function |
| Time series tools: decomposition, ARIMA, stationarity, time series pivot (2025) | missing | skip | econometrics |
| Text to columns, Flash Fill, Smart Formula (2025 to 2026) | missing | skip | spreadsheet cleaning; do it before import |
| Mirror columns / sheets (2026b) | missing | rethink | a column reference in a formula already mirrors without copying |
| Add columns to many sheets at once (2026b) | missing | skip |  |

## Statistics

Origin has most basic tests; OriginPro adds the rest. Statistics, signal and peak analysis,
quality control and image processing have been in scope since 2026-12-27.

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Descriptive statistics of a selection (N, missing, mean, SD, SE, min, max, sum, median) | done | have | live in the inspector, compensated sums; Origin writes a report sheet |
| More descriptive values: quartiles, IQR, skewness, kurtosis, CV, mode, geometric mean, CI of mean | done | have | in Describe |
| Statistics on Columns / Rows written to a sheet | partial | need | columns through Add to project; rows are engine only |
| Graphical Summary (2026) | missing | skip | a dashboard of the inspector's numbers |
| Statistics by group (a group column) | done | have | Describe with a column of group names |
| Correlation coefficient: Pearson, Spearman, Kendall, partial (Pro) | partial | need | Pearson, Spearman, Kendall and a matrix; no partial correlation |
| Normality tests: Shapiro-Wilk, Kolmogorov-Smirnov, Lilliefors, Anderson-Darling, D'Agostino | done | have | [statistics.md](statistics.md) |
| Outlier tests: Grubbs, Dixon Q | done | have | in Describe |
| Distribution fit (Pro) | missing | need | only the normal Q-Q plot and tests |
| One-sample, two-sample (Student, Welch), paired t-test | done | have | Welch first; the checks stand beside the result |
| t-test on summarized data, t-tests on rows (Pro) | missing | skip |  |
| Variance tests (chi-square, F), equal variance (Levene, Brown-Forsythe, Bartlett) | partial | need | F, Levene, Brown-Forsythe, Bartlett; no chi-square test of one variance |
| One / two proportion tests, Poisson rate, chi-square goodness of fit, contingency chi-square, Fisher exact (Pro) | partial | need | goodness of fit, contingency chi-square and Fisher exact; no proportion or Poisson tests |
| One-way ANOVA (with Welch) | done | have | with pairwise comparisons |
| Two-way ANOVA | done | have | type III, unbalanced data |
| Three-way, repeated measures, MANOVA, ANCOVA, linear mixed effects (Pro) | partial | need | one-way repeated measures; the others need a linear model engine |
| Means comparison: Tukey, Bonferroni, Holm, Dunnett, Games-Howell, Scheffe, Fisher LSD | done | have | feeds the significance brackets |
| Nonparametric: Mann-Whitney, Wilcoxon signed rank, Kruskal-Wallis, Friedman, sign test, 2-sample KS, Mood's median (Pro) | partial | need | all but Mood's median; exact p with ties |
| Significance plot from test results (2027) | done | have | a new graph, or brackets on a graph already there |
| General linear regression, best subset, logistic, Poisson, probit regression (Pro) | missing | need | multiple linear regression is engine only |
| PCA (Pro) | partial | need | loadings, scores and a graph; no biplot |
| Cluster analysis (k-means, hierarchical), discriminant analysis, PLS, factor analysis (Pro) | partial | need | k-means only |
| Decision tree, random forest, SVM, other machine learning Apps (Pro) | missing | skip |  |
| Survival: Kaplan-Meier, Cox, Weibull, life data, reliability (Pro) | partial | need | Kaplan-Meier and log-rank; no Cox, Weibull or reliability |
| ROC curve (Pro) | done | have | with DeLong interval |
| Power and sample size (Pro) | missing | need | no tool for planning a comparison |
| SPC, control charts, process capability, Gage R&R, acceptance sampling (Pro) | partial | have | control charts and capability; no attribute charts, gauge study or acceptance sampling |
| Design of experiments, Taguchi, Monte Carlo (Pro) | missing | skip |  |
| Stats Advisor, Stats GUI mode, Life Science GUI mode (Western blot, qPCR) | missing | skip | different products in one installer |
| Analysis reports as hierarchical report sheets | partial | file-only | trees read for link cells; draw them as tables, write them for fits (Fitting) |
| Recalculate an analysis when its data change (green lock) | missing | rethink | see Rethinks, "Live results instead of Recalculate modes" |

## Image

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Image windows in a project (image data mode of a matrix) | done | have | the stored picture, kept on save |
| Import images (PNG, JPG, TIFF, BMP, GIF frames, DICOM, FITS, GeoTIFF) | partial | have | PNG, JPG, TIFF through the system's ImageIO; the others skip |
| Image plot with real axes (pixel size, origin) | partial | have | a matrix is drawn as a picture over its axis values; pixel size can be typed for a matrix made here |
| Line profile across an image or matrix, ROI profiles | done | have |  |
| ROI tools, ROI statistics, ROI manager (2023b+) | partial | rethink | drag a box: mean, sum, spread, area and histogram in the inspector; no list of regions |
| Adjust: brightness, contrast, gamma, levels, histogram equalization, invert, hue, saturation | missing | need | image processing is in scope; nothing to set levels with |
| Conversion: grayscale, binary, threshold, RGB split / merge (Pro) | partial | have | threshold, fixed or by Otsu; no colour channels |
| Geometric: crop, rotate, flip, resize, shear, trim | partial | have | crop, quarter turns, flips, bin; values are never interpolated |
| Spatial filters: average, Gaussian, median, edge, sharpen, unsharp mask, user filter | partial | have | the three that smooth, equal to SciPy to the last digits, gaps included; no sharpening |
| Arithmetic: image math, background subtraction, morphological filters, pixel logic (Pro) | partial | have | plane and rolling ball background, subtract and divide by another matrix |
| Object counting, particle analysis, brain atlas, NIfTI, video data Apps (Pro) | partial | have | connected objects with area, centre, diameter, mean; the rest skip |
| Image histogram, image information | done | have | of the region or the whole picture |
| Digitizer: extract data points from a picture of a graph | missing | need | reusing old published figures is common; calibrate two points per axis on a pasted image, click or auto-trace curves |

## Export and publishing

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Export a graph as PNG | done | have | from the window and `--png`; journal widths, 600 dpi default |
| Export as SVG | done | have | from the window and `--svg`; text stays text |
| Export as PDF with embedded fonts | done | have | desktop, from the window |
| Export as TIFF (journals still ask for 300 to 600 dpi TIFF) | done | have | desktop, uncompressed |
| Export as EPS | missing | skip | PDF replaced it; EPS cannot hold transparency |
| Export as EMF / WMF | missing | skip | Windows Office formats; reconsider with the Windows build |
| Export as JPG, BMP, GIF, TGA, PCX, PSD, CGM, AI, DXF | missing | skip | lossy or obsolete for figures |
| Transparent background (PNG, TIFF; 2024b) | done | have | a switch in Export, also for SVG and PDF |
| Size, DPI and margins of an export (Export Graph Advanced) | done | have | journal widths or custom, with pixel size and smallest text in pt |
| CMYK colour space | missing | skip | journals convert themselves today |
| SVG text as outlines, interactive SVG with tooltips (2024b) | missing | skip | outlines break editing in Illustrator; tooltips are web, not paper |
| Batch export of every graph | partial | need | command line only |
| Copy Page (graph to the clipboard as PDF and PNG) | done | have | Copy Graph |
| OLE embedding of a live graph in Word / PowerPoint (edit in Origin from Office) | missing | skip | Windows COM; copy as PDF is the portable form |
| Send Graphs to PowerPoint / Word / OneNote (Apps) | missing | rethink | export the selected graphs as one PDF or as numbered PNGs in a folder; drag a graph tab into Keynote |
| Graph Publisher App | missing | rethink | the journal-width export above |
| Layout page (graphs, sheets, text on one page) | partial | rethink | live graphs, pictures and texts, export, text edits saved; no new pages, placed graphs cannot be moved, no sheets |
| Layouts stored in files | partial | file-only | they open ([format/layout.md](format/layout.md)); EMF pictures show as a named frame |
| Export a sheet, report or note as PDF / HTML / MHTML | missing | skip | print to PDF |
| Report table copied as HTML (2027, for AI tools) | missing | skip | Copy gives TSV |
| Slide show of graphs | missing | skip |  |
| Movie creation, animated GIF | missing | skip |  |
| Print a graph | missing | rethink | system print from the PDF |

## Programming and automation

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| LabTalk scripting, Script and Command windows | missing | skip | a second programming language for one-off tasks; Exodus's one-off tasks are formulas and direct manipulation |
| LabTalk scripts stored in a project (buttons, object scripts, `.ogs` notes) | missing | file-only | keep, show as text, never run |
| Origin C (compiled C dialect, NAG library) | missing | skip |  |
| Embedded Python (3.14 in 2027), originpro package, Python Console | missing | rethink | Exodus stays a tool, not a runtime: a documented command line plus a plain-text project sidecar let any Python script drive it from outside |
| Python in column formulas, fitting functions, import filters | missing | skip | the formula language covers formulas; typed models cover fits |
| X-Functions (hundreds of named operations with generated dialogs) | partial | rethink | the command line has `--svg`, `--png` and `--csv` only |
| X-Function Builder, HTML dialogs, Developer Kit | missing | skip |  |
| Code Builder IDE | missing | skip |  |
| COM automation server, DDE, Orglab, OriginExt | missing | skip | Windows-only plumbing |
| R console, Rserve, MATLAB console, Mathematica link, LabVIEW VIs | missing | skip |  |
| Apps from the File Exchange, App Center, Apps Gallery | missing | skip | a store inside the app; the useful Apps are rows of this list |
| Batch processing with an analysis template over many files (summary sheet) | missing | rethink | command line: `exodus apply <project-with-analysis> <data files...>` writes one project or table per file; in the app, drop files onto a book that has an analysis |
| Analysis templates (`.ogwu` with report sheets) | partial | rethink | re-import replaces the data and live formulas follow; fits are only marked stale |
| Auto import on folder change (2024b) | missing | rethink | single files are checked when the app becomes active; folders are not |
| Scripted offscreen UI driving | done | have | `exodus --script` (a test tool) |
| Headless export of every graph | done | have | `exodus --svg`, `--png` |
| Plain-text format for graphs made in Exodus | done | have | `.exodus-graphs`, fully round-tripped over the corpus |

## App and UI

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Project Explorer tree | done | have | browse, fold, open, drag into panes, rename, move, delete, new folder |
| Project Browser search and bulk rename (2025b) | partial | need | search is done; no bulk rename |
| Find in project, Find in project files (2026, F3) | partial | need | Cmd-F searches names, labels, cells, notes and graph texts of one project; not other files or matrix values |
| Window switcher with thumbnails (Ctrl-Tab, 2025b) | partial | have | Ctrl-Tab moves focus between panes; folders show windows side by side |
| MDI child windows, cascade, tile, floating windows (2023b) | done | have | desktop view with floating windows, or a grid of panes ([folders.md](folders.md)) |
| Duplicate a window (Ctrl-drag, Window > Duplicate) | partial | need | workbooks and graphs; not matrices or notes |
| Rename a window | done | have | in the tree |
| Window states: hidden, minimized | partial | file-only | hidden windows read; keep the state |
| Object Manager (list, tree view of operations, 2027) | partial | rethink | the inspector lists layers; analyses belong next to their data in the inspector, not in a fourth panel |
| Mini toolbars on every selection (2017+) | missing | rethink | the inspector follows the selection; a mini toolbar repeats it under the pointer |
| Toolbars (Standard, Graph, 2D, 3D, Format, Style, Tools, Mask, Arrange, Object Edit) | missing | rethink | no toolbars: the inspector, keys and the context menu |
| Context menus on graphs, tree, tabs | done | have | tree, sheets, tabs, page, plot, axis, text, legend, note |
| Search box over menus, toolbars and Apps (2025b) | partial | rethink | the system Help search finds menu items; a command palette (Cmd-K) over every action is the better form |
| Customizable menus, toolbars and shortcut keys (2025b) | missing | skip | Mac conventions and a short shortcut list are enough |
| Keyboard shortcut list | done | have | the Guide (`?`) |
| Repeat last action (2026) | missing | need | low priority |
| Tooltips on controls | partial | need | toolbar actions and many disabled choices have one; some editors only short labels |
| Status bar hints | done | have |  |
| Messages Log, Results Log | partial | rethink | the Project Report lists what was not read; undo names each step |
| Reader warnings: what the file holds that is not shown | done | have | Origin has no equivalent; Exodus says what it left out |
| Dark mode (2024) | done | have | chrome follows the system, the page stays paper-white by design |
| Light and dark, Reduce Motion respected | done | have |  |
| GUI modes: Default, Stats, Life Science, Compact (2025b to 2027) | missing | skip | one interface |
| Learning Center, Origin Central, sample projects | missing | skip | a short help page is enough |
| Preferences (Options dialog: fonts, numeric format, page, paths, open / close) | missing | need | few: default font, number display, new-graph look |
| Units of the page (inch, cm, mm, points) | done | have | mm |
| Recent files dialog (Ctrl-F11) | done | have | system Open Recent |
| High-DPI | done | have | Retina throughout |
| Localization (German, Japanese, Chinese UI) | missing | skip | English UI; text input in every script works |
| Accessibility (VoiceOver) | missing | need | low priority; a drawn UI needs an accessibility tree |
| Speed: open, scroll, zoom, recompute | done | have | 1M-row sheets, 120 Hz glides, measured in [motion.md](motion.md) |
| Undo depth across every kind of edit | done | have | one stack for sheet, graph and fit steps |

## Collaboration, platform and other

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Origin Viewer (free, Windows) | done | have | Exodus is a free native viewer that also edits |
| Cloud: open and save projects on OneDrive, Google Drive, SharePoint, cloud file locking (2024b to 2025) | partial | have | iCloud Drive, Dropbox and others are folders on a Mac; the on-disk change check prevents overwriting a synced edit |
| Google Sheets connector, web connectors | missing | skip |  |
| Real-time co-editing | missing | skip | Origin has none either |
| Project audit log, project history | missing | rethink | the edit journal could give a readable history |
| Password protection | missing | skip |  |
| Licensing: node-locked, concurrent, dongle, student, academic, commercial | missing | skip | Exodus has no licence server by design |
| Origin vs OriginPro split | missing | skip | one product |
| Windows, Linux, Mac | partial | need | Mac, web, and Windows as tested by scripts; no Linux |
| Opening files from newer Origin versions (Origin 2023 stopped writing `.opj`) | done | have | every `.opju` of the corpus opens; records the reader does not know are kept as bytes |
| Deterministic output (same SVG and bytes on every machine) | done | have | Origin's exports differ by machine fonts and DPI |
| No locale in numbers | done | have | Origin follows Windows regional settings for decimal commas |

## Rethinks worth doing

Places where Exodus can be clearly better than Origin, not just equal.

**Origin's own thumbnail as the fallback (done).** A graph Exodus cannot draw shows the preview
stored in the `.opju`, marked as Origin's. Of 4 109 graph windows in the corpus 3 072 are drawn
faithfully, 187 with stand-ins, 720 with parts left out and 130 not at all: 101 of those show the
thumbnail, 29 (`.opj` and five old `.opju`, which store none) show the reason. Thumbnails are
200 px.

**The inspector instead of dialogs.** Origin edits a graph through Plot Details, the Axis dialog,
Layer Contents, Plot Setup, Object Properties and a mini toolbar, each modal or semi-modal, each
with an Apply button and its own idea of scope. Exodus's inspector follows the selection: click
a plot, an axis, a text, and its properties are there, live, every change one undo step. Origin
needs "Apply to all layers" checkboxes; Exodus needs a selection of several things and the same
inspector. Keeping this discipline as styles, legends and texts arrive is the most important
design decision on the graph side.

**Saves that prove themselves.** Origin writes the whole file and hopes. Exodus writes only
the records an edit touches, reads the result back, compares it with the window and refuses
with a reason what it cannot write. No other tool that touches `.opju` does this. Every new
editable feature should arrive with its writer and its read-back proof, so "exodus saved it"
stays a sentence a scientist can rely on.

**Live results instead of Recalculate modes.** Origin has Auto, Manual and None per operation,
green and yellow lock icons, and a Recalculate button, because its analyses are copies with
links. Exodus can keep one dependency graph: column formulas, cell formulas, fits, statistics
and filters are functions of their inputs and recompute when the inputs change, at the speed
the worksheet already shows. A result that cannot be recomputed (a fit that no longer converges)
says so on the spot. Nothing to lock, nothing to remember to refresh.

**Formulas as the one mechanism for data preparation.** Normalize, Simple Column Math, Fill with
row numbers or random values, Subtract Reference, Translate, Moving Average: each is a dialog in
Origin that writes numbers and forgets how. In Exodus each can be a preset that writes a
visible, stored formula (`(col(B) - min(col(B))) / (max(col(B)) - min(col(B)))`). The result
says how it was made, survives a change of the source data, and needs no dialog of its own.

**"Like this graph" instead of templates, themes and Copy/Paste Format.** Origin has three
overlapping systems: templates as `.otpu` files, the Theme Organizer, and Copy Format / Paste
Format. All three answer one wish: make this look like that. Exodus can treat a look as a value
taken from any graph in any open project: apply it to a selection of graphs, use it for a new
plot, or set it as the default for new graphs. Named looks can live in one plain text file. No
template folders, no theme dialog.

**One figure canvas for multi-panel figures.** Papers need panels: (a) to (f), aligned frames,
shared axes, one font size, a fixed width in millimetres. Origin gets there through Merge Graph
Windows, Layer Management, Arrange Layers, Layout pages and Add Panel Labels, each with its own
dialog and none aware of the journal. A canvas where graphs are dropped as panels on a grid, with
aligned frames, automatic letters, and a width set to the journal column, replaces five features
with one and produces the figure people actually submit.

**Export for the journal, not by DPI (done in part).** Export takes a journal width and shows
the smallest text in points. Still open: a warning when a label gets too small or two colours are
hard to tell apart.

**A peak workspace instead of the Peak Analyzer wizard (done).** Baseline, peaks, fit and
residuals are on the graph at once. Still open: saving its choices with the project.

**Fit comparison without a comparison tool (done).** After a model switch the fit card shows AIC,
BIC and the F-test against the previous model.

**Masks and filters that never lose data.** Masks are read, set and saved. The other half is a
row filter stored in the file, starting with reading Origin's own, which plots in a file depend on.

**Drag instead of Plot Setup and Layer Contents.** Origin's Plot Setup is a three-pane dialog to
say which column goes on which axis of which layer. Dragging a column header onto a graph adds a
plot; onto the right edge, a right Y axis; onto a panel of the canvas, that panel. The plot strip
already shows each plot type with the real data before it is made; that preview-first habit is
worth keeping for every plot command.

**Import that watches instead of Data Connectors (done for files).** A book remembers its source
file and import settings, and offers Re-import when the file changes. Folders are not watched.

**A command line instead of LabTalk, Origin C and COM.** Origin's automation is Windows-only
plumbing and two in-house languages. Exodus's operations are pure, tested functions already;
exposing them as command-line verbs (`export`, `fit`, `convert`, `apply`) with plain-text inputs
and deterministic outputs lets any language, any CI job and any Makefile drive it, on any OS,
and keeps the app free of an embedded runtime.

**Several projects open, windows dragged between them.** Origin holds one project at a time and
offers File > Append to combine. Exodus already opens each file in its own window; dragging a
book or graph from one to the other (not built yet) would replace Append,
Import Project and copy-paste of windows.

**Quick Look for `.opju`.** Mac users of Origin files have nothing in Finder today. The embedded
thumbnails make a Quick Look extension cheap: press space on a project and see its graphs. It is
the kind of small, native thing that makes Exodus the obvious tool for anyone who receives
Origin files.

**A journal of edits instead of autosave (done for crashes).** Every edit is journalled and
replayed after a crash. Keeping the undo history across a reopen is still open.

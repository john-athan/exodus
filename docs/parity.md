# Parity with Origin Pro: a judged list

Written 2026-12-07 against OriginPro 2027 (released about October 2026) and the 2023b to 2026b
releases before it, from originlab.com's release notes, version comparison, menu and help pages. Every "exodus today" status is taken from [features.md](features.md) and checked against
the code; where the two disagree, see "features.md corrections" at the end. This file judges;
features.md tracks. When a row here is built, its status moves in features.md, not here.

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

**About 30 % of a typical Origin user's day, about 15 % of Origin's catalogue.** The two numbers
differ because the catalogue is long in places a figure-making scientist rarely goes
(statistics, signal processing, image processing, quality engineering), while Exodus is
strongest where the day starts: opening a project, reading it faithfully, editing the data.

Weighted by what a typical Origin user does on a working day (weights are a judgement; each
share is checked against the rows below):

| Daily activity | Weight | Exodus covers | Counts | Why |
|---|---|---|---|---|
| Open a project and read it as Origin shows it | 15 | 75 % | 11 | 2D graphs, sheets, notes, links drawn faithfully; 3D, pie, ternary, layouts, masks, filters not |
| Enter and edit worksheet data | 12 | 75 % | 9 | typing, paste, structure, Set Column Values and stored formulas, sort, find and replace, fill, masks, dates; no number formats, no column width or rename |
| Get data in from files | 8 | 5 % | 0 | paste only; no CSV, no Excel |
| Make a 2D graph | 12 | 40 % | 5 | six types with live previews; not saved into the `.opju`, no multi-panel, no histogram |
| Edit a graph's look (styles, texts, legend, axis format) | 18 | 80 % | 14 | styles, axis format and colours, texts, legend, drawn lines and boxes, error bars, data columns and draw order, all saved; no transparency, no point labels, no tick label font, no new layers |
| Get the figure out (export, copy) | 10 | 15 % | 1.5 | SVG and PNG from the command line only |
| Fit curves | 10 | 80 % | 8 | solid core verified on NIST; bounds, bands, global and batch fits; no X errors, no several peaks |
| Process data (smooth, baseline, derivative, integrate, normalize) | 7 | 75 % | 5 | smoothing, baselines, derivative, integral, spectrum, normalizing, averaging and peak fits, all with a live preview |
| Statistics beyond the descriptive | 4 | 5 % | 0 | descriptive only |
| Save the work back into the project | 4 | 75 % | 3 | sheets, axes, styles, graphs made and fits, with proof; layers and windows not |
| **Total** | **100** | | **about 35, rounded down to 30** | rounded down because the missing pieces (export, styles, texts) are the ones that finish a figure: today most sessions cannot end with a figure leaving Exodus |

By rows of this file: 88 have, 234 need, 93 rethink, 59 file-only, 136 skip. Of the rows that
are not skipped, about one in five is had today. The skips are not lost parity: they are about a
fifth of Origin that Exodus should never build.

Where Exodus is already ahead of Origin: lossless, proven saves; several projects open at once;
honest fits (convergence badges, NIST-verified, errors rounded right); live statistics; a
worksheet that scrolls a million rows; selection shared between sheet and graphs; linked X across
graph windows; no locale in numbers; it runs on a Mac.

### The 15 gaps that matter most, in order

1. **Export from the window: PDF, PNG, SVG, TIFF and Copy Page, at a journal width.** Nothing
   made in Exodus reaches a paper or a slide without a shell command today.
2. **Plot style editing** (colour, width, dash, symbol, size, fill) in the inspector, saved
   into the file. The writer already does most of it.
3. **Text labels and the legend: insert, edit, move, delete**, with font size. Panel letters and
   annotations are in every figure.
4. **Structural saves**: new and deleted plots, texts and layers, graphs made in Exodus and
   fits written into the `.opju`. Until then edits beyond values live in a sidecar Origin cannot
   see.
5. ~~Axis formatting~~ done 2026-12-07 except tick label font, axis colour and width, prefix and suffix: tick label size and font, number format, tick direction, opposite axes,
   grid lines, reverse, rescale to data, breaks.
6. **Import CSV / TXT with a live preview, and many files at once by drop.**
7. **Plot editing beyond style**: change plot type (done), add a plot by dragging a column (done), delete,
   reorder, plot into an existing graph, double-Y.
8. **Draw what files hold**: Origin's thumbnail for every undecoded graph (3D, pie, ternary,
   layouts), and decode masks and data filters, which silently change plots and fits today.
9. **Peak workspace**: baseline (anchors, ALS, Shirley), peak finding, multi-peak fit with
   Voigt and pseudo-Voigt, areas and FWHM.
10. **Fitting depth**: bounds (engine ready), the 30 most used library functions, confidence and
    prediction bands, fit several plots at once, global fit (engine ready), X errors.
11. **Excel `.xlsx` import.**
12. **Curve math**: Savitzky-Golay smoothing, differentiate, integrate (area), interpolate onto a
    common X, average curves, subtract a curve.
13. **Project and sheet structure**: new project, new book and note, rename, duplicate and delete
    windows and sheets, folders, sort, find.
14. **Multi-panel figures**: stacked panels with shared X, insets from a drag, panel letters, page
    size in mm (the figure canvas).
15. **Stored, live column formulas** (Origin's F(x) row read, written and recomputed) with
    presets for normalize, fill and simple math, plus display formats for numbers.

Next after these: histogram and box with data overlay, t-test and ANOVA with brackets, contour
lines and XYZ contours, the digitizer.

## File and project

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Open `.opj` | done | have | 124 of 124 corpus files round-trip byte for byte |
| Open `.opju` | done | have | `opju_project.rs`; LZ4/FPC values, thumbnails, search index all kept |
| Unchanged project written back byte for byte | done | have | Origin itself rewrites the whole file on every save |
| Save worksheet edits into the file | done | have | cells, rows, columns, labels, designations; read back and compared before replacing |
| Save graph value edits (axes) into the file | partial | need | axis range, scale, step, minor ticks, title saved; writer can do colour, width, dash, symbol, texts but the app cannot edit them yet |
| Save new and deleted graph objects (plots, texts, layers) | partial | need | plots, texts, lines, arrows and boxes are added and removed; no new layers |
| Save new graphs into the `.opju` itself | missing | need | kept in `<file>.exodus-graphs` beside the project; Origin users never see them |
| Save fits (curve, report, parameters) into the project | partial | need | curve, bands and parameters are saved and come back as a live fit; the report note and the residual graph are made again |
| Save note, matrix edits | partial | need | note texts are edited and saved; matrices are not editable yet |
| Save verification (read back, refusal sheet with reasons) | done | have | Origin has nothing like it; a core reason to trust Exodus |
| Refuse to overwrite a file changed on disk | done | have | Origin overwrites silently |
| Backup before first overwrite | done | have | `<file>.exodus-backup` |
| Autosave / crash recovery (Origin: Autosave every n minutes, backup `.opju` in a temp folder) | done | rethink | every edit is journalled as it happens and replayed after a crash ([recovery.md](recovery.md)); no timed copies |
| Save As, same format | done | have | companion files copied along |
| Save `.opj` as `.opju` | missing | need | `.opju` is Origin's current format; a one-way upgrade is enough |
| Save `.opju` as `.opj` | missing | skip | only Origin 2017 and older need `.opj`; Origin itself still opens both |
| Save as an older Origin version (`.opju` for Origin 2018) | missing | skip | Origin's own compatibility matrix; not worth chasing |
| Save a copy without the refused changes | done | have | `saveview.rs` |
| Revert to Saved | missing | need | cheap: reopen and drop history; the system's File > Revert fits |
| New empty project | missing | need | File > New; today the app only opens files |
| New workbook, matrix, graph, note inside a project | partial | need | workbook, note, folder and a graph from columns are saved; no new matrix; refused where the file holds nothing of the kind to copy ([format/tree-edit.md](format/tree-edit.md)) |
| Append project (File > Append) | missing | rethink | open both projects side by side and drag windows from one to the other |
| Several projects open at once | done | have | one window per file; Origin holds one project at a time |
| Open Recent | done | have | system list |
| Open by drop on window, Finder, Dock | done | have | |
| Project Explorer folders and subfolders | done | have | new, rename, move by drag, duplicate, delete, each one undo step and saved |
| Folder as workspace (show a folder's windows) | done | have | each folder keeps its own panes, tabs, zoom ([folders.md](folders.md)) |
| Window short name and long name | done | have | both renamed in place; a short name that something in the file spells out is refused with the reason |
| Window comments, creation and modification time | missing | file-only | Origin's Window Properties; show in the inspector, keep on save |
| Project description / properties (author, title) | missing | file-only | `Project::description` is read but not shown |
| Hidden windows | read-only | file-only | listed, never shown or toggled; keep the state |
| Window files `.ogwu`/`.ogw` (book), `.oggu`/`.ogg` (graph), `.ogmu`/`.ogm` (matrix) | partial | need | books and graphs open and save as one-window projects ([format/window-files.md](format/window-files.md)); no matrix sample has been found to test |
| Templates `.otpu`/`.otp`, `.otwu`/`.otw`, `.otmu` | missing | rethink | read a template only to take its look ("like this graph"), never as a document type |
| Project templates and Origin's Template Center (online) | missing | skip | an online library inside the app is a store, not a feature |
| Excel workbook windows embedded in `.opj`/`.opju` | missing | file-only | the codec keeps the bytes; show the cached values read-only, never run Excel |
| Linked external files (Data Connector sources, `.dat` books not saved with the project) | partial | file-only | warned today; show the path and whether it is reachable, keep the link on save |
| Embedded OLE objects (Word equation, Excel chart) | missing | file-only | draw the stored preview picture, keep the bytes |
| Analysis report sheets (fit, statistics trees) | partial | file-only | the report tree values are read for link cells; draw report sheets as tables |
| Project-level Results Log, Messages Log | missing | file-only | show as a read-only note; keep on save |
| Recalculate mode per operation (Auto, Manual, None) | missing | file-only | must be read so values stay as Origin left them; Exodus's own model is live recompute (see Rethinks) |
| Project search index in `.opju` | done | file-only | kept; edits to indexed text refused for now |
| Undo history after reopening | missing | rethink | the edit journal above doubles as a persistent history |
| Print, Print Preview, Page Setup | missing | rethink | print through the system's dialog from the PDF export; no own preview |
| Origin Viewer (free reader) | done | have | Exodus opens and draws every project it can decode, for free, on a Mac |
| Quick Look and Spotlight preview of `.opju` in Finder | missing | rethink | `.opju` holds PNG thumbnails of every window; a Quick Look extension shows them with no parse cost |
| Project password / read-only project | missing | skip | rare; macOS file permissions do it |
| Windows and Linux builds | missing | need | planned per `platform-*` crate; most Origin users run Windows |

## Worksheet and data

### Import

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Paste tab-separated data from the clipboard | done | have | 1,000,000 x 20 cells in 0.33 s, no locale |
| Import CSV / TXT / DAT (Import Single ASCII) | partial | need | the most common way data enters Origin |
| Import Wizard (delimiters, header lines, long name / units rows, partial import) | partial | rethink | one import sheet with a live preview that guesses separator, header rows and units, and lets each guess be corrected by clicking the preview; no wizard pages |
| Import filters saved as `.oif` files | missing | rethink | keep the import settings with the book (and in the file), so re-import needs no filter file |
| Import Multiple ASCII (many files into books, sheets or columns) | partial | need | drop 40 spectra, get one book with 40 Y columns named by file |
| Drag a data file onto the window to import | done | need | the natural Mac gesture; part of the import row above |
| Re-import / Data Connector with auto-update (file, folder, web) | partial | rethink | done for a file: an imported book, sheet or appended columns remember path, size, modification time and import settings (companion layout file, `layout-file.md`); a changed file shows a bar over the book with Re-import and Dismiss, and the book, sheet tab and tree menus have Re-import from and Show Source; one undo step; nothing re-imports silently. Folder and web sources are missing; the web build has no paths |
| Data Connector to a folder (newest file) | missing | rethink | same check on a folder: not done, only single files are watched |
| Excel `.xlsx` import (Data Connector Excel) | partial | need | second most common source; zip plus XML, and `crates/opj` already has an inflater |
| Excel `.xls` (BIFF) import | partial | need | BIFF8 and Excel 5/95 in a compound file, same import sheet as `.xlsx`; encrypted files refused, see features.md |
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
| Import images into a matrix (Image > Import) | partial | have | PNG, JPG and TIFF, 16 bit gray without loss, on the Mac; saved into the project where it holds a matrix |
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
| Column formula row F(x)= (stored Set Column Values) | done | need | read, shown, written and live ([format/column-formula.md](format/column-formula.md)); refused in files with a search index and in files with no formula to copy the layout from |
| Set Column Values with a formula | done | have | `col(A)`, `col("Time")`, `col(2)[k]`, `i`; compiled as typed with errors underlined |
| Set Column Values "Before Formula Scripts" (LabTalk pre-script) | missing | rethink | let-bindings inside the formula (`let m = mean(col(A)); col(A) - m`) instead of a second script language |
| Formula functions: Origin's few hundred LabTalk functions | partial | need | `expr` has 32 (exp, log, trig, hyperbolic, gamma, erf, digamma, round, mod, ismissing...); add column statistics, random, date and string functions as demanded |
| Auto Recalculate of column formulas (green lock, Manual, Auto) | partial | rethink | formulas set here, and file formulas that give the stored values, recompute in the same step as the edit; the file's own mode is not identified |
| Cell formulas (`=A1*2`) and cell links (`cell://`): read and recompute | done | have | recomputed after each edit across books |
| Cell formulas and links: edit | missing | need | refused at edit time because the writer cannot change them yet |
| Report links into analysis report trees | done | have | 150,094 of 174,177 corpus links resolve |
| Insert / delete rows and columns | done | have | context menu; graphs that lose data are named |
| Rename a column's short name | missing | need | |
| Move columns, swap columns (Move to First/Last, Left/Right) | done | have | header menu; refused with the reason where something names a column by its place |
| Resize column width | partial | need | dates widen; no drag |
| Hide / show columns | missing | file-only | read and keep; offering it is low value |
| Freeze panes | missing | rethink | pin the X and Label columns automatically when the sheet scrolls sideways |
| Column data type: Numeric, Text, Text & Numeric | partial | need | explicit choice missing; Numeric becomes Text & Numeric only on intent |
| Column data type: Date, Time, Month, Day of Week | partial | need | dates shown and typed as `yyyy/m/d`; Origin's custom date formats not decoded |
| Numeric storage types (double, real, int, short, byte, complex) | partial | file-only | keep the stored type; complex columns from FFT must at least show |
| Display format: decimals, scientific, engineering, thousands, custom | missing | need | seven significant digits fixed today |
| Categorical columns (order of categories) | missing | need | box and bar charts take their order from it |
| Add, rename, delete, duplicate, move sheets | partial | need | insert, rename, duplicate, delete from the tab's menu, saved; no reordering |
| Duplicate a book | done | have | also graphs and notes |
| Cell styles: colour, font, bold, merge cells (Origin 2018+ "Format Cells") | missing | file-only | show them; editing them is spreadsheet decoration |
| Conditional formatting, heat map cells, data bars | missing | file-only | show the colours; do not build a rule editor |
| Graphs and images embedded in cells | missing | file-only | draw the stored thumbnail |
| Rich text in cells and headers | missing | file-only | draw with the plot crate's rich text |
| Cell notes / comments | missing | file-only | |
| Find in sheet, Replace | done | have | Cmd-Alt-F; a number is replaced only whole, never a run of its digits; Replace All is one undo step |
| Go to row | done | have | Cmd-L |
| Fill with row numbers | missing | rethink | Set Column Values `i`; make it a preset |
| Fill with uniform / normal random numbers | missing | rethink | add `rand()`, `normal(mu, sigma)` with a stored seed to the formula language |
| Fill Range with A/B/C patterns, repeat sequences | missing | rethink | formula presets with `i` and `mod` |
| Sort column, sort range, sort worksheet (nested keys) | done | have | by several columns, stable; masks and live formulas follow their rows; refused with the reason where something names rows by number |
| Normalize (to max, to range, z-score, by reference) | missing | rethink | presets in Set Column Values that write a visible formula, so the result says how it was made |
| Simple Column Math (A + B, A / B) | partial | rethink | already a one-line formula; offer it as presets, not a dialog |
| Transpose | done | have | into a new book, up to 1000 rows |
| Stack / Unstack columns | missing | rethink | plot and test by a group column instead of reshaping data into new sheets |
| Split worksheet / workbook by group | missing | rethink | same: a group column plus a live filter |
| Merge / join worksheets by key | missing | need | low priority |
| Remove duplicate rows, unique values | partial | have | whole rows; no list of unique values |
| Reduce rows (every nth, average every n, by X interval) | partial | have | every nth row and the mean of every n, for 2, 5, 10 and 100; not by X interval |
| Data Filter on columns (header filter, Origin 9.1+) | missing | file-only | filtered rows are left out of plots and analyses in Origin; must be read and honoured, then edited (row below) |
| Data Filter: create and edit | missing | need | a live, non-destructive row filter stored in the file |
| Worksheet Query (`wxt`), Extract Worksheet Data | missing | rethink | a row filter plus "copy visible rows to a new sheet" covers it |
| Masking cells and rows (Mask, Unmask, Swap Mask) | done | have | read, shown, set and cleared, in the sheet and on a point of a graph; left out of statistics and fits ([format/mask.md](format/mask.md)); no Swap Mask |
| Masking: set and clear | done | have | also from a data point's menu on a graph |
| Pivot Table | missing | skip | spreadsheet BI; grouped statistics cover the science case |
| Cross tabulation | missing | skip | survey statistics; see Statistics |
| Column statistics (Statistics on Columns report sheet) | partial | rethink | the inspector shows live statistics for any selection; write a sheet only when asked |
| Row statistics | missing | need | low priority; same inspector, row direction |
| Formula bar / cell content editor | missing | rethink | the inspector already shows a selected cell's link text; let it edit too |
| Show or hide header rows (Long Name, Units, Comments, F(x), Sparklines) | missing | rethink | the inspector shows them for the selected column; the grid shows what the file shows |
| Worksheet / Workbook Organizer (tree of a book's metadata) | missing | rethink | the inspector of a selected book |
| Lock / protect a worksheet | missing | skip | rare in a single-user tool |
| Selected rows mark their points in graphs | done | have | Origin's Data Highlighter only goes the other way and only since 2020 |
| Copy with full precision, no locale | done | have | |
| Copy with header rows (long name, units) for Excel | done | have | Copy With Labels |
| Very large sheets | done | have | 1,000,000 x 20 scroll at 2.6 ms a frame; the writer's ceiling is 2^22 rows per sheet, Origin's about 90 million |
| Undo of every worksheet edit | done | have | Origin's undo is shallow and skips many operations |

### Matrices

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Show matrix values | read-only | have | `table.rs` |
| Matrices whose values are not decoded | partial | file-only | left empty with a warning; must be decoded |
| Edit matrix cells, Set Matrix Values | missing | need | low priority |
| Matrix dimensions and XY mapping | missing | need | needed for correct image and contour axes |
| Several matrix objects per sheet, image matrices (RGB) | partial | file-only | the stored picture of an image matrix is drawn |
| Convert worksheet to matrix: direct, regular XYZ | missing | need | for heatmaps from tabular data |
| XYZ gridding (random XYZ to matrix: Kriging, Shepard, Renka-Cline, TPS) | missing | need | contour from scattered points; one method (triangulation plus linear) first |
| Convert matrix to worksheet (XYZ, columns) | missing | need | |
| Virtual matrix (a worksheet range used as a matrix) | read-only | file-only | graphs from one are drawn (`CellGrid`), and follow the cells; making one is missing |
| Matrix operations: transpose, flip, rotate 90, shrink, expand, crop, inverse | partial | have | turn, flip, crop, bin; no inverse |
| Matrix interpolation, smoothing | partial | have | Gaussian, mean, median; no interpolation to more points |
| Matrix profiles (row, column, arbitrary line) | done | have | drag a line on the picture; with a width |

### Export of data

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Export a sheet as CSV / ASCII | done | have | CSV and TSV, sheet or selection, header rows to choose, every digit; `exodus --csv` for all sheets of a project |
| Export to Excel `.xlsx` | missing | rethink | CSV and Copy With Labels cover it; no xlsx writer |
| Export to MATLAB, other formats | missing | skip | |
| Export a report sheet or note as PDF | missing | skip | print to PDF covers it |

## Graph types

Origin claims over 100 built-in types plus Apps. A type Exodus does not draw still has to
show something: see Rethinks, "Origin's own thumbnail as the fallback".

### 2D line and symbol

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Line | done | have | read, drawn, made from the plot strip |
| Scatter | done | have | |
| Line + Symbol | done | have | |
| Connection types: straight, spline, B-spline, Bezier, steps (H, V, centred), 2 and 3 point segments | read-only | need | all drawn from the file (`model::Connect`); choosing one belongs in the plot inspector |
| Y error, XY error bars | done | have | from yEr / xEr columns |
| Error bars as a shaded band | missing | need | the usual look for many-point curves with errors |
| Vertical drop lines | missing | file-only | |
| Row-wise line series | missing | file-only | |
| Bubble (size from a column) | missing | need | size mapping is common in materials papers |
| Colour-mapped scatter / line (colour from a column) | missing | need | one of the most used modifiers; read-only first |
| Bubble + colour mapped | missing | file-only | follows from the two rows above |
| Shape, size and colour mapping by a label row or column | missing | need | "Set Plot Attributes"; grouped plots by colour are everyday |
| Lollipop | missing | skip | a drop-line scatter; covered once drop lines exist |
| Scatter with labels from a column (point labels) | read-only | need | drawn from the file; making them is missing |
| Density dots / colour dots for large data, hexbin, binned scatter (2027) | missing | need | 2D density of a million points; one hexbin type covers the family |
| Column scatter, beeswarm, jitter | missing | need | standard for small-n biology and materials data |
| Rug plot | missing | skip | marginal decoration |
| Wilkinson / histogram / cumulative stacked dot plots (2025) | missing | skip | survey statistics |
| Before-after plot, population pyramid, bullet chart, kite diagram | missing | skip | presentation and demography niches |
| Stock: high-low-close, OHLC, candlestick | missing | skip | finance; outside the audience |
| Anomaly plot, phase-diagram fill | missing | skip | a fill between a curve and a value covers both (Graph editing, fill rows) |
| Line with direction arrows (2024b) | missing | skip | an arrow object at the end does it |

### Column, bar, pie, area

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Column, Bar | done | have | |
| Stacked column / bar | read-only | need | make and edit; read today |
| 100 % stacked column / bar | missing | need | |
| Grouped columns (subgroups, indexed by a label row) | missing | need | the commonest results chart in a paper |
| Floating column / bar, grouped floating | missing | skip | ranges are drawn as error bars or box charts in science |
| Column + error bar | done | have | |
| Column + connected line, 2Ys stacked column + line | missing | skip | a column plot and a line plot in one layer covers it |
| Variable column width, width by sample size (2025) | missing | skip | rare |
| Bridge / waterfall (McKinsey) chart, Gantt | missing | skip | business charts |
| Radial bar, Nightingale rose, spiral bar | missing | skip | decoration |
| Area, stacked area | read-only | need | make it; drawn today |
| Fill area between two curves, 100 % stacked area | missing | need | fill between a plot and the next one is the general form |
| Pie, 3D pie, doughnut, pie of pie, bar of pie, half doughnut | missing | file-only | warned "not decoded" today; draw what files hold, never offer making one |
| Frequency chart (counts as column / pie, 2026) | missing | rethink | a histogram of a text column; same code as the histogram |

### Multi-axis and multi-panel

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Multi-layer graphs | read-only | need | drawn and listed in the layer inspector; add, remove, move layers missing |
| Double-Y (right axis for a second plot) | read-only | need | drawn from the file; making one from the plot strip is missing |
| Double-X, Arrhenius top axis (2026) | read-only | have | opposite-axis tick label formulas are read and drawn (`OppositeLabels`); making one is part of axis editing |
| 3Ys, 4Ys, multiple offset Y axes | read-only | need | papers with three quantities over time |
| Vertical / horizontal stack of panels (shared X) | missing | need | plot each Y in its own panel; the commonest multi-panel figure |
| Multi-panel M x N, 4-panel, 9-panel templates | missing | rethink | one figure canvas with a grid of panels (Rethinks, "One figure canvas") |
| Trellis plot (panels by group) | missing | rethink | the same canvas, panels made from a group column |
| Zoomed inset / zoom graph | read-only | need | insets drawn as their layers; making one from a drag box is a natural gesture |
| Stack lines by Y offset (offset spectra) | partial | need | `Plot::y_offset` drawn; no command to set offsets; this field stacks spectra daily |
| 2D waterfall (X and Y offset) | partial | need | Y offset only; the X shift and the hidden-line fill are missing |
| Scatter matrix | missing | need | low priority |
| Broken-axis panels | read-only | need | axis breaks drawn; see Graph editing |

### Statistical charts

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Box chart | partial | need | made and read; outliers drawn; whisker rule fixed at 1.5 IQR, data overlay and mean marker missing |
| Grouped box chart | missing | need | by a group column |
| Box + data points (jitter), half box, raincloud | missing | need | the modern default for small n |
| Violin, half violin, split violin | missing | need | |
| Histogram (auto bins, bin options) | partial | need | from Describe, with four bin rules; a column graph, not a plot type of its own |
| Stacked, grouped, overlaid histograms; histogram + distribution curve | missing | need | low priority after the plain histogram |
| Marginal histograms / marginal box | missing | skip | composition of two charts on the figure canvas |
| Kernel density, 2D kernel density | partial | have | over a histogram, three bandwidth choices; no 2D density |
| Probability plot, Q-Q plot, P-P plot, CDF plot | partial | need | Q-Q against the normal distribution |
| Interval plot, means plot, statistics bars | missing | rethink | a column + error bar plot made from a group column with mean and SD/SE/CI chosen in the inspector |
| Pareto chart (binned, raw, grouped) | missing | skip | quality engineering |
| Control charts, run chart, multi-vari, variability, main effects, interaction plots | partial | have | individuals and moving range, mean with range or standard deviation, with Nelson's rules; no attribute charts, no unequal subgroups |
| Cause-and-effect, decision tree, stem-and-leaf | missing | skip | |
| Bland-Altman | missing | skip | a scatter of differences; reachable through formulas |
| Dendrogram, cluster plot, biplot | missing | skip | multivariate statistics output; see Statistics |
| Venn, UpSet, volcano, Manhattan | missing | skip | life-science genomics |
| Multiple comparisons plot, significance plot with brackets and stars (2027) | done | have | a comparison of groups makes the graph with brackets, with stars or p values |
| Forest plot, Taylor diagram, Youden, Gardner-Altman, Poincare | missing | skip | niche Apps |

### Contour, heatmap, image

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Heatmap / image plot of a matrix | read-only | need | drawn as `ColorMap`; making one from a matrix or XYZ is missing |
| Contour of a matrix, colour fill | partial | need | drawn as colour bands |
| Contour lines and contour labels | missing | need | the bands are drawn, the lines and their numbers are not |
| Contour from XYZ columns (triangulation) | missing | need | warned today; common for maps from measurements |
| Colour scale | read-only | need | editing levels, palette, log levels missing |
| Colour palettes (viridis family, diverging, Origin's palettes) | read-only | need | the file's levels are drawn; choosing a palette is missing |
| Heatmap with labels, split tiles, cell borders | missing | file-only | |
| Heatmap from XY data with binning | missing | need | follows from the 2D histogram / hexbin row |
| Polar contour, polar heatmap, ternary contour | missing | file-only | |
| Profile plots (contour profile, image profile) | done | have | see matrix profiles |
| Streamlines, vector overlay on contour | missing | skip | fluid dynamics niche |
| Heatmap with dendrogram, correlation plot | partial | rethink | correlation matrix as colours in the inspector; not yet a graph of the project |

### Specialized, polar, ternary, flow, maps

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Polar (theta r, r theta) | read-only | need | drawn with rings and spokes; the radius axis sits along a spoke, not at Origin's side |
| Polar log radius, cropped polar | missing | file-only | |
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
| Treemap, sunburst, circular packing | missing | skip | |
| Maps: bar / pie / tile grid / Sankey maps, shapefiles, Google Map images | missing | skip | GIS is its own tool |

### 3D

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| 3D surface (colour map, mesh, wireframe, multiple surfaces) | partial | file-only | surfaces from XYZ columns are drawn, with the colour map and its floor ([format/graph3d.md](format/graph3d.md)); no contour lines, light or mesh |
| 3D scatter, trajectory | partial | file-only | Origin's picture with a badge |
| 3D bars, stacked, floating | partial | skip | rare in science; Origin's picture with a badge |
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
| 3D function and parametric | missing | skip | |
| Simulate curve from a fit model | missing | rethink | a function plot whose formula is a fit model with typed parameters; no separate tool |

### Plot-making tools

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Plot from selected columns by designation | done | have | the plot strip with six live previews, keys 1 to 6 |
| Plot Setup dialog (pick X, Y, error per plot, layers) | missing | rethink | drag columns from the sheet onto a graph or onto an axis; the plot inspector shows which column feeds what |
| Graph Maker (drag-and-drop, grouping, panels; new in 2026) | missing | rethink | the same drag model plus a group column on the figure canvas |
| Template Library (choose a template before plotting) | missing | rethink | the plot strip shows previews in the data's own numbers; add "like Graph 3" as a seventh choice |
| Plot into an existing graph or layer | missing | need | |
| Plot a selected row range | partial | need | `Plot::rows` read and drawn; the strip takes whole columns |
| Batch plotting (same graph for many books) | missing | rethink | "like this graph" applied to each selected book in one step |
| Origin's default template values | done | have | measured over 1,466 corpus graphs ([companion-graphs.md](companion-graphs.md)) |

## Graph editing

### Plots

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Select a plot by clicking the curve or the legend | done | have | |
| Plot colour | done | have | Style tab, saved |
| Line width, dash style | done | have | saved |
| Symbol shape, size, colour, fill, edge | done | have | also the edge width of open symbols; saved |
| Transparency of lines, symbols, fills | missing | need | the writer refuses alpha today because Origin's plot colours have none; Origin stores transparency as a separate percentage |
| Area fill, hatch patterns | partial | need | fill of columns, bars and boxes is set and saved; the field of an area fill is not known, hatching is read only |
| Single point styles (Edit Point) | read-only | file-only | drawn; editing single points is rare |
| Plot group increments (colour list, symbol list, dash list) | missing | need | changing one plot of a group re-colours the rest in Origin; Exodus must keep that rule when it edits |
| Colour lists and palettes (Color Manager) | missing | rethink | a short set of palettes (Origin's default, colour-blind safe, greys) chosen in the graph inspector; no colour manager window |
| Colour-blind-friendly default palette (2024b) | missing | need | offer it as a palette; keep Origin's default for new graphs so files look alike |
| Change the plot type of an existing plot | done | need | Style tab "Plot type", saved; features.md Next 4 |
| Show / hide a plot | done | need | graph inspector lists hidden plots with Show; Hide in the Style tab; saved |
| Delete a plot | missing | need | blocked by structural save |
| Add a plot to a layer (Layer Contents, drag a column) | done | have | drag a column onto the graph; saved |
| Reorder plots (draw order) | done | have | saved where the two curves' own records allow it, else refused with the reason |
| Change a plot's data columns | done | have | X, Y and error column in the inspector, saved |
| Plot row range edit | missing | need | |
| Group / ungroup plots | missing | rethink | grouping only matters for increments; show it as a toggle in the inspector |
| Skip points, speed mode for huge plots | missing | rethink | draw every point fast instead (decimation per pixel column keeps the envelope); no lossy mode to remember |
| Error bar style (caps, width, direction, colour) | partial | need | colour, width and cap set and saved; direction read-only |
| Box chart options (percentiles, whisker rule, mean, notch, data overlay) | partial | need | rule stored in the file not decoded |
| Histogram bin options | missing | need | with the histogram |
| Label data points from a column (Data Labels) | read-only | need | |
| Plot Details dialog | missing | rethink | the inspector shows the selected thing's properties in place, live, undoable; no modal tree of tabs |
| Object Manager panel (list of layers and plots, show / hide) | partial | rethink | the layer inspector lists layers; add plots with an eye toggle there, no extra panel |
| Set Plot Attributes by label rows (colour by a column's comment, 2024) | missing | need | low priority; part of mapping |

### Axes

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Range From / To, typed or by dragging an axis end | done | have | saved into the file |
| Zoom rectangle, reset | done | have | Option-drag, double-click; undoable |
| Rescale to data (Ctrl-R) | done | need | button in the axis inspector; no Ctrl-R key yet |
| Rescale modes (Normal, Auto, Fixed, Manual, margin %) | missing | file-only | read so ranges stay as Origin shows them; Exodus's own rule is "range follows data until typed" |
| Major step, minor count | done | have | |
| Major ticks by count, anchor tick, first tick | missing | rethink | one Step field plus "at nice numbers" covers it; read and keep Origin's settings |
| Scale Linear, Log10, Ln | done | have | |
| Scale Log2, Probability, Reciprocal | partial | need | drawn; offered only when the axis already has one |
| Scale Probit, Logit, Offset Reciprocal, Weibull, custom formula | missing | file-only | the reader refuses an unknown scale code today ("graph not decoded"); draw them at least |
| Reverse axis | done | need | button in the axis inspector, saved |
| Axis breaks (several, break symbol, scale per segment) | partial | need | drawn; added and removed in the inspector and saved; no break symbol or per-segment scale editing |
| Axis position: frame, at a value, offset | read-only | need | |
| Opposite axes (top, right) on / off | done | need | saved |
| Tick direction, length, width; axis line colour and width | done | have | saved |
| Tick label font, size, colour, rotation, offset | partial | need | size, colour and rotation done; font and offset read-only |
| Number format: decimal, scientific, engineering, thousands, decimals, prefix / suffix, factor | partial | need | all but prefix and suffix, saved; the factor only where the file has its object |
| Tick labels from a column, tick-indexed labels, categories | read-only | need | |
| Tick label table (rows under the axis, 2020b) | missing | file-only | |
| Date / time axis | done | have | calendar steps |
| Special ticks (a labelled tick at a chosen value) | missing | need | low priority; marking a transition temperature |
| Grid lines major / minor, line at zero | partial | need | major and minor with style and colour, saved; line at zero missing |
| Reference lines at values or statistics with fill between (2020+) | missing | need | a line at y = 0 or at a known value is common; one object |
| Axis title: edit text | done | have | inspector or double-click |
| Axis title size, colour, offset | partial | need | size and colour done |
| Axis title from column long name and units (`%(?Y)`) | done | have | new graphs; file titles keep their substitution |
| Linked axes between layers (Origin's link by formula) | read-only | file-only | read so linked layers draw right; Exodus's own Link X spans graphs |
| Link X across graphs | done | have | Origin cannot link axes across graph windows |
| Axis dialog (tabbed, apply to all layers) | missing | rethink | the axis inspector with an "all axes like this" action |
| Arrows at axis ends | missing | skip | rare in papers |

### Layers and page

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Layer frame position and size | done | have | typed in the inspector, saved |
| Add / delete layers, add linked right Y or top X layer | missing | need | |
| Insets (small layers) | read-only | need | make by dragging a zoom box into the page |
| Layer Management dialog (arrange M x N, gaps, sizes) | missing | rethink | the figure canvas lays out panels on a grid with aligned frames; no numeric dialog |
| Merge Graph Windows | missing | rethink | drag a graph tab onto another graph's page to make it a panel |
| Extract layers to new graphs | missing | rethink | drag a panel out of the canvas |
| Swap layers (2025) | missing | rethink | drag panels |
| Clip data to the frame | missing | file-only | |
| Layer background, frame colour | missing | file-only | |
| Page size, orientation, units | done | have | in mm, with journal widths; lines attached to the page scale with it, text keeps its size |
| Page background colour, gradient | missing | file-only | page drawn white; draw the stored colour |
| Dark-mode page export (2024) | missing | skip | figures for papers are on white |
| Graph protection (2025b) | missing | skip | single-user tool; undo covers mistakes |

### Legend and colour scale

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Legend drawn with samples | read-only | have | |
| Legend: edit text, move, resize, frame, font size | partial | need | text, drag, size, delete done and saved; frame not editable |
| Update legend from plots (auto legend) | partial | need | Regenerate button in the legend inspector (`\l(n) %(n)` per plot); saved as a text change |
| Legend substitutions (`%(1)`, `@LL`, `@LC`) | partial | need | `\l(n) %(n)` handled; more `@` forms to decode |
| Legend in several columns, reversed order | missing | need | |
| Second legend in a layer | missing | file-only | warned today |
| Bubble size legend | missing | file-only | |
| Colour scale: edit levels, title, position | read-only | need | |

### Text and annotation

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Text labels drawn with rich text escapes | read-only | have | sub, super, Greek, bold, italic, symbol font |
| Insert, edit, move, delete text labels | done | need | `objects.rs`, saved by `structure.rs`; refused where the file holds no text to copy |
| Text font, size, colour, rotation, frame, background | done | have | saved; turned in quarter turns |
| Rich text toolbar | missing | rethink | type `\+(2)` or use shortcut keys on a selection (Cmd-= superscript); show the escapes as their result while editing |
| LaTeX labels (built-in since 2023b, math escape 2025) | partial | need | `\q(...)` drawn; LaTeX objects warned; a small TeX-math subset drawn by the plot crate is enough |
| Dynamic text: `%(...)`, `$(...)`, text linked to a cell value | partial | need | some substitutions filled on read; fit values in a label are common |
| Panel letters (a), (b) (Add Panel Labels) | missing | need | automatic on the figure canvas |
| Date / time stamp, page title | missing | skip | |
| Unicode input, vertical writing | done | have | system input methods; vertical text skip |
| Sticky notes on windows (2027) | missing | skip | notes windows cover it |
| Graph Notes (2024b) | missing | file-only | |

### Drawing objects

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Lines, arrows, rectangles, ellipses: drawn | done | have |  |
| Draw lines and arrows | done | have | keys and menu; saved, also in files that hold no line yet; refused for the program versions whose record was never seen |
| Draw rectangles, ellipses, polygons, polylines, freehand, arcs, curved and elbow arrows | partial | need | rectangle and ellipse done; the rest skip until asked |
| Brackets, asterisk bracket with stars (2025b) | partial | need | made with the graph of a group comparison; not yet drawn by hand or onto an existing graph |
| More shapes (triangle to dodecagon, parallelogram, rounded rectangle, 2025b) | missing | skip | |
| Polygons and polylines: drawn | read-only | file-only | drawn and kept; they cannot be selected yet |
| Move, resize, delete objects | done | have | saved |
| Align, distribute, group, z-order | missing | need | align and group first |
| Attach to page, layer or axis scale | read-only | file-only | `Anchor` read; keep it on edit |
| Object properties dialog | done | have | in the inspector: colour, width, dash, arrow heads, fill |
| Snap to grid, guides | partial | have | snaps to the frame and other objects while drawing and moving |
| Programming control (a script on an object, buttons) | missing | skip | LabTalk; draw the object, never run the script |
| Embedded PNG pictures | read-only | have | |
| Embedded EMF, BMP, DIB, SVG pictures | missing | file-only | warned today |
| Insert an image or SVG into a graph | missing | need | low priority |
| Worksheet table on a graph | read-only | file-only | drawn, and follows the cells of its workbook |
| OLE objects (Word equation, Excel range) | missing | file-only | draw the stored preview |

### Styles, themes, templates

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Copy Format / Paste Format (all styles, or one kind) | missing | rethink | a style is a value of the selection: Cmd-Opt-C / Cmd-Opt-V on any object, axis, plot or whole graph |
| Theme Organizer, graph themes (`.oth`) | missing | rethink | named styles kept in one plain text file, applied by picking from a list of the user's own graphs |
| System theme for all new graphs | missing | rethink | "new graphs look like Graph 3" as one preference |
| Save as template / apply template (`.otpu`) | missing | rethink | "like this graph": take layout, axes and styles from any graph in any open project, map its plots to the new data |
| Graph Styles (2025) | missing | rethink | same as above |
| Template Center (online) | missing | skip | |
| Set as default (Origin's Set Graph Defaults) | missing | rethink | one preference, same mechanism |

### Exploring data on a graph

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Data reader (value of a point) | partial | need | selected points show in the inspector; a hover readout is missing |
| Screen reader (value at the pointer), crosshair, vertical cursor | missing | need | hover shows x, y in axis units; Option shows a crosshair |
| Distance, slope, angle annotations (2026b) | missing | need | low priority; a two-point readout covers most |
| Select points by click, drag box, Shift / Cmd | done | have | |
| Selected points highlight rows in the sheet and in other graphs | done | have | both directions; Origin's Data Highlighter came in 2020 |
| Data Selector (range markers for analysis) | partial | rethink | the drag selection already feeds "Refit on selected points"; make it feed every analysis |
| Mask points from the graph | missing | need | |
| Remove bad points | missing | rethink | masking with an undo is safer than deleting data |
| Data Slicer, filter plots on the graph (2025) | missing | rethink | the sheet's live row filter drives the plots; no second filter on the graph |
| Zoom, pan, scale-in, enlarger, magnifier tools | partial | have | pinch, Cmd-scroll, Option-drag, page zoom; no tool modes |
| Zoom region to a new graph or inset | missing | need | drag-to-inset |
| Gadgets (Quick Fit, Integrate, Statistics, Differentiate, FFT, Cluster, Rise Time, Intersect, Quick Peaks, Profile, Data Extraction) | missing | rethink | gadgets are region tools; Exodus's selection plus the inspector gives the same numbers live: select a region, the inspector shows area, mean, peak, fit |
| Gadgets stored in a file (ROI rectangles on graphs) | missing | file-only | a QuickFit gadget in a file is not drawn today |
| Graph animation, Movie Creator | missing | skip | |
| Trendline mini toolbar (2025b) | partial | have | the fit chips on a selected plot do the same in one click |

## Analysis

### Mathematics

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Set Column Values | done | have | see Worksheet |
| Set Cell / Matrix Values | partial | need | cell formulas read and recomputed, not editable; matrices missing |
| Simple Column Math, Simple Curve Math (add, subtract, multiply curves on a common X) | partial | rethink | formulas for same-row math; Process subtracts and divides curves with different X; no adding or multiplying of such curves |
| Normalize (range, max, by reference, by group) | partial | have | maximum, range, area, value at X, Z score; not by group |
| Interpolate / extrapolate 1D (linear, spline, B-spline, Akima) | partial | need | linear, monotone, natural spline, Akima, onto another curve's X or an even grid; no B-spline, no extrapolation |
| Trace interpolation, find Y from X, find X from Y | missing | need | a formula function `interp(col(A), col(B), x)` plus a readout on the graph |
| 2D / 3D interpolation, Z from XY | missing | need | low priority; with XYZ gridding |
| Differentiate (derivative of a curve, with smoothing) | partial | need | central differences or a Savitzky-Golay derivative; not yet a formula function |
| Integrate a curve (area, cumulative) | done | have | the running integral as a column; the area of selected points live in the inspector |
| 2D volume integration, surface area (Pro) | missing | skip | |
| Polygon area | missing | skip | |
| Average multiple curves (on a common X) | done | have | mean and SD on one grid |
| Subtract reference data, subtract straight line | done | have |  |
| Translate vertical / horizontal, multiply by a constant | missing | rethink | `Plot::y_offset` for display; a formula for data |
| Reduce XY data (by group, every n, even X) | missing | need | low priority |
| Matrix inverse, matrix analysis | missing | skip | |
| Equation solver, optimization solver, Monte Carlo (Pro) | missing | skip | general numerics, not plotting |
| Propagation of error (Pro App) | missing | need | low priority; formulas could carry uncertainty through with the existing symbolic derivatives (`expr::deriv`) |
| Tangent, curvature, level crossing, Tafel (Apps) | missing | skip | narrow Apps |

### Fitting

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Fit a selected plot from the inspector | done | have | the fit card |
| Linear fit with full statistics | done | have | NIST StRD checked; QR with pivoting, double-double fallback |
| Linear fit with fixed intercept or slope | done | have | type a value, it is locked |
| Polynomial fit, chosen order | done | have | |
| Multiple linear regression (several X columns) | partial | need | `linear_fit` takes any number of columns; no UI |
| Linear fit with X errors (York), Deming, orthogonal regression (Pro) | missing | need | physics data often has X errors |
| Robust regression (Pro) | missing | skip | rare in this audience |
| Nonlinear fit, Levenberg-Marquardt | done | have | MINPACK-style; honest termination states |
| Built-in models: ExpDec1, ExpDec2, Gauss, Lorentz, Boltzmann, Allometric (power) | done | have | eight chips plus Custom |
| Origin's function library (about 200: Voigt, PseudoVoigt, Pearson VII, Asym2Sig, LogNormal, GaussAmp, Hill, DoseResp, Sine, Rational, Hyperbola, ExpGrow, Logistic, Michaelis-Menten...) | partial | need | 20 built in, twelve of them under "More..." with Origin's names and parameters; Pearson VII, Asym2Sig and rational functions are missing |
| Custom formula model with analytic Jacobian | done | have | better than Origin's numeric derivatives |
| Fitting Function Builder / Organizer (`.fdf` files, categories) | missing | rethink | a typed model saved with a name in the user's model list; no organizer window, no files to manage |
| Fit functions in Origin C or Python, fit with ODE or integral | missing | skip | needs a code runtime; out of scope |
| Start values, lock (fix) parameters | done | have | |
| Automatic start values (Origin's parameter initialization code) | done | have | per built-in model, e.g. peaks from the data's extremum |
| Parameter bounds (lower, upper) | done | have | on the fit card; the report says when a value sits at a bound |
| Linear constraints between parameters, derived parameters | missing | need | low priority; derived values with propagated error matter (FWHM from w) |
| Weights: none, instrumental 1/sigma^2 | done | have | |
| Weights: statistical, direct, arbitrary column | partial | need | statistical and direct are on the card; any other column is not |
| Fit on selected points | done | have | |
| Fit on a typed X range | done | have | |
| Masked points excluded from fits | done | need | the report says how many were left out |
| Residual plot | done | have | |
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
| Recalculate fit when data change (Auto, Manual) | partial | rethink | marked stale today; a live fit that refits on change, with the stale badge only when refitting fails |
| Fit results saved into the project as Origin's report sheet | partial | need | saved as a workbook with parameters, curve and residuals, not as Origin's report tree |
| Fits stored in the file read back as fits | partial | file-only | those made in Exodus come back live; Origin's own reports are read for link cells only |
| Simulate curve from a model | missing | rethink | function plot with a model (Graph types) |
| Dose-response, IC50 / EC50 lines, enzyme kinetics, standard curve (Pro, life science) | missing | skip | life-science GUI mode; the Hill model in the library covers the fit |
| Fit ODE, piecewise fit, sequential fit, neural network regression (Pro Apps) | missing | skip | |
| Quick Fit gadget | missing | have | the fit card on a selected region is the same thing, live |

### Peaks and baseline

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Peak Analyzer wizard (goals: integrate, find, subtract baseline, fit) | partial | rethink | one workspace on the graph: baseline, peaks, fit and residuals live; its choices are not saved with the project |
| Baseline: anchor points by hand, end points, 2nd derivative, ALS / arPLS, XPS (Shirley, Tougaard), rubber band | partial | need | constant, line, anchors dragged on the graph, polynomial, ALS, arPLS, rubber band, Shirley; no Tougaard |
| Subtract baseline into a new column | done | have |  |
| Peak finding: local maximum, window search, 1st / 2nd derivative, residual method | partial | need | maxima by prominence in units of the noise, added and removed by hand; dips and shoulders are engine only |
| Peak integration: area, height, centroid, FWHM, % area | partial | need | position, height, area, FWHM of fitted peaks; centroid and area of a selected range; no % area |
| Multiple peak fit (Pro): several peaks of one function, shared widths, fit baseline with the peaks | done | have | baseline fitted with the peaks, shared widths, held values, bounds; checked against SciPy |
| Per-peak function (mix Gauss, Lorentz, Voigt) | done | have | Gauss, Lorentz, Voigt, pseudo-Voigt |
| Fourier self-deconvolution, 2D peak analysis, XRD analysis Apps (Pro) | missing | skip | specialist Apps |
| Batch peak analysis over many spectra | missing | need | with batch fitting |
| Align peaks (App) | missing | skip | |
| Pick peaks reported in the file (Origin's peak reports) | missing | file-only | report trees of peak fits are among the muted links |

### Signal processing

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Smoothing: Savitzky-Golay | done | have | live preview, checked against SciPy |
| Smoothing: adjacent average, percentile, FFT filter, LOWESS / LOESS, binomial | partial | have | moving average, median, LOWESS, low pass; percentile is engine only |
| FFT, IFFT (amplitude, phase, power; windows) | partial | need | amplitude and power density with windows; phase and IFFT are engine only |
| FFT filters: low, high, band pass, band block, threshold | partial | need | low pass; the others are engine only |
| Convolution, deconvolution | partial | need | engine only |
| Correlation (cross, auto) | partial | need | engine only |
| STFT, 2D FFT, IIR and FIR filter design, Hilbert, envelope, decimation, coherence (Pro) | missing | skip | signal-engineering depth; outside a figure tool |
| Wavelets: CWT, DWT, denoise (Pro) | missing | skip | |
| Rise / fall time gadget | missing | skip | |
| SNR, power spectral density, EMD, ICA, DTW, rainflow (Pro Apps) | missing | skip | |

### Data manipulation and time series

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Sort | missing | need | see Worksheet |
| Frequency count, discrete frequency, 2D frequency (binning) | missing | need | backs histograms |
| Data binning by X with mean / sum per bin | missing | need | low priority |
| Moving average | partial | need | in Process; not yet a formula function |
| Time series tools: decomposition, ARIMA, stationarity, time series pivot (2025) | missing | skip | econometrics |
| Text to columns, Flash Fill, Smart Formula (2025 to 2026) | missing | skip | spreadsheet cleaning; do it before import |
| Mirror columns / sheets (2026b) | missing | rethink | a column reference in a formula already mirrors without copying |
| Add columns to many sheets at once (2026b) | missing | skip | |

## Statistics

Origin has most basic tests; OriginPro adds the rest. The audience here runs a t-test or an
ANOVA now and then, and uses a statistics package for anything deeper.

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Descriptive statistics of a selection (N, missing, mean, SD, SE, min, max, sum, median) | done | have | live in the inspector, compensated sums; Origin writes a report sheet |
| More descriptive values: quartiles, IQR, skewness, kurtosis, CV, mode, geometric mean, CI of mean | missing | need | small additions to `stats.rs` |
| Statistics on Columns / Rows written to a sheet | missing | need | an "insert as table" action on the inspector |
| Graphical Summary (2026) | missing | skip | a dashboard of the inspector's numbers |
| Statistics by group (a group column) | missing | need | mean and SD per group feeds every bar chart in a paper |
| Correlation coefficient: Pearson, Spearman, Kendall, partial (Pro) | partial | need | Pearson, Spearman, Kendall and a matrix; no partial correlation |
| Normality tests: Shapiro-Wilk, Kolmogorov-Smirnov, Lilliefors, Anderson-Darling, D'Agostino | done | need | [statistics.md](statistics.md) |
| Outlier tests: Grubbs, Dixon Q | done | need |  |
| Distribution fit (Pro) | missing | skip | |
| One-sample, two-sample (Student, Welch), paired t-test | done | need | Welch is recommended first; the checks stand beside the result |
| t-test on summarized data, t-tests on rows (Pro) | missing | skip | |
| Variance tests (chi-square, F), equal variance (Levene, Brown-Forsythe, Bartlett) | partial | need | F, Levene, Brown-Forsythe, Bartlett; no chi-square test of one variance |
| One / two proportion tests, Poisson rate, chi-square goodness of fit, contingency chi-square, Fisher exact (Pro) | partial | need | goodness of fit, contingency chi-square and Fisher exact; no proportion or Poisson tests |
| One-way ANOVA (with Welch) | done | need |  |
| Two-way ANOVA | done | need | type III, unbalanced data |
| Three-way, repeated measures, MANOVA, ANCOVA, linear mixed effects (Pro) | partial | need | one-way repeated measures; the others need a linear model engine |
| Means comparison: Tukey, Bonferroni, Holm, Dunnett, Games-Howell, Scheffe, Fisher LSD | done | have | feeds the significance brackets |
| Nonparametric: Mann-Whitney, Wilcoxon signed rank, Kruskal-Wallis, Friedman, sign test, 2-sample KS, Mood's median (Pro) | partial | need | all but Mood's median; exact p with ties |
| Significance plot from test results (2027) | partial | have | makes a new graph; not yet onto a selected chart |
| General linear regression, best subset, logistic, Poisson, probit regression (Pro) | missing | skip | |
| PCA (Pro) | partial | need | loadings, scores and a graph; no biplot |
| Cluster analysis (k-means, hierarchical), discriminant analysis, PLS, factor analysis (Pro) | missing | skip | |
| Decision tree, random forest, SVM, other machine learning Apps (Pro) | missing | skip | |
| Survival: Kaplan-Meier, Cox, Weibull, life data, reliability (Pro) | partial | need | Kaplan-Meier and log-rank; no Cox, Weibull or reliability |
| ROC curve (Pro) | done | need | with DeLong interval |
| Power and sample size (Pro) | missing | skip | |
| SPC, control charts, process capability, Gage R&R, acceptance sampling (Pro) | partial | have | control charts and process capability with confidence intervals; no gauge study, no acceptance sampling |
| Design of experiments, Taguchi, Monte Carlo (Pro) | missing | skip | |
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
| Adjust: brightness, contrast, gamma, levels, histogram equalization, invert, hue, saturation | missing | skip | ImageJ / Fiji is the tool; Exodus draws the result |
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
| Export a graph as PNG | partial | need | command line `--png` only; features.md Next 6 |
| Export as SVG | partial | need | command line `--svg` only (`crates/plot/src/svg.rs`) |
| Export as PDF with embedded fonts | missing | need | the format journals and LaTeX want; CoreGraphics PDF context, later a std-only writer for other OSes |
| Export as TIFF (journals still ask for 300 to 600 dpi TIFF) | missing | need | PLOS, Elsevier and others list TIFF; ImageIO writes it |
| Export as EPS | missing | skip | PDF replaced it; EPS cannot hold transparency |
| Export as EMF / WMF | missing | skip | Windows Office formats; reconsider with the Windows build |
| Export as JPG, BMP, GIF, TGA, PCX, PSD, CGM, AI, DXF | missing | skip | lossy or obsolete for figures |
| Transparent background (PNG, TIFF; 2024b) | missing | need | |
| Size, DPI and margins of an export (Export Graph Advanced) | missing | rethink | export at a journal width (single column 85 to 90 mm, double 170 to 180 mm) with fonts checked at final size; no DPI arithmetic for the user |
| CMYK colour space | missing | skip | journals convert themselves today |
| SVG text as outlines, interactive SVG with tooltips (2024b) | missing | skip | outlines break editing in Illustrator; tooltips are web, not paper |
| Batch export of every graph | partial | need | command line exports every graph; a menu item for all graphs of a folder |
| Copy Page (graph to the clipboard as PDF and PNG) | missing | need | paste into Keynote, PowerPoint, Word, Illustrator |
| OLE embedding of a live graph in Word / PowerPoint (edit in Origin from Office) | missing | skip | Windows COM; copy as PDF is the portable form |
| Send Graphs to PowerPoint / Word / OneNote (Apps) | missing | rethink | export the selected graphs as one PDF or as numbered PNGs in a folder; drag a graph tab into Keynote |
| Graph Publisher App | missing | rethink | the journal-width export above |
| Layout page (graphs, sheets, text on one page) | partial | rethink | drawn with live graphs, texts are edited and saved, exported in every format; no new pages, placed graphs cannot be moved yet |
| Layouts stored in files | partial | file-only | 25 pages in the corpus open ([format/layout.md](format/layout.md)); EMF pictures show as a named frame |
| Export a sheet, report or note as PDF / HTML / MHTML | missing | skip | print to PDF |
| Report table copied as HTML (2027, for AI tools) | missing | skip | Copy gives TSV |
| Slide show of graphs | missing | skip | |
| Movie creation, animated GIF | missing | skip | |
| Print a graph | missing | rethink | system print from the PDF |

## Programming and automation

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| LabTalk scripting, Script and Command windows | missing | skip | a second programming language for one-off tasks; Exodus's one-off tasks are formulas and direct manipulation |
| LabTalk scripts stored in a project (buttons, object scripts, `.ogs` notes) | missing | file-only | keep, show as text, never run |
| Origin C (compiled C dialect, NAG library) | missing | skip | |
| Embedded Python (3.14 in 2027), originpro package, Python Console | missing | rethink | Exodus stays a tool, not a runtime: a documented command line plus a plain-text project sidecar let any Python script drive it from outside |
| Python in column formulas, fitting functions, import filters | missing | skip | the formula language covers formulas; typed models cover fits |
| X-Functions (hundreds of named operations with generated dialogs) | missing | rethink | each Exodus operation is a pure, tested function; expose the useful ones as command-line verbs (`exodus fit`, `exodus export`, `exodus convert`) |
| X-Function Builder, HTML dialogs, Developer Kit | missing | skip | |
| Code Builder IDE | missing | skip | |
| COM automation server, DDE, Orglab, OriginExt | missing | skip | Windows-only plumbing |
| R console, Rserve, MATLAB console, Mathematica link, LabVIEW VIs | missing | skip | |
| Apps from the File Exchange, App Center, Apps Gallery | missing | skip | a store inside the app; the useful Apps are rows of this list |
| Batch processing with an analysis template over many files (summary sheet) | missing | rethink | command line: `exodus apply <project-with-analysis> <data files...>` writes one project or table per file; in the app, drop files onto a book that has an analysis |
| Analysis templates (`.ogwu` with report sheets) | missing | rethink | a project with live formulas and fits is itself the template; re-import replaces data and everything follows |
| Auto import on folder change (2024b) | missing | rethink | the file check of the import section (size and modification time, every 2 s and after events, no watcher API) is there for single files; folders are not |
| Scripted offscreen UI driving | done | have | `exodus --script` (a test tool) |
| Headless export of every graph | done | have | `exodus --svg`, `--png` |
| Plain-text format for graphs made in Exodus | done | have | `.exodus-graphs`, fully round-tripped over the corpus |

## App and UI

| Origin capability | Exodus today | Verdict | Note |
|---|---|---|---|
| Project Explorer tree | partial | need | browse, fold, open, drag into panes done; rename, delete, move, new folder missing |
| Project Browser search and bulk rename (2025b) | partial | need | search is done (a field over the tree, see the next row); bulk rename is missing |
| Find in project, Find in project files (2026, F3) | partial | need | done for one project: Cmd-F or the magnifier searches names, long names, cells, notes and graph texts; across files and matrix values later |
| Window switcher with thumbnails (Ctrl-Tab, 2025b) | partial | have | Ctrl-Tab moves focus between panes; folders show windows side by side |
| MDI child windows, cascade, tile, floating windows (2023b) | done | rethink | panes, tabs and splits per folder replace overlapping windows ([folders.md](folders.md)) |
| Duplicate a window (Ctrl-drag, Window > Duplicate) | missing | need | |
| Rename a window | missing | need | |
| Window states: hidden, minimized | partial | file-only | hidden windows read; keep the state |
| Object Manager (list, tree view of operations, 2027) | partial | rethink | the inspector lists layers; analyses belong next to their data in the inspector, not in a fourth panel |
| Mini toolbars on every selection (2017+) | missing | rethink | the inspector follows the selection; a mini toolbar repeats it under the pointer |
| Toolbars (Standard, Graph, 2D, 3D, Format, Style, Tools, Mask, Arrange, Object Edit) | missing | rethink | no toolbars: the inspector, keys and the context menu |
| Context menus on graphs, tree, tabs | partial | need | tree, worksheet, sheet and pane tabs, graph page, plot, axis, text, legend, note; missing Rename, Duplicate, Delete (features.md Next 10) |
| Search box over menus, toolbars and Apps (2025b) | partial | rethink | the system Help search finds menu items; a command palette (Cmd-K) over every action is the better form |
| Customizable menus, toolbars and shortcut keys (2025b) | missing | skip | Mac conventions and a short shortcut list are enough |
| Keyboard shortcut list | missing | need | small |
| Repeat last action (2026) | missing | need | low priority |
| Tooltips on controls | partial | need | features.md Next 7 |
| Status bar hints | done | have | |
| Messages Log, Results Log | missing | rethink | the warnings panel (`w`) plus the undo history name what happened |
| Reader warnings: what the file holds that is not shown | done | have | Origin has no equivalent; Exodus says what it left out |
| Dark mode (2024) | done | have | chrome follows the system, the page stays paper-white by design |
| Light and dark, Reduce Motion respected | done | have | |
| GUI modes: Default, Stats, Life Science, Compact (2025b to 2027) | missing | skip | one interface |
| Learning Center, Origin Central, sample projects | missing | skip | a short help page is enough |
| Preferences (Options dialog: fonts, numeric format, page, paths, open / close) | missing | need | few: default font, number display, new-graph look |
| Units of the page (inch, cm, mm, points) | partial | need | points only; mm for journals |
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
| Google Sheets connector, web connectors | missing | skip | |
| Real-time co-editing | missing | skip | Origin has none either |
| Project audit log, project history | missing | rethink | the edit journal (File and project) gives a readable history for free |
| Password protection | missing | skip | |
| Licensing: node-locked, concurrent, dongle, student, academic, commercial | missing | skip | Exodus has no licence server by design |
| Origin vs OriginPro split | missing | skip | one product |
| Windows, Linux, Mac | partial | need | Mac only; Origin is Windows only, so a Mac build is already an advantage, but most users are on Windows |
| Opening files from newer Origin versions (Origin 2023 stopped writing `.opj`) | done | have | every `.opju` of the corpus opens; records the reader does not know are kept as bytes |
| Deterministic output (same SVG and bytes on every machine) | done | have | Origin's exports differ by machine fonts and DPI |
| No locale in numbers | done | have | Origin follows Windows regional settings for decimal commas |

## Rethinks worth doing

Places where Exodus can be clearly better than Origin, not just equal.

**Origin's own thumbnail as the fallback (done for `.opju`).** Of 4 109 graph windows in the corpus 3 072 are drawn faithfully, 187 with stand-ins, 720 with parts left out (toggle to Origin's picture), 130 not at all: 101 show Origin's thumbnail, 29 (`.opj` and five old `.opju`, which store none) show the reason only. Thumbnails are 200 px.

**Origin's own thumbnail as the fallback.** Every `.opju` stores a PNG preview of each window,
and Exodus already reads them (`opju_thumbs.rs`). A pie, a ternary graph, 3D bars and
3D scatter are warned about and not drawn. Showing Origin's picture in its place, clearly
marked "Origin's preview, not drawn by exodus", turns every undecoded window from a hole into
something the user can still read, point at and export. It costs almost nothing and makes the
long skip and file-only tail of this list far less painful.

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

**Export for the journal, not by DPI.** Origin's Export Graph Advanced asks for DPI, size and
margins. The user wants "single column, Nature" or "double column, 180 mm". Exodus can export
at a chosen physical width, scale fonts and line widths honestly, and warn when a tick label
ends up under 6 pt at print size or two plot colours are hard to tell apart for colour-blind
readers. PDF for LaTeX, TIFF for the journals that ask, PNG and Copy Page for slides.

**A peak workspace instead of the Peak Analyzer wizard.** Origin's Peak Analyzer is a wizard of
pages (goal, baseline mode, baseline points, subtract, find peaks, fit, report) where going back
loses work. Exodus can show all of it on the graph at once: the baseline as an editable curve
with anchors, found peaks as handles, the sum of peaks over the data, residuals below, areas and
FWHM in the inspector, every change refitting live. The fit engine, the analytic Jacobian and
the honest convergence badge are already there.

**Fit comparison without a comparison tool.** Origin's Fit Compare and Rank Models are separate
Pro dialogs. Exodus's fit card switches models with one click; it can keep the previous result
and show AIC, BIC and the F-test against it every time, so "is ExpDec2 better than ExpDec1" is
answered where the question arises.

**Masks and filters that never lose data.** Origin's masking, Data Filter, Worksheet Query,
Extract, Split and Data Slicer overlap and copy data around. Exodus can offer two things: a
mask (this point is excluded, here is why, shown greyed in sheet and graph) and a row filter
(only these rows take part, stored in the file). Both are undoable and visible; nothing is
deleted or copied. Reading Origin's own masks and filters correctly comes first, since fits and
plots in a file depend on them.

**Drag instead of Plot Setup and Layer Contents.** Origin's Plot Setup is a three-pane dialog to
say which column goes on which axis of which layer. Dragging a column header onto a graph adds a
plot; onto the right edge, a right Y axis; onto a panel of the canvas, that panel. The plot strip
already shows each plot type with the real data before it is made; that preview-first habit is
worth keeping for every plot command.

**Import that watches instead of Data Connectors.** Origin's import wizard, `.oif` filters,
Data Connectors, periodic refresh and Auto Import on folder change are five mechanisms for "this
book comes from that file". Exodus can import with a live preview whose guesses are corrected
by clicking, keep the settings with the book, and watch the source: when the file changes, the
book offers a refresh, and live formulas, fits and graphs follow.

**A command line instead of LabTalk, Origin C and COM.** Origin's automation is Windows-only
plumbing and two in-house languages. Exodus's operations are pure, tested functions already;
exposing them as command-line verbs (`export`, `fit`, `convert`, `apply`) with plain-text inputs
and deterministic outputs lets any language, any CI job and any Makefile drive it, on any OS,
and keeps the app free of an embedded runtime.

**Several projects open, windows dragged between them.** Origin holds one project at a time and
offers File > Append to combine. Exodus already opens each file in its own window; dragging a
book or graph from one to the other (with its data references carried along) replaces Append,
Import Project and copy-paste of windows.

**Quick Look for `.opju`.** Mac users of Origin files have nothing in Finder today. The embedded
thumbnails make a Quick Look extension cheap: press space on a project and see its graphs. It is
the kind of small, native thing that makes Exodus the obvious tool for anyone who receives
Origin files.

**A journal of edits instead of autosave.** Origin autosaves copies every few minutes. Exodus
can append every edit to a small sidecar as it happens: after a crash it replays them, after a
reopen it still has the undo history, and the same journal is a readable audit of what changed.

## features.md corrections

Where features.md (as of 2026-12-07) and the code disagree, or where the code holds something
features.md does not list. features.md is not edited here.

1. **Parameter bounds** (Fitting, "missing"): the engine has them. `crates/fit/src/model.rs`
   `Param { lower, upper }` and `ParamState::AtLowerBound / AtUpperBound`; only the fit card
   lacks fields. Better: partial, "engine only, no UI".
2. **Global / shared-parameter fit** (Fitting, "missing"): `crates/fit` exports `fit_global`
   with `GlobalDataset::param_map` and per-dataset statistics; no UI uses it
   (`grep fit_global crates/app` finds nothing). Better: partial, "engine only".
3. **Weights** row is right, but the same pattern repeats for **fixed intercept**
   (`LinearOptions::intercept`) and **multiple linear regression** (`linear_fit` takes any
   number of columns): both exist in `crates/fit/src/linear.rs`, neither has a row.
4. **Fit report contents**: the report shows parameter confidence intervals, the covariance and
   correlation matrices (`fitview.rs` around lines 1382, 1505, 1664). features.md lists only
   "Confidence and prediction bands: missing", which reads as if no confidence figure existed.
   Add a done row for parameter CIs and matrices.
5. **Line connection types**: spline, B-spline, Bezier, horizontal / vertical / centred steps and
   2- and 3-point segments are read and drawn (`model::Connect`, `crates/plot/src/layout.rs`
   `Connect::Spline` and after). No row; add as read-only.
6. **Grid lines** ("missing: not in the model"): true for cartesian layers, but polar layers
   draw rings and spokes (`crates/plot/src/layout.rs`, "Grid: rings and spokes"). Say so in the
   note.
7. **Box chart** ("data points over the box not drawn"): outliers beyond the whiskers are drawn
   as symbols (`layout.rs`, `outliers` in the box layout). The note should say only the full
   data overlay is missing.
8. **Resize the project tree** ("fixed 240 pt"): the width is `TREE_W.min(width * 0.3)`
   (`layout.rs` line 66), so it shrinks in narrow windows; it still cannot be dragged.
9. **Masks in files** (done): the mask block of each dataset is decoded
   ([format/mask.md](format/mask.md)); masked points are drawn red, left out of statistics and
   fits, and kept byte for byte on save.
10. **Excel workbooks inside a project**: nothing in `crates/opj` handles Origin's embedded Excel
    windows and no row mentions them. Add one under "Reading fidelity".
11. **Data filters in files** (Origin 9.1+ column filters that hide rows from plots): not decoded
    and not listed. Add under "Reading fidelity".
12. **Opposite-axis tick label formulas** (double X such as an Arrhenius 1000/T axis) are read and
    drawn (`model::OppositeLabels`); the "Tick label formula, factor" row could name this case,
    since it is the main use.

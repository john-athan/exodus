# Changelog

All notable changes to this project are documented here. Format loosely follows
[Keep a Changelog](https://keepachangelog.com/); `oss release` reads the
`## [version]` sections.

## [Unreleased]

## [0.4.0] - 2026-12-31

### Added

- The Project Report keeps what Exodus cannot show apart from notes about the file itself, such as a legend that still lists deleted plots. Only the first kind is a warning and marks a graph.
- Texts on graphs show the values of the analysis reports they quote.
- Polar graphs draw the grid lines and the radius axis the file stores.
- New graph > Heatmap draws a matrix, or three columns X, Y and Z, as cells, filled levels, contour lines or both, with a preview before it is made. Scattered points are gridded by linear interpolation, and the graph says so. Six colour maps, reversed or logarithmic, levels of your choice, percentiles to cut, and values on the contour lines. A new heatmap is kept in the companion file, not in the project file.
- The colours of a heatmap in the file can be changed, and Save writes them into the project file.
- Boxes, lines and texts can be made partly transparent with a slider, and Save writes it into the project file. In graphs made in Exodus the line, symbols and fill of a plot can be too; this is kept beside the project file.
- PNG, TIFF, SVG and PDF export can leave the page background transparent.
- Plots of graphs made in Exodus take point labels: Y, X, row number or the text of a column, all points or single ones. They are kept beside the project file.
- A reference line at a typed value of an axis, or at a plot's mean, median or mean plus or minus one standard deviation. It is an ordinary line object; it does not follow later edits of the data.
- Worksheet columns have the width Origin gave them. Drag the edge of a header to change it, or double click the edge to fit it. Save keeps the width.
- A column's short name can be changed: double click its header. Graphs and texts that use the column follow. Where something in the file names the column in a way Exodus cannot change, it says so and renames nothing.
- Columns hidden in Origin stay hidden, and the sheet says how many there are. A click shows them, dimmed, and Copy says when it takes hidden columns along.
- Texts, axis titles, tick labels and legends are drawn in Times New Roman where Origin set it; until now everything was drawn in Arial. The inspector changes the font, and Save writes it. A text in another font is drawn in the default font, with a warning.
- A second Y axis: right click a plot and move it there, or switch on "Second Y axis" when you make a graph from columns.
- Figures of panels, one per column: choose the number of columns, the gap, a shared X axis, letters (a), (b) and a journal width. Text shrinks with the panels unless "Keep text size" is on.
- Several graphs become one figure: choose them in the sidebar and combine them. The originals stay as they are.
- Insets: "Add Inset" puts a small graph into the corner with the most room. It shows the X range of the points you dragged over, else where the curves change most. Move it and resize it by its handles.
- A layer added by a second Y axis or an inset can be deleted again; of a graph in the file only the last layer. Save writes new figures into the project file where it can, else keeps them in the companion file. It cannot do that for a layer added to a graph already in the file: where the file takes none, Save says why, leaves the file unchanged and offers a partial copy.
- Value labels at points and columns are drawn with the position, size, colour, font, rotation and decimals the file stores.
- Areas under curves, areas between two curves, error bands, drop lines, and the reference lines and shaded ranges of an axis in `.opju` files are drawn.
- Pictures placed on a graph (EMF, JPEG, PNG and SVG), LaTeX pictures and brackets are drawn.
- A second Y axis inside one layer is drawn with its own scale. It can be read but not edited, and Exodus says so.
- Layers with X and Y exchanged are drawn turned, and the tools change the right axis.
- Category axes with two rows of names, Origin's tick label table, show both rows and their lines.
- Filled contours draw the lines and labels the file asks for, contours without a fill are drawn as lines, and contours of X, Y and Z columns are drawn.
- Symbols whose size or colour comes from a column follow that column, with their colour scale.
- One-colour gradients, coloured hatching and transparency of columns and boxes.
- Date and time stamps in texts show the date the file stores.
- `exodus --compare FILE OUTDIR` compares every graph with Origin's stored thumbnail, to find graphs that are drawn wrong without a warning.

### Fixed

- Box charts drew their boxes too large: the quartiles now follow Origin's default rule, or "weighted average right" where the graph stores it.
- Box charts stored as columns, points or means are drawn as such, not as boxes.
- Box chart legends name their parts in words and never show Origin's code.
- Long slanted category labels break into two lines instead of running off the page, and an axis title no longer lies on the tick labels.
- Filled levels, cells and the colour scale show no fine lines where two steps meet.
- Crash recovery keeps a change that was undone back to the saved state and then redone. Until now such a change to the structure of a project was lost.
- Curves with a stored X offset or Y factor are drawn where Origin draws them.
- Columns without an X column use their stored start and step as X, in the drawing and in fits, peaks and Fourier transforms. Until now both used row numbers. A copied column keeps them.
- Numbers in quoted analysis reports lost a digit where digits repeat: 1.5888838 was shown as 1.588838.
- Axes that run backwards are drawn that way and keep their tick step.
- Boxes stand over their own names where a graph has hidden box charts.
- Grouped columns and boxes, and the legends that name them, show the colour of each series.
- Columns have the width Origin gave them. Stacked and 100 % stacked columns are stacked.
- Curves of a group without an X column of their own, curves stored outside the worksheets and error bars in legends are no longer left out.
- Long category names wrap instead of being left out.
- Scaled-down texts sit where Origin puts them, and a legend longer than the page no longer shrinks the graph.
- Axis titles that link to a cell show its text.
- Empty graphs say why they are empty.

## [0.3.0] - 2026-12-27

### Added

- Heatmaps made from worksheet cells are drawn sharp at any size and follow the cells when you edit them. Until now Exodus showed Origin's small stored picture. The numbers Origin can print inside the cells are not drawn yet.
- Colour scales stand where Origin put them, left or right of a graph or lying above it, with Origin's titles, labels and number formats.
- Axes whose labels are a formula of the value, like `x-100` or `(10^7)/x`, show the result.
- Unsaved edits survive a crash. Exodus writes down every edit as you make it; the next time you open the file it offers to restore them, and Undo works across the restore.
- Save writes graphs you made in Exodus into the project file, `.opj` and `.opju`. A graph the file cannot take stays in the companion file, and the save says why.
- Origin files with a single graph or workbook (`.ogg`, `.oggu`, `.ogw`, `.ogwu`) open and save.
- Column formulas are kept in the project file. Exodus shows the formula Origin stored for a column, and the column follows when you edit the data it reads.
- Statistics in the inspector: describe columns or groups, or say what your data are and get the fitting test recommended, with its assumptions beside the result. t-tests, ANOVA, rank tests, pairwise comparisons, correlation, counts, PCA, clusters, ROC and survival. A result can be added to the project as a worksheet, with a graph where one helps.
- Fits are saved in the project file, with their curve, parameters and residuals in a workbook, and are live again when you open the file. This also works for graphs made in Exodus. Removing a saved fit takes its workbook out again, unless something else uses it.
- More on the fit card: bounds, an X range, confidence and prediction bands, statistical and direct weights, twelve more functions such as Voigt, Hill and log-normal, one fit for every plot of a layer, and global fits with shared parameters.
- Process, a new tab for a selected curve: smooth, differentiate, integrate, interpolate, normalize, average, subtract, divide, take the spectrum or remove a baseline. The result is previewed on the graph while you change the settings, and Apply writes it into new columns that say how they were made.
- Peaks, a new tab: a baseline, the peaks found and a fit of all of them, live on the graph. Drag baseline points and peaks, click to add a peak, mix peak shapes, hold values or set bounds.
- Matrices and images are drawn as pictures over their axis values. Measure a line profile or a region, smooth, remove a background, find and count objects, crop, turn, bin, compare two pictures. Results are new matrices and tables, the original stays, and Save writes them into the project file where it already holds a matrix; otherwise they are kept in a file beside it. PNG, JPG and TIFF files open as matrices on the Mac.
- Layout pages open, with their graphs live, their pictures and texts. Double click opens a graph of the page. Texts can be changed and saved, and a page exports like a graph.
- 3D surface graphs are drawn, exported as vectors and turned by dragging. 3D bars and 3D scatter show Origin's picture.
- Worksheet tables, polygons and polylines on graphs are drawn; a table follows the cells of its workbook. A legend keeps its other entries when the sample of one is not known.
- Quality control: control charts with Nelson's rules, and process capability with confidence intervals.
- A comparison of groups makes a graph with significance brackets, with stars or p values. The brackets can also go on a graph of the groups that is already there. A histogram can carry its density curve, and correlations are shown as colours.
- Keep a project tidy in the sidebar: rename, move, duplicate and delete windows and folders, insert, rename, duplicate and delete sheets, make workbooks, folders and notes, and edit notes. Every step can be undone and is saved into the project file. In large files the step works beside the window.
- Draw lines, arrows, rectangles and ellipses on a graph, with snapping, and change their colour, width, dashes, arrow heads and fill.
- More of a figure in the inspector: axis line colour and width, colours of numbers and titles, tick label angle, text colour, box and turn, layer position and size, page size with journal widths, fill of columns, edges of open symbols, colour, width and caps of error bars.
- Change which columns a plot draws, and the order in which plots are drawn. Save writes all of it into the project file.
- Worksheets: sort by one or more columns, find and replace, go to a row, fill down and fill series, remove duplicate rows, reduce rows, transpose into a new book, move columns. Columns with a live formula are computed again instead of being shuffled, and a step that would break a link, a point label or a fit is refused with the reason.
- Mask and unmask cells, rows and points of a graph. Save writes the masks.
- Export a sheet or a selection as CSV or TSV with every digit, and Copy With Labels for Excel. `exodus --csv` writes every sheet of a project.
- Selected points show their area, maximum, width at half height and centroid.
- A warning when an analysis report says that its data had a filter, since Exodus shows all rows.

### Fixed

- Projects with many analysis reports open much faster: 0.4 instead of 9 seconds for one of 41 MB.
- Axis lines, also those along the top and right of the frame, and error bars are drawn with the width and colour stored in the file.
- A saved fit keeps its entry in the legend of the graph.
- Shaded regions keep the transparency set in Origin instead of covering the graph in solid colour.
- Heatmaps no longer show fine lines between their cells.
- Deleting a column that a heatmap reads is refused with that reason, instead of leaving the heatmap without its data.
- Boxes and bars drawn on a heatmap lie on it, not behind it.
- Workbooks can be added to projects that hold datasets without a window.

## [0.2.1] - 2026-12-27

### Changed

- New icon: four sheets of coloured glass cut along a peak, like the artwork on the opening screen. It replaces the plot with axes and markers on the Mac, on Windows and in the browser.

## [0.2.0] - 2026-12-26

### Added

- Desktop view, now the default: a folder's windows float where Origin left them, in the same stacking order and with the same window in front. Move, resize, snap and raise them, put them on the shelf along the bottom, or point at a name in the sidebar to see where a window lies. Exodus remembers the arrangement.
- One button, or V, switches between the desktop and the grid. Each keeps its own arrangement.

### Changed

- A project opens in the folder that was open in Origin.

## [0.1.0] - 2026-12-20

### Added

- Open Origin `.opj` and `.opju` projects on Mac, Windows and the [web](https://exodus.kaleve.dev/). Try the bundled example or run the web editor offline from a single HTML file.
- Browse graphs by thumbnail, search the project and arrange tabs or split panes. Use the same light and dark workspace on all three platforms.
- Follow a point to its source row, compare traces at the nearest X value and open the editable workbook at the selected cell.
- Edit worksheet values, labels and formulas. Change graph styles, axes, ticks, grids, text and legends. Fit curves and create graphs from worksheet columns.
- Compare the drawing with the stored Origin preview. Check for omissions in the figure, Project Report and export preview.
- Export PNG and SVG on all platforms. Desktop also exports PDF and TIFF and imports CSV, TSV and Excel files.
- Review what can be saved, keep a separate copy and protect edits until browser writes finish. Unchanged projects round-trip byte for byte.

See the [workspace tour](docs/interface.md), [save support](docs/saving.md) and [web limits](docs/web.md) for details.

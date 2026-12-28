# Follow a figure back to its data

Choose **Try Example** in Exodus. The example is a local copy of `Urbach.opju`. It opens on Graph15, a set of six spectra. You can try editing, fitting, saving and exporting without overwriting the bundled file.

[Opening screen](../assets/interface/launch.png) · [Folder on the desktop](../assets/interface/overview.png) · [Folder as a grid](../assets/interface/grid.png) · [Dark appearance](../assets/interface/night.png) · [Narrow window](../assets/interface/compact.png) · [Peak fit](../assets/interface/analysis.png) · [Figure with two panels](../assets/interface/panels.png)

![Hovering over the blue spectrum in Graph15 identifies the 120 K trace and row 770.](../assets/interface/figure.png)

## Find the measurement

1. Choose **120 K** in the inspector and open **Source**. The first selection in the example is **Book1 → Sheet1, row 770**. AB holds the X value **1.5597740** and AC holds the Y value **0.6554340**. The figure adds about **+3.0740** to Y for display. The worksheet keeps the original value.
2. Switch to **280 K**. Exodus looks for the nearest sampled X on the new trace, here **M and N, row 433**. Use ↑ and ↓ to step through the rows. Click a point in the drawing to start at a different measurement.
3. **Open Workbook** takes you to the editable sheet. Use the return button in the toolbar to get back to the same selection in the figure.

![The source table shows AB and AC first. The inspector separates the original values and the display offset.](../assets/window.png)

The compact Source table is read-only. X and Y stay visible even when their columns are far apart. The selected row follows the plotted sample through masks, offsets, reversed axes and changes of scale. A formula, a matrix plot or a missing or ambiguous column can leave a trace without a usable pair of worksheet cells. Check the inspector for the reason.

## Change a line

Use **Style** to change the color, width or connection. Drag the width slider to preview a change. Release to record one undo step, or press Esc during the drag to cancel. Choose the additional style controls for symbols and plot types. **Fit** opens the curve fitting tools. **Process** smooths, differentiates and more, and **Peaks** finds and fits peaks over a baseline. Save writes fits into the project file where it can take them, otherwise into a file beside it, and Exodus says which.

## Check what will travel

Choose **Graph3** in the sidebar and open **Compare**. The left page is the drawing Exodus can export. The right page is the preview Origin stored in the file. The preview may be small or out of date. Choose **Slider** to move a divider across the two images.

![Graph3 drawn by Exodus beside the preview Origin stored, both with the fit table.](../assets/interface/compare.png)

When the drawing leaves something out, the page names it and the warning remains visible in Export. **Report** explains the figure's issues. **Project Report** in the sidebar covers the whole project. For a graph that Exodus cannot draw, the stored picture may be the only available view. Look for its preview badge. Export and Copy Graph are unavailable in that case.

## Share a figure or a project

- **Export** shows the drawing, print dimensions and text size. For Graph15, select PNG, 114 mm and 600 dpi for a **2693 × 2154 px** image. A change of appearance leaves the figure colors and paper alone. Desktop also offers PDF and TIFF. SVG and PNG are available in the browser.
- **Save** in the toolbar reviews the destination. **Save a Copy** leaves the original alone and continues editing in the copy after a successful write. The File menu and the usual save shortcut still save directly. Desktop keeps a backup before the first overwrite.
- If a change cannot be saved, review the affected items. **Save Partial Copy** skips unsupported new workbooks and leaves affected sheets or graphs as they were. Your session keeps every change.
- When the browser offers a download, check the downloaded file before choosing **I Kept the Copy**. **Keep Editing** retains the unsaved changes in this tab. The download leaves the original file alone.
- Save writes new graphs into the project file. One the file cannot take, such as a new heatmap, stays in a [companion file](companion-graphs.md) on desktop: include it when sharing. In a browser, export a picture of it before closing the tab.

![Graph15 in the export sheet with the PNG preview and a print width of 114 mm.](../assets/interface/export.png)

## Move around a project

Use the sidebar to search names, labels and cell contents. The filter beside Search narrows the tree to graphs, workbooks and matrices, notes and reports, or graphs with warnings. **Overview** shows the windows of a folder on a desktop: each where Origin left it, with the same one in front. Click a window to raise it, drag its title to move it, drag an edge to resize it, or put it on the shelf along the bottom. Point at a name in the sidebar to see where its window lies.

The **Grid** button puts all windows side by side instead, and **Desktop** leads back. Each view keeps its own arrangement. In the grid a large folder scrolls, and you can drag a divider or split a pane. A folder keeps its own tabs and focused window.

On a narrow screen, open the project and inspector from the ends of the toolbar. Esc closes an open panel. Source moves beside the graph in [a wide, short window](../assets/interface/landscape.png). On touch screens you can tap a point, scroll a table, pinch a figure and drag the comparison divider.

| Keys in the workspace | Action |
| --- | --- |
| **?** | Open the guide |
| **G**, **S**, **C** | Open Figure, Source or Compare when available |
| **I**, **F** | Toggle the inspector or hide and restore both panels |
| **+**, **−**, **0** | Zoom in, zoom out, fit the page |
| **V** | Switch between desktop and grid |
| **Ctrl-Tab**, **Shift-Ctrl-Tab** | Next or previous window |
| **W**, **D** | Open Project Report or switch appearance |
| **F6**, then **Tab** or **Shift-Tab** | Focus and move between workspace controls, including from a worksheet |
| **Return** or **Space**, **Esc** | Use a focused control or dismiss it |
| **Cmd-F** or **Ctrl-F** | Search the project |
| **Cmd-Z** or **Ctrl-Z** | Undo the last change |

When editing text or cells, keys go to the editor. A system preference for reduced motion, increased contrast or reduced transparency changes the workspace where supported. The browser and Mac window expose a description of the current selection. The drawn controls do not yet form a complete screen-reader navigation tree.

## About these images

These captures come from the running app's offscreen renderer. The [design study](design/v2/README.md) shows the original proposal. [Urbach.opju](https://zenodo.org/records/19114867) by Mirjana Dimitrievska and Lara Kim Linke (2026) is licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The images show the Exodus rendering and interface, including rounded readings and labels. The distributed project is unchanged.

[Saving details](saving.md) · [Web support](web.md) · [Keyboard and menu reference](mac-app.md) · [Testing](testing.md)

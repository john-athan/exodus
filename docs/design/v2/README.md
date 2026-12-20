# Exodus · Interface study 02

This document records the proposal before implementation. See the [workspace tour](../../interface.md) for the released app and its current behavior.

[Compare the designs](compare.html) · [Try the prototype](prototype.html) · [See the nine-page visual guide](Exodus-02.pdf)

**Make a figure recognizable before the user reads its name.** The opening image turns a stack of spectra into a glass sculpture. When a project opens, its actual graphs take over. Each graph gets a thumbnail. Each trace gets a miniature of its data. A point on that trace leads directly to its two cells.

![Graph15 in the light workspace. A floating readout identifies the 120 K trace and row 770.](screens/05-inspect.png)

## Review the design

Open the HTML files locally in a current desktop browser. Both work offline. In [Compare](compare.html), choose any of five screens and drag across it. The first design appears on the left. **A** shows the first version, **B** the refinement and **S** the split. The comparison uses captures of both studies at the same window size. Keep the two HTML files together so **Try prototype** opens the matching screen.

The [prototype](prototype.html) starts on Graph15. Press **0** for the opening screen or **?** for the guide. Try this sequence.

1. Choose **120 K**, then **Source**. At the starting energy, Book1 → Sheet1 highlights **AB and AC, row 770**. The stored Y is 0.6554340. The figure adds a vertical offset of about +3.0740. The inspector shows them separately.
2. Choose **280 K**. The closest energy is now in **M and N, row 433**. Click a row, then use ↑ or ↓. **Open Workbook** and return to Graph15. The same point stays selected. Change line width and undo the change. Press **F** to hide both panels on a desktop or **D** to switch appearance.
3. Press **4** for Graph3 and choose **Slider**. The saved Origin preview contains Table8 and a picture that Exodus omits. Move the divider, then open **Export**. The warning follows the drawing.

**Scope.** This offline prototype is a design proposal. It includes six example windows, the 35 columns and 1,600 rows of Book1’s first sheet, eight rows of Book2 and 144 report entries. Color, width, undo, search, filters, source selection and comparison work in memory. Open and drop lead to the example. Worksheets are read-only. Fitting, saving and exporting are simulations. The study calculates output dimensions. It cannot open your own file, fit a curve or write a file. Reloading resets the study. The production app and [first proposal](../README.md) are unchanged.

## What changed

| Decision | Why it matters |
| --- | --- |
| [Daylight](screens/01-open.png) and [night](screens/02-night.png) opening art share the icon’s peak. The wordmark, buttons and privacy message are live text. | The identity belongs to Exodus. The workspace stays quiet enough for a researcher’s own colors, type and line weights. |
| [One toolbar](screens/04-figure.png) groups Figure, Source and Compare. Zoom lives next to the page. A filter in Search replaces a permanent row of switches. | The selected window, current view and export action have distinct positions. Search and overview stay available. |
| The [project sidebar](screens/03-overview.png) shows thumbnails and the inspector uses miniature traces, column pairs and a checkmark. | A collaborator can match a known shape to its data even if the file uses names like Graph15 or repeats a color. |
| A [source table](screens/06-source.png) opens below the page. The row, X and Y roles, and Y offset remain visible. | Hover is temporary. A click selects the nearest sampled energy for this spectrum. A user can reach the same data from the plot list without precise pointing. |
| [Comparison](screens/07-compare.png) names omissions and identifies the saved preview. [Export](screens/08-export.png) shows the drawing and print dimensions. | A small, possibly stale thumbnail cannot promise what the exported file contains. Keep project-wide messages in Project Report. |

**Space tradeoff.** At 1440 × 900 the first study gave Graph15 872 × 698 CSS px. With both panels visible, this version gives it 838 × 670. Hiding them expands it to 919 × 735. Retaining thumbnails and readable controls is worth testing against that 34 px reduction in width. With the source open, the page is 616 × 493 and the table is 235 px tall.

## Visual specification

The design adapts Apple’s guidance on [related toolbar controls and inset sidebars](https://developer.apple.com/videos/play/wwdc2025/310/), [nested corner geometry and compact inspector shapes](https://developer.apple.com/videos/play/wwdc2025/356/) and [translucent navigation](https://developer.apple.com/videos/play/wwdc2025/219/). The study uses these ideas in the shared Exodus layout. Its surfaces are an HTML approximation. The host should keep its own menus, file dialogs and window controls.

| Role | Light | Dark |
| --- | --- | --- |
| Workspace / behind paper | `#F4F5F8` / `#EFF1F5` | `#18191C` / `#131417` |
| Primary / secondary text | `#1D1D20` / `#60616A` | `#F2F3F6` / `#B1B2BB` |
| Selected row / secondary text | `#CDE2FF` / `#064EAE` | `#214779` / `#C1DEFF` |
| Focus outline / link | `#116AD9` / `#075BCC` | `#84BFFF` / `#74B7FF` |
| Paper | White unless specified by the author | Same as light |

- **Geometry.** At 1440 × 900 allow 254 px for the project area, 296 for the inspector and 76 for the toolbar. Inset the sidebar by 10. Use a 21 px outer radius, 10–12 for nested rows and 4 for the paper. Keep fine borders for groups. Reserve the strongest shadow for the page and sheets.
- **Type.** Use the platform system face. Start at 19 for the window title, 16 for inspector headings, 13 for controls and 12 for secondary labels. Align numeric columns on the right, with tabular digits and a true minus. Use 26 px source rows. Preserve full precision in the underlying values.
- **Color.** Use one primary action per surface, with white text over `#006CE0` to `#005DCE`. The paper retains the author’s colors in both appearances. The inspector adjusts the darkest strokes at night and the yellow stroke in daylight for contrast. The swatch and figure keep the specified color. Include a text label or shape for every consequential state.
- **Space and input.** Below 1180 px, open the inspector over the workspace. Below 950, do the same for the sidebar. At 560 and below, stack comparisons. Keep the X/Y pair visible in [narrow windows](screens/09-compact.png). Support keyboard focus return, Escape, reduced motion, contrast and opaque fallbacks. At a 390 px touch width, the main toolbar buttons have 40 px targets. The table’s Close control is 36 px. Check precision on real touchscreens.
- **Motion.** The selection moves in 185 ms. The table and panels enter in 190 ms. Reduced motion skips those transitions. Use the existing [motion rules](../../motion.md) for native builds. Do no animation work at rest. A highlight, readout, selection ring or shadow must never enter an exported figure.

## Build order and acceptance checks

The [shared scene](../../../ARCHITECTURE.md) already draws the interface. Use the existing Rust and system font paths. Keep the HTML and full-resolution art in this review package. For shipping, prepare small local assets for each platform and use opaque fills wherever the renderer lacks a suitable material.

1. **Protect work first.** Resolve the [browser save finding](../save-check.md) independently. In [the browser bridge](../../../web/exodus.js) and [save handling](../../../crates/app/src/save.rs), associate acknowledgement with both the operation and the document revision. Keep edits and close protection until write and close succeed. Test cancellation, failed close and further edits during a pending save. A download can only confirm that it started.
2. **Build one real view.** Implement the light and dark Graph15 layouts in [theme](../../../crates/app/src/theme.rs), [layout](../../../crates/app/src/layout.rs) and [draw](../../../crates/app/src/draw.rs). Keep hit testing and rendering on the same rectangles. Preserve [folder state](../../../crates/app/src/folderview.rs), split panes, tabs, multi-selection, existing shortcuts and the [offline web policy](../../web.md). Test an empty folder, 16 panes, missing previews and long names. Make the active window reachable immediately.
3. **Connect the inspector.** Use [selection](../../../crates/app/src/selection.rs), [sheet view](../../../crates/app/src/sheetview.rs) and [plot style](../../../crates/app/src/plotstyleview.rs). Resolve plot IDs, source references, axis transforms, units and display offsets from the model. This study maps the six temperature labels by hand. Carry IDs through every interaction. For ambiguous data, offer a plot list and an explicit unresolved state. Cover repeated colors, masks, duplicate X values, unsorted data, multiple layers and nonadjacent columns. One drag should create one undo step.
4. **Verify the handoff.** Use [drawing fidelity](../../../crates/opj/src/fidelity.rs), [the stored preview](../../../crates/app/src/originview.rs) and [export](../../../crates/app/src/exportview.rs) to distinguish complete, approximate, incomplete and unsupported figures. Label preview-only content and disable unavailable actions with reasons. Verify Graph3’s omissions. Compare Graph15 exports in both appearances at 114 mm and 600 dpi against the 2693 × 2154 px baseline. Explain when fits last only for the session or [companion graphs](../../companion-graphs.md) travel separately.

## Evidence and open questions

The [original inspection](../README.md) covers revision `a43fc36`. For this iteration I checked the offline prototype in Chrome for Testing on macOS, with keyboard and pointer input, ten viewport sizes across eight study states and additional layout checks at 42 widths from 320 to 2360 px. I compared clicked points, displayed values and vertical offsets against the extracted sheet for all six traces. I checked the guide, search, filters, undo, drawer focus, comparison, export calculations and reduced motion. Touch emulation at seven sizes covered tapping rows, switching curves, opening the full sheet and swiping the comparison divider. I also tested all five links from the comparison viewer to the prototype with networking disabled.

The prototypes have not been tested with users or native accessibility APIs. Before adopting the design, alternate the two versions with five people who receive Origin files. Ask them to identify a figure from a printout, find its X/Y cells, undo a style change, identify a missing object and return a copy. Note whether they discover the source without prompting, which actions require help, and whether anyone believes an incomplete drawing or cancelled save is complete. Test VoiceOver, Narrator, keyboard-only use, screen scaling and real touch input on the target platforms.

### Art and data

The [ImageGen studies and exact prompts](concepts/prompts.md) include [the workspace exploration](concepts/workspace.png), [icon](concepts/icon.png), [daylight art](concepts/light.png) and [night art](concepts/dark.png). The day and night images vary slightly in geometry. Switch between them as stills. The final screenshots come from the working HTML study. The generated editor image is an art reference only.

[Urbach.opju](https://zenodo.org/records/19114867) by Mirjana Dimitrievska and Lara Kim Linke (2026) is licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The study uses Exodus figure exports, stored previews and a subset of the data. Changes include window descriptions, selected rows, abbreviated labels, miniature traces and rounded readings. The original project file is unchanged.

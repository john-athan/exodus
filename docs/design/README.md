# Exodus design plan

This is the original design study for revision `a43fc36`. See the [refinement](v2/README.md) and the [implemented workspace](../interface.md).

[Visual walkthrough (PDF)](Exodus-design.pdf) · [Interactive prototype](prototype.html) · [Opening concept](concepts/01-open.png) · [Graph concept](concepts/02-focus.png) · [Dark concept](concepts/03-source-dark.png)

**Make the path from a figure to its measurements obvious.** A collaborator receives an Origin project, recognizes a figure from a paper, checks which cells it uses, makes a supported change and returns a copy. At each step Exodus should tell them what they are looking at and what will survive the handoff.

![The proposed dark workspace. The 120 K line is selected, Book1, Sheet1 and columns AB and AC are visible beneath the graph.](sample/source.png)

### Try it in a minute

Open the downloaded [prototype.html](prototype.html) directly in a browser. It works offline. On **Graph15**, choose **Show source**. At **120 K** the selected measurement is in **Book1 → Sheet1 → AB (X) and AC (Y)**, row **770**. Switch to **280 K**. The nearest energy is now in **M and N**, row **433**. Try clicking elsewhere on a curve or using ↑ and ↓ in the highlighted worksheet. Open the workbook and return. Compare **Graph3** to its stored preview before exporting.

Press **?** for the guide. Keys **0–7** jump to Open, Overview, Focus, Source, Compare, Warnings, Export and Save. These shortcuts, the study guide and the Desktop/Web switch are review aids.

This is a proposal for the shared app. The standalone study includes six windows, all 1,600 rows and 35 columns of Book1’s first sheet, and eight rows from Book2. Curve styling and undo work in memory. Open, save and export are simulations. The study cannot read a personal file, edit a cell, run a fit or write a file. The [three ImageGen concepts and prompts](concepts/prompts.md) explore appearance. Use the prototype for layout, data and behavior.

## What the current app taught us

I inspected revision `a43fc36`, exercised the macOS binary offscreen and ran the web build in Chrome for Testing with [the bundled example](../../web/example.opju). Windows observations come from shared code and documentation. These are inspection findings and proposed solutions. No user testing has taken place.

| Observed at 1440 × 900 | Recommendation |
| --- | --- |
| The active folder opens collapsed. Its 16 views start 130 points down a scrolling layout, cutting off the top row. The focused Graph15 page occupies 340 × 272 points. Double-clicking a tab already maximizes it. | Expose **Overview / Focus** as a reversible control. Reveal the active path and place the selected pane fully in view. Focus gives the same page about 872 × 698 in the study. |
| Book2 sits beside Graph15. The six traces actually use Book1, which has 32 sheets. Only seven tabs fit in its initial pane. | Label every trace with its X/Y columns. Reveal the exact sheet on demand. Add a searchable sheet list beside the tabs. |
| The graph inspector can stop after eight plots. Opening style controls displaces the list. | Keep a scrollable layer and plot list visible while editing, with selection and source always in sync. |
| The status bar reports **144 warnings** for the project. Graph15 has no known drawing omissions. Graph3 lacks a picture and Table8. | Show the selected figure's condition first. Let people compare it to the stored preview and expand project diagnostics separately. |
| The web landing screen accepts a click anywhere. Opening the example competes with install, source and attribution links along the bottom. | Give **Open project** and **Try example** distinct targets. Identify `.opj` and `.opju`, explain local processing and keep drop support. |

Origin users will recognize the folder and window model of [Project Explorer](https://docs.originlab.com/origin-help/project-explorer/) and the source workbook command in [Object Manager](https://docs.originlab.com/origin-help/object-manager/). [Origin Viewer](https://www.originlab.com/Viewer/) already covers viewing and copying. Exodus can make the next steps particularly easy for someone who has never used Origin.

## Build in this order

### 0 · Make browser save feedback reliable

**Ship this independently.** In a local web test I edited Book2 cell A1, invoked Save As and cancelled the simulated picker. While the picker was pending, the title lost its edited dot and Exodus painted “Saved to launched.opju”. After cancellation the close guard was still off. Zero writes occurred. A separate delayed write also cleared the guard before the stream closed.

[The web host](../../crates/platform-web/src/host.rs) passes the suggested name to the app. [The browser bridge](../../web/exodus.js) returns success when it schedules the picker or write. [Delivery](../../crates/app/src/save.rs) and [save feedback](../../crates/app/src/saveview.rs) then treat it as complete. The [project checks](../saving.md) verify the bytes. Browser delivery needs its own acknowledgement.

- Track the document, destination, history revision and operation ID. Keep the edited indicator and close guard until the matching write **and close** succeed. Keep the old handle until then. Ignore stale results and preserve edits made while saving.
- Distinguish **Saving…**, **Saved to filename**, **Save cancelled · Changes kept**, **Couldn’t write · Retry / Save a copy** and **Download started · Original unchanged**. A download has no confirmed filesystem result. Give the user a way to confirm they kept the copy before discarding changes.
- Extend [the browser check](../../tools/web-check.mjs) with a deferred picker, `AbortError`, denied permission, write and close failures, retry, fallback download and edits during save. Assert the visible status, title, handle, bytes and a cancelable `beforeunload` event after every transition. See the [reproduction notes](save-check.md).

### 1 · Make the project legible

Build the shell and opening screen in [the shared app](../../crates/app/src/) using `theme.rs`, `layout.rs`, `draw.rs`, `web.rs` and `folderview.rs`. Keep system menus, window controls, title dragging, open panels and Cmd/Ctrl shortcuts. Preserve [the browser’s local-only policy](../web.md). Show the example’s credit and keep installation and source links accessible.

For a new arrangement, open the active folder one level, reveal its selection and show the folder overview. Give each pane an expand button. A tree choice or explicit Focus opens one window. Selecting the pane inside Overview still supports working across panes. Use `split.rs` to restore the previous arrangement exactly, including custom splits, tabs, zoom and scroll. Saved [folder layouts](../folders.md) win. Navigation never adds undo entries.

Search retains its current project-wide scope, including cells, objects and axes. Quick filters narrow the tree only. Keep matrices, notes, subfolders and the project root accessible. Draw only visible previews and reuse existing scenes on large projects.

**Ready when** a person can locate Graph15 and return to the same grid using visible controls or the keyboard. Test an empty folder, 16 panes, a saved split, duplicate names, long Unicode labels and a project without previews.

### 2 · Keep the figure and source connected

Use the existing model’s [column references](../../crates/model/src/lib.rs) and `selection.rs`, `view.rs`, `sheetview.rs` and `plotstyleview.rs`. A curve hit and its plot row select the same layer and plot. Let people disambiguate overlapping curves from the list. Use a linked legend or descriptive column name if available, otherwise display **AC vs AB**. The temperature labels in this study were matched manually. Never infer a scientific association from color, row order or nearby text.

**Show source** opens a read-only table below the page, scrolled to the linked columns. Keep X and Y roles explicit, with row numbers, units and missing values. Use separate styling for referenced columns and the editable cell cursor. **Open workbook** moves to the real sheet. **Return to graph** restores the trace and view, even across folders. If a link is ambiguous or missing, say so and offer the candidate sheets without guessing.

The example demonstrates why the mapping matters. The 120 K series at row 770 has a stored Y of about 0.6554. Its vertical display offset is +3.0740. Show both separately. A click on a smooth line reveals the nearest sampled X for this spectrum. Label a missing or off-axis value and omit its marker. For general projects, use the renderer’s point-to-row mapping, especially on transformed axes, unsorted data or repeated X values.

**Ready when** all six pairs work in both directions with mouse and keyboard. Verify nonadjacent columns, masks, filtered ranges, duplicate book names, multiple layers and a source in another folder. Check style undo, fit settings and existing point selection.

### 3 · Explain differences before export

Use [the existing fidelity assessment](../../crates/opj/src/fidelity.rs) in `originview.rs`, `draw.rs` and `exportview.rs`. The prototype compares a real Graph3 export with the small image stored in the project.

| Drawing status | What a collaborator needs |
| --- | --- |
| Faithful | No interruption. In the detail view say “No known issues with this drawing.” This makes no claim about the experiment. |
| Approximate | Name the affected element and offer Compare when a preview exists. |
| Incomplete | Name the omissions next to the graph and again in export preview. Label the Exodus drawing as the output. |
| Unsupported | Label the stored preview as read-only. Disable graph editing, copying and export with a reason. If there is no preview, explain what could not be drawn. |

The stored picture can be old, low resolution or absent. Show its dimensions and keep it separate from live edits. Group the **144 displayed entries** in this example by cause. There are 95 omitted legend entries, 24 unresolved label variables, 11 tables, 7 formula/link warning groups, 5 pictures and 2 structure or metadata entries. Preserve the full messages, file offsets and existing jumps to unambiguous objects. The production grouping should use structured causes, independent of message wording.

**Save project** names the target and what it includes. Explain [desktop companion graphs](../companion-graphs.md) and session-only fits when relevant. **Export graph** previews just the printed page. Offer desktop PDF, SVG, PNG and TIFF, and browser SVG and PNG. Keep the 85, 114 and 174 mm presets, custom sizes, raster resolution and warning for text below 6 pt.

**Ready when** a person can identify what Graph3 will omit before committing. Match the baseline I verified in the Mac app. At 114 mm and 600 dpi, Graph15 exported as a **2693 × 2154 px** PNG with 12.1 pt minimum text. Exports in both themes were byte-identical. Preserve that result with a selected curve and the source table open.

## Visual specification

Keep the existing peak mark. Its curves can fill the opening screen. Once a file opens, give the author's graphics the strongest color and the most space. Keep the graph page white in either theme unless the author specifies a background. Never draw app indicators, selection or the dotted workspace into an export.

| Role | Light | Dark |
| --- | --- | --- |
| Header | `#102239` | `#0B182A` |
| Inspector / navigation | `#FFFFFF` / `#F5F8FC` | `#192637` / `#152131` |
| Area behind paper | `#E5EDF6` | `#0C1624` |
| Text / secondary | `#132136` / `#52647A` | `#EEF3FC` / `#B1C0D2` |
| Selected text / fill | `#1346BB` / `#DFEAFF` | `#C6DCFF` / `#183D75` |
| Warning text / fill | `#8B4906` / `#FFF2DB` | `#FFCC7C` / `#49321B` |

- **Controls.** Use white on `#1859DF` for the main action in both modes (5.94∶1). Reserve blue for actions and selection, amber for an explanation and green for a confirmed result. Pair color with text, a check or an outline. Use consistent 1.75-unit strokes on a 24-unit icon grid.
- **Type and spacing.** Use the system font at 13 for controls, 17–21 for headings and 12 with tabular figures for measurements. Space elements in multiples of 4. Set control height to 32–34 and source rows to 26. Keep full worksheets at their current row height of 22. Use fine dividers between adjacent surfaces. Limit shadows to paper and dialogs.
- **Layout.** At 1440 × 900 allow 52 for the header, 48 for view controls and 32 for status. Start side panels at 232 and 304. A resizable source occupies about a quarter of the height. Below 1180 let the inspector slide over the page. Below 950 do the same for navigation. Stack comparisons on narrow screens. Keep dialogs within the available height and actions reachable.
- **Access.** Target [4.5∶1 for normal text](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html), [3∶1 for required visual cues](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html) and [24 CSS px minimum targets](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html), with larger touch controls. Add a visible focus ring, [tree keyboard navigation](https://www.w3.org/WAI/ARIA/apg/patterns/treeview/), Escape and focus return. Respect [reduced motion](../motion.md). Expose named controls, state and save feedback through native accessibility APIs and browser semantics alongside the drawn scene.

## Decide whether to ship

1. **Test with five collaborators** who receive Origin files, including first-time users. Alternate the current and proposed flows on matched projects. Ask them to find a graph, identify its X/Y data, change and undo a line style, spot a missing object and return a copy. Record first click, completion time, wrong turns and whether they can name the output. A proposed threshold is four of five unaided completions per task and zero mistaken beliefs about a successful save. Any lost edit blocks release.
2. **Verify the shared renderer.** Keep Rust, the existing scene primitives and system fonts. Update the approved palette and deliberate collapsed-folder expectations together with their tests. Extend [the scripted checks](../../crates/app/tests/scripts/) for folder placement, inspector, warning jumps, preview, export and keyboard navigation. Retain the white-paper invariant. Update coordinate-driven web tests and rerun `tools/validate.sh`.
3. **Check the real platforms.** Review light and dark, scaling, long labels, keyboard only, screen readers and offline operation on macOS, Windows and web. The prototype was exercised in Chromium across ten sizes from 320 × 640 to 1440 × 900. This checks layout and interactions only.

## Example and credit

[Urbach.opju](https://zenodo.org/records/19114867) by Mirjana Dimitrievska and Lara Kim Linke (2026), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The study uses an [Exodus rendering of Graph15](sample/graph15.png), other rendered figures, embedded Origin previews, warning messages and worksheet data from Book1 and Book2. It rounds displayed values, adds descriptions and links selections for demonstration. The original project is unchanged.

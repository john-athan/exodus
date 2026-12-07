# ordinate as a Mac app

Everything in the window is drawn through `scene`. Native are the menu bar, the open and save panels,
the alert for a file that cannot be opened, and text input.

## Menus

The menu bar is data in `crates/platform-mac/src/menu.rs`; AppKit builds it from there and
`ordinate --ui` prints it with each item's state into `menus.txt`, since menus cannot be
rendered offscreen. Items that act on a window go to `App::menu_state` and `App::perform`
(`crates/app/src/menus.rs`).

| Item | Key | Does |
|---|---|---|
| Open..., Open Recent | Cmd-O | Open panel for .opj and .opju; the system's recent list |
| Save | Cmd-S | Writes the sheet changes into the file, or explains why nothing was written ([saving.md](saving.md), "In the app") |
| Save As... | Shift-Cmd-S | Save panel for the file's own extension; the window then shows the new file, its layout and graphs files copied beside it |
| Close Tab | Cmd-W | Closes the open tab; with none, the window (the title says so) |
| Close Window | Shift-Cmd-W | Closes the window |
| Undo, Redo | Cmd-Z, Shift-Cmd-Z | The history, titled with the step ("Undo X range of 2 linked graphs"); in a field, "Undo Typing" |
| Cut, Copy, Paste, Select All | Cmd-X, C, V, A | The open field; else, in a worksheet, Copy puts the selected cells, rows or columns on the pasteboard as tab-separated values (numbers as the shortest text that reads back as the same double, no locale, missing values empty), Cut copies and clears them as one undoable step, Paste writes a tab-separated block at the selection as one undoable step (rules in [worksheet.md](worksheet.md)), and Select All takes every cell of the focused grid |
| Show/Hide Inspector | Cmd-Opt-I | |
| Plot > Plot Selected Columns... | Cmd-P | Opens the plot strip for the selected worksheet columns; the graph it makes is kept beside the project ([companion-graphs.md](companion-graphs.md)) |
| Fit Page, Zoom In, Zoom Out | Cmd-0, Cmd-=, Cmd-- | The focused graph's page (plain `0` still fits too) |

Cmd-W closed a tab before the menu bar existed, so it still does; the window has Shift-Cmd-W.

A split refuses to make a view narrower than 220 pt or shorter than 160 pt and says so in the
status bar. Splitting a maximized view splits only what is on screen: the new view shares the
area with it while the rest stays hidden; a double click on either tab shows every view again.

Scripted, offscreen checks of the window: [testing.md](testing.md).

## Documents

Each file is its own window. More open from File > Open, Open Recent, the Finder, the Dock
icon and a file dropped on a window; a file that is already open brings its window forward.
From a shell, `ordinate a.opj b.opju` opens both; a file that cannot be read stops the process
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
  ordinate that the file does not hold yet).

`tooltip T` in a script logs what the pointer at T would show. Offscreen runs cannot show the
native tooltip itself.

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

## Custom fit model

The fit card's ninth chip, Custom, takes a formula in x, such as `y = y0 + A*exp(-x/t)`
(`customfit.rs`, `fitcustom.rs`). The independent variable is `x`; every other name is a
parameter, listed in the order it first appears, each with a start value (1 until typed over,
by name). The formula goes through `ordinate_expr::FitModel`, so the fit uses the analytic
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

`tools/bundle.sh` builds release, draws the icon with `ordinate --icon` (an ordinate axis, a
peak and its points), packs it with `iconutil`, writes `Info.plist` (bundle id
`dev.kaleve.ordinate`; .opj and .opju as imported types `com.originlab.opj` and
`com.originlab.opju`, role Viewer: saving works, but its close, quit and save panel paths have not been checked in a live window yet) and installs into
`~/Applications` through the fleet's `install-app.sh` from oss-kit.

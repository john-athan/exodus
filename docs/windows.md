# Exodus on Windows

`crates/platform-win` is the Windows layer: Win32 for the window, menus, dialogs, clipboard and
input, Direct2D for drawing, DirectWrite for text, WIC for PNG and TIFF. No crate and no
binding generator: the calls are declared by hand in `ffi.rs`, the only file with `unsafe`
(COM objects are called through vtable slot numbers read from the mingw-w64 headers). Shared
types (`App`, events, actions, the menu outline) live in `crates/shell`, also used by the Mac
layer, so `crates/app` has one code path; it picks the platform crate in `src/platform.rs`.

## Build

For both release executables, use Git Bash with the x64 MSVC toolchain on Windows.

    tools/build-windows.sh native

This builds `target/package-windows/Exodus.exe` for Explorer and `exodus-cli.exe` for
scripts, then checks a worksheet edit and readback with the packaged CLI. The Windows
CI job attaches the two executables to successful pushes to main as `windows-x64`.

To build only the graphical package on Windows, use

    cargo build --release -p exodus-app --features windows-gui

This produces `target/release/exodus.exe` with the Windows GUI subsystem. Startup errors
appear in a native message box. For command-line work, omit `--features windows-gui` so
that script output stays in the terminal.

`crates/app/build.rs` runs `rc.exe` (Windows SDK) and puts `windows/exodus.manifest` (per-monitor
v2 DPI, common controls 6, UTF-8 code page, long paths) and the icon into the exe. Without a
resource compiler the exe still builds and says so.

From a Mac or Linux (a real exe, for Wine and for a look):

    brew install mingw-w64 && rustup target add x86_64-pc-windows-gnu
    tools/build-windows.sh gui        # graphical package under target/windows-app
    tools/build-windows.sh            # console build for the CLI
    tools/build-windows.sh debug      # console build for the live test

The graphical and console cross-builds have separate output paths. The shared icon comes
from `assets/launch/icon.png`, which `assets/launch/icon.py` renders in Blender. Regenerate the nine-size resource with
`exodus --windows-icon crates/app/windows/exodus.ico` on a desktop build.

File types: `exodus.exe --register-file-types` registers `.opj` and `.opju` for the current
user (HKCU, no administrator; Open With and double click); `--unregister-file-types` removes it.
No installer is made; one would call the same flag.

## Testing without a Windows machine

| Where | What | Proves |
|---|---|---|
| `tools/validate.sh` on a Mac | `cargo clippy --target x86_64-pc-windows-msvc` for everything but `platform-mac`, `-D warnings`; unit tests of the pure parts | the code type-checks against the Windows API as declared; key and modifier mapping, DPI math, menu outline to Win32 menu, accelerators, the PDF writer, glyph outline parsing, paths |
| `tools/build-windows.sh` | links a real `exodus.exe` with mingw | every function imported from a DLL exists (a wrong name fails at link time), the manifest and icon embed |
| `tools/wine-script.sh` | runs the corpus-free `--script` regression scripts natively and under Wine, diffs the state log, keeps both sets of PNGs | the app logic and drawing path on Windows binaries |
| CI job `windows` (`ci.yml`) | `tools/validate.sh` on `windows-latest` with MSVC: tests, the scripts through the binary, PNGs uploaded as `windows-shots` | the same on real Windows. Not yet run: nothing has been pushed |
| CI job `windows`, step "Live window test" (`tools/windows-live-test.sh`) | `exodus.exe --selftest-window synth:400x6 <outdir>`: a real window, real messages sent to it by a timer inside the app, a picture of the window (PrintWindow, the screen copy if that is blank) and the app's state after each of 15 steps, in `windows-shots/live-window` | the real Win32 path: window creation, the window procedure, mouse, key and character messages, the wheel, size, DPI and double click on the title strip, the clipboard both ways, Direct2D presenting to the window |

The live window test sends its messages with SendMessage from inside the process, with the
modifier keys set by the test, so it does not need the machine's keyboard or mouse; it does need
a desktop session, which a runner has. What it cannot show: the feel of mouse and touchpad, Direct2D
device loss, IME, high DPI between two monitors, the dark title bar, dialogs, clipboard to other
programs, drag and drop from Explorer. Those need one session on Windows (open a project,
scroll, zoom, type in a cell, Save, Open Recent, drop a CSV, change the system theme). The
vtable slot numbers and struct layouts were checked against the headers, but a wrong one is a
crash that only a run on Windows finds.

### Wine

Install with `brew install gcenx/wine/wine-stable` (the cask in homebrew-cask is disabled). The
app is unsigned, so macOS refuses to start it until you run, once,
`xattr -dr com.apple.quarantine "/Applications/Wine Stable.app"`. On the machine this was written
on that step was not done (it is the owner's to do), so `tools/wine-script.sh` has not run yet
and no log comparison exists. Expect these differences, which are Wine's or the fonts', not bugs
to bend the code around: Wine draws Direct2D through its own renderer, so anti-aliasing and text
rasterization differ from Windows; it ships few fonts (Segoe UI, Consolas and Cascadia are often
missing, so measurements fall back and widths in the state log differ); IME, the dark title bar,
per-monitor DPI and shell items in the file dialog are partial. Lines that depend on text width
(column widths, tab widths) are the ones likely to differ between the Mac and Windows logs; they
differ on real Windows too, since CoreText and DirectWrite measure differently.

## Decisions

- **Workspace.** Launch without a file for Open Project, Try Example and Guide. The
  shared [workspace](interface.md) uses the native caption above the toolbar. Double-click
  empty title space to maximize. Windows high contrast and transparency preferences
  feed the workspace theme. The paper and the figure keep their original colors.
- **Navigation.** F6 enters the workspace controls from a worksheet. Use Tab or Shift-Tab
  to move through them. Press Return to activate and Esc to dismiss. The window does
  not yet expose individual drawn controls to Narrator.
- **Keys.** Ctrl is Cmd: menus show `Ctrl+S`, the app sees `cmd`. Tab, Page Up and Page Down keep
  `ctrl`. AltGr gives no modifier; the Windows key is never reported. Accelerators are matched
  in the key handler (not a Win32 accelerator table), so a disabled item does nothing, as on
  the Mac.
- **Menus.** The outline is the Mac one without the application and Window menus; Quit is
  File > Exit, About is in Help. Open Recent is kept in `%APPDATA%\Exodus\recent.txt` and in the
  shell's own recent list.
- **Fonts.** Document Sans is Arial, Serif Times New Roman, Mono Consolas; the interface uses
  Segoe UI Variable Text then Segoe UI, with Cascadia Mono then Consolas for code.
- **PDF.** Our own writer (`pdf.rs`, pure). Text becomes glyph outlines from GDI
  (`GetGlyphOutlineW`), so a PDF embeds no fonts and looks the same everywhere.
- **Clipboard.** Text, PNG and PDF (as `application/pdf`); no EMF or SVG.
- **Touchpad.** Precision touchpads send small wheel deltas, taken as precise scrolling; Ctrl
  with the wheel (also the pinch) zooms; Shift with the wheel scrolls sideways.

## Known gaps

- No pinch rotate, smart zoom or lookup gesture.
- Open hand and closed hand cursors are the four-arrow move cursor.
- TIFF export is encoded by WIC but not checked in a viewer.
- No EMF or SVG on the clipboard; no installer; only x86_64 is linted.
- The exe is unsigned: SmartScreen warns on first start.
- The graphical launcher and new workspace still need a live Windows check.

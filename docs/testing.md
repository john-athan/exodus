# Testing the app by script

`ordinate --script <file.opj|synth:ROWSxCOLS> <script.txt> <outdir>` opens the file (or a
generated sheet) in an offscreen window and replays a script through the same event handler the
real window uses: clicks, drags, keys, typed text, menu items, pastes. `shot NAME` renders
`<outdir>/NAME.png`; every line is timed into `<outdir>/log.txt`, a handler or frame over 16 ms
marked `SLOW`. Nothing touches the screen, the pasteboard or another application. The commands
and targets are listed at the top of `crates/app/src/script.rs`.

Menu Save and Save As are not script commands: they would write the file opened. `save PATH`
writes the sheet edits to another path through `ProjectEdit` and reads them back; it refuses any
path under `~/Downloads` and the file opened.

## Regression scripts

`crates/app/tests/scripts/*.txt` replay in `cargo test` (`script::tests`). The first line names
the project: `# file: synth:RxC`, or `# file: corpus:NAME` from the corpus (skipped when absent,
a failure with `ORDINATE_REQUIRE_CORPUS`). `expect TEXT` fails unless TEXT was logged since the
last `expect` or is in the window's state; `expectnot TEXT` fails if it is in the state. Each
script reproduces one QA finding and proves its fix:

| Script | Finding |
|---|---|
| `d2-numbers-and-text` | text that looks like a number, `1e309`, -0, cell names |
| `d4-writer-limits`, `d4-rows` | what the writer refuses is refused while typing and pasting |
| `p4-paste-copy` | a large paste and copy, whole and undoable |
| `i1-click-after-refusal` | a click lands on the field that was on screen |
| `i2-i3-splits` | a split of a maximized pane, the least pane size |
| `i4-fit-messages` | division by zero, more parameters than points |
| `w1-w2-axis` | a log axis step, no stale status after menu Undo |

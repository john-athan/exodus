# Crash recovery

Exodus writes down every edit as it happens. After a crash, opening the same file asks
"Exodus closed before 3 changes were saved", lists the last step names, and offers Restore,
Discard and Keep. There is no timer and no copy of the project.

## The journal

- It lies in `~/Library/Application Support/Exodus/Recovery/<hash of the path>.journal`,
  never beside the user's file. The web app keeps none.
- Its head names the project path, the file's size, a hash of its bytes and the app version.
- A run, an undo and a redo each append one record: `length, checksum, payload`. A half
  written or damaged record and everything after it is dropped, everything before is kept.
  Every size read is checked against what the record still holds. When damage hid steps, a copy
  of the journal stays as `<hash>.unreadable`, and Restore says so.
- It exists only while closing the window would ask. Save starts it again from the saved
  file; a close, with Save or with Don't Save, removes it.
- The record is written on the window's thread before the next event. A second thread tells
  the disk to flush it. A crash of the process loses nothing written; a power cut can lose
  what the disk had not flushed yet.
- When it cannot be written (a full disk) the window says that recovery is off. The next Save
  clears it and starts again.
- Each window holds its journal with a file lock. A second window of the same file uses a
  second journal (`.1.journal` and so on, eight at most).

## Restore

The steps run again through the same code as the first time, so Undo works across a restore.
Windows are found by kind, name and place among equal names, as ids are given anew by each
reading. Fit steps are kept as the action (plot, or plots of a global fit or of "fit all", and
every setting) and computed again, which gives the same numbers: a restored session saves the
same bytes as one that was not interrupted, apart from creation times. A save writes fits, so
nothing of them is carried over it. An import
keeps the workbook or columns it made, so the source file is not read again. A
structural step (rename, move, delete, note text) is kept as the edit and applied again; see
[format/tree-edit.md](format/tree-edit.md).

If the file's bytes are no longer the ones the journal was made for, nothing is replayed.
The sheet says so and offers Keep or Discard.

A step that cannot be kept is recorded as such and named: Restore stops in front of it, says
which one it is, and keeps the journal as `<hash>.journal.incomplete`. The serializer takes
every command type apart field by field without `..`, so a new field or command does not
compile until it is handled.

## Not covered

- Text typed into a cell or field and not yet committed.
- Undo of a structural step that was saved before the journal started: named as not kept.
- The window layout, which has its own file ([layout-file.md](layout-file.md)).
- The undo history after a normal close and reopen.

## Cost

Measured on an M series Mac, release build:

| Case | Journal time |
|---|---|
| One cell, median of 1000 | 0.004 ms |
| One cell, 99th percentile (a write that waits for the flush) | 2.6 ms |
| Paste of 1,000,000 numbers (8.2 MB) | 7.8 ms |
| Restore of that journal | 9 ms |

`cargo test --release -p exodus-app measured_cost -- --ignored --nocapture`

## Proof

`crates/app/src/recovery_tests.rs` (random edits over corpus files restore to an equal
project with equal undo states; damaged tails; two windows; a step that cannot be kept),
`crates/app/tests/recovery_kill.rs` (SIGKILL, then restore), the scripts
`rc1-recovery.txt`, `rc2-recovery-import.txt`, `rc2-recovery-tree.txt`, `rc3` and `rc4`. In a script, `recovery DIR` turns the
journal on (scripts keep none by default) and `crash` kills the process.

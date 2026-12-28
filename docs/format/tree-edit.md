# Structural changes: names, folders, notes, deletion, duplication

How `crates/opj/src/write/tree_edit.rs` changes a file's structure. Every change is read back
before it is returned: each record must be the intended one and the project the reader returns
must be the old project with the edit applied. What cannot be done that way is refused.

## Facts the writer relies on

| Fact | Seen in |
|---|---|
| The project tree's head holds the byte size of the folder tree. It is updated when the tree grows or shrinks. In `.opj` it equals the file offset of the tree's end minus the root folder's offset plus 32 (158 files). In `.opju` it is the `u32` before the `0a` that precedes the root record, and differs from the tree's length by a constant (14 in 364 files, 10 in 13), so the change in length is added to it | `10568822__NTR_OD_ratio_x_rnratio_y_smd_2023-09-27.opj`, `10056580__Gtf2b_Pdpr_Prpf19-2_Tm_data_not_fit.opju` |
| A sheet's number is byte 0x12D of its layer header. It is the `@N-1` of its dataset names. Layers are stored last used first, not in sheet order | `14016517__rhodamine_diffusion1.opju`, `Digitize1Digi` |
| A note's place in the project tree counts note windows only: the Results Log (all-zero frame) is left out | `22023199__HC.opj` |
| Note header: created and modified at 0x20 and 0x28, caret at 0x30 and 0x34, length of the label prefix of the contents at 0x3C. Contents are prefix, text, NUL, with CRLF | `18551232__THx-CNx-paper_fsTAS_data_published_2026-02_ZENODO_v1.0.opju` |
| The long name of a window is the first line of its label; the lines after it are the comments | corpus test below |

## Refused, and why

| Change | Refused when |
|---|---|
| Short name, sheet name | the old name appears inside a formula, link, script, origin storage or stored analysis that Exodus cannot rewrite. The match is by name, so it can refuse too much |
| Delete a window or sheet | something refers to it by name, or a formula of another sheet reads the sheet. Where graphs plot it, the app asks "Delete with N graphs" (one undo step, `DeleteWithGraphs`); that is offered only when every one of the graphs and then the window can be deleted, else the reason is shown |
| Duplicate a book or sheet | a column formula cannot be written into the copy |
| Delete what a fit not yet in the file stands on | its graph or data: save it or remove it first. A fit's residual graph and report follow the fit and are not renamed, moved or deleted by hand |
| Add a new fit the file cannot take beside saved fits | remove the new one first |
| Delete or add a book, matrix or note | the file holds books of data with no window: their ids follow the windows'. Deleting a graph is not affected |
| Delete a window or a sheet | the file has a [layout page](layout.md): it names what it holds, and Exodus does not rewrite those names |
| Duplicate a layout page | always: a copy would be written from the model, which holds less than the page |
| New name or text | the file ends with a search index the writer cannot update |
| New note | the file holds no note window to copy |
| Duplicate a graph | the reader warns about the graph, or [new-graphs.md](new-graphs.md) cannot write it |
| Anything | the written file does not read back as intended (for example a `.opju` with bytes after the project tree that the reader keeps but does not read) |

New empty project: not made. Window, layer, dataset and curve headers hold many fields nobody
has decoded, and Exodus ships no template, so there is nothing honest to start from. A file
with those bytes left zero would read back in Exodus and prove nothing about Origin, and a
project in a format of Exodus's own would be a second writer and reader that does not exist
yet. So there is no File > New.

## Column short name

A column's short name stands in two places: the column's header in the worksheet layer (at
0x12, at most 11 characters) and the end of its dataset's name (`Book1_B`, `Book1_B@2` on the
second sheet). Graphs and fits name a column by number, so nothing else is written
(`11043571__Figure_3.opju`). Refused where the name is kept in text that Exodus does not
rewrite: the dataset name in any record, `Sheet!B`, `]1!B`, `!(A,B)`, `col(B)`, a formula of
the sheet, the note of a saved fit, an import link, and an `.opju` column's own formula. The
search is over bytes, so it can refuse too much. Over the corpus files up to 4 MB, 728 renames
of plotted columns were carried out and every graph of those files drew the same, 42 of them
with the new name where the old one was shown.

## In the app

A structural step is applied to the document's bytes at once (`SaveState::staged`), the view
reads them again, and Save builds on them. The bytes on disk stay until Save. Undo puts the
bytes before the step back.

A structural step writes the window's fits into the file first. A saved fit is found on opening
by the names in its workbook's comments (`y:`, `x:`, `graph:`), so a rename of the workbook,
sheet or graph writes those lines anew in the same step. Deleting a fit's graph leaves its
workbook in the file, no longer live; the app says so, in the delete question too. A copy of a
fit's workbook is plain data: no graph draws its curve.

What the window holds and the bytes do not (graphs made here and not yet written, fits and
column formulas the file cannot take) is taken off before the file is changed
and put back on what is read from the changed file, references following the new names and
window ids (`crates/app/src/session.rs`). A change of a graph made here alone touches no bytes.

The crash journal keeps the edit itself, with windows by kind, name and place among equal
names, and runs it again on Restore. Undo of a structural step that was saved before the
journal started is recorded as lost and named: the journal has no file from before it.

## Proof

`crates/opj/tests/tree_edit.rs` runs every edit over the corpus and counts written, refused by
reason and wrong. Scripts `t1` to `t9`, `fit-saved-rename` and `rc2` to `rc4` (`recovery-tree`, `-notes`,
`-names-alike`) drive the app.

## Where the time of a step goes

A step changes the file's bytes, reads the result back, and then reads the window from it. In a
file of 40 to 150 MB that is 0.4 to 1.3 s, so from 1 MB on it runs on a thread
(`crates/app/src/treejob.rs`): the window stays drawn, shows the step's name, and takes no input
that changes the project until the step is in. A refusal still comes at the step. Save reads
back everything it writes, as before.

- With nothing unsaved (the common case) no file is built first: the change is tried on the
  file as it is while the file is read.
- Undo and Redo of the last step swap back the window state the step replaced. It is the one
  parsed copy kept beside the one on screen. A step further back keeps only its bytes and reads
  them again, on the thread.
- The test `a_rename_costs_one_read_and_its_undo_none` counts builds and reads, so that a
  rename cannot quietly cost a whole build again.

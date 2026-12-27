# Data filters

Origin 9.1 and later can filter a column (`x > 5`). The rows that do not match are hidden and,
unless the sheet says otherwise, plots and analyses leave them out. **Where a file stores a
filter is not known, so Exodus does not read filters: every row is shown, plotted and
fitted.** No layout is claimed here and no edit of a filter is offered.

## The search (2026-12-27, 563 corpus files and 80 window files)

| Where | What was found |
|---|---|
| Every byte of every file, and 54 720 expanded LZ4 nodes of the corpus, for "filter" | only other things: import filters (`FilterInfo`, `.oif`), analysis options (`filter` of peak finding and FFT), theme and action tags, the report notes below |
| The names of all annotation objects of all layers, where a sheet keeps hidden storage | no object for a filter |
| `ogColFilter` in window storage (`10568822__NTR_OD_ratio_x_rnratio_y_smd_2023-09-27.opj`) | a cell style among the styles of the worksheet table (beside `ogLongName`, `ogUnit`), not a condition |
| Mask blocks ([mask.md](mask.md)) | only the bytes 0 and 1, so no third state for a hidden row |

## The report notes

An analysis report says whether its input was filtered:

```text
<DataFilter NodeID="22100" Label="Data Filter">No</DataFilter>
```

The corpus holds 1 018 reports with this answer, in 101 files: 873 `No`, 26 `Nein`, 119 `否`.
All say no (example: `19151575__Fig4.opju`), so no file is known to hold an active filter.

Any other answer adds a warning that names the report and quotes the answer
(`crates/opj/src/filter.rs`). It is a warning about the file, not about one sheet or graph: the
note does not say which column was filtered. A filter that no report mentions is not seen at
all, and neither is one behind a heatmap of worksheet cells.

A sample with an active filter is needed to go further.

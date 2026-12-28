# Third-party material

Exodus has no dependencies: every crate in `Cargo.lock` is in this
repository. The one piece of third-party material in the program is the control
points of its heatmap colour maps, in `crates/plot/src/heat/tables.rs`:

| Colour map | Source | Licence |
|---|---|---|
| Viridis, Magma, Inferno | 33 entries of each table in matplotlib (https://matplotlib.org), by Stéfan van der Walt and Nathaniel Smith, Viridis also by Eric Firing | CC0 1.0 |
| Cividis | 33 entries of the table in matplotlib, after Nuñez, Anderton and Renslow, "Optimizing colormaps with consideration for color vision deficiency", PLoS ONE 13(7), 2018 | matplotlib licence (https://matplotlib.org/stable/project/license.html) |
| Blue to red | ColorBrewer's 11 class RdBu (https://colorbrewer2.org), reversed; specifications and designs developed by Cynthia Brewer | Apache License 2.0 |

The grey map is ours. The published Origin files the tests read are not in it;
`docs/corpus.md` lists each with its source and license.

The test data in `crates/fit/tests/data/nist/` and `crates/stats/tests/data/` are the
NIST Statistical Reference Datasets (https://www.itl.nist.gov/div898/strd/), works of the
US government in the public domain.

The icons in `web/` are our own, drawn for Exodus.

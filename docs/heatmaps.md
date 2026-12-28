# Heatmaps and contour plots

New graph > Heatmap takes a matrix, or three worksheet columns X, Y and Z (by their marks,
else exactly three numeric columns in order).

## The grid

- A matrix is drawn as it is.
- XYZ data with at least half the places of its x and y values taken is that grid, without a
  value changed. Missing places stay empty, and of two points at one place the first is drawn.
  The graph says both.
- Other XYZ data is gridded by linear interpolation in a Delaunay triangulation, with no
  value outside the hull of the points. The graph says so, with the grid size, which can be
  chosen. The triangulation works on positions rounded to 1/2^30 of each axis range.

## Drawing and colour

Cells, filled levels, contour lines, or both. Levels are automatic round steps, a number of
levels, from and to, or a step. Six colour maps, reverse, logarithmic, percentiles to clip,
and a centre value for the diverging map. More than 40 000 cells are drawn as a picture.

## What the file takes

Exodus cannot write a new heatmap into an Origin project: it is kept in the companion file,
and the plot strip says so before it is made. Of a heatmap the file holds, the colours can be
changed: only the colour fields of the level block in the curve data record are written
(`22643708__AlGaAs_data.opju` figure4c1), and the file is read back before it replaces the
old one. The corpus test `color_map_write` reverses every colour map of the corpus. No file
written this way has been opened in Origin.

## Checked against other implementations

On six random point sets (12 to 3000 points, among them points on one circle), against SciPy
1.18 `LinearNDInterpolator(rescale=True)`: the same nodes have a value, and values differ by
at most 1.2e-7 of a range of about 2. Contour vertices agree with scikit-image
`find_contours` to 2e-16 of the axis range (one vertex more or less where a line passes
through a node). Percentiles agree with NumPy.

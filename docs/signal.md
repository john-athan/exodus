# Curve maths, signal processing and peak analysis

The crate `crates/signal` (package `exodus-signal`) holds the engine: pure functions over
slices, no interface and no file access. It depends on `exodus-fit` only. How the app uses it
is under "In the app" below.

The formula of each function and its literature reference stand in its doc comment. This page
gives the rules and the limits.

## Rules for awkward data

`Curve::new(x, y, duplicates)` is the one way in for curves.

| Data | What happens |
|---|---|
| Missing (Origin's missing value, NaN, infinity) in X or Y | the row is left out; `scatter` puts "missing" back into its row |
| Unsorted X | sorted ascending, and `was_unsorted` reports it |
| Duplicate X | `Refuse` (error), `Mean` (averaged, counted) or `Keep` (repeated observations; functions that need one Y per X refuse them) |
| Uneven X | handled with the real X values; Fourier methods refuse it and name the row |
| Outside the data | "missing" or an error, never an extrapolation |

X counts as even when every value lies within one millionth of a step of an even grid. X
values stored in single precision can fail this test; interpolate them first.

Moving average and median work on a number of points and ignore X distances. The `lambda` of
ALS and arPLS is measured in points, so it depends on the sampling density.

Convolution, deconvolution and correlation take plain slices and refuse missing values,
because leaving a sample out would shift everything after it.

## What there is

| Module | Functions | Checked against |
|---|---|---|
| `calculus` | derivative, trapezoid, cumulative, area between limits | NumPy `gradient`, closed forms |
| `interp` | linear, monotone (PCHIP), natural spline, Akima | SciPy |
| `curves` | add, subtract, multiply, divide, average with SD and SE, common grid, normalize | by hand |
| `smooth` | Savitzky-Golay with derivatives, moving average, median, percentile, LOWESS, FFT low pass | SciPy, statsmodels |
| `fft`, `spectrum` | FFT of any length, windows, amplitude, phase, PSD, band filters, convolution, deconvolution, correlation | a direct DFT, NumPy, SciPy, Parseval |
| `baseline` | anchors, iterative polynomial, ALS, arPLS, rubber band, Shirley, Tougaard | pybaselines, a dense solve, constructed backgrounds |
| `peaks` | maxima with prominence, height, distance and width conditions, shoulders, position, height, FWHM, area, centroid, asymmetry | SciPy `find_peaks`, closed forms |
| `shapes`, `peakfit` | Gauss, Lorentz, Voigt, pseudo-Voigt and a polynomial baseline fitted together, shared, fixed and bounded parameters, standard errors | SciPy `voigt_profile` and `curve_fit` |

## What a user of the results must know

- The iterative polynomial baseline ends below the true baseline under strong peaks. This is
  the published method (it matches pybaselines `modpoly`).
- Every iterative baseline reports `converged`. A baseline that did not converge must not be
  shown as a result.
- A shoulder has a position and a height only. Its width and area come from a fit.
- A peak whose flanks do not fall to half height before the next peak has no FWHM.
- Area and centroid of a found peak use drop lines at the lowest point between neighbours.
  Overlapping peaks need a fit.
- For dips in data that lie above zero, measure from `Limits` or from a baseline, not `Zero`.
- The position of a strongly tailing peak leans into the tail (parabola at the top), and its
  asymmetry factor is then off by a few percent.
- `peakfit` gives no standard errors when the fit did not converge, when it is exact to
  rounding, or for a value that depends on a parameter on its bound. Read `warnings`.
- The Voigt function is accurate to about 1e-14 of the peak height. It is not accurate
  relative to its own value in the far tail of a nearly pure Gaussian.
- A deconvolution always reports its `residual`. What the response removed entirely cannot
  be recovered.
- Tougaard takes X in eV, subtracts the value at the low loss limit as an offset, and is
  quadratic in the number of points (at most 30 000).

## In the app

| Where | What |
|---|---|
| A selected plot, tab **Process** (also Analysis > Process) | one operation on the curve, previewed over the data while its parameters change; Apply writes, Escape leaves everything as it was |
| A selected Y column, **Process...** | the same on a worksheet column |
| A selected plot, tab **Peaks** (also Analysis > Peaks) | baseline, found peaks, fit, components and residuals on the graph, numbers in the inspector |
| Selected points of a graph | area above zero and above the chord, mean, maximum and its X, FWHM, centroid |

Apply adds ordinary columns at the end of the source sheet. The comments of each column say
how it was made, for example "Savitzky-Golay, 21 points, order 2, of column B", and the
warnings stand there too. It is one undo step. A result with its own X (a spectrum, a
derivative) is plotted in a new graph, which Save writes into the file
([saving.md](saving.md)). The Peaks tab also adds a sheet "Peaks" with position, height, area,
FWHM and their errors. All three kinds of step are kept by crash recovery
([recovery.md](recovery.md)): a restored session saves the bytes of the uninterrupted one,
apart from the creation times of new graphs (`analysis_recovery_tests.rs`, `.opj` and
`.opju`).

Undo after a Save is an unsaved change, and the next Save says what it cannot take out of the
file again: a "Peaks" sheet, a graph, a column that a hidden plot still draws, and a column
that is not stored last. Redo brings them back.

The preview, the fit, its components and the baseline take colours that stand apart from the
curve they lie on and from the white page (`ink.rs`), with a white edge. A peak outside the
shown X range says so in its row; a press on the row shows the whole curve over the graph, and
the axis stays as it is. The strip below shows data minus fit.

A baseline or fit that did not converge is shown as such and cannot be applied. A fit with
warnings is applied only through the button "Apply with these warnings".

The FWHM of a selected range lies between the outermost points above half the height over
the chord, so noise beside the top does not cut it. With two peaks in the range it spans both.

The Peaks tab keeps its choices per curve while the project is open. They are not saved and
have no undo of their own; "Reset" starts over.

Operations run in the background when the curve is long (over 5000 points, over 1000 for
LOWESS, median and baselines, over 300 for a peak fit), so typing and drawing go on. With
100 000 points (release build, 2026-12-27, other builds running): Savitzky-Golay 1.6 ms, low
pass 22 ms, spectrum 4 ms, LOWESS 73 ms.

Code: `crates/app/src/process.rs` (one function per operation, parameters as a plain value),
`processview.rs`, `peaks.rs`, `peaksview.rs`, `job.rs`.

## Speed

`cargo run --release -p exodus-signal --example bench`, one thread, Apple silicon Mac,
1 000 000 points, 2026-12-27, with other builds running on the machine:

| Operation | Time |
|---|---|
| Savitzky-Golay, 21 points, even X | 4 ms |
| Savitzky-Golay, 21 points, uneven X | 122 ms |
| Moving average, 101 points | 2 ms |
| Median, 101 points | 49 ms |
| LOWESS, fraction 0.1, 3 robust passes, default delta | 0.63 s |
| FFT, 1 000 000 | 31 ms |
| FFT, 999 983 (prime) | 102 ms |
| FFT low pass | 164 ms |
| ALS, lambda 1e7 (6 passes) | 256 ms |
| arPLS, lambda 1e7 (6 passes) | 331 ms |
| Rubber band | 5 ms |

Origin was not measured.

# Curve maths, signal processing and peak analysis

The crate `crates/signal` (package `exodus-signal`) holds the engine: pure functions over
slices, no interface and no file access. It depends on `exodus-fit` only. The app does not use
it yet.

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

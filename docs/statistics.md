# Statistics

The statistics engine is `crates/stats`: pure functions over slices and groups, with no I/O
and no UI. The app calls it from the inspector ("In the app" below).

## In the app

Select columns (or a column and a column of group names) in a worksheet. The switch at the top
of the inspector has Column, Describe and Compare; the Analysis menu opens the last two. There
are no dialogs: the panel follows the selection. The code is `crates/app/src/analysis.rs`
(what to compute and how it reads) and `analysisview.rs` (the panel).

- **Describe**: n, missing, mean, SD, SE, 95% interval of the mean, median, quartiles, minimum
  and maximum per column, or per group when a column of names is selected; the other
  quantities behind "More statistics". "Distribution" adds the normality tests, the outlier
  tests, a histogram (Sturges, Scott or Freedman-Diaconis) and a Q-Q plot.
- **Compare**: you say what the data are (independent groups, paired rows, two factors, one
  column against a value, a relation, counts, correlations, PCA, clusters, ROC curve,
  survival). A question the selection cannot answer is off and its tooltip says why. The
  tests that fit are listed with the recommended one first (Welch t-test, Welch ANOVA,
  paired t-test, repeated measures ANOVA, Fisher exact for 2 by 2 counts). The app never
  changes the test because an assumption check fails: it shows the checks and names the
  alternative.
- A result is a sentence, the statistic, degrees of freedom, p, the estimate with its
  interval, the effect size, the values used and left out, how p was obtained and the checks.
  Three or more groups get a pairwise table that names its correction. An `Error` of the
  engine is shown as its sentence.
- **Add to project** writes a workbook ("Result", one sheet per table, the data of a graph)
  with the test and the columns in the comment, and the graph where there is one, as one undo
  step. Save writes the workbook and the graph into the `.opju` or `.opj`; the crash journal
  keeps the step like any other ([recovery.md](recovery.md)). Once saved, Undo counts as an
  unsaved change and Save refuses it, since the writer cannot remove a window from a file. The
  sheets hold values: they do not follow later edits of the data. **Copy** puts the sentence
  and the tables on the clipboard.
- The confidence level is 95% and the significance level of the sentences is 0.05; neither
  can be changed yet.
- Large selections are computed on a thread. Adding a Q-Q plot of 1,000,000 values still
  holds the window for about 0.2 s (release build).
- Not in the app: control charts, process capability, kernel density.

The inspector's Column view takes mean, SD, SE, sum, median, minimum and maximum from the same
`describe`. A column with values the engine refuses keeps n, median, minimum and maximum and
says why the rest is missing.

## What every result carries

A hypothesis test returns a `Test`: its name, the statistic and its name, the degrees of
freedom, the p value as a number, how the p value was obtained (`Exact`,
`NormalApproximation`, `Distribution`, `Approximation`), the alternative, an estimate, an
effect size, the confidence interval where one is defined, the values used (per group) and
the values left out, and `checks`: the assumptions as facts (normality W and p, the variance
ratio, Brown-Forsythe p, sphericity epsilon, smallest expected count, tied values, zero
differences). A check that could not be computed has no statistic.

## Rules

- A missing value is NaN or Origin's missing double. It is left out and counted. Paired and
  multi column methods leave out the whole row.
- Where a result is undefined (too few values, no spread, all ties, an empty cell of a two
  way design) the function returns an `Error` with a sentence, never NaN.
- Values beyond 1e70 or below 1e-70 in size (other than zero), infinite values and a
  confidence level outside 0 to 1 are refused.
- Differences that are equal on paper and differ in binary (5.1 - 5.0 and 4.9 - 4.8) count as
  equal: paired tests refuse a constant difference, and signed ranks tie them.
- Everything is deterministic; k-means takes its seed from the caller.

## Descriptive

`describe`, `describe_groups`, `describe_rows`, `split_by`.

| Quantity | Definition |
|---|---|
| SD, SE | n - 1 divisor; SE = SD / sqrt(n) |
| CI of the mean | mean plus and minus t(n-1) SE |
| Quantiles, `Quantile::Origin` | Origin's default, empirical distribution with averaging (R type 2): [Origin help](https://docs.originlab.com/origin-help/descstats-dialog/) |
| Quantiles, `Quantile::R7` | R type 7, Excel `QUARTILE.INC` |
| MAD | median of the distances from the median, unscaled, as Origin |
| Skewness, kurtosis | adjusted Fisher-Pearson G1 and excess G2, as Origin (DF divisor) and Excel |
| CV | SD / mean; none when the mean is 0 |
| Geometric mean | only when every value is positive |
| Mode | most frequent value, the smallest of several; none when no value repeats |

## One and two samples

| Function | Definition | Effect and interval |
|---|---|---|
| `t_test_one`, `t_test_paired` | Student | mean with t interval; Cohen's d with the noncentral t interval |
| `t_test_two` | Student (pooled) or Welch | difference with t interval; Cohen's d (pooled SD), interval for Student only |
| `mann_whitney` | U of the first sample | rank-biserial r; Hodges-Lehmann shift with its distribution-free interval |
| `wilcoxon_signed_rank`, `wilcoxon_paired` | W+, zero differences dropped (Wilcoxon's method) | matched rank-biserial r; pseudomedian of the Walsh averages with interval |
| `sign_test` | exact binomial | share above; median with an order statistic interval |
| `f_test_variances` | var1 / var2 | the ratio with F interval |
| `levene` | ANOVA of absolute deviations from the mean, or from the median (Brown-Forsythe) | |
| `bartlett` | Bartlett 1937 | |

Rank p values are exact up to 50 values per group (50 differences). The exact distribution is
that of the observed midranks, so it stays exact with ties; SciPy and R switch to an
approximation there, or ignore the ties. A two-sided p is twice the smaller tail (at most 1), as in
SciPy's `permutation_test`; adding up all rank sums at least as far from the mean gives another
value when ties make the distribution lopsided. Above the limit: normal approximation with tie and
continuity corrections. The Hodges-Lehmann estimate is left out above 4 million pairs.

## Several groups

| Function | Definition |
|---|---|
| `anova_one_way` | table, eta squared, omega squared, R squared, residual SD |
| `anova_welch` | Welch 1951 |
| `anova_two_way` | type III sums of squares with interaction, from cell means; unbalanced data are handled (`balanced` says so), an empty cell is refused; partial eta squared |
| `anova_repeated` | one way; `test` carries Greenhouse-Geisser corrected df and p, beside the uncorrected and Huynh-Feldt p |
| `kruskal_wallis` | tie corrected H, chi-square p, epsilon squared |
| `friedman` | tie corrected, chi-square p, Kendall's W |

`compare_means` with `Posthoc`:

| Method | p | Interval |
|---|---|---|
| `Tukey` | studentized range (Tukey-Kramer for unequal n) | simultaneous |
| `GamesHowell` | studentized range with Welch df per pair | per pair |
| `Dunnett(control)` | two-sided, exact product correlation integral (not Monte Carlo) | simultaneous |
| `Bonferroni`, `Sidak` | adjusted pooled t | adjusted level |
| `Holm` | step-down | none |
| `Scheffe` | F | simultaneous |
| `FisherLsd` | unadjusted pooled t | per pair |

`dunn` compares mean ranks (tie corrected z) with `Adjust` None, Bonferroni, Holm or Sidak.
`adjust_p` applies the same adjustments to any list of p values.

## Distributions

| Function | Definition and reference |
|---|---|
| `shapiro_wilk` | Royston 1995, AS R94; 3 to 5000 values |
| `kolmogorov_smirnov_normal` | mean and SD given in advance; Marsaglia, Tsang and Wang 2003 in the body, the exact one-sided sum in the tail, the limit law above 100000 |
| `kolmogorov_smirnov_two` | exact lattice path count up to n1 n2 = 1e6, else the limit law |
| `lilliefors` | Dallal and Wilkinson 1986 p, as R `nortest`; this is what "K-S with estimated parameters" must use |
| `anderson_darling` | estimated mean and SD; D'Agostino and Stephens 1986 |
| `dagostino` | K squared, as SciPy `normaltest` |
| `grubbs` | p from t with the Bonferroni bound, two-sided |
| `dixon_q` | ratio r10, 3 to 30 values; p integrated from the exact normal theory, checked against Rorabacher 1991 |
| `qq_normal` | Blom positions (i - 3/8) / (n + 1/4) |
| `histogram` | Sturges, Scott, Freedman-Diaconis (as NumPy), a width, a count |
| `kernel_density` | Gaussian; Scott or Silverman bandwidth (as SciPy) or given |

The normality check inside other tests is Shapiro-Wilk, D'Agostino above 5000 values.

## Relations

| Function | Definition |
|---|---|
| `correlation` Pearson | t test; Fisher z interval |
| `correlation` Spearman | exact p up to 9 pairs, then t approximation; Bonett and Wright 2000 interval |
| `correlation` Kendall | tau-b; exact p without ties up to 50 pairs, else normal; Fieller's interval |
| `correlation_matrix` | every pair, pairwise complete |
| `chi_square_goodness` | Cohen's w |
| `chi_square_independence` | optional Yates for 2 by 2; Cramer's V |
| `fisher_exact` | 2 by 2; conditional odds ratio and exact interval, as R `fisher.test` |
| `pca` | covariance or correlation; eigenvalues, loadings (largest entry positive), scores |
| `kmeans` | k-means++ and Lloyd, best of 10 starts from the seed; clusters numbered by first row |

## Quality control

`i_mr_chart`, `xbar_r_chart`, `xbar_s_chart`: sigma from MRbar / d2, Rbar / d2, Sbar / c4; d2,
d3 and c4 are computed, not tabulated. X-bar charts need equal, complete subgroups. The
location chart is checked against the chosen `Rule`s (Nelson 1984, `check_rules`), the
dispersion chart against its limits only.

`capability`: Cp and Cpk with the within sigma (pooled SD, or MRbar / d2 for single values),
Pp and Ppk with the overall SD. Intervals: chi-square for Cp and Pp, Bissell 1990 for Cpk and
Ppk. The degrees of freedom of the within sigma from moving ranges are taken as n - 1, which
makes that interval a little narrow.

## ROC and survival

`roc`: points, AUC, DeLong, DeLong and Clarke-Pearson 1988 standard error with a normal
interval cut to 0 to 1, Mann-Whitney p, Youden's point. A perfectly separating score has no
standard error and no interval.

`kaplan_meier`: Greenwood standard error, log-log intervals, median with its interval.
`log_rank`: any number of groups; for two, Peto's hazard ratio (O - E) / V with interval.

## How it is checked

- `tests/nist.rs`: NIST StRD univariate and one way ANOVA sets. Where the certified digits
  cannot survive the rounding of the input to `f64` the test asks for what does: SmLs07 to 09
  (13 constant digits) agree to 3 or more digits, SmLs04 to 06 and AtmWtAg to 8 or 9.
- `tests/reference.rs`: SciPy, statsmodels, scikit-learn, scikit-posthocs, lifelines and
  published tables, each literal with its call.
- `tests/edges.rs`: undefined cases, missing values, large offsets, two values, a million
  values.

Not checked against an outside program: the Hodges-Lehmann intervals (checked by inverting the
tests), Kendall's and Fieller's interval, Bonett and Wright's interval, the control chart
rules and the Cpk intervals (no R on this machine).

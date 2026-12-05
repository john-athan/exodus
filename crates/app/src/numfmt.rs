//! Numbers as the fit card and report print them. No locale, no float noise: every string is
//! made by Rust's exact decimal formatting at a chosen precision, never by printing a double
//! that arithmetic produced. Pure and tested.
//!
//! The rules:
//!
//! * A value with a standard error is rounded to the error's second significant digit, and
//!   the error to two significant digits: `2.104372 +- 0.031204` prints as `2.104` and `0.031`.
//! * A value without an error gets seven significant digits, trailing zeros removed (the
//!   worksheet's format).
//! * The hover text gives fifteen significant digits, about all a double holds, so it shows
//!   more than the card without showing the binary residue (`0.1 + 0.2` prints as `0.3`).
//! * Very large or small numbers switch to `1.2345e-7`; the minus sign is ASCII.

/// Decimal exponent and rounded mantissa digits of `v` to `sig` significant digits, from
/// Rust's exact `{:e}` formatting. `v` must be finite and non-zero.
fn sci(v: f64, sig: usize) -> (bool, String, i32) {
    let s = format!("{:.*e}", sig.saturating_sub(1), v.abs());
    let (m, e) = s.split_once('e').expect("{:e} always has an exponent");
    let digits: String = m.chars().filter(|c| c.is_ascii_digit()).collect();
    (v < 0.0, digits, e.parse().expect("integer exponent"))
}

/// Digits `d0 d1 ...` (value `d0.d1... x 10^e`) written out in plain decimal.
fn plain(neg: bool, digits: &str, e: i32) -> String {
    let n = digits.len() as i32;
    let mut s = String::new();
    if e < 0 {
        s.push_str("0.");
        for _ in 0..(-e - 1) {
            s.push('0');
        }
        s.push_str(digits);
    } else if e + 1 >= n {
        s.push_str(digits);
        for _ in 0..(e + 1 - n) {
            s.push('0');
        }
    } else {
        let (a, b) = digits.split_at((e + 1) as usize);
        s.push_str(a);
        s.push('.');
        s.push_str(b);
    }
    if neg && s.chars().any(|c| c.is_ascii_digit() && c != '0') {
        s.insert(0, '-');
    }
    s
}

fn scientific(neg: bool, digits: &str, e: i32) -> String {
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(&digits[..1]);
    if digits.len() > 1 {
        s.push('.');
        s.push_str(&digits[1..]);
    }
    format!("{s}e{e}")
}

fn special(v: f64) -> Option<String> {
    if v.is_nan() {
        Some("NaN".into())
    } else if v.is_infinite() {
        Some(if v > 0.0 { "Inf" } else { "-Inf" }.into())
    } else if v == 0.0 {
        Some("0".into())
    } else {
        None
    }
}

/// Whether exponent `e` reads better in plain decimal.
fn plain_range(e: i32) -> bool {
    (-4..7).contains(&e)
}

/// `v` to `sig` significant digits, trailing zeros removed.
pub fn sig(v: f64, sig_digits: usize) -> String {
    if let Some(s) = special(v) {
        return s;
    }
    let (neg, digits, e) = sci(v, sig_digits.max(1));
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    if plain_range(e) {
        plain(neg, digits, e)
    } else {
        scientific(neg, digits, e)
    }
}

/// A value without an error: seven significant digits.
pub fn value(v: f64) -> String {
    sig(v, 7)
}

/// The hover text: fifteen significant digits.
pub fn full(v: f64) -> String {
    sig(v, 15)
}

/// Zero written to decimal position `pos` (`0.000` for -3).
fn zero_at(pos: i32) -> String {
    if pos >= 0 {
        "0".into()
    } else {
        format!("0.{}", "0".repeat((-pos) as usize))
    }
}

/// `v` rounded at decimal position `pos` (the last digit kept is the `10^pos` one), keeping
/// trailing zeros: they are significant here.
fn at_position(v: f64, pos: i32) -> String {
    if !v.is_finite() {
        return special(v).unwrap_or_default();
    }
    if v == 0.0 {
        return zero_at(pos);
    }
    let (_, _, e) = sci(v, 17);
    let n = e - pos + 1;
    if n <= 0 {
        // Less than one unit of the last place: rounds to zero or to one unit.
        return if v.abs() >= 0.5 * 10f64.powi(pos) {
            plain(v < 0.0, "1", pos)
        } else {
            zero_at(pos)
        };
    }
    let (neg, mut digits, e2) = sci(v, n as usize);
    // Rounding can carry into a new leading digit (9.9996 to 10.000): one digit more then.
    if e2 > e {
        digits.push('0');
        digits.truncate((e2 - pos + 1) as usize);
    }
    if plain_range(e2) || (pos >= 0 && e2 < 15) {
        plain(neg, &digits, e2)
    } else {
        scientific(neg, &digits, e2)
    }
}

/// A value and its standard error, the error to two significant digits and the value to the
/// same decimal place. Without a usable error (`None`, zero, not finite) the value gets
/// seven significant digits and the error is `None`.
pub fn with_error(v: f64, se: Option<f64>) -> (String, Option<String>) {
    let Some(se) = se.filter(|s| s.is_finite() && *s > 0.0) else {
        return (value(v), None);
    };
    if !v.is_finite() {
        return (value(v), Some(sig(se, 2)));
    }
    let (_, sd, se_exp) = sci(se, 2);
    let pos = se_exp - 1;
    let err = if plain_range(se_exp) {
        plain(false, &sd, se_exp)
    } else {
        scientific(false, &sd, se_exp)
    };
    // A value far larger than its error in scientific form keeps its mantissa digits.
    let val = at_position(v, pos);
    (val, Some(err))
}

/// Reduced chi-square: three significant digits.
pub fn chi2(v: f64) -> String {
    sig(v, 3)
}

/// R-squared or adjusted R-squared: enough decimals that the distance to 1 keeps two
/// significant digits (`0.99872` prints `0.9987`, `0.9999987` prints `0.9999987`), at least
/// four, at most twelve. Never rounds up to a 1 the data did not reach.
pub fn r_squared(v: f64) -> String {
    if !v.is_finite() {
        return value(v);
    }
    if v >= 1.0 {
        return value(v);
    }
    let gap = 1.0 - v;
    let (_, _, e) = sci(gap, 2);
    let decimals = (1 - e).clamp(4, 12);
    let s = format!("{v:.*}", decimals as usize);
    if s.starts_with('1') {
        // 0.99999999999996 at twelve decimals: say how close instead of printing 1.
        return format!("1 - {}", sig(gap, 2));
    }
    s
}

/// A p-value: two significant digits, `< 1e-16` below what a double can tell from 0.
pub fn p_value(p: f64) -> String {
    if p < 1e-16 {
        "< 1e-16".into()
    } else {
        sig(p, 2)
    }
}

/// A correlation coefficient: four decimals, the diagonal and exact values as they are.
pub fn correlation(c: f64) -> String {
    if !c.is_finite() {
        return "--".into();
    }
    let s = format!("{c:.4}");
    if s == "-0.0000" { "0.0000".into() } else { s }
}

/// Subscript digits for parameter names (`A1` becomes `A₁`).
pub fn subscript(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32(0x2080 + (c as u32 - '0' as u32)).unwrap_or(c),
            _ => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_to_the_second_digit_of_their_error() {
        assert_eq!(
            with_error(2.104372, Some(0.031204)),
            ("2.104".into(), Some("0.031".into()))
        );
        assert_eq!(
            with_error(6.4712, Some(0.6123)),
            ("6.47".into(), Some("0.61".into()))
        );
        assert_eq!(
            with_error(0.05123, Some(0.00431)),
            ("0.0512".into(), Some("0.0043".into()))
        );
        // Trailing zeros are significant and stay.
        assert_eq!(
            with_error(3.0, Some(0.012)),
            ("3.000".into(), Some("0.012".into()))
        );
    }

    #[test]
    fn errors_of_ten_or_more_round_the_value_to_tens_and_beyond() {
        assert_eq!(
            with_error(123456.0, Some(1234.0)),
            ("123500".into(), Some("1200".into()))
        );
        assert_eq!(
            with_error(-98.7, Some(12.3)),
            ("-99".into(), Some("12".into()))
        );
    }

    #[test]
    fn an_error_that_rounds_up_a_decade_keeps_two_digits() {
        // 0.0996 to two digits is 0.10, not 0.100.
        assert_eq!(
            with_error(1.23456, Some(0.0996)),
            ("1.23".into(), Some("0.10".into()))
        );
    }

    #[test]
    fn a_value_that_carries_into_a_new_digit() {
        assert_eq!(
            with_error(9.996, Some(0.012)),
            ("9.996".into(), Some("0.012".into()))
        );
        assert_eq!(
            with_error(9.9996, Some(0.012)),
            ("10.000".into(), Some("0.012".into()))
        );
    }

    #[test]
    fn a_value_smaller_than_its_error_rounds_to_zero_without_a_sign() {
        assert_eq!(
            with_error(-0.00001, Some(0.031)),
            ("0.000".into(), Some("0.031".into()))
        );
        assert_eq!(
            with_error(0.0006, Some(0.0031)),
            ("0.0006".into(), Some("0.0031".into()))
        );
    }

    #[test]
    fn tiny_and_huge_numbers_use_exponents() {
        assert_eq!(
            with_error(1.234567e-9, Some(3.21e-12)),
            ("1.2346e-9".into(), Some("3.2e-12".into()))
        );
        assert_eq!(
            with_error(6.02214e23, Some(1.1e19)),
            ("6.02214e23".into(), Some("1.1e19".into()))
        );
    }

    #[test]
    fn no_float_noise_anywhere() {
        let noisy = 0.1 + 0.2;
        assert_eq!(value(noisy), "0.3");
        assert_eq!(full(noisy), "0.3");
        assert_eq!(with_error(noisy, Some(0.01)).0, "0.300");
        assert_eq!(sig(1.0 / 3.0, 7), "0.3333333");
        assert_eq!(full(1.0 / 3.0), "0.333333333333333");
    }

    #[test]
    fn values_without_errors_keep_seven_digits() {
        assert_eq!(with_error(2.5, None), ("2.5".into(), None));
        assert_eq!(with_error(2.5, Some(0.0)), ("2.5".into(), None));
        assert_eq!(value(-1234.56789), "-1234.568");
        assert_eq!(value(1e-7), "1e-7");
        assert_eq!(value(0.0), "0");
    }

    #[test]
    fn r_squared_shows_how_close_to_one() {
        assert_eq!(r_squared(0.99872), "0.9987");
        assert_eq!(r_squared(0.9999987), "0.9999987");
        assert_eq!(r_squared(0.5), "0.5000");
        assert_eq!(r_squared(-0.25), "-0.2500");
        assert_eq!(r_squared(1.0 - 4e-14), "1 - 4e-14");
    }

    #[test]
    fn small_helpers() {
        assert_eq!(chi2(1.0712), "1.07");
        assert_eq!(p_value(1e-20), "< 1e-16");
        assert_eq!(p_value(0.0123), "0.012");
        assert_eq!(correlation(-0.000001), "0.0000");
        assert_eq!(correlation(0.98765), "0.9877");
        assert_eq!(subscript("A12"), "A\u{2081}\u{2082}");
    }
}

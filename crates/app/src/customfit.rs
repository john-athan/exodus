//! A fit model the user typed: `y = y0 + A*exp(-x/t)`. Pure: no drawing, no window.
//!
//! The expression engine compiles it with an analytic Jacobian ([`ordinate_expr::FitModel`]).
//! This file decides what the formula means for the card: the independent variable is `x`, every
//! other name is a parameter, listed in the order it first appears in the text, and an error is
//! a sentence plus the characters to underline ([`Diag`]).

use crate::formula::Diag;
use ordinate_expr::{FitModel, parse_formula};
use std::hash::{Hash, Hasher};

/// The independent variable.
pub const X: &str = "x";

/// Most parameters a typed model has (the card lists one row for each).
pub const MAX_PARAMS: usize = 12;

/// A compiled typed model.
#[derive(Clone, Debug)]
pub struct CustomModel {
    text: String,
    params: Vec<String>,
    model: FitModel,
}

/// Two typed models are the same when their text is: the parameters follow from it.
impl PartialEq for CustomModel {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for CustomModel {}

impl Hash for CustomModel {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.text.hash(h);
    }
}

impl CustomModel {
    /// Compiles `src`. Every name but `x` becomes a parameter.
    pub fn new(src: &str) -> Result<CustomModel, Diag> {
        let text = src.trim().to_string();
        let params = discover(&text)?;
        let names: Vec<&str> = params.iter().map(String::as_str).collect();
        let model = FitModel::new(&text, &[X], &names).map_err(|e| Diag::from_error(&text, &e))?;
        Ok(CustomModel {
            text,
            params,
            model,
        })
    }

    /// The text as typed (trimmed).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The formula as the report prints it: `y = ...` even when the left side was left out.
    pub fn formula(&self) -> String {
        match parse_formula(&self.text) {
            Ok(f) if f.lhs.is_some() => self.text.clone(),
            _ => format!("y = {}", self.text),
        }
    }

    /// Parameter names in the order they first appear.
    pub fn params(&self) -> &[String] {
        &self.params
    }

    pub fn eval(&self, x: f64, p: &[f64]) -> f64 {
        ordinate_fit::Model::eval(&self.model, &[x], p)
    }

    pub fn jacobian(&self, x: f64, p: &[f64], out: &mut [f64]) {
        ordinate_fit::Model::jacobian(&self.model, &[x], p, out);
    }
}

/// The names of the parameters of `src` (a left side other than `y` is refused): every name
/// that is not `x`, not the assigned name on the left of `=`, and not a function, in the order of first appearance.
pub fn discover(src: &str) -> Result<Vec<String>, Diag> {
    let f = parse_formula(src).map_err(|e| Diag::from_error(src, &e))?;
    if let Some((lhs, span)) = &f.lhs
        && lhs != "y"
    {
        let end = span.end.min(src.len());
        return Err(Diag {
            span: span.start.min(end)..end,
            message: format!(
                "The left side is the fitted value, so it must be y, not {lhs}: write y = ..., or only the right side."
            ),
        });
    }
    let mut names = f.expr.variables();
    if !names.iter().any(|n| n == X) {
        return Err(Diag::whole(
            src,
            "The formula does not use x, the independent variable.",
        ));
    }
    names.retain(|n| n != X);
    let order = first_appearances(src);
    names.sort_by_key(|n| order.iter().position(|o| o == n).unwrap_or(usize::MAX));
    if names.is_empty() {
        return Err(Diag::whole(
            src,
            "The formula has no parameter: every name other than x is one, for example y = a + b*x.",
        ));
    }
    if names.len() > MAX_PARAMS {
        return Err(Diag::whole(
            src,
            format!(
                "The formula has {} parameters; at most {MAX_PARAMS}.",
                names.len()
            ),
        ));
    }
    Ok(names)
}

/// The names in `src` that are not called like a function, once each, first to last. Numbers
/// are skipped whole, so the `e` of `1e-3` is not a name.
fn first_appearances(src: &str) -> Vec<String> {
    let c: Vec<char> = src.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() || (c[i] == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let mut j = i + 1;
                if j < c.len() && (c[j] == '+' || c[j] == '-') {
                    j += 1;
                }
                if j < c.len() && c[j].is_ascii_digit() {
                    while j < c.len() && c[j].is_ascii_digit() {
                        j += 1;
                    }
                    i = j;
                }
            }
        } else if c[i].is_ascii_alphabetic() || c[i] == '_' {
            let start = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            let mut j = i;
            while j < c.len() && c[j].is_whitespace() {
                j += 1;
            }
            let word: String = c[start..i].iter().collect();
            if c.get(j) != Some(&'(') && !out.contains(&word) {
                out.push(word);
            }
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> Vec<String> {
        discover(src).unwrap()
    }

    #[test]
    fn a_left_side_other_than_y_is_refused_and_underlined() {
        let d = CustomModel::new("z = a*x").unwrap_err();
        assert!(d.message.contains("must be y, not z"), "{}", d.message);
        assert_eq!(d.span, 0..1);
        assert!(CustomModel::new("y = a*x").is_ok());
        assert!(CustomModel::new("a*x").is_ok());
    }

    #[test]
    fn parameters_are_every_name_but_x_in_order_of_appearance() {
        assert_eq!(names("y = y0 + A*exp(-x/t)"), ["y0", "A", "t"]);
        assert_eq!(
            names("y = y0 + A*exp(-(x-xc)^2/(2*w^2))"),
            ["y0", "A", "xc", "w"]
        );
        // The left side is optional, only `y` (the fitted value) is accepted, and it is never a
        // parameter. Another name was fitted as y without saying so (`z = a*x`), so it is refused.
        assert_eq!(names("a*x + b"), ["a", "b"]);
        assert_eq!(names("y = a*x + b"), ["a", "b"]);
        // A name once, however often it is used; names are case sensitive.
        assert_eq!(names("y = a*x + a*a + A"), ["a", "A"]);
        // Functions are not parameters, numbers with an exponent do not make an `e`.
        assert_eq!(names("y = 1e-3*sin(w*x) + 2.5E+2"), ["w"]);
        assert_eq!(names("y = a * exp (-x)"), ["a"]);
    }

    #[test]
    fn a_formula_without_x_or_without_parameters_is_refused() {
        let d = discover("y = a + b").unwrap_err();
        assert!(d.message.contains("does not use x"), "{}", d.message);
        let d = discover("y = 2*x").unwrap_err();
        assert!(d.message.contains("no parameter"), "{}", d.message);
        let many: Vec<String> = (0..=MAX_PARAMS).map(|k| format!("p{k}*x")).collect();
        let d = discover(&many.join("+")).unwrap_err();
        assert!(d.message.contains("at most"), "{}", d.message);
    }

    #[test]
    fn a_parse_error_points_at_its_characters() {
        let src = "y = a + * x";
        let d = discover(src).unwrap_err();
        assert!(d.chars(src).is_some());
        assert!(!d.message.is_empty());
        let d = CustomModel::new("y = a*xx(1)").unwrap_err();
        assert!(d.message.contains("xx"), "{}", d.message);
    }

    #[test]
    fn the_model_evaluates_and_has_the_analytic_jacobian() {
        let m = CustomModel::new("y = y0 + A*exp(-x/t)").unwrap();
        assert_eq!(m.params(), ["y0", "A", "t"]);
        let p = [0.5, 2.0, 1.5];
        let x: f64 = 0.7;
        let e = (-x / p[2]).exp();
        assert!((m.eval(x, &p) - (p[0] + p[1] * e)).abs() < 1e-15);
        let mut j = [0.0; 3];
        m.jacobian(x, &p, &mut j);
        assert!((j[0] - 1.0).abs() < 1e-15);
        assert!((j[1] - e).abs() < 1e-15);
        assert!((j[2] - p[1] * e * x / (p[2] * p[2])).abs() < 1e-14);
    }

    #[test]
    fn the_report_formula_always_has_a_left_side() {
        assert_eq!(CustomModel::new("a*x+b").unwrap().formula(), "y = a*x+b");
        assert_eq!(
            CustomModel::new("  y = a*x+b ").unwrap().formula(),
            "y = a*x+b"
        );
    }

    #[test]
    fn two_models_are_the_same_when_their_text_is() {
        let a = CustomModel::new("y = a*x").unwrap();
        assert_eq!(a, CustomModel::new(" y = a*x ").unwrap());
        assert_ne!(a, CustomModel::new("y = b*x").unwrap());
    }
}

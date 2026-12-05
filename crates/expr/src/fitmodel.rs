//! The bridge to `ordinate-fit`: a user formula as a [`Model`] with an
//! analytic Jacobian.

use crate::ast::{Expr, Span};
use crate::compile::{Program, Scope, compile};
use crate::error::{Error, closest};
use crate::parse::parse_formula;
use ordinate_fit::Model;
use ordinate_model::is_missing;

/// A fit model from a formula such as `y = y0 + A*exp(-(x-xc)^2/(2*w^2))`,
/// with the independent variables and parameters named in order.
///
/// `eval` and `jacobian` read `x` and `p` in that order. A result that is
/// Origin's missing value comes back as NaN, so the fit stops with
/// `Termination::NonFiniteValues` instead of fitting a stand-in number.
#[derive(Clone, Debug)]
pub struct FitModel {
    expr: Expr,
    derivatives: Vec<Expr>,
    f: Program,
    jac: Vec<Program>,
}

impl FitModel {
    /// Compile `src` (optionally `y = ...`). Every name must be one of
    /// `independent` or `params`, every parameter must occur in the formula,
    /// and no `col(...)` may appear.
    pub fn new(src: &str, independent: &[&str], params: &[&str]) -> Result<FitModel, Error> {
        let formula = parse_formula(src)?;
        if let Some((lhs, span)) = &formula.lhs
            && (independent.contains(&lhs.as_str()) || params.contains(&lhs.as_str()))
        {
            return Err(Error::new(
                *span,
                format!("{lhs} is assigned, but it is also an input of the model"),
            ));
        }
        let expr = formula.expr;
        let scope = Scope {
            vars: independent,
            params,
            columns: None,
        };
        let f = compile(&expr, &scope)?;
        for p in params {
            if !expr.depends_on(p) {
                let mut e = Error::new(
                    Span::new(0, src.len()),
                    format!("parameter {p} does not occur in the model"),
                );
                if let Some(c) = closest(p, expr.variables().iter().map(String::as_str)) {
                    e = e.hint(format!("the formula has {c}"));
                }
                return Err(e);
            }
        }
        let mut derivatives = Vec::with_capacity(params.len());
        let mut jac = Vec::with_capacity(params.len());
        for p in params {
            let d = expr.derivative(p)?;
            jac.push(compile(&d, &scope)?);
            derivatives.push(d);
        }
        Ok(FitModel {
            expr,
            derivatives,
            f,
            jac,
        })
    }

    /// The model formula as parsed.
    pub fn expr(&self) -> &Expr {
        &self.expr
    }

    /// The simplified partial derivative by parameter `j`.
    pub fn derivative(&self, j: usize) -> &Expr {
        &self.derivatives[j]
    }
}

fn nan_if_missing(v: f64) -> f64 {
    if is_missing(v) { f64::NAN } else { v }
}

impl Model for FitModel {
    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        nan_if_missing(self.f.eval(x, p))
    }

    fn jacobian(&self, x: &[f64], p: &[f64], out: &mut [f64]) -> bool {
        for (o, j) in out.iter_mut().zip(&self.jac) {
            *o = nan_if_missing(j.eval(x, p));
        }
        true
    }
}

impl FitModel {
    /// Number of independent variables.
    pub fn n_independent(&self) -> usize {
        self.f.n_vars()
    }
}

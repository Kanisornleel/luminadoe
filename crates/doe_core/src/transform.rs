use crate::error::{DoeError, DoeResult};
use crate::math::linalg::{fit_ols, Matrix};
use crate::math::optim::brent_minimize;
use crate::math::stats::chi2_inv;
use crate::types::TransformSpec;

/// Apply forward response transformation y -> y'.
pub fn apply_transform(y: f64, spec: TransformSpec) -> DoeResult<f64> {
    if !y.is_finite() {
        return Err(DoeError::InvalidTransform("Non-finite response value".into()));
    }
    let val = match spec {
        TransformSpec::None => y,
        TransformSpec::Sqrt { k } => {
            let v = y + k;
            if v < 0.0 {
                return Err(DoeError::InvalidTransform(format!(
                    "Sqrt requires y + k >= 0 (got {})",
                    v
                )));
            }
            v.sqrt()
        }
        TransformSpec::NaturalLog { k } => {
            let v = y + k;
            if v <= 0.0 {
                return Err(DoeError::InvalidTransform(format!(
                    "Natural log requires y + k > 0 (got {})",
                    v
                )));
            }
            v.ln()
        }
        TransformSpec::Log10 { k } => {
            let v = y + k;
            if v <= 0.0 {
                return Err(DoeError::InvalidTransform(format!(
                    "Base-10 log requires y + k > 0 (got {})",
                    v
                )));
            }
            v.log10()
        }
        TransformSpec::InverseSqrt { k } => {
            let v = y + k;
            if v <= 0.0 {
                return Err(DoeError::InvalidTransform(format!(
                    "Inverse sqrt requires y + k > 0 (got {})",
                    v
                )));
            }
            1.0 / v.sqrt()
        }
        TransformSpec::Inverse { k } => {
            let v = y + k;
            if v.abs() < 1e-15 {
                return Err(DoeError::InvalidTransform("Inverse transform division by zero".into()));
            }
            1.0 / v
        }
        TransformSpec::Power { lambda, k } => {
            let v = y + k;
            if lambda.abs() < 1e-12 {
                if v <= 0.0 {
                    return Err(DoeError::InvalidTransform(format!(
                        "Power (lambda=0) requires y + k > 0 (got {})",
                        v
                    )));
                }
                v.ln()
            } else {
                if v <= 0.0 && (lambda.fract().abs() > 1e-12 || lambda < 0.0) {
                    return Err(DoeError::InvalidTransform(format!(
                        "Power transform (lambda={}) requires y + k > 0 (got {})",
                        lambda, v
                    )));
                }
                v.powf(lambda)
            }
        }
        TransformSpec::Logit { lower, upper } => {
            if upper <= lower {
                return Err(DoeError::InvalidTransform("Logit requires upper > lower".into()));
            }
            if y <= lower || y >= upper {
                return Err(DoeError::InvalidTransform(format!(
                    "Logit requires {} < y < {} (got {})",
                    lower, upper, y
                )));
            }
            ((y - lower) / (upper - y)).ln()
        }
        TransformSpec::ArcSinSqrt { k } => {
            let v = y + k;
            if !(0.0..=1.0).contains(&v) {
                return Err(DoeError::InvalidTransform(format!(
                    "ArcSin(Sqrt) requires 0 <= y + k <= 1 (got {})",
                    v
                )));
            }
            v.sqrt().asin()
        }
    };
    if !val.is_finite() {
        return Err(DoeError::InvalidTransform("Transform produced non-finite value".into()));
    }
    Ok(val)
}

/// Apply inverse transformation y' -> y (back-transform median prediction / CI / PI bounds).
pub fn invert_transform(yt: f64, spec: TransformSpec) -> DoeResult<f64> {
    let val = match spec {
        TransformSpec::None => yt,
        TransformSpec::Sqrt { k } => yt * yt - k,
        TransformSpec::NaturalLog { k } => yt.exp() - k,
        TransformSpec::Log10 { k } => 10.0_f64.powf(yt) - k,
        TransformSpec::InverseSqrt { k } => {
            if yt.abs() < 1e-15 {
                return Err(DoeError::InvalidTransform("Inverse sqrt back-transform division by zero".into()));
            }
            1.0 / (yt * yt) - k
        }
        TransformSpec::Inverse { k } => {
            if yt.abs() < 1e-15 {
                return Err(DoeError::InvalidTransform("Inverse back-transform division by zero".into()));
            }
            1.0 / yt - k
        }
        TransformSpec::Power { lambda, k } => {
            if lambda.abs() < 1e-12 {
                yt.exp() - k
            } else {
                yt.powf(1.0 / lambda) - k
            }
        }
        TransformSpec::Logit { lower, upper } => {
            let e = yt.exp();
            (lower + upper * e) / (1.0 + e)
        }
        TransformSpec::ArcSinSqrt { k } => {
            let s = yt.sin();
            s * s - k
        }
    };
    Ok(val)
}

/// Back-transformed mean with second-order Taylor / lognormal bias correction (Design-Expert Point Prediction Mean vs Median).
pub fn invert_transform_mean(yt: f64, var_y: f64, spec: TransformSpec) -> DoeResult<f64> {
    let median = invert_transform(yt, spec)?;
    let var = var_y.max(0.0);
    let mean = match spec {
        TransformSpec::None => yt,
        TransformSpec::Sqrt { k } => yt * yt + var - k,
        TransformSpec::NaturalLog { k } => (yt + 0.5 * var).exp() - k,
        TransformSpec::Log10 { k } => {
            let ln10 = 10.0_f64.ln();
            (yt * ln10 + 0.5 * var * ln10 * ln10).exp() - k
        }
        TransformSpec::Power { lambda, k } => {
            if lambda.abs() < 1e-12 {
                (yt + 0.5 * var).exp() - k
            } else {
                // Second-order delta method: g(mu) + 0.5 * g''(mu) * var
                let inv_l = 1.0 / lambda;
                let g2 = inv_l * (inv_l - 1.0) * yt.abs().powf(inv_l - 2.0);
                let approx = median + 0.5 * g2 * var;
                if approx.is_finite() { approx } else { median }
            }
        }
        _ => median,
    };
    Ok(mean)
}

/// True if the transformation reverses order (e.g., Inverse, InverseSqrt, negative Power),
/// so lower/upper interval bounds swap on back-transform.
pub fn transform_reverses_order(spec: TransformSpec) -> bool {
    match spec {
        TransformSpec::Inverse { .. } | TransformSpec::InverseSqrt { .. } => true,
        TransformSpec::Power { lambda, .. } => lambda < 0.0,
        _ => false,
    }
}

pub fn transform_vector(ys: &[f64], spec: TransformSpec) -> DoeResult<Vec<f64>> {
    ys.iter().map(|&y| apply_transform(y, spec)).collect()
}

pub fn transform_lhs_label(response_name: &str, spec: TransformSpec) -> String {
    match spec {
        TransformSpec::None => response_name.to_string(),
        TransformSpec::Sqrt { k } if k == 0.0 => format!("Sqrt({})", response_name),
        TransformSpec::Sqrt { k } => format!("Sqrt({} + {:.4})", response_name, k),
        TransformSpec::NaturalLog { k } if k == 0.0 => format!("Ln({})", response_name),
        TransformSpec::NaturalLog { k } => format!("Ln({} + {:.4})", response_name, k),
        TransformSpec::Log10 { k } if k == 0.0 => format!("Log10({})", response_name),
        TransformSpec::Log10 { k } => format!("Log10({} + {:.4})", response_name, k),
        TransformSpec::InverseSqrt { k } if k == 0.0 => format!("1/Sqrt({})", response_name),
        TransformSpec::InverseSqrt { k } => format!("1/Sqrt({} + {:.4})", response_name, k),
        TransformSpec::Inverse { k } if k == 0.0 => format!("1/({})", response_name),
        TransformSpec::Inverse { k } => format!("1/({} + {:.4})", response_name, k),
        TransformSpec::Power { lambda, k } if k == 0.0 => {
            format!("({})^{:.3}", response_name, lambda)
        }
        TransformSpec::Power { lambda, k } => {
            format!("({} + {:.4})^{:.3}", response_name, k, lambda)
        }
        TransformSpec::Logit { lower, upper } => {
            format!("Ln(({0} - {1})/({2} - {0}))", response_name, lower, upper)
        }
        TransformSpec::ArcSinSqrt { k } if k == 0.0 => format!("ArcSin(Sqrt({}))", response_name),
        TransformSpec::ArcSinSqrt { k } => format!("ArcSin(Sqrt({} + {:.4}))", response_name, k),
    }
}

/// Complete Box-Cox diagnostic output matching Design-Expert's Box-Cox Plot.
#[derive(Debug, Clone)]
pub struct BoxCoxResult {
    pub lambdas: Vec<f64>,
    pub ln_residuals: Vec<f64>,
    pub current_lambda: f64,
    pub best_lambda: f64,
    pub min_ln_residual: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub ci_threshold_ln_ss: f64,
    pub constant_k: f64,
    pub recommended_transform: TransformSpec,
    pub ratio_max_min: f64,
}

/// Compute the Box-Cox profile log(SS_Res(lambda)) over [-3, 3] with 95% confidence interval
/// and Design-Expert standard transform recommendation.
pub fn compute_box_cox(
    x: &Matrix,
    raw_y: &[f64],
    current_transform: TransformSpec,
    constant_k: f64,
) -> DoeResult<BoxCoxResult> {
    let n = raw_y.len();
    if n < 3 {
        return Err(DoeError::InsufficientData(
            "Box-Cox requires at least 3 observations".into(),
        ));
    }
    let shifted: Vec<f64> = raw_y.iter().map(|&y| y + constant_k).collect();
    let min_val = shifted.iter().copied().fold(f64::INFINITY, f64::min);
    let max_val = shifted.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if min_val <= 0.0 {
        return Err(DoeError::InvalidTransform(format!(
            "Box-Cox requires all y + k > 0 (min is {}). Increase constant k.",
            min_val
        )));
    }

    // Geometric mean y_dot = exp(mean(ln(y + k)))
    let mean_ln = shifted.iter().map(|v| v.ln()).sum::<f64>() / n as f64;
    let y_dot = mean_ln.exp();

    let eval_ln_ss = |lambda: f64| -> f64 {
        let z: Vec<f64> = if lambda.abs() < 1e-6 {
            shifted.iter().map(|&v| y_dot * v.ln()).collect()
        } else {
            let scale = lambda * y_dot.powf(lambda - 1.0);
            shifted.iter().map(|&v| (v.powf(lambda) - 1.0) / scale).collect()
        };
        match fit_ols(x, &z) {
            Ok(sol) => sol.ss_res.max(1e-30).ln(),
            Err(_) => f64::INFINITY,
        }
    };

    // Sample curve on [-3.0, 3.0] with step 0.05 (121 points)
    let mut lambdas = Vec::with_capacity(121);
    let mut ln_residuals = Vec::with_capacity(121);
    let mut best_grid_idx = 0usize;
    let mut best_grid_val = f64::INFINITY;
    for i in 0..=120 {
        let lam = -3.0 + (i as f64) * 0.05;
        let val = eval_ln_ss(lam);
        if val < best_grid_val {
            best_grid_val = val;
            best_grid_idx = i;
        }
        lambdas.push(lam);
        ln_residuals.push(val);
    }

    // Refine minimum via Brent's method around grid optimum
    let a = (lambdas[best_grid_idx] - 0.2).max(-3.0);
    let b = (lambdas[best_grid_idx] + 0.2).min(3.0);
    let (best_lambda, min_ln_residual) = brent_minimize(&eval_ln_ss, a, b, 1e-6, 100);

    // Design-Expert 95% CI threshold: ln(SS_min) + chi2(1, 0.95) / n
    // More precisely from Box-Cox likelihood ratio: n * ln(SS / SS_min) <= chi2_0.95(1) -> ln(SS) <= ln(SS_min) + chi2 / n
    // (or using F(1, df_res) threshold: ln(SS_min) + ln(1 + F_crit / df_res))
    let base_fit = fit_ols(x, &shifted)?;
    let df_res = base_fit.df_res;
    let delta = if df_res > 0 {
        let f_crit = crate::math::stats::f_inv(0.95, 1.0, df_res as f64);
        (1.0 + f_crit / df_res as f64).ln()
    } else {
        chi2_inv(0.95, 1.0) / n as f64
    };
    let ci_threshold_ln_ss = min_ln_residual + delta;

    // Find left & right CI crossings via bisection
    let ci_low = find_box_cox_crossing(&eval_ln_ss, best_lambda, -3.0, ci_threshold_ln_ss);
    let ci_high = find_box_cox_crossing(&eval_ln_ss, best_lambda, 3.0, ci_threshold_ln_ss);

    let current_lambda = match current_transform {
        TransformSpec::None => 1.0,
        TransformSpec::Sqrt { .. } => 0.5,
        TransformSpec::NaturalLog { .. } | TransformSpec::Log10 { .. } => 0.0,
        TransformSpec::InverseSqrt { .. } => -0.5,
        TransformSpec::Inverse { .. } => -1.0,
        TransformSpec::Power { lambda, .. } => lambda,
        _ => 1.0,
    };

    // Design-Expert recommendation logic:
    // If 1.0 is inside 95% CI -> recommend None.
    // Else pick nearest canonical lambda in {-1, -0.5, 0, 0.5, 2, 3} that lies inside CI (or closest to best_lambda).
    let recommended_transform = if ci_low <= 1.0 && 1.0 <= ci_high {
        TransformSpec::None
    } else {
        let candidates = [
            (-1.0, TransformSpec::Inverse { k: constant_k }),
            (-0.5, TransformSpec::InverseSqrt { k: constant_k }),
            (0.0, TransformSpec::NaturalLog { k: constant_k }),
            (0.5, TransformSpec::Sqrt { k: constant_k }),
            (2.0, TransformSpec::Power { lambda: 2.0, k: constant_k }),
            (3.0, TransformSpec::Power { lambda: 3.0, k: constant_k }),
        ];
        candidates
            .iter()
            .min_by(|(l1, _), (l2, _)| {
                (l1 - best_lambda)
                    .abs()
                    .partial_cmp(&(l2 - best_lambda).abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|&(_, spec)| spec)
            .unwrap_or(TransformSpec::Power {
                lambda: best_lambda,
                k: constant_k,
            })
    };

    Ok(BoxCoxResult {
        lambdas,
        ln_residuals,
        current_lambda,
        best_lambda,
        min_ln_residual,
        ci_low,
        ci_high,
        ci_threshold_ln_ss,
        constant_k,
        recommended_transform,
        ratio_max_min: max_val / min_val,
    })
}

fn find_box_cox_crossing<F: Fn(f64) -> f64>(
    eval_ln_ss: &F,
    inside: f64,
    edge: f64,
    threshold: f64,
) -> f64 {
    if eval_ln_ss(edge) <= threshold {
        return edge;
    }
    let mut lo = inside;
    let mut hi = edge;
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if eval_ln_ss(mid) <= threshold {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

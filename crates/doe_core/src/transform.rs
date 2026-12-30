use std::cell::RefCell;

use crate::error::{DoeError, DoeResult};
use crate::math::linalg::{Matrix, QrProjector};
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
    if x.rows != n {
        return Err(DoeError::InvalidInput(format!(
            "Design matrix rows ({}) != response length ({})",
            x.rows, n
        )));
    }

    let mut min_val = f64::INFINITY;
    let mut max_val = f64::NEG_INFINITY;
    for &y in raw_y {
        let v = y + constant_k;
        if v < min_val {
            min_val = v;
        }
        if v > max_val {
            max_val = v;
        }
    }
    if min_val <= 0.0 {
        return Err(DoeError::InvalidTransform(format!(
            "Box-Cox requires all y + k > 0 (min is {}). Increase constant k.",
            min_val
        )));
    }

    // Precompute ln(y + k) once and geometric mean y_dot = exp(mean(ln(y + k)))
    let mut ln_shifted = Vec::with_capacity(n);
    let mut sum_ln = 0.0_f64;
    for &y in raw_y {
        let lv = (y + constant_k).ln();
        sum_ln += lv;
        ln_shifted.push(lv);
    }
    let mean_ln = sum_ln / n as f64;
    let y_dot = mean_ln.exp();

    // When X includes a unit intercept column, subtracting the constant
    // (y_dot^lambda - 1) / (lambda * y_dot^(lambda - 1)) leaves SS_res algebraically identical
    // while keeping z = y_dot * expm1(lambda * (ln(y+k) - mean_ln)) / lambda centered near 0,
    // eliminating catastrophic cancellation at large negative lambda (where (y+k)^lambda << 1).
    let has_unit_intercept = x.cols > 0 && (0..n).all(|i| x.get(i, 0) == 1.0);
    let ln_centered: Vec<f64> = if has_unit_intercept {
        ln_shifted.iter().map(|&lv| lv - mean_ln).collect()
    } else {
        Vec::new()
    };

    // Pre-factor design matrix X ONCE for the 121-point grid, Brent refinement, and CI bisections
    let projector = QrProjector::new(x)?;
    let df_res = projector.df_res();

    struct BoxCoxScratch {
        z_buf: Vec<f64>,
        qr_scratch: Vec<f64>,
    }
    let scratch = RefCell::new(BoxCoxScratch {
        z_buf: vec![0.0_f64; n],
        qr_scratch: Vec::with_capacity(n),
    });

    let eval_ln_ss = |lambda: f64| -> f64 {
        let mut bufs = scratch.borrow_mut();
        let BoxCoxScratch { z_buf, qr_scratch } = &mut *bufs;
        if has_unit_intercept {
            if lambda.abs() < 1e-6 {
                for (z, &dl) in z_buf.iter_mut().zip(ln_centered.iter()) {
                    *z = y_dot * dl;
                }
            } else {
                let factor = y_dot / lambda;
                if !factor.is_finite() {
                    return f64::INFINITY;
                }
                for (z, &dl) in z_buf.iter_mut().zip(ln_centered.iter()) {
                    let val = (lambda * dl).exp_m1() * factor;
                    if !val.is_finite() {
                        return f64::INFINITY;
                    }
                    *z = val;
                }
            }
        } else if lambda.abs() < 1e-6 {
            for (z, &ln_v) in z_buf.iter_mut().zip(ln_shifted.iter()) {
                *z = y_dot * ln_v;
            }
        } else {
            let scale = lambda * ((lambda - 1.0) * mean_ln).exp();
            if !scale.is_finite() || scale == 0.0 {
                return f64::INFINITY;
            }
            let inv_scale = 1.0 / scale;
            for (z, &ln_v) in z_buf.iter_mut().zip(ln_shifted.iter()) {
                let val = (lambda * ln_v).exp_m1() * inv_scale;
                if !val.is_finite() {
                    return f64::INFINITY;
                }
                *z = val;
            }
        }
        let ss = projector.ss_res_with_scratch(z_buf, qr_scratch);
        if ss.is_finite() {
            ss.max(1e-30).ln()
        } else {
            f64::INFINITY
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::linalg::fit_ols;

    /// Reference Box-Cox evaluation via direct `fit_ols` for parity verification.
    fn ref_box_cox_ln_ss(x: &Matrix, raw_y: &[f64], constant_k: f64, lambda: f64) -> f64 {
        let n = raw_y.len();
        let shifted: Vec<f64> = raw_y.iter().map(|&y| y + constant_k).collect();
        let mean_ln = shifted.iter().map(|v| v.ln()).sum::<f64>() / n as f64;
        let y_dot = mean_ln.exp();
        let z: Vec<f64> = if lambda.abs() < 1e-6 {
            shifted.iter().map(|&v| y_dot * v.ln()).collect()
        } else {
            let scale = lambda * y_dot.powf(lambda - 1.0);
            shifted.iter().map(|&v| (v.powf(lambda) - 1.0) / scale).collect()
        };
        fit_ols(x, &z).unwrap().ss_res.max(1e-30).ln()
    }

    #[test]
    fn test_box_cox_one_shot_qr_parity_full_rank_no_intercept_and_rank_deficient() {
        // 1. Full-rank 2-factor linear design with strong lognormal response (uniquely identifies lambda ~ 0)
        let mut lin_rows = Vec::with_capacity(16);
        let mut quad_rows = Vec::with_capacity(16);
        let mut raw_y = Vec::with_capacity(16);
        for i in 0..16 {
            let t = i as f64;
            let a = -1.0 + 2.0 * (i % 4) as f64 / 3.0;
            let b = -1.0 + 2.0 * (i / 4) as f64 / 3.0;
            lin_rows.push(vec![1.0, a, b]);
            quad_rows.push(vec![1.0, a, b, a * b, a * a, b * b]);
            let noise = 0.03 * (t * 1.73 + 0.4).sin();
            raw_y.push((1.8 + 0.85 * a - 0.65 * b + noise).exp());
        }
        let x_lin = Matrix::from_rows(&lin_rows).unwrap();
        let bc_lin = compute_box_cox(&x_lin, &raw_y, TransformSpec::None, 0.0).unwrap();
        assert!(
            bc_lin.best_lambda.abs() < 0.15,
            "Expected best_lambda near 0, got {}",
            bc_lin.best_lambda
        );
        assert_eq!(bc_lin.recommended_transform, TransformSpec::NaturalLog { k: 0.0 });
        for (&lam, &got_ln_ss) in bc_lin.lambdas.iter().zip(bc_lin.ln_residuals.iter()) {
            let ref_ln_ss = ref_box_cox_ln_ss(&x_lin, &raw_y, 0.0, lam);
            let err = (got_ln_ss - ref_ln_ss).abs();
            assert!(
                err < 1e-10,
                "linear Box-Cox mismatch at lambda={:.2}: got={:.15}, ref={:.15}, diff={:.3e}",
                lam,
                got_ln_ss,
                ref_ln_ss,
                err
            );
        }

        // 2. Full-rank quadratic design matrix
        let x_full = Matrix::from_rows(&quad_rows).unwrap();
        let bc = compute_box_cox(&x_full, &raw_y, TransformSpec::None, 0.0).unwrap();
        for (&lam, &got_ln_ss) in bc.lambdas.iter().zip(bc.ln_residuals.iter()) {
            let ref_ln_ss = ref_box_cox_ln_ss(&x_full, &raw_y, 0.0, lam);
            let err = (got_ln_ss - ref_ln_ss).abs();
            assert!(
                err < 1e-10,
                "quadratic Box-Cox mismatch at lambda={:.2}: got={:.15}, ref={:.15}, diff={:.3e}",
                lam,
                got_ln_ss,
                ref_ln_ss,
                err
            );
        }

        // 3. No-intercept design matrix (exercises uncentered branch)
        let x_no_int = x_full.select_cols(&[1, 2, 3]);
        let bc_no_int = compute_box_cox(&x_no_int, &raw_y, TransformSpec::None, 0.0).unwrap();
        for (&lam, &got_ln_ss) in bc_no_int.lambdas.iter().zip(bc_no_int.ln_residuals.iter()) {
            let ref_ln_ss = ref_box_cox_ln_ss(&x_no_int, &raw_y, 0.0, lam);
            let err = (got_ln_ss - ref_ln_ss).abs();
            assert!(
                err < 1e-10,
                "no-intercept Box-Cox mismatch at lambda={:.2}: got={:.15}, ref={:.15}, diff={:.3e}",
                lam,
                got_ln_ss,
                ref_ln_ss,
                err
            );
        }

        // 4. Rank-deficient design matrix (exercises QrProjector SVD fallback inside Box-Cox)
        let mut def_rows = Vec::with_capacity(16);
        for r in &quad_rows {
            // Add exact collinear column 2*A - 3*B and zero column
            def_rows.push(vec![r[0], r[1], r[2], 2.0 * r[1] - 3.0 * r[2], 0.0]);
        }
        let x_def = Matrix::from_rows(&def_rows).unwrap();
        let bc_def = compute_box_cox(&x_def, &raw_y, TransformSpec::None, 0.0).unwrap();
        for (&lam, &got_ln_ss) in bc_def.lambdas.iter().zip(bc_def.ln_residuals.iter()) {
            let ref_ln_ss = ref_box_cox_ln_ss(&x_def, &raw_y, 0.0, lam);
            let err = (got_ln_ss - ref_ln_ss).abs();
            assert!(
                err < 1e-10,
                "rank-deficient Box-Cox mismatch at lambda={:.2}: got={:.15}, ref={:.15}, diff={:.3e}",
                lam,
                got_ln_ss,
                ref_ln_ss,
                err
            );
        }
    }
}


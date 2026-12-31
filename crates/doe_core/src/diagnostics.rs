use crate::coding::build_design_matrix;
use crate::error::{DoeError, DoeResult};
use crate::math::linalg::fit_ols;
use crate::math::stats::{norm_inv, t_inv};
use crate::transform::{compute_box_cox, invert_transform, transform_vector, BoxCoxResult};
use crate::types::{AnalysisConfig, DesignTable, TransformSpec};

const LEVERAGE_ONE_TOL: f64 = 1e-12;
const ZERO_SIGMA_TOL: f64 = 1e-15;

/// Per-run residual, leverage, and influence diagnostics (Design-Expert Diagnostics Report).
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosticRow {
    pub std_order: usize,
    pub run_order: usize,
    pub block: usize,
    pub actual_raw: f64,
    pub actual_transformed: f64,
    pub predicted_transformed: f64,
    pub predicted_raw: f64,
    /// Raw residual on the transformed analysis scale: `e_i = y_i - y_hat_i`.
    pub residual: f64,
    /// Diagonal hat-matrix leverage `h_ii` in `[0, 1]`.
    pub leverage: f64,
    /// Internally studentized residual `r_i = e_i / (sigma * sqrt(1 - h_ii))`.
    pub internally_studentized: f64,
    /// Externally studentized (R-Student / Outlier-t) residual `t_i`.
    pub externally_studentized: f64,
    /// Cook's Distance `D_i = (r_i^2 / rank) * (h_ii / (1 - h_ii))`.
    pub cooks_distance: f64,
    /// DFFITS `t_i * sqrt(h_ii / (1 - h_ii))`.
    pub dffits: f64,
    /// Standardized change in each regression parameter when run `i` is deleted.
    pub dfbetas: Vec<f64>,
    /// True if `|t_i| > t_limit_bonferroni` (Design-Expert red Outlier-t threshold).
    pub is_outlier_t: bool,
    /// True if `|t_i| > t_limit_95` (unadjusted two-sided `1 - alpha` t-threshold).
    pub is_warning_t_95: bool,
    /// True if `h_ii > leverage_limit` (`min(1.0, 2 * rank / n)`).
    pub is_high_leverage: bool,
    /// True if `D_i > cooks_limit` (`1.0`).
    pub is_influential_cook: bool,
    /// True if `|DFFITS_i| > dffits_limit` (`2 * sqrt(rank / n)`).
    pub is_influential_dffits: bool,
}

/// Single point on the Normal Probability Plot of residuals.
#[derive(Debug, Clone, PartialEq)]
pub struct NormalPlotPoint {
    pub std_order: usize,
    pub run_order: usize,
    pub residual: f64,
    /// Normal probability plotting position in percent: `100 * (k - 0.5) / n`.
    pub normal_percent: f64,
    /// Standard normal quantile `Phi^-1((k - 0.5) / n)`.
    pub normal_quantile: f64,
}

/// Standard Design-Expert diagnostic threshold guidelines.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosticThresholds {
    pub alpha: f64,
    /// Two-sided `t(1 - alpha/2, df_res - 1)` limit for externally studentized residuals.
    pub t_limit_95: f64,
    /// Bonferroni-adjusted `t(1 - alpha/(2n), df_res - 1)` limit for Outlier-t plot.
    pub t_limit_bonferroni: f64,
    /// High leverage limit `min(1.0, 2 * rank / n)`.
    pub leverage_limit: f64,
    /// Average leverage `rank / n`.
    pub average_leverage: f64,
    /// Cook's distance strong influence limit (`1.0`).
    pub cooks_limit: f64,
    /// Cook's distance soft warning threshold (`4 / n`).
    pub cooks_soft_limit: f64,
    /// DFFITS limit `2 * sqrt(rank / n)`.
    pub dffits_limit: f64,
    /// DFBETAS limit `2 / sqrt(n)`.
    pub dfbetas_limit: f64,
}

/// Full residual, influence, normal-plot, and Box-Cox diagnostics report.
#[derive(Debug, Clone)]
pub struct DiagnosticsReport {
    pub n: usize,
    pub rank: usize,
    pub df_res: usize,
    pub std_dev: f64,
    /// Column labels corresponding to each entry in `DiagnosticRow::dfbetas`.
    pub column_labels: Vec<String>,
    pub rows: Vec<DiagnosticRow>,
    pub normal_plot: Vec<NormalPlotPoint>,
    /// True when `normal_plot` uses externally studentized residuals (`df_res > 1`);
    /// false when it falls back to internally studentized residuals.
    pub normal_plot_uses_external: bool,
    pub thresholds: DiagnosticThresholds,
    pub box_cox: Option<BoxCoxResult>,
}

/// Compute complete residual, influence, normal-probability-plot, and Box-Cox diagnostics.
pub fn compute_diagnostics(
    table: &DesignTable,
    config: &AnalysisConfig,
) -> DoeResult<DiagnosticsReport> {
    if config.response_index >= table.responses.len() {
        return Err(DoeError::InvalidInput(format!(
            "response_index {} out of range ({} responses)",
            config.response_index,
            table.responses.len()
        )));
    }
    if !config.alpha.is_finite() || config.alpha <= 0.0 || config.alpha >= 1.0 {
        return Err(DoeError::InvalidInput(format!(
            "alpha must be in (0, 1), got {}",
            config.alpha
        )));
    }

    let enc = build_design_matrix(
        table,
        &config.terms,
        Some(config.response_index),
        config.include_blocks,
        config.include_curvature,
    )?;

    let raw_y: Vec<f64> = enc
        .active_row_indices
        .iter()
        .map(|&ridx| {
            table.rows[ridx]
                .responses
                .get(config.response_index)
                .copied()
                .flatten()
                .ok_or_else(|| {
                    DoeError::InsufficientData("Missing response in active row".into())
                })
        })
        .collect::<DoeResult<Vec<f64>>>()?;

    let y_trans = transform_vector(&raw_y, config.transform)?;
    let ols = fit_ols(&enc.x, &y_trans)?;

    let n = ols.n;
    let p = enc.x.cols;
    let rank = ols.rank;
    let df_res = ols.df_res;
    let sigma = if df_res > 0 && ols.ms_res.is_finite() && ols.ms_res >= 0.0 {
        ols.ms_res.sqrt()
    } else {
        f64::NAN
    };

    // Box-Cox profile (only when all shifted raw values > 0 and n >= 3)
    let constant_k = transform_constant_k(config.transform);
    let all_positive = raw_y.iter().all(|&y| y + constant_k > 0.0);
    let box_cox = if all_positive && n >= 3 {
        compute_box_cox(&enc.x, &raw_y, config.transform, constant_k).ok()
    } else {
        None
    };

    // Standard Design-Expert diagnostic thresholds
    let nf = n as f64;
    let rf = rank as f64;
    let (t_limit_95, t_limit_bonferroni) = if df_res > 1 {
        let df_ext = (df_res - 1) as f64;
        let t95 = t_inv(1.0 - 0.5 * config.alpha, df_ext);
        let tbonf = t_inv(1.0 - config.alpha / (2.0 * nf), df_ext);
        (t95, tbonf)
    } else {
        (f64::NAN, f64::NAN)
    };
    let leverage_limit = (2.0 * rf / nf).min(1.0);
    let average_leverage = rf / nf;
    let cooks_limit = 1.0;
    let cooks_soft_limit = 4.0 / nf;
    let dffits_limit = 2.0 * (rf / nf).sqrt();
    let dfbetas_limit = 2.0 / nf.sqrt();

    let thresholds = DiagnosticThresholds {
        alpha: config.alpha,
        t_limit_95,
        t_limit_bonferroni,
        leverage_limit,
        average_leverage,
        cooks_limit,
        cooks_soft_limit,
        dffits_limit,
        dfbetas_limit,
    };

    let y_scale = y_trans
        .iter()
        .map(|v| v.abs())
        .fold(1.0_f64, f64::max);
    let zero_sigma_tol = 1e-12 * y_scale;

    // Precompute diagonal validity and scaled ((X^T X)^+)^T (p x p) for cache-friendly row DFBETAS.
    // Because c_scaled[k * p + j] = ((X^T X)^+)_{j, k} / sqrt(((X^T X)^+)_{j, j}), each row i's
    // DFBETAS vector is computed directly via contiguous row-major AXPY without transposing X or
    // materializing a (p x n) pinv_xt matrix.
    let mut inv_sqrt_c_diag = Vec::with_capacity(p);
    let mut diag_valid = Vec::with_capacity(p);
    let mut any_invalid_diag = false;
    for j in 0..p {
        let c_jj = ols.xtx_pinv.data[j * p + j];
        if c_jj > 1e-24 {
            inv_sqrt_c_diag.push(1.0 / c_jj.sqrt());
            diag_valid.push(true);
        } else {
            inv_sqrt_c_diag.push(f64::NAN);
            diag_valid.push(false);
            any_invalid_diag = true;
        }
    }

    let need_c_scaled = df_res > 1 && sigma.is_finite() && sigma > zero_sigma_tol && p > 0;
    let c_scaled: Vec<f64> = if need_c_scaled {
        let mut buf = vec![0.0_f64; p * p];
        let c_data = &ols.xtx_pinv.data;
        for j in 0..p {
            let inv_sc = inv_sqrt_c_diag[j];
            if !inv_sc.is_finite() {
                continue;
            }
            let c_row_j = &c_data[j * p..(j + 1) * p];
            for k in 0..p {
                buf[k * p + j] = c_row_j[k] * inv_sc;
            }
        }
        buf
    } else {
        Vec::new()
    };

    let normal_plot_uses_external = df_res > 1;
    let df_f = df_res as f64;
    let df_ext_numer = if df_res > 1 { (df_res - 1) as f64 } else { f64::NAN };
    let zero_e_tol = zero_sigma_tol * df_f.sqrt().max(1.0);
    let inv_rf = if rank > 0 { 1.0 / rf } else { f64::NAN };

    let mut rows = Vec::with_capacity(n);
    let mut normal_plot = Vec::with_capacity(n);
    for (i, &ridx) in enc.active_row_indices.iter().enumerate() {
        let run = &table.rows[ridx];
        let actual_raw = raw_y[i];
        let actual_transformed = y_trans[i];
        let predicted_transformed = ols.fitted[i];
        let predicted_raw =
            invert_transform(predicted_transformed, config.transform).unwrap_or(f64::NAN);
        let e_i = ols.residuals[i];
        let h_ii = ols.leverage[i];
        let one_minus_h = 1.0 - h_ii;

        let (r_i, t_i, cooks_d, dffits, dfbetas) = if df_res == 0 || one_minus_h <= LEVERAGE_ONE_TOL
        {
            (
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                vec![f64::NAN; p],
            )
        } else if !sigma.is_finite() {
            (
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                vec![f64::NAN; p],
            )
        } else if sigma <= zero_sigma_tol {
            // Exact noiseless fit: residuals are machine-epsilon roundoff, so influence metrics are 0
            if e_i.abs() <= zero_e_tol {
                let ext = if df_res > 1 { 0.0 } else { f64::NAN };
                let dfb = diag_valid
                    .iter()
                    .map(|&valid| if valid { 0.0 } else { f64::NAN })
                    .collect();
                (0.0, ext, 0.0, ext, dfb)
            } else {
                (
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    vec![f64::NAN; p],
                )
            }
        } else {
            let sqrt_1mh = one_minus_h.sqrt();
            let r_val = e_i / (sigma * sqrt_1mh);
            let h_ratio = (h_ii / one_minus_h).max(0.0);

            let cooks_val = if rank > 0 {
                (r_val * r_val * inv_rf) * h_ratio
            } else {
                f64::NAN
            };

            let (t_val, sigma_minus_i) = if df_res > 1 {
                let denom = df_f - r_val * r_val;
                if denom > 1e-12 {
                    let ratio = (denom / df_ext_numer).sqrt();
                    let t = r_val / ratio;
                    let s_i = sigma * ratio;
                    (t, s_i)
                } else {
                    (f64::NAN, 0.0)
                }
            } else {
                (f64::NAN, f64::NAN)
            };

            let dffits_val = if t_val.is_finite() {
                t_val * h_ratio.sqrt()
            } else {
                f64::NAN
            };

            let dfb = if !sigma_minus_i.is_finite() || sigma_minus_i <= ZERO_SIGMA_TOL {
                vec![f64::NAN; p]
            } else {
                let mut dfb = vec![0.0_f64; p];
                let row_scale = e_i / (sigma_minus_i * one_minus_h);
                let x_row = &enc.x.data[i * p..(i + 1) * p];
                for (k, &x_ik) in x_row.iter().enumerate() {
                    if x_ik == 0.0 {
                        continue;
                    }
                    let s = x_ik * row_scale;
                    let c_row = &c_scaled[k * p..(k + 1) * p];
                    for (dst, &cv) in dfb.iter_mut().zip(c_row.iter()) {
                        *dst += s * cv;
                    }
                }
                if any_invalid_diag {
                    for (dst, &valid) in dfb.iter_mut().zip(diag_valid.iter()) {
                        if !valid {
                            *dst = f64::NAN;
                        }
                    }
                }
                dfb
            };

            (r_val, t_val, cooks_val, dffits_val, dfb)
        };

        let is_outlier_t =
            t_i.is_finite() && t_limit_bonferroni.is_finite() && t_i.abs() > t_limit_bonferroni;
        let is_warning_t_95 =
            t_i.is_finite() && t_limit_95.is_finite() && t_i.abs() > t_limit_95;
        let is_high_leverage = h_ii > leverage_limit;
        let is_influential_cook = cooks_d.is_finite() && cooks_d > cooks_limit;
        let is_influential_dffits = dffits.is_finite() && dffits.abs() > dffits_limit;

        let plot_val = if normal_plot_uses_external { t_i } else { r_i };
        if plot_val.is_finite() {
            normal_plot.push(NormalPlotPoint {
                std_order: run.std_order,
                run_order: run.run_order,
                residual: plot_val,
                normal_percent: 0.0,
                normal_quantile: 0.0,
            });
        }

        rows.push(DiagnosticRow {
            std_order: run.std_order,
            run_order: run.run_order,
            block: run.block,
            actual_raw,
            actual_transformed,
            predicted_transformed,
            predicted_raw,
            residual: e_i,
            leverage: h_ii,
            internally_studentized: r_i,
            externally_studentized: t_i,
            cooks_distance: cooks_d,
            dffits,
            dfbetas,
            is_outlier_t,
            is_warning_t_95,
            is_high_leverage,
            is_influential_cook,
            is_influential_dffits,
        });
    }

    // Normal Probability Plot: sort in-place and fill symmetric quantiles using half norm_inv calls
    normal_plot.sort_by(|a, b| {
        a.residual
            .total_cmp(&b.residual)
            .then_with(|| a.std_order.cmp(&b.std_order))
    });

    let m = normal_plot.len();
    if m > 0 {
        let inv_m = 1.0 / (m as f64);
        let half = m / 2;
        for idx in 0..half {
            let p_lo = ((idx as f64) + 0.5) * inv_m;
            let q_lo = norm_inv(p_lo);
            normal_plot[idx].normal_percent = 100.0 * p_lo;
            normal_plot[idx].normal_quantile = q_lo;

            let hi = m - 1 - idx;
            let p_hi = ((hi as f64) + 0.5) * inv_m;
            normal_plot[hi].normal_percent = 100.0 * p_hi;
            normal_plot[hi].normal_quantile = -q_lo;
        }
        if m % 2 == 1 {
            normal_plot[half].normal_percent = 50.0;
            normal_plot[half].normal_quantile = 0.0;
        }
    }

    let column_labels: Vec<String> = enc.columns.into_iter().map(|c| c.label).collect();

    Ok(DiagnosticsReport {
        n,
        rank,
        df_res,
        std_dev: sigma,
        column_labels,
        rows,
        normal_plot,
        normal_plot_uses_external,
        thresholds,
        box_cox,
    })
}

fn transform_constant_k(spec: TransformSpec) -> f64 {
    match spec {
        TransformSpec::Sqrt { k }
        | TransformSpec::NaturalLog { k }
        | TransformSpec::Log10 { k }
        | TransformSpec::InverseSqrt { k }
        | TransformSpec::Inverse { k }
        | TransformSpec::Power { k, .. }
        | TransformSpec::ArcSinSqrt { k } => k,
        TransformSpec::None | TransformSpec::Logit { .. } => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::generate_terms_for_order;
    use crate::math::linalg::{fit_ols, Matrix};
    use crate::types::{
        DesignKind, FactorDef, FactorValue, ModelOrder, PointType, ResponseDef, RunRow,
    };

    fn make_montgomery_ccd_yield() -> DesignTable {
        // Montgomery Ch. 11 Example 11.1 (Yield response)
        let factors = vec![
            FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
            FactorDef::numeric("B", "Temp", "degF", 170.0, 180.0),
        ];
        let a = 2.0_f64.sqrt();
        let data = vec![
            (-1.0, -1.0, PointType::Factorial, 76.5),
            (1.0, -1.0, PointType::Factorial, 78.0),
            (-1.0, 1.0, PointType::Factorial, 77.0),
            (1.0, 1.0, PointType::Factorial, 79.5),
            (-a, 0.0, PointType::Axial, 75.6),
            (a, 0.0, PointType::Axial, 78.4),
            (0.0, -a, PointType::Axial, 77.0),
            (0.0, a, PointType::Axial, 78.5),
            (0.0, 0.0, PointType::Center, 79.9),
            (0.0, 0.0, PointType::Center, 80.3),
            (0.0, 0.0, PointType::Center, 80.0),
            (0.0, 0.0, PointType::Center, 79.7),
            (0.0, 0.0, PointType::Center, 79.8),
        ];
        let rows = data
            .into_iter()
            .enumerate()
            .map(|(i, (ca, cb, pt, y))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: pt,
                factors: vec![
                    FactorValue::Numeric(factors[0].decode_numeric(ca).unwrap()),
                    FactorValue::Numeric(factors[1].decode_numeric(cb).unwrap()),
                ],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            })
            .collect();
        DesignTable {
            name: "MontgomeryCCD".into(),
            kind: DesignKind::CentralComposite,
            factors,
            responses: vec![ResponseDef::new("R1", "Yield", "%")],
            rows,
            notes: String::new(),
        }
    }

    #[test]
    fn test_diagnostics_exact_leave_one_out_identities() {
        // Verify externally studentized residuals, Cook's distance, DFFITS, and DFBETAS
        // directly against brute-force leave-one-out OLS refits for EVERY run!
        let table = make_montgomery_ccd_yield();
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let config = AnalysisConfig::new(0, terms.clone());

        let rep = compute_diagnostics(&table, &config).unwrap();
        assert_eq!(rep.n, 13);
        assert_eq!(rep.rank, 6);
        assert_eq!(rep.df_res, 7);
        assert!(rep.normal_plot_uses_external);
        assert_eq!(rep.normal_plot.len(), 13);
        assert!(rep.box_cox.is_some());

        // Build full X and y for brute-force leave-one-out comparison
        let enc = build_design_matrix(&table, &terms, Some(0), true, false).unwrap();
        let y: Vec<f64> = enc
            .active_row_indices
            .iter()
            .map(|&idx| table.rows[idx].responses[0].unwrap())
            .collect();
        let full_ols = fit_ols(&enc.x, &y).unwrap();

        for i in 0..rep.n {
            // Leave-one-out matrix X_(-i) and vector y_(-i)
            let mut x_sub_rows = Vec::with_capacity(rep.n - 1);
            let mut y_sub = Vec::with_capacity(rep.n - 1);
            for k in 0..rep.n {
                if k != i {
                    x_sub_rows.push(enc.x.row(k));
                    y_sub.push(y[k]);
                }
            }
            let x_sub = Matrix::from_rows(&x_sub_rows).unwrap();
            let loo = fit_ols(&x_sub, &y_sub).unwrap();
            let sigma_i = loo.ms_res.sqrt();

            // Predict row i using leave-one-out beta
            let xi = enc.x.row(i);
            let y_hat_i_loo: f64 = xi.iter().zip(loo.beta.iter()).map(|(a, b)| a * b).sum();

            // 1. Exact DFFITS = (y_hat_i - y_hat_i(-i)) / (sigma_(-i) * sqrt(h_ii))
            let dffits_exact =
                (full_ols.fitted[i] - y_hat_i_loo) / (sigma_i * full_ols.leverage[i].sqrt());
            assert!(
                (rep.rows[i].dffits - dffits_exact).abs() < 1e-10,
                "Row {} DFFITS mismatch: {} vs {}",
                i,
                rep.rows[i].dffits,
                dffits_exact
            );

            // 2. Exact Cook's D = sum_k (y_hat_k - y_hat_k(-i))^2 / (rank * ms_res)
            let fitted_all_loo = enc.x.mul_vec(&loo.beta).unwrap();
            let sum_sq_diff: f64 = full_ols
                .fitted
                .iter()
                .zip(fitted_all_loo.iter())
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            let cooks_exact = sum_sq_diff / (full_ols.rank as f64 * full_ols.ms_res);
            assert!(
                (rep.rows[i].cooks_distance - cooks_exact).abs() < 1e-10,
                "Row {} Cook's D mismatch: {} vs {}",
                i,
                rep.rows[i].cooks_distance,
                cooks_exact
            );

            // 3. Exact DFBETAS_ij = (beta_j - beta_j(-i)) / (sigma_(-i) * sqrt(((X^T X)^+)_jj))
            for j in 0..enc.x.cols {
                let c_jj = full_ols.xtx_pinv.get(j, j);
                let dfb_exact = (full_ols.beta[j] - loo.beta[j]) / (sigma_i * c_jj.sqrt());
                assert!(
                    (rep.rows[i].dfbetas[j] - dfb_exact).abs() < 1e-10,
                    "Row {} col {} DFBETAS mismatch: {} vs {}",
                    i,
                    j,
                    rep.rows[i].dfbetas[j],
                    dfb_exact
                );
            }
        }

        // Verify normal probability plot ordering & symmetry
        for w in rep.normal_plot.windows(2) {
            assert!(w[0].residual <= w[1].residual);
            assert!(w[0].normal_percent < w[1].normal_percent);
            assert!(w[0].normal_quantile < w[1].normal_quantile);
        }
        // Middle point (idx 6 of 13) has exact 50% probability and z = 0
        assert!((rep.normal_plot[6].normal_percent - 50.0).abs() < 1e-12);
        assert!(rep.normal_plot[6].normal_quantile.abs() < 1e-12);
        assert!((rep.normal_plot[0].normal_quantile + rep.normal_plot[12].normal_quantile).abs() < 1e-12);

        // Verify thresholds for n=13, rank=6, df_res=7
        assert!((rep.thresholds.leverage_limit - 12.0 / 13.0).abs() < 1e-12);
        assert!((rep.thresholds.cooks_limit - 1.0).abs() < 1e-12);
        assert!((rep.thresholds.cooks_soft_limit - 4.0 / 13.0).abs() < 1e-12);
        assert!((rep.thresholds.dffits_limit - 2.0 * (6.0_f64 / 13.0).sqrt()).abs() < 1e-12);
        assert!((rep.thresholds.dfbetas_limit - 2.0 / 13.0_f64.sqrt()).abs() < 1e-12);
        assert!(rep.thresholds.t_limit_bonferroni > rep.thresholds.t_limit_95);
    }

    #[test]
    fn test_diagnostics_outlier_and_transform_and_negative_box_cox() {
        let mut table = make_montgomery_ccd_yield();
        // Inject strong outlier into run 1
        table.rows[0].responses[0] = Some(105.0);
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let config = AnalysisConfig::new(0, terms.clone());
        let rep = compute_diagnostics(&table, &config).unwrap();
        assert!(rep.rows[0].is_outlier_t);
        assert!(rep.rows[0].is_influential_cook);

        // NaturalLog transform round-trip on predicted_raw
        let mut log_table = make_montgomery_ccd_yield();
        let mut log_cfg = AnalysisConfig::new(0, terms.clone());
        log_cfg.transform = TransformSpec::NaturalLog { k: 0.0 };
        let log_rep = compute_diagnostics(&log_table, &log_cfg).unwrap();
        for row in &log_rep.rows {
            assert!((row.actual_transformed - row.actual_raw.ln()).abs() < 1e-12);
            assert!((row.predicted_raw - row.predicted_transformed.exp()).abs() < 1e-12);
        }

        // Negative response -> box_cox should be None instead of erroring
        log_table.rows[0].responses[0] = Some(-5.0);
        let neg_cfg = AnalysisConfig::new(0, terms);
        let neg_rep = compute_diagnostics(&log_table, &neg_cfg).unwrap();
        assert!(neg_rep.box_cox.is_none());
    }

    #[test]
    fn test_diagnostics_edge_cases() {
        // 1. Exact noiseless linear fit -> zero residuals and finite zero studentized residuals
        let factors = vec![
            FactorDef::numeric("A", "A", "", -1.0, 1.0),
            FactorDef::numeric("B", "B", "", -1.0, 1.0),
        ];
        let pts = [
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 1.0),
            (1.0, 1.0),
            (0.0, 0.0),
            (0.0, 0.0),
        ];
        let rows: Vec<RunRow> = pts
            .iter()
            .enumerate()
            .map(|(i, &(a, b))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: if a == 0.0 && b == 0.0 {
                    PointType::Center
                } else {
                    PointType::Factorial
                },
                factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                responses: vec![Some(10.0 + 2.0 * a - 3.0 * b)],
                ignored: false,
                note: String::new(),
            })
            .collect();
        let table = DesignTable {
            name: "Noiseless".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors: factors.clone(),
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows,
            notes: String::new(),
        };
        let lin_terms = generate_terms_for_order(&factors, ModelOrder::Linear);
        let rep = compute_diagnostics(&table, &AnalysisConfig::new(0, lin_terms.clone())).unwrap();
        assert_eq!(rep.df_res, 3);
        assert!(rep.rows.iter().all(|r| r.residual.abs() < 1e-12));
        assert!(rep.rows.iter().all(|r| r.cooks_distance == 0.0));

        // 2. df_res == 1 -> normal_plot falls back to internally studentized residuals
        let mut small = table.clone();
        small.rows.truncate(4); // 4 runs, Linear model has rank 3 -> df_res = 1
        small.rows[0].responses[0] = Some(12.5);
        let rep_df1 = compute_diagnostics(&small, &AnalysisConfig::new(0, lin_terms)).unwrap();
        assert_eq!(rep_df1.df_res, 1);
        assert!(!rep_df1.normal_plot_uses_external);
        assert_eq!(rep_df1.normal_plot.len(), 4);
        assert!(rep_df1.thresholds.t_limit_95.is_nan());

        // 3. High leverage point in X space
        let mut lev_table = make_montgomery_ccd_yield();
        // Push run 1 far outside design space in A
        lev_table.rows[0].factors[0] = FactorValue::Numeric(140.0);
        let lin_ccd = generate_terms_for_order(&lev_table.factors, ModelOrder::Linear);
        let rep_lev = compute_diagnostics(&lev_table, &AnalysisConfig::new(0, lin_ccd)).unwrap();
        assert!(rep_lev.rows[0].is_high_leverage);
        assert!(rep_lev.rows[0].leverage > rep_lev.thresholds.leverage_limit);
    }

    #[test]
    fn test_diagnostics_500_row_historical_dfbetas_and_normal_plot_parity() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::numeric("B", "Pressure", "bar", 1.0, 10.0),
            FactorDef::numeric("C", "Time", "min", 10.0, 60.0),
            FactorDef::numeric("D", "Catalyst", "%", 0.5, 5.0),
            FactorDef::numeric("E", "Stirring", "rpm", 200.0, 800.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let mut rng: u64 = 0x1234_5678_9ABC_DEF1;
        let mut next_u = || -> f64 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            ((rng >> 11) as f64) / ((1u64 << 53) as f64)
        };
        let mut rows = Vec::with_capacity(500);
        for i in 0..500 {
            let ca = next_u() * 2.0 - 1.0;
            let cb = next_u() * 2.0 - 1.0;
            let cc = next_u() * 2.0 - 1.0;
            let cd = next_u() * 2.0 - 1.0;
            let ce = next_u() * 2.0 - 1.0;
            let y = 78.0 + 4.5 * ca - 2.2 * cb + 1.8 * cc + 3.1 * cd - 0.9 * ce + 1.4 * ca * cb
                - 2.6 * ca * ca
                + (next_u() - 0.5) * 1.4;
            rows.push(RunRow {
                std_order: i + 1,
                run_order: ((i * 29) % 500) + 1,
                block: (i % 2) + 1,
                point_type: PointType::Custom,
                factors: vec![
                    FactorValue::Numeric(factors[0].decode_numeric(ca).unwrap()),
                    FactorValue::Numeric(factors[1].decode_numeric(cb).unwrap()),
                    FactorValue::Numeric(factors[2].decode_numeric(cc).unwrap()),
                    FactorValue::Numeric(factors[3].decode_numeric(cd).unwrap()),
                    FactorValue::Numeric(factors[4].decode_numeric(ce).unwrap()),
                ],
                responses: vec![Some(y)],
                ignored: i == 499,
                note: String::new(),
            });
        }
        let table = DesignTable {
            name: "500-Row Parity".into(),
            kind: DesignKind::HistoricalData,
            factors,
            responses,
            rows,
            notes: String::new(),
        };
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        assert_eq!(terms.len(), 20);
        let cfg = AnalysisConfig::new(0, terms);
        let rep = compute_diagnostics(&table, &cfg).unwrap();
        assert_eq!(rep.n, 499);
        assert!(rep.box_cox.is_some());

        // Cross-check every DFBETAS entry against dense (X^T X)^+ * X^T
        let enc = build_design_matrix(&table, &cfg.terms, Some(0), true, false).unwrap();
        let raw_y: Vec<f64> = enc
            .active_row_indices
            .iter()
            .map(|&idx| table.rows[idx].responses[0].unwrap())
            .collect();
        let ols = fit_ols(&enc.x, &raw_y).unwrap();
        let pinv_xt = ols.xtx_pinv.mul(&enc.x.transpose()).unwrap();
        let p = enc.x.cols;
        let sigma = ols.ms_res.sqrt();
        for i in 0..rep.n {
            let h = ols.leverage[i];
            let one_m_h = 1.0 - h;
            let e = ols.residuals[i];
            let r = e / (sigma * one_m_h.sqrt());
            let df_f = ols.df_res as f64;
            let s_i = sigma * ((df_f - r * r) / (df_f - 1.0)).sqrt();
            for j in 0..p {
                let expected = (pinv_xt.get(j, i) * e)
                    / (s_i * one_m_h * ols.xtx_pinv.get(j, j).sqrt());
                let got = rep.rows[i].dfbetas[j];
                assert!(
                    (got - expected).abs() < 1e-12,
                    "DFBETAS mismatch at ({i}, {j}): got={got} expected={expected}"
                );
            }
        }

        // Verify normal plot symmetry & monotonicity
        let m = rep.normal_plot.len();
        assert_eq!(m, 499);
        assert_eq!(rep.normal_plot[m / 2].normal_quantile, 0.0);
        assert_eq!(rep.normal_plot[m / 2].normal_percent, 50.0);
        for i in 0..(m / 2) {
            assert!(
                (rep.normal_plot[i].normal_quantile + rep.normal_plot[m - 1 - i].normal_quantile)
                    .abs()
                    < 1e-15
            );
        }
        for w in rep.normal_plot.windows(2) {
            assert!(w[0].residual <= w[1].residual);
        }
    }
}

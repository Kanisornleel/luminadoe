use std::f64::consts::FRAC_PI_2;

use crate::coding::{self, EncodedDesign};
use crate::error::{DoeError, DoeResult};
use crate::math::linalg::{self, OlsSolution};
use crate::math::stats;
use crate::transform;
use crate::types::{
    AnalysisConfig, DesignTable, FactorDef, FactorType, FactorValue, PointType, TransformSpec,
};

/// Summary of an active experimental run used for model graph overlays and optimization seeding.
#[derive(Debug, Clone, PartialEq)]
pub struct ActiveRowSummary {
    pub std_order: usize,
    pub run_order: usize,
    pub block: usize,
    pub point_type: PointType,
    pub factors: Vec<FactorValue>,
    pub actual_raw: f64,
    pub actual_transformed: f64,
    pub predicted_transformed: f64,
    pub predicted_raw: f64,
}

/// Reusable fitted OLS response model handle for prediction, confirmation testing,
/// model graphs, and multi-response optimization.
#[derive(Debug, Clone)]
pub struct FittedResponseModel {
    pub factors: Vec<FactorDef>,
    pub response_name: String,
    pub response_units: String,
    pub config: AnalysisConfig,
    pub encoded: EncodedDesign,
    pub ols: OlsSolution,
    pub num_block_cols: usize,
    pub has_curvature: bool,
    pub active_rows_summary: Vec<ActiveRowSummary>,
}

/// Complete Design-Expert style Point Prediction output (Mean, Median, CI, PI, TI).
#[derive(Debug, Clone, PartialEq)]
pub struct PointPredictionResult {
    pub factor_values: Vec<FactorValue>,
    pub predicted_mean: f64,
    pub predicted_median: f64,
    pub predicted_transformed: f64,
    pub std_dev: f64,
    pub se_mean: f64,
    pub se_pred: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub pi_low: f64,
    pub pi_high: f64,
    pub ti_low: f64,
    pub ti_high: f64,
    pub n_confirm: usize,
    pub alpha: f64,
    pub ti_proportion: f64,
}

/// Result of comparing confirmation experimental runs against the model's Prediction Interval.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmationResult {
    pub prediction: PointPredictionResult,
    pub observed_runs: Vec<f64>,
    pub data_mean: f64,
    pub data_median: f64,
    pub data_std_dev: f64,
    pub n_runs: usize,
    pub passed: bool,
    pub message_en: String,
    pub message_th: String,
}

/// One evaluated sample point on a numeric 1D One-Factor response curve.
#[derive(Debug, Clone, PartialEq)]
pub struct OneFactorNumericPoint {
    pub x_actual: f64,
    pub x_coded: f64,
    pub predicted: f64,
    pub ci_low: f64,
    pub ci_high: f64,
}

/// One evaluated level on a categoric 1D One-Factor plot with CI and LSD bars.
#[derive(Debug, Clone, PartialEq)]
pub struct OneFactorCategoricPoint {
    pub level: String,
    pub predicted: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub lsd_low: f64,
    pub lsd_high: f64,
    pub n_level: usize,
}

/// Design point overlaid on a 1D One-Factor plot (matching held values on non-plotted factors).
#[derive(Debug, Clone, PartialEq)]
pub struct DesignPoint1D {
    pub std_order: usize,
    pub x_actual: Option<f64>,
    pub level: Option<String>,
    pub y_actual: f64,
    pub y_predicted: f64,
}

/// Output data for Design-Expert's 1D One-Factor graph (numeric curve or categoric bar/LSD plot).
#[derive(Debug, Clone, PartialEq)]
pub struct OneFactorGraph {
    pub factor_index: usize,
    pub factor_id: String,
    pub factor_name: String,
    pub factor_units: String,
    pub response_name: String,
    pub response_units: String,
    pub is_categoric: bool,
    pub alpha: f64,
    pub numeric_points: Vec<OneFactorNumericPoint>,
    pub categoric_points: Vec<OneFactorCategoricPoint>,
    /// LSD bar half-width (in transformed scale; identical to original scale when transform is None).
    pub lsd_half_width: Option<f64>,
    pub design_points: Vec<DesignPoint1D>,
}

/// Single traced series in a 2-factor Interaction Graph.
#[derive(Debug, Clone, PartialEq)]
pub struct InteractionSeries {
    pub trace_label: String,
    pub trace_value: FactorValue,
    pub predicted: Vec<f64>,
    pub ci_low: Vec<f64>,
    pub ci_high: Vec<f64>,
}

/// Output data for Design-Expert's Interaction Graph.
#[derive(Debug, Clone, PartialEq)]
pub struct InteractionGraph {
    pub factor_x_index: usize,
    pub factor_x_id: String,
    pub factor_x_name: String,
    pub factor_x_units: String,
    pub factor_trace_index: usize,
    pub factor_trace_id: String,
    pub factor_trace_name: String,
    pub factor_trace_units: String,
    pub response_name: String,
    pub response_units: String,
    pub x_is_categoric: bool,
    pub x_numeric: Vec<f64>,
    pub x_labels: Vec<String>,
    pub alpha: f64,
    pub series: Vec<InteractionSeries>,
    pub lsd_half_width: Option<f64>,
}

/// Single factor curve on an RSM Perturbation plot.
#[derive(Debug, Clone, PartialEq)]
pub struct PerturbationCurve {
    pub factor_index: usize,
    pub factor_id: String,
    pub factor_name: String,
    pub coded_values: Vec<f64>,
    pub deviations: Vec<f64>,
    pub actual_values: Vec<f64>,
    pub predicted: Vec<f64>,
}

/// Output data for Design-Expert's RSM Perturbation plot.
#[derive(Debug, Clone, PartialEq)]
pub struct PerturbationGraph {
    pub response_name: String,
    pub response_units: String,
    pub ref_point: Vec<FactorValue>,
    pub ref_predicted: f64,
    pub curves: Vec<PerturbationCurve>,
}

/// Single corner of a 3-factor Cube Plot.
#[derive(Debug, Clone, PartialEq)]
pub struct CubeCorner {
    pub coded: [i8; 3],
    pub factor_values: [FactorValue; 3],
    pub predicted: f64,
}

/// Output data for Design-Expert's 3-factor Cube Plot (all 8 corners).
#[derive(Debug, Clone, PartialEq)]
pub struct CubePlotData {
    pub factor_indices: [usize; 3],
    pub factor_ids: [String; 3],
    pub factor_names: [String; 3],
    pub response_name: String,
    pub response_units: String,
    pub corners: Vec<CubeCorner>,
}

/// Actual experimental run projected onto a 2D Contour / 3D Response Surface slice.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectedDesignPoint {
    pub x: f64,
    pub y: f64,
    pub z_actual: f64,
    pub z_predicted: f64,
    pub above_surface: bool,
    pub std_order: usize,
}

/// Evaluated 2D response grid for both 2D Contour Plot and WebGL2 3D Response Surface.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceGridData {
    pub factor_x_index: usize,
    pub factor_x_id: String,
    pub factor_x_name: String,
    pub factor_x_units: String,
    pub factor_y_index: usize,
    pub factor_y_id: String,
    pub factor_y_name: String,
    pub factor_y_units: String,
    pub response_name: String,
    pub response_units: String,
    pub x_values: Vec<f64>,
    pub y_values: Vec<f64>,
    /// Row-major grid `z_grid[iy][ix]` evaluated at `(x_values[ix], y_values[iy])`.
    pub z_grid: Vec<Vec<f64>>,
    pub z_min: f64,
    pub z_max: f64,
    pub design_points: Vec<ProjectedDesignPoint>,
}

impl SurfaceGridData {
    /// Convenience accessor for `(ix, iy)` -> `z_grid[iy][ix]`.
    #[inline]
    pub fn get(&self, ix: usize, iy: usize) -> f64 {
        self.z_grid[iy][ix]
    }
}

impl FittedResponseModel {
    /// Fit an OLS response model to a `DesignTable` according to `AnalysisConfig`.
    pub fn fit(table: &DesignTable, config: &AnalysisConfig) -> DoeResult<Self> {
        let resp_def = table.responses.get(config.response_index).ok_or_else(|| {
            DoeError::InvalidInput(format!(
                "Response index {} out of range (table has {} responses)",
                config.response_index,
                table.responses.len()
            ))
        })?;

        let encoded = coding::build_design_matrix(
            table,
            &config.terms,
            Some(config.response_index),
            config.include_blocks,
            config.include_curvature,
        )?;

        let mut raw_y = Vec::with_capacity(encoded.active_row_indices.len());
        for &ridx in &encoded.active_row_indices {
            let y = table.rows[ridx]
                .responses
                .get(config.response_index)
                .copied()
                .flatten()
                .ok_or_else(|| {
                    DoeError::InsufficientData("Missing response value in active row".into())
                })?;
            raw_y.push(y);
        }

        let trans_y = transform::transform_vector(&raw_y, config.transform)?;
        let ols = linalg::fit_ols(&encoded.x, &trans_y)?;

        let num_block_cols = encoded.block_col_indices.len();
        let has_curvature = encoded.curvature_col_index.is_some();

        let mut active_rows_summary = Vec::with_capacity(encoded.active_row_indices.len());
        for (i, &ridx) in encoded.active_row_indices.iter().enumerate() {
            let row = &table.rows[ridx];
            let pred_t = ols.fitted[i];
            let pred_raw = safe_invert_transform(pred_t, config.transform).unwrap_or(f64::NAN);
            active_rows_summary.push(ActiveRowSummary {
                std_order: row.std_order,
                run_order: row.run_order,
                block: row.block,
                point_type: row.point_type,
                factors: row.factors.clone(),
                actual_raw: raw_y[i],
                actual_transformed: trans_y[i],
                predicted_transformed: pred_t,
                predicted_raw: pred_raw,
            });
        }

        Ok(Self {
            factors: table.factors.clone(),
            response_name: resp_def.name.clone(),
            response_units: resp_def.units.clone(),
            config: config.clone(),
            encoded,
            ols,
            num_block_cols,
            has_curvature,
            active_rows_summary,
        })
    }

    /// Default held factor values: midpoints `(low + high) / 2` for numeric factors,
    /// first level for categoric factors.
    pub fn default_held_values(&self) -> Vec<FactorValue> {
        self.factors
            .iter()
            .map(|f| match &f.kind {
                FactorType::Numeric { low, high } => FactorValue::Numeric(0.5 * (low + high)),
                FactorType::Categoric { levels } => {
                    FactorValue::Categoric(levels.first().cloned().unwrap_or_default())
                }
            })
            .collect()
    }

    /// Residual standard deviation $\hat{\sigma} = \sqrt{\text{MS}_{\text{Res}}}$ (in transformed units).
    pub fn std_dev(&self) -> f64 {
        if self.ols.df_res > 0 && self.ols.ms_res.is_finite() {
            self.ols.ms_res.max(0.0).sqrt()
        } else {
            f64::NAN
        }
    }

    fn build_row_encoder(&self) -> DoeResult<coding::PredictionRowEncoder> {
        coding::PredictionRowEncoder::new(
            &self.factors,
            &self.config.terms,
            self.num_block_cols,
            self.has_curvature,
        )
    }

    /// Predict in transformed response space, returning `(y_hat_trans, x0^T (X^T X)^+ x0)`.
    pub fn predict_transformed(&self, factor_values: &[FactorValue]) -> DoeResult<(f64, f64)> {
        let x0 = coding::encode_prediction_row(
            &self.factors,
            &self.config.terms,
            factor_values,
            self.num_block_cols,
            self.has_curvature,
        )?;
        let y_hat = linalg::dot(&x0, &self.ols.beta);
        let quad = self.ols.xtx_pinv.quad_form_sym(&x0)?.max(0.0);
        Ok((y_hat, quad))
    }

    /// Predict back-transformed median response on the original scale.
    pub fn predict_raw(&self, factor_values: &[FactorValue]) -> DoeResult<f64> {
        let x0 = coding::encode_prediction_row(
            &self.factors,
            &self.config.terms,
            factor_values,
            self.num_block_cols,
            self.has_curvature,
        )?;
        let y_hat = linalg::dot(&x0, &self.ols.beta);
        safe_invert_transform(y_hat, self.config.transform)
    }

    /// Compute exact Design-Expert Point Prediction (mean, median, CI, PI for `n_confirm` runs, TI).
    pub fn point_prediction(
        &self,
        factor_values: &[FactorValue],
        n_confirm: usize,
        alpha: f64,
        ti_proportion: f64,
    ) -> DoeResult<PointPredictionResult> {
        if n_confirm == 0 {
            return Err(DoeError::InvalidInput(
                "n_confirm must be at least 1".into(),
            ));
        }
        validate_alpha(alpha)?;
        if !ti_proportion.is_finite() || ti_proportion <= 0.0 || ti_proportion >= 1.0 {
            return Err(DoeError::InvalidInput(format!(
                "ti_proportion must be in (0, 1), got {}",
                ti_proportion
            )));
        }

        let (y_hat, v) = self.predict_transformed(factor_values)?;
        let spec = self.config.transform;
        let predicted_median = safe_invert_transform(y_hat, spec)?;

        let df_res = self.ols.df_res;
        let ms_res = self.ols.ms_res;
        let has_err_est = df_res > 0 && ms_res.is_finite();
        let var_res = if has_err_est { ms_res.max(0.0) } else { 0.0 };

        // Design-Expert back-transformed mean uses residual variance sigma_hat^2 for log/power transforms.
        let predicted_mean = safe_invert_transform_mean(y_hat, var_res, spec)?;

        let (std_dev, se_mean, se_pred, ci_low, ci_high, pi_low, pi_high, ti_low, ti_high) =
            if has_err_est {
                let s = var_res.sqrt();
                let sem = s * v.sqrt();
                let sep = s * (1.0 / (n_confirm as f64) + v).sqrt();
                let t_crit = stats::t_inv(1.0 - 0.5 * alpha, df_res as f64);

                let (ci_lo, ci_hi) = invert_interval(y_hat - t_crit * sem, y_hat + t_crit * sem, spec)?;
                let (pi_lo, pi_hi) = invert_interval(y_hat - t_crit * sep, y_hat + t_crit * sep, spec)?;

                let eff_n = if v > 1e-15 {
                    1.0 / v
                } else {
                    self.ols.n.max(1) as f64
                };
                let k_ti = stats::regression_tolerance_factor(
                    eff_n,
                    df_res as f64,
                    ti_proportion,
                    1.0 - alpha,
                );
                let (ti_lo, ti_hi) = if k_ti.is_finite() {
                    invert_interval(y_hat - k_ti * s, y_hat + k_ti * s, spec)?
                } else {
                    (f64::NAN, f64::NAN)
                };

                (s, sem, sep, ci_lo, ci_hi, pi_lo, pi_hi, ti_lo, ti_hi)
            } else {
                (
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                    f64::NAN,
                )
            };

        Ok(PointPredictionResult {
            factor_values: factor_values.to_vec(),
            predicted_mean,
            predicted_median,
            predicted_transformed: y_hat,
            std_dev,
            se_mean,
            se_pred,
            ci_low,
            ci_high,
            pi_low,
            pi_high,
            ti_low,
            ti_high,
            n_confirm,
            alpha,
            ti_proportion,
        })
    }

    /// Evaluate confirmation run observations against the two-sided `100*(1-alpha)%` Prediction Interval.
    pub fn evaluate_confirmation(
        &self,
        factor_values: &[FactorValue],
        observed_runs: &[f64],
        alpha: f64,
    ) -> DoeResult<ConfirmationResult> {
        if observed_runs.is_empty() {
            return Err(DoeError::InvalidInput(
                "At least one confirmation observation is required".into(),
            ));
        }
        if observed_runs.iter().any(|v| !v.is_finite()) {
            return Err(DoeError::InvalidInput(
                "Confirmation observations must all be finite numbers".into(),
            ));
        }

        let n_runs = observed_runs.len();
        let prediction = self.point_prediction(factor_values, n_runs, alpha, 0.99)?;

        let data_mean = match self.config.transform {
            TransformSpec::None => linalg::mean(observed_runs),
            spec => {
                let transformed = transform::transform_vector(observed_runs, spec)?;
                let mean_t = linalg::mean(&transformed);
                transform::invert_transform(mean_t, spec)?
            }
        };
        let data_median = compute_median(observed_runs);
        let data_std_dev = if n_runs >= 2 {
            linalg::variance_sample(observed_runs).max(0.0).sqrt()
        } else {
            f64::NAN
        };

        let pi_available = !prediction.pi_low.is_nan() && !prediction.pi_high.is_nan();
        let passed =
            pi_available && data_mean >= prediction.pi_low && data_mean <= prediction.pi_high;

        let conf_pct = 100.0 * (1.0 - alpha);
        let (message_en, message_th) = if !pi_available {
            (
                format!(
                    "Confirmation inconclusive for '{}': insufficient residual degrees of freedom to compute {:.0}% PI (observed mean = {:.4}, predicted = {:.4}).",
                    self.response_name, conf_pct, data_mean, prediction.predicted_mean
                ),
                format!(
                    "ไม่สามารถสรุปผลยืนยันสำหรับ '{}' ได้: ไม่มีองศาอิสระของค่าคลาดเคลื่อนเพียงพอในการคำนวณช่วงทำนาย {:.0}% PI (ค่าเฉลี่ยจริง = {:.4}, ค่าทำนาย = {:.4})",
                    self.response_name, conf_pct, data_mean, prediction.predicted_mean
                ),
            )
        } else if passed {
            (
                format!(
                    "PASS: Confirmation mean for '{}' ({:.4}, n={}) falls within the {:.0}% Prediction Interval [{:.4}, {:.4}]. Model is confirmed.",
                    self.response_name, data_mean, n_runs, conf_pct, prediction.pi_low, prediction.pi_high
                ),
                format!(
                    "ผ่าน (PASS): ค่าเฉลี่ยการทดลองยืนยันของ '{}' ({:.4}, n={}) อยู่ในช่วงทำนาย {:.0}% PI [{:.4}, {:.4}] แบบจำลองมีความแม่นยำและเชื่อถือได้",
                    self.response_name, data_mean, n_runs, conf_pct, prediction.pi_low, prediction.pi_high
                ),
            )
        } else {
            (
                format!(
                    "FAIL: Confirmation mean for '{}' ({:.4}, n={}) falls outside the {:.0}% Prediction Interval [{:.4}, {:.4}]. Re-check process stability or augment the model.",
                    self.response_name, data_mean, n_runs, conf_pct, prediction.pi_low, prediction.pi_high
                ),
                format!(
                    "ไม่ผ่าน (FAIL): ค่าเฉลี่ยการทดลองยืนยันของ '{}' ({:.4}, n={}) อยู่นอกช่วงทำนาย {:.0}% PI [{:.4}, {:.4}] ควรตรวจสอบความเสถียรของกระบวนการหรือปรับปรุงแบบจำลอง",
                    self.response_name, data_mean, n_runs, conf_pct, prediction.pi_low, prediction.pi_high
                ),
            )
        };

        Ok(ConfirmationResult {
            prediction,
            observed_runs: observed_runs.to_vec(),
            data_mean,
            data_median,
            data_std_dev,
            n_runs,
            passed,
            message_en,
            message_th,
        })
    }

    /// Generate Design-Expert 1D One-Factor graph data (numeric curve with CI bands or categoric levels with CI & LSD bars).
    pub fn one_factor_curve(
        &self,
        factor_idx: usize,
        held_values: &[FactorValue],
        n_points: usize,
        alpha: f64,
    ) -> DoeResult<OneFactorGraph> {
        let factor = self.factors.get(factor_idx).ok_or_else(|| {
            DoeError::InvalidInput(format!("Factor index {} out of range", factor_idx))
        })?;
        self.validate_held_values(held_values)?;
        validate_alpha(alpha)?;

        let df_res = self.ols.df_res;
        let has_err = df_res > 0 && self.ols.ms_res.is_finite();
        let std_dev = self.std_dev();
        let t_crit = if has_err {
            stats::t_inv(1.0 - 0.5 * alpha, df_res as f64)
        } else {
            f64::NAN
        };
        let spec = self.config.transform;

        let encoder = self.build_row_encoder()?;
        let mut coded = Vec::new();
        let mut cats = Vec::new();
        encoder.prepare_factor_buffers(held_values, &mut coded, &mut cats)?;
        let mut row_buf = vec![0.0_f64; encoder.num_cols()];

        let mut numeric_points = Vec::new();
        let mut categoric_points = Vec::new();
        let mut lsd_half_width = None;

        match &factor.kind {
            FactorType::Numeric { low, high } => {
                let n = n_points.max(2);
                numeric_points.reserve(n);
                for i in 0..n {
                    let frac = (i as f64) / ((n - 1) as f64);
                    let x_actual = low + (high - low) * frac;
                    let x_coded = encoder.encode_numeric_value(factor_idx, x_actual);
                    coded[factor_idx] = x_coded;
                    encoder.encode_coded_into(&coded, &cats, &mut row_buf)?;
                    let y_hat = linalg::dot(&row_buf, &self.ols.beta);
                    let predicted = safe_invert_transform(y_hat, spec)?;
                    let (ci_low, ci_high) = if has_err {
                        let v = self.ols.xtx_pinv.quad_form_sym(&row_buf)?.max(0.0);
                        let half = t_crit * std_dev * v.sqrt();
                        invert_interval(y_hat - half, y_hat + half, spec)?
                    } else {
                        (f64::NAN, f64::NAN)
                    };
                    numeric_points.push(OneFactorNumericPoint {
                        x_actual,
                        x_coded,
                        predicted,
                        ci_low,
                        ci_high,
                    });
                }
            }
            FactorType::Categoric { levels } => {
                let mut level_counts = Vec::with_capacity(levels.len());
                for lvl in levels {
                    let count = self
                        .active_rows_summary
                        .iter()
                        .filter(|r| r.factors.get(factor_idx).and_then(|v| v.as_str()) == Some(lvl.as_str()))
                        .count();
                    level_counts.push(count);
                }

                // Harmonic mean of non-zero level sample sizes (equals arithmetic mean when balanced).
                let n_avg = harmonic_mean_counts(&level_counts);
                let lsd_half_trans = if has_err && n_avg > 0.0 {
                    Some(0.5 * t_crit * std_dev * (2.0 / n_avg).sqrt())
                } else {
                    None
                };
                lsd_half_width = lsd_half_trans;

                categoric_points.reserve(levels.len());
                for (li, lvl) in levels.iter().enumerate() {
                    cats[factor_idx] = li;
                    encoder.encode_coded_into(&coded, &cats, &mut row_buf)?;
                    let y_hat = linalg::dot(&row_buf, &self.ols.beta);
                    let predicted = safe_invert_transform(y_hat, spec)?;
                    let (ci_low, ci_high) = if has_err {
                        let v = self.ols.xtx_pinv.quad_form_sym(&row_buf)?.max(0.0);
                        let half = t_crit * std_dev * v.sqrt();
                        invert_interval(y_hat - half, y_hat + half, spec)?
                    } else {
                        (f64::NAN, f64::NAN)
                    };
                    let (lsd_low, lsd_high) = if let Some(lh) = lsd_half_trans {
                        invert_interval(y_hat - lh, y_hat + lh, spec)?
                    } else {
                        (f64::NAN, f64::NAN)
                    };
                    categoric_points.push(OneFactorCategoricPoint {
                        level: lvl.clone(),
                        predicted,
                        ci_low,
                        ci_high,
                        lsd_low,
                        lsd_high,
                        n_level: level_counts[li],
                    });
                }
            }
        }

        // Collect design points near held values on all other factors.
        let mut design_points = Vec::new();
        for row in &self.active_rows_summary {
            if self.matches_held_except(&row.factors, held_values, &[factor_idx]) {
                let (x_actual, level) = match &row.factors[factor_idx] {
                    FactorValue::Numeric(v) => (Some(*v), None),
                    FactorValue::Categoric(s) => (None, Some(s.clone())),
                };
                design_points.push(DesignPoint1D {
                    std_order: row.std_order,
                    x_actual,
                    level,
                    y_actual: row.actual_raw,
                    y_predicted: row.predicted_raw,
                });
            }
        }

        Ok(OneFactorGraph {
            factor_index: factor_idx,
            factor_id: factor.id.clone(),
            factor_name: factor.name.clone(),
            factor_units: factor.units.clone(),
            response_name: self.response_name.clone(),
            response_units: self.response_units.clone(),
            is_categoric: factor.is_categoric(),
            alpha,
            numeric_points,
            categoric_points,
            lsd_half_width,
            design_points,
        })
    }

    /// Generate Design-Expert 2-factor Interaction Graph data.
    pub fn interaction_graph(
        &self,
        factor_x: usize,
        factor_trace: usize,
        held_values: &[FactorValue],
        n_points: usize,
        alpha: f64,
    ) -> DoeResult<InteractionGraph> {
        if factor_x == factor_trace {
            return Err(DoeError::InvalidInput(
                "factor_x and factor_trace must be distinct".into(),
            ));
        }
        let fx = self.factors.get(factor_x).ok_or_else(|| {
            DoeError::InvalidInput(format!("factor_x index {} out of range", factor_x))
        })?;
        let ft = self.factors.get(factor_trace).ok_or_else(|| {
            DoeError::InvalidInput(format!("factor_trace index {} out of range", factor_trace))
        })?;
        self.validate_held_values(held_values)?;
        validate_alpha(alpha)?;

        let df_res = self.ols.df_res;
        let has_err = df_res > 0 && self.ols.ms_res.is_finite();
        let std_dev = self.std_dev();
        let t_crit = if has_err {
            stats::t_inv(1.0 - 0.5 * alpha, df_res as f64)
        } else {
            f64::NAN
        };
        let spec = self.config.transform;

        let encoder = self.build_row_encoder()?;
        let mut coded = Vec::new();
        let mut cats = Vec::new();
        encoder.prepare_factor_buffers(held_values, &mut coded, &mut cats)?;
        let mut row_buf = vec![0.0_f64; encoder.num_cols()];

        // Build X-axis sweep values
        let (x_is_categoric, x_numeric, x_labels, x_coded): (
            bool,
            Vec<f64>,
            Vec<String>,
            Vec<f64>,
        ) = match &fx.kind {
            FactorType::Numeric { low, high } => {
                let n = n_points.max(2);
                let mut nums = Vec::with_capacity(n);
                let mut lbls = Vec::with_capacity(n);
                let mut x_c = Vec::with_capacity(n);
                for i in 0..n {
                    let frac = (i as f64) / ((n - 1) as f64);
                    let x = low + (high - low) * frac;
                    nums.push(x);
                    lbls.push(format_compact(x));
                    x_c.push(encoder.encode_numeric_value(factor_x, x));
                }
                (false, nums, lbls, x_c)
            }
            FactorType::Categoric { levels } => (true, Vec::new(), levels.clone(), Vec::new()),
        };
        let x_len = if x_is_categoric {
            x_labels.len()
        } else {
            x_coded.len()
        };

        // Build trace levels
        let trace_levels: Vec<(String, FactorValue)> = match &ft.kind {
            FactorType::Numeric { low, high } => vec![
                (
                    format!("{} = {} (-1)", ft.id, format_compact(*low)),
                    FactorValue::Numeric(*low),
                ),
                (
                    format!("{} = {} (+1)", ft.id, format_compact(*high)),
                    FactorValue::Numeric(*high),
                ),
            ],
            FactorType::Categoric { levels } => levels
                .iter()
                .map(|l| (format!("{} = {}", ft.id, l), FactorValue::Categoric(l.clone())))
                .collect(),
        };

        let mut series = Vec::with_capacity(trace_levels.len());
        for (trace_idx, (trace_label, trace_value)) in trace_levels.into_iter().enumerate() {
            match &trace_value {
                FactorValue::Numeric(v) => {
                    coded[factor_trace] = encoder.encode_numeric_value(factor_trace, *v);
                }
                FactorValue::Categoric(_) => {
                    cats[factor_trace] = trace_idx;
                }
            }
            let mut predicted = Vec::with_capacity(x_len);
            let mut ci_low = Vec::with_capacity(x_len);
            let mut ci_high = Vec::with_capacity(x_len);
            for xi in 0..x_len {
                if x_is_categoric {
                    cats[factor_x] = xi;
                } else {
                    coded[factor_x] = x_coded[xi];
                }
                encoder.encode_coded_into(&coded, &cats, &mut row_buf)?;
                let y_hat = linalg::dot(&row_buf, &self.ols.beta);
                let pred = safe_invert_transform(y_hat, spec)?;
                let (lo, hi) = if has_err {
                    let v = self.ols.xtx_pinv.quad_form_sym(&row_buf)?.max(0.0);
                    let half = t_crit * std_dev * v.sqrt();
                    invert_interval(y_hat - half, y_hat + half, spec)?
                } else {
                    (f64::NAN, f64::NAN)
                };
                predicted.push(pred);
                ci_low.push(lo);
                ci_high.push(hi);
            }
            series.push(InteractionSeries {
                trace_label,
                trace_value,
                predicted,
                ci_low,
                ci_high,
            });
        }

        // Compute cell-level LSD half-width if both factors are categoric (useful for multi-way ANOVA interaction plots).
        let lsd_half_width = if fx.is_categoric() && ft.is_categoric() && has_err {
            if let (FactorType::Categoric { levels: lx }, FactorType::Categoric { levels: lt }) =
                (&fx.kind, &ft.kind)
            {
                let mut counts = Vec::with_capacity(lx.len() * lt.len());
                for a in lx {
                    for b in lt {
                        let c = self
                            .active_rows_summary
                            .iter()
                            .filter(|r| {
                                r.factors.get(factor_x).and_then(|v| v.as_str()) == Some(a.as_str())
                                    && r.factors.get(factor_trace).and_then(|v| v.as_str())
                                        == Some(b.as_str())
                            })
                            .count();
                        counts.push(c);
                    }
                }
                let n_avg = harmonic_mean_counts(&counts);
                if n_avg > 0.0 {
                    Some(0.5 * t_crit * std_dev * (2.0 / n_avg).sqrt())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        Ok(InteractionGraph {
            factor_x_index: factor_x,
            factor_x_id: fx.id.clone(),
            factor_x_name: fx.name.clone(),
            factor_x_units: fx.units.clone(),
            factor_trace_index: factor_trace,
            factor_trace_id: ft.id.clone(),
            factor_trace_name: ft.name.clone(),
            factor_trace_units: ft.units.clone(),
            response_name: self.response_name.clone(),
            response_units: self.response_units.clone(),
            x_is_categoric,
            x_numeric,
            x_labels,
            alpha,
            series,
            lsd_half_width,
        })
    }

    /// Generate Design-Expert RSM Perturbation plot data:
    /// sweeps each numeric factor from coded `-1` to `+1` while holding all other factors at `ref_point`.
    pub fn perturbation_graph(
        &self,
        ref_point: &[FactorValue],
        n_points: usize,
    ) -> DoeResult<PerturbationGraph> {
        self.validate_held_values(ref_point)?;
        let encoder = self.build_row_encoder()?;
        let mut coded = Vec::new();
        let mut cats = Vec::new();
        encoder.prepare_factor_buffers(ref_point, &mut coded, &mut cats)?;
        let mut row_buf = vec![0.0_f64; encoder.num_cols()];
        let spec = self.config.transform;

        encoder.encode_coded_into(&coded, &cats, &mut row_buf)?;
        let ref_predicted = safe_invert_transform(linalg::dot(&row_buf, &self.ols.beta), spec)?;

        let n = n_points.max(2);
        let mut curves = Vec::new();

        for (fi, factor) in self.factors.iter().enumerate() {
            if !factor.is_numeric() {
                continue;
            }
            let ref_actual = ref_point[fi].as_f64().ok_or_else(|| {
                DoeError::InvalidInput(format!(
                    "Reference value for numeric factor '{}' must be numeric",
                    factor.name
                ))
            })?;
            let ref_coded = factor.encode_numeric(ref_actual).unwrap_or(0.0);
            let orig_coded = coded[fi];
            let zero_range = encoder.is_zero_range_numeric(fi);

            let mut coded_values = Vec::with_capacity(n);
            let mut deviations = Vec::with_capacity(n);
            let mut actual_values = Vec::with_capacity(n);
            let mut predicted = Vec::with_capacity(n);

            for i in 0..n {
                let c = -1.0 + 2.0 * (i as f64) / ((n - 1) as f64);
                let actual = factor.decode_numeric(c).unwrap_or(ref_actual);
                coded[fi] = if zero_range { 0.0 } else { c };
                encoder.encode_coded_into(&coded, &cats, &mut row_buf)?;
                let pred = safe_invert_transform(linalg::dot(&row_buf, &self.ols.beta), spec)?;
                coded_values.push(c);
                deviations.push(c - ref_coded);
                actual_values.push(actual);
                predicted.push(pred);
            }
            coded[fi] = orig_coded;

            curves.push(PerturbationCurve {
                factor_index: fi,
                factor_id: factor.id.clone(),
                factor_name: factor.name.clone(),
                coded_values,
                deviations,
                actual_values,
                predicted,
            });
        }

        Ok(PerturbationGraph {
            response_name: self.response_name.clone(),
            response_units: self.response_units.clone(),
            ref_point: ref_point.to_vec(),
            ref_predicted,
            curves,
        })
    }

    /// Evaluate all 8 corners `(-1/+1, -1/+1, -1/+1)` of 3 chosen factors for a Cube Plot.
    pub fn cube_plot(
        &self,
        factors_xyz: [usize; 3],
        held_values: &[FactorValue],
    ) -> DoeResult<CubePlotData> {
        let [fx_i, fy_i, fz_i] = factors_xyz;
        if fx_i == fy_i || fx_i == fz_i || fy_i == fz_i {
            return Err(DoeError::InvalidInput(
                "Cube plot requires three distinct factor indices".into(),
            ));
        }
        let fx = self.factors.get(fx_i).ok_or_else(|| {
            DoeError::InvalidInput(format!("Factor index {} out of range", fx_i))
        })?;
        let fy = self.factors.get(fy_i).ok_or_else(|| {
            DoeError::InvalidInput(format!("Factor index {} out of range", fy_i))
        })?;
        let fz = self.factors.get(fz_i).ok_or_else(|| {
            DoeError::InvalidInput(format!("Factor index {} out of range", fz_i))
        })?;
        self.validate_held_values(held_values)?;

        let corner_val = |f: &FactorDef, sign: i8| -> DoeResult<FactorValue> {
            match &f.kind {
                FactorType::Numeric { low, high } => {
                    Ok(FactorValue::Numeric(if sign < 0 { *low } else { *high }))
                }
                FactorType::Categoric { levels } => {
                    if levels.len() < 2 {
                        return Err(DoeError::InvalidInput(format!(
                            "Categoric factor '{}' must have at least 2 levels for cube plot",
                            f.name
                        )));
                    }
                    let lvl = if sign < 0 {
                        levels[0].clone()
                    } else {
                        levels[levels.len() - 1].clone()
                    };
                    Ok(FactorValue::Categoric(lvl))
                }
            }
        };

        let mut corners = Vec::with_capacity(8);
        let mut pt = held_values.to_vec();
        for &sz in &[-1_i8, 1_i8] {
            for &sy in &[-1_i8, 1_i8] {
                for &sx in &[-1_i8, 1_i8] {
                    let vx = corner_val(fx, sx)?;
                    let vy = corner_val(fy, sy)?;
                    let vz = corner_val(fz, sz)?;
                    pt[fx_i] = vx.clone();
                    pt[fy_i] = vy.clone();
                    pt[fz_i] = vz.clone();
                    let predicted = self.predict_raw(&pt)?;
                    corners.push(CubeCorner {
                        coded: [sx, sy, sz],
                        factor_values: [vx, vy, vz],
                        predicted,
                    });
                }
            }
        }

        Ok(CubePlotData {
            factor_indices: factors_xyz,
            factor_ids: [fx.id.clone(), fy.id.clone(), fz.id.clone()],
            factor_names: [fx.name.clone(), fy.name.clone(), fz.name.clone()],
            response_name: self.response_name.clone(),
            response_units: self.response_units.clone(),
            corners,
        })
    }

    /// Evaluate back-transformed predicted response on a `res_x x res_y` grid over
    /// `[low_x, high_x] x [low_y, high_y]` for 2D Contour and WebGL2 3D Response Surface plots.
    pub fn surface_grid(
        &self,
        factor_x: usize,
        factor_y: usize,
        held_values: &[FactorValue],
        res_x: usize,
        res_y: usize,
    ) -> DoeResult<SurfaceGridData> {
        if factor_x == factor_y {
            return Err(DoeError::InvalidInput(
                "factor_x and factor_y must be distinct".into(),
            ));
        }
        let fx = self.factors.get(factor_x).ok_or_else(|| {
            DoeError::InvalidInput(format!("factor_x index {} out of range", factor_x))
        })?;
        let fy = self.factors.get(factor_y).ok_or_else(|| {
            DoeError::InvalidInput(format!("factor_y index {} out of range", factor_y))
        })?;
        let (low_x, high_x) = match fx.kind {
            FactorType::Numeric { low, high } => (low, high),
            FactorType::Categoric { .. } => {
                return Err(DoeError::InvalidInput(format!(
                    "Surface grid requires numeric factor_x, got categoric '{}'",
                    fx.name
                )));
            }
        };
        let (low_y, high_y) = match fy.kind {
            FactorType::Numeric { low, high } => (low, high),
            FactorType::Categoric { .. } => {
                return Err(DoeError::InvalidInput(format!(
                    "Surface grid requires numeric factor_y, got categoric '{}'",
                    fy.name
                )));
            }
        };
        self.validate_held_values(held_values)?;

        let nx = res_x.max(2);
        let ny = res_y.max(2);
        let x_values: Vec<f64> = (0..nx)
            .map(|ix| low_x + (high_x - low_x) * (ix as f64) / ((nx - 1) as f64))
            .collect();
        let y_values: Vec<f64> = (0..ny)
            .map(|iy| low_y + (high_y - low_y) * (iy as f64) / ((ny - 1) as f64))
            .collect();

        let encoder = self.build_row_encoder()?;
        let mut coded = Vec::new();
        let mut cats = Vec::new();
        encoder.prepare_factor_buffers(held_values, &mut coded, &mut cats)?;
        let mut row_buf = vec![0.0_f64; encoder.num_cols()];
        let spec = self.config.transform;

        let x_coded: Vec<f64> = x_values
            .iter()
            .map(|&xv| encoder.encode_numeric_value(factor_x, xv))
            .collect();
        let y_coded: Vec<f64> = y_values
            .iter()
            .map(|&yv| encoder.encode_numeric_value(factor_y, yv))
            .collect();

        let mut z_grid = Vec::with_capacity(ny);
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;

        for &yc in &y_coded {
            coded[factor_y] = yc;
            let mut row = Vec::with_capacity(nx);
            for &xc in &x_coded {
                coded[factor_x] = xc;
                encoder.encode_coded_into(&coded, &cats, &mut row_buf)?;
                let y_hat = linalg::dot(&row_buf, &self.ols.beta);
                let z = safe_invert_transform(y_hat, spec)?;
                if z.is_finite() {
                    if z < z_min {
                        z_min = z;
                    }
                    if z > z_max {
                        z_max = z;
                    }
                }
                row.push(z);
            }
            z_grid.push(row);
        }

        if !z_min.is_finite() {
            z_min = f64::NAN;
        }
        if !z_max.is_finite() {
            z_max = f64::NAN;
        }

        // Project actual design points that match held values on non-plotted factors.
        let mut design_points = Vec::new();
        for row in &self.active_rows_summary {
            if self.matches_held_except(&row.factors, held_values, &[factor_x, factor_y]) {
                if let (Some(x), Some(y)) = (
                    row.factors[factor_x].as_f64(),
                    row.factors[factor_y].as_f64(),
                ) {
                    coded[factor_x] = encoder.encode_numeric_value(factor_x, x);
                    coded[factor_y] = encoder.encode_numeric_value(factor_y, y);
                    let z_predicted = encoder
                        .encode_coded_into(&coded, &cats, &mut row_buf)
                        .and_then(|()| {
                            let y_hat = linalg::dot(&row_buf, &self.ols.beta);
                            safe_invert_transform(y_hat, spec)
                        })
                        .unwrap_or(row.predicted_raw);
                    design_points.push(ProjectedDesignPoint {
                        x,
                        y,
                        z_actual: row.actual_raw,
                        z_predicted,
                        above_surface: row.actual_raw >= z_predicted,
                        std_order: row.std_order,
                    });
                }
            }
        }

        Ok(SurfaceGridData {
            factor_x_index: factor_x,
            factor_x_id: fx.id.clone(),
            factor_x_name: fx.name.clone(),
            factor_x_units: fx.units.clone(),
            factor_y_index: factor_y,
            factor_y_id: fy.id.clone(),
            factor_y_name: fy.name.clone(),
            factor_y_units: fy.units.clone(),
            response_name: self.response_name.clone(),
            response_units: self.response_units.clone(),
            x_values,
            y_values,
            z_grid,
            z_min,
            z_max,
            design_points,
        })
    }

    fn validate_held_values(&self, held_values: &[FactorValue]) -> DoeResult<()> {
        if held_values.len() != self.factors.len() {
            return Err(DoeError::InvalidInput(format!(
                "Expected {} held factor values, got {}",
                self.factors.len(),
                held_values.len()
            )));
        }
        for (f, fv) in self.factors.iter().zip(held_values.iter()) {
            // Validate type and level membership via coding::encode_factor_value
            let _ = coding::encode_factor_value(f, fv)?;
        }
        Ok(())
    }

    fn matches_held_except(
        &self,
        row_factors: &[FactorValue],
        held_values: &[FactorValue],
        excluded: &[usize],
    ) -> bool {
        const CODED_TOL: f64 = 0.1;
        for (j, f) in self.factors.iter().enumerate() {
            if excluded.contains(&j) {
                continue;
            }
            match (&f.kind, row_factors.get(j), held_values.get(j)) {
                (
                    FactorType::Numeric { .. },
                    Some(FactorValue::Numeric(rv)),
                    Some(FactorValue::Numeric(hv)),
                ) => {
                    let rc = f.encode_numeric(*rv).unwrap_or(0.0);
                    let hc = f.encode_numeric(*hv).unwrap_or(0.0);
                    if (rc - hc).abs() > CODED_TOL {
                        return false;
                    }
                }
                (
                    FactorType::Categoric { .. },
                    Some(FactorValue::Categoric(rs)),
                    Some(FactorValue::Categoric(hs)),
                ) => {
                    if rs != hs {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
}

fn validate_alpha(alpha: f64) -> DoeResult<()> {
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return Err(DoeError::InvalidInput(format!(
            "alpha must be in (0, 1), got {}",
            alpha
        )));
    }
    Ok(())
}

fn compute_median(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    let mut sorted = xs.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        0.5 * (sorted[n / 2 - 1] + sorted[n / 2])
    }
}

fn harmonic_mean_counts(counts: &[usize]) -> f64 {
    let mut inv_sum = 0.0;
    let mut k = 0usize;
    for &c in counts {
        if c > 0 {
            inv_sum += 1.0 / (c as f64);
            k += 1;
        }
    }
    if k == 0 || inv_sum <= 0.0 {
        0.0
    } else {
        (k as f64) / inv_sum
    }
}

fn format_compact(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e12 {
        format!("{:.0}", v.round())
    } else {
        let s = format!("{:.4}", v);
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    }
}

/// Safe inverse transform wrapper guarding extreme Logit overflow while delegating to `transform::invert_transform`.
pub(crate) fn safe_invert_transform(yt: f64, spec: TransformSpec) -> DoeResult<f64> {
    if let TransformSpec::Logit { lower, upper } = spec {
        if yt > 700.0 {
            return Ok(upper);
        }
        if yt < -700.0 {
            return Ok(lower);
        }
    }
    transform::invert_transform(yt, spec)
}

fn safe_invert_transform_mean(yt: f64, var_y: f64, spec: TransformSpec) -> DoeResult<f64> {
    if let TransformSpec::Logit { lower, upper } = spec {
        if yt > 700.0 {
            return Ok(upper);
        }
        if yt < -700.0 {
            return Ok(lower);
        }
    }
    transform::invert_transform_mean(yt, var_y, spec)
}

/// Back-transform a transformed-scale interval `[lo_t, hi_t]` safely to original units,
/// properly handling domain boundaries and order-reversing transforms (`transform_reverses_order`).
fn invert_interval(lo_t: f64, hi_t: f64, spec: TransformSpec) -> DoeResult<(f64, f64)> {
    let (a, b) = match spec {
        TransformSpec::None => (lo_t, hi_t),
        TransformSpec::Sqrt { k } => {
            let l = lo_t.max(0.0);
            let h = hi_t.max(0.0);
            (l * l - k, h * h - k)
        }
        TransformSpec::NaturalLog { .. } | TransformSpec::Log10 { .. } => (
            transform::invert_transform(lo_t, spec)?,
            transform::invert_transform(hi_t, spec)?,
        ),
        TransformSpec::Logit { .. } => (
            safe_invert_transform(lo_t, spec)?,
            safe_invert_transform(hi_t, spec)?,
        ),
        TransformSpec::ArcSinSqrt { k } => {
            let l = lo_t.clamp(0.0, FRAC_PI_2).sin();
            let h = hi_t.clamp(0.0, FRAC_PI_2).sin();
            (l * l - k, h * h - k)
        }
        TransformSpec::InverseSqrt { .. } => {
            let low = if hi_t > 0.0 {
                transform::invert_transform(hi_t, spec)?
            } else {
                f64::NAN
            };
            let high = if lo_t > 0.0 {
                transform::invert_transform(lo_t, spec)?
            } else {
                f64::INFINITY
            };
            return Ok((low, high));
        }
        TransformSpec::Inverse { .. } => {
            if (lo_t > 0.0 && hi_t > 0.0) || (lo_t < 0.0 && hi_t < 0.0) {
                let low = transform::invert_transform(hi_t, spec)?;
                let high = transform::invert_transform(lo_t, spec)?;
                return Ok((low, high));
            } else if lo_t <= 0.0 && hi_t > 0.0 {
                let low = transform::invert_transform(hi_t, spec)?;
                return Ok((low, f64::INFINITY));
            } else {
                return Ok((f64::NAN, f64::NAN));
            }
        }
        TransformSpec::Power { lambda, k } => {
            if lambda.abs() < 1e-12 {
                (
                    transform::invert_transform(lo_t, spec)?,
                    transform::invert_transform(hi_t, spec)?,
                )
            } else if lambda > 0.0 {
                let inv_l = 1.0 / lambda;
                let needs_nonneg = inv_l.fract().abs() > 1e-12;
                let low = if needs_nonneg && lo_t <= 0.0 {
                    -k
                } else {
                    transform::invert_transform(lo_t, spec)?
                };
                let high = if needs_nonneg && hi_t <= 0.0 {
                    -k
                } else {
                    transform::invert_transform(hi_t, spec)?
                };
                (low, high)
            } else {
                // Negative power reverses order on (0, +inf)
                let low = if hi_t > 0.0 {
                    transform::invert_transform(hi_t, spec)?
                } else {
                    f64::NAN
                };
                let high = if lo_t > 0.0 {
                    transform::invert_transform(lo_t, spec)?
                } else {
                    f64::INFINITY
                };
                return Ok((low, high));
            }
        }
    };

    if transform::transform_reverses_order(spec) {
        Ok((b, a))
    } else if a.is_finite() && b.is_finite() && a > b {
        Ok((b, a))
    } else {
        Ok((a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::generate_terms_for_order;
    use crate::types::{DesignKind, ModelOrder, ResponseDef, RunRow};

    fn montgomery_ccd_table() -> DesignTable {
        let f_time = FactorDef::numeric("A", "Time", "min", 80.0, 90.0);
        let f_temp = FactorDef::numeric("B", "Temperature", "F", 170.0, 180.0);
        let responses = vec![
            ResponseDef::new("R1", "Yield", "%"),
            ResponseDef::new("R2", "Viscosity", "cP"),
            ResponseDef::new("R3", "Molecular Weight", "g/mol"),
        ];
        let raw_runs: &[(f64, f64, PointType, f64, f64, f64)] = &[
            (80.0, 170.0, PointType::Factorial, 76.5, 62.0, 2940.0),
            (80.0, 180.0, PointType::Factorial, 77.0, 60.0, 3470.0),
            (90.0, 170.0, PointType::Factorial, 78.0, 66.0, 3680.0),
            (90.0, 180.0, PointType::Factorial, 79.5, 59.0, 3890.0),
            (85.0, 175.0, PointType::Center, 79.9, 72.0, 3480.0),
            (85.0, 175.0, PointType::Center, 80.3, 69.0, 3200.0),
            (85.0, 175.0, PointType::Center, 80.0, 68.0, 3410.0),
            (85.0, 175.0, PointType::Center, 79.7, 70.0, 3290.0),
            (85.0, 175.0, PointType::Center, 79.8, 71.0, 3500.0),
            (92.07, 175.0, PointType::Axial, 78.4, 68.0, 3360.0),
            (77.93, 175.0, PointType::Axial, 75.6, 71.0, 3020.0),
            (85.0, 182.07, PointType::Axial, 78.5, 58.0, 3630.0),
            (85.0, 167.93, PointType::Axial, 77.0, 57.0, 3150.0),
        ];
        let rows = raw_runs
            .iter()
            .enumerate()
            .map(|(i, &(t, temp, pt, y1, y2, y3))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: pt,
                factors: vec![FactorValue::Numeric(t), FactorValue::Numeric(temp)],
                responses: vec![Some(y1), Some(y2), Some(y3)],
                ignored: false,
                note: String::new(),
            })
            .collect();

        DesignTable {
            name: "Montgomery CCD".into(),
            kind: DesignKind::CentralComposite,
            factors: vec![f_time, f_temp],
            responses,
            rows,
            notes: String::new(),
        }
    }

    #[test]
    fn point_prediction_intervals_and_confirmation_montgomery() {
        let table = montgomery_ccd_table();
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let cfg = AnalysisConfig::new(0, terms);
        let model = FittedResponseModel::fit(&table, &cfg).unwrap();

        let center = vec![FactorValue::Numeric(85.0), FactorValue::Numeric(175.0)];
        let (y_hat, v) = model.predict_transformed(&center).unwrap();
        assert!((y_hat - 79.94).abs() < 0.05);
        assert!((v - 0.2).abs() < 1e-3);

        let pp1 = model.point_prediction(&center, 1, 0.05, 0.99).unwrap();
        let pp5 = model.point_prediction(&center, 5, 0.05, 0.99).unwrap();
        assert!((pp1.predicted_mean - pp1.predicted_median).abs() < 1e-12);
        assert!(pp1.ti_low < pp1.pi_low && pp1.pi_low < pp1.ci_low);
        assert!(pp1.ci_low < pp1.predicted_mean && pp1.predicted_mean < pp1.ci_high);
        assert!(pp1.ci_high < pp1.pi_high && pp1.pi_high < pp1.ti_high);
        // PI shrinks as n_confirm increases from 1 to 5
        assert!(pp5.se_pred < pp1.se_pred);
        assert!(pp5.pi_low > pp1.pi_low && pp5.pi_high < pp1.pi_high);

        // Confirmation pass
        let c_pass = model
            .evaluate_confirmation(&center, &[79.8, 80.1, 79.9], 0.05)
            .unwrap();
        assert!(c_pass.passed);
        assert_eq!(c_pass.n_runs, 3);
        assert!((c_pass.data_median - 79.9).abs() < 1e-12);
        assert!(c_pass.data_std_dev.is_finite() && c_pass.data_std_dev > 0.0);
        assert!(c_pass.message_en.contains("PASS"));
        assert!(c_pass.message_th.contains("PASS"));

        // Confirmation fail (single run -> NaN sample std_dev)
        let c_fail = model.evaluate_confirmation(&center, &[72.0], 0.05).unwrap();
        assert!(!c_fail.passed);
        assert!(c_fail.data_std_dev.is_nan());
        assert!(c_fail.message_en.contains("FAIL"));
        assert!(c_fail.message_th.contains("FAIL"));
    }

    #[test]
    fn blocks_curvature_and_saturated_models() {
        // 2^2 factorial in 2 blocks + 2 center points with curvature and block offset
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 10.0, 20.0),
            FactorDef::numeric("B", "Time", "min", 1.0, 5.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        // True model: 50 + 5*A - 3*B + block_offset (+4 for block 1, -4 for block 2) + 8*is_center
        let data = [
            (10.0, 1.0, 1, PointType::Factorial, 50.0 - 5.0 + 3.0 + 4.0 + 0.1),
            (20.0, 1.0, 2, PointType::Factorial, 50.0 + 5.0 + 3.0 - 4.0 - 0.1),
            (10.0, 5.0, 2, PointType::Factorial, 50.0 - 5.0 - 3.0 - 4.0 + 0.1),
            (20.0, 5.0, 1, PointType::Factorial, 50.0 + 5.0 - 3.0 + 4.0 - 0.1),
            (15.0, 3.0, 1, PointType::Center, 50.0 + 4.0 + 8.0 + 0.2),
            (15.0, 3.0, 2, PointType::Center, 50.0 - 4.0 + 8.0 - 0.2),
            (15.0, 3.0, 1, PointType::Center, 50.0 + 4.0 + 8.0 - 0.1),
            (15.0, 3.0, 2, PointType::Center, 50.0 - 4.0 + 8.0 + 0.1),
        ];
        let rows: Vec<RunRow> = data
            .iter()
            .enumerate()
            .map(|(i, &(a, b, blk, pt, y))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: blk,
                point_type: pt,
                factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            })
            .collect();
        let table = DesignTable {
            name: "Blocked Curvature".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        };

        let mut cfg = AnalysisConfig::new(0, generate_terms_for_order(&table.factors, ModelOrder::Linear));
        cfg.include_blocks = true;
        cfg.include_curvature = true;
        let model = FittedResponseModel::fit(&table, &cfg).unwrap();
        assert_eq!(model.num_block_cols, 1);
        assert!(model.has_curvature);

        // Prediction averages across blocks (block=0) and evaluates factorial plane (curv=0) -> ~50.0 at center
        let center = vec![FactorValue::Numeric(15.0), FactorValue::Numeric(3.0)];
        let pred = model.predict_raw(&center).unwrap();
        assert!((pred - 50.0).abs() < 0.2, "expected ~50.0, got {}", pred);

        // Saturated 4-run 2^2 model with 2FI (df_res == 0)
        let mut sat_table = table.clone();
        sat_table.rows.truncate(4);
        let mut sat_cfg =
            AnalysisConfig::new(0, generate_terms_for_order(&sat_table.factors, ModelOrder::TwoFI));
        sat_cfg.include_blocks = false;
        sat_cfg.include_curvature = false;
        let sat_model = FittedResponseModel::fit(&sat_table, &sat_cfg).unwrap();
        assert_eq!(sat_model.ols.df_res, 0);
        let pp = sat_model.point_prediction(&center, 1, 0.05, 0.99).unwrap();
        assert!(pp.predicted_mean.is_finite());
        assert!(pp.ci_low.is_nan() && pp.pi_low.is_nan() && pp.ti_low.is_nan());
        let conf = sat_model.evaluate_confirmation(&center, &[50.0], 0.05).unwrap();
        assert!(!conf.passed);
    }

    #[test]
    fn transformations_mean_vs_median_and_order_reversal() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 10.0, 30.0),
            FactorDef::numeric("B", "Time", "min", 1.0, 5.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Rate", "s")];
        let pts = [
            (10.0, 1.0, 0.002),
            (30.0, 1.0, -0.002),
            (10.0, 5.0, -0.001),
            (30.0, 5.0, 0.003),
            (20.0, 3.0, 0.001),
            (20.0, 3.0, -0.003),
            (20.0, 3.0, 0.000),
        ];
        let rows: Vec<RunRow> = pts
            .iter()
            .enumerate()
            .map(|(i, &(a, b, eps))| {
                let ca = (a - 20.0) / 10.0;
                let cb = (b - 3.0) / 2.0;
                let inv_y = 0.1 + 0.02 * ca - 0.01 * cb + eps;
                RunRow {
                    std_order: i + 1,
                    run_order: i + 1,
                    block: 1,
                    point_type: if ca == 0.0 && cb == 0.0 {
                        PointType::Center
                    } else {
                        PointType::Factorial
                    },
                    factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                    responses: vec![Some(1.0 / inv_y)],
                    ignored: false,
                    note: String::new(),
                }
            })
            .collect();
        let table = DesignTable {
            name: "Transform Test".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        };
        let center = vec![FactorValue::Numeric(20.0), FactorValue::Numeric(3.0)];

        for spec in [
            TransformSpec::Inverse { k: 0.0 },
            TransformSpec::InverseSqrt { k: 0.0 },
            TransformSpec::Power { lambda: -1.5, k: 0.0 },
            TransformSpec::Sqrt { k: 0.0 },
            TransformSpec::NaturalLog { k: 0.0 },
            TransformSpec::Logit { lower: 0.0, upper: 50.0 },
        ] {
            let mut cfg =
                AnalysisConfig::new(0, generate_terms_for_order(&table.factors, ModelOrder::Linear));
            cfg.transform = spec;
            let model = FittedResponseModel::fit(&table, &cfg).unwrap();
            let pp = model.point_prediction(&center, 2, 0.05, 0.99).unwrap();
            assert!(
                pp.ci_low < pp.predicted_median && pp.predicted_median < pp.ci_high,
                "spec {:?}: CI [{}, {}] around {}",
                spec,
                pp.ci_low,
                pp.ci_high,
                pp.predicted_median
            );
            assert!(
                pp.pi_low < pp.ci_low && pp.ci_high < pp.pi_high,
                "spec {:?}: PI [{}, {}] vs CI [{}, {}]",
                spec,
                pp.pi_low,
                pp.pi_high,
                pp.ci_low,
                pp.ci_high
            );
            if matches!(spec, TransformSpec::NaturalLog { .. } | TransformSpec::Sqrt { .. }) {
                assert!(pp.predicted_mean > pp.predicted_median);
            }
        }
    }

    #[test]
    fn model_graphs_numeric_and_categoric_lsd() {
        let table = montgomery_ccd_table();
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let model = FittedResponseModel::fit(&table, &AnalysisConfig::new(0, terms)).unwrap();
        let held = model.default_held_values();

        // One-factor numeric
        let g1 = model.one_factor_curve(0, &held, 21, 0.05).unwrap();
        assert!(!g1.is_categoric);
        assert_eq!(g1.numeric_points.len(), 21);
        assert_eq!(g1.design_points.len(), 7);

        // Interaction numeric x numeric
        let g2 = model.interaction_graph(0, 1, &held, 11, 0.05).unwrap();
        assert_eq!(g2.series.len(), 2);
        assert_eq!(g2.x_numeric.len(), 11);

        // Perturbation at off-center reference point
        let off_ref = vec![FactorValue::Numeric(88.0), FactorValue::Numeric(175.0)];
        let g3 = model.perturbation_graph(&off_ref, 11).unwrap();
        assert_eq!(g3.curves.len(), 2);
        // Curve for factor A has coded = +0.6 at index 8 (step = 0.2 -> -1 + 8*0.2 = 0.6)
        assert!((g3.curves[0].deviations[8]).abs() < 1e-12);
        assert!((g3.curves[0].predicted[8] - g3.ref_predicted).abs() < 1e-10);
        // Curve for factor B has coded = 0.0 at index 5
        assert!((g3.curves[1].deviations[5]).abs() < 1e-12);
        assert!((g3.curves[1].predicted[5] - g3.ref_predicted).abs() < 1e-10);

        // Surface grid
        let sg = model.surface_grid(0, 1, &held, 15, 17).unwrap();
        assert_eq!(sg.z_grid.len(), 17);
        assert_eq!(sg.z_grid[0].len(), 15);
        assert_eq!(sg.design_points.len(), 13);
        assert!((sg.get(7, 8) - sg.z_grid[8][7]).abs() < 1e-15);

        // One-way categoric ANOVA LSD exact formula check (4 levels x 5 reps = 20 runs)
        let f_cat = FactorDef::categoric(
            "A",
            "RF Power",
            "W",
            vec!["160".into(), "180".into(), "200".into(), "220".into()],
        );
        let levels_data = [
            ("160", [575.0, 542.0, 530.0, 539.0, 570.0]),
            ("180", [565.0, 593.0, 590.0, 579.0, 610.0]),
            ("200", [600.0, 651.0, 610.0, 637.0, 629.0]),
            ("220", [725.0, 700.0, 715.0, 685.0, 710.0]),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        for (lvl, ys) in levels_data {
            for y in ys {
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Categoric(lvl.into())],
                    responses: vec![Some(y)],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
        }
        let cat_table = DesignTable {
            name: "Etch Rate".into(),
            kind: DesignKind::GeneralFactorial,
            factors: vec![f_cat],
            responses: vec![ResponseDef::new("R1", "Etch Rate", "A/min")],
            rows,
            notes: String::new(),
        };
        let cat_model = FittedResponseModel::fit(
            &cat_table,
            &AnalysisConfig::new(0, generate_terms_for_order(&cat_table.factors, ModelOrder::Linear)),
        )
        .unwrap();
        let gc = cat_model
            .one_factor_curve(0, &cat_model.default_held_values(), 10, 0.05)
            .unwrap();
        assert!(gc.is_categoric);
        assert_eq!(gc.categoric_points.len(), 4);
        assert_eq!(gc.design_points.len(), 20);
        // Exact LSD half-width check: 0.5 * t(0.975, 16) * std_dev * sqrt(2 / 5)
        let expected_lsd_half =
            0.5 * stats::t_inv(0.975, 16.0) * cat_model.std_dev() * (2.0_f64 / 5.0).sqrt();
        assert!((gc.lsd_half_width.unwrap() - expected_lsd_half).abs() < 1e-10);
    }

    #[test]
    fn cube_plot_and_input_validation() {
        let factors = vec![
            FactorDef::numeric("A", "A", "", -1.0, 1.0),
            FactorDef::numeric("B", "B", "", -1.0, 1.0),
            FactorDef::numeric("C", "C", "", -1.0, 1.0),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        for &a in &[-1.0, 1.0] {
            for &b in &[-1.0, 1.0] {
                for &c in &[-1.0, 1.0] {
                    let y = 10.0 + 2.0 * a - 3.0 * b + 4.0 * c + 1.5 * a * b;
                    rows.push(RunRow {
                        std_order: ord,
                        run_order: ord,
                        block: 1,
                        point_type: PointType::Factorial,
                        factors: vec![
                            FactorValue::Numeric(a),
                            FactorValue::Numeric(b),
                            FactorValue::Numeric(c),
                        ],
                        responses: vec![Some(y)],
                        ignored: false,
                        note: String::new(),
                    });
                    ord += 1;
                }
            }
        }
        let table = DesignTable {
            name: "2^3".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows,
            notes: String::new(),
        };
        let model = FittedResponseModel::fit(
            &table,
            &AnalysisConfig::new(0, generate_terms_for_order(&table.factors, ModelOrder::TwoFI)),
        )
        .unwrap();
        let held = model.default_held_values();
        let cube = model.cube_plot([0, 1, 2], &held).unwrap();
        assert_eq!(cube.corners.len(), 8);
        for corner in &cube.corners {
            let [sx, sy, sz] = corner.coded;
            let expected = 10.0
                + 2.0 * (sx as f64)
                - 3.0 * (sy as f64)
                + 4.0 * (sz as f64)
                + 1.5 * (sx as f64) * (sy as f64);
            assert!((corner.predicted - expected).abs() < 1e-10);
        }

        // Validation errors
        assert!(model.point_prediction(&held, 0, 0.05, 0.99).is_err());
        assert!(model.point_prediction(&held, 1, 1.5, 0.99).is_err());
        assert!(model.point_prediction(&held, 1, 0.05, 0.0).is_err());
        assert!(model.evaluate_confirmation(&held, &[], 0.05).is_err());
        assert!(model.interaction_graph(0, 0, &held, 10, 0.05).is_err());
        assert!(model.cube_plot([0, 1, 1], &held).is_err());
        assert!(model.surface_grid(0, 0, &held, 10, 10).is_err());
    }

    #[test]
    fn test_zero_alloc_graphs_match_pointwise_predictions() {
        // Mixed numeric + 3-level categoric design with NaturalLog transform & blocks
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::numeric("B", "Pressure", "bar", 1.0, 5.0),
            FactorDef::categoric("C", "Catalyst", "", vec!["C1".into(), "C2".into(), "C3".into()]),
        ];
        let mut rows = Vec::new();
        let mut ord = 1usize;
        for (ci, cat) in ["C1", "C2", "C3"].iter().enumerate() {
            for &a in &[100.0, 150.0, 200.0] {
                for &b in &[1.0, 3.0, 5.0] {
                    let ca = (a - 150.0) / 50.0;
                    let cb = (b - 3.0) / 2.0;
                    let blk = if ord % 2 == 0 { 1 } else { 2 };
                    let cat_eff = match ci {
                        0 => 0.15,
                        1 => -0.10,
                        _ => -0.05,
                    };
                    let log_y = 3.5 + 0.25 * ca - 0.18 * cb + 0.09 * ca * cb - 0.07 * ca * ca
                        + cat_eff
                        + 0.04 * ca * cat_eff
                        + if blk == 1 { 0.03 } else { -0.03 }
                        + 0.01 * ((ord as f64) * 1.37).sin();
                    rows.push(RunRow {
                        std_order: ord,
                        run_order: ord,
                        block: blk,
                        point_type: if ca == 0.0 && cb == 0.0 {
                            PointType::Center
                        } else {
                            PointType::Factorial
                        },
                        factors: vec![
                            FactorValue::Numeric(a),
                            FactorValue::Numeric(b),
                            FactorValue::Categoric((*cat).into()),
                        ],
                        responses: vec![Some(log_y.exp())],
                        ignored: false,
                        note: String::new(),
                    });
                    ord += 1;
                }
            }
        }
        let table = DesignTable {
            name: "MixedLogBlocked".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Rate", "1/s")],
            rows,
            notes: String::new(),
        };
        let mut cfg = AnalysisConfig::new(
            0,
            generate_terms_for_order(&table.factors, ModelOrder::Quadratic),
        );
        cfg.transform = TransformSpec::NaturalLog { k: 0.0 };
        cfg.include_blocks = true;
        let model = FittedResponseModel::fit(&table, &cfg).unwrap();
        let held = vec![
            FactorValue::Numeric(165.0),
            FactorValue::Numeric(2.4),
            FactorValue::Categoric("C2".into()),
        ];

        // 1. Surface Grid parity vs pointwise predict_raw
        let sg = model.surface_grid(0, 1, &held, 9, 7).unwrap();
        for (iy, &y) in sg.y_values.iter().enumerate() {
            for (ix, &x) in sg.x_values.iter().enumerate() {
                let pt = vec![
                    FactorValue::Numeric(x),
                    FactorValue::Numeric(y),
                    held[2].clone(),
                ];
                let expected = model.predict_raw(&pt).unwrap();
                assert!(
                    (sg.z_grid[iy][ix] - expected).abs() < 1e-12,
                    "surface_grid mismatch at ({}, {})",
                    ix,
                    iy
                );
            }
        }

        // 2. One-Factor numeric & categoric parity vs point_prediction
        let g1_num = model.one_factor_curve(0, &held, 11, 0.05).unwrap();
        for pt_out in &g1_num.numeric_points {
            let pt = vec![
                FactorValue::Numeric(pt_out.x_actual),
                held[1].clone(),
                held[2].clone(),
            ];
            let pp = model.point_prediction(&pt, 1, 0.05, 0.99).unwrap();
            assert!((pt_out.predicted - pp.predicted_median).abs() < 1e-12);
            assert!((pt_out.ci_low - pp.ci_low).abs() < 1e-12);
            assert!((pt_out.ci_high - pp.ci_high).abs() < 1e-12);
        }
        let g1_cat = model.one_factor_curve(2, &held, 11, 0.05).unwrap();
        for pt_out in &g1_cat.categoric_points {
            let pt = vec![
                held[0].clone(),
                held[1].clone(),
                FactorValue::Categoric(pt_out.level.clone()),
            ];
            let pp = model.point_prediction(&pt, 1, 0.05, 0.99).unwrap();
            assert!((pt_out.predicted - pp.predicted_median).abs() < 1e-12);
            assert!((pt_out.ci_low - pp.ci_low).abs() < 1e-12);
            assert!((pt_out.ci_high - pp.ci_high).abs() < 1e-12);
        }

        // 3. Interaction graph (numeric x categoric) parity vs point_prediction
        let ig = model.interaction_graph(0, 2, &held, 7, 0.05).unwrap();
        for ser in &ig.series {
            for (xi, &x) in ig.x_numeric.iter().enumerate() {
                let pt = vec![
                    FactorValue::Numeric(x),
                    held[1].clone(),
                    ser.trace_value.clone(),
                ];
                let pp = model.point_prediction(&pt, 1, 0.05, 0.99).unwrap();
                assert!((ser.predicted[xi] - pp.predicted_median).abs() < 1e-12);
                assert!((ser.ci_low[xi] - pp.ci_low).abs() < 1e-12);
                assert!((ser.ci_high[xi] - pp.ci_high).abs() < 1e-12);
            }
        }

        // 4. Perturbation graph parity vs predict_raw
        let pg = model.perturbation_graph(&held, 9).unwrap();
        assert!((pg.ref_predicted - model.predict_raw(&held).unwrap()).abs() < 1e-12);
        for curve in &pg.curves {
            for (i, &actual) in curve.actual_values.iter().enumerate() {
                let mut pt = held.clone();
                pt[curve.factor_index] = FactorValue::Numeric(actual);
                let expected = model.predict_raw(&pt).unwrap();
                assert!((curve.predicted[i] - expected).abs() < 1e-12);
            }
        }
    }
}


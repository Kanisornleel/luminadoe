use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::PI;

use crate::coding::{
    build_design_matrix, encode_factor_value, enforce_hierarchy, format_equation,
    generate_terms_for_order, group_replicates, uncode_numeric_polynomial, validate_term,
    ColumnGroup, EncodedDesign,
};
use crate::error::{DoeError, DoeResult};
use crate::math::linalg::{
    detect_column_aliases, fit_ols, fit_ols_ss_only_cols, independent_subset_columns, mean,
    Matrix, OlsSolution,
};
use crate::math::stats::{
    chi2_sf, f_sf, ln_gamma, norm_cdf, norm_inv, norm_pdf, studentized_range_inv,
    studentized_range_sf, t_inv, t_two_tailed_p,
};
use crate::transform::{transform_lhs_label, transform_vector};
use crate::types::{
    AnalysisConfig, DesignTable, FactorDef, FactorType, FactorValue, ModelOrder, ModelTerm,
    PointType, RunRow, SelectionCriterion, SelectionMethod, SumOfSquaresType, TransformSpec,
};

const ALIAS_TOL: f64 = 1e-10;
const EPS_ZERO: f64 = 1e-30;
const MAX_ACTUAL_EQUATIONS: usize = 256;

// ============================================================================
// Core ANOVA Data Types
// ============================================================================

/// A single row in the Design-Expert ANOVA table.
#[derive(Debug, Clone, PartialEq)]
pub struct AnovaRow {
    pub source: String,
    pub term_index: Option<usize>,
    pub ss: f64,
    pub df: usize,
    pub ms: f64,
    pub f_value: Option<f64>,
    pub p_value: Option<f64>,
    pub significant: bool,
    pub is_aliased: bool,
}

/// Model Fit Statistics matching Design-Expert conventions.
#[derive(Debug, Clone, PartialEq)]
pub struct FitStatistics {
    pub std_dev: f64,
    pub mean: f64,
    pub cv_percent: f64,
    pub r_squared: f64,
    pub adj_r_squared: f64,
    pub pred_r_squared: f64,
    pub press: f64,
    pub adeq_precision: f64,
    pub log_likelihood: f64,
    pub aic: f64,
    pub aicc: f64,
    pub bic: f64,
}

/// A single row in the Coefficients in Terms of Coded Factors table.
#[derive(Debug, Clone, PartialEq)]
pub struct CoefficientRow {
    pub label: String,
    pub group: ColumnGroup,
    pub term_index: Option<usize>,
    pub estimate: f64,
    pub df: usize,
    pub std_error: f64,
    pub t_value: f64,
    pub p_value: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub vif: Option<f64>,
    pub is_aliased: bool,
}

/// Final equation in terms of Actual Factors (one per categoric level combination).
#[derive(Debug, Clone, PartialEq)]
pub struct ActualEquation {
    /// Human-readable condition for categoric factors (empty when all factors are numeric).
    pub categoric_condition: String,
    /// Specific `(factor_index, level_name)` assignments for this equation.
    pub categoric_levels: Vec<(usize, String)>,
    pub intercept: f64,
    /// `(actual_term_label, coefficient)` pairs.
    pub terms: Vec<(String, f64)>,
    pub equation: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertSeverity {
    Info,
    Good,
    Warning,
    Critical,
}

/// Bilingual (EN / TH) Design-Expert-style smart interpretation alert.
#[derive(Debug, Clone, PartialEq)]
pub struct InterpretationAlert {
    pub severity: AlertSeverity,
    pub code: String,
    pub message_en: String,
    pub message_th: String,
}

/// Complete ANOVA report returned by `analyze_anova`.
#[derive(Debug, Clone, PartialEq)]
pub struct AnovaReport {
    pub response_name: String,
    pub response_units: String,
    pub transform: TransformSpec,
    pub ss_type: SumOfSquaresType,
    pub alpha: f64,
    pub n_obs: usize,
    pub block_row: Option<AnovaRow>,
    pub model_row: AnovaRow,
    pub term_rows: Vec<AnovaRow>,
    pub curvature_row: Option<AnovaRow>,
    pub residual_row: AnovaRow,
    pub lack_of_fit_row: Option<AnovaRow>,
    pub pure_error_row: Option<AnovaRow>,
    pub total_row: AnovaRow,
    pub fit_stats: FitStatistics,
    pub coefficients: Vec<CoefficientRow>,
    pub coded_equation: String,
    pub actual_equations: Vec<ActualEquation>,
    pub aliased_terms: Vec<String>,
    pub alias_relations: Vec<String>,
    pub alerts: Vec<InterpretationAlert>,
}

// ============================================================================
// Fit Summary Data Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitSummaryStatus {
    Suggested,
    Aliased,
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SequentialOrderRow {
    pub order: ModelOrder,
    pub source: String,
    pub ss: f64,
    pub df: usize,
    pub ms: f64,
    pub f_value: Option<f64>,
    pub p_value: Option<f64>,
    pub status: FitSummaryStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LackOfFitOrderRow {
    pub order: ModelOrder,
    pub ss: f64,
    pub df: usize,
    pub ms: f64,
    pub f_value: Option<f64>,
    pub p_value: Option<f64>,
    pub status: FitSummaryStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelSummaryOrderRow {
    pub order: ModelOrder,
    pub std_dev: f64,
    pub r_squared: f64,
    pub adj_r_squared: f64,
    pub pred_r_squared: f64,
    pub press: f64,
    pub status: FitSummaryStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FitSummary {
    pub response_name: String,
    pub transform: TransformSpec,
    pub block_ss: Option<f64>,
    pub block_df: usize,
    pub pure_error_ss: f64,
    pub pure_error_df: usize,
    pub pure_error_ms: f64,
    pub sequential_ss: Vec<SequentialOrderRow>,
    pub lack_of_fit: Vec<LackOfFitOrderRow>,
    pub model_summary: Vec<ModelSummaryOrderRow>,
    pub suggested_order: ModelOrder,
}

// ============================================================================
// 2-Level Factorial Effects, Half-Normal & Pareto Data Types
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct FactorialEffectRow {
    pub term: ModelTerm,
    pub label: String,
    pub effect: f64,
    pub abs_effect: f64,
    /// Standardized effect height for Pareto chart (`|effect| / SE` or `|effect| / PSE`).
    pub std_effect: f64,
    pub ss: f64,
    pub percent_contribution: f64,
    /// Half-normal probability percentage `(0, 100)`.
    pub half_normal_prob: f64,
    /// Half-normal quantile `norm_inv(0.5 + 0.5 * (i - 0.5) / m)`.
    pub half_normal_z: f64,
    /// Full normal probability percentage `(0, 100)`.
    pub normal_prob: f64,
    /// Full normal quantile `norm_inv((i - 0.5) / m)`.
    pub normal_z: f64,
    pub is_positive: bool,
    pub exceeds_t_limit: bool,
    pub exceeds_bonferroni: bool,
    pub is_aliased: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FactorialEffectsReport {
    pub response_name: String,
    pub transform: TransformSpec,
    pub alpha: f64,
    pub n_obs: usize,
    pub effects: Vec<FactorialEffectRow>,
    /// Lenth's Pseudo Standard Error.
    pub pse: f64,
    /// Lenth's Margin of Error (`t_{1-alpha/2, m/3} * PSE`).
    pub me: f64,
    /// Lenth's Simultaneous Margin of Error (`t_{gamma, m/3} * PSE`).
    pub sme: f64,
    /// Pareto chart t-value threshold.
    pub t_limit: f64,
    /// Pareto chart Bonferroni-corrected t-value threshold.
    pub bonferroni_limit: f64,
    /// Error degrees of freedom used for Pareto limits (`df_res` if available, else `m / 3`).
    pub error_df: f64,
    /// True when Pareto limits use Lenth's PSE (saturated / unreplicated design).
    pub using_lenth: bool,
    pub aliased_terms: Vec<String>,
}

// ============================================================================
// Automatic Model Reduction Data Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReductionAction {
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReductionStep {
    pub step: usize,
    pub action: ReductionAction,
    pub terms_affected: Vec<String>,
    pub criterion_value: f64,
    pub r_squared: f64,
    pub adj_r_squared: f64,
    pub aicc: f64,
    pub bic: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelReductionResult {
    pub method: SelectionMethod,
    pub criterion: SelectionCriterion,
    pub maintain_hierarchy: bool,
    pub selected_terms: Vec<ModelTerm>,
    pub steps: Vec<ReductionStep>,
    pub report: AnovaReport,
}

// ============================================================================
// Post-Hoc Multiple Comparisons Data Types
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostHocMethod {
    TukeyHsd,
    FisherLsd,
    Bonferroni,
    Dunnett,
    GamesHowell,
}

/// Homogeneity of variance diagnostics (Brown-Forsythe median-centered Levene's test & Bartlett's test).
#[derive(Debug, Clone, PartialEq)]
pub struct VarianceHomogeneityReport {
    pub num_groups: usize,
    pub levene_bf_f: f64,
    pub levene_bf_df1: f64,
    pub levene_bf_df2: f64,
    pub levene_bf_p: f64,
    pub bartlett_chi2: f64,
    pub bartlett_df: f64,
    pub bartlett_p: f64,
    pub equal_variances_assumed: bool,
    pub message_en: String,
    pub message_th: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostHocLevelSummary {
    pub level: String,
    pub n: usize,
    pub ls_mean: f64,
    pub observed_mean: f64,
    pub std_error: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub grouping_letters: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostHocPairRow {
    pub level_a: String,
    pub level_b: String,
    pub diff: f64,
    pub std_error: f64,
    pub t_stat: f64,
    pub q_stat: Option<f64>,
    pub critical_diff: f64,
    pub p_value: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub significant: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PostHocReport {
    pub factor_index: usize,
    pub factor_name: String,
    pub response_name: String,
    pub method: PostHocMethod,
    pub alpha: f64,
    pub df_res: usize,
    pub ms_res: f64,
    pub critical_value: f64,
    pub levels: Vec<PostHocLevelSummary>,
    pub pairs: Vec<PostHocPairRow>,
    pub variance_test: Option<VarianceHomogeneityReport>,
    pub control_level: Option<String>,
}

// ============================================================================
// Internal Statistical & Linear Algebra Helpers
// ============================================================================

fn compute_f_and_p(
    ms_num: f64,
    df_num: usize,
    ms_den: f64,
    df_den: usize,
) -> (Option<f64>, Option<f64>) {
    if df_num == 0 || df_den == 0 || !ms_num.is_finite() || !ms_den.is_finite() {
        return (None, None);
    }
    if ms_den <= EPS_ZERO {
        if ms_num > 1e-24 {
            return (Some(f64::INFINITY), Some(0.0));
        }
        return (None, None);
    }
    let f = (ms_num / ms_den).max(0.0);
    let p = f_sf(f, df_num as f64, df_den as f64);
    (Some(f), Some(p))
}

fn format_alias_relation(enc: &EncodedDesign, col_idx: usize, combo: &[(usize, f64)]) -> String {
    let lhs = &enc.columns[col_idx].label;
    if combo.is_empty() {
        return format!("{} = 0", lhs);
    }
    let mut rhs = String::new();
    for (k, &(indep_idx, coeff)) in combo.iter().enumerate() {
        let lbl = &enc.columns[indep_idx].label;
        if k == 0 {
            if coeff < 0.0 {
                rhs.push_str(&format!("-{:.2} * {}", coeff.abs(), lbl));
            } else {
                rhs.push_str(&format!("{:.2} * {}", coeff, lbl));
            }
        } else if coeff < 0.0 {
            rhs.push_str(&format!(" - {:.2} * {}", coeff.abs(), lbl));
        } else {
            rhs.push_str(&format!(" + {:.2} * {}", coeff, lbl));
        }
    }
    format!("{} = {}", lhs, rhs)
}

fn compute_pure_error(active_rows: &[&RunRow], y: &[f64], include_blocks: bool) -> (f64, usize) {
    let groups = group_replicates(active_rows, include_blocks);
    let mut ss_pe = 0.0;
    let mut df_pe = 0usize;
    for g in groups {
        if g.len() > 1 {
            let m = g.iter().map(|&idx| y[idx]).sum::<f64>() / g.len() as f64;
            for &idx in &g {
                let d = y[idx] - m;
                ss_pe += d * d;
            }
            df_pe += g.len() - 1;
        }
    }
    (ss_pe, df_pe)
}

/// Compute `(r_squared, adj_r_squared, log_likelihood, aic, aicc, bic)` from summary SS/df/rank.
fn compute_r2_and_ic(
    n: usize,
    rank: usize,
    ss_model: f64,
    df_model: usize,
    ss_res: f64,
    df_res: usize,
    ms_res: f64,
) -> (f64, f64, f64, f64, f64, f64) {
    let nf = n as f64;
    // Design-Expert convention: exclude Block SS and Curvature SS from R^2 denominator.
    let ss_denom = ss_model + ss_res;
    let df_denom = df_model + df_res;

    let r_squared = if df_model == 0 {
        0.0
    } else if ss_denom > EPS_ZERO {
        (ss_model / ss_denom).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let adj_r_squared = if df_model == 0 {
        0.0
    } else if df_res == 0 || df_denom == 0 || ss_denom <= EPS_ZERO {
        f64::NAN
    } else {
        let ms_tot_adj = ss_denom / df_denom as f64;
        if ms_tot_adj > EPS_ZERO {
            1.0 - ms_res / ms_tot_adj
        } else {
            f64::NAN
        }
    };

    // Gaussian log-likelihood, AIC, AICc, BIC.
    // Total estimated parameters k = rank (regression params incl. intercept) + 1 (sigma^2).
    let k_param = (rank + 1) as f64;
    let sigma2_mle = (ss_res / nf).max(1e-28);
    let log_likelihood = -0.5 * nf * ((2.0 * PI).ln() + sigma2_mle.ln() + 1.0);
    let aic = -2.0 * log_likelihood + 2.0 * k_param;
    let aicc = if nf - k_param - 1.0 > 0.0 {
        aic + (2.0 * k_param * (k_param + 1.0)) / (nf - k_param - 1.0)
    } else {
        f64::NAN
    };
    let bic = -2.0 * log_likelihood + k_param * nf.ln();

    (r_squared, adj_r_squared, log_likelihood, aic, aicc, bic)
}

fn compute_fit_statistics(
    y: &[f64],
    sol_full: &OlsSolution,
    ss_model: f64,
    df_model: usize,
) -> FitStatistics {
    let n = y.len();
    let nf = n as f64;
    let y_mean = mean(y);
    let ss_res = sol_full.ss_res;
    let df_res = sol_full.df_res;
    let ms_res = sol_full.ms_res;

    let std_dev = if ms_res.is_finite() && ms_res >= 0.0 {
        ms_res.sqrt()
    } else {
        f64::NAN
    };
    let cv_percent = if std_dev.is_finite() && y_mean.abs() > 1e-15 {
        100.0 * std_dev / y_mean.abs()
    } else {
        f64::NAN
    };

    let ss_denom = ss_model + ss_res;
    let (r_squared, adj_r_squared, log_likelihood, aic, aicc, bic) =
        compute_r2_and_ic(n, sol_full.rank, ss_model, df_model, ss_res, df_res, ms_res);

    // PRESS and Predicted R^2 (undefined if any leverage h_ii >= 1 - 1e-9).
    let mut has_unit_leverage = false;
    let mut press_sum = 0.0;
    for i in 0..n {
        let one_minus_h = 1.0 - sol_full.leverage[i];
        if one_minus_h < 1e-9 {
            has_unit_leverage = true;
            break;
        }
        let press_res = sol_full.residuals[i] / one_minus_h;
        press_sum += press_res * press_res;
    }
    let (press, pred_r_squared) = if has_unit_leverage {
        (f64::NAN, f64::NAN)
    } else {
        let pr2 = if ss_denom > EPS_ZERO {
            1.0 - press_sum / ss_denom
        } else {
            f64::NAN
        };
        (press_sum, pr2)
    };

    // Adeq Precision: (max(y_hat) - min(y_hat)) / sqrt(p_eff * ms_res / n)
    let y_hat_min = sol_full
        .fitted
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    let y_hat_max = sol_full
        .fitted
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let signal_range = (y_hat_max - y_hat_min).max(0.0);
    let p_eff = sol_full.rank.max(1) as f64;
    let adeq_precision = if df_res == 0 || !ms_res.is_finite() {
        f64::NAN
    } else if ms_res <= EPS_ZERO {
        if signal_range > 1e-15 {
            f64::INFINITY
        } else {
            0.0
        }
    } else {
        let avg_pred_se = (p_eff * ms_res / nf).sqrt();
        if avg_pred_se > 0.0 {
            signal_range / avg_pred_se
        } else {
            f64::NAN
        }
    };

    FitStatistics {
        std_dev,
        mean: y_mean,
        cv_percent,
        r_squared,
        adj_r_squared,
        pred_r_squared,
        press,
        adeq_precision,
        log_likelihood,
        aic,
        aicc,
        bic,
    }
}

fn compute_column_vifs(
    x_active: &Matrix,
    enc: &EncodedDesign,
    indep_cols: &[usize],
    sol_full: &OlsSolution,
) -> Vec<Option<f64>> {
    let p_act = indep_cols.len();
    let full_rank = sol_full.rank == p_act;
    let mut vifs = vec![None; p_act];
    for (pos, &orig_col) in indep_cols.iter().enumerate() {
        if enc.columns[orig_col].group == ColumnGroup::Intercept {
            continue;
        }
        let col_vec = x_active.col(pos);
        let col_mean = mean(&col_vec);
        let ss_tot: f64 = col_vec.iter().map(|&v| (v - col_mean).powi(2)).sum();
        if ss_tot <= 1e-20 {
            vifs[pos] = None;
            continue;
        }
        if p_act <= 1 {
            vifs[pos] = Some(1.0);
            continue;
        }
        let ss_res_opt = if full_rank {
            let xtx_jj = sol_full.xtx_pinv.get(pos, pos);
            if xtx_jj > EPS_ZERO && xtx_jj.is_finite() {
                // Exact block-inverse identity: ((X^T X)^-1)_{jj} = 1 / SS_res(x_j ~ X_{-j})
                Some(1.0 / xtx_jj)
            } else {
                None
            }
        } else {
            None
        };
        let ss_res = match ss_res_opt {
            Some(v) => Ok(v),
            None => {
                let other_pos: Vec<usize> = (0..p_act).filter(|&k| k != pos).collect();
                fit_ols_ss_only_cols(x_active, &other_pos, &col_vec).map(|(ss, _)| ss)
            }
        };
        match ss_res {
            Ok(ss) => {
                let r2 = (1.0 - ss / ss_tot).clamp(0.0, 1.0);
                let one_minus_r2 = 1.0 - r2;
                if one_minus_r2 < 1e-12 {
                    vifs[pos] = Some(f64::INFINITY);
                } else {
                    vifs[pos] = Some(1.0 / one_minus_r2);
                }
            }
            Err(_) => {
                vifs[pos] = None;
            }
        }
    }
    vifs
}

fn actual_term_label(term: &ModelTerm, factors: &[FactorDef]) -> String {
    if term.powers.is_empty() {
        return "Intercept".to_string();
    }
    let parts: Vec<String> = term
        .powers
        .iter()
        .map(|&(idx, exp)| {
            let name = factors
                .get(idx)
                .map(|f| {
                    if f.name.trim().is_empty() {
                        f.id.as_str()
                    } else {
                        f.name.as_str()
                    }
                })
                .unwrap_or("?");
            match exp {
                1 => name.to_string(),
                2 => format!("{}²", name),
                3 => format!("{}³", name),
                _ => format!("{}^{}", name, exp),
            }
        })
        .collect();
    parts.join(" * ")
}

fn build_equations(
    table: &DesignTable,
    config: &AnalysisConfig,
    enc: &EncodedDesign,
    indep_cols: &[usize],
    sol_full: &OlsSolution,
) -> (String, Vec<ActualEquation>) {
    let lhs = transform_lhs_label(&table.responses[config.response_index].name, config.transform);

    // Map original column index -> active beta value
    let mut beta_by_col: BTreeMap<usize, f64> = BTreeMap::new();
    for (pos, &orig_col) in indep_cols.iter().enumerate() {
        beta_by_col.insert(orig_col, sol_full.beta[pos]);
    }
    let coded_intercept = beta_by_col.get(&0).copied().unwrap_or(0.0);

    // 1. Coded equation (Intercept + non-aliased ModelTerm columns)
    let mut coded_pairs: Vec<(String, f64)> = Vec::new();
    for col in &enc.columns {
        if matches!(col.group, ColumnGroup::Term(_)) {
            if let Some(&b) = beta_by_col.get(&col.col_index) {
                coded_pairs.push((col.label.clone(), b));
            }
        }
    }
    let coded_equation = format_equation(&lhs, coded_intercept, &coded_pairs, 4);

    // 2. Actual equations (one per categoric level combination)
    let cat_factors: Vec<(usize, &[String])> = table
        .factors
        .iter()
        .enumerate()
        .filter_map(|(i, f)| match &f.kind {
            FactorType::Categoric { levels } if !levels.is_empty() => Some((i, levels.as_slice())),
            _ => None,
        })
        .collect();

    // Generate Cartesian product of categoric levels (capped at MAX_ACTUAL_EQUATIONS)
    let mut combos: Vec<Vec<(usize, String)>> = vec![Vec::new()];
    for &(fidx, levels) in &cat_factors {
        let mut next = Vec::new();
        'outer: for base in &combos {
            for lv in levels {
                let mut c = base.clone();
                c.push((fidx, lv.clone()));
                next.push(c);
                if next.len() >= MAX_ACTUAL_EQUATIONS {
                    break 'outer;
                }
            }
        }
        combos = next;
    }

    let mut actual_equations = Vec::with_capacity(combos.len());
    for combo in combos {
        let mut cat_encoded: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
        let mut cond_parts = Vec::with_capacity(combo.len());
        for &(fidx, ref lv) in &combo {
            let f = &table.factors[fidx];
            if let Ok(vec) = encode_factor_value(f, &FactorValue::Categoric(lv.clone())) {
                cat_encoded.insert(fidx, vec);
            }
            let fname = if f.name.trim().is_empty() {
                f.id.as_str()
            } else {
                f.name.as_str()
            };
            cond_parts.push(format!("{} = {}", fname, lv));
        }

        let mut eff_intercept = coded_intercept;
        let mut numeric_coded_terms: Vec<(ModelTerm, f64)> = Vec::new();

        for col in &enc.columns {
            let ti = match col.group {
                ColumnGroup::Term(ti) => ti,
                _ => continue,
            };
            let b = match beta_by_col.get(&col.col_index) {
                Some(&v) => v,
                None => continue,
            };
            let mut cat_mult = 1.0_f64;
            for &(fidx, ci) in &col.contrast_indices {
                if let Some(ev) = cat_encoded.get(&fidx) {
                    cat_mult *= ev.get(ci).copied().unwrap_or(0.0);
                } else {
                    cat_mult = 0.0;
                }
            }
            let contrib = b * cat_mult;
            if contrib.abs() < 1e-15 {
                continue;
            }
            let num_powers: Vec<(usize, u8)> = config.terms[ti]
                .powers
                .iter()
                .copied()
                .filter(|&(fidx, _)| table.factors[fidx].is_numeric())
                .collect();
            if num_powers.is_empty() {
                eff_intercept += contrib;
            } else {
                numeric_coded_terms.push((ModelTerm::new(num_powers), contrib));
            }
        }

        let (actual_intercept, actual_map) =
            uncode_numeric_polynomial(&table.factors, eff_intercept, &numeric_coded_terms);

        let mut sorted_terms: Vec<(ModelTerm, f64)> = actual_map.into_iter().collect();
        sorted_terms.sort_by(|(a, _), (b, _)| {
            a.total_degree()
                .cmp(&b.total_degree())
                .then_with(|| a.powers.cmp(&b.powers))
        });

        let formatted_pairs: Vec<(String, f64)> = sorted_terms
            .iter()
            .map(|(t, c)| (actual_term_label(t, &table.factors), *c))
            .collect();
        let eq_str = format_equation(&lhs, actual_intercept, &formatted_pairs, 6);

        actual_equations.push(ActualEquation {
            categoric_condition: cond_parts.join(", "),
            categoric_levels: combo,
            intercept: actual_intercept,
            terms: formatted_pairs,
            equation: eq_str,
        });
    }

    (coded_equation, actual_equations)
}

#[allow(clippy::too_many_arguments)]
fn build_interpretation_alerts(
    alpha: f64,
    model_row: &AnovaRow,
    curvature_row: Option<&AnovaRow>,
    residual_row: &AnovaRow,
    lack_of_fit_row: Option<&AnovaRow>,
    fit_stats: &FitStatistics,
    coefficients: &[CoefficientRow],
    aliased_terms: &[String],
) -> Vec<InterpretationAlert> {
    let mut alerts = Vec::new();

    // Saturated model check
    if residual_row.df == 0 {
        alerts.push(InterpretationAlert {
            severity: AlertSeverity::Critical,
            code: "SATURATED_MODEL".into(),
            message_en: "Model is saturated (0 residual degrees of freedom); F-tests and p-values cannot be computed. Use a Half-Normal / Pareto plot or reduce the model.".into(),
            message_th: "แบบจำลองอิ่มตัว (Residual df = 0) ไม่สามารถคำนวณค่า F และ p-value ได้ ควรใช้กราฟ Half-Normal / Pareto หรือลดพจน์ในแบบจำลอง".into(),
        });
    }

    // 1. Model significance
    if let (Some(f_val), Some(p_val)) = (model_row.f_value, model_row.p_value) {
        if p_val < alpha {
            let pct = (p_val * 100.0).max(0.01);
            let f_str = if f_val.is_finite() {
                format!("{:.2}", f_val)
            } else {
                "∞".to_string()
            };
            alerts.push(InterpretationAlert {
                severity: AlertSeverity::Good,
                code: "MODEL_SIGNIFICANT".into(),
                message_en: format!(
                    "Model is statistically significant (F = {}, p = {:.4} < {:.2}). There is only a {:.2}% chance that an F-value this large could occur due to noise.",
                    f_str, p_val, alpha, pct
                ),
                message_th: format!(
                    "แบบจำลองมีนัยสำคัญทางสถิติ (F = {}, p = {:.4} < {:.2}) มีโอกาสเพียง {:.2}% ที่ค่า F สูงขนาดนี้จะเกิดจากความแปรปรวนแบบสุ่ม",
                    f_str, p_val, alpha, pct
                ),
            });
        } else {
            alerts.push(InterpretationAlert {
                severity: AlertSeverity::Warning,
                code: "MODEL_NOT_SIGNIFICANT".into(),
                message_en: format!(
                    "Model is NOT statistically significant (F = {:.2}, p = {:.4} >= {:.2}). Consider model reduction or a response transformation.",
                    f_val, p_val, alpha
                ),
                message_th: format!(
                    "แบบจำลองไม่มีนัยสำคัญทางสถิติ (F = {:.2}, p = {:.4} >= {:.2}) ควรพิจารณาลดพจน์ในแบบจำลอง (Model Reduction) หรือแปลงค่าผลตอบสนอง",
                    f_val, p_val, alpha
                ),
            });
        }
    }

    // 2. Lack of Fit
    if let Some(lof) = lack_of_fit_row {
        if let (Some(f_val), Some(p_val)) = (lof.f_value, lof.p_value) {
            if p_val < alpha {
                alerts.push(InterpretationAlert {
                    severity: AlertSeverity::Warning,
                    code: "LOF_SIGNIFICANT".into(),
                    message_en: format!(
                        "Lack of Fit is statistically significant (F = {:.2}, p = {:.4} < {:.2}). The model may not adequately fit the data; consider higher-order terms or a response transformation.",
                        f_val, p_val, alpha
                    ),
                    message_th: format!(
                        "ค่า Lack of Fit มีนัยสำคัญทางสถิติ (F = {:.2}, p = {:.4} < {:.2}) แสดงว่าแบบจำลองอาจยังไม่เหมาะสมกับข้อมูล ควรพิจารณาเพิ่มพจน์กำลังสูงขึ้นหรือแปลงค่าผลตอบสนอง",
                        f_val, p_val, alpha
                    ),
                });
            } else {
                alerts.push(InterpretationAlert {
                    severity: AlertSeverity::Good,
                    code: "LOF_NOT_SIGNIFICANT".into(),
                    message_en: format!(
                        "Lack of Fit is NOT significant (F = {:.2}, p = {:.4} >= {:.2}) relative to pure error. Non-significant lack of fit is good — the model fits well.",
                        f_val, p_val, alpha
                    ),
                    message_th: format!(
                        "ค่า Lack of Fit ไม่มีนัยสำคัญทางสถิติ (F = {:.2}, p = {:.4} >= {:.2}) เมื่อเทียบกับ Pure Error ซึ่งเป็นผลที่ดี แสดงว่าแบบจำลองเหมาะสมกับข้อมูล",
                        f_val, p_val, alpha
                    ),
                });
            }
        }
    }

    // 3. Negative Predicted R^2
    if fit_stats.pred_r_squared.is_finite() && fit_stats.pred_r_squared < 0.0 {
        alerts.push(InterpretationAlert {
            severity: AlertSeverity::Warning,
            code: "PRED_R2_NEGATIVE".into(),
            message_en: format!(
                "Negative Predicted R² ({:.4}) implies that the overall mean may be a better predictor of your response than the current model. Consider model reduction.",
                fit_stats.pred_r_squared
            ),
            message_th: format!(
                "ค่า Predicted R² ติดลบ ({:.4}) แสดงว่าค่าเฉลี่ยรวมอาจทำนายผลตอบสนองได้ดีกว่าแบบจำลองปัจจุบัน ควรพิจารณาลดพจน์ที่ไม่จำเป็นออก",
                fit_stats.pred_r_squared
            ),
        });
    }

    // 4. Adj R^2 - Pred R^2 > 0.20
    if fit_stats.adj_r_squared.is_finite()
        && fit_stats.pred_r_squared.is_finite()
        && (fit_stats.adj_r_squared - fit_stats.pred_r_squared) > 0.20
    {
        alerts.push(InterpretationAlert {
            severity: AlertSeverity::Warning,
            code: "R2_DISCREPANCY".into(),
            message_en: format!(
                "Predicted R² ({:.4}) is not as close to Adjusted R² ({:.4}) as normally expected (difference > 0.20). This may indicate a large block effect, outliers, or a need for model reduction / transformation.",
                fit_stats.pred_r_squared, fit_stats.adj_r_squared
            ),
            message_th: format!(
                "ค่า Predicted R² ({:.4}) ต่างจาก Adjusted R² ({:.4}) มากกว่า 0.20 อาจเกิดจากอิทธิพลของบล็อก ค่าผิดปกติ หรือควรลดพจน์ในแบบจำลอง / แปลงค่าผลตอบสนอง",
                fit_stats.pred_r_squared, fit_stats.adj_r_squared
            ),
        });
    }

    // 5. Adeq Precision
    if !fit_stats.adeq_precision.is_nan() {
        if fit_stats.adeq_precision > 4.0 {
            let ap_str = if fit_stats.adeq_precision.is_finite() {
                format!("{:.2}", fit_stats.adeq_precision)
            } else {
                "∞".to_string()
            };
            alerts.push(InterpretationAlert {
                severity: AlertSeverity::Good,
                code: "ADEQ_PRECISION_GOOD".into(),
                message_en: format!(
                    "Adeq Precision = {} (> 4.0) indicates an adequate signal-to-noise ratio. This model can be used to navigate the design space.",
                    ap_str
                ),
                message_th: format!(
                    "ค่า Adeq Precision = {} (> 4.0) แสดงอัตราส่วนสัญญาณต่อสัญญาณรบกวนเพียงพอ สามารถใช้แบบจำลองนี้สำรวจพื้นที่การทดลองได้",
                    ap_str
                ),
            });
        } else {
            alerts.push(InterpretationAlert {
                severity: AlertSeverity::Warning,
                code: "ADEQ_PRECISION_LOW".into(),
                message_en: format!(
                    "Adeq Precision = {:.2} (<= 4.0) indicates an inadequate signal; do not rely solely on this model to navigate the design space.",
                    fit_stats.adeq_precision
                ),
                message_th: format!(
                    "ค่า Adeq Precision = {:.2} (<= 4.0) แสดงว่าสัญญาณยังไม่เพียงพอ ไม่ควรใช้แบบจำลองนี้สำรวจพื้นที่การทดลองโดยตรง",
                    fit_stats.adeq_precision
                ),
            });
        }
    }

    // 6. High VIF > 10
    let mut high_vif_labels = Vec::new();
    let mut max_vif = 0.0_f64;
    for c in coefficients {
        if c.group == ColumnGroup::Intercept || c.is_aliased {
            continue;
        }
        if let Some(v) = c.vif {
            if v > 10.0 {
                high_vif_labels.push(c.label.clone());
                if v > max_vif {
                    max_vif = v;
                }
            }
        }
    }
    if !high_vif_labels.is_empty() {
        let max_str = if max_vif.is_finite() {
            format!("{:.2}", max_vif)
        } else {
            "∞".to_string()
        };
        let joined = high_vif_labels.join(", ");
        alerts.push(InterpretationAlert {
            severity: AlertSeverity::Warning,
            code: "HIGH_VIF".into(),
            message_en: format!(
                "High multicollinearity detected (VIF > 10) for term(s): {} (max VIF = {}). Coefficient estimates may be unstable.",
                joined, max_str
            ),
            message_th: format!(
                "พบปัญหาพหุสหสัมพันธ์สูง (VIF > 10) ในพจน์: {} (ค่า VIF สูงสุด = {}) ค่าสัมประสิทธิ์ที่ประมาณได้อาจไม่เสถียร",
                joined, max_str
            ),
        });
    }

    // 7. Curvature test
    if let Some(curv) = curvature_row {
        if let (Some(f_val), Some(p_val)) = (curv.f_value, curv.p_value) {
            if p_val < alpha {
                alerts.push(InterpretationAlert {
                    severity: AlertSeverity::Warning,
                    code: "CURVATURE_SIGNIFICANT".into(),
                    message_en: format!(
                        "Curvature is statistically significant (F = {:.2}, p = {:.4} < {:.2}). A linear/factorial model is insufficient; consider upgrading to a Response Surface design (CCD or Box-Behnken).",
                        f_val, p_val, alpha
                    ),
                    message_th: format!(
                        "ความโค้ง (Curvature) มีนัยสำคัญทางสถิติ (F = {:.2}, p = {:.4} < {:.2}) แบบจำลองเชิงเส้นไม่เพียงพอ แนะนำให้อัปเกรดเป็นแบบแผนพื้นผิวตอบสนอง (CCD หรือ Box-Behnken)",
                        f_val, p_val, alpha
                    ),
                });
            } else {
                alerts.push(InterpretationAlert {
                    severity: AlertSeverity::Info,
                    code: "CURVATURE_NOT_SIGNIFICANT".into(),
                    message_en: format!(
                        "Curvature is NOT significant (F = {:.2}, p = {:.4} >= {:.2}); a planar/factorial approximation appears adequate in this region.",
                        f_val, p_val, alpha
                    ),
                    message_th: format!(
                        "ความโค้ง (Curvature) ไม่มีนัยสำคัญทางสถิติ (F = {:.2}, p = {:.4} >= {:.2}) แบบจำลองเชิงเส้น/แฟกทอเรียลมีความเหมาะสมในช่วงนี้",
                        f_val, p_val, alpha
                    ),
                });
            }
        }
    }

    // 8. Aliased terms
    if !aliased_terms.is_empty() {
        let joined = aliased_terms.join(", ");
        alerts.push(InterpretationAlert {
            severity: AlertSeverity::Warning,
            code: "ALIASED_TERMS".into(),
            message_en: format!(
                "Aliased / linearly dependent terms detected and omitted from estimation: {}. Consider a lower-order model or augmenting the design.",
                joined
            ),
            message_th: format!(
                "พบพจน์ที่ซ้อนทับกัน (Aliased) และถูกตัดออกจากการประมาณค่า: {} ควรลดระดับแบบจำลองหรือเพิ่มจุดการทดลอง",
                joined
            ),
        });
    }

    alerts
}

// ============================================================================
// 1. Core ANOVA (`analyze_anova`)
// ============================================================================

/// Perform complete Design-Expert-faithful ANOVA, Fit Statistics, Coded Coefficients,
/// Coded & Actual Equations, and Bilingual Smart Interpretation Alerts.
pub fn analyze_anova(table: &DesignTable, config: &AnalysisConfig) -> DoeResult<AnovaReport> {
    if config.response_index >= table.responses.len() {
        return Err(DoeError::InvalidInput(format!(
            "Response index {} out of range (table has {} responses)",
            config.response_index,
            table.responses.len()
        )));
    }
    if !(config.alpha > 0.0 && config.alpha < 1.0) {
        return Err(DoeError::InvalidInput(format!(
            "Significance level alpha must be in (0, 1), got {}",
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

    let active_rows: Vec<&RunRow> = enc
        .active_row_indices
        .iter()
        .map(|&idx| &table.rows[idx])
        .collect();
    let y_raw: Vec<f64> = active_rows
        .iter()
        .map(|r| r.responses[config.response_index].unwrap())
        .collect();
    let y = transform_vector(&y_raw, config.transform)?;
    let n = y.len();
    if n < 2 {
        return Err(DoeError::InsufficientData(
            "ANOVA requires at least 2 active observations".into(),
        ));
    }

    // Detect column aliasing cleanly via Modified Gram-Schmidt
    let (indep_cols, raw_aliases) = detect_column_aliases(&enc.x, ALIAS_TOL);
    let indep_set: HashSet<usize> = indep_cols.iter().copied().collect();

    let mut aliased_terms = Vec::new();
    let mut alias_relations = Vec::new();
    for (col_idx, combo) in &raw_aliases {
        aliased_terms.push(enc.columns[*col_idx].label.clone());
        alias_relations.push(format_alias_relation(&enc, *col_idx, combo));
    }

    // Corrected total SS
    let y_mean = mean(&y);
    let ss_total: f64 = y.iter().map(|&yi| (yi - y_mean).powi(2)).sum();
    let df_total = n - 1;

    // 1. Block SS separation (Design-Expert exact convention)
    let active_block_cols: Vec<usize> = enc
        .block_col_indices
        .iter()
        .copied()
        .filter(|c| indep_set.contains(c))
        .collect();

    let (block_row, ss_res_blocks, rank_blocks) = if !active_block_cols.is_empty() {
        let mut cols_ib = vec![0usize];
        cols_ib.extend_from_slice(&active_block_cols);
        let (ss_res_b, rank_b) = fit_ols_ss_only_cols(&enc.x, &cols_ib, &y)?;
        let ss_blk = (ss_total - ss_res_b).max(0.0);
        let df_blk = rank_b.saturating_sub(1);
        let ms_blk = if df_blk > 0 {
            ss_blk / df_blk as f64
        } else {
            f64::NAN
        };
        let row = AnovaRow {
            source: "Block".into(),
            term_index: None,
            ss: ss_blk,
            df: df_blk,
            ms: ms_blk,
            f_value: None,
            p_value: None,
            significant: false,
            is_aliased: false,
        };
        (Some(row), ss_res_b, rank_b)
    } else {
        (None, ss_total, 1usize)
    };

    // 2. Full model fit on independent columns & model-without-curvature fit
    let x_full = enc.x.select_cols(&indep_cols);
    let sol_full = fit_ols(&x_full, &y)?;

    let curv_active = enc
        .curvature_col_index
        .filter(|ci| indep_set.contains(ci));

    let (ss_res_model, rank_model) = if let Some(ci) = curv_active {
        let cols_no_curv: Vec<usize> = indep_cols.iter().copied().filter(|&c| c != ci).collect();
        fit_ols_ss_only_cols(&enc.x, &cols_no_curv, &y)?
    } else {
        (sol_full.ss_res, sol_full.rank)
    };

    let ss_model = (ss_res_blocks - ss_res_model).max(0.0);
    let df_model = rank_model.saturating_sub(rank_blocks);
    let ms_model = if df_model > 0 {
        ss_model / df_model as f64
    } else {
        f64::NAN
    };

    // Residual
    let ss_res = sol_full.ss_res;
    let df_res = sol_full.df_res;
    let ms_res = sol_full.ms_res;

    let (f_model, p_model) = compute_f_and_p(ms_model, df_model, ms_res, df_res);
    let model_row = AnovaRow {
        source: "Model".into(),
        term_index: None,
        ss: ss_model,
        df: df_model,
        ms: ms_model,
        f_value: f_model,
        p_value: p_model,
        significant: p_model.map_or(false, |p| p < config.alpha),
        is_aliased: false,
    };

    // Curvature row (whenever curvature column was built)
    let curvature_row = if let Some(ci) = enc.curvature_col_index {
        let is_curv_aliased = !indep_set.contains(&ci);
        let ss_curv = (ss_res_model - sol_full.ss_res).max(0.0);
        let df_curv = sol_full.rank.saturating_sub(rank_model);
        let ms_curv = if df_curv > 0 {
            ss_curv / df_curv as f64
        } else {
            f64::NAN
        };
        let (f_curv, p_curv) = compute_f_and_p(ms_curv, df_curv, ms_res, df_res);
        Some(AnovaRow {
            source: "Curvature".into(),
            term_index: None,
            ss: ss_curv,
            df: df_curv,
            ms: ms_curv,
            f_value: f_curv,
            p_value: p_curv,
            significant: p_curv.map_or(false, |p| p < config.alpha),
            is_aliased: is_curv_aliased,
        })
    } else {
        None
    };

    // Map original column index -> active position in `x_full` / `sol_full`
    let mut pos_by_col: Vec<Option<usize>> = vec![None; enc.x.cols];
    for (pos, &orig_col) in indep_cols.iter().enumerate() {
        pos_by_col[orig_col] = Some(pos);
    }

    // 3. Per-Term Sum of Squares (Type I / II / III)
    let active_term_cols: Vec<Vec<usize>> = enc
        .term_col_indices
        .iter()
        .map(|cols| {
            cols.iter()
                .copied()
                .filter(|c| indep_set.contains(c))
                .collect()
        })
        .collect();

    let mut term_rows = Vec::with_capacity(config.terms.len());
    match config.ss_type {
        SumOfSquaresType::TypeIII => {
            let full_rank = sol_full.rank == indep_cols.len();
            for (ti, term) in config.terms.iter().enumerate() {
                let label = term.label(&table.factors);
                let tcols = &active_term_cols[ti];
                if tcols.is_empty() {
                    term_rows.push(AnovaRow {
                        source: label,
                        term_index: Some(ti),
                        ss: 0.0,
                        df: 0,
                        ms: f64::NAN,
                        f_value: None,
                        p_value: None,
                        significant: false,
                        is_aliased: true,
                    });
                    continue;
                }
                let (ss_t, df_t) = if full_rank && tcols.len() == 1 {
                    let pos = pos_by_col[tcols[0]].unwrap();
                    let xtx_jj = sol_full.xtx_pinv.get(pos, pos);
                    if xtx_jj > EPS_ZERO && xtx_jj.is_finite() {
                        // Exact Type III SS for a 1-df term in a full-rank model: beta_j^2 / ((X^T X)^-1)_{jj}
                        let b = sol_full.beta[pos];
                        ((b * b) / xtx_jj, 1usize)
                    } else {
                        let cols_without: Vec<usize> = indep_cols
                            .iter()
                            .copied()
                            .filter(|c| !tcols.contains(c))
                            .collect();
                        let (ss_without, rank_without) =
                            fit_ols_ss_only_cols(&enc.x, &cols_without, &y)?;
                        (
                            (ss_without - sol_full.ss_res).max(0.0),
                            sol_full.rank.saturating_sub(rank_without),
                        )
                    }
                } else {
                    let cols_without: Vec<usize> = indep_cols
                        .iter()
                        .copied()
                        .filter(|c| !tcols.contains(c))
                        .collect();
                    let (ss_without, rank_without) =
                        fit_ols_ss_only_cols(&enc.x, &cols_without, &y)?;
                    (
                        (ss_without - sol_full.ss_res).max(0.0),
                        sol_full.rank.saturating_sub(rank_without),
                    )
                };
                let ms_t = if df_t > 0 { ss_t / df_t as f64 } else { f64::NAN };
                let (f_t, p_t) = compute_f_and_p(ms_t, df_t, ms_res, df_res);
                let partially_aliased = tcols.len() < enc.term_col_indices[ti].len();
                term_rows.push(AnovaRow {
                    source: label,
                    term_index: Some(ti),
                    ss: ss_t,
                    df: df_t,
                    ms: ms_t,
                    f_value: f_t,
                    p_value: p_t,
                    significant: p_t.map_or(false, |p| p < config.alpha),
                    is_aliased: partially_aliased,
                });
            }
        }
        SumOfSquaresType::TypeI => {
            let mut running_cols = vec![0usize];
            running_cols.extend_from_slice(&active_block_cols);
            let mut prev_ss_res = ss_res_blocks;
            let mut prev_rank = rank_blocks;

            for (ti, term) in config.terms.iter().enumerate() {
                let label = term.label(&table.factors);
                let tcols = &active_term_cols[ti];
                if tcols.is_empty() {
                    term_rows.push(AnovaRow {
                        source: label,
                        term_index: Some(ti),
                        ss: 0.0,
                        df: 0,
                        ms: f64::NAN,
                        f_value: None,
                        p_value: None,
                        significant: false,
                        is_aliased: true,
                    });
                    continue;
                }
                running_cols.extend_from_slice(tcols);
                let (step_ss_res, step_rank) = fit_ols_ss_only_cols(&enc.x, &running_cols, &y)?;
                let ss_t = (prev_ss_res - step_ss_res).max(0.0);
                let df_t = step_rank.saturating_sub(prev_rank);
                prev_ss_res = step_ss_res;
                prev_rank = step_rank;
                let ms_t = if df_t > 0 { ss_t / df_t as f64 } else { f64::NAN };
                let (f_t, p_t) = compute_f_and_p(ms_t, df_t, ms_res, df_res);
                let partially_aliased = tcols.len() < enc.term_col_indices[ti].len();
                term_rows.push(AnovaRow {
                    source: label,
                    term_index: Some(ti),
                    ss: ss_t,
                    df: df_t,
                    ms: ms_t,
                    f_value: f_t,
                    p_value: p_t,
                    significant: p_t.map_or(false, |p| p < config.alpha),
                    is_aliased: partially_aliased,
                });
            }
        }
        SumOfSquaresType::TypeII => {
            for (ti, term) in config.terms.iter().enumerate() {
                let label = term.label(&table.factors);
                let tcols = &active_term_cols[ti];
                if tcols.is_empty() {
                    term_rows.push(AnovaRow {
                        source: label,
                        term_index: Some(ti),
                        ss: 0.0,
                        df: 0,
                        ms: f64::NAN,
                        f_value: None,
                        p_value: None,
                        significant: false,
                        is_aliased: true,
                    });
                    continue;
                }
                let mut desc_cols: HashSet<usize> = HashSet::new();
                for (tj, other) in config.terms.iter().enumerate() {
                    if term.is_parent_of(other) {
                        for &c in &active_term_cols[tj] {
                            desc_cols.insert(c);
                        }
                    }
                }
                let cols_no_desc: Vec<usize> = indep_cols
                    .iter()
                    .copied()
                    .filter(|c| !desc_cols.contains(c))
                    .collect();
                let cols_no_t_no_desc: Vec<usize> = cols_no_desc
                    .iter()
                    .copied()
                    .filter(|c| !tcols.contains(c))
                    .collect();

                let (ss_no_desc, rank_no_desc) = if desc_cols.is_empty() {
                    (sol_full.ss_res, sol_full.rank)
                } else {
                    fit_ols_ss_only_cols(&enc.x, &cols_no_desc, &y)?
                };
                let (ss_no_t, rank_no_t) = fit_ols_ss_only_cols(&enc.x, &cols_no_t_no_desc, &y)?;
                let ss_t = (ss_no_t - ss_no_desc).max(0.0);
                let df_t = rank_no_desc.saturating_sub(rank_no_t);
                let ms_t = if df_t > 0 { ss_t / df_t as f64 } else { f64::NAN };
                let (f_t, p_t) = compute_f_and_p(ms_t, df_t, ms_res, df_res);
                let partially_aliased = tcols.len() < enc.term_col_indices[ti].len();
                term_rows.push(AnovaRow {
                    source: label,
                    term_index: Some(ti),
                    ss: ss_t,
                    df: df_t,
                    ms: ms_t,
                    f_value: f_t,
                    p_value: p_t,
                    significant: p_t.map_or(false, |p| p < config.alpha),
                    is_aliased: partially_aliased,
                });
            }
        }
    }

    // 4. Residual, Lack of Fit, and Pure Error
    let residual_row = AnovaRow {
        source: "Residual".into(),
        term_index: None,
        ss: ss_res,
        df: df_res,
        ms: ms_res,
        f_value: None,
        p_value: None,
        significant: false,
        is_aliased: false,
    };

    let (ss_pe, df_pe) = compute_pure_error(&active_rows, &y, !enc.block_col_indices.is_empty());
    let (lack_of_fit_row, pure_error_row) = if df_pe > 0 && df_res > 0 {
        let ss_lof = (ss_res - ss_pe).max(0.0);
        let df_lof = df_res.saturating_sub(df_pe);
        let ms_pe = ss_pe / df_pe as f64;
        let ms_lof = if df_lof > 0 {
            ss_lof / df_lof as f64
        } else {
            f64::NAN
        };
        let (f_lof, p_lof) = if df_lof > 0 && ms_pe > EPS_ZERO {
            let f = (ms_lof / ms_pe).max(0.0);
            let p = f_sf(f, df_lof as f64, df_pe as f64);
            (Some(f), Some(p))
        } else {
            (None, None)
        };
        (
            Some(AnovaRow {
                source: "Lack of Fit".into(),
                term_index: None,
                ss: ss_lof,
                df: df_lof,
                ms: ms_lof,
                f_value: f_lof,
                p_value: p_lof,
                significant: p_lof.map_or(false, |p| p < config.alpha),
                is_aliased: false,
            }),
            Some(AnovaRow {
                source: "Pure Error".into(),
                term_index: None,
                ss: ss_pe,
                df: df_pe,
                ms: ms_pe,
                f_value: None,
                p_value: None,
                significant: false,
                is_aliased: false,
            }),
        )
    } else {
        (None, None)
    };

    let total_row = AnovaRow {
        source: "Cor Total".into(),
        term_index: None,
        ss: ss_total,
        df: df_total,
        ms: f64::NAN,
        f_value: None,
        p_value: None,
        significant: false,
        is_aliased: false,
    };

    // 5. Fit Statistics
    let fit_stats = compute_fit_statistics(&y, &sol_full, ss_model, df_model);

    // 6. Coefficients in Terms of Coded Factors (with exact VIFs)
    let vifs_active = compute_column_vifs(&x_full, &enc, &indep_cols, &sol_full);

    let t_crit = if df_res > 0 {
        t_inv(1.0 - 0.5 * config.alpha, df_res as f64)
    } else {
        f64::NAN
    };

    let mut coefficients = Vec::with_capacity(enc.columns.len());
    for col in &enc.columns {
        let term_index = match col.group {
            ColumnGroup::Term(ti) => Some(ti),
            _ => None,
        };
        if let Some(pos) = pos_by_col[col.col_index] {
            let est = sol_full.beta[pos];
            let xtx_jj = sol_full.xtx_pinv.get(pos, pos).max(0.0);
            let se = if ms_res.is_finite() && ms_res >= 0.0 {
                (ms_res * xtx_jj).sqrt()
            } else {
                f64::NAN
            };
            let t_val = if se.is_finite() && se > EPS_ZERO {
                est / se
            } else if se == 0.0 && df_res > 0 && est.abs() > 1e-15 {
                est.signum() * f64::INFINITY
            } else {
                f64::NAN
            };
            let p_val = if df_res == 0 {
                f64::NAN
            } else if t_val.is_finite() {
                t_two_tailed_p(t_val, df_res as f64)
            } else if t_val.is_infinite() {
                0.0
            } else {
                f64::NAN
            };
            let (ci_low, ci_high) = if t_crit.is_finite() && se.is_finite() {
                (est - t_crit * se, est + t_crit * se)
            } else {
                (f64::NAN, f64::NAN)
            };
            coefficients.push(CoefficientRow {
                label: col.label.clone(),
                group: col.group.clone(),
                term_index,
                estimate: est,
                df: 1,
                std_error: se,
                t_value: t_val,
                p_value: p_val,
                ci_low,
                ci_high,
                vif: vifs_active[pos],
                is_aliased: false,
            });
        } else {
            coefficients.push(CoefficientRow {
                label: col.label.clone(),
                group: col.group.clone(),
                term_index,
                estimate: f64::NAN,
                df: 0,
                std_error: f64::NAN,
                t_value: f64::NAN,
                p_value: f64::NAN,
                ci_low: f64::NAN,
                ci_high: f64::NAN,
                vif: None,
                is_aliased: true,
            });
        }
    }

    // 7. Equations (Coded & Actual)
    let (coded_equation, actual_equations) =
        build_equations(table, config, &enc, &indep_cols, &sol_full);

    // 8. Bilingual Smart Interpretation Alerts
    let alerts = build_interpretation_alerts(
        config.alpha,
        &model_row,
        curvature_row.as_ref(),
        &residual_row,
        lack_of_fit_row.as_ref(),
        &fit_stats,
        &coefficients,
        &aliased_terms,
    );

    let resp = &table.responses[config.response_index];
    Ok(AnovaReport {
        response_name: resp.name.clone(),
        response_units: resp.units.clone(),
        transform: config.transform,
        ss_type: config.ss_type,
        alpha: config.alpha,
        n_obs: n,
        block_row,
        model_row,
        term_rows,
        curvature_row,
        residual_row,
        lack_of_fit_row,
        pure_error_row,
        total_row,
        fit_stats,
        coefficients,
        coded_equation,
        actual_equations,
        aliased_terms,
        alias_relations,
        alerts,
    })
}

// ============================================================================
// 2. Fit Summary (`compute_fit_summary`)
// ============================================================================

struct OrderFitEval {
    order: ModelOrder,
    aliased: bool,
    sol: OlsSolution,
    df_model: usize,
    seq_ss: f64,
    seq_df: usize,
    seq_ms: f64,
    seq_f: Option<f64>,
    seq_p: Option<f64>,
    lof_ss: f64,
    lof_df: usize,
    lof_ms: f64,
    lof_f: Option<f64>,
    lof_p: Option<f64>,
    fit_stats: FitStatistics,
    model_p: Option<f64>,
}

/// Evaluate candidate polynomial orders (`Mean`, `Linear`, `2FI`, `Quadratic`, `Cubic`)
/// and produce Design-Expert's Fit Summary tables plus suggested model order.
pub fn compute_fit_summary(
    table: &DesignTable,
    response_index: usize,
    transform: TransformSpec,
    include_blocks: bool,
) -> DoeResult<FitSummary> {
    if response_index >= table.responses.len() {
        return Err(DoeError::InvalidInput(format!(
            "Response index {} out of range",
            response_index
        )));
    }

    // Build baseline (Mean + optional Blocks) to extract active rows, response, blocks, and pure error.
    let enc_mean = build_design_matrix(table, &[], Some(response_index), include_blocks, false)?;
    let active_rows: Vec<&RunRow> = enc_mean
        .active_row_indices
        .iter()
        .map(|&idx| &table.rows[idx])
        .collect();
    let y_raw: Vec<f64> = active_rows
        .iter()
        .map(|r| r.responses[response_index].unwrap())
        .collect();
    let y = transform_vector(&y_raw, transform)?;
    let n = y.len();
    if n < 2 {
        return Err(DoeError::InsufficientData(
            "Fit Summary requires at least 2 active observations".into(),
        ));
    }

    let y_mean = mean(&y);
    let ss_total: f64 = y.iter().map(|&yi| (yi - y_mean).powi(2)).sum();
    let has_blocks = !enc_mean.block_col_indices.is_empty();

    let mean_cols: Vec<usize> = (0..enc_mean.x.cols).collect();
    let indep_mean = independent_subset_columns(&enc_mean.x, &mean_cols, ALIAS_TOL);
    let (ss_res_blocks, rank_blocks) = fit_ols_ss_only_cols(&enc_mean.x, &indep_mean, &y)?;
    let (block_ss, block_df) = if has_blocks {
        let ss_b = (ss_total - ss_res_blocks).max(0.0);
        let df_b = rank_blocks.saturating_sub(1);
        (Some(ss_b), df_b)
    } else {
        (None, 0)
    };

    let (ss_pe, df_pe) = compute_pure_error(&active_rows, &y, has_blocks);
    let ms_pe = if df_pe > 0 {
        ss_pe / df_pe as f64
    } else {
        f64::NAN
    };

    let candidate_orders = [
        ModelOrder::Mean,
        ModelOrder::Linear,
        ModelOrder::TwoFI,
        ModelOrder::Quadratic,
        ModelOrder::Cubic,
    ];

    let mut evals: Vec<OrderFitEval> = Vec::new();
    let mut prev_term_count = 0usize;
    let mut prev_ss_rank: Option<(f64, usize)> = None;

    for &order in &candidate_orders {
        let terms = generate_terms_for_order(&table.factors, order);
        if order != ModelOrder::Mean && terms.len() == prev_term_count {
            // Order adds no new structural terms for this factor set (e.g., 2FI for 1 factor, Quadratic for categoric-only)
            continue;
        }
        prev_term_count = terms.len();

        let enc = build_design_matrix(table, &terms, Some(response_index), include_blocks, false)?;
        let all_cols: Vec<usize> = (0..enc.x.cols).collect();
        let indep_cols = independent_subset_columns(&enc.x, &all_cols, ALIAS_TOL);
        let indep_set: HashSet<usize> = indep_cols.iter().copied().collect();
        let is_aliased = enc
            .columns
            .iter()
            .any(|col| matches!(col.group, ColumnGroup::Term(_)) && !indep_set.contains(&col.col_index));

        let sol = fit_ols(&enc.x.select_cols(&indep_cols), &y)?;
        let ss_model = (ss_res_blocks - sol.ss_res).max(0.0);
        let df_model = sol.rank.saturating_sub(rank_blocks);
        let ms_model = if df_model > 0 {
            ss_model / df_model as f64
        } else {
            f64::NAN
        };
        let (_, model_p) = compute_f_and_p(ms_model, df_model, sol.ms_res, sol.df_res);

        // Sequential SS against previous evaluated order
        let (seq_ss, seq_df, seq_ms, seq_f, seq_p) = if order == ModelOrder::Mean {
            let ss_m = (n as f64) * y_mean * y_mean;
            (ss_m, 1usize, ss_m, None, None)
        } else {
            let (prev_ss, prev_rank) = prev_ss_rank.unwrap();
            let ss_d = (prev_ss - sol.ss_res).max(0.0);
            let df_d = sol.rank.saturating_sub(prev_rank);
            let ms_d = if df_d > 0 {
                ss_d / df_d as f64
            } else {
                f64::NAN
            };
            let (f_d, p_d) = compute_f_and_p(ms_d, df_d, sol.ms_res, sol.df_res);
            (ss_d, df_d, ms_d, f_d, p_d)
        };

        // Lack of Fit for this order
        let lof_ss = (sol.ss_res - ss_pe).max(0.0);
        let lof_df = sol.df_res.saturating_sub(df_pe);
        let lof_ms = if lof_df > 0 {
            lof_ss / lof_df as f64
        } else {
            f64::NAN
        };
        let (lof_f, lof_p) = if lof_df > 0 && df_pe > 0 && ms_pe > EPS_ZERO {
            let f = (lof_ms / ms_pe).max(0.0);
            let p = f_sf(f, lof_df as f64, df_pe as f64);
            (Some(f), Some(p))
        } else {
            (None, None)
        };

        let fit_stats = compute_fit_statistics(&y, &sol, ss_model, df_model);

        prev_ss_rank = Some((sol.ss_res, sol.rank));
        evals.push(OrderFitEval {
            order,
            aliased: is_aliased,
            sol,
            df_model,
            seq_ss,
            seq_df,
            seq_ms,
            seq_f,
            seq_p,
            lof_ss,
            lof_df,
            lof_ms,
            lof_f,
            lof_p,
            fit_stats,
            model_p,
        });
    }

    // Design-Expert Fit Summary suggestion heuristic:
    // 1. Consider only non-aliased orders with df_res > 0 and df_model > 0 (plus Mean fallback).
    // 2. Primary rule: highest non-aliased order whose sequential p-value < 0.05.
    // 3. LOF upgrade check: if the chosen order has significant LOF (p_lof < 0.05) and a higher
    //    non-aliased order has sequential p < 0.10, non-significant LOF (or higher LOF p), and
    //    improves Adj R^2, prefer that higher order.
    // 4. Fallback: if no order has sequential p < 0.05, check if any non-aliased order has
    //    overall model p < 0.05 and positive Adj R^2, selecting the best by Pred R^2 (then Adj R^2).
    // 5. Otherwise suggest Mean.
    let mut suggested_idx: Option<usize> = None;
    for (idx, ev) in evals.iter().enumerate() {
        if ev.order == ModelOrder::Mean || ev.aliased || ev.sol.df_res == 0 || ev.seq_df == 0 {
            continue;
        }
        if ev.seq_p.map_or(false, |p| p < 0.05) {
            suggested_idx = Some(idx);
        }
    }

    if let Some(cur_idx) = suggested_idx {
        let cur_lof_sig = evals[cur_idx].lof_p.map_or(false, |p| p < 0.05);
        if cur_lof_sig {
            let cur_adj = evals[cur_idx].fit_stats.adj_r_squared;
            for idx in (cur_idx + 1)..evals.len() {
                let ev = &evals[idx];
                if ev.aliased || ev.sol.df_res == 0 || ev.seq_df == 0 {
                    continue;
                }
                let seq_ok = ev.seq_p.map_or(false, |p| p < 0.10);
                let lof_better = ev.lof_p.map_or(false, |p| p >= 0.05);
                let adj_better = ev.fit_stats.adj_r_squared.is_finite()
                    && (!cur_adj.is_finite() || ev.fit_stats.adj_r_squared > cur_adj);
                if seq_ok && lof_better && adj_better {
                    suggested_idx = Some(idx);
                }
            }
        }
    } else {
        // Fallback: check overall model significance
        let mut best_score = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (idx, ev) in evals.iter().enumerate() {
            if ev.order == ModelOrder::Mean || ev.aliased || ev.sol.df_res == 0 || ev.df_model == 0 {
                continue;
            }
            if ev.model_p.map_or(false, |p| p < 0.05) {
                let pr2 = if ev.fit_stats.pred_r_squared.is_finite() {
                    ev.fit_stats.pred_r_squared
                } else {
                    f64::NEG_INFINITY
                };
                let ar2 = if ev.fit_stats.adj_r_squared.is_finite() {
                    ev.fit_stats.adj_r_squared
                } else {
                    f64::NEG_INFINITY
                };
                if ar2 > 0.0 && (pr2, ar2) > best_score {
                    best_score = (pr2, ar2);
                    suggested_idx = Some(idx);
                }
            }
        }
    }

    let suggested_order = suggested_idx
        .map(|idx| evals[idx].order)
        .unwrap_or(ModelOrder::Mean);

    let mut sequential_ss = Vec::with_capacity(evals.len());
    let mut lack_of_fit = Vec::with_capacity(evals.len());
    let mut model_summary = Vec::with_capacity(evals.len());

    let mut prev_order_name = if has_blocks { "Block" } else { "Mean" };
    for ev in &evals {
        let status = if ev.aliased {
            FitSummaryStatus::Aliased
        } else if ev.order == suggested_order {
            FitSummaryStatus::Suggested
        } else {
            FitSummaryStatus::None
        };

        let source = if ev.order == ModelOrder::Mean {
            "Mean vs Total".to_string()
        } else {
            format!("{} vs {}", ev.order.as_str(), prev_order_name)
        };
        if ev.order != ModelOrder::Mean {
            prev_order_name = ev.order.as_str();
        }

        sequential_ss.push(SequentialOrderRow {
            order: ev.order,
            source,
            ss: ev.seq_ss,
            df: ev.seq_df,
            ms: ev.seq_ms,
            f_value: ev.seq_f,
            p_value: ev.seq_p,
            status,
        });

        lack_of_fit.push(LackOfFitOrderRow {
            order: ev.order,
            ss: ev.lof_ss,
            df: ev.lof_df,
            ms: ev.lof_ms,
            f_value: ev.lof_f,
            p_value: ev.lof_p,
            status,
        });

        model_summary.push(ModelSummaryOrderRow {
            order: ev.order,
            std_dev: ev.fit_stats.std_dev,
            r_squared: ev.fit_stats.r_squared,
            adj_r_squared: ev.fit_stats.adj_r_squared,
            pred_r_squared: ev.fit_stats.pred_r_squared,
            press: ev.fit_stats.press,
            status,
        });
    }

    Ok(FitSummary {
        response_name: table.responses[response_index].name.clone(),
        transform,
        block_ss,
        block_df,
        pure_error_ss: ss_pe,
        pure_error_df: df_pe,
        pure_error_ms: ms_pe,
        sequential_ss,
        lack_of_fit,
        model_summary,
        suggested_order,
    })
}

// ============================================================================
// 3. 2-Level Factorial Effects, Half-Normal & Pareto Data
// ============================================================================

/// Generate all multi-factor factorial interaction terms up to `max_order` (1 = main, 2 = 2FI, ..., k = full 2^k).
pub fn generate_factorial_terms(factors: &[FactorDef], max_order: usize) -> Vec<ModelTerm> {
    let k = factors.len();
    let max_d = max_order.min(k);
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for deg in 1..=max_d {
        collect_combinations(k, deg, 0, &mut cur, &mut out);
    }
    out
}

fn collect_combinations(
    k: usize,
    target: usize,
    start: usize,
    cur: &mut Vec<(usize, u8)>,
    out: &mut Vec<ModelTerm>,
) {
    if cur.len() == target {
        out.push(ModelTerm::new(cur.clone()));
        return;
    }
    let remaining_needed = target - cur.len();
    if start + remaining_needed > k {
        return;
    }
    for i in start..=(k - remaining_needed) {
        cur.push((i, 1));
        collect_combinations(k, target, i + 1, cur, out);
        cur.pop();
    }
}

fn median_sorted(sorted: &[f64]) -> f64 {
    let m = sorted.len();
    if m == 0 {
        return 0.0;
    }
    if m % 2 == 1 {
        sorted[m / 2]
    } else {
        0.5 * (sorted[m / 2 - 1] + sorted[m / 2])
    }
}

/// Compute Lenth's PSE, ME, and SME on a slice of absolute effects `|c_j|`.
fn compute_lenth_stats(abs_effects: &[f64], alpha: f64) -> (f64, f64, f64, f64, f64) {
    let m = abs_effects.len();
    if m == 0 {
        return (f64::NAN, f64::NAN, f64::NAN, f64::NAN, f64::NAN);
    }
    let mut sorted = abs_effects.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let s0 = 1.5 * median_sorted(&sorted);
    let trimmed: Vec<f64> = sorted
        .iter()
        .copied()
        .filter(|&v| v < 2.5 * s0)
        .collect();
    let pse = if trimmed.is_empty() {
        s0
    } else {
        1.5 * median_sorted(&trimmed)
    };
    let df_lenth = (m as f64 / 3.0).max(1.0);
    let t_me = t_inv(1.0 - 0.5 * alpha, df_lenth);
    let gamma = 0.5 * (1.0 + (1.0 - alpha).powf(1.0 / m as f64));
    let t_sme = t_inv(gamma, df_lenth);
    let t_bonf = t_inv(1.0 - alpha / (2.0 * m as f64), df_lenth);
    let me = t_me * pse;
    let sme = t_sme * pse;
    (pse, me, sme, t_me, t_bonf)
}

/// Compute 2-level factorial standardized effects (`2 * beta_j`), `% Contribution`,
/// Half-Normal & Normal probability plot coordinates, and Lenth's PSE / ME / SME + Pareto thresholds.
pub fn compute_factorial_effects(
    table: &DesignTable,
    response_index: usize,
    transform: TransformSpec,
    candidate_terms: &[ModelTerm],
    include_blocks: bool,
    alpha: f64,
) -> DoeResult<FactorialEffectsReport> {
    if response_index >= table.responses.len() {
        return Err(DoeError::InvalidInput(format!(
            "Response index {} out of range",
            response_index
        )));
    }
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(DoeError::InvalidInput(format!(
            "Significance level alpha must be in (0, 1), got {}",
            alpha
        )));
    }

    let auto_terms: Vec<ModelTerm>;
    let terms: &[ModelTerm] = if candidate_terms.is_empty() {
        let max_ord = if table.factors.len() <= 6 {
            table.factors.len()
        } else {
            3
        };
        auto_terms = generate_factorial_terms(&table.factors, max_ord);
        &auto_terms
    } else {
        candidate_terms
    };

    if terms.is_empty() {
        return Err(DoeError::InvalidInput(
            "No candidate terms available for factorial effects analysis".into(),
        ));
    }

    // Separate curvature automatically if center points and non-center points coexist
    let has_center = table
        .rows
        .iter()
        .any(|r| !r.ignored && r.point_type == PointType::Center);
    let has_non_center = table
        .rows
        .iter()
        .any(|r| !r.ignored && r.point_type != PointType::Center);
    let include_curvature = has_center && has_non_center;

    let enc = build_design_matrix(
        table,
        terms,
        Some(response_index),
        include_blocks,
        include_curvature,
    )?;

    let y_raw: Vec<f64> = enc
        .active_row_indices
        .iter()
        .map(|&idx| table.rows[idx].responses[response_index].unwrap())
        .collect();
    let y = transform_vector(&y_raw, transform)?;
    let n = y.len();
    if n < 2 {
        return Err(DoeError::InsufficientData(
            "Factorial effects require at least 2 active observations".into(),
        ));
    }

    let (indep_cols, raw_aliases) = detect_column_aliases(&enc.x, ALIAS_TOL);
    let indep_set: HashSet<usize> = indep_cols.iter().copied().collect();
    let aliased_terms: Vec<String> = raw_aliases
        .iter()
        .filter(|(c, _)| matches!(enc.columns[*c].group, ColumnGroup::Term(_)))
        .map(|(c, _)| enc.columns[*c].label.clone())
        .collect();

    let x_active = enc.x.select_cols(&indep_cols);
    let sol = fit_ols(&x_active, &y)?;

    // Compute total SS excluding blocks (and curvature if separated) for % Contribution
    let y_mean = mean(&y);
    let ss_total: f64 = y.iter().map(|&yi| (yi - y_mean).powi(2)).sum();
    let active_block_cols: Vec<usize> = enc
        .block_col_indices
        .iter()
        .copied()
        .filter(|c| indep_set.contains(c))
        .collect();
    let ss_block = if !active_block_cols.is_empty() {
        let mut cols_ib = vec![0usize];
        cols_ib.extend_from_slice(&active_block_cols);
        let (ss_res_b, _) = fit_ols_ss_only_cols(&enc.x, &cols_ib, &y)?;
        (ss_total - ss_res_b).max(0.0)
    } else {
        0.0
    };
    let ss_curv = if let Some(ci) = enc.curvature_col_index.filter(|c| indep_set.contains(c)) {
        let cols_nc: Vec<usize> = indep_cols.iter().copied().filter(|&c| c != ci).collect();
        let (ss_res_nc, _) = fit_ols_ss_only_cols(&enc.x, &cols_nc, &y)?;
        (ss_res_nc - sol.ss_res).max(0.0)
    } else {
        0.0
    };
    let ss_denom = (ss_total - ss_block - ss_curv).max(0.0);

    // Map original col -> active position
    let mut pos_by_col: BTreeMap<usize, usize> = BTreeMap::new();
    for (pos, &c) in indep_cols.iter().enumerate() {
        pos_by_col.insert(c, pos);
    }

    // Gather raw effect records for every Term column
    struct RawEff {
        term: ModelTerm,
        label: String,
        effect: f64,
        abs_effect: f64,
        ss: f64,
        xtx_jj: f64,
        is_aliased: bool,
    }

    let mut raw_effs: Vec<RawEff> = Vec::new();
    for col in &enc.columns {
        let ti = match col.group {
            ColumnGroup::Term(ti) => ti,
            _ => continue,
        };
        if let Some(&pos) = pos_by_col.get(&col.col_index) {
            let beta = sol.beta[pos];
            let effect = 2.0 * beta;
            let xtx_jj = sol.xtx_pinv.get(pos, pos).max(0.0);
            // Exact Type III / partial SS = beta^2 / ((X^T X)^{-1})_{jj}, valid even when df_res == 0!
            let ss = if xtx_jj > EPS_ZERO {
                (beta * beta) / xtx_jj
            } else {
                0.0
            };
            raw_effs.push(RawEff {
                term: terms[ti].clone(),
                label: col.label.clone(),
                effect,
                abs_effect: effect.abs(),
                ss,
                xtx_jj,
                is_aliased: false,
            });
        } else {
            raw_effs.push(RawEff {
                term: terms[ti].clone(),
                label: col.label.clone(),
                effect: 0.0,
                abs_effect: 0.0,
                ss: 0.0,
                xtx_jj: f64::NAN,
                is_aliased: true,
            });
        }
    }

    // Active (non-aliased) indices for Half-Normal / Normal probability plotting and Lenth's PSE
    let active_indices: Vec<usize> = raw_effs
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_aliased)
        .map(|(i, _)| i)
        .collect();
    let m = active_indices.len();

    let abs_vals: Vec<f64> = active_indices
        .iter()
        .map(|&i| raw_effs[i].abs_effect)
        .collect();
    let (pse, me, sme, t_lenth, bonf_lenth) = compute_lenth_stats(&abs_vals, alpha);

    // Decide Pareto thresholds: use exact residual SE if df_res > 0 and ms_res > 0; else Lenth PSE.
    let using_lenth = sol.df_res == 0 || !sol.ms_res.is_finite() || sol.ms_res <= EPS_ZERO;
    let (t_limit, bonferroni_limit, error_df) = if using_lenth {
        (t_lenth, bonf_lenth, (m as f64 / 3.0).max(1.0))
    } else {
        let df_r = sol.df_res as f64;
        let t_lim = t_inv(1.0 - 0.5 * alpha, df_r);
        let bonf_lim = if m > 0 {
            t_inv(1.0 - alpha / (2.0 * m as f64), df_r)
        } else {
            t_lim
        };
        (t_lim, bonf_lim, df_r)
    };

    // Half-Normal order (ascending |effect|)
    let mut half_order = active_indices.clone();
    half_order.sort_by(|&a, &b| raw_effs[a].abs_effect.total_cmp(&raw_effs[b].abs_effect));
    let mut half_probs = vec![f64::NAN; raw_effs.len()];
    let mut half_zs = vec![f64::NAN; raw_effs.len()];
    for (rank0, &idx) in half_order.iter().enumerate() {
        let p_half = (rank0 as f64 + 0.5) / m as f64;
        half_probs[idx] = 100.0 * p_half;
        half_zs[idx] = norm_inv(0.5 + 0.5 * p_half);
    }

    // Full Normal order (ascending signed effect)
    let mut full_order = active_indices.clone();
    full_order.sort_by(|&a, &b| raw_effs[a].effect.total_cmp(&raw_effs[b].effect));
    let mut full_probs = vec![f64::NAN; raw_effs.len()];
    let mut full_zs = vec![f64::NAN; raw_effs.len()];
    for (rank0, &idx) in full_order.iter().enumerate() {
        let p_full = (rank0 as f64 + 0.5) / m as f64;
        full_probs[idx] = 100.0 * p_full;
        full_zs[idx] = norm_inv(p_full);
    }

    // Assemble output rows
    let mut effects = Vec::with_capacity(raw_effs.len());
    for (idx, r) in raw_effs.into_iter().enumerate() {
        let pct = if !r.is_aliased && ss_denom > EPS_ZERO {
            100.0 * r.ss / ss_denom
        } else {
            0.0
        };
        let std_eff = if r.is_aliased {
            0.0
        } else if using_lenth {
            if pse > EPS_ZERO {
                r.abs_effect / pse
            } else if r.abs_effect > 1e-15 {
                f64::INFINITY
            } else {
                0.0
            }
        } else {
            // Exact t-value: |beta| / (sqrt(ms_res * xtx_jj)) == |effect| / (2 * sqrt(ms_res * xtx_jj))
            let se_eff = 2.0 * (sol.ms_res * r.xtx_jj).sqrt();
            if se_eff > EPS_ZERO {
                r.abs_effect / se_eff
            } else {
                0.0
            }
        };

        let exceeds_t = !r.is_aliased && t_limit.is_finite() && std_eff > t_limit;
        let exceeds_bonf = !r.is_aliased && bonferroni_limit.is_finite() && std_eff > bonferroni_limit;

        effects.push(FactorialEffectRow {
            term: r.term,
            label: r.label,
            effect: r.effect,
            abs_effect: r.abs_effect,
            std_effect: std_eff,
            ss: r.ss,
            percent_contribution: pct,
            half_normal_prob: half_probs[idx],
            half_normal_z: half_zs[idx],
            normal_prob: full_probs[idx],
            normal_z: full_zs[idx],
            is_positive: r.effect >= 0.0,
            exceeds_t_limit: exceeds_t,
            exceeds_bonferroni: exceeds_bonf,
            is_aliased: r.is_aliased,
        });
    }

    Ok(FactorialEffectsReport {
        response_name: table.responses[response_index].name.clone(),
        transform,
        alpha,
        n_obs: n,
        effects,
        pse,
        me,
        sme,
        t_limit,
        bonferroni_limit,
        error_df,
        using_lenth,
        aliased_terms,
    })
}

// ============================================================================
// 4. Automatic Model Reduction with Hierarchy (`reduce_model`)
// ============================================================================

fn canonicalize_terms(terms: &[ModelTerm]) -> Vec<ModelTerm> {
    let mut out = Vec::with_capacity(terms.len());
    for t in terms {
        if !out.contains(t) {
            out.push(t.clone());
        }
    }
    out.sort_by(|a, b| {
        a.total_degree()
            .cmp(&b.total_degree())
            .then_with(|| a.powers.cmp(&b.powers))
    });
    out
}

fn is_term_removable(term: &ModelTerm, active_terms: &[ModelTerm], maintain_hierarchy: bool) -> bool {
    if !maintain_hierarchy {
        return true;
    }
    !active_terms.iter().any(|other| term.is_parent_of(other))
}

fn terms_to_add_with_hierarchy(
    candidate: &ModelTerm,
    active_terms: &[ModelTerm],
    maintain_hierarchy: bool,
) -> Vec<ModelTerm> {
    let mut added = Vec::new();
    if maintain_hierarchy {
        for anc in candidate.all_ancestors() {
            if !active_terms.contains(&anc) && !added.contains(&anc) {
                added.push(anc);
            }
        }
    }
    if !active_terms.contains(candidate) && !added.contains(candidate) {
        added.push(candidate.clone());
    }
    added
}

struct SubsetEval {
    indep_cols: Vec<usize>,
    all_indep: bool,
    ss_res: f64,
    rank: usize,
    df_res: usize,
    ms_res: f64,
    df_model: usize,
    r_squared: f64,
    adj_r_squared: f64,
    aicc: f64,
    bic: f64,
}

struct ReductionContext {
    enc: EncodedDesign,
    term_to_idx: HashMap<ModelTerm, usize>,
    y: Vec<f64>,
    n: usize,
    ss_res_blocks: f64,
    rank_blocks: usize,
}

impl ReductionContext {
    fn new(
        table: &DesignTable,
        base_config: &AnalysisConfig,
        all_terms: &[ModelTerm],
    ) -> DoeResult<Self> {
        if base_config.response_index >= table.responses.len() {
            return Err(DoeError::InvalidInput(format!(
                "Response index {} out of range (table has {} responses)",
                base_config.response_index,
                table.responses.len()
            )));
        }
        if !(base_config.alpha > 0.0 && base_config.alpha < 1.0) {
            return Err(DoeError::InvalidInput(format!(
                "Significance level alpha must be in (0, 1), got {}",
                base_config.alpha
            )));
        }

        let enc = build_design_matrix(
            table,
            all_terms,
            Some(base_config.response_index),
            base_config.include_blocks,
            base_config.include_curvature,
        )?;

        let y_raw: Vec<f64> = enc
            .active_row_indices
            .iter()
            .map(|&idx| table.rows[idx].responses[base_config.response_index].unwrap())
            .collect();
        let y = transform_vector(&y_raw, base_config.transform)?;
        let n = y.len();
        if n < 2 {
            return Err(DoeError::InsufficientData(
                "ANOVA requires at least 2 active observations".into(),
            ));
        }

        let y_mean = mean(&y);
        let ss_total: f64 = y.iter().map(|&yi| (yi - y_mean).powi(2)).sum();

        let (ss_res_blocks, rank_blocks) = if !enc.block_col_indices.is_empty() {
            let mut cols_ib = Vec::with_capacity(1 + enc.block_col_indices.len());
            cols_ib.push(0);
            cols_ib.extend_from_slice(&enc.block_col_indices);
            let indep_ib = independent_subset_columns(&enc.x, &cols_ib, ALIAS_TOL);
            if indep_ib.len() > 1 {
                fit_ols_ss_only_cols(&enc.x, &indep_ib, &y)?
            } else {
                (ss_total, 1usize)
            }
        } else {
            (ss_total, 1usize)
        };

        let mut term_to_idx = HashMap::with_capacity(all_terms.len());
        for (ti, term) in all_terms.iter().enumerate() {
            term_to_idx.insert(term.clone(), ti);
        }

        Ok(Self {
            enc,
            term_to_idx,
            y,
            n,
            ss_res_blocks,
            rank_blocks,
        })
    }

    fn build_subset_cols(&self, terms: &[ModelTerm]) -> Vec<usize> {
        let mut cols = Vec::with_capacity(1 + self.enc.block_col_indices.len() + terms.len() + 1);
        cols.push(0);
        cols.extend_from_slice(&self.enc.block_col_indices);
        for term in terms {
            if let Some(&ti) = self.term_to_idx.get(term) {
                cols.extend_from_slice(&self.enc.term_col_indices[ti]);
            }
        }
        if let Some(ci) = self.enc.curvature_col_index {
            cols.push(ci);
        }
        cols
    }

    fn eval_subset(&self, terms: &[ModelTerm], known_all_indep: bool) -> DoeResult<SubsetEval> {
        let cols = self.build_subset_cols(terms);
        let (indep_cols, all_indep) = if known_all_indep {
            (cols, true)
        } else {
            let total = cols.len();
            let indep = independent_subset_columns(&self.enc.x, &cols, ALIAS_TOL);
            let all = indep.len() == total;
            (indep, all)
        };

        let (ss_res, rank) = fit_ols_ss_only_cols(&self.enc.x, &indep_cols, &self.y)?;
        let (ss_res_model, rank_model) = if let Some(ci) = self.enc.curvature_col_index {
            if indep_cols.contains(&ci) {
                let cols_no_curv: Vec<usize> =
                    indep_cols.iter().copied().filter(|&c| c != ci).collect();
                fit_ols_ss_only_cols(&self.enc.x, &cols_no_curv, &self.y)?
            } else {
                (ss_res, rank)
            }
        } else {
            (ss_res, rank)
        };

        let ss_model = (self.ss_res_blocks - ss_res_model).max(0.0);
        let df_model = rank_model.saturating_sub(self.rank_blocks);
        let df_res = self.n.saturating_sub(rank);
        let ms_res = if df_res > 0 {
            ss_res / df_res as f64
        } else {
            f64::NAN
        };
        let (r_squared, adj_r_squared, _, _, aicc, bic) =
            compute_r2_and_ic(self.n, rank, ss_model, df_model, ss_res, df_res, ms_res);

        Ok(SubsetEval {
            indep_cols,
            all_indep,
            ss_res,
            rank,
            df_res,
            ms_res,
            df_model,
            r_squared,
            adj_r_squared,
            aicc,
            bic,
        })
    }
}

fn score_for_criterion(eval: &SubsetEval, criterion: SelectionCriterion) -> f64 {
    let v = match criterion {
        SelectionCriterion::AICc => eval.aicc,
        SelectionCriterion::BIC => eval.bic,
        SelectionCriterion::PValue => f64::NAN,
    };
    if v.is_finite() {
        v
    } else {
        f64::INFINITY
    }
}

fn partial_f_p_for_addition(base: &SubsetEval, expanded: &SubsetEval) -> Option<f64> {
    let df_gain = expanded.df_model.saturating_sub(base.df_model);
    if df_gain == 0 || expanded.df_res == 0 {
        return None;
    }
    let ss_gain = (base.ss_res - expanded.ss_res).max(0.0);
    let ms_gain = ss_gain / df_gain as f64;
    let (_, p) = compute_f_and_p(ms_gain, df_gain, expanded.ms_res, expanded.df_res);
    p
}

/// Automatically select/reduce model terms via `Backward`, `Forward`, or `Stepwise`
/// using `PValue`, `AICc`, or `BIC` while strictly respecting polynomial hierarchy when enabled.
#[allow(clippy::too_many_arguments)]
pub fn reduce_model(
    table: &DesignTable,
    base_config: &AnalysisConfig,
    candidate_terms: &[ModelTerm],
    method: SelectionMethod,
    criterion: SelectionCriterion,
    p_enter: f64,
    p_remove: f64,
    maintain_hierarchy: bool,
) -> DoeResult<ModelReductionResult> {
    for t in candidate_terms {
        validate_term(&table.factors, t)?;
    }
    if !(p_enter > 0.0 && p_enter < 1.0) || !(p_remove > 0.0 && p_remove < 1.0) {
        return Err(DoeError::InvalidInput(
            "p_enter and p_remove must both be in (0, 1)".into(),
        ));
    }

    let candidates = canonicalize_terms(candidate_terms);
    let mut steps: Vec<ReductionStep> = Vec::new();
    let mut step_no = 0usize;

    let mut current: Vec<ModelTerm> = match method {
        SelectionMethod::Manual => {
            let mut t = canonicalize_terms(&base_config.terms);
            if maintain_hierarchy {
                t = enforce_hierarchy(&t);
            }
            let mut final_cfg = base_config.clone();
            final_cfg.terms = t.clone();
            let report = analyze_anova(table, &final_cfg)?;
            return Ok(ModelReductionResult {
                method,
                criterion,
                maintain_hierarchy,
                selected_terms: t,
                steps,
                report,
            });
        }
        SelectionMethod::Backward => {
            if maintain_hierarchy {
                enforce_hierarchy(&candidates)
            } else {
                candidates.clone()
            }
        }
        SelectionMethod::Forward | SelectionMethod::Stepwise => Vec::new(),
    };

    let all_terms = canonicalize_terms(&if maintain_hierarchy {
        enforce_hierarchy(&candidates)
    } else {
        candidates.clone()
    });
    let ctx = ReductionContext::new(table, base_config, &all_terms)?;
    let mut cur_eval = ctx.eval_subset(&current, false)?;

    let max_iters = candidates.len() * 4 + 32;
    let mut visited: HashSet<Vec<ModelTerm>> = HashSet::new();
    visited.insert(current.clone());

    // Helper closure for one backward removal step; returns true if a term was removed.
    let try_backward_step = |current: &mut Vec<ModelTerm>,
                             cur_eval: &mut SubsetEval,
                             steps: &mut Vec<ReductionStep>,
                             step_no: &mut usize,
                             visited: &mut HashSet<Vec<ModelTerm>>,
                             check_visited: bool|
     -> DoeResult<bool> {
        if current.is_empty() {
            return Ok(false);
        }

        // First drop any completely aliased removable leaf term cleanly
        if !cur_eval.all_indep || cur_eval.rank < cur_eval.indep_cols.len() {
            let indep_set: HashSet<usize> = cur_eval.indep_cols.iter().copied().collect();
            for (ti, term) in current.iter().enumerate() {
                if !is_term_removable(term, current, maintain_hierarchy) {
                    continue;
                }
                let orig_tcols = &ctx.enc.term_col_indices[ctx.term_to_idx[term]];
                let active_tcols: Vec<usize> = orig_tcols
                    .iter()
                    .copied()
                    .filter(|c| indep_set.contains(c))
                    .collect();
                let is_zero_df_aliased = if active_tcols.is_empty() {
                    true
                } else if active_tcols.len() < orig_tcols.len()
                    && cur_eval.rank < cur_eval.indep_cols.len()
                {
                    let cols_without: Vec<usize> = cur_eval
                        .indep_cols
                        .iter()
                        .copied()
                        .filter(|c| !active_tcols.contains(c))
                        .collect();
                    let (_, rank_without) =
                        fit_ols_ss_only_cols(&ctx.enc.x, &cols_without, &ctx.y)?;
                    cur_eval.rank.saturating_sub(rank_without) == 0
                } else {
                    false
                };
                if is_zero_df_aliased {
                    let mut next = current.clone();
                    let removed = next.remove(ti);
                    next = canonicalize_terms(&next);
                    if !check_visited || !visited.contains(&next) {
                        let next_eval = ctx.eval_subset(&next, false)?;
                        *step_no += 1;
                        steps.push(ReductionStep {
                            step: *step_no,
                            action: ReductionAction::Removed,
                            terms_affected: vec![removed.label(&table.factors)],
                            criterion_value: 1.0,
                            r_squared: next_eval.r_squared,
                            adj_r_squared: next_eval.adj_r_squared,
                            aicc: next_eval.aicc,
                            bic: next_eval.bic,
                        });
                        *current = next.clone();
                        *cur_eval = next_eval;
                        visited.insert(next);
                        return Ok(true);
                    }
                }
            }
        }

        match criterion {
            SelectionCriterion::PValue => {
                if cur_eval.df_res == 0 {
                    return Ok(false);
                }

                let removable: Vec<usize> = (0..current.len())
                    .filter(|&ti| is_term_removable(&current[ti], current, maintain_hierarchy))
                    .collect();
                if removable.is_empty() {
                    return Ok(false);
                }

                let mut pos_by_col: Vec<Option<usize>> = vec![None; ctx.enc.x.cols];
                for (pos, &orig_col) in cur_eval.indep_cols.iter().enumerate() {
                    pos_by_col[orig_col] = Some(pos);
                }

                let mut single_col_removable = 0usize;
                for &ti in &removable {
                    let orig_tcols = &ctx.enc.term_col_indices[ctx.term_to_idx[&current[ti]]];
                    let active_cnt = orig_tcols
                        .iter()
                        .filter(|&&c| pos_by_col[c].is_some())
                        .count();
                    if active_cnt == 1 {
                        single_col_removable += 1;
                    }
                }

                // When full-rank with >= 2 removable 1-df terms, compute a single QR `fit_ols`
                // and obtain exact Type III SS = beta_j^2 / ((X^T X)^-1)_{jj} in O(1) per term.
                let sol_full_opt = if cur_eval.rank == cur_eval.indep_cols.len()
                    && single_col_removable >= 2
                {
                    let x_sub = ctx.enc.x.select_cols(&cur_eval.indep_cols);
                    Some(fit_ols(&x_sub, &ctx.y)?)
                } else {
                    None
                };

                let (base_ss_res, base_rank, base_df_res, base_ms_res) = match &sol_full_opt {
                    Some(sol) => (sol.ss_res, sol.rank, sol.df_res, sol.ms_res),
                    None => (
                        cur_eval.ss_res,
                        cur_eval.rank,
                        cur_eval.df_res,
                        cur_eval.ms_res,
                    ),
                };

                let mut worst: Option<(usize, f64)> = None;
                for &ti in &removable {
                    let orig_tcols = &ctx.enc.term_col_indices[ctx.term_to_idx[&current[ti]]];
                    let active_tcols: Vec<usize> = orig_tcols
                        .iter()
                        .copied()
                        .filter(|&c| pos_by_col[c].is_some())
                        .collect();
                    if active_tcols.is_empty() {
                        continue;
                    }

                    let (ss_t, df_t) = if let Some(ref sol) = sol_full_opt {
                        if sol.rank == cur_eval.indep_cols.len() && active_tcols.len() == 1 {
                            let pos = pos_by_col[active_tcols[0]].unwrap();
                            let xtx_jj = sol.xtx_pinv.get(pos, pos);
                            if xtx_jj > EPS_ZERO && xtx_jj.is_finite() {
                                let b = sol.beta[pos];
                                ((b * b) / xtx_jj, 1usize)
                            } else {
                                let cols_without: Vec<usize> = cur_eval
                                    .indep_cols
                                    .iter()
                                    .copied()
                                    .filter(|c| !active_tcols.contains(c))
                                    .collect();
                                let (ss_without, rank_without) =
                                    fit_ols_ss_only_cols(&ctx.enc.x, &cols_without, &ctx.y)?;
                                (
                                    (ss_without - base_ss_res).max(0.0),
                                    base_rank.saturating_sub(rank_without),
                                )
                            }
                        } else {
                            let cols_without: Vec<usize> = cur_eval
                                .indep_cols
                                .iter()
                                .copied()
                                .filter(|c| !active_tcols.contains(c))
                                .collect();
                            let (ss_without, rank_without) =
                                fit_ols_ss_only_cols(&ctx.enc.x, &cols_without, &ctx.y)?;
                            (
                                (ss_without - base_ss_res).max(0.0),
                                base_rank.saturating_sub(rank_without),
                            )
                        }
                    } else {
                        let cols_without: Vec<usize> = cur_eval
                            .indep_cols
                            .iter()
                            .copied()
                            .filter(|c| !active_tcols.contains(c))
                            .collect();
                        let (ss_without, rank_without) =
                            fit_ols_ss_only_cols(&ctx.enc.x, &cols_without, &ctx.y)?;
                        (
                            (ss_without - base_ss_res).max(0.0),
                            base_rank.saturating_sub(rank_without),
                        )
                    };

                    let ms_t = if df_t > 0 { ss_t / df_t as f64 } else { f64::NAN };
                    let (_, p_opt) = compute_f_and_p(ms_t, df_t, base_ms_res, base_df_res);
                    if let Some(p_val) = p_opt {
                        if worst.map_or(true, |(_, wp)| p_val > wp) {
                            worst = Some((ti, p_val));
                        }
                    }
                }
                if let Some((ti, max_p)) = worst {
                    if max_p > p_remove {
                        let mut next = current.clone();
                        let removed = next.remove(ti);
                        next = canonicalize_terms(&next);
                        if !check_visited || !visited.contains(&next) {
                            let next_eval = ctx.eval_subset(&next, cur_eval.all_indep)?;
                            *step_no += 1;
                            steps.push(ReductionStep {
                                step: *step_no,
                                action: ReductionAction::Removed,
                                terms_affected: vec![removed.label(&table.factors)],
                                criterion_value: max_p,
                                r_squared: next_eval.r_squared,
                                adj_r_squared: next_eval.adj_r_squared,
                                aicc: next_eval.aicc,
                                bic: next_eval.bic,
                            });
                            *current = next.clone();
                            *cur_eval = next_eval;
                            visited.insert(next);
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            }
            SelectionCriterion::AICc | SelectionCriterion::BIC => {
                let cur_score = score_for_criterion(cur_eval, criterion);
                let mut best: Option<(usize, f64, Vec<ModelTerm>, SubsetEval)> = None;
                for (ti, term) in current.iter().enumerate() {
                    if !is_term_removable(term, current, maintain_hierarchy) {
                        continue;
                    }
                    let mut trial = current.clone();
                    trial.remove(ti);
                    trial = canonicalize_terms(&trial);
                    if check_visited && visited.contains(&trial) {
                        continue;
                    }
                    if let Ok(trial_eval) = ctx.eval_subset(&trial, cur_eval.all_indep) {
                        let score = score_for_criterion(&trial_eval, criterion);
                        let improves = if cur_score.is_infinite() {
                            score.is_finite()
                        } else {
                            score < cur_score - 1e-9
                        };
                        if improves && best.as_ref().map_or(true, |b| score < b.1) {
                            best = Some((ti, score, trial, trial_eval));
                        }
                    }
                }
                if let Some((ti, score, next, next_eval)) = best {
                    let removed_lbl = current[ti].label(&table.factors);
                    *step_no += 1;
                    steps.push(ReductionStep {
                        step: *step_no,
                        action: ReductionAction::Removed,
                        terms_affected: vec![removed_lbl],
                        criterion_value: score,
                        r_squared: next_eval.r_squared,
                        adj_r_squared: next_eval.adj_r_squared,
                        aicc: next_eval.aicc,
                        bic: next_eval.bic,
                    });
                    *current = next.clone();
                    *cur_eval = next_eval;
                    visited.insert(next);
                    return Ok(true);
                }
                Ok(false)
            }
        }
    };

    // Helper closure for one forward addition step; returns true if terms were added.
    let try_forward_step = |current: &mut Vec<ModelTerm>,
                            cur_eval: &mut SubsetEval,
                            steps: &mut Vec<ReductionStep>,
                            step_no: &mut usize,
                            visited: &mut HashSet<Vec<ModelTerm>>,
                            check_visited: bool|
     -> DoeResult<bool> {
        let cur_score = score_for_criterion(cur_eval, criterion);

        match criterion {
            SelectionCriterion::PValue => {
                // Tuple: (p_gain, num_added, ss_res, added_terms, trial_terms, trial_eval)
                let mut best: Option<(f64, usize, f64, Vec<ModelTerm>, Vec<ModelTerm>, SubsetEval)> =
                    None;
                for cand in &candidates {
                    if current.contains(cand) {
                        continue;
                    }
                    let added = terms_to_add_with_hierarchy(cand, current, maintain_hierarchy);
                    if added.is_empty() {
                        continue;
                    }
                    let mut trial = current.clone();
                    trial.extend(added.iter().cloned());
                    trial = canonicalize_terms(&trial);
                    if check_visited && visited.contains(&trial) {
                        continue;
                    }
                    if let Ok(trial_eval) = ctx.eval_subset(&trial, false) {
                        if let Some(p_gain) = partial_f_p_for_addition(cur_eval, &trial_eval) {
                            let n_add = added.len();
                            let ss_res = trial_eval.ss_res;
                            let is_better = match &best {
                                None => true,
                                Some((bp, bn, bss, _, _, _)) => {
                                    (p_gain < *bp - 1e-12)
                                        || ((p_gain - *bp).abs() <= 1e-12
                                            && (n_add < *bn || (n_add == *bn && ss_res < *bss)))
                                }
                            };
                            if is_better {
                                best = Some((p_gain, n_add, ss_res, added, trial, trial_eval));
                            }
                        }
                    }
                }
                if let Some((p_gain, _, _, added, next, next_eval)) = best {
                    if p_gain < p_enter {
                        let lbls: Vec<String> =
                            added.iter().map(|t| t.label(&table.factors)).collect();
                        *step_no += 1;
                        steps.push(ReductionStep {
                            step: *step_no,
                            action: ReductionAction::Added,
                            terms_affected: lbls,
                            criterion_value: p_gain,
                            r_squared: next_eval.r_squared,
                            adj_r_squared: next_eval.adj_r_squared,
                            aicc: next_eval.aicc,
                            bic: next_eval.bic,
                        });
                        *current = next.clone();
                        *cur_eval = next_eval;
                        visited.insert(next);
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            SelectionCriterion::AICc | SelectionCriterion::BIC => {
                let mut best: Option<(f64, usize, Vec<ModelTerm>, Vec<ModelTerm>, SubsetEval)> =
                    None;
                for cand in &candidates {
                    if current.contains(cand) {
                        continue;
                    }
                    let added = terms_to_add_with_hierarchy(cand, current, maintain_hierarchy);
                    if added.is_empty() {
                        continue;
                    }
                    let mut trial = current.clone();
                    trial.extend(added.iter().cloned());
                    trial = canonicalize_terms(&trial);
                    if check_visited && visited.contains(&trial) {
                        continue;
                    }
                    if let Ok(trial_eval) = ctx.eval_subset(&trial, false) {
                        // Ignore aliased additions that contribute 0 model df
                        if trial_eval.df_model <= cur_eval.df_model {
                            continue;
                        }
                        let score = score_for_criterion(&trial_eval, criterion);
                        let improves = if cur_score.is_infinite() {
                            score.is_finite()
                        } else {
                            score < cur_score - 1e-9
                        };
                        if improves {
                            let n_add = added.len();
                            let is_better = match &best {
                                None => true,
                                Some((bs, bn, _, _, _)) => {
                                    (score < *bs - 1e-9)
                                        || ((score - *bs).abs() <= 1e-9 && n_add < *bn)
                                }
                            };
                            if is_better {
                                best = Some((score, n_add, added, trial, trial_eval));
                            }
                        }
                    }
                }
                if let Some((score, _, added, next, next_eval)) = best {
                    let lbls: Vec<String> = added.iter().map(|t| t.label(&table.factors)).collect();
                    *step_no += 1;
                    steps.push(ReductionStep {
                        step: *step_no,
                        action: ReductionAction::Added,
                        terms_affected: lbls,
                        criterion_value: score,
                        r_squared: next_eval.r_squared,
                        adj_r_squared: next_eval.adj_r_squared,
                        aicc: next_eval.aicc,
                        bic: next_eval.bic,
                    });
                    *current = next.clone();
                    *cur_eval = next_eval;
                    visited.insert(next);
                    return Ok(true);
                }
                Ok(false)
            }
        }
    };

    match method {
        SelectionMethod::Backward => {
            for _ in 0..max_iters {
                if !try_backward_step(
                    &mut current,
                    &mut cur_eval,
                    &mut steps,
                    &mut step_no,
                    &mut visited,
                    false,
                )? {
                    break;
                }
            }
        }
        SelectionMethod::Forward => {
            for _ in 0..max_iters {
                if !try_forward_step(
                    &mut current,
                    &mut cur_eval,
                    &mut steps,
                    &mut step_no,
                    &mut visited,
                    false,
                )? {
                    break;
                }
            }
        }
        SelectionMethod::Stepwise => {
            for _ in 0..max_iters {
                let added = try_forward_step(
                    &mut current,
                    &mut cur_eval,
                    &mut steps,
                    &mut step_no,
                    &mut visited,
                    true,
                )?;
                let mut removed_any = false;
                while try_backward_step(
                    &mut current,
                    &mut cur_eval,
                    &mut steps,
                    &mut step_no,
                    &mut visited,
                    true,
                )? {
                    removed_any = true;
                    if step_no >= max_iters {
                        break;
                    }
                }
                if (!added && !removed_any) || step_no >= max_iters {
                    break;
                }
            }
        }
        SelectionMethod::Manual => unreachable!(),
    }

    current = canonicalize_terms(&current);
    let mut final_cfg = base_config.clone();
    final_cfg.terms = current.clone();
    let report = analyze_anova(table, &final_cfg)?;

    Ok(ModelReductionResult {
        method,
        criterion,
        maintain_hierarchy,
        selected_terms: current,
        steps,
        report,
    })
}

// ============================================================================
// 5. Post-Hoc Multiple Comparisons (`compute_post_hoc`)
// ============================================================================

fn letter_name(index: usize) -> String {
    let mut n = index + 1;
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        chars.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    chars.into_iter().rev().collect()
}

/// Piepho (2004) Insert-Absorb algorithm for Compact Letter Display (CLD).
/// Two levels share a letter if and only if they are NOT significantly different.
fn compute_compact_letter_display(means: &[f64], sig_matrix: &[Vec<bool>]) -> Vec<String> {
    let k = means.len();
    if k == 0 {
        return Vec::new();
    }
    if k == 1 {
        return vec!["a".to_string()];
    }

    // Sort levels descending by mean so letter 'a' corresponds to the highest mean
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|&a, &b| means[b].total_cmp(&means[a]));

    // Start with a single group containing all k levels
    let mut cols: Vec<Vec<bool>> = vec![vec![true; k]];

    for i in 0..k {
        for j in (i + 1)..k {
            if sig_matrix[order[i]][order[j]] {
                let mut next_cols: Vec<Vec<bool>> = Vec::with_capacity(cols.len() + 2);
                for col in cols {
                    if col[i] && col[j] {
                        let mut c1 = col.clone();
                        c1[j] = false;
                        let mut c2 = col;
                        c2[i] = false;
                        next_cols.push(c1);
                        next_cols.push(c2);
                    } else {
                        next_cols.push(col);
                    }
                }
                // Absorb: remove any column that is a subset of another column
                let mut kept: Vec<Vec<bool>> = Vec::with_capacity(next_cols.len());
                for (a_idx, a) in next_cols.iter().enumerate() {
                    let is_absorbed = next_cols.iter().enumerate().any(|(b_idx, b)| {
                        if a_idx == b_idx {
                            return false;
                        }
                        let subset = (0..k).all(|r| !a[r] || b[r]);
                        if !subset {
                            return false;
                        }
                        let equal = a == b;
                        if equal {
                            b_idx < a_idx
                        } else {
                            true
                        }
                    });
                    if !is_absorbed {
                        kept.push(a.clone());
                    }
                }
                cols = kept;
            }
        }
    }

    // Order columns nicely from top (highest mean) to bottom
    cols.sort_by_key(|col| {
        let first = col.iter().position(|&b| b).unwrap_or(k);
        let last = col.iter().rposition(|&b| b).unwrap_or(0);
        (first, last)
    });

    let mut out = vec![String::new(); k];
    for (col_idx, col) in cols.iter().enumerate() {
        let letter = letter_name(col_idx);
        for r in 0..k {
            if col[r] {
                out[order[r]].push_str(&letter);
            }
        }
    }
    out
}

fn median_slice(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return f64::NAN;
    }
    let mut sorted = vals.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        0.5 * (sorted[n / 2 - 1] + sorted[n / 2])
    }
}

fn sample_variance(vals: &[f64]) -> f64 {
    let n = vals.len();
    if n < 2 {
        return f64::NAN;
    }
    let m = mean(vals);
    let ss: f64 = vals.iter().map(|&v| (v - m).powi(2)).sum();
    ss / (n - 1) as f64
}

fn welch_satterthwaite_df(var_a: f64, n_a: usize, var_b: f64, n_b: usize) -> f64 {
    let va = var_a / n_a as f64;
    let vb = var_b / n_b as f64;
    let v_sum = va + vb;
    if v_sum <= EPS_ZERO {
        return (n_a + n_b).saturating_sub(2) as f64;
    }
    let denom = (va * va) / (n_a - 1) as f64 + (vb * vb) / (n_b - 1) as f64;
    if denom <= EPS_ZERO {
        return (n_a + n_b).saturating_sub(2) as f64;
    }
    (v_sum * v_sum) / denom
}

/// Compute Brown-Forsythe (median-centered Levene's) Test and Bartlett's Test
/// for homogeneity of variance across groups with at least 2 observations each.
/// Returns `None` if fewer than 2 groups have `>= 2` observations.
pub fn compute_variance_homogeneity(
    groups: &[&[f64]],
    alpha: f64,
) -> Option<VarianceHomogeneityReport> {
    let valid: Vec<&[f64]> = groups.iter().copied().filter(|g| g.len() >= 2).collect();
    let k = valid.len();
    if k < 2 {
        return None;
    }
    let n_total: usize = valid.iter().map(|g| g.len()).sum();
    if n_total <= k {
        return None;
    }

    let df1 = (k - 1) as f64;
    let df2 = (n_total - k) as f64;

    // 1. Brown-Forsythe Levene's test: One-Way ANOVA on z_{gj} = |y_{gj} - median_g|
    let mut z_groups: Vec<Vec<f64>> = Vec::with_capacity(k);
    let mut z_means: Vec<f64> = Vec::with_capacity(k);
    let mut z_grand_sum = 0.0;
    for g in &valid {
        let med = median_slice(g);
        let z: Vec<f64> = g.iter().map(|&y| (y - med).abs()).collect();
        let zm = mean(&z);
        z_grand_sum += z.iter().sum::<f64>();
        z_means.push(zm);
        z_groups.push(z);
    }
    let z_grand = z_grand_sum / n_total as f64;

    let mut ss_between = 0.0;
    let mut ss_within = 0.0;
    for (z, &zm) in z_groups.iter().zip(z_means.iter()) {
        let d_b = zm - z_grand;
        ss_between += z.len() as f64 * d_b * d_b;
        for &zij in z {
            let d_w = zij - zm;
            ss_within += d_w * d_w;
        }
    }

    let (levene_bf_f, levene_bf_p) = if ss_within <= EPS_ZERO {
        if ss_between <= 1e-24 {
            (0.0, 1.0)
        } else {
            (f64::INFINITY, 0.0)
        }
    } else {
        let f_val = ((df2 / df1) * (ss_between / ss_within)).max(0.0);
        (f_val, f_sf(f_val, df1, df2))
    };

    // 2. Bartlett's test for homogeneity of variance
    let mut ss_pooled_num = 0.0;
    let mut sum_inv_df = 0.0;
    let mut group_vars: Vec<(f64, f64)> = Vec::with_capacity(k);
    let mut any_zero_var = false;
    for g in &valid {
        let m = mean(g);
        let ss_g: f64 = g.iter().map(|&y| (y - m).powi(2)).sum();
        let df_g = (g.len() - 1) as f64;
        let s2_g = ss_g / df_g;
        if s2_g <= EPS_ZERO {
            any_zero_var = true;
        }
        ss_pooled_num += ss_g;
        sum_inv_df += 1.0 / df_g;
        group_vars.push((df_g, s2_g));
    }
    let s2_pooled = ss_pooled_num / df2;
    let bartlett_df = df1;
    let (bartlett_chi2, bartlett_p) = if s2_pooled <= EPS_ZERO {
        (0.0, 1.0)
    } else if any_zero_var {
        (f64::INFINITY, 0.0)
    } else {
        let sum_df_ln_s2: f64 = group_vars
            .iter()
            .map(|&(df_g, s2_g)| df_g * s2_g.ln())
            .sum();
        let m_stat = df2 * s2_pooled.ln() - sum_df_ln_s2;
        let c_corr = 1.0 + (1.0 / (3.0 * bartlett_df)) * (sum_inv_df - 1.0 / df2);
        let b_stat = (m_stat / c_corr).max(0.0);
        (b_stat, chi2_sf(b_stat, bartlett_df))
    };

    let equal_variances_assumed = levene_bf_p.is_nan() || levene_bf_p >= alpha;
    let f_str = if levene_bf_f.is_finite() {
        format!("{:.3}", levene_bf_f)
    } else {
        "∞".to_string()
    };
    let b_str = if bartlett_chi2.is_finite() {
        format!("{:.3}", bartlett_chi2)
    } else {
        "∞".to_string()
    };
    let (message_en, message_th) = if equal_variances_assumed {
        (
            format!(
                "Equal variances assumed (Brown-Forsythe Levene F = {}, p = {:.4}; Bartlett χ² = {}, p = {:.4}). Standard pooled-variance post-hoc tests (Tukey HSD, Dunnett) are appropriate.",
                f_str, levene_bf_p, b_str, bartlett_p
            ),
            format!(
                "ความแปรปรวนของแต่ละกลุ่มไม่แตกต่างกันอย่างมีนัยสำคัญ (Brown-Forsythe Levene F = {}, p = {:.4}; Bartlett χ² = {}, p = {:.4}) เหมาะสมกับการทดสอบแบบความแปรปรวนเท่ากัน (Tukey HSD, Dunnett)",
                f_str, levene_bf_p, b_str, bartlett_p
            ),
        )
    } else {
        (
            format!(
                "Unequal variances detected (Brown-Forsythe Levene F = {}, p = {:.4} < {:.3}; Bartlett χ² = {}, p = {:.4}). Recommend Games-Howell post-hoc test.",
                f_str, levene_bf_p, alpha, b_str, bartlett_p
            ),
            format!(
                "ตรวจพบความแปรปรวนไม่เท่ากันระหว่างกลุ่ม (Brown-Forsythe Levene F = {}, p = {:.4} < {:.3}; Bartlett χ² = {}, p = {:.4}) แนะนำให้ใช้การทดสอบ Games-Howell",
                f_str, levene_bf_p, alpha, b_str, bartlett_p
            ),
        )
    };

    Some(VarianceHomogeneityReport {
        num_groups: k,
        levene_bf_f,
        levene_bf_df1: df1,
        levene_bf_df2: df2,
        levene_bf_p,
        bartlett_chi2,
        bartlett_df,
        bartlett_p,
        equal_variances_assumed,
        message_en,
        message_th,
    })
}

/// 32-point Gauss-Legendre positive nodes and weights on [-1, 1] for Dunnett's multivariate-t integral.
const DUNNETT_GL32_X: [f64; 16] = [
    0.048307665687738316,
    0.14447196158279649,
    0.23928736225213707,
    0.33186860228212765,
    0.42135127613063535,
    0.50689990893222939,
    0.58771575724076233,
    0.66304426693021520,
    0.73218211874028968,
    0.79448379596794241,
    0.84936761373256997,
    0.89632115576605212,
    0.93490607593773969,
    0.96476225558750643,
    0.98561151154526834,
    0.99726386184948156,
];

const DUNNETT_GL32_W: [f64; 16] = [
    0.096540088514727801,
    0.095638720079274859,
    0.093844399080804565,
    0.091173878695763885,
    0.087652093004403811,
    0.083311924226946755,
    0.078193895787070306,
    0.072345794108848506,
    0.065822222776361847,
    0.058684093478535547,
    0.050998059262376176,
    0.042835898022226680,
    0.034273862913021433,
    0.025392065309262059,
    0.016274394730905671,
    0.0070186100094700966,
];

/// Exact two-sided Dunnett multivariate-t CDF:
/// `P(max_{1 <= i <= m} |T_i| <= d)` with product-correlation structure
/// `Corr(T_i, T_j) = sqrt(rho_i * rho_j)` (`rho_i = n_i / (n_i + n_0)`) and `df` degrees of freedom.
fn dunnett_two_sided_cdf(d: f64, rhos: &[f64], df: f64) -> f64 {
    if d <= 0.0 {
        return 0.0;
    }
    if rhos.is_empty() || !d.is_finite() {
        return 1.0;
    }
    if df <= 0.0 || (df.is_nan()) {
        return f64::NAN;
    }
    if rhos.len() == 1 && df.is_finite() {
        return (1.0 - t_two_tailed_p(d, df)).clamp(0.0, 1.0);
    }

    let m = rhos.len();
    let mut sqrt_rhos = Vec::with_capacity(m);
    let mut inv_sqrt_1m = Vec::with_capacity(m);
    for &r in rhos {
        let rc = r.clamp(1e-12, 1.0 - 1e-12);
        sqrt_rhos.push(rc.sqrt());
        inv_sqrt_1m.push(1.0 / (1.0 - rc).sqrt());
    }

    // Inner integrand is an even function of z: integrate over z in [0, 8.5] and double.
    // Composite 32-pt GL on [0, 4.0] + [4.0, 8.5] gives 64 positive nodes (128 symmetric points).
    let mut z_nodes: Vec<(f64, f64)> = Vec::with_capacity(64);
    for &(lo, hi) in &[(0.0_f64, 4.0_f64), (4.0_f64, 8.5_f64)] {
        let mid = 0.5 * (lo + hi);
        let half = 0.5 * (hi - lo);
        for i in 0..16 {
            let dx = half * DUNNETT_GL32_X[i];
            let w = 2.0 * half * DUNNETT_GL32_W[i];
            let z1 = mid - dx;
            let z2 = mid + dx;
            z_nodes.push((z1, w * norm_pdf(z1)));
            z_nodes.push((z2, w * norm_pdf(z2)));
        }
    }

    let eval_normal = |c: f64| -> f64 {
        let mut total = 0.0;
        for &(z, w_phi) in &z_nodes {
            let mut prod = 1.0;
            for j in 0..m {
                let shift = sqrt_rhos[j] * z;
                let scale = inv_sqrt_1m[j];
                let u = (c + shift) * scale;
                let l = (-c + shift) * scale;
                // Avoid catastrophic right-tail cancellation when both u > l > 0.
                let p_j = if l > 0.0 {
                    (norm_cdf(-l) - norm_cdf(-u)).max(0.0)
                } else {
                    (norm_cdf(u) - norm_cdf(l)).max(0.0)
                };
                prod *= p_j;
                if prod == 0.0 {
                    break;
                }
            }
            total += w_phi * prod;
        }
        total.clamp(0.0, 1.0)
    };

    if !df.is_finite() || df > 5000.0 {
        return eval_normal(d);
    }

    // Outer integral over chi_df variable x = sqrt(df) * s using log-density for large-df stability.
    let half_df = 0.5 * df;
    let ln_const = (1.0 - half_df) * 2.0_f64.ln() - ln_gamma(half_df);
    let mode = (df - 1.0).max(0.0).sqrt();
    let a = (mode - 8.5).max(0.0);
    let b = mode + 8.5;
    let inv_sqrt_df = 1.0 / df.sqrt();

    let eval_chi_interval = |lo: f64, hi: f64| -> f64 {
        let mid = 0.5 * (lo + hi);
        let half = 0.5 * (hi - lo);
        let mut sum = 0.0;
        for i in 0..16 {
            let dx = half * DUNNETT_GL32_X[i];
            for &x in &[mid - dx, mid + dx] {
                if x <= 0.0 {
                    continue;
                }
                let ln_fx = ln_const + (df - 1.0) * x.ln() - 0.5 * x * x;
                if ln_fx > -60.0 {
                    let s = x * inv_sqrt_df;
                    sum += DUNNETT_GL32_W[i] * ln_fx.exp() * eval_normal(d * s);
                }
            }
        }
        half * sum
    };

    let total = if a < mode && mode < b {
        eval_chi_interval(a, mode) + eval_chi_interval(mode, b)
    } else {
        eval_chi_interval(a, b)
    };
    total.clamp(0.0, 1.0)
}

/// Exact two-sided Dunnett p-value `P(max_i |T_i| >= d)`.
fn dunnett_two_sided_sf(d: f64, rhos: &[f64], df: f64) -> f64 {
    if !d.is_finite() {
        return if d.is_sign_positive() { 0.0 } else { 1.0 };
    }
    if d <= 0.0 {
        return 1.0;
    }
    (1.0 - dunnett_two_sided_cdf(d, rhos, df)).clamp(0.0, 1.0)
}

/// Exact two-sided Dunnett critical value `d_{1 - alpha}` via safeguarded bisection
/// within the guaranteed bracket `[t(1 - alpha/2, df), t(1 - alpha/(2m), df)]`.
fn dunnett_two_sided_inv(prob: f64, rhos: &[f64], df: f64) -> f64 {
    if prob <= 0.0 {
        return 0.0;
    }
    if prob >= 1.0 {
        return f64::INFINITY;
    }
    let m = rhos.len();
    if m <= 1 {
        return t_inv(0.5 * (1.0 + prob), df);
    }
    let alpha = 1.0 - prob;
    let mut lo = t_inv(1.0 - 0.5 * alpha, df).max(0.0);
    let mut hi = t_inv(1.0 - alpha / (2.0 * m as f64), df);
    while dunnett_two_sided_cdf(lo, rhos, df) > prob && lo > 0.0 {
        lo *= 0.5;
    }
    while dunnett_two_sided_cdf(hi, rhos, df) < prob && hi < 500.0 {
        hi *= 1.5;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let c = dunnett_two_sided_cdf(mid, rhos, df);
        if (c - prob).abs() < 1e-9 || (hi - lo) < 1e-7 {
            return mid;
        }
        if c < prob {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Perform Tukey HSD (Tukey-Kramer), Fisher LSD, Bonferroni, Dunnett (vs. first level),
/// or Games-Howell post-hoc comparisons for a categoric factor in the design,
/// including homogeneity of variance diagnostics and Compact Letter Display grouping letters.
pub fn compute_post_hoc(
    table: &DesignTable,
    config: &AnalysisConfig,
    factor_index: usize,
    method: PostHocMethod,
) -> DoeResult<PostHocReport> {
    compute_post_hoc_with_control(table, config, factor_index, method, None)
}

/// Perform post-hoc multiple comparisons for a categoric factor with an optional
/// explicit `control_level` (used by `PostHocMethod::Dunnett`; defaults to the first active level).
pub fn compute_post_hoc_with_control(
    table: &DesignTable,
    config: &AnalysisConfig,
    factor_index: usize,
    method: PostHocMethod,
    control_level: Option<&str>,
) -> DoeResult<PostHocReport> {
    if config.response_index >= table.responses.len() {
        return Err(DoeError::InvalidInput(format!(
            "Response index {} out of range",
            config.response_index
        )));
    }
    if !(config.alpha > 0.0 && config.alpha < 1.0) {
        return Err(DoeError::InvalidInput(format!(
            "Significance level alpha must be in (0, 1), got {}",
            config.alpha
        )));
    }
    let factor = table.factors.get(factor_index).ok_or_else(|| {
        DoeError::InvalidInput(format!("Factor index {} out of range", factor_index))
    })?;
    let defined_levels = match &factor.kind {
        FactorType::Categoric { levels } => levels.clone(),
        FactorType::Numeric { .. } => {
            return Err(DoeError::InvalidInput(format!(
                "Factor '{}' is numeric; post-hoc comparisons require a categoric factor",
                factor.name
            )));
        }
    };
    if defined_levels.len() < 2 {
        return Err(DoeError::InvalidInput(format!(
            "Categoric factor '{}' must have at least 2 levels",
            factor.name
        )));
    }

    let enc = build_design_matrix(
        table,
        &config.terms,
        Some(config.response_index),
        config.include_blocks,
        config.include_curvature,
    )?;
    let active_rows: Vec<&RunRow> = enc
        .active_row_indices
        .iter()
        .map(|&idx| &table.rows[idx])
        .collect();
    let y_raw: Vec<f64> = active_rows
        .iter()
        .map(|r| r.responses[config.response_index].unwrap())
        .collect();
    let y = transform_vector(&y_raw, config.transform)?;

    let (indep_cols, _) = detect_column_aliases(&enc.x, ALIAS_TOL);
    let sol = fit_ols(&enc.x.select_cols(&indep_cols), &y)?;

    if sol.df_res == 0 || !sol.ms_res.is_finite() {
        return Err(DoeError::InsufficientData(
            "Post-hoc comparisons require residual degrees of freedom > 0".into(),
        ));
    }

    // Collect observed level counts and means
    let mut level_values: Vec<Vec<f64>> = vec![Vec::new(); defined_levels.len()];
    for (row_pos, row) in active_rows.iter().enumerate() {
        if let Some(lv_str) = row.factors.get(factor_index).and_then(|v| v.as_str()) {
            if let Some(lv_idx) = defined_levels.iter().position(|s| s == lv_str) {
                level_values[lv_idx].push(y[row_pos]);
            }
        }
    }

    // Retain only levels that have at least one active observation
    let present_levels: Vec<(usize, String, Vec<f64>)> = defined_levels
        .into_iter()
        .enumerate()
        .zip(level_values)
        .filter(|(_, vals)| !vals.is_empty())
        .map(|((idx, name), vals)| (idx, name, vals))
        .collect();

    let k = present_levels.len();
    if k < 2 {
        return Err(DoeError::InsufficientData(format!(
            "Factor '{}' has fewer than 2 active levels with response data",
            factor.name
        )));
    }

    // Variance homogeneity tests (Brown-Forsythe Levene's & Bartlett's)
    let group_slices: Vec<&[f64]> = present_levels
        .iter()
        .map(|(_, _, vals)| vals.as_slice())
        .collect();
    let variance_test = compute_variance_homogeneity(&group_slices, config.alpha);

    if method == PostHocMethod::GamesHowell && present_levels.iter().any(|(_, _, v)| v.len() < 2) {
        return Err(DoeError::InsufficientData(format!(
            "Games-Howell test requires at least 2 observations per level of factor '{}'",
            factor.name
        )));
    }

    let dunnett_ctrl_idx = if method == PostHocMethod::Dunnett {
        let idx = if let Some(ctrl_name) = control_level {
            present_levels
                .iter()
                .position(|(_, name, _)| name == ctrl_name)
                .ok_or_else(|| {
                    DoeError::InvalidInput(format!(
                        "Control level '{}' not found among active levels of factor '{}'",
                        ctrl_name, factor.name
                    ))
                })?
        } else {
            0
        };
        Some(idx)
    } else {
        None
    };

    // Check whether this factor's main effect is in the fitted model and non-aliased
    let main_term = ModelTerm::main(factor_index);
    let main_term_idx = config.terms.iter().position(|t| *t == main_term);
    let mut pos_by_col: BTreeMap<usize, usize> = BTreeMap::new();
    for (pos, &orig_col) in indep_cols.iter().enumerate() {
        pos_by_col.insert(orig_col, pos);
    }

    let use_model_lsm = if let Some(ti) = main_term_idx {
        let cols = &enc.term_col_indices[ti];
        !cols.is_empty()
            && cols.iter().all(|c| pos_by_col.contains_key(c))
            && pos_by_col.contains_key(&0)
    } else {
        false
    };

    // Build marginal contrast vectors x(level) in active column coordinates (when model has main effect)
    let p_act = indep_cols.len();
    let mut level_x_vecs: Vec<Vec<f64>> = Vec::with_capacity(k);
    let mut ls_means: Vec<f64> = Vec::with_capacity(k);
    let mut obs_means: Vec<f64> = Vec::with_capacity(k);
    let mut level_ses: Vec<f64> = Vec::with_capacity(k);
    let mut level_ns: Vec<usize> = Vec::with_capacity(k);
    let mut group_vars: Vec<f64> = Vec::with_capacity(k);

    for (_, lv_name, vals) in &present_levels {
        let n_i = vals.len();
        let obs_m = mean(vals);
        let var_i = sample_variance(vals);
        obs_means.push(obs_m);
        level_ns.push(n_i);
        group_vars.push(var_i);

        if use_model_lsm {
            let enc_f = encode_factor_value(factor, &FactorValue::Categoric(lv_name.clone()))?;
            let mut x_vec = vec![0.0; p_act];
            x_vec[pos_by_col[&0]] = 1.0;
            let ti = main_term_idx.unwrap();
            for &col_idx in &enc.term_col_indices[ti] {
                let col_meta = &enc.columns[col_idx];
                let pos = pos_by_col[&col_idx];
                let mut val = 1.0;
                for &(fidx, ci) in &col_meta.contrast_indices {
                    if fidx == factor_index {
                        val *= enc_f[ci];
                    }
                }
                x_vec[pos] = val;
            }
            let mu: f64 = x_vec
                .iter()
                .zip(sol.beta.iter())
                .map(|(a, b)| a * b)
                .sum();
            let v_i = sol.xtx_pinv.quad_form(&x_vec)?.max(0.0);
            ls_means.push(mu);
            if method == PostHocMethod::GamesHowell {
                level_ses.push((var_i / n_i as f64).sqrt());
            } else {
                level_ses.push((sol.ms_res * v_i).sqrt());
            }
            level_x_vecs.push(x_vec);
        } else {
            ls_means.push(obs_m);
            if method == PostHocMethod::GamesHowell {
                level_ses.push((var_i / n_i as f64).sqrt());
            } else {
                level_ses.push((sol.ms_res / n_i as f64).sqrt());
            }
            level_x_vecs.push(Vec::new());
        }
    }

    let df_res = sol.df_res;
    let df_f = df_res as f64;
    let ms_res = sol.ms_res;
    let alpha = config.alpha;
    let num_pairs = k * (k - 1) / 2;

    let contrast_se = |i: usize, j: usize| -> DoeResult<f64> {
        let v_ij = if use_model_lsm {
            let d_ij: Vec<f64> = level_x_vecs[i]
                .iter()
                .zip(level_x_vecs[j].iter())
                .map(|(a, b)| a - b)
                .collect();
            sol.xtx_pinv.quad_form(&d_ij)?.max(0.0)
        } else {
            1.0 / level_ns[i] as f64 + 1.0 / level_ns[j] as f64
        };
        Ok((ms_res * v_ij).sqrt())
    };

    let (critical_value, pairs, letters, control_level_out) = match method {
        PostHocMethod::Dunnett => {
            let ctrl_idx = dunnett_ctrl_idx.unwrap();
            let ctrl_name = present_levels[ctrl_idx].1.clone();
            let n_ctrl = level_ns[ctrl_idx] as f64;
            let rhos: Vec<f64> = (0..k)
                .filter(|&i| i != ctrl_idx)
                .map(|i| {
                    let ni = level_ns[i] as f64;
                    ni / (ni + n_ctrl)
                })
                .collect();
            let d_crit = dunnett_two_sided_inv(1.0 - alpha, &rhos, df_f);

            let mut pairs = Vec::with_capacity(k - 1);
            let mut letters = vec![String::new(); k];
            letters[ctrl_idx] = "Control".to_string();

            for i in 0..k {
                if i == ctrl_idx {
                    continue;
                }
                let diff = ls_means[i] - ls_means[ctrl_idx];
                let abs_diff = diff.abs();
                let se_diff = contrast_se(i, ctrl_idx)?;
                let t_stat = if se_diff > EPS_ZERO {
                    abs_diff / se_diff
                } else if abs_diff > 1e-15 {
                    f64::INFINITY
                } else {
                    0.0
                };
                let critical_diff = d_crit * se_diff;
                let p_value = if t_stat.is_finite() {
                    dunnett_two_sided_sf(t_stat, &rhos, df_f)
                } else {
                    0.0
                };
                let significant = p_value < alpha;
                letters[i] = if significant {
                    "B".to_string()
                } else {
                    "A".to_string()
                };

                pairs.push(PostHocPairRow {
                    level_a: present_levels[i].1.clone(),
                    level_b: ctrl_name.clone(),
                    diff,
                    std_error: se_diff,
                    t_stat,
                    q_stat: None,
                    critical_diff,
                    p_value,
                    ci_low: diff - critical_diff,
                    ci_high: diff + critical_diff,
                    significant,
                });
            }

            (d_crit, pairs, letters, Some(ctrl_name))
        }
        PostHocMethod::GamesHowell => {
            let sqrt2 = std::f64::consts::SQRT_2;
            let mut pairs = Vec::with_capacity(num_pairs);
            let mut sig_matrix = vec![vec![false; k]; k];
            let mut q_crit_sum = 0.0;

            for i in 0..k {
                for j in (i + 1)..k {
                    let diff = ls_means[i] - ls_means[j];
                    let abs_diff = diff.abs();
                    let v_sum =
                        group_vars[i] / level_ns[i] as f64 + group_vars[j] / level_ns[j] as f64;
                    let df_ij =
                        welch_satterthwaite_df(group_vars[i], level_ns[i], group_vars[j], level_ns[j]);
                    let se_diff = v_sum.max(0.0).sqrt();
                    let t_stat = if se_diff > EPS_ZERO {
                        abs_diff / se_diff
                    } else if abs_diff > 1e-15 {
                        f64::INFINITY
                    } else {
                        0.0
                    };
                    let q = if t_stat.is_finite() {
                        sqrt2 * t_stat
                    } else {
                        f64::INFINITY
                    };
                    let q_crit_ij = studentized_range_inv(1.0 - alpha, k, df_ij);
                    q_crit_sum += q_crit_ij;
                    let critical_diff = (q_crit_ij / sqrt2) * se_diff;
                    let p_value = if q.is_finite() {
                        studentized_range_sf(q, k, df_ij)
                    } else {
                        0.0
                    };
                    let significant = p_value < alpha;
                    sig_matrix[i][j] = significant;
                    sig_matrix[j][i] = significant;

                    pairs.push(PostHocPairRow {
                        level_a: present_levels[i].1.clone(),
                        level_b: present_levels[j].1.clone(),
                        diff,
                        std_error: se_diff,
                        t_stat,
                        q_stat: Some(q),
                        critical_diff,
                        p_value,
                        ci_low: diff - critical_diff,
                        ci_high: diff + critical_diff,
                        significant,
                    });
                }
            }

            let mean_q_crit = if pairs.is_empty() {
                f64::NAN
            } else {
                q_crit_sum / pairs.len() as f64
            };
            let letters = compute_compact_letter_display(&ls_means, &sig_matrix);
            (mean_q_crit, pairs, letters, None)
        }
        PostHocMethod::TukeyHsd | PostHocMethod::FisherLsd | PostHocMethod::Bonferroni => {
            let critical_value = match method {
                PostHocMethod::TukeyHsd => studentized_range_inv(1.0 - alpha, k, df_f),
                PostHocMethod::FisherLsd => t_inv(1.0 - 0.5 * alpha, df_f),
                PostHocMethod::Bonferroni => {
                    t_inv(1.0 - alpha / (2.0 * num_pairs as f64), df_f)
                }
                _ => unreachable!(),
            };

            let mut pairs = Vec::with_capacity(num_pairs);
            let mut sig_matrix = vec![vec![false; k]; k];

            for i in 0..k {
                for j in (i + 1)..k {
                    let diff = ls_means[i] - ls_means[j];
                    let abs_diff = diff.abs();

                    // Exact contrast variance: equals (1/n_i + 1/n_j) identically for One-Way & balanced designs,
                    // and exact LS-means contrast variance for unbalanced multi-way / ANCOVA models.
                    let se_diff = contrast_se(i, j)?;

                    let t_stat = if se_diff > EPS_ZERO {
                        abs_diff / se_diff
                    } else if abs_diff > 1e-15 {
                        f64::INFINITY
                    } else {
                        0.0
                    };

                    let (q_stat, critical_diff, p_value) = match method {
                        PostHocMethod::TukeyHsd => {
                            // Tukey-Kramer: q = sqrt(2) * |diff| / SE_diff, HSD = (q_crit / sqrt(2)) * SE_diff
                            let sqrt2 = std::f64::consts::SQRT_2;
                            let q = sqrt2 * t_stat;
                            let crit_diff = (critical_value / sqrt2) * se_diff;
                            let p = if q.is_finite() {
                                studentized_range_sf(q, k, df_f)
                            } else {
                                0.0
                            };
                            (Some(q), crit_diff, p)
                        }
                        PostHocMethod::FisherLsd => {
                            let crit_diff = critical_value * se_diff;
                            let p = if t_stat.is_finite() {
                                t_two_tailed_p(t_stat, df_f)
                            } else {
                                0.0
                            };
                            (None, crit_diff, p)
                        }
                        PostHocMethod::Bonferroni => {
                            let crit_diff = critical_value * se_diff;
                            let raw_p = if t_stat.is_finite() {
                                t_two_tailed_p(t_stat, df_f)
                            } else {
                                0.0
                            };
                            let p = (raw_p * num_pairs as f64).min(1.0);
                            (None, crit_diff, p)
                        }
                        _ => unreachable!(),
                    };

                    let significant = p_value < alpha;
                    sig_matrix[i][j] = significant;
                    sig_matrix[j][i] = significant;

                    pairs.push(PostHocPairRow {
                        level_a: present_levels[i].1.clone(),
                        level_b: present_levels[j].1.clone(),
                        diff,
                        std_error: se_diff,
                        t_stat,
                        q_stat,
                        critical_diff,
                        p_value,
                        ci_low: diff - critical_diff,
                        ci_high: diff + critical_diff,
                        significant,
                    });
                }
            }

            let letters = compute_compact_letter_display(&ls_means, &sig_matrix);
            (critical_value, pairs, letters, None)
        }
    };

    let t_ci_pooled = t_inv(1.0 - 0.5 * alpha, df_f);
    let mut levels = Vec::with_capacity(k);
    for i in 0..k {
        let t_ci = if method == PostHocMethod::GamesHowell {
            t_inv(1.0 - 0.5 * alpha, (level_ns[i] - 1) as f64)
        } else {
            t_ci_pooled
        };
        let half_ci = t_ci * level_ses[i];
        levels.push(PostHocLevelSummary {
            level: present_levels[i].1.clone(),
            n: level_ns[i],
            ls_mean: ls_means[i],
            observed_mean: obs_means[i],
            std_error: level_ses[i],
            ci_low: ls_means[i] - half_ci,
            ci_high: ls_means[i] + half_ci,
            grouping_letters: letters[i].clone(),
        });
    }

    Ok(PostHocReport {
        factor_index,
        factor_name: factor.name.clone(),
        response_name: table.responses[config.response_index].name.clone(),
        method,
        alpha,
        df_res,
        ms_res,
        critical_value,
        levels,
        pairs,
        variance_test,
        control_level: control_level_out,
    })
}

// ============================================================================
// Unit Tests (Classic Montgomery Textbook & Design-Expert Verifications)
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{DesignKind, ResponseDef};

    /// Montgomery Ch. 11 Example 11.1 (2-factor rotatable CCD, 13 runs, 5 center points).
    /// Time [80, 90], Temp [170, 180], alpha = sqrt(2), Yield response.
    fn montgomery_ccd_yield_table() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
            FactorDef::numeric("B", "Temp", "F", 170.0, 180.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let s2 = std::f64::consts::SQRT_2;
        let data: Vec<(f64, f64, PointType, f64)> = vec![
            (80.0, 170.0, PointType::Factorial, 76.5),
            (90.0, 170.0, PointType::Factorial, 78.0),
            (80.0, 180.0, PointType::Factorial, 77.0),
            (90.0, 180.0, PointType::Factorial, 79.5),
            (85.0 - 5.0 * s2, 175.0, PointType::Axial, 75.6),
            (85.0 + 5.0 * s2, 175.0, PointType::Axial, 78.4),
            (85.0, 175.0 - 5.0 * s2, PointType::Axial, 77.0),
            (85.0, 175.0 + 5.0 * s2, PointType::Axial, 78.5),
            (85.0, 175.0, PointType::Center, 79.9),
            (85.0, 175.0, PointType::Center, 80.3),
            (85.0, 175.0, PointType::Center, 80.0),
            (85.0, 175.0, PointType::Center, 79.7),
            (85.0, 175.0, PointType::Center, 79.8),
        ];
        let rows = data
            .into_iter()
            .enumerate()
            .map(|(i, (t, temp, pt, y))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: pt,
                factors: vec![FactorValue::Numeric(t), FactorValue::Numeric(temp)],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            })
            .collect();
        DesignTable {
            name: "Montgomery Ex 11.1".into(),
            kind: DesignKind::CentralComposite,
            factors,
            responses,
            rows,
            notes: String::new(),
        }
    }

    /// Montgomery Ch. 3 Example 3.1 (RF Power One-Way ANOVA, 4 levels x 5 replicates = 20 runs).
    fn montgomery_etch_rate_table() -> DesignTable {
        let levels = vec!["160W".into(), "180W".into(), "200W".into(), "220W".into()];
        let factors = vec![FactorDef::categoric("A", "RF Power", "W", levels.clone())];
        let responses = vec![ResponseDef::new("R1", "Etch Rate", "A/min")];
        let obs: [(&str, [f64; 5]); 4] = [
            ("160W", [575.0, 542.0, 530.0, 539.0, 570.0]),
            ("180W", [565.0, 593.0, 590.0, 579.0, 610.0]),
            ("200W", [600.0, 651.0, 610.0, 637.0, 629.0]),
            ("220W", [725.0, 700.0, 715.0, 685.0, 710.0]),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        for (lv, ys) in obs {
            for y in ys {
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Categoric(lv.into())],
                    responses: vec![Some(y)],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
        }
        DesignTable {
            name: "Montgomery Ex 3.1".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        }
    }

    /// Montgomery Ch. 6 Example 6.2 (2^4 filtration rate factorial, 16 runs).
    fn montgomery_filtration_2_4_table() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", -1.0, 1.0),
            FactorDef::numeric("B", "Pressure", "psi", -1.0, 1.0),
            FactorDef::numeric("C", "Conc", "%", -1.0, 1.0),
            FactorDef::numeric("D", "Stirring", "rpm", -1.0, 1.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Filtration Rate", "gal/hr")];
        let ys = [
            45.0, 71.0, 48.0, 65.0, 68.0, 60.0, 80.0, 65.0, 43.0, 100.0, 45.0, 104.0, 75.0, 86.0,
            70.0, 96.0,
        ];
        let mut rows = Vec::with_capacity(16);
        for (i, &y) in ys.iter().enumerate() {
            let a = if (i & 1) != 0 { 1.0 } else { -1.0 };
            let b = if (i & 2) != 0 { 1.0 } else { -1.0 };
            let c = if (i & 4) != 0 { 1.0 } else { -1.0 };
            let d = if (i & 8) != 0 { 1.0 } else { -1.0 };
            rows.push(RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: PointType::Factorial,
                factors: vec![
                    FactorValue::Numeric(a),
                    FactorValue::Numeric(b),
                    FactorValue::Numeric(c),
                    FactorValue::Numeric(d),
                ],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            });
        }
        DesignTable {
            name: "Montgomery Ex 6.2".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        }
    }

    #[test]
    fn test_montgomery_ccd_anova_and_fit_summary() {
        let table = montgomery_ccd_yield_table();
        let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let cfg = AnalysisConfig::new(0, quad_terms);
        let rep = analyze_anova(&table, &cfg).expect("CCD ANOVA should succeed");

        // Classic Montgomery Ex 11.1 textbook values:
        // b0 = 79.94, b1 = 0.995, b2 = 0.515, b12 = 0.25, b11 = -1.376, b22 = -1.001
        assert_eq!(rep.model_row.df, 5);
        assert_eq!(rep.residual_row.df, 7);
        assert_eq!(rep.total_row.df, 12);
        assert!((rep.model_row.ss + rep.residual_row.ss - rep.total_row.ss).abs() < 1e-10);
        assert!(rep.model_row.significant);
        assert!(rep.fit_stats.r_squared > 0.97);
        assert!(rep.fit_stats.adj_r_squared > 0.95);
        assert!(rep.fit_stats.pred_r_squared > 0.88);
        assert!(rep.fit_stats.adeq_precision > 15.0);

        let b0 = rep.coefficients.iter().find(|c| c.label == "Intercept").unwrap();
        assert!((b0.estimate - 79.94).abs() < 1e-3);
        let ba = rep.coefficients.iter().find(|c| c.label == "A").unwrap();
        assert!((ba.estimate - 0.995).abs() < 2e-3);
        assert!((ba.vif.unwrap() - 1.0).abs() < 1e-9);
        let ba2 = rep.coefficients.iter().find(|c| c.label == "A²").unwrap();
        assert!((ba2.estimate - (-1.376)).abs() < 5e-3);
        assert!((ba2.vif.unwrap() - (529.0 / 520.0)).abs() < 1e-6);

        // Lack of fit df = 3, Pure error df = 4, LOF not significant (p > 0.05)
        let lof = rep.lack_of_fit_row.as_ref().unwrap();
        let pe = rep.pure_error_row.as_ref().unwrap();
        assert_eq!(lof.df, 3);
        assert_eq!(pe.df, 4);
        assert!((pe.ss - 0.212).abs() < 1e-3);
        assert!(!lof.significant);

        // Fit summary must suggest Quadratic and mark Cubic as Aliased
        let fs = compute_fit_summary(&table, 0, TransformSpec::None, false).unwrap();
        assert_eq!(fs.suggested_order, ModelOrder::Quadratic);
        let cubic_row = fs
            .sequential_ss
            .iter()
            .find(|r| r.order == ModelOrder::Cubic)
            .unwrap();
        assert_eq!(cubic_row.status, FitSummaryStatus::Aliased);
    }

    #[test]
    fn test_montgomery_one_way_anova_and_tukey_hsd() {
        let table = montgomery_etch_rate_table();
        let cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let rep = analyze_anova(&table, &cfg).expect("One-Way ANOVA should succeed");

        // Montgomery Ex 3.1 exact textbook numbers:
        // SS_Trt = 66870.55, df = 3, MS = 22290.1833
        // SS_Err = 5339.20, df = 16, MS = 333.70
        // F = 66.797
        assert_eq!(rep.model_row.df, 3);
        assert_eq!(rep.residual_row.df, 16);
        assert!((rep.model_row.ss - 66870.55).abs() < 1e-2);
        assert!((rep.residual_row.ss - 5339.20).abs() < 1e-2);
        assert!((rep.residual_row.ms - 333.70).abs() < 1e-2);
        assert!((rep.model_row.f_value.unwrap() - 66.797).abs() < 5e-3);

        // Tukey HSD: all 6 pairs significant -> grouping letters a, b, c, d (220W=a, 200W=b, 180W=c, 160W=d)
        let tukey = compute_post_hoc(&table, &cfg, 0, PostHocMethod::TukeyHsd).unwrap();
        assert_eq!(tukey.levels.len(), 4);
        assert_eq!(tukey.pairs.len(), 6);
        assert!(tukey.pairs.iter().all(|p| p.significant));
        assert!((tukey.critical_value - 4.046).abs() < 0.02);

        let letter_for = |lv: &str| {
            tukey
                .levels
                .iter()
                .find(|l| l.level == lv)
                .unwrap()
                .grouping_letters
                .clone()
        };
        assert_eq!(letter_for("220W"), "a");
        assert_eq!(letter_for("200W"), "b");
        assert_eq!(letter_for("180W"), "c");
        assert_eq!(letter_for("160W"), "d");

        // Fisher LSD & Bonferroni should also work cleanly
        let lsd = compute_post_hoc(&table, &cfg, 0, PostHocMethod::FisherLsd).unwrap();
        assert!(lsd.pairs.iter().all(|p| p.significant));
        let bonf = compute_post_hoc(&table, &cfg, 0, PostHocMethod::Bonferroni).unwrap();
        assert_eq!(bonf.pairs.len(), 6);
    }

    #[test]
    fn test_montgomery_filtration_factorial_effects_and_lenth() {
        let table = montgomery_filtration_2_4_table();
        let all_terms = generate_factorial_terms(&table.factors, 4);
        assert_eq!(all_terms.len(), 15);

        let effs = compute_factorial_effects(&table, 0, TransformSpec::None, &all_terms, false, 0.05)
            .expect("Factorial effects should succeed");
        assert!(effs.using_lenth);
        assert_eq!(effs.effects.len(), 15);

        let get_eff = |lbl: &str| effs.effects.iter().find(|e| e.label == lbl).unwrap();
        // Montgomery Ex 6.2 exact textbook effects:
        assert!((get_eff("A").effect - 21.625).abs() < 1e-6);
        assert!((get_eff("C").effect - 9.875).abs() < 1e-6);
        assert!((get_eff("D").effect - 14.625).abs() < 1e-6);
        assert!((get_eff("AC").effect - (-18.125)).abs() < 1e-6);
        assert!((get_eff("AD").effect - 16.625).abs() < 1e-6);

        // Sum of % contributions equals 100% for saturated 2^4 orthogonal design
        let total_pct: f64 = effs.effects.iter().map(|e| e.percent_contribution).sum();
        assert!((total_pct - 100.0).abs() < 1e-6);

        // Lenth's ME identifies the 5 true active effects A, C, D, AC, AD!
        for active in ["A", "C", "D", "AC", "AD"] {
            assert!(
                get_eff(active).exceeds_t_limit,
                "Expected {} to exceed Lenth t_limit",
                active
            );
        }
        assert!(!get_eff("B").exceeds_t_limit);
        assert!(!get_eff("ABCD").exceeds_t_limit);
    }

    #[test]
    fn test_curvature_and_blocks_ss_partition() {
        // 2^2 factorial in 2 blocks + 4 center points (2 per block) with strong curvature and block shift
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 10.0, 20.0),
            FactorDef::numeric("B", "Time", "min", 1.0, 3.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let mut rows = Vec::new();
        let mut ord = 1;
        let corners = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
        for block in 1..=2 {
            let blk_shift = if block == 1 { -5.0 } else { 5.0 };
            for &(xa, xb) in &corners {
                let y = 50.0 + blk_shift + 4.0 * xa - 2.0 * xb + 0.1 * (ord as f64 % 3.0 - 1.0);
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block,
                    point_type: PointType::Factorial,
                    factors: vec![
                        FactorValue::Numeric(15.0 + 5.0 * xa),
                        FactorValue::Numeric(2.0 + xb),
                    ],
                    responses: vec![Some(y)],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
            for c_rep in 0..2 {
                // Strong curvature (+12 at center)
                let y = 62.0 + blk_shift + if c_rep == 0 { -0.15 } else { 0.15 };
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block,
                    point_type: PointType::Center,
                    factors: vec![FactorValue::Numeric(15.0), FactorValue::Numeric(2.0)],
                    responses: vec![Some(y)],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
        }
        let table = DesignTable {
            name: "Blocked Curvature".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        };

        let mut cfg = AnalysisConfig::new(
            0,
            vec![ModelTerm::main(0), ModelTerm::main(1), ModelTerm::interaction2(0, 1)],
        );
        cfg.include_blocks = true;
        cfg.include_curvature = true;

        let rep = analyze_anova(&table, &cfg).expect("Blocked curvature ANOVA should succeed");
        let blk = rep.block_row.as_ref().unwrap();
        let curv = rep.curvature_row.as_ref().unwrap();
        assert_eq!(blk.df, 1);
        assert_eq!(curv.df, 1);
        assert!(curv.significant);
        assert!(rep.alerts.iter().any(|a| a.code == "CURVATURE_SIGNIFICANT"));

        // Exact SS & df additive identity: Block + Model + Curvature + Residual == Total
        let ss_sum = blk.ss + rep.model_row.ss + curv.ss + rep.residual_row.ss;
        let df_sum = blk.df + rep.model_row.df + curv.df + rep.residual_row.df;
        assert!((ss_sum - rep.total_row.ss).abs() < 1e-9);
        assert_eq!(df_sum, rep.total_row.df);
    }

    #[test]
    fn test_model_reduction_hierarchy_and_selection_methods() {
        let table = montgomery_filtration_2_4_table();
        let candidates = generate_terms_for_order(&table.factors, ModelOrder::TwoFI); // 4 main + 6 2FI = 10 terms
        let cfg = AnalysisConfig::new(0, candidates.clone());

        // Backward PValue with hierarchy should retain A, C, D, AC, AD (and drop B, AB, BC, BD, CD!)
        let back = reduce_model(
            &table,
            &cfg,
            &candidates,
            SelectionMethod::Backward,
            SelectionCriterion::PValue,
            0.05,
            0.10,
            true,
        )
        .unwrap();
        assert!(crate::coding::is_hierarchical(&back.selected_terms));
        assert!(back.selected_terms.contains(&ModelTerm::main(0)));
        assert!(back.selected_terms.contains(&ModelTerm::main(2)));
        assert!(back.selected_terms.contains(&ModelTerm::main(3)));
        assert!(back.selected_terms.contains(&ModelTerm::interaction2(0, 2)));
        assert!(back.selected_terms.contains(&ModelTerm::interaction2(0, 3)));
        assert!(!back.selected_terms.contains(&ModelTerm::main(1)));

        // Forward AICc with hierarchy
        let fwd = reduce_model(
            &table,
            &cfg,
            &candidates,
            SelectionMethod::Forward,
            SelectionCriterion::AICc,
            0.05,
            0.10,
            true,
        )
        .unwrap();
        assert!(crate::coding::is_hierarchical(&fwd.selected_terms));
        assert!(fwd.selected_terms.contains(&ModelTerm::interaction2(0, 2)));
        assert!(fwd.selected_terms.contains(&ModelTerm::interaction2(0, 3)));

        // Stepwise BIC with hierarchy
        let step = reduce_model(
            &table,
            &cfg,
            &candidates,
            SelectionMethod::Stepwise,
            SelectionCriterion::BIC,
            0.05,
            0.10,
            true,
        )
        .unwrap();
        assert!(crate::coding::is_hierarchical(&step.selected_terms));
        assert!(!step.steps.is_empty());
    }

    #[test]
    fn test_mixed_numeric_categoric_actual_equations_and_ss_types() {
        // Factor A numeric [10, 30] (mid=20, half=10), Factor B categoric ["Cat1", "Cat2", "Cat3"]
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 10.0, 30.0),
            FactorDef::categoric("B", "Catalyst", "", vec!["Cat1".into(), "Cat2".into(), "Cat3".into()]),
        ];
        let responses = vec![ResponseDef::new("R1", "Conv", "%")];
        let mut rows = Vec::new();
        let mut ord = 1;
        let cats = ["Cat1", "Cat2", "Cat3"];
        let xs = [10.0, 20.0, 30.0];
        for (ci, &cat) in cats.iter().enumerate() {
            for &x_act in &xs {
                let slope = match ci {
                    0 => 0.5,
                    1 => 1.0,
                    _ => 1.5,
                };
                let intercept = match ci {
                    0 => 10.0,
                    1 => 20.0,
                    _ => 30.0,
                };
                for rep in 0..2 {
                    let noise = if rep == 0 { -0.2 } else { 0.2 };
                    let y = intercept + slope * x_act + noise;
                    rows.push(RunRow {
                        std_order: ord,
                        run_order: ord,
                        block: 1,
                        point_type: PointType::Factorial,
                        factors: vec![
                            FactorValue::Numeric(x_act),
                            FactorValue::Categoric(cat.into()),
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
            name: "Mixed Num Cat".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        };

        let terms = vec![
            ModelTerm::main(0),
            ModelTerm::main(1),
            ModelTerm::interaction2(0, 1),
        ];
        for ss_type in [
            SumOfSquaresType::TypeI,
            SumOfSquaresType::TypeII,
            SumOfSquaresType::TypeIII,
        ] {
            let mut cfg = AnalysisConfig::new(0, terms.clone());
            cfg.ss_type = ss_type;
            let rep = analyze_anova(&table, &cfg).expect("Mixed ANOVA should succeed");
            assert_eq!(rep.actual_equations.len(), 3);
            // Verify exact actual intercept and slope for each categoric level!
            let eq0 = &rep.actual_equations[0];
            assert!((eq0.intercept - 10.0).abs() < 1e-6);
            assert!((eq0.terms[0].1 - 0.5).abs() < 1e-6);
            let eq1 = &rep.actual_equations[1];
            assert!((eq1.intercept - 20.0).abs() < 1e-6);
            assert!((eq1.terms[0].1 - 1.0).abs() < 1e-6);
            let eq2 = &rep.actual_equations[2];
            assert!((eq2.intercept - 30.0).abs() < 1e-6);
            assert!((eq2.terms[0].1 - 1.5).abs() < 1e-6);
        }
    }

    #[test]
    fn test_compact_letter_display_overlapping_groups() {
        // 3 means [10, 8, 6] where (0,2) is significant, (0,1) and (1,2) are NOT significant
        let means = [10.0, 8.0, 6.0];
        let sig = vec![
            vec![false, false, true],
            vec![false, false, false],
            vec![true, false, false],
        ];
        let cld = compute_compact_letter_display(&means, &sig);
        assert_eq!(cld, vec!["a", "ab", "b"]);
    }

    #[test]
    fn test_aliased_cubic_on_ccd_and_alerts() {
        let table = montgomery_ccd_yield_table();
        let cubic_terms = generate_terms_for_order(&table.factors, ModelOrder::Cubic);
        let cfg = AnalysisConfig::new(0, cubic_terms);
        let rep = analyze_anova(&table, &cfg).expect("Aliased Cubic ANOVA should not crash");

        // On 2-factor rotatable CCD, A³ and B³ are aliased -> 2 aliased terms, model df = 7, res df = 5
        assert_eq!(rep.aliased_terms.len(), 2);
        assert!(rep.aliased_terms.iter().any(|s| s == "A³"));
        assert!(rep.aliased_terms.iter().any(|s| s == "B³"));
        assert_eq!(rep.model_row.df, 7);
        assert_eq!(rep.residual_row.df, 5);
        assert_eq!(rep.lack_of_fit_row.as_ref().unwrap().df, 1);
        assert_eq!(rep.pure_error_row.as_ref().unwrap().df, 4);
        assert!(rep.alerts.iter().any(|a| a.code == "ALIASED_TERMS"));
        assert!(!rep.coded_equation.contains("A³"));
        assert!(!rep.coded_equation.contains("B³"));
    }

    #[test]
    fn test_transformed_response_anova() {
        let table = montgomery_ccd_yield_table();
        let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let mut cfg = AnalysisConfig::new(0, quad_terms);
        cfg.transform = TransformSpec::NaturalLog { k: 0.0 };
        let rep = analyze_anova(&table, &cfg).expect("Log-transformed ANOVA should succeed");

        assert!(rep.coded_equation.starts_with("Ln(Yield) = "));
        assert!(rep.actual_equations[0].equation.starts_with("Ln(Yield) = "));
        assert!(rep.model_row.significant);
        assert!(rep.fit_stats.r_squared > 0.97);
    }

    #[test]
    fn test_unbalanced_type_i_ii_iii_sum_of_squares() {
        // Unbalanced 2-factor design where Type I, Type II, and Type III differ for main effects
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", -1.0, 1.0),
            FactorDef::numeric("B", "Time", "min", -1.0, 1.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Y", "")];
        let pts = [
            (-1.0, -1.0, 10.2),
            (-1.0, -1.0, 9.8),
            (1.0, -1.0, 18.1),
            (-1.0, 1.0, 14.3),
            (1.0, 1.0, 30.2),
            (1.0, 1.0, 29.9),
            (1.0, 1.0, 30.5),
            (0.0, 0.0, 18.0),
            (0.5, -0.5, 16.5),
        ];
        let rows: Vec<RunRow> = pts
            .iter()
            .enumerate()
            .map(|(i, &(a, b, y))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: PointType::Custom,
                factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            })
            .collect();
        let table = DesignTable {
            name: "Unbalanced".into(),
            kind: DesignKind::HistoricalData,
            factors,
            responses,
            rows,
            notes: String::new(),
        };
        let terms = vec![
            ModelTerm::main(0),
            ModelTerm::main(1),
            ModelTerm::interaction2(0, 1),
        ];

        let mut cfg1 = AnalysisConfig::new(0, terms.clone());
        cfg1.ss_type = SumOfSquaresType::TypeI;
        let r1 = analyze_anova(&table, &cfg1).unwrap();

        let mut cfg2 = AnalysisConfig::new(0, terms.clone());
        cfg2.ss_type = SumOfSquaresType::TypeII;
        let r2 = analyze_anova(&table, &cfg2).unwrap();

        let mut cfg3 = AnalysisConfig::new(0, terms);
        cfg3.ss_type = SumOfSquaresType::TypeIII;
        let r3 = analyze_anova(&table, &cfg3).unwrap();

        // Type I SS must sum exactly to SS_Model
        let sum_t1: f64 = r1.term_rows.iter().map(|r| r.ss).sum();
        assert!((sum_t1 - r1.model_row.ss).abs() < 1e-9);
        // Highest-order term AB must agree identically across Type I, II, III
        assert!((r1.term_rows[2].ss - r2.term_rows[2].ss).abs() < 1e-9);
        assert!((r2.term_rows[2].ss - r3.term_rows[2].ss).abs() < 1e-9);
        // For second term B in [A, B, AB], Type I == Type II
        assert!((r1.term_rows[1].ss - r2.term_rows[1].ss).abs() < 1e-9);
        // On unbalanced data, Type I and Type III differ for A
        assert!((r1.term_rows[0].ss - r3.term_rows[0].ss).abs() > 1.0);
    }

    #[test]
    fn test_smart_alerts_high_vif_and_poor_pred_r2() {
        // Near-collinear predictors A and B (B ≈ A + small perturbation) with noisy response -> high VIF & poor Pred R^2
        let factors = vec![
            FactorDef::numeric("A", "X1", "", -1.0, 1.0),
            FactorDef::numeric("B", "X2", "", -1.0, 1.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Y", "")];
        let data = [
            (-1.0, -0.98, 10.5),
            (-0.6, -0.62, 9.2),
            (-0.2, -0.19, 11.4),
            (0.2, 0.18, 9.8),
            (0.6, 0.61, 10.1),
            (1.0, 0.99, 10.9),
            (0.0, 0.02, 8.7),
            (0.4, 0.39, 12.1),
        ];
        let rows: Vec<RunRow> = data
            .iter()
            .enumerate()
            .map(|(i, &(a, b, y))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: PointType::Custom,
                factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            })
            .collect();
        let table = DesignTable {
            name: "Collinear Noisy".into(),
            kind: DesignKind::HistoricalData,
            factors,
            responses,
            rows,
            notes: String::new(),
        };
        let cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0), ModelTerm::main(1)]);
        let rep = analyze_anova(&table, &cfg).unwrap();

        assert!(rep.alerts.iter().any(|a| a.code == "HIGH_VIF"));
        assert!(rep.alerts.iter().any(|a| a.code == "PRED_R2_NEGATIVE"));
        assert!(rep.alerts.iter().any(|a| a.code == "ADEQ_PRECISION_LOW"));
        assert!(rep.alerts.iter().any(|a| a.code == "MODEL_NOT_SIGNIFICANT"));
        for alert in &rep.alerts {
            assert!(!alert.message_en.is_empty());
            assert!(!alert.message_th.is_empty());
        }
    }

    #[test]
    fn test_forward_and_stepwise_bring_in_hierarchy_parent_for_pure_quadratic() {
        // Pure quadratic y = 20 - 6*A^2 + tiny noise (zero linear effect of A, zero effect of B!)
        let mut table = montgomery_ccd_yield_table();
        for (i, row) in table.rows.iter_mut().enumerate() {
            let a_act = row.factors[0].as_f64().unwrap();
            let xa = (a_act - 85.0) / 5.0;
            let noise = ((i as f64 * 1.7).sin()) * 0.05;
            row.responses[0] = Some(20.0 - 6.0 * xa * xa + noise);
        }
        let candidates = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let cfg = AnalysisConfig::new(0, candidates.clone());

        let fwd = reduce_model(
            &table,
            &cfg,
            &candidates,
            SelectionMethod::Forward,
            SelectionCriterion::PValue,
            0.05,
            0.10,
            true,
        )
        .unwrap();
        assert!(crate::coding::is_hierarchical(&fwd.selected_terms));
        assert!(fwd.selected_terms.contains(&ModelTerm::quadratic(0)));
        assert!(fwd.selected_terms.contains(&ModelTerm::main(0)));
        assert!(!fwd.selected_terms.contains(&ModelTerm::main(1)));

        let step = reduce_model(
            &table,
            &cfg,
            &candidates,
            SelectionMethod::Stepwise,
            SelectionCriterion::PValue,
            0.05,
            0.10,
            true,
        )
        .unwrap();
        assert!(crate::coding::is_hierarchical(&step.selected_terms));
        assert!(step.selected_terms.contains(&ModelTerm::quadratic(0)));
        assert!(step.selected_terms.contains(&ModelTerm::main(0)));
    }

    #[test]
    fn test_post_hoc_k2_equivalence_and_unbalanced_tukey_kramer() {
        // 1) k = 2 categoric factor: Tukey HSD == Fisher LSD == Bonferroni identically
        let factors2 = vec![FactorDef::categoric(
            "A",
            "Method",
            "",
            vec!["Old".into(), "New".into()],
        )];
        let responses = vec![ResponseDef::new("R1", "Score", "")];
        let mut rows2 = Vec::new();
        for (i, &y) in [10.0, 12.0, 11.0, 13.0].iter().enumerate() {
            rows2.push(RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: PointType::Factorial,
                factors: vec![FactorValue::Categoric("Old".into())],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            });
        }
        for (i, &y) in [15.0, 17.0, 16.0, 18.0, 16.5].iter().enumerate() {
            rows2.push(RunRow {
                std_order: i + 5,
                run_order: i + 5,
                block: 1,
                point_type: PointType::Factorial,
                factors: vec![FactorValue::Categoric("New".into())],
                responses: vec![Some(y)],
                ignored: false,
                note: String::new(),
            });
        }
        let table2 = DesignTable {
            name: "Two Level Unbalanced".into(),
            kind: DesignKind::GeneralFactorial,
            factors: factors2,
            responses,
            rows: rows2,
            notes: String::new(),
        };
        let cfg2 = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let tukey = compute_post_hoc(&table2, &cfg2, 0, PostHocMethod::TukeyHsd).unwrap();
        let lsd = compute_post_hoc(&table2, &cfg2, 0, PostHocMethod::FisherLsd).unwrap();
        let bonf = compute_post_hoc(&table2, &cfg2, 0, PostHocMethod::Bonferroni).unwrap();

        // Exact unbalanced Tukey-Kramer SE = sqrt(MS_Res * (1/4 + 1/5))
        let expected_se = (tukey.ms_res * (1.0 / 4.0 + 1.0 / 5.0)).sqrt();
        assert!((tukey.pairs[0].std_error - expected_se).abs() < 1e-12);
        assert!((tukey.pairs[0].p_value - lsd.pairs[0].p_value).abs() < 1e-6);
        assert!((bonf.pairs[0].p_value - lsd.pairs[0].p_value).abs() < 1e-12);
        assert!((tukey.pairs[0].critical_diff - lsd.pairs[0].critical_diff).abs() < 1e-5);

        // Numeric factor must return InvalidInput error
        let ccd = montgomery_ccd_yield_table();
        let cfg_ccd = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        assert!(compute_post_hoc(&ccd, &cfg_ccd, 0, PostHocMethod::TukeyHsd).is_err());
    }

    #[test]
    fn test_mean_only_and_saturated_models() {
        // Mean-only model
        let table = montgomery_ccd_yield_table();
        let cfg_mean = AnalysisConfig::new(0, Vec::new());
        let rep_mean = analyze_anova(&table, &cfg_mean).unwrap();
        assert_eq!(rep_mean.model_row.df, 0);
        assert_eq!(rep_mean.fit_stats.r_squared, 0.0);
        assert_eq!(rep_mean.fit_stats.adj_r_squared, 0.0);
        assert!(rep_mean.fit_stats.press.is_finite());

        // Saturated 2^4 model (16 runs, 15 terms -> df_res = 0, leverage = 1 -> PRESS = NaN)
        let filt = montgomery_filtration_2_4_table();
        let all15 = generate_factorial_terms(&filt.factors, 4);
        let cfg_sat = AnalysisConfig::new(0, all15);
        let rep_sat = analyze_anova(&filt, &cfg_sat).unwrap();
        assert_eq!(rep_sat.residual_row.df, 0);
        assert!(rep_sat.fit_stats.press.is_nan());
        assert!(rep_sat.fit_stats.pred_r_squared.is_nan());
        assert!(rep_sat.alerts.iter().any(|a| a.code == "SATURATED_MODEL"));
    }

    fn heteroscedastic_three_group_table() -> DesignTable {
        // Exact unit-variance base (n = 10, mean = 0, median = 0, sample variance = 1.0)
        let unit = [-1.5, -1.0, -1.0, -0.5, 0.0, 0.0, 0.5, 1.0, 1.0, 1.5];
        let groups: [(&str, f64, f64); 3] = [
            ("LowVarA", 10.0, 1.0),  // variance = 1.0
            ("LowVarB", 12.5, 1.0),  // variance = 1.0
            ("HighVarC", 13.5, 5.0), // variance = 25.0
        ];
        let levels = vec!["LowVarA".into(), "LowVarB".into(), "HighVarC".into()];
        let factors = vec![FactorDef::categoric("A", "Treatment", "", levels)];
        let responses = vec![ResponseDef::new("R1", "Response", "")];
        let mut rows = Vec::new();
        let mut ord = 1;
        for (name, mu, sd) in groups {
            for &u in &unit {
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Categoric(name.into())],
                    responses: vec![Some(mu + sd * u)],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
        }
        DesignTable {
            name: "Heteroscedastic 1-1-25".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses,
            rows,
            notes: String::new(),
        }
    }

    #[test]
    fn test_variance_homogeneity_levene_bf_and_bartlett() {
        // 1. Montgomery Ex 3.1 (RF Power etch rate: homoscedastic, equal variances assumed)
        let etch = montgomery_etch_rate_table();
        let cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let rep = compute_post_hoc(&etch, &cfg, 0, PostHocMethod::TukeyHsd).unwrap();
        let vt = rep
            .variance_test
            .as_ref()
            .expect("Variance homogeneity report must be present");

        assert_eq!(vt.num_groups, 4);
        assert!((vt.levene_bf_df1 - 3.0).abs() < 1e-12);
        assert!((vt.levene_bf_df2 - 16.0).abs() < 1e-12);
        assert!((vt.bartlett_df - 3.0).abs() < 1e-12);
        // Textbook Montgomery Ex 3.1 exact values:
        // Brown-Forsythe Levene F = 0.195868 (df1=3, df2=16, p ≈ 0.8977)
        // Bartlett chi2 = 0.433488 (df=3, p ≈ 0.9332)
        assert!((vt.levene_bf_f - 0.195868).abs() < 1e-5);
        assert!((vt.levene_bf_p - 0.8977).abs() < 1e-3);
        assert!((vt.bartlett_chi2 - 0.433488).abs() < 1e-5);
        assert!((vt.bartlett_p - 0.9332).abs() < 1e-3);
        assert!(vt.levene_bf_p > 0.05);
        assert!(vt.bartlett_p > 0.05);
        assert!(vt.equal_variances_assumed);
        assert!(!vt.message_en.is_empty());
        assert!(!vt.message_th.is_empty());

        // 2. Heteroscedastic synthetic dataset (variances 1, 1, 25 -> both p < 0.01)
        let het = heteroscedastic_three_group_table();
        let het_cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let het_rep = compute_post_hoc(&het, &het_cfg, 0, PostHocMethod::TukeyHsd).unwrap();
        let hvt = het_rep
            .variance_test
            .as_ref()
            .expect("Heteroscedastic variance report must be present");

        assert_eq!(hvt.num_groups, 3);
        assert!((hvt.levene_bf_df1 - 2.0).abs() < 1e-12);
        assert!((hvt.levene_bf_df2 - 27.0).abs() < 1e-12);
        assert!((hvt.bartlett_df - 2.0).abs() < 1e-12);
        assert!(hvt.levene_bf_p < 0.01);
        assert!(hvt.bartlett_p < 0.01);
        assert!(!hvt.equal_variances_assumed);
        assert!(hvt.message_en.contains("Games-Howell"));
        assert!(hvt.message_th.contains("Games-Howell"));

        // 3. Edge cases: insufficient replicates -> None; zero variance guarded cleanly
        let g1 = [1.0];
        let g2 = [2.0];
        assert!(compute_variance_homogeneity(&[&g1, &g2], 0.05).is_none());

        let z1 = [5.0, 5.0, 5.0];
        let z2 = [8.0, 8.0, 8.0];
        let z_rep = compute_variance_homogeneity(&[&z1, &z2], 0.05).unwrap();
        assert_eq!(z_rep.bartlett_chi2, 0.0);
        assert_eq!(z_rep.bartlett_p, 1.0);
        assert_eq!(z_rep.levene_bf_f, 0.0);
        assert_eq!(z_rep.levene_bf_p, 1.0);
        assert!(z_rep.equal_variances_assumed);

        let pos = [1.0, 2.0, 3.0];
        let mixed_rep = compute_variance_homogeneity(&[&z1, &pos], 0.05).unwrap();
        assert!(mixed_rep.bartlett_chi2.is_infinite());
        assert_eq!(mixed_rep.bartlett_p, 0.0);
    }

    #[test]
    fn test_dunnett_textbook_critical_values_and_montgomery_etch_rate() {
        // 1. Verify exact two-sided Dunnett critical values (alpha = 0.05, balanced rho = 0.5)
        // Textbook Dunnett (1964) / Montgomery Appendix Table VII:
        // m = 3, df = 16 -> 2.5916 (table: 2.59)
        // m = 3, df = 20 -> 2.5396 (table: 2.54)
        // m = 4, df = 20 -> 2.6512 (table: 2.65)
        // m = 3, df = inf -> 2.3490 (table: 2.35)
        let d_3_16 = dunnett_two_sided_inv(0.95, &[0.5, 0.5, 0.5], 16.0);
        let d_3_20 = dunnett_two_sided_inv(0.95, &[0.5, 0.5, 0.5], 20.0);
        let d_4_20 = dunnett_two_sided_inv(0.95, &[0.5, 0.5, 0.5, 0.5], 20.0);
        let d_3_inf = dunnett_two_sided_inv(0.95, &[0.5, 0.5, 0.5], f64::INFINITY);

        assert!(
            (d_3_16 - 2.5916).abs() < 0.001,
            "m=3, df=16 expected 2.5916, got {}",
            d_3_16
        );
        assert!(
            (d_3_20 - 2.5396).abs() < 0.001,
            "m=3, df=20 expected 2.5396, got {}",
            d_3_20
        );
        assert!(
            (d_4_20 - 2.6512).abs() < 0.001,
            "m=4, df=20 expected 2.6512, got {}",
            d_4_20
        );
        assert!(
            (d_3_inf - 2.3490).abs() < 0.001,
            "m=3, df=inf expected 2.3490, got {}",
            d_3_inf
        );

        // Round-trip SF(d_crit) == alpha
        assert!((dunnett_two_sided_sf(d_3_16, &[0.5, 0.5, 0.5], 16.0) - 0.05).abs() < 1e-6);
        assert!((dunnett_two_sided_sf(d_4_20, &[0.5, 0.5, 0.5, 0.5], 20.0) - 0.05).abs() < 1e-6);

        // Special case m = 1 must match two-sided Student's t exactly
        let d_1_16 = dunnett_two_sided_inv(0.95, &[0.5], 16.0);
        let t_16 = t_inv(0.975, 16.0);
        assert!((d_1_16 - t_16).abs() < 1e-9);

        // Unbalanced correlation bracket property: t(1 - alpha/2) < d_dunnett < t(1 - alpha/(2m))
        let unbal_rhos = [4.0 / 9.0, 6.0 / 11.0, 3.0 / 8.0];
        let d_unbal = dunnett_two_sided_inv(0.95, &unbal_rhos, 16.0);
        let t_bonf = t_inv(1.0 - 0.05 / 6.0, 16.0);
        assert!(d_unbal > t_16 && d_unbal < t_bonf);

        // 2. Montgomery Ex 3.1 (RF Power etch rate) with control = "160W"
        let etch = montgomery_etch_rate_table();
        let cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let dunnett = compute_post_hoc_with_control(
            &etch,
            &cfg,
            0,
            PostHocMethod::Dunnett,
            Some("160W"),
        )
        .unwrap();

        assert_eq!(dunnett.control_level.as_deref(), Some("160W"));
        assert_eq!(dunnett.pairs.len(), 3);
        assert!((dunnett.critical_value - 2.59).abs() <= 0.01);
        assert!(dunnett.variance_test.is_some());

        // All 3 higher power treatments (180W, 200W, 220W) significantly exceed 160W
        for row in &dunnett.pairs {
            assert_eq!(row.level_b, "160W");
            assert!(row.diff > 0.0);
            assert!(row.q_stat.is_none());
            assert!(row.significant);
            assert!(row.p_value < 0.05);
            assert!(row.ci_low > 0.0 && row.ci_low < row.diff && row.diff < row.ci_high);
        }

        let letter_for = |lv: &str| {
            dunnett
                .levels
                .iter()
                .find(|l| l.level == lv)
                .unwrap()
                .grouping_letters
                .clone()
        };
        assert_eq!(letter_for("160W"), "Control");
        assert_eq!(letter_for("180W"), "B");
        assert_eq!(letter_for("200W"), "B");
        assert_eq!(letter_for("220W"), "B");

        // Default control (None -> first active level "160W") must match explicit Some("160W")
        let dunnett_default = compute_post_hoc(&etch, &cfg, 0, PostHocMethod::Dunnett).unwrap();
        assert_eq!(dunnett_default, dunnett);

        // Non-existent control level must return InvalidInput error
        assert!(compute_post_hoc_with_control(
            &etch,
            &cfg,
            0,
            PostHocMethod::Dunnett,
            Some("999W"),
        )
        .is_err());

        // Verify non-significant treatment receives CLD "A" while significant receives "B"
        let het = heteroscedastic_three_group_table();
        let het_cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let d_het = compute_post_hoc_with_control(
            &het,
            &het_cfg,
            0,
            PostHocMethod::Dunnett,
            Some("LowVarA"),
        )
        .unwrap();
        let l_a = d_het.levels.iter().find(|l| l.level == "LowVarA").unwrap();
        let l_b = d_het.levels.iter().find(|l| l.level == "LowVarB").unwrap();
        let l_c = d_het.levels.iter().find(|l| l.level == "HighVarC").unwrap();
        assert_eq!(l_a.grouping_letters, "Control");
        assert_eq!(l_b.grouping_letters, "A"); // diff = 2.5 vs pooled SE ~ 1.33 -> non-significant
        assert_eq!(l_c.grouping_letters, "B"); // diff = 3.5 vs pooled SE ~ 1.33 -> significant
    }

    #[test]
    fn test_games_howell_homoscedastic_and_heteroscedastic() {
        // 1. Montgomery Ex 3.1 (homoscedastic 4-level etch rate)
        let etch = montgomery_etch_rate_table();
        let cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let gh = compute_post_hoc(&etch, &cfg, 0, PostHocMethod::GamesHowell).unwrap();

        assert_eq!(gh.method, PostHocMethod::GamesHowell);
        assert!(gh.control_level.is_none());
        assert!(gh.variance_test.as_ref().unwrap().equal_variances_assumed);
        assert_eq!(gh.levels.len(), 4);
        assert_eq!(gh.pairs.len(), 6);
        for p in &gh.pairs {
            assert!(p.q_stat.is_some());
            assert!(p.p_value >= 0.0 && p.p_value <= 1.0);
            assert!(p.ci_low < p.diff && p.diff < p.ci_high);
        }
        // 220W vs 160W is overwhelmingly significant; highest mean (220W) gets letter "a"
        let p_160_220 = gh
            .pairs
            .iter()
            .find(|p| p.level_a == "160W" && p.level_b == "220W")
            .unwrap();
        assert!(p_160_220.significant);
        assert!(p_160_220.p_value < 0.001);
        let l220 = gh.levels.iter().find(|l| l.level == "220W").unwrap();
        assert_eq!(l220.grouping_letters, "a");

        // 2. Heteroscedastic dataset (variances 1, 1, 25; means 10.0, 12.5, 13.5; n = 10 each)
        let het = heteroscedastic_three_group_table();
        let het_cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        let gh_het = compute_post_hoc(&het, &het_cfg, 0, PostHocMethod::GamesHowell).unwrap();

        assert!(!gh_het.variance_test.as_ref().unwrap().equal_variances_assumed);
        assert_eq!(gh_het.pairs.len(), 3);

        // Pair (LowVarA, LowVarB): s1^2 = 1, s2^2 = 1, n = 10 -> SE = sqrt(0.2), df = 18.0
        let pair_ab = gh_het
            .pairs
            .iter()
            .find(|p| p.level_a == "LowVarA" && p.level_b == "LowVarB")
            .unwrap();
        let expected_se_ab = (1.0 / 10.0 + 1.0 / 10.0_f64).sqrt();
        let expected_df_ab = welch_satterthwaite_df(1.0, 10, 1.0, 10);
        assert!((expected_df_ab - 18.0).abs() < 1e-12);
        assert!((pair_ab.std_error - expected_se_ab).abs() < 1e-12);
        let expected_q_ab = std::f64::consts::SQRT_2 * 2.5 / expected_se_ab;
        assert!((pair_ab.q_stat.unwrap() - expected_q_ab).abs() < 1e-12);
        let expected_p_ab = studentized_range_sf(expected_q_ab, 3, expected_df_ab);
        assert!((pair_ab.p_value - expected_p_ab).abs() < 1e-12);
        assert!(pair_ab.significant); // Games-Howell detects LowVarA vs LowVarB (p < 0.001)!
        assert!(pair_ab.ci_low < pair_ab.diff && pair_ab.diff < pair_ab.ci_high);

        // Pair (LowVarA, HighVarC): s1^2 = 1, s3^2 = 25, n = 10 -> SE = sqrt(2.6), df = 9.71885
        let pair_ac = gh_het
            .pairs
            .iter()
            .find(|p| p.level_a == "LowVarA" && p.level_b == "HighVarC")
            .unwrap();
        let expected_se_ac = (1.0 / 10.0 + 25.0 / 10.0_f64).sqrt();
        let expected_df_ac = welch_satterthwaite_df(1.0, 10, 25.0, 10);
        assert!((expected_df_ac - (2.6_f64.powi(2) * 9.0 / 6.26)).abs() < 1e-10);
        assert!((pair_ac.std_error - expected_se_ac).abs() < 1e-12);
        let expected_q_ac = std::f64::consts::SQRT_2 * 3.5 / expected_se_ac;
        assert!((pair_ac.q_stat.unwrap() - expected_q_ac).abs() < 1e-12);
        let expected_p_ac = studentized_range_sf(expected_q_ac, 3, expected_df_ac);
        assert!((pair_ac.p_value - expected_p_ac).abs() < 1e-12);
        assert!(!pair_ac.significant); // Huge variance in HighVarC -> NOT significant under Games-Howell!
        assert!(pair_ac.ci_low < pair_ac.diff && pair_ac.diff < pair_ac.ci_high);

        // CLD consistency: HighVarC shares a letter with both LowVarB and LowVarA, while LowVarB != LowVarA
        let la = &gh_het.levels.iter().find(|l| l.level == "LowVarA").unwrap().grouping_letters;
        let lb = &gh_het.levels.iter().find(|l| l.level == "LowVarB").unwrap().grouping_letters;
        let lc = &gh_het.levels.iter().find(|l| l.level == "HighVarC").unwrap().grouping_letters;
        assert!(!la.chars().any(|c| lb.contains(c)));
        assert!(lc.chars().any(|c| la.contains(c)));
        assert!(lc.chars().any(|c| lb.contains(c)));

        // Edge case: Games-Howell returns InsufficientData when a level has n = 1
        let single_rep = DesignTable {
            name: "Single Rep".into(),
            kind: DesignKind::GeneralFactorial,
            factors: vec![FactorDef::categoric("A", "G", "", vec!["L1".into(), "L2".into()])],
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows: vec![
                RunRow {
                    std_order: 1,
                    run_order: 1,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Categoric("L1".into())],
                    responses: vec![Some(10.0)],
                    ignored: false,
                    note: String::new(),
                },
                RunRow {
                    std_order: 2,
                    run_order: 2,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Categoric("L2".into())],
                    responses: vec![Some(12.0)],
                    ignored: false,
                    note: String::new(),
                },
                RunRow {
                    std_order: 3,
                    run_order: 3,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Categoric("L2".into())],
                    responses: vec![Some(13.0)],
                    ignored: false,
                    note: String::new(),
                },
            ],
            notes: String::new(),
        };
        let s_cfg = AnalysisConfig::new(0, vec![ModelTerm::main(0)]);
        assert!(compute_post_hoc(&single_rep, &s_cfg, 0, PostHocMethod::GamesHowell).is_err());
    }
}

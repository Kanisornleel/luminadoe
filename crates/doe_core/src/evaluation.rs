use crate::coding::{
    build_design_matrix, encode_factor_value, expand_term_row, group_replicates, ColumnGroup,
    PredictionRowEncoder,
};
use crate::error::{DoeError, DoeResult};
use crate::math::linalg::{
    correlation_matrix, detect_column_aliases, dot, fit_ols_ss_only_cols, mean, Matrix, Svd,
    DEFAULT_RANK_TOL,
};
use crate::math::stats::{f_inv, noncentral_f_sf};
use crate::types::{DesignTable, FactorType, FactorValue, ModelTerm, RunRow};

const ALIAS_TOL: f64 = 1e-9;
const HIGHER_ORDER_ALIAS_MIN_COEFF: f64 = 1e-3;

/// Configuration for pre-experiment design evaluation (Design-Expert Evaluation tab).
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationRequest {
    pub terms: Vec<ModelTerm>,
    pub include_blocks: bool,
    /// Two-sided significance level for power calculations (default 0.05).
    pub alpha: f64,
    /// Signal-to-noise ratio Delta / sigma for power calculations (default 2.0).
    pub signal_to_noise: f64,
    /// Number of quasi-random Halton sample points for the FDS curve (default 2000).
    pub fds_samples: usize,
    /// Optional pair of numeric factor indices `(factor_x, factor_y)` for 2D/3D SE grid.
    /// If `None`, automatically selects the first two numeric factors when available.
    pub se_grid_factors: Option<(usize, usize)>,
    /// Grid resolution along each axis for the 2D/3D SE grid (default 31).
    pub se_grid_resolution: usize,
    /// Optional held factor values for remaining factors in the 2D/3D SE plot.
    /// When empty, numeric factors are held at midpoints and categoric factors at their first level.
    pub held_values: Vec<FactorValue>,
}

impl EvaluationRequest {
    pub fn new(terms: Vec<ModelTerm>) -> Self {
        Self {
            terms,
            include_blocks: true,
            alpha: 0.05,
            signal_to_noise: 2.0,
            fds_samples: 2000,
            se_grid_factors: None,
            se_grid_resolution: 31,
            held_values: Vec::new(),
        }
    }
}

impl Default for EvaluationRequest {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

/// Degrees of freedom breakdown available before collecting any response data.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationDfSummary {
    pub total_runs: usize,
    pub total_df: usize,
    pub model_df: usize,
    pub block_df: usize,
    pub residual_df: usize,
    pub lack_of_fit_df: usize,
    pub pure_error_df: usize,
    pub replicate_groups: usize,
    pub aliased_terms_count: usize,
}

/// Exact or partial aliasing relationship discovered in the design.
#[derive(Debug, Clone, PartialEq)]
pub struct AliasEntry {
    pub term_label: String,
    pub aliased_with: Vec<(String, f64)>,
    /// Human-readable alias expression, e.g. `"D = +1.00 * ABC"`.
    pub expression: String,
    /// `true` if `term_label` is an aliased column inside the selected model;
    /// `false` if `term_label` is an estimable column confounded with omitted higher-order terms.
    pub is_in_model: bool,
}

/// Per-column standard error, multicollinearity (VIF / R_i^2), and statistical power.
#[derive(Debug, Clone, PartialEq)]
pub struct TermEvalRow {
    pub label: String,
    pub term_index: usize,
    pub std_error_beta: f64,
    pub vif: f64,
    pub r_squared_i: f64,
    pub power: f64,
    pub ncp: f64,
    pub is_aliased: bool,
}

/// Pearson correlation matrix among all non-intercept model columns (Color Map of Correlations).
#[derive(Debug, Clone, PartialEq)]
pub struct CorrelationMap {
    pub labels: Vec<String>,
    /// Signed Pearson correlation `r` in `[-1, 1]`.
    pub matrix: Vec<Vec<f64>>,
    /// Absolute Pearson correlation `|r|` in `[0, 1]`.
    pub abs_matrix: Vec<Vec<f64>>,
}

/// Fraction of Design Space (FDS) curve and summary quantiles for relative prediction SE.
#[derive(Debug, Clone, PartialEq)]
pub struct FdsCurve {
    pub fraction: Vec<f64>,
    pub se_values: Vec<f64>,
    pub min_se: f64,
    pub median_se: f64,
    pub se_at_80pct: f64,
    pub max_se: f64,
    pub mean_se: f64,
}

/// 2D/3D Standard Error of Design surface over two numeric factors.
#[derive(Debug, Clone, PartialEq)]
pub struct SeSurfaceGrid {
    pub factor_x_idx: usize,
    pub factor_y_idx: usize,
    pub x_values: Vec<f64>,
    pub y_values: Vec<f64>,
    /// Row-major grid: `se_grid[iy][ix]` is relative SE at `(x_values[ix], y_values[iy])`.
    pub se_grid: Vec<Vec<f64>>,
    pub se_min: f64,
    pub se_max: f64,
}

/// Complete pre-experiment design evaluation report.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignEvaluationReport {
    pub df_summary: EvaluationDfSummary,
    pub aliases: Vec<AliasEntry>,
    pub term_evaluations: Vec<TermEvalRow>,
    pub correlation_map: CorrelationMap,
    pub fds: FdsCurve,
    pub se_grid: Option<SeSurfaceGrid>,
    pub alpha: f64,
    pub signal_to_noise: f64,
    pub condition_number: f64,
    pub d_efficiency_log_det: f64,
    pub average_leverage: f64,
    pub max_leverage: f64,
}

/// Evaluate an experimental design prior to (or independent of) response measurements.
pub fn evaluate_design(
    table: &DesignTable,
    req: &EvaluationRequest,
) -> DoeResult<DesignEvaluationReport> {
    if !req.alpha.is_finite() || req.alpha <= 0.0 || req.alpha >= 1.0 {
        return Err(DoeError::InvalidInput(format!(
            "alpha must be in (0, 1), got {}",
            req.alpha
        )));
    }
    if !req.signal_to_noise.is_finite() || req.signal_to_noise < 0.0 {
        return Err(DoeError::InvalidInput(format!(
            "signal_to_noise (Delta/sigma) must be finite and >= 0, got {}",
            req.signal_to_noise
        )));
    }
    if req.fds_samples == 0 {
        return Err(DoeError::InvalidInput(
            "fds_samples must be at least 1".into(),
        ));
    }

    let enc = build_design_matrix(table, &req.terms, None, req.include_blocks, false)?;
    let n = enc.x.rows;
    let has_blocks = !enc.block_col_indices.is_empty();

    // 1. Degrees of Freedom Summary
    let rank_blocks = if has_blocks {
        let mut blk_cols = Vec::with_capacity(1 + enc.block_col_indices.len());
        blk_cols.push(0);
        blk_cols.extend_from_slice(&enc.block_col_indices);
        let zeros = vec![0.0_f64; n];
        fit_ols_ss_only_cols(&enc.x, &blk_cols, &zeros)?.1
    } else {
        1
    };

    let (indep_cols, intra_aliases) = detect_column_aliases(&enc.x, ALIAS_TOL);
    let x_indep = enc.x.select_cols(&indep_cols);
    let svd_indep = Svd::decompose(&x_indep);
    let rank_full = svd_indep.rank(DEFAULT_RANK_TOL);
    let xtx_pinv = svd_indep.xtx_pinv(DEFAULT_RANK_TOL);

    let block_df = rank_blocks.saturating_sub(1);
    let model_df = rank_full.saturating_sub(rank_blocks);
    let residual_df = n.saturating_sub(rank_full);
    let total_df = n.saturating_sub(1);

    let active_rows: Vec<&RunRow> = enc
        .active_row_indices
        .iter()
        .map(|&idx| &table.rows[idx])
        .collect();
    let rep_groups = group_replicates(&active_rows, has_blocks);
    let pure_error_df: usize = rep_groups
        .iter()
        .map(|g| g.len().saturating_sub(1))
        .sum();
    let lack_of_fit_df = residual_df.saturating_sub(pure_error_df);

    let aliased_model_col_count = intra_aliases
        .iter()
        .filter(|(col_idx, _)| matches!(enc.columns[*col_idx].group, ColumnGroup::Term(_)))
        .count();

    let df_summary = EvaluationDfSummary {
        total_runs: n,
        total_df,
        model_df,
        block_df,
        residual_df,
        lack_of_fit_df,
        pure_error_df,
        replicate_groups: rep_groups.len(),
        aliased_terms_count: aliased_model_col_count,
    };

    // 2. Alias Structure: (a) intra-model exact aliases + (b) higher-order confounding via alias matrix
    let mut aliases = Vec::new();
    for (aliased_col_idx, combo) in &intra_aliases {
        let term_label = enc.columns[*aliased_col_idx].label.clone();
        let aliased_with: Vec<(String, f64)> = combo
            .iter()
            .map(|&(idx, c)| (enc.columns[idx].label.clone(), c))
            .collect();
        let expression = format_alias_expression(&term_label, &aliased_with);
        aliases.push(AliasEntry {
            term_label,
            aliased_with,
            expression,
            is_in_model: true,
        });
    }

    let higher_order_aliases = compute_higher_order_aliases(
        table,
        &req.terms,
        &enc.active_row_indices,
        &enc.columns,
        &indep_cols,
        &svd_indep,
    )?;
    aliases.extend(higher_order_aliases);

    // 3. Term Evaluation Table (SE, VIF, R_i^2, Power)
    let mut col_to_indep_pos: Vec<Option<usize>> = vec![None; enc.x.cols];
    for (pos, &col_idx) in indep_cols.iter().enumerate() {
        col_to_indep_pos[col_idx] = Some(pos);
    }

    let f_crit = if residual_df > 0 {
        f_inv(1.0 - req.alpha, 1.0, residual_df as f64)
    } else {
        f64::NAN
    };

    let mut term_evaluations = Vec::new();
    let mut model_col_indices = Vec::new();

    for col_meta in &enc.columns {
        let term_index = match col_meta.group {
            ColumnGroup::Term(ti) => ti,
            _ => continue,
        };
        model_col_indices.push(col_meta.col_index);

        match col_to_indep_pos[col_meta.col_index] {
            None => {
                term_evaluations.push(TermEvalRow {
                    label: col_meta.label.clone(),
                    term_index,
                    std_error_beta: f64::NAN,
                    vif: f64::NAN,
                    r_squared_i: f64::NAN,
                    power: f64::NAN,
                    ncp: f64::NAN,
                    is_aliased: true,
                });
            }
            Some(indep_pos) => {
                let c_jj = xtx_pinv.get(indep_pos, indep_pos).max(0.0);
                let std_error_beta = c_jj.sqrt();

                // Because Intercept (col 0) is in X_indep, by Schur complement:
                // VIF_j = 1 / (1 - R_j^2) = SS_tot_j * ((X_indep^T X_indep)^-1)_{jj}.
                let col_vals = x_indep.col(indep_pos);
                let col_mean = mean(&col_vals);
                let ss_tot: f64 = col_vals
                    .iter()
                    .map(|&v| {
                        let d = v - col_mean;
                        d * d
                    })
                    .sum();

                let (vif, r_squared_i) = if ss_tot <= 1e-24 {
                    (f64::INFINITY, 1.0)
                } else {
                    let raw_vif = (c_jj * ss_tot).max(1.0);
                    let r2 = (1.0 - 1.0 / raw_vif).clamp(0.0, 1.0);
                    (raw_vif, r2)
                };

                // Design-Expert signal scaling:
                // - Even-power pure numeric terms (e.g. A^2) span [0, 1] -> beta/sigma = Delta/sigma.
                // - Linear, 2FI, cubic, and categoric terms span [-1, +1] -> beta/sigma = Delta/(2*sigma).
                let is_even_numeric_power = is_pure_even_numeric_term(&req.terms[term_index], table);
                let beta_over_sigma = if is_even_numeric_power {
                    req.signal_to_noise
                } else {
                    0.5 * req.signal_to_noise
                };

                let (ncp, power) = if residual_df == 0 {
                    let ncp_val = if c_jj > 1e-24 {
                        (beta_over_sigma * beta_over_sigma) / c_jj
                    } else if beta_over_sigma == 0.0 {
                        0.0
                    } else {
                        f64::INFINITY
                    };
                    (ncp_val, f64::NAN)
                } else if c_jj <= 1e-24 {
                    if beta_over_sigma == 0.0 {
                        (0.0, req.alpha)
                    } else {
                        (f64::INFINITY, 1.0)
                    }
                } else {
                    let ncp_val = (beta_over_sigma * beta_over_sigma) / c_jj;
                    let pwr = noncentral_f_sf(f_crit, 1.0, residual_df as f64, ncp_val);
                    (ncp_val, pwr)
                };

                term_evaluations.push(TermEvalRow {
                    label: col_meta.label.clone(),
                    term_index,
                    std_error_beta,
                    vif,
                    r_squared_i,
                    power,
                    ncp,
                    is_aliased: false,
                });
            }
        }
    }

    // 4. Color Map of Correlations (all non-intercept model columns, including aliased ones)
    let correlation_map = build_correlation_map(&enc.x, &enc.columns, &model_col_indices);

    // 5. Fraction of Design Space (FDS)
    let num_block_cols = enc.block_col_indices.len();
    let fds = compute_fds_curve(
        table,
        &req.terms,
        num_block_cols,
        &indep_cols,
        &xtx_pinv,
        req.fds_samples,
    )?;

    // 6. 2D/3D Standard Error of Design Grid
    let se_grid = compute_se_surface_grid(
        table,
        req,
        num_block_cols,
        &indep_cols,
        &xtx_pinv,
    )?;

    // Design quality summary metrics
    let condition_number = if rank_full == 0 {
        f64::INFINITY
    } else {
        let s_max = svd_indep.s[0];
        let s_min = svd_indep.s[rank_full - 1];
        if s_min > 0.0 {
            s_max / s_min
        } else {
            f64::INFINITY
        }
    };
    let d_efficiency_log_det: f64 = svd_indep.s[..rank_full]
        .iter()
        .map(|&sv| 2.0 * sv.max(1e-300).ln())
        .sum();
    let leverages = svd_indep.leverage(DEFAULT_RANK_TOL);
    let average_leverage = rank_full as f64 / n as f64;
    let max_leverage = leverages
        .iter()
        .copied()
        .fold(0.0_f64, f64::max);

    Ok(DesignEvaluationReport {
        df_summary,
        aliases,
        term_evaluations,
        correlation_map,
        fds,
        se_grid,
        alpha: req.alpha,
        signal_to_noise: req.signal_to_noise,
        condition_number,
        d_efficiency_log_det,
        average_leverage,
        max_leverage,
    })
}

fn is_pure_even_numeric_term(term: &ModelTerm, table: &DesignTable) -> bool {
    if term.powers.is_empty() {
        return false;
    }
    term.powers.iter().all(|&(idx, exp)| {
        exp % 2 == 0
            && table
                .factors
                .get(idx)
                .map(|f| f.is_numeric())
                .unwrap_or(false)
    })
}

fn format_alias_expression(term_label: &str, aliased_with: &[(String, f64)]) -> String {
    if aliased_with.is_empty() {
        return format!("{} = 0", term_label);
    }
    let mut rhs = String::new();
    for (idx, (lbl, coeff)) in aliased_with.iter().enumerate() {
        if idx == 0 {
            if *coeff >= 0.0 {
                rhs.push_str(&format!("+{:.2} * {}", coeff, lbl));
            } else {
                rhs.push_str(&format!("-{:.2} * {}", coeff.abs(), lbl));
            }
        } else if *coeff >= 0.0 {
            rhs.push_str(&format!(" + {:.2} * {}", coeff, lbl));
        } else {
            rhs.push_str(&format!(" - {:.2} * {}", coeff.abs(), lbl));
        }
    }
    format!("{} = {}", term_label, rhs)
}

fn compute_higher_order_aliases(
    table: &DesignTable,
    selected_terms: &[ModelTerm],
    active_row_indices: &[usize],
    columns: &[crate::coding::ColumnMeta],
    indep_cols: &[usize],
    svd_indep: &Svd,
) -> DoeResult<Vec<AliasEntry>> {
    let k = table.factors.len();
    if k == 0 || active_row_indices.is_empty() {
        return Ok(Vec::new());
    }

    let normalized_selected: Vec<ModelTerm> = selected_terms
        .iter()
        .map(|t| ModelTerm::new(t.powers.clone()))
        .collect();

    // Count distinct numeric values per factor in active rows to decide whether quadratic terms are meaningful
    let mut has_three_plus_levels = vec![false; k];
    for (fi, f) in table.factors.iter().enumerate() {
        if !f.is_numeric() {
            continue;
        }
        let mut distinct: Vec<f64> = Vec::new();
        for &ridx in active_row_indices {
            if let Some(v) = table.rows[ridx].factors[fi].as_f64() {
                let exists = distinct
                    .iter()
                    .any(|&u| (u - v).abs() <= 1e-9 * u.abs().max(v.abs()).max(1.0));
                if !exists {
                    distinct.push(v);
                    if distinct.len() >= 3 {
                        has_three_plus_levels[fi] = true;
                        break;
                    }
                }
            }
        }
    }

    // Build candidate higher-order terms: 2FI, Quadratic (when factor has >= 3 levels), and 3FI (when k <= 10)
    let mut candidates: Vec<ModelTerm> = Vec::new();
    for i in 0..k {
        for j in (i + 1)..k {
            let t = ModelTerm::interaction2(i, j);
            if !normalized_selected.contains(&t) {
                candidates.push(t);
            }
        }
    }
    for i in 0..k {
        if has_three_plus_levels[i] {
            let t = ModelTerm::quadratic(i);
            if !normalized_selected.contains(&t) {
                candidates.push(t);
            }
        }
    }
    if k <= 10 {
        for i in 0..k {
            for j in (i + 1)..k {
                for l in (j + 1)..k {
                    let t = ModelTerm::new(vec![(i, 1), (j, 1), (l, 1)]);
                    if !normalized_selected.contains(&t) {
                        candidates.push(t);
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return Ok(Vec::new());
    }

    // Build candidate column labels once from the first active run
    let first_row = &table.rows[active_row_indices[0]];
    let mut first_enc = Vec::with_capacity(k);
    for (f, fv) in table.factors.iter().zip(first_row.factors.iter()) {
        first_enc.push(encode_factor_value(f, fv)?);
    }
    let mut cand_labels: Vec<String> = Vec::with_capacity(candidates.len());
    for cand in &candidates {
        let (_, meta_pairs) = expand_term_row(&table.factors, cand, &first_enc);
        for (lbl, _) in meta_pairs {
            cand_labels.push(lbl);
        }
    }

    // Evaluate all candidate columns across all active runs with zero inner-loop String allocations
    let cand_encoder = PredictionRowEncoder::new(&table.factors, &candidates, 0, false)?;
    let n = active_row_indices.len();
    let total_subcols = cand_encoder.num_cols() - 1;
    debug_assert_eq!(cand_labels.len(), total_subcols);
    let mut subcols: Vec<Vec<f64>> = vec![vec![0.0_f64; n]; total_subcols];
    let mut row_buf = vec![0.0_f64; cand_encoder.num_cols()];
    for (row_i, &ridx) in active_row_indices.iter().enumerate() {
        cand_encoder.encode_into(&table.rows[ridx].factors, &mut row_buf)?;
        for (sc, col_vec) in subcols.iter_mut().enumerate() {
            col_vec[row_i] = row_buf[1 + sc];
        }
    }

    let p_indep = indep_cols.len();
    // Accumulate per-estimable-column aliases: aliases_by_pos[pos] = Vec<(extra_label, coeff)>
    let mut aliases_by_pos: Vec<Vec<(String, f64)>> = vec![Vec::new(); p_indep];

    for (cand_label, col_vec) in cand_labels.iter().zip(subcols.into_iter()) {
        let norm_sq = dot(&col_vec, &col_vec);
        if norm_sq < 1e-12 {
            continue;
        }
        let coeffs = svd_indep.solve_ols(&col_vec, DEFAULT_RANK_TOL);
        for (pos, &c) in coeffs.iter().enumerate() {
            let col_idx = indep_cols[pos];
            if matches!(columns[col_idx].group, ColumnGroup::Intercept) {
                continue;
            }
            if c.abs() > HIGHER_ORDER_ALIAS_MIN_COEFF {
                aliases_by_pos[pos].push((cand_label.clone(), c));
            }
        }
    }

    let mut entries = Vec::new();
    for (pos, mut pairs) in aliases_by_pos.into_iter().enumerate() {
        if pairs.is_empty() {
            continue;
        }
        pairs.sort_by(|a, b| {
            b.1.abs()
                .partial_cmp(&a.1.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        let term_label = columns[indep_cols[pos]].label.clone();
        let expression = format_alias_expression(&term_label, &pairs);
        entries.push(AliasEntry {
            term_label,
            aliased_with: pairs,
            expression,
            is_in_model: false,
        });
    }

    Ok(entries)
}

fn build_correlation_map(
    x: &Matrix,
    columns: &[crate::coding::ColumnMeta],
    model_col_indices: &[usize],
) -> CorrelationMap {
    if model_col_indices.is_empty() {
        return CorrelationMap {
            labels: Vec::new(),
            matrix: Vec::new(),
            abs_matrix: Vec::new(),
        };
    }
    let labels: Vec<String> = model_col_indices
        .iter()
        .map(|&idx| columns[idx].label.clone())
        .collect();
    let x_model = x.select_cols(model_col_indices);
    let corr = correlation_matrix(&x_model);
    let m = model_col_indices.len();
    let mut matrix = Vec::with_capacity(m);
    let mut abs_matrix = Vec::with_capacity(m);
    for i in 0..m {
        let mut row = Vec::with_capacity(m);
        let mut abs_row = Vec::with_capacity(m);
        for j in 0..m {
            let r = corr.get(i, j);
            row.push(r);
            abs_row.push(r.abs());
        }
        matrix.push(row);
        abs_matrix.push(abs_row);
    }
    CorrelationMap {
        labels,
        matrix,
        abs_matrix,
    }
}

const HALTON_PRIMES: [usize; 25] = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
];

#[inline(always)]
fn vdc_const<const BASE: usize>(mut n: usize) -> f64 {
    let mut vdc = 0.0_f64;
    let mut denom = 1.0_f64;
    let bf = BASE as f64;
    while n > 0 {
        denom *= bf;
        vdc += (n % BASE) as f64 / denom;
        n /= BASE;
    }
    vdc
}

#[inline]
fn halton_coord(n: usize, dim_idx: usize) -> f64 {
    match HALTON_PRIMES[dim_idx % HALTON_PRIMES.len()] {
        2 => vdc_const::<2>(n),
        3 => vdc_const::<3>(n),
        5 => vdc_const::<5>(n),
        7 => vdc_const::<7>(n),
        11 => vdc_const::<11>(n),
        13 => vdc_const::<13>(n),
        17 => vdc_const::<17>(n),
        19 => vdc_const::<19>(n),
        23 => vdc_const::<23>(n),
        29 => vdc_const::<29>(n),
        31 => vdc_const::<31>(n),
        37 => vdc_const::<37>(n),
        41 => vdc_const::<41>(n),
        43 => vdc_const::<43>(n),
        47 => vdc_const::<47>(n),
        53 => vdc_const::<53>(n),
        59 => vdc_const::<59>(n),
        61 => vdc_const::<61>(n),
        67 => vdc_const::<67>(n),
        71 => vdc_const::<71>(n),
        73 => vdc_const::<73>(n),
        79 => vdc_const::<79>(n),
        83 => vdc_const::<83>(n),
        89 => vdc_const::<89>(n),
        97 => vdc_const::<97>(n),
        _ => unreachable!(),
    }
}

#[derive(Clone, Copy)]
enum FdsFactorKind {
    Numeric { zero_range: bool },
    Categoric { num_levels: usize },
}

fn compute_fds_curve(
    table: &DesignTable,
    terms: &[ModelTerm],
    num_block_cols: usize,
    indep_cols: &[usize],
    xtx_pinv: &Matrix,
    fds_samples: usize,
) -> DoeResult<FdsCurve> {
    let k = table.factors.len();
    for f in &table.factors {
        if let FactorType::Categoric { levels } = &f.kind {
            if levels.is_empty() {
                return Err(DoeError::InvalidInput(format!(
                    "Categoric factor '{}' has no levels",
                    f.name
                )));
            }
        }
    }

    let encoder = PredictionRowEncoder::new(&table.factors, terms, num_block_cols, false)?;
    let factor_kinds: Vec<FdsFactorKind> = table
        .factors
        .iter()
        .enumerate()
        .map(|(fi, f)| match &f.kind {
            FactorType::Numeric { .. } => FdsFactorKind::Numeric {
                zero_range: encoder.is_zero_range_numeric(fi),
            },
            FactorType::Categoric { levels } => FdsFactorKind::Categoric {
                num_levels: levels.len(),
            },
        })
        .collect();

    let mut se_values = Vec::with_capacity(fds_samples);
    let mut coded_buf = vec![0.0_f64; k];
    let mut cat_buf = vec![0usize; k];
    let mut full_row = vec![0.0_f64; encoder.num_cols()];
    let mut x_indep_row = vec![0.0_f64; indep_cols.len()];
    let is_identity_indep = indep_cols.len() == encoder.num_cols()
        && indep_cols.iter().enumerate().all(|(i, &c)| i == c);

    for sample_idx in 1..=fds_samples {
        let n_seq = sample_idx + 17;
        for (fi, &kind) in factor_kinds.iter().enumerate() {
            let u = halton_coord(n_seq, fi);
            match kind {
                FdsFactorKind::Numeric { zero_range } => {
                    coded_buf[fi] = if zero_range { 0.0 } else { 2.0 * u - 1.0 };
                }
                FdsFactorKind::Categoric { num_levels } => {
                    cat_buf[fi] = ((u * num_levels as f64).floor() as usize).min(num_levels - 1);
                }
            }
        }
        encoder.encode_coded_into(&coded_buf, &cat_buf, &mut full_row)?;
        let v = if is_identity_indep {
            xtx_pinv.quad_form_sym(&full_row)?.max(0.0)
        } else {
            for (pos, &col_idx) in indep_cols.iter().enumerate() {
                x_indep_row[pos] = full_row[col_idx];
            }
            xtx_pinv.quad_form_sym(&x_indep_row)?.max(0.0)
        };
        se_values.push(v.sqrt());
    }

    se_values.sort_by(|a, b| a.total_cmp(b));

    let m = se_values.len();
    let fraction: Vec<f64> = if m == 1 {
        vec![1.0]
    } else {
        (0..m).map(|i| i as f64 / (m - 1) as f64).collect()
    };

    let min_se = se_values[0];
    let max_se = se_values[m - 1];
    let median_se = sorted_quantile(&se_values, 0.5);
    let se_at_80pct = sorted_quantile(&se_values, 0.8);
    let mean_se = se_values.iter().sum::<f64>() / m as f64;

    Ok(FdsCurve {
        fraction,
        se_values,
        min_se,
        median_se,
        se_at_80pct,
        max_se,
        mean_se,
    })
}

fn sorted_quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let q = q.clamp(0.0, 1.0);
    let pos = q * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let frac = pos - lo as f64;
        sorted[lo] * (1.0 - frac) + sorted[hi] * frac
    }
}

fn compute_se_surface_grid(
    table: &DesignTable,
    req: &EvaluationRequest,
    num_block_cols: usize,
    indep_cols: &[usize],
    xtx_pinv: &Matrix,
) -> DoeResult<Option<SeSurfaceGrid>> {
    let pair = match req.se_grid_factors {
        Some((fi, fj)) => {
            if fi >= table.factors.len() || fj >= table.factors.len() {
                return Err(DoeError::InvalidInput(format!(
                    "se_grid_factors ({}, {}) out of range for {} factors",
                    fi,
                    fj,
                    table.factors.len()
                )));
            }
            if fi == fj {
                return Err(DoeError::InvalidInput(
                    "se_grid_factors must refer to two distinct factors".into(),
                ));
            }
            if !table.factors[fi].is_numeric() || !table.factors[fj].is_numeric() {
                return Err(DoeError::InvalidInput(
                    "se_grid_factors must both be numeric factors".into(),
                ));
            }
            Some((fi, fj))
        }
        None => {
            let num_indices: Vec<usize> = table
                .factors
                .iter()
                .enumerate()
                .filter(|(_, f)| f.is_numeric())
                .map(|(i, _)| i)
                .collect();
            if num_indices.len() >= 2 {
                Some((num_indices[0], num_indices[1]))
            } else {
                None
            }
        }
    };

    let (fi, fj) = match pair {
        Some(p) => p,
        None => return Ok(None),
    };

    let res = req.se_grid_resolution;
    if res < 2 {
        return Err(DoeError::InvalidInput(format!(
            "se_grid_resolution must be >= 2, got {}",
            res
        )));
    }

    let encoder = PredictionRowEncoder::new(&table.factors, &req.terms, num_block_cols, false)?;
    let k = table.factors.len();
    let mut coded_buf = vec![0.0_f64; k];
    let mut cat_buf = vec![0usize; k];

    // Prepare held factor values in coded/index form once
    if req.held_values.is_empty() {
        for f in &table.factors {
            if let FactorType::Categoric { levels } = &f.kind {
                if levels.is_empty() {
                    return Err(DoeError::InvalidInput(format!(
                        "Categoric factor '{}' has no levels",
                        f.name
                    )));
                }
            }
        }
        // Numeric midpoints encode to 0.0; categoric defaults use first level index 0.
    } else {
        if req.held_values.len() != k {
            return Err(DoeError::InvalidInput(format!(
                "held_values length ({}) != number of factors ({})",
                req.held_values.len(),
                k
            )));
        }
        encoder.prepare_factor_buffers(&req.held_values, &mut coded_buf, &mut cat_buf)?;
    }

    let (low_x, high_x) = match table.factors[fi].kind {
        FactorType::Numeric { low, high } => (low, high),
        _ => unreachable!(),
    };
    let (low_y, high_y) = match table.factors[fj].kind {
        FactorType::Numeric { low, high } => (low, high),
        _ => unreachable!(),
    };

    let denom = (res - 1) as f64;
    let x_values: Vec<f64> = (0..res)
        .map(|ix| low_x + (high_x - low_x) * (ix as f64) / denom)
        .collect();
    let y_values: Vec<f64> = (0..res)
        .map(|iy| low_y + (high_y - low_y) * (iy as f64) / denom)
        .collect();
    let x_coded: Vec<f64> = x_values
        .iter()
        .map(|&xv| encoder.encode_numeric_value(fi, xv))
        .collect();
    let y_coded: Vec<f64> = y_values
        .iter()
        .map(|&yv| encoder.encode_numeric_value(fj, yv))
        .collect();

    let mut se_grid = Vec::with_capacity(res);
    let mut se_min = f64::INFINITY;
    let mut se_max = f64::NEG_INFINITY;
    let mut full_row = vec![0.0_f64; encoder.num_cols()];
    let mut x_indep_row = vec![0.0_f64; indep_cols.len()];
    let is_identity_indep = indep_cols.len() == encoder.num_cols()
        && indep_cols.iter().enumerate().all(|(i, &c)| i == c);

    for &yc in &y_coded {
        coded_buf[fj] = yc;
        let mut row_vals = Vec::with_capacity(res);
        for &xc in &x_coded {
            coded_buf[fi] = xc;
            encoder.encode_coded_into(&coded_buf, &cat_buf, &mut full_row)?;
            let quad = if is_identity_indep {
                xtx_pinv.quad_form_sym(&full_row)?
            } else {
                for (pos, &col_idx) in indep_cols.iter().enumerate() {
                    x_indep_row[pos] = full_row[col_idx];
                }
                xtx_pinv.quad_form_sym(&x_indep_row)?
            };
            let se = quad.max(0.0).sqrt();
            if se < se_min {
                se_min = se;
            }
            if se > se_max {
                se_max = se;
            }
            row_vals.push(se);
        }
        se_grid.push(row_vals);
    }

    Ok(Some(SeSurfaceGrid {
        factor_x_idx: fi,
        factor_y_idx: fj,
        x_values,
        y_values,
        se_grid,
        se_min,
        se_max,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::generate_terms_for_order;
    use crate::types::{DesignKind, FactorDef, ModelOrder, PointType, ResponseDef};

    fn make_2factor_ccd() -> DesignTable {
        // Montgomery Ch. 11 Example 11.1: 2-factor rotatable CCD, alpha = sqrt(2), 5 center points (13 runs)
        let factors = vec![
            FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
            FactorDef::numeric("B", "Temp", "degF", 170.0, 180.0),
        ];
        let a = 2.0_f64.sqrt();
        let coded_pts = vec![
            (-1.0, -1.0, PointType::Factorial),
            (1.0, -1.0, PointType::Factorial),
            (-1.0, 1.0, PointType::Factorial),
            (1.0, 1.0, PointType::Factorial),
            (-a, 0.0, PointType::Axial),
            (a, 0.0, PointType::Axial),
            (0.0, -a, PointType::Axial),
            (0.0, a, PointType::Axial),
            (0.0, 0.0, PointType::Center),
            (0.0, 0.0, PointType::Center),
            (0.0, 0.0, PointType::Center),
            (0.0, 0.0, PointType::Center),
            (0.0, 0.0, PointType::Center),
        ];
        let rows = coded_pts
            .into_iter()
            .enumerate()
            .map(|(i, (ca, cb, pt))| RunRow {
                std_order: i + 1,
                run_order: i + 1,
                block: 1,
                point_type: pt,
                factors: vec![
                    FactorValue::Numeric(factors[0].decode_numeric(ca).unwrap()),
                    FactorValue::Numeric(factors[1].decode_numeric(cb).unwrap()),
                ],
                responses: vec![None],
                ignored: false,
                note: String::new(),
            })
            .collect();
        DesignTable {
            name: "CCD2".into(),
            kind: DesignKind::CentralComposite,
            factors,
            responses: vec![ResponseDef::new("R1", "Yield", "%")],
            rows,
            notes: String::new(),
        }
    }

    fn make_fractional_2_4_minus_1() -> DesignTable {
        // 2^(4-1) Resolution IV fractional factorial with generator D = A*B*C (8 runs)
        let factors = vec![
            FactorDef::numeric("A", "A", "", -1.0, 1.0),
            FactorDef::numeric("B", "B", "", -1.0, 1.0),
            FactorDef::numeric("C", "C", "", -1.0, 1.0),
            FactorDef::numeric("D", "D", "", -1.0, 1.0),
        ];
        let mut rows = Vec::new();
        let mut idx = 0;
        for &c in &[-1.0, 1.0] {
            for &b in &[-1.0, 1.0] {
                for &a in &[-1.0, 1.0] {
                    idx += 1;
                    let d = a * b * c;
                    rows.push(RunRow {
                        std_order: idx,
                        run_order: idx,
                        block: 1,
                        point_type: PointType::Factorial,
                        factors: vec![
                            FactorValue::Numeric(a),
                            FactorValue::Numeric(b),
                            FactorValue::Numeric(c),
                            FactorValue::Numeric(d),
                        ],
                        responses: vec![None],
                        ignored: false,
                        note: String::new(),
                    });
                }
            }
        }
        DesignTable {
            name: "Frac2_4m1".into(),
            kind: DesignKind::FractionalFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows,
            notes: String::new(),
        }
    }

    #[test]
    fn test_ccd_evaluation_df_vif_power_fds_and_grid() {
        let table = make_2factor_ccd();
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let mut req = EvaluationRequest::new(terms);
        req.se_grid_resolution = 11;
        req.fds_samples = 1000;

        let rep = evaluate_design(&table, &req).unwrap();

        // DF summary: 13 runs, 5 model terms, 0 block, 7 residual = 3 LOF + 4 pure error
        assert_eq!(rep.df_summary.total_runs, 13);
        assert_eq!(rep.df_summary.model_df, 5);
        assert_eq!(rep.df_summary.block_df, 0);
        assert_eq!(rep.df_summary.residual_df, 7);
        assert_eq!(rep.df_summary.pure_error_df, 4);
        assert_eq!(rep.df_summary.lack_of_fit_df, 3);
        assert_eq!(rep.df_summary.aliased_terms_count, 0);
        assert!(rep.aliases.is_empty());

        // Check analytical SE & VIF for 2-factor rotatable CCD (n=13, nc=5):
        // A, B: c_jj = 1/8 -> SE = 0.353553, VIF = 1.0
        // AB:   c_jj = 1/4 -> SE = 0.5,      VIF = 1.0
        // A^2, B^2: c_jj = 23/160 = 0.14375 -> SE = 0.379144, VIF = 529/520 = 1.017308
        assert_eq!(rep.term_evaluations.len(), 5);
        let row_a = &rep.term_evaluations[0];
        assert_eq!(row_a.label, "A");
        assert!((row_a.std_error_beta - (0.125_f64).sqrt()).abs() < 1e-10);
        assert!((row_a.vif - 1.0).abs() < 1e-10);
        assert!(row_a.r_squared_i.abs() < 1e-10);
        assert!(!row_a.is_aliased);
        assert!((row_a.ncp - 8.0).abs() < 1e-10);
        assert!(row_a.power > 0.65 && row_a.power < 0.72);

        let row_ab = &rep.term_evaluations[2];
        assert_eq!(row_ab.label, "AB");
        assert!((row_ab.std_error_beta - 0.5).abs() < 1e-10);
        assert!((row_ab.vif - 1.0).abs() < 1e-10);
        assert!((row_ab.ncp - 4.0).abs() < 1e-10);

        let row_a2 = &rep.term_evaluations[3];
        assert_eq!(row_a2.label, "A²");
        assert!((row_a2.std_error_beta - (23.0_f64 / 160.0).sqrt()).abs() < 1e-10);
        assert!((row_a2.vif - 529.0 / 520.0).abs() < 1e-10);
        assert!((row_a2.r_squared_i - 9.0 / 529.0).abs() < 1e-10);
        // Quadratic power uses beta/sigma = Delta/sigma = 2.0 -> ncp = 4 / 0.14375 = 27.826
        assert!((row_a2.ncp - 4.0 / 0.14375).abs() < 1e-9);
        assert!(row_a2.power > 0.98);

        // Correlation map: A^2 and B^2 have exact correlation -3/23
        assert_eq!(rep.correlation_map.labels.len(), 5);
        assert!((rep.correlation_map.matrix[3][4] - (-3.0 / 23.0)).abs() < 1e-10);
        assert!((rep.correlation_map.abs_matrix[3][4] - (3.0 / 23.0)).abs() < 1e-10);
        assert!(rep.correlation_map.matrix[0][1].abs() < 1e-12);

        // FDS curve monotonicity & center-point SE (1/sqrt(5) = 0.447214)
        assert_eq!(rep.fds.fraction.len(), 1000);
        assert_eq!(rep.fds.se_values.len(), 1000);
        assert!((rep.fds.fraction[0] - 0.0).abs() < 1e-12);
        assert!((rep.fds.fraction[999] - 1.0).abs() < 1e-12);
        assert!(rep.fds.min_se <= rep.fds.median_se);
        assert!(rep.fds.median_se <= rep.fds.se_at_80pct);
        assert!(rep.fds.se_at_80pct <= rep.fds.max_se);
        // For rotatable 2-factor CCD with nc=5, v(r) = 0.2 - 0.075*r^2 + 0.14375*r^4:
        // global minimum occurs on ring r^2 = 6/23 where v_min = 0.19021739... (SE_min = 0.436139),
        // center (0,0) has SE = sqrt(0.2) = 0.447214, and corners (+/-1, +/-1) have SE = sqrt(0.625) = 0.790569.
        let v_ring_min: f64 = 0.2 - (0.075 * 0.075) / (4.0 * 0.14375);
        assert!(rep.fds.min_se >= v_ring_min.sqrt() - 1e-6);
        assert!(rep.fds.min_se <= (0.2_f64).sqrt() + 1e-6);
        assert!(rep.fds.max_se <= (0.625_f64).sqrt() + 1e-6);

        // SE Surface Grid: center cell [5][5] must equal 1/sqrt(5), corners must equal sqrt(0.625)
        let grid = rep.se_grid.expect("2 numeric factors should auto-generate SE grid");
        assert_eq!(grid.factor_x_idx, 0);
        assert_eq!(grid.factor_y_idx, 1);
        assert_eq!(grid.x_values.len(), 11);
        assert_eq!(grid.y_values.len(), 11);
        assert!((grid.se_grid[5][5] - (0.2_f64).sqrt()).abs() < 1e-10);
        assert!((grid.se_grid[0][0] - (0.625_f64).sqrt()).abs() < 1e-10);
        assert!((grid.se_grid[10][10] - (0.625_f64).sqrt()).abs() < 1e-10);
        assert!((grid.se_min - v_ring_min.sqrt()).abs() < 5e-3);
        assert!((grid.se_max - (0.625_f64).sqrt()).abs() < 1e-10);
    }

    #[test]
    fn test_blocked_factorial_df_and_block_aliasing() {
        // 2^3 full factorial split into 2 blocks confounded with ABC, plus 2 center points per block (12 runs)
        let factors = vec![
            FactorDef::numeric("A", "A", "", -1.0, 1.0),
            FactorDef::numeric("B", "B", "", -1.0, 1.0),
            FactorDef::numeric("C", "C", "", -1.0, 1.0),
        ];
        let mut rows = Vec::new();
        let mut idx = 0;
        for &c in &[-1.0, 1.0] {
            for &b in &[-1.0, 1.0] {
                for &a in &[-1.0, 1.0] {
                    idx += 1;
                    let block = if a * b * c > 0.0 { 1 } else { 2 };
                    rows.push(RunRow {
                        std_order: idx,
                        run_order: idx,
                        block,
                        point_type: PointType::Factorial,
                        factors: vec![
                            FactorValue::Numeric(a),
                            FactorValue::Numeric(b),
                            FactorValue::Numeric(c),
                        ],
                        responses: vec![None],
                        ignored: false,
                        note: String::new(),
                    });
                }
            }
        }
        for blk in [1usize, 2usize] {
            for _ in 0..2 {
                idx += 1;
                rows.push(RunRow {
                    std_order: idx,
                    run_order: idx,
                    block: blk,
                    point_type: PointType::Center,
                    factors: vec![
                        FactorValue::Numeric(0.0),
                        FactorValue::Numeric(0.0),
                        FactorValue::Numeric(0.0),
                    ],
                    responses: vec![None],
                    ignored: false,
                    note: String::new(),
                });
            }
        }
        let table = DesignTable {
            name: "Blocked2_3".into(),
            kind: DesignKind::TwoLevelFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows,
            notes: String::new(),
        };
        let terms = generate_terms_for_order(&table.factors, ModelOrder::TwoFI);
        let mut req = EvaluationRequest::new(terms);
        req.se_grid_factors = Some((0, 2));
        req.se_grid_resolution = 5;
        req.held_values = vec![
            FactorValue::Numeric(0.0),
            FactorValue::Numeric(1.0),
            FactorValue::Numeric(0.0),
        ];
        req.fds_samples = 400;

        let rep = evaluate_design(&table, &req).unwrap();
        assert_eq!(rep.df_summary.total_runs, 12);
        assert_eq!(rep.df_summary.block_df, 1);
        assert_eq!(rep.df_summary.model_df, 6);
        assert_eq!(rep.df_summary.residual_df, 4);
        assert_eq!(rep.df_summary.pure_error_df, 2);
        assert_eq!(rep.df_summary.lack_of_fit_df, 2);

        // Block 1 is confounded with ABC
        assert!(rep
            .aliases
            .iter()
            .any(|a| a.term_label == "Block 1" && a.aliased_with.iter().any(|(l, _)| l == "ABC")));

        let grid = rep.se_grid.unwrap();
        assert_eq!(grid.factor_x_idx, 0);
        assert_eq!(grid.factor_y_idx, 2);
        assert_eq!(grid.se_grid.len(), 5);
    }

    #[test]
    fn test_fractional_factorial_aliases_linear_and_2fi() {
        let table = make_fractional_2_4_minus_1();

        // Linear model on 2^(4-1) (D = ABC): all 4 main effects estimable, aliased with 3FIs
        let lin_terms = generate_terms_for_order(&table.factors, ModelOrder::Linear);
        let req_lin = EvaluationRequest::new(lin_terms);
        let rep_lin = evaluate_design(&table, &req_lin).unwrap();

        assert_eq!(rep_lin.df_summary.model_df, 4);
        assert_eq!(rep_lin.df_summary.residual_df, 3);
        assert_eq!(rep_lin.df_summary.aliased_terms_count, 0);
        assert!(rep_lin.aliases.iter().any(|a| a.expression == "D = +1.00 * ABC" && !a.is_in_model));
        assert!(rep_lin.aliases.iter().any(|a| a.expression == "A = +1.00 * BCD" && !a.is_in_model));

        // 2FI model on 2^(4-1): 3 two-factor interactions are aliased inside the model
        let twofi_terms = generate_terms_for_order(&table.factors, ModelOrder::TwoFI);
        let req_2fi = EvaluationRequest::new(twofi_terms);
        let rep_2fi = evaluate_design(&table, &req_2fi).unwrap();

        assert_eq!(rep_2fi.df_summary.model_df, 7);
        assert_eq!(rep_2fi.df_summary.residual_df, 0);
        assert_eq!(rep_2fi.df_summary.aliased_terms_count, 3);
        assert!(rep_2fi.aliases.iter().any(|a| a.expression == "CD = +1.00 * AB" && a.is_in_model));
        assert!(rep_2fi.aliases.iter().any(|a| a.expression == "BD = +1.00 * AC" && a.is_in_model));
        assert!(rep_2fi.aliases.iter().any(|a| a.expression == "BC = +1.00 * AD" && a.is_in_model));

        // Estimable 2FI (AB) still gets true SE = 1/sqrt(8) and VIF = 1.0, while CD is flagged aliased
        let ab = rep_2fi.term_evaluations.iter().find(|r| r.label == "AB").unwrap();
        assert!(!ab.is_aliased);
        assert!((ab.std_error_beta - (0.125_f64).sqrt()).abs() < 1e-10);
        assert!((ab.vif - 1.0).abs() < 1e-10);
        assert!(ab.power.is_nan()); // df_res == 0

        let cd = rep_2fi.term_evaluations.iter().find(|r| r.label == "CD").unwrap();
        assert!(cd.is_aliased);
        assert!(cd.std_error_beta.is_nan());

        // Color map of correlations shows |r(AB, CD)| == 1.0
        let ab_idx = rep_2fi.correlation_map.labels.iter().position(|l| l == "AB").unwrap();
        let cd_idx = rep_2fi.correlation_map.labels.iter().position(|l| l == "CD").unwrap();
        assert!((rep_2fi.correlation_map.abs_matrix[ab_idx][cd_idx] - 1.0).abs() < 1e-10);
    }

    #[test]
    fn test_zero_signal_power_equals_alpha() {
        let table = make_2factor_ccd();
        let terms = generate_terms_for_order(&table.factors, ModelOrder::Linear);
        let mut req = EvaluationRequest::new(terms);
        req.signal_to_noise = 0.0;
        req.alpha = 0.05;
        req.fds_samples = 200;
        let rep = evaluate_design(&table, &req).unwrap();
        for row in &rep.term_evaluations {
            assert!((row.power - 0.05).abs() < 1e-10);
        }
    }

    #[test]
    fn test_mixed_numeric_categoric_evaluation() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::categoric("B", "Catalyst", "", vec!["C1".into(), "C2".into(), "C3".into()]),
        ];
        let mut rows = Vec::new();
        let mut idx = 0;
        for &a in &[100.0, 200.0] {
            for cat in &["C1", "C2", "C3"] {
                for _rep in 0..2 {
                    idx += 1;
                    rows.push(RunRow {
                        std_order: idx,
                        run_order: idx,
                        block: 1,
                        point_type: PointType::Factorial,
                        factors: vec![
                            FactorValue::Numeric(a),
                            FactorValue::Categoric((*cat).into()),
                        ],
                        responses: vec![None],
                        ignored: false,
                        note: String::new(),
                    });
                }
            }
        }
        let table = DesignTable {
            name: "Mixed".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows,
            notes: String::new(),
        };
        let terms = generate_terms_for_order(&table.factors, ModelOrder::TwoFI);
        let mut req = EvaluationRequest::new(terms);
        req.fds_samples = 500;
        let rep = evaluate_design(&table, &req).unwrap();

        assert_eq!(rep.df_summary.total_runs, 12);
        assert_eq!(rep.df_summary.model_df, 5); // A (1) + B (2) + AB (2)
        assert_eq!(rep.df_summary.residual_df, 6);
        assert_eq!(rep.df_summary.pure_error_df, 6);
        assert_eq!(rep.df_summary.lack_of_fit_df, 0);
        assert!(rep.se_grid.is_none()); // only 1 numeric factor
        assert_eq!(rep.term_evaluations.len(), 5);
        assert!(rep.term_evaluations.iter().all(|r| !r.is_aliased && r.power.is_finite()));
    }
}

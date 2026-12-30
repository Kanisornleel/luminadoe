use std::collections::BTreeMap;

use crate::error::{DoeError, DoeResult};
use crate::math::linalg::Matrix;
use crate::types::{DesignTable, FactorDef, FactorType, FactorValue, ModelOrder, ModelTerm, PointType, RunRow};

/// Describes one column of the encoded design matrix `X`.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnMeta {
    pub col_index: usize,
    pub group: ColumnGroup,
    /// Human-readable coded label, e.g. "Intercept", "Block 1", "A", "B[1]", "AB", "A²".
    pub label: String,
    /// Specific categoric contrast levels involved (for multi-df terms), empty for pure numeric terms.
    pub contrast_indices: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnGroup {
    Intercept,
    Block,
    Term(usize), // index into `terms`
    Curvature,
}

/// Complete encoded design matrix along with row/column metadata.
#[derive(Debug, Clone)]
pub struct EncodedDesign {
    pub x: Matrix,
    pub columns: Vec<ColumnMeta>,
    /// Indices into `DesignTable::rows` corresponding to each row of `x`.
    pub active_row_indices: Vec<usize>,
    /// Block IDs actually present in active rows (sorted).
    pub block_ids: Vec<usize>,
    /// Per-term column index ranges in `x`.
    pub term_col_indices: Vec<Vec<usize>>,
    /// Block column indices in `x`.
    pub block_col_indices: Vec<usize>,
    /// Curvature column index if included.
    pub curvature_col_index: Option<usize>,
}

/// Encode a single factor value into its coded vector:
/// - Numeric: 1 value `x = (X - mid) / half_range`
/// - Categoric with k levels: k-1 sum-to-zero effects-coding values:
///   - level j (0 <= j < k-1): 1 at index j, 0 elsewhere
///   - last level (j == k-1): -1 across all k-1 entries
pub fn encode_factor_value(factor: &FactorDef, val: &FactorValue) -> DoeResult<Vec<f64>> {
    match (&factor.kind, val) {
        (FactorType::Numeric { .. }, FactorValue::Numeric(v)) => {
            if !v.is_finite() {
                return Err(DoeError::InvalidInput(format!(
                    "Non-finite numeric value for factor '{}'",
                    factor.name
                )));
            }
            Ok(vec![factor.encode_numeric(*v).unwrap_or(0.0)])
        }
        (FactorType::Categoric { levels }, FactorValue::Categoric(s)) => {
            let k = levels.len();
            if k < 2 {
                return Err(DoeError::InvalidInput(format!(
                    "Categoric factor '{}' must have at least 2 levels",
                    factor.name
                )));
            }
            let pos = levels.iter().position(|lv| lv == s).ok_or_else(|| {
                DoeError::InvalidInput(format!(
                    "Unknown level '{}' for categoric factor '{}'",
                    s, factor.name
                ))
            })?;
            let mut vec = vec![0.0; k - 1];
            if pos < k - 1 {
                vec[pos] = 1.0;
            } else {
                for v in &mut vec {
                    *v = -1.0;
                }
            }
            Ok(vec)
        }
        _ => Err(DoeError::InvalidInput(format!(
            "Factor value type mismatch for factor '{}'",
            factor.name
        ))),
    }
}

/// Encode block membership with sum-to-zero effects coding (B - 1 columns).
pub fn encode_block(block_id: usize, block_ids: &[usize]) -> Vec<f64> {
    let b = block_ids.len();
    if b <= 1 {
        return Vec::new();
    }
    let pos = block_ids.iter().position(|&id| id == block_id).unwrap_or(0);
    let mut vec = vec![0.0; b - 1];
    if pos < b - 1 {
        vec[pos] = 1.0;
    } else {
        for v in &mut vec {
            *v = -1.0;
        }
    }
    vec
}

/// Generate all valid model terms up to a given `ModelOrder` respecting factor types
/// (categoric factors cannot have quadratic/cubic powers of themselves).
pub fn generate_terms_for_order(factors: &[FactorDef], order: ModelOrder) -> Vec<ModelTerm> {
    let k = factors.len();
    let mut terms = Vec::new();
    if order == ModelOrder::Mean {
        return terms;
    }

    // Linear / Main effects
    for i in 0..k {
        terms.push(ModelTerm::main(i));
    }
    if order == ModelOrder::Linear {
        return terms;
    }

    // 2-Factor Interactions (2FI)
    for i in 0..k {
        for j in (i + 1)..k {
            terms.push(ModelTerm::interaction2(i, j));
        }
    }
    if order == ModelOrder::TwoFI {
        return terms;
    }

    // Quadratic terms (numeric factors only)
    for i in 0..k {
        if factors[i].is_numeric() {
            terms.push(ModelTerm::quadratic(i));
        }
    }
    if order == ModelOrder::Quadratic {
        return terms;
    }

    // Cubic terms: A^2 B (A numeric, B any != A), A B C (all distinct), A^3 (A numeric)
    for i in 0..k {
        if factors[i].is_numeric() {
            for j in 0..k {
                if i != j {
                    terms.push(ModelTerm::new(vec![(i, 2), (j, 1)]));
                }
            }
        }
    }
    for i in 0..k {
        for j in (i + 1)..k {
            for l in (j + 1)..k {
                terms.push(ModelTerm::new(vec![(i, 1), (j, 1), (l, 1)]));
            }
        }
    }
    for i in 0..k {
        if factors[i].is_numeric() {
            terms.push(ModelTerm::new(vec![(i, 3)]));
        }
    }

    terms
}

/// Validate that a term does not apply power >= 2 to a categoric factor.
pub fn validate_term(factors: &[FactorDef], term: &ModelTerm) -> DoeResult<()> {
    for &(idx, exp) in &term.powers {
        let f = factors.get(idx).ok_or_else(|| {
            DoeError::InvalidInput(format!("Term references out-of-range factor index {}", idx))
        })?;
        if f.is_categoric() && exp > 1 {
            return Err(DoeError::InvalidInput(format!(
                "Categoric factor '{}' cannot have exponent {}",
                f.name, exp
            )));
        }
    }
    Ok(())
}

/// Build the coded vector for a single `ModelTerm` given already-encoded per-factor vectors.
/// Returns `(values, labels_suffixes_with_contrasts)`.
pub fn expand_term_row(
    factors: &[FactorDef],
    term: &ModelTerm,
    encoded_factors: &[Vec<f64>],
) -> (Vec<f64>, Vec<(String, Vec<(usize, usize)>)>) {
    let mut vals = vec![1.0_f64];
    let mut labels: Vec<(String, Vec<(usize, usize)>)> = vec![(String::new(), Vec::new())];

    for &(fidx, exp) in &term.powers {
        let f = &factors[fidx];
        let fvec = &encoded_factors[fidx];
        match &f.kind {
            FactorType::Numeric { .. } => {
                let x = fvec[0].powi(exp as i32);
                let sym = match exp {
                    1 => f.id.clone(),
                    2 => format!("{}²", f.id),
                    3 => format!("{}³", f.id),
                    _ => format!("{}^{}", f.id, exp),
                };
                for v in &mut vals {
                    *v *= x;
                }
                for (lbl, _) in &mut labels {
                    lbl.push_str(&sym);
                }
            }
            FactorType::Categoric { .. } => {
                // Cartesian product over k-1 effects-coded columns
                let mut next_vals = Vec::with_capacity(vals.len() * fvec.len());
                let mut next_labels = Vec::with_capacity(labels.len() * fvec.len());
                for (prev_v, (prev_lbl, prev_c)) in vals.iter().zip(labels.iter()) {
                    for (ci, &cv) in fvec.iter().enumerate() {
                        next_vals.push(prev_v * cv);
                        let mut new_lbl = prev_lbl.clone();
                        if fvec.len() == 1 {
                            new_lbl.push_str(&f.id);
                        } else {
                            new_lbl.push_str(&format!("{}[{}]", f.id, ci + 1));
                        }
                        let mut new_c = prev_c.clone();
                        new_c.push((fidx, ci));
                        next_labels.push((new_lbl, new_c));
                    }
                }
                vals = next_vals;
                labels = next_labels;
            }
        }
    }

    (vals, labels)
}

/// Evaluate a single predictor row vector matching the column layout of an `EncodedDesign`.
/// For point prediction, block columns are set to 0 (average across blocks, Design-Expert standard)
/// and curvature column (if present) is set to 0 (factorial/response-surface plane).
pub fn encode_prediction_row(
    factors: &[FactorDef],
    terms: &[ModelTerm],
    factor_values: &[FactorValue],
    num_block_cols: usize,
    include_curvature: bool,
) -> DoeResult<Vec<f64>> {
    if factor_values.len() != factors.len() {
        return Err(DoeError::InvalidInput(format!(
            "Expected {} factor values, got {}",
            factors.len(),
            factor_values.len()
        )));
    }
    let mut enc_factors = Vec::with_capacity(factors.len());
    for (f, fv) in factors.iter().zip(factor_values.iter()) {
        enc_factors.push(encode_factor_value(f, fv)?);
    }

    let mut row = Vec::new();
    // Intercept
    row.push(1.0);
    // Block columns set to 0 (average over blocks)
    for _ in 0..num_block_cols {
        row.push(0.0);
    }
    // Model terms
    for term in terms {
        let (vals, _) = expand_term_row(factors, term, &enc_factors);
        row.extend(vals);
    }
    // Curvature column = 0 for factorial plane
    if include_curvature {
        row.push(0.0);
    }
    Ok(row)
}

#[derive(Debug, Clone)]
enum FactorEncoderMeta {
    Numeric {
        name: String,
        mid: f64,
        inv_half_range: f64,
    },
    Categoric {
        name: String,
        levels: Vec<String>,
        num_contrasts: usize,
    },
}

#[derive(Debug, Clone, Copy)]
enum ColOp {
    Linear(usize),
    Quadratic(usize),
    Interaction2(usize, usize),
    General {
        num_start: u32,
        num_len: u16,
        cat_start: u32,
        cat_len: u16,
    },
}

/// Precompiled zero-allocation encoder for prediction rows matching `encode_prediction_row`.
///
/// Precomputes numeric factor `(mid, inv_half_range)`, categoric level lookup metadata, and a
/// flattened term-expansion plan so repeatedly encoding FDS, SE-surface, and 3D surface-grid
/// rows performs zero heap allocations and zero `String` operations in the inner loop.
#[derive(Debug, Clone)]
pub struct PredictionRowEncoder {
    factors: Vec<FactorEncoderMeta>,
    /// Indices and level counts `(factor_idx, num_levels)` for categoric factors.
    cat_factors: Vec<(usize, usize)>,
    num_block_cols: usize,
    include_curvature: bool,
    num_cols: usize,
    col_ops: Vec<ColOp>,
    num_plan: Vec<(usize, u8)>,
    cat_plan: Vec<(usize, usize, usize)>,
}

impl PredictionRowEncoder {
    /// Build a reusable row encoder from `(factors, terms, num_block_cols, include_curvature)`.
    pub fn new(
        factors: &[FactorDef],
        terms: &[ModelTerm],
        num_block_cols: usize,
        include_curvature: bool,
    ) -> DoeResult<Self> {
        let mut meta = Vec::with_capacity(factors.len());
        let mut cat_factors = Vec::new();
        for (fi, f) in factors.iter().enumerate() {
            match &f.kind {
                FactorType::Numeric { low, high } => {
                    let mid = 0.5 * (high + low);
                    let half = 0.5 * (high - low);
                    let inv_half_range = if half.abs() < 1e-15 { 0.0 } else { 1.0 / half };
                    meta.push(FactorEncoderMeta::Numeric {
                        name: f.name.clone(),
                        mid,
                        inv_half_range,
                    });
                }
                FactorType::Categoric { levels } => {
                    let k = levels.len();
                    if k < 2 {
                        return Err(DoeError::InvalidInput(format!(
                            "Categoric factor '{}' must have at least 2 levels",
                            f.name
                        )));
                    }
                    cat_factors.push((fi, k));
                    meta.push(FactorEncoderMeta::Categoric {
                        name: f.name.clone(),
                        levels: levels.clone(),
                        num_contrasts: k - 1,
                    });
                }
            }
        }

        for t in terms {
            validate_term(factors, t)?;
        }

        let mut col_ops = Vec::with_capacity(terms.len());
        let mut num_plan: Vec<(usize, u8)> = Vec::new();
        let mut cat_plan: Vec<(usize, usize, usize)> = Vec::new();

        for term in terms {
            let mut term_nums: Vec<(usize, u8)> = Vec::new();
            let mut term_cats: Vec<(usize, usize)> = Vec::new();
            for &(fidx, exp) in &term.powers {
                match &meta[fidx] {
                    FactorEncoderMeta::Numeric { .. } => term_nums.push((fidx, exp)),
                    FactorEncoderMeta::Categoric { num_contrasts, .. } => {
                        term_cats.push((fidx, *num_contrasts));
                    }
                }
            }

            if term_cats.is_empty() {
                match term_nums.as_slice() {
                    &[(a, 1)] => col_ops.push(ColOp::Linear(a)),
                    &[(a, 2)] => col_ops.push(ColOp::Quadratic(a)),
                    &[(a, 1), (b, 1)] => col_ops.push(ColOp::Interaction2(a, b)),
                    _ => {
                        let num_start = num_plan.len() as u32;
                        let num_len = term_nums.len() as u16;
                        num_plan.extend_from_slice(&term_nums);
                        col_ops.push(ColOp::General {
                            num_start,
                            num_len,
                            cat_start: 0,
                            cat_len: 0,
                        });
                    }
                }
            } else {
                // Cartesian product over categoric contrast columns in exact expand_term_row order
                let mut combos: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new()];
                for &(fidx, n_contrasts) in &term_cats {
                    let mut next = Vec::with_capacity(combos.len() * n_contrasts);
                    for prev in &combos {
                        for ci in 0..n_contrasts {
                            let mut c = prev.clone();
                            c.push((fidx, ci, n_contrasts));
                            next.push(c);
                        }
                    }
                    combos = next;
                }
                let num_start = num_plan.len() as u32;
                let num_len = term_nums.len() as u16;
                num_plan.extend_from_slice(&term_nums);
                for combo in combos {
                    let cat_start = cat_plan.len() as u32;
                    let cat_len = combo.len() as u16;
                    cat_plan.extend_from_slice(&combo);
                    col_ops.push(ColOp::General {
                        num_start,
                        num_len,
                        cat_start,
                        cat_len,
                    });
                }
            }
        }

        let num_cols = 1 + num_block_cols + col_ops.len() + usize::from(include_curvature);

        Ok(Self {
            factors: meta,
            cat_factors,
            num_block_cols,
            include_curvature,
            num_cols,
            col_ops,
            num_plan,
            cat_plan,
        })
    }

    /// Total number of columns produced in each encoded prediction row.
    #[inline]
    pub fn num_cols(&self) -> usize {
        self.num_cols
    }

    /// Number of input factors expected by this encoder.
    #[inline]
    pub fn num_factors(&self) -> usize {
        self.factors.len()
    }

    /// Encode a single numeric actual value into coded `[-1, +1]` units.
    #[inline]
    pub fn encode_numeric_value(&self, factor_idx: usize, actual: f64) -> f64 {
        match &self.factors[factor_idx] {
            FactorEncoderMeta::Numeric {
                mid,
                inv_half_range,
                ..
            } => {
                if *inv_half_range == 0.0 {
                    0.0
                } else {
                    (actual - *mid) * *inv_half_range
                }
            }
            FactorEncoderMeta::Categoric { .. } => 0.0,
        }
    }

    /// True if `factor_idx` is a degenerate numeric factor with zero half-range (`low == high`).
    #[inline]
    pub fn is_zero_range_numeric(&self, factor_idx: usize) -> bool {
        matches!(
            &self.factors[factor_idx],
            FactorEncoderMeta::Numeric { inv_half_range, .. } if *inv_half_range == 0.0
        )
    }

    fn fill_coded_and_cats(
        &self,
        factor_values: &[FactorValue],
        coded_out: &mut [f64],
        cats_out: &mut [usize],
    ) -> DoeResult<()> {
        for (i, (meta, fv)) in self.factors.iter().zip(factor_values.iter()).enumerate() {
            match (meta, fv) {
                (
                    FactorEncoderMeta::Numeric {
                        name,
                        mid,
                        inv_half_range,
                    },
                    FactorValue::Numeric(v),
                ) => {
                    if !v.is_finite() {
                        return Err(DoeError::InvalidInput(format!(
                            "Non-finite numeric value for factor '{}'",
                            name
                        )));
                    }
                    coded_out[i] = if *inv_half_range == 0.0 {
                        0.0
                    } else {
                        (*v - *mid) * *inv_half_range
                    };
                    cats_out[i] = 0;
                }
                (
                    FactorEncoderMeta::Categoric { name, levels, .. },
                    FactorValue::Categoric(s),
                ) => {
                    let pos = levels.iter().position(|lv| lv == s).ok_or_else(|| {
                        DoeError::InvalidInput(format!(
                            "Unknown level '{}' for categoric factor '{}'",
                            s, name
                        ))
                    })?;
                    coded_out[i] = 0.0;
                    cats_out[i] = pos;
                }
                (meta, _) => {
                    let name = match meta {
                        FactorEncoderMeta::Numeric { name, .. }
                        | FactorEncoderMeta::Categoric { name, .. } => name,
                    };
                    return Err(DoeError::InvalidInput(format!(
                        "Factor value type mismatch for factor '{}'",
                        name
                    )));
                }
            }
        }
        Ok(())
    }

    /// Resolve a slice of actual `FactorValue`s once into reusable `(coded_numeric, cat_levels)`
    /// scratch buffers so grid/curve sweeps can mutate only the swept factor indices with zero
    /// allocations and zero string lookups inside the loop.
    pub fn prepare_factor_buffers(
        &self,
        factor_values: &[FactorValue],
        coded_numeric: &mut Vec<f64>,
        cat_levels: &mut Vec<usize>,
    ) -> DoeResult<()> {
        let k = self.factors.len();
        if factor_values.len() != k {
            return Err(DoeError::InvalidInput(format!(
                "Expected {} factor values, got {}",
                k,
                factor_values.len()
            )));
        }
        coded_numeric.resize(k, 0.0);
        cat_levels.resize(k, 0);
        self.fill_coded_and_cats(factor_values, coded_numeric, cat_levels)
    }

    /// Fill caller-owned `out` (`out.len() == self.num_cols()`) directly from already-coded
    /// numeric values and categoric level indices with **zero heap allocations** and zero string ops.
    pub fn encode_coded_into(
        &self,
        coded_numeric: &[f64],
        cat_levels: &[usize],
        out: &mut [f64],
    ) -> DoeResult<()> {
        let k = self.factors.len();
        if coded_numeric.len() != k || cat_levels.len() != k {
            return Err(DoeError::InvalidInput(format!(
                "Expected {} factor entries, got numeric={} categoric={}",
                k,
                coded_numeric.len(),
                cat_levels.len()
            )));
        }
        if out.len() != self.num_cols {
            return Err(DoeError::InvalidInput(format!(
                "Expected output row buffer of length {}, got {}",
                self.num_cols,
                out.len()
            )));
        }
        for &(fidx, num_levels) in &self.cat_factors {
            if cat_levels[fidx] >= num_levels {
                return Err(DoeError::InvalidInput(format!(
                    "Categoric level index {} out of range ({} levels)",
                    cat_levels[fidx], num_levels
                )));
            }
        }

        out[0] = 1.0;
        let term_start = 1 + self.num_block_cols;
        for v in &mut out[1..term_start] {
            *v = 0.0;
        }
        let model_out = &mut out[term_start..term_start + self.col_ops.len()];
        for (dst, &op) in model_out.iter_mut().zip(self.col_ops.iter()) {
            *dst = match op {
                ColOp::Linear(a) => coded_numeric[a],
                ColOp::Quadratic(a) => {
                    let x = coded_numeric[a];
                    x * x
                }
                ColOp::Interaction2(a, b) => coded_numeric[a] * coded_numeric[b],
                ColOp::General {
                    num_start,
                    num_len,
                    cat_start,
                    cat_len,
                } => {
                    let mut val = 1.0_f64;
                    let c_start = cat_start as usize;
                    let c_end = c_start + cat_len as usize;
                    for &(fidx, ci, n_contrasts) in &self.cat_plan[c_start..c_end] {
                        let pos = cat_levels[fidx];
                        if pos == n_contrasts {
                            val = -val;
                        } else if pos != ci {
                            val = 0.0;
                            break;
                        }
                    }
                    if val != 0.0 {
                        let n_start = num_start as usize;
                        let n_end = n_start + num_len as usize;
                        for &(fidx, exp) in &self.num_plan[n_start..n_end] {
                            let x = coded_numeric[fidx];
                            val *= match exp {
                                0 => 1.0,
                                1 => x,
                                2 => x * x,
                                3 => x * x * x,
                                _ => x.powi(exp as i32),
                            };
                        }
                    }
                    val
                }
            };
        }
        if self.include_curvature {
            out[self.num_cols - 1] = 0.0;
        }
        Ok(())
    }

    /// Fill caller-owned `out` (`out.len() == self.num_cols()`) from actual `&[FactorValue]`
    /// with zero heap allocations for designs up to 64 factors.
    pub fn encode_into(&self, factor_values: &[FactorValue], out: &mut [f64]) -> DoeResult<()> {
        let k = self.factors.len();
        if factor_values.len() != k {
            return Err(DoeError::InvalidInput(format!(
                "Expected {} factor values, got {}",
                k,
                factor_values.len()
            )));
        }
        if k <= 64 {
            let mut coded = [0.0_f64; 64];
            let mut cats = [0usize; 64];
            self.fill_coded_and_cats(factor_values, &mut coded[..k], &mut cats[..k])?;
            self.encode_coded_into(&coded[..k], &cats[..k], out)
        } else {
            let mut coded = vec![0.0_f64; k];
            let mut cats = vec![0usize; k];
            self.fill_coded_and_cats(factor_values, &mut coded, &mut cats)?;
            self.encode_coded_into(&coded, &cats, out)
        }
    }
}

/// Build the full encoded design matrix `X` for the active rows of `table`.
/// If `response_index` is `Some(r)`, rows with missing response `r` are excluded in addition to `ignored` rows.
pub fn build_design_matrix(
    table: &DesignTable,
    terms: &[ModelTerm],
    response_index: Option<usize>,
    include_blocks: bool,
    include_curvature: bool,
) -> DoeResult<EncodedDesign> {
    for t in terms {
        validate_term(&table.factors, t)?;
    }

    let active_row_indices: Vec<usize> = table
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            if r.ignored {
                return false;
            }
            if let Some(ri) = response_index {
                match r.responses.get(ri).copied().flatten() {
                    Some(v) if v.is_finite() => true,
                    _ => false,
                }
            } else {
                true
            }
        })
        .map(|(idx, _)| idx)
        .collect();

    if active_row_indices.is_empty() {
        return Err(DoeError::InsufficientData(
            "No active rows with valid response data".into(),
        ));
    }

    // Active block IDs
    let mut block_ids: Vec<usize> = active_row_indices
        .iter()
        .map(|&idx| table.rows[idx].block)
        .collect();
    block_ids.sort_unstable();
    block_ids.dedup();
    let use_blocks = include_blocks && block_ids.len() > 1;

    // Determine if curvature column is genuinely usable (both center and non-center points exist)
    let has_center = active_row_indices
        .iter()
        .any(|&idx| table.rows[idx].point_type == PointType::Center);
    let has_non_center = active_row_indices
        .iter()
        .any(|&idx| table.rows[idx].point_type != PointType::Center);
    let use_curvature = include_curvature && has_center && has_non_center;

    // Encode all rows
    let mut encoded_rows_per_run: Vec<Vec<Vec<f64>>> = Vec::with_capacity(active_row_indices.len());
    for &ridx in &active_row_indices {
        let row = &table.rows[ridx];
        if row.factors.len() != table.factors.len() {
            return Err(DoeError::InvalidInput(format!(
                "Row {} has {} factors, expected {}",
                row.std_order,
                row.factors.len(),
                table.factors.len()
            )));
        }
        let mut enc_f = Vec::with_capacity(table.factors.len());
        for (f, fv) in table.factors.iter().zip(row.factors.iter()) {
            enc_f.push(encode_factor_value(f, fv)?);
        }
        encoded_rows_per_run.push(enc_f);
    }

    // Build column metadata from first row expansion
    let mut columns = Vec::new();
    let mut col_idx = 0usize;
    columns.push(ColumnMeta {
        col_index: col_idx,
        group: ColumnGroup::Intercept,
        label: "Intercept".into(),
        contrast_indices: Vec::new(),
    });
    col_idx += 1;

    let mut block_col_indices = Vec::new();
    if use_blocks {
        for b in 0..(block_ids.len() - 1) {
            columns.push(ColumnMeta {
                col_index: col_idx,
                group: ColumnGroup::Block,
                label: format!("Block {}", b + 1),
                contrast_indices: Vec::new(),
            });
            block_col_indices.push(col_idx);
            col_idx += 1;
        }
    }

    let mut term_col_indices: Vec<Vec<usize>> = Vec::with_capacity(terms.len());
    for (ti, term) in terms.iter().enumerate() {
        let (_, meta_pairs) = expand_term_row(&table.factors, term, &encoded_rows_per_run[0]);
        let mut idxs = Vec::with_capacity(meta_pairs.len());
        for (lbl, contrasts) in meta_pairs {
            columns.push(ColumnMeta {
                col_index: col_idx,
                group: ColumnGroup::Term(ti),
                label: lbl,
                contrast_indices: contrasts,
            });
            idxs.push(col_idx);
            col_idx += 1;
        }
        term_col_indices.push(idxs);
    }

    let curvature_col_index = if use_curvature {
        let ci = col_idx;
        columns.push(ColumnMeta {
            col_index: ci,
            group: ColumnGroup::Curvature,
            label: "Curvature".into(),
            contrast_indices: Vec::new(),
        });
        col_idx += 1;
        Some(ci)
    } else {
        None
    };

    // Assemble matrix X
    let n_rows = active_row_indices.len();
    let n_cols = col_idx;
    let mut x = Matrix::zeros(n_rows, n_cols);
    for (i, &ridx) in active_row_indices.iter().enumerate() {
        let mut c = 0;
        x.set(i, c, 1.0);
        c += 1;
        if use_blocks {
            let bvec = encode_block(table.rows[ridx].block, &block_ids);
            for v in bvec {
                x.set(i, c, v);
                c += 1;
            }
        }
        for term in terms {
            let (vals, _) = expand_term_row(&table.factors, term, &encoded_rows_per_run[i]);
            for v in vals {
                x.set(i, c, v);
                c += 1;
            }
        }
        if use_curvature {
            let is_c = if table.rows[ridx].point_type == PointType::Center {
                1.0
            } else {
                0.0
            };
            x.set(i, c, is_c);
        }
    }

    Ok(EncodedDesign {
        x,
        columns,
        active_row_indices,
        block_ids,
        term_col_indices,
        block_col_indices,
        curvature_col_index,
    })
}

/// Group exact replicate runs (identical block + identical factor settings within 1e-9 tolerance).
/// Used for Pure Error / Lack of Fit decomposition.
pub fn group_replicates(rows: &[&RunRow], include_blocks: bool) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut matched = false;
        for g in &mut groups {
            let rep = rows[g[0]];
            if rows_same_setting(rep, row, include_blocks) {
                g.push(i);
                matched = true;
                break;
            }
        }
        if !matched {
            groups.push(vec![i]);
        }
    }
    groups
}

fn rows_same_setting(a: &RunRow, b: &RunRow, include_blocks: bool) -> bool {
    if include_blocks && a.block != b.block {
        return false;
    }
    if a.factors.len() != b.factors.len() {
        return false;
    }
    for (fa, fb) in a.factors.iter().zip(b.factors.iter()) {
        match (fa, fb) {
            (FactorValue::Numeric(va), FactorValue::Numeric(vb)) => {
                if (va - vb).abs() > 1e-9 * va.abs().max(vb.abs()).max(1.0) {
                    return false;
                }
            }
            (FactorValue::Categoric(sa), FactorValue::Categoric(sb)) => {
                if sa != sb {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Exact algebraic expansion of a coded polynomial into Actual-factor polynomial terms.
/// Works for all numeric factors (or for a fixed categoric level combination by substituting categoric effects first!).
/// Input: `intercept` + list of `(ModelTerm over numeric factors only, coded_coeff)`.
/// Output: `(actual_intercept, BTreeMap<ModelTerm, actual_coeff>)`.
pub fn uncode_numeric_polynomial(
    factors: &[FactorDef],
    coded_intercept: f64,
    coded_terms: &[(ModelTerm, f64)],
) -> (f64, BTreeMap<ModelTerm, f64>) {
    // Represent a multivariate polynomial as map from sorted (factor_idx, exp) -> coeff
    let mut poly: BTreeMap<Vec<(usize, u8)>, f64> = BTreeMap::new();
    *poly.entry(Vec::new()).or_insert(0.0) += coded_intercept;

    for (term, coeff) in coded_terms {
        let coeff = *coeff;
        if coeff == 0.0 {
            continue;
        }
        // Start term expansion with constant = coeff
        let mut term_poly: BTreeMap<Vec<(usize, u8)>, f64> = BTreeMap::new();
        term_poly.insert(Vec::new(), coeff);

        for &(fidx, exp) in &term.powers {
            let (mid, half) = match factors.get(fidx).and_then(|f| f.numeric_coding_params()) {
                Some(p) if p.1.abs() > 1e-15 => p,
                _ => continue,
            };
            // x_i = (1/half) * X_i + (-mid/half)
            let a = 1.0 / half;
            let b = -mid / half;
            // Multiply term_poly by (a * X_i + b) `exp` times
            for _ in 0..exp {
                let mut next: BTreeMap<Vec<(usize, u8)>, f64> = BTreeMap::new();
                for (monomial, c) in &term_poly {
                    // * b (constant part)
                    *next.entry(monomial.clone()).or_insert(0.0) += c * b;
                    // * a * X_i
                    let mut m2 = monomial.clone();
                    if let Some(entry) = m2.iter_mut().find(|(idx, _)| *idx == fidx) {
                        entry.1 += 1;
                    } else {
                        m2.push((fidx, 1));
                        m2.sort_by_key(|&(idx, _)| idx);
                    }
                    *next.entry(m2).or_insert(0.0) += c * a;
                }
                term_poly = next;
            }
        }

        for (monomial, c) in term_poly {
            *poly.entry(monomial).or_insert(0.0) += c;
        }
    }

    let actual_intercept = poly.remove(&Vec::new()).unwrap_or(0.0);
    let mut actual_terms = BTreeMap::new();
    for (powers, c) in poly {
        if c.abs() > 1e-13 {
            actual_terms.insert(ModelTerm::new(powers), c);
        }
    }
    (actual_intercept, actual_terms)
}

/// Format a polynomial equation cleanly in Design-Expert style.
pub fn format_equation(
    lhs_name: &str,
    intercept: f64,
    terms: &[(String, f64)],
    decimals: usize,
) -> String {
    let mut s = format!("{} = {:+.prec$}", lhs_name, intercept, prec = decimals);
    if intercept >= 0.0 {
        // Remove leading '+' on first term after '='
        s = format!("{} = {:.prec$}", lhs_name, intercept, prec = decimals);
    }
    for (label, coeff) in terms {
        if coeff.abs() < 1e-13 {
            continue;
        }
        if *coeff >= 0.0 {
            s.push_str(&format!(" + {:.prec$} * {}", coeff, label, prec = decimals));
        } else {
            s.push_str(&format!(" - {:.prec$} * {}", coeff.abs(), label, prec = decimals));
        }
    }
    s
}

/// Check whether `terms` satisfies polynomial hierarchy (every active term has all its ancestors present).
pub fn is_hierarchical(terms: &[ModelTerm]) -> bool {
    for t in terms {
        for anc in t.all_ancestors() {
            if !terms.contains(&anc) {
                return false;
            }
        }
    }
    true
}

/// Enforce polynomial hierarchy by adding any missing ancestor terms.
pub fn enforce_hierarchy(terms: &[ModelTerm]) -> Vec<ModelTerm> {
    let mut out = terms.to_vec();
    for t in terms {
        for anc in t.all_ancestors() {
            if !out.contains(&anc) {
                out.push(anc);
            }
        }
    }
    out.sort_by(|a, b| {
        a.total_degree()
            .cmp(&b.total_degree())
            .then_with(|| a.powers.cmp(&b.powers))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_row_close(got: &[f64], expected: &[f64], tol: f64, label: &str) {
        assert_eq!(got.len(), expected.len(), "{}: row length mismatch", label);
        for (j, (&a, &b)) in got.iter().zip(expected.iter()).enumerate() {
            let err = (a - b).abs();
            assert!(
                err <= tol,
                "{}: col {} mismatch: got={:.17e}, expected={:.17e}, diff={:.3e} > tol={:.3e}",
                label,
                j,
                a,
                b,
                err,
                tol
            );
        }
    }

    #[test]
    fn test_prediction_row_encoder_matches_encode_prediction_row_mixed_blocks_curvature() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::numeric("B", "Pressure", "bar", 1.5, 4.5),
            FactorDef::categoric("C", "Catalyst", "", vec!["C1".into(), "C2".into()]),
            FactorDef::categoric(
                "D",
                "Solvent",
                "",
                vec!["Water".into(), "Ethanol".into(), "Acetone".into()],
            ),
            FactorDef::categoric(
                "E",
                "Reactor",
                "",
                vec!["R1".into(), "R2".into(), "R3".into(), "R4".into()],
            ),
            // Degenerate zero-range numeric factor
            FactorDef::numeric("F", "Fixed", "", 10.0, 10.0),
        ];

        let mut terms = generate_terms_for_order(&factors, ModelOrder::Quadratic);
        // Add cubic numeric, num^2 * cat, and 3-way mixed num * cat * cat terms
        terms.push(ModelTerm::new(vec![(0, 3)]));
        terms.push(ModelTerm::new(vec![(0, 2), (1, 1)]));
        terms.push(ModelTerm::new(vec![(0, 2), (3, 1)]));
        terms.push(ModelTerm::new(vec![(1, 1), (2, 1), (3, 1)]));
        terms.push(ModelTerm::new(vec![(0, 1), (3, 1), (4, 1)]));

        for num_block_cols in [0usize, 1, 3] {
            for include_curvature in [false, true] {
                let enc =
                    PredictionRowEncoder::new(&factors, &terms, num_block_cols, include_curvature)
                        .expect("PredictionRowEncoder should build");
                let mut out_direct = vec![0.0_f64; enc.num_cols()];
                let mut out_coded = vec![0.0_f64; enc.num_cols()];
                let mut coded_buf = Vec::new();
                let mut cat_buf = Vec::new();

                let c_levels = ["C1", "C2"];
                let d_levels = ["Water", "Ethanol", "Acetone"];
                let e_levels = ["R1", "R2", "R3", "R4"];
                let numeric_pairs = [(100.0, 1.5), (137.25, 2.85), (150.0, 3.0), (212.5, 4.95)];

                for &(a, b) in &numeric_pairs {
                    for &c in &c_levels {
                        for &d in &d_levels {
                            for &e in &e_levels {
                                let fv = vec![
                                    FactorValue::Numeric(a),
                                    FactorValue::Numeric(b),
                                    FactorValue::Categoric(c.into()),
                                    FactorValue::Categoric(d.into()),
                                    FactorValue::Categoric(e.into()),
                                    FactorValue::Numeric(10.0),
                                ];
                                let expected = encode_prediction_row(
                                    &factors,
                                    &terms,
                                    &fv,
                                    num_block_cols,
                                    include_curvature,
                                )
                                .unwrap();
                                assert_eq!(enc.num_cols(), expected.len());

                                enc.encode_into(&fv, &mut out_direct).unwrap();
                                assert_row_close(
                                    &out_direct,
                                    &expected,
                                    1e-15,
                                    "encode_into mixed",
                                );

                                enc.prepare_factor_buffers(&fv, &mut coded_buf, &mut cat_buf)
                                    .unwrap();
                                enc.encode_coded_into(&coded_buf, &cat_buf, &mut out_coded)
                                    .unwrap();
                                assert_eq!(
                                    out_direct, out_coded,
                                    "encode_into and encode_coded_into must be bit-identical"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_prediction_row_encoder_dyadic_bit_exact_and_validation() {
        // Dyadic half-ranges (powers of 2) yield exact bit-for-bit equality with encode_prediction_row
        let factors = vec![
            FactorDef::numeric("A", "A", "", 0.0, 4.0),
            FactorDef::numeric("B", "B", "", -2.0, 6.0),
            FactorDef::categoric("C", "C", "", vec!["L1".into(), "L2".into(), "L3".into()]),
        ];
        let terms = generate_terms_for_order(&factors, ModelOrder::Quadratic);
        let enc = PredictionRowEncoder::new(&factors, &terms, 2, true).unwrap();
        let mut out = vec![0.0_f64; enc.num_cols()];

        for &a in &[0.0, 1.5, 2.0, 4.0] {
            for &b in &[-2.0, 0.5, 2.0, 6.0] {
                for lvl in ["L1", "L2", "L3"] {
                    let fv = vec![
                        FactorValue::Numeric(a),
                        FactorValue::Numeric(b),
                        FactorValue::Categoric(lvl.into()),
                    ];
                    let expected = encode_prediction_row(&factors, &terms, &fv, 2, true).unwrap();
                    enc.encode_into(&fv, &mut out).unwrap();
                    assert_eq!(out, expected, "expected bit-exact parity on dyadic ranges");
                }
            }
        }

        // Validation error checks
        assert!(enc.encode_into(&[], &mut out).is_err());
        assert!(enc
            .encode_into(
                &[
                    FactorValue::Numeric(f64::NAN),
                    FactorValue::Numeric(0.0),
                    FactorValue::Categoric("L1".into()),
                ],
                &mut out,
            )
            .is_err());
        assert!(enc
            .encode_into(
                &[
                    FactorValue::Numeric(1.0),
                    FactorValue::Numeric(0.0),
                    FactorValue::Categoric("UNKNOWN".into()),
                ],
                &mut out,
            )
            .is_err());
        assert!(enc
            .encode_into(
                &[
                    FactorValue::Categoric("L1".into()),
                    FactorValue::Numeric(0.0),
                    FactorValue::Categoric("L1".into()),
                ],
                &mut out,
            )
            .is_err());
        assert!(enc.encode_coded_into(&[0.0, 0.0, 0.0], &[0, 0, 3], &mut out).is_err());
        let mut short_buf = vec![0.0; enc.num_cols() - 1];
        assert!(enc.encode_coded_into(&[0.0, 0.0, 0.0], &[0, 0, 0], &mut short_buf).is_err());

        let bad_factors = vec![FactorDef::categoric("X", "X", "", vec!["OnlyOne".into()])];
        assert!(PredictionRowEncoder::new(&bad_factors, &[], 0, false).is_err());
    }
}


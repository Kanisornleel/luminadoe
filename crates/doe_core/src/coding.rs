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

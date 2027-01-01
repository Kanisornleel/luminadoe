//! Design-Expert-faithful Design of Experiments (DOE) generators and classic benchmark datasets.
//!
//! Pure Rust (`std` only) generators producing [`DesignTable`] values with exact Yates standard
//! ordering, minimum-aberration fractional generators, Plackett-Burman screening matrices,
//! multi-level general factorials, Central Composite Designs (CCD), Box-Behnken Designs (BBD),
//! historical data validation, and textbook benchmark datasets.

use std::collections::BTreeSet;

use crate::coding::{generate_terms_for_order, PredictionRowEncoder};
use crate::error::{DoeError, DoeResult};
use crate::math::linalg::{Matrix, Svd, DEFAULT_RANK_TOL};
use crate::math::optim::Rng;
use crate::types::{
    factor_symbol, DesignKind, DesignTable, FactorDef, FactorType, FactorValue, ModelOrder,
    PointType, ResponseDef, RunRow,
};

// ============================================================================
// Shared validation, coding, blocking, and randomization helpers
// ============================================================================

const MAX_GENERATED_RUNS: usize = 100_000;

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

/// Normalize empty factor IDs using Design-Expert symbols (A, B, ...) and validate factor defs.
fn validate_and_normalize_factors(
    factors: &[FactorDef],
    min_factors: usize,
    require_two_level_categoric: bool,
    require_numeric_only: bool,
    allow_equal_numeric_bounds: bool,
) -> DoeResult<Vec<FactorDef>> {
    if factors.len() < min_factors {
        return Err(DoeError::InvalidInput(format!(
            "Expected at least {} factor(s), got {}",
            min_factors,
            factors.len()
        )));
    }

    let mut out = Vec::with_capacity(factors.len());
    let mut seen_ids = BTreeSet::new();

    for (idx, f) in factors.iter().enumerate() {
        let mut normalized = f.clone();
        if normalized.id.trim().is_empty() {
            normalized.id = factor_symbol(idx);
        }
        if !seen_ids.insert(normalized.id.clone()) {
            return Err(DoeError::InvalidInput(format!(
                "Duplicate factor ID '{}'",
                normalized.id
            )));
        }

        match &normalized.kind {
            FactorType::Numeric { low, high } => {
                if !low.is_finite() || !high.is_finite() {
                    return Err(DoeError::InvalidInput(format!(
                        "Factor '{}' has non-finite numeric bounds ({}, {})",
                        normalized.id, low, high
                    )));
                }
                let invalid_order = if allow_equal_numeric_bounds {
                    low > high
                } else {
                    low >= high
                };
                if invalid_order {
                    return Err(DoeError::InvalidInput(format!(
                        "Factor '{}' numeric low ({}) must be {} high ({})",
                        normalized.id,
                        low,
                        if allow_equal_numeric_bounds { "<=" } else { "<" },
                        high
                    )));
                }
            }
            FactorType::Categoric { levels } => {
                if require_numeric_only {
                    return Err(DoeError::InvalidInput(format!(
                        "Factor '{}' must be numeric for this design type",
                        normalized.id
                    )));
                }
                if levels.is_empty() {
                    return Err(DoeError::InvalidInput(format!(
                        "Categoric factor '{}' must define at least one level",
                        normalized.id
                    )));
                }
                if require_two_level_categoric && levels.len() != 2 {
                    return Err(DoeError::InvalidInput(format!(
                        "Categoric factor '{}' must have exactly 2 levels for a 2-level design, got {}",
                        normalized.id,
                        levels.len()
                    )));
                }
                let mut seen_levels = BTreeSet::new();
                for lvl in levels {
                    if lvl.trim().is_empty() {
                        return Err(DoeError::InvalidInput(format!(
                            "Categoric factor '{}' contains an empty level label",
                            normalized.id
                        )));
                    }
                    if !seen_levels.insert(lvl.clone()) {
                        return Err(DoeError::InvalidInput(format!(
                            "Categoric factor '{}' has duplicate level '{}'",
                            normalized.id, lvl
                        )));
                    }
                }
            }
        }

        out.push(normalized);
    }

    Ok(out)
}

/// Decode a coded level (e.g. -1.0, 0.0, +1.0, ±alpha) into a [`FactorValue`].
/// Uses exact `low`, `high`, and midpoint values for -1, +1, and 0 to avoid 1-ULP drift.
fn decode_coded_level(factor: &FactorDef, coded: f64) -> DoeResult<FactorValue> {
    match &factor.kind {
        FactorType::Numeric { low, high } => {
            let val = if (coded + 1.0).abs() < 1e-15 {
                *low
            } else if (coded - 1.0).abs() < 1e-15 {
                *high
            } else if coded.abs() < 1e-15 {
                0.5 * (low + high)
            } else {
                let mid = 0.5 * (low + high);
                let half = 0.5 * (high - low);
                mid + coded * half
            };
            // Normalize -0.0 to 0.0
            let val = if val == 0.0 { 0.0 } else { val };
            Ok(FactorValue::Numeric(val))
        }
        FactorType::Categoric { levels } => {
            if levels.len() != 2 {
                return Err(DoeError::InvalidInput(format!(
                    "Cannot decode 2-level coded value for categoric factor '{}' with {} levels",
                    factor.id,
                    levels.len()
                )));
            }
            if coded < -1e-12 {
                Ok(FactorValue::Categoric(levels[0].clone()))
            } else if coded > 1e-12 {
                Ok(FactorValue::Categoric(levels[1].clone()))
            } else {
                Err(DoeError::InvalidInput(format!(
                    "Categoric factor '{}' has no midpoint (coded 0)",
                    factor.id
                )))
            }
        }
    }
}

/// Build center points for a block in a 2-level design (numeric or mixed numeric + categoric).
///
/// For pure numeric designs, appends `center_points_per_cat_combo` runs with all factors at coded 0.
/// For mixed numeric + categoric designs (following Design-Expert conventions), places
/// `center_points_per_cat_combo` center points at each distinct categoric combination present
/// in the block so curvature remains orthogonal to categoric main effects and blocks.
fn build_center_rows_for_block(
    factors: &[FactorDef],
    num_responses: usize,
    block: usize,
    block_non_center_rows: &[RunRow],
    center_points_per_cat_combo: usize,
) -> DoeResult<Vec<RunRow>> {
    if center_points_per_cat_combo == 0 {
        return Ok(Vec::new());
    }

    let has_numeric = factors.iter().any(|f| f.is_numeric());
    if !has_numeric {
        return Err(DoeError::InvalidInput(
            "Center points require at least one numeric factor".to_string(),
        ));
    }

    let cat_indices: Vec<usize> = factors
        .iter()
        .enumerate()
        .filter_map(|(i, f)| if f.is_categoric() { Some(i) } else { None })
        .collect();

    let mut out = Vec::new();
    if cat_indices.is_empty() {
        let center_vals: Vec<FactorValue> = factors
            .iter()
            .map(|f| decode_coded_level(f, 0.0))
            .collect::<DoeResult<Vec<_>>>()?;
        for _ in 0..center_points_per_cat_combo {
            out.push(RunRow {
                std_order: 0,
                run_order: 0,
                block,
                point_type: PointType::Center,
                factors: center_vals.clone(),
                responses: vec![None; num_responses],
                ignored: false,
                note: String::new(),
            });
        }
    } else {
        // Collect distinct categoric combinations appearing in this block in standard order
        let mut combos: Vec<Vec<String>> = Vec::new();
        for row in block_non_center_rows {
            let combo: Vec<String> = cat_indices
                .iter()
                .map(|&idx| row.factors[idx].as_str().unwrap_or("").to_string())
                .collect();
            if !combos.contains(&combo) {
                combos.push(combo);
            }
        }
        for combo in combos {
            let mut vals = Vec::with_capacity(factors.len());
            let mut cat_pos = 0;
            for f in factors {
                if f.is_numeric() {
                    vals.push(decode_coded_level(f, 0.0)?);
                } else {
                    vals.push(FactorValue::Categoric(combo[cat_pos].clone()));
                    cat_pos += 1;
                }
            }
            for _ in 0..center_points_per_cat_combo {
                out.push(RunRow {
                    std_order: 0,
                    run_order: 0,
                    block,
                    point_type: PointType::Center,
                    factors: vals.clone(),
                    responses: vec![None; num_responses],
                    ignored: false,
                    note: String::new(),
                });
            }
        }
    }

    Ok(out)
}

/// Assign 1-based `std_order` sequentially across blocks, then optionally randomize `run_order`
/// independently within each block (preserving block boundaries) and order rows by `run_order`.
fn finalize_rows(mut rows_by_block: Vec<Vec<RunRow>>, randomize: bool, seed: u64) -> Vec<RunRow> {
    let total: usize = rows_by_block.iter().map(|b| b.len()).sum();
    let mut std_counter = 1usize;
    for blk_rows in &mut rows_by_block {
        for row in blk_rows.iter_mut() {
            row.std_order = std_counter;
            row.run_order = std_counter;
            std_counter += 1;
        }
    }

    let mut final_rows = Vec::with_capacity(total);
    if !randomize {
        for blk_rows in rows_by_block {
            final_rows.extend(blk_rows);
        }
        return final_rows;
    }

    let mut rng = Rng::new(seed);
    let mut run_counter = 1usize;
    for mut blk_rows in rows_by_block {
        rng.shuffle(&mut blk_rows);
        for row in &mut blk_rows {
            row.run_order = run_counter;
            run_counter += 1;
        }
        final_rows.extend(blk_rows);
    }
    final_rows
}

/// Compute optimal 2^k blocking generators for splitting 2^k into 2^q blocks (q >= 1, k >= q + 1).
/// Every non-zero linear combination of the returned masks has weight >= 2 (no main effect
/// confounded with blocks), and for q=1..3 matches standard Montgomery Table 7.8 / Design-Expert
/// minimum-aberration blocking generators.
fn two_level_blocking_generators(k: usize, q: usize) -> Vec<u32> {
    if q == 0 {
        return Vec::new();
    }
    if q == 1 {
        return vec![(1u32 << k) - 1];
    }

    // Build non-zero q-bit column palette.
    let palette: Vec<u32> = if q == 2 {
        vec![1, 2, 3]
    } else {
        let mut p = Vec::with_capacity((1usize << q) - 1);
        for j in 0..q {
            p.push(1u32 << j);
        }
        let mut rest: Vec<u32> = (1u32..(1u32 << q))
            .filter(|x| !x.is_power_of_two())
            .collect();
        rest.sort_by(|a, b| b.count_ones().cmp(&a.count_ones()).then_with(|| b.cmp(a)));
        p.extend(rest);
        p
    };

    let mut gens = vec![0u32; q];
    for factor_idx in 0..k {
        let code = palette[factor_idx % palette.len()];
        for (g_idx, g_mask) in gens.iter_mut().enumerate() {
            if ((code >> g_idx) & 1) == 1 {
                *g_mask |= 1u32 << factor_idx;
            }
        }
    }
    gens
}

fn format_mask_label(mask: u64, factors: &[FactorDef]) -> String {
    let mut s = String::new();
    for (i, f) in factors.iter().enumerate() {
        if i < 64 && ((mask >> i) & 1) == 1 {
            s.push_str(&f.id);
        }
    }
    s
}

// ============================================================================
// 1. Two-Level Full Factorial (2^k)
// ============================================================================

/// Configuration for a full two-level factorial design (2^k).
#[derive(Debug, Clone, PartialEq)]
pub struct TwoLevelFactorialConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    pub replicates: usize,
    pub center_points_per_block: usize,
    pub num_blocks: usize,
    pub randomize: bool,
    pub seed: u64,
}

impl TwoLevelFactorialConfig {
    pub fn new(factors: Vec<FactorDef>, responses: Vec<ResponseDef>) -> Self {
        let name = format!("2^{} Full Factorial", factors.len());
        Self {
            name,
            factors,
            responses,
            replicates: 1,
            center_points_per_block: 0,
            num_blocks: 1,
            randomize: false,
            seed: 42,
        }
    }
}

/// Generate a full 2^k two-level factorial design supporting numeric and 2-level categoric
/// factors, replication, center points per block, high-order interaction confounding across
/// blocks, and within-block randomization.
pub fn generate_two_level_factorial(config: &TwoLevelFactorialConfig) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 1, true, false, false)?;
    let k = factors.len();
    if k > 15 {
        return Err(DoeError::InvalidInput(format!(
            "Full 2^k factorial supports at most 15 factors (got {}); use a fractional factorial or Plackett-Burman design",
            k
        )));
    }
    if config.replicates == 0 {
        return Err(DoeError::InvalidInput(
            "replicates must be at least 1".to_string(),
        ));
    }
    if config.num_blocks == 0 {
        return Err(DoeError::InvalidInput(
            "num_blocks must be at least 1".to_string(),
        ));
    }

    let base_runs = 1usize << k;
    let total_fact_runs = base_runs.checked_mul(config.replicates).ok_or_else(|| {
        DoeError::InvalidInput("Design size overflows maximum supported runs".to_string())
    })?;
    if total_fact_runs > MAX_GENERATED_RUNS {
        return Err(DoeError::InvalidInput(format!(
            "Total factorial runs ({}) exceeds safety limit ({})",
            total_fact_runs, MAX_GENERATED_RUNS
        )));
    }

    // Factor num_blocks into replicate-level blocks and within-replicate confounded blocks.
    let rep_blocks = gcd(config.replicates, config.num_blocks);
    let confound_blocks = config.num_blocks / rep_blocks;
    let reps_per_rep_block = config.replicates / rep_blocks;

    if confound_blocks > 1 {
        if !confound_blocks.is_power_of_two() {
            return Err(DoeError::InvalidInput(format!(
                "Cannot split 2^{} factorial ({} replicate(s)) into {} blocks: within-replicate block count ({}) must be a power of 2",
                k, config.replicates, config.num_blocks, confound_blocks
            )));
        }
        if k < 2 || confound_blocks > (1usize << (k - 1)) {
            return Err(DoeError::InvalidInput(format!(
                "Cannot confound 2^{} factorial into {} blocks without confounding main effects (max {} blocks per replicate)",
                k,
                confound_blocks,
                if k >= 2 { 1usize << (k - 1) } else { 1 }
            )));
        }
    }

    let q = confound_blocks.trailing_zeros() as usize;
    let block_gens = two_level_blocking_generators(k, q);

    let mut rows_by_block: Vec<Vec<RunRow>> = vec![Vec::new(); config.num_blocks];

    for rb in 0..rep_blocks {
        for _ in 0..reps_per_rep_block {
            for i in 0..base_runs {
                let mut sub_block = 0usize;
                for (bit_pos, &g_mask) in block_gens.iter().enumerate() {
                    let parity = ((i as u32) & g_mask).count_ones() & 1;
                    if parity == 1 {
                        sub_block |= 1usize << bit_pos;
                    }
                }
                let blk_idx = rb * confound_blocks + sub_block;
                let mut vals = Vec::with_capacity(k);
                for (j, f) in factors.iter().enumerate() {
                    let coded = if ((i >> j) & 1) == 1 { 1.0 } else { -1.0 };
                    vals.push(decode_coded_level(f, coded)?);
                }
                rows_by_block[blk_idx].push(RunRow {
                    std_order: 0,
                    run_order: 0,
                    block: blk_idx + 1,
                    point_type: PointType::Factorial,
                    factors: vals,
                    responses: vec![None; config.responses.len()],
                    ignored: false,
                    note: String::new(),
                });
            }
        }
    }

    for (blk_idx, blk_rows) in rows_by_block.iter_mut().enumerate() {
        let centers = build_center_rows_for_block(
            &factors,
            config.responses.len(),
            blk_idx + 1,
            blk_rows,
            config.center_points_per_block,
        )?;
        blk_rows.extend(centers);
    }

    let rows = finalize_rows(rows_by_block, config.randomize, config.seed);

    let notes = if block_gens.is_empty() {
        format!(
            "2^{} Full Factorial ({} replicate(s), {} block(s), {} center point(s)/block)",
            k, config.replicates, config.num_blocks, config.center_points_per_block
        )
    } else {
        let gen_labels: Vec<String> = block_gens
            .iter()
            .map(|&m| format_mask_label(m as u64, &factors))
            .collect();
        format!(
            "2^{} Full Factorial ({} replicate(s), {} blocks; block confounding generators: {})",
            k,
            config.replicates,
            config.num_blocks,
            gen_labels.join(", ")
        )
    };

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("2^{} Full Factorial", k)
        } else {
            config.name.clone()
        },
        kind: DesignKind::TwoLevelFactorial,
        factors,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

// ============================================================================
// 2. Fractional Factorial (2^(k-p))
// ============================================================================

/// A single fractional factorial generator `target = sign * prod(sources)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FractionalGenerator {
    /// 0-based index of the generated factor (LHS).
    pub target: usize,
    /// 0-based indices of the base factors multiplied together (RHS).
    pub sources: Vec<usize>,
    /// Sign of the generator (+1 or -1).
    pub sign: i8,
}

/// Defining relation and structural metadata for a 2^(k-p) fractional factorial design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FractionalDesignMeta {
    pub k: usize,
    pub p: usize,
    pub base_runs: usize,
    pub resolution: usize,
    /// Human-readable generators formatted with factor IDs, e.g. `["D = ABC"]`.
    pub generators: Vec<String>,
    /// All 2^p - 1 non-identity defining relation words, e.g. `["ABCD"]` or `["-ABCD"]`.
    pub defining_relation: Vec<String>,
    /// Word length pattern `(word_length, count)` for lengths 3..=k with non-zero counts.
    pub word_length_pattern: Vec<(usize, usize)>,
}

/// Configuration for a 2^(k-p) fractional factorial design.
#[derive(Debug, Clone, PartialEq)]
pub struct FractionalFactorialConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    /// Fraction exponent `p` in 2^(k-p). When `custom_generators` is `Some(...)`,
    /// `fraction_p` may be 0 (inferred as `custom_generators.len()`) or must equal its length.
    pub fraction_p: usize,
    /// Optional custom generator strings, e.g. `Some(vec!["D=ABC".into()])` or `Some(vec!["E=-ABC".into()])`.
    pub custom_generators: Option<Vec<String>>,
    pub replicates: usize,
    pub center_points: usize,
    pub randomize: bool,
    pub seed: u64,
}

impl FractionalFactorialConfig {
    pub fn new(factors: Vec<FactorDef>, responses: Vec<ResponseDef>, fraction_p: usize) -> Self {
        let name = format!("2^({}-{}) Fractional Factorial", factors.len(), fraction_p);
        Self {
            name,
            factors,
            responses,
            fraction_p,
            custom_generators: None,
            replicates: 1,
            center_points: 0,
            randomize: false,
            seed: 42,
        }
    }
}

/// Return standard minimum-aberration Design-Expert / Montgomery Table 8.14 generators
/// for 2^(k-p) fractional factorials covering every valid fraction for k = 3..=10.
pub fn standard_fractional_generators(k: usize, p: usize) -> DoeResult<Vec<FractionalGenerator>> {
    if !(3..=10).contains(&k) {
        return Err(DoeError::InvalidInput(format!(
            "Standard fractional factorial catalog covers k = 3..=10 (got k = {}); supply custom_generators for other k",
            k
        )));
    }
    if p == 0 || p >= k {
        return Err(DoeError::InvalidInput(format!(
            "Invalid fraction p = {} for k = {} factors",
            p, k
        )));
    }

    let specs: &[&[usize]] = match (k, p) {
        // k = 3 (4 runs)
        (3, 1) => &[&[0, 1]], // C = AB (Res III)
        // k = 4 (8 runs)
        (4, 1) => &[&[0, 1, 2]], // D = ABC (Res IV)
        // k = 5
        (5, 1) => &[&[0, 1, 2, 3]],         // E = ABCD (Res V, 16 runs)
        (5, 2) => &[&[0, 1], &[0, 2]],      // D = AB, E = AC (Res III, 8 runs)
        // k = 6
        (6, 1) => &[&[0, 1, 2, 3, 4]],                // F = ABCDE (Res VI, 32 runs)
        (6, 2) => &[&[0, 1, 2], &[1, 2, 3]],          // E = ABC, F = BCD (Res IV, 16 runs)
        (6, 3) => &[&[0, 1], &[0, 2], &[1, 2]],       // D = AB, E = AC, F = BC (Res III, 8 runs)
        // k = 7
        (7, 1) => &[&[0, 1, 2, 3, 4, 5]], // G = ABCDEF (Res VII, 64 runs)
        (7, 2) => &[&[0, 1, 2, 3], &[0, 1, 3, 4]], // F = ABCD, G = ABDE (Res IV, 32 runs, MA: A4=1, A5=2)
        (7, 3) => &[&[0, 1, 2], &[1, 2, 3], &[0, 2, 3]], // E = ABC, F = BCD, G = ACD (Res IV, 16 runs)
        (7, 4) => &[&[0, 1], &[0, 2], &[1, 2], &[0, 1, 2]], // D=AB, E=AC, F=BC, G=ABC (Res III, 8 runs)
        // k = 8
        (8, 1) => &[&[0, 1, 2, 3, 4, 5, 6]], // H = ABCDEFG (Res VIII, 128 runs)
        (8, 2) => &[&[0, 1, 2, 3], &[0, 1, 4, 5]], // G = ABCD, H = ABEF (Res V, 64 runs)
        (8, 3) => &[&[0, 1, 2], &[0, 1, 3], &[1, 2, 3, 4]], // F=ABC, G=ABD, H=BCDE (Res IV, 32 runs, MA: A4=3, A5=4)
        (8, 4) => &[&[1, 2, 3], &[0, 2, 3], &[0, 1, 2], &[0, 1, 3]], // E=BCD, F=ACD, G=ABC, H=ABD (Res IV, 16 runs)
        // k = 9
        (9, 1) => &[&[0, 1, 2, 3, 4, 5, 6, 7]], // 9th = ABCDEFGH (Res IX, 256 runs)
        (9, 2) => &[&[0, 1, 2, 3, 4], &[2, 3, 4, 5, 6]], // H=ABCDE, I=CDEFG (Res VI, 128 runs, MA: A6=3)
        (9, 3) => &[&[0, 1, 2], &[0, 1, 3, 4], &[0, 2, 3, 5]], // G=ABC, H=ABDE, I=ACDF (Res IV, 64 runs, MA: A4=1, A5=4, A6=2)
        (9, 4) => &[&[1, 2, 3, 4], &[0, 2, 3, 4], &[0, 1, 3, 4], &[0, 1, 2, 4]], // F=BCDE, G=ACDE, H=ABDE, I=ABCE (Res IV, 32 runs, MA: A4=6, A5=8)
        (9, 5) => &[&[0, 1, 2], &[1, 2, 3], &[0, 2, 3], &[0, 1, 3], &[0, 1, 2, 3]], // E=ABC, F=BCD, G=ACD, H=ABD, I=ABCD (Res III, 16 runs, MA: A3=4, A4=14)
        // k = 10
        (10, 1) => &[&[0, 1, 2, 3, 4, 5, 6, 7, 8]], // Res X, 512 runs
        (10, 2) => &[&[0, 1, 2, 3, 4, 5], &[2, 3, 4, 5, 6, 7]], // Res VI, 256 runs (A6=1, A7=2)
        (10, 3) => &[&[0, 1, 2, 3], &[0, 1, 4, 5], &[0, 2, 4, 6]], // H=ABCD, I=ABEF, J=ACEG (Res V, 128 runs, A5=3, A6=3, A7=1)
        (10, 4) => &[&[1, 2, 3, 5], &[0, 2, 3, 5], &[0, 1, 3, 4], &[0, 1, 2, 4]], // G=BCDF, H=ACDF, I=ABDE, J=ABCE (Res IV, 64 runs, MA: A4=2, A5=8, A6=4)
        (10, 5) => &[&[0, 1, 2, 3], &[0, 1, 2, 4], &[0, 1, 3, 4], &[0, 2, 3, 4], &[1, 2, 3, 4]], // F=ABCD, G=ABCE, H=ABDE, I=ACDE, J=BCDE (Res IV, 32 runs, MA: A4=10, A5=16)
        (10, 6) => &[&[0, 1], &[0, 2], &[1, 2], &[0, 3], &[1, 2, 3], &[0, 1, 2, 3]], // E=AB, F=AC, G=BC, H=AD, I=BCD, J=ABCD (Res III, 16 runs, MA: A3=8, A4=18)
        _ => {
            return Err(DoeError::InvalidInput(format!(
                "No standard Resolution >= III 2^({}-{}) fractional factorial exists (requires k <= 2^(k-p) - 1)",
                k, p
            )));
        }
    };

    let q = k - p;
    Ok(specs
        .iter()
        .enumerate()
        .map(|(offset, srcs)| FractionalGenerator {
            target: q + offset,
            sources: srcs.to_vec(),
            sign: 1,
        })
        .collect())
}

fn find_factor_index_by_id(factors: &[FactorDef], token: &str) -> Option<usize> {
    factors
        .iter()
        .position(|f| f.id == token)
        .or_else(|| factors.iter().position(|f| f.id.eq_ignore_ascii_case(token)))
}

/// Parse custom generator strings like `"D=ABC"`, `"E = -A*B*C"`, `"F = +BCD"` and expand any
/// chained references so all generator right-hand sides express generated factors in terms of the
/// `k - p` base factors.
fn parse_custom_generators(
    factors: &[FactorDef],
    raw_gens: &[String],
) -> DoeResult<Vec<FractionalGenerator>> {
    if raw_gens.is_empty() {
        return Err(DoeError::InvalidInput(
            "custom_generators cannot be empty".to_string(),
        ));
    }

    // Prepare factor IDs sorted longest-first for greedy tokenization when no '*' delimiter is used.
    let mut id_order: Vec<(usize, String)> = factors
        .iter()
        .enumerate()
        .map(|(i, f)| (i, f.id.clone()))
        .collect();
    id_order.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

    let mut parsed = Vec::with_capacity(raw_gens.len());
    let mut targets_seen = BTreeSet::new();

    for raw in raw_gens {
        let eq_pos = raw.find('=').ok_or_else(|| {
            DoeError::ParseError(format!(
                "Invalid generator '{}': expected '=' (e.g. 'D=ABC')",
                raw
            ))
        })?;
        let lhs = raw[..eq_pos].trim();
        let rhs_raw = raw[eq_pos + 1..].trim();
        if lhs.is_empty() || rhs_raw.is_empty() {
            return Err(DoeError::ParseError(format!(
                "Invalid generator '{}': empty left-hand or right-hand side",
                raw
            )));
        }

        let target = find_factor_index_by_id(factors, lhs).ok_or_else(|| {
            DoeError::ParseError(format!(
                "Unknown factor '{}' on left-hand side of generator '{}'",
                lhs, raw
            ))
        })?;
        if !targets_seen.insert(target) {
            return Err(DoeError::InvalidInput(format!(
                "Factor '{}' appears as the target of multiple generators",
                factors[target].id
            )));
        }

        let mut sign: i8 = 1;
        let mut rhs = rhs_raw;
        loop {
            rhs = rhs.trim_start();
            if let Some(rest) = rhs.strip_prefix('+') {
                rhs = rest;
            } else if let Some(rest) = rhs.strip_prefix('-') {
                sign = -sign;
                rhs = rest;
            } else {
                break;
            }
        }
        if rhs.is_empty() {
            return Err(DoeError::ParseError(format!(
                "Invalid generator '{}': no source factors on right-hand side",
                raw
            )));
        }

        let mut sources = Vec::new();
        if rhs.contains('*') || rhs.contains(char::is_whitespace) {
            for part in rhs
                .split(|c: char| c == '*' || c.is_whitespace())
                .filter(|s| !s.is_empty())
            {
                let idx = find_factor_index_by_id(factors, part).ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "Unknown factor '{}' in generator '{}'",
                        part, raw
                    ))
                })?;
                sources.push(idx);
            }
        } else {
            let mut rest = rhs;
            while !rest.is_empty() {
                let mut matched = None;
                for (idx, id) in &id_order {
                    if rest.len() >= id.len()
                        && rest.is_char_boundary(id.len())
                        && rest[..id.len()].eq_ignore_ascii_case(id)
                    {
                        matched = Some((*idx, id.len()));
                        break;
                    }
                }
                if let Some((idx, consumed)) = matched {
                    sources.push(idx);
                    rest = &rest[consumed..];
                } else {
                    return Err(DoeError::ParseError(format!(
                        "Cannot parse token starting at '{}' in generator '{}'",
                        rest, raw
                    )));
                }
            }
        }

        if sources.is_empty() {
            return Err(DoeError::ParseError(format!(
                "Generator '{}' has no source factors",
                raw
            )));
        }
        // Check for duplicate factors or self-reference in RHS
        let mut seen_src = BTreeSet::new();
        for &s in &sources {
            if s == target {
                return Err(DoeError::InvalidInput(format!(
                    "Generator '{}' references target factor '{}' on right-hand side",
                    raw, factors[target].id
                )));
            }
            if !seen_src.insert(s) {
                return Err(DoeError::InvalidInput(format!(
                    "Generator '{}' lists factor '{}' more than once",
                    raw, factors[s].id
                )));
            }
        }
        sources.sort_unstable();
        parsed.push(FractionalGenerator {
            target,
            sources,
            sign,
        });
    }

    // Expand chained generators so every RHS contains only base (non-target) factors.
    let gen_map: Vec<Option<usize>> = (0..factors.len())
        .map(|f_idx| parsed.iter().position(|g| g.target == f_idx))
        .collect();

    fn expand_factor(
        f_idx: usize,
        parsed: &[FractionalGenerator],
        gen_map: &[Option<usize>],
        visiting: &mut Vec<bool>,
    ) -> DoeResult<(Vec<usize>, i8)> {
        if let Some(g_pos) = gen_map[f_idx] {
            if visiting[f_idx] {
                return Err(DoeError::InvalidInput(
                    "Cyclic dependency detected in custom fractional generators".to_string(),
                ));
            }
            visiting[f_idx] = true;
            let g = &parsed[g_pos];
            let mut sign = g.sign;
            let mut parity_counts = BTreeSet::new();
            for &src in &g.sources {
                let (sub_srcs, sub_sign) = expand_factor(src, parsed, gen_map, visiting)?;
                sign *= sub_sign;
                for s in sub_srcs {
                    if !parity_counts.remove(&s) {
                        parity_counts.insert(s);
                    }
                }
            }
            visiting[f_idx] = false;
            Ok((parity_counts.into_iter().collect(), sign))
        } else {
            Ok((vec![f_idx], 1))
        }
    }

    let mut expanded = Vec::with_capacity(parsed.len());
    let mut visiting = vec![false; factors.len()];
    for g in &parsed {
        let (srcs, sign) = expand_factor(g.target, &parsed, &gen_map, &mut visiting)?;
        if srcs.len() < 2 {
            return Err(DoeError::InvalidInput(format!(
                "Generator for '{}' simplifies to fewer than 2 base factors (Resolution < III)",
                factors[g.target].id
            )));
        }
        expanded.push(FractionalGenerator {
            target: g.target,
            sources: srcs,
            sign,
        });
    }

    Ok(expanded)
}

fn compute_fractional_meta(
    factors: &[FactorDef],
    generators: &[FractionalGenerator],
) -> DoeResult<FractionalDesignMeta> {
    let k = factors.len();
    let p = generators.len();
    if p == 0 || p >= k {
        return Err(DoeError::InvalidInput(format!(
            "Invalid number of generators p = {} for k = {} factors",
            p, k
        )));
    }
    let q = k - p;
    if q > 15 {
        return Err(DoeError::InvalidInput(format!(
            "2^({}-{}) fractional factorial has 2^{} base runs, exceeding supported limit",
            k, p, q
        )));
    }
    if k > 63 {
        return Err(DoeError::InvalidInput(
            "Fractional factorial metadata supports up to 63 factors".to_string(),
        ));
    }

    // Build defining word bitmasks for each generator: I = sign * target * prod(sources).
    let mut word_masks: Vec<(u64, i8)> = Vec::with_capacity(p);
    let mut gen_strings = Vec::with_capacity(p);
    for g in generators {
        let mut mask = 1u64 << g.target;
        let mut rhs_str = String::new();
        if g.sign < 0 {
            rhs_str.push('-');
        }
        for &s in &g.sources {
            mask |= 1u64 << s;
            rhs_str.push_str(&factors[s].id);
        }
        word_masks.push((mask, g.sign));
        gen_strings.push(format!("{} = {}", factors[g.target].id, rhs_str));
    }

    if p > 16 {
        return Err(DoeError::InvalidInput(format!(
            "Too many generators (p = {}) to enumerate full defining relation",
            p
        )));
    }

    let num_words = (1usize << p) - 1;
    let mut raw_words: Vec<(usize, u64, i8)> = Vec::with_capacity(num_words);
    let mut counts = vec![0usize; k + 1];
    let mut min_len = usize::MAX;

    for comb in 1..=num_words {
        let mut w_mask = 0u64;
        let mut w_sign: i8 = 1;
        for (i, &(m, s)) in word_masks.iter().enumerate() {
            if ((comb >> i) & 1) == 1 {
                w_mask ^= m;
                w_sign *= s;
            }
        }
        let w_len = w_mask.count_ones() as usize;
        if w_len < 3 {
            return Err(DoeError::InvalidInput(format!(
                "Generators produce a defining word of length {} ({}), creating aliased main effects (Resolution < III)",
                w_len,
                format_mask_label(w_mask, factors)
            )));
        }
        min_len = min_len.min(w_len);
        counts[w_len] += 1;
        raw_words.push((w_len, w_mask, w_sign));
    }

    raw_words.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let defining_relation: Vec<String> = raw_words
        .into_iter()
        .map(|(_, m, s)| {
            let lbl = format_mask_label(m, factors);
            if s < 0 {
                format!("-{}", lbl)
            } else {
                lbl
            }
        })
        .collect();

    let word_length_pattern: Vec<(usize, usize)> = (3..=k)
        .filter_map(|len| {
            if counts[len] > 0 {
                Some((len, counts[len]))
            } else {
                None
            }
        })
        .collect();

    Ok(FractionalDesignMeta {
        k,
        p,
        base_runs: 1usize << q,
        resolution: min_len,
        generators: gen_strings,
        defining_relation,
        word_length_pattern,
    })
}

/// Compute the full defining relation, resolution, and word-length pattern for a 2^(k-p)
/// fractional factorial design (using either standard minimum-aberration or custom generators).
pub fn fractional_defining_relation(
    factors: &[FactorDef],
    fraction_p: usize,
    custom_generators: Option<&[String]>,
) -> DoeResult<FractionalDesignMeta> {
    let norm_factors = validate_and_normalize_factors(factors, 3, true, false, false)?;
    let gens = match custom_generators {
        Some(raw) => {
            if fraction_p != 0 && fraction_p != raw.len() {
                return Err(DoeError::InvalidInput(format!(
                    "fraction_p ({}) does not match custom_generators length ({})",
                    fraction_p,
                    raw.len()
                )));
            }
            parse_custom_generators(&norm_factors, raw)?
        }
        None => standard_fractional_generators(norm_factors.len(), fraction_p)?,
    };
    compute_fractional_meta(&norm_factors, &gens)
}

/// Generate a 2^(k-p) fractional factorial design using standard Design-Expert minimum-aberration
/// generators (k = 3..=10) or user-supplied custom generator strings.
pub fn generate_fractional_factorial(
    config: &FractionalFactorialConfig,
) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 3, true, false, false)?;
    if config.replicates == 0 {
        return Err(DoeError::InvalidInput(
            "replicates must be at least 1".to_string(),
        ));
    }

    let gens = match &config.custom_generators {
        Some(raw) => {
            if config.fraction_p != 0 && config.fraction_p != raw.len() {
                return Err(DoeError::InvalidInput(format!(
                    "fraction_p ({}) does not match custom_generators length ({})",
                    config.fraction_p,
                    raw.len()
                )));
            }
            parse_custom_generators(&factors, raw)?
        }
        None => standard_fractional_generators(factors.len(), config.fraction_p)?,
    };

    let meta = compute_fractional_meta(&factors, &gens)?;
    let k = factors.len();
    let p = gens.len();
    let q = k - p;
    let base_runs = meta.base_runs;

    let total_fact_runs = base_runs.checked_mul(config.replicates).ok_or_else(|| {
        DoeError::InvalidInput("Design size overflows maximum supported runs".to_string())
    })?;
    if total_fact_runs > MAX_GENERATED_RUNS {
        return Err(DoeError::InvalidInput(format!(
            "Total fractional runs ({}) exceeds safety limit ({})",
            total_fact_runs, MAX_GENERATED_RUNS
        )));
    }

    let generated_set: BTreeSet<usize> = gens.iter().map(|g| g.target).collect();
    let base_indices: Vec<usize> = (0..k).filter(|i| !generated_set.contains(i)).collect();
    debug_assert_eq!(base_indices.len(), q);

    let mut block_rows = Vec::with_capacity(total_fact_runs + config.center_points);
    for _ in 0..config.replicates {
        for i in 0..base_runs {
            let mut coded = vec![0.0_f64; k];
            for (bit, &f_idx) in base_indices.iter().enumerate() {
                coded[f_idx] = if ((i >> bit) & 1) == 1 { 1.0 } else { -1.0 };
            }
            for g in &gens {
                let prod: f64 = g.sources.iter().map(|&s| coded[s]).product();
                coded[g.target] = (g.sign as f64) * prod;
            }
            let vals: Vec<FactorValue> = factors
                .iter()
                .enumerate()
                .map(|(idx, f)| decode_coded_level(f, coded[idx]))
                .collect::<DoeResult<Vec<_>>>()?;
            block_rows.push(RunRow {
                std_order: 0,
                run_order: 0,
                block: 1,
                point_type: PointType::Factorial,
                factors: vals,
                responses: vec![None; config.responses.len()],
                ignored: false,
                note: String::new(),
            });
        }
    }

    let centers = build_center_rows_for_block(
        &factors,
        config.responses.len(),
        1,
        &block_rows,
        config.center_points,
    )?;
    block_rows.extend(centers);

    let rows = finalize_rows(vec![block_rows], config.randomize, config.seed);
    let notes = format!(
        "2^({}-{}) Fractional Factorial (Resolution {}); Generators: {}; Defining relation: I = {}",
        meta.k,
        meta.p,
        roman_resolution(meta.resolution),
        meta.generators.join(", "),
        meta.defining_relation.join(" = ")
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("2^({}-{}) Fractional Factorial", k, p)
        } else {
            config.name.clone()
        },
        kind: DesignKind::FractionalFactorial,
        factors,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

fn roman_resolution(res: usize) -> String {
    match res {
        3 => "III".to_string(),
        4 => "IV".to_string(),
        5 => "V".to_string(),
        6 => "VI".to_string(),
        7 => "VII".to_string(),
        8 => "VIII".to_string(),
        9 => "IX".to_string(),
        10 => "X".to_string(),
        other => other.to_string(),
    }
}

// ============================================================================
// 3. Plackett-Burman Screening Designs (12, 16, 20, 24 runs)
// ============================================================================

/// Configuration for a Plackett-Burman screening design (12, 16, 20, or 24 runs).
#[derive(Debug, Clone, PartialEq)]
pub struct PlackettBurmanConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    /// Number of base PB runs: 12, 16, 20, or 24 (or 0 to auto-select the smallest valid size > factors.len()).
    pub num_runs: usize,
    pub replicates: usize,
    pub center_points: usize,
    pub randomize: bool,
    pub seed: u64,
}

impl PlackettBurmanConfig {
    pub fn new(factors: Vec<FactorDef>, responses: Vec<ResponseDef>, num_runs: usize) -> Self {
        let label_n = if num_runs == 0 {
            [12, 16, 20, 24]
                .into_iter()
                .find(|&n| factors.len() < n)
                .unwrap_or(24)
        } else {
            num_runs
        };
        Self {
            name: format!("Plackett-Burman ({}-run)", label_n),
            factors,
            responses,
            num_runs,
            replicates: 1,
            center_points: 0,
            randomize: false,
            seed: 42,
        }
    }
}

// Exact Plackett & Burman (1946) cyclic generating rows for N = 12, 20, 24.
const PB12_GEN: [i8; 11] = [1, 1, -1, 1, 1, 1, -1, -1, -1, 1, -1];
const PB20_GEN: [i8; 19] = [
    1, 1, -1, -1, 1, 1, 1, 1, -1, 1, -1, 1, -1, -1, -1, -1, 1, 1, -1,
];
const PB24_GEN: [i8; 23] = [
    1, 1, 1, 1, 1, -1, 1, -1, 1, 1, -1, -1, 1, 1, -1, -1, 1, -1, 1, -1, -1, -1, -1,
];

fn build_cyclic_pb_matrix(gen: &[i8]) -> Vec<Vec<i8>> {
    let m = gen.len();
    let mut mat = Vec::with_capacity(m + 1);
    for r in 0..m {
        let mut row = Vec::with_capacity(m);
        for c in 0..m {
            row.push(gen[(c + m - r) % m]);
        }
        mat.push(row);
    }
    mat.push(vec![-1i8; m]);
    mat
}

fn build_hadamard16_matrix() -> Vec<Vec<i8>> {
    // Sylvester-Hadamard H_16 excluding the all-constant intercept column (15 orthogonal columns).
    // Row ordering places the all-(-1) row last for consistency with cyclic PB12/20/24.
    let mut mat = Vec::with_capacity(16);
    for r in (1usize..16).chain(std::iter::once(0usize)) {
        let mut row = Vec::with_capacity(15);
        for col in 1usize..16 {
            let val = if (r & col).count_ones() % 2 == 0 {
                -1i8
            } else {
                1i8
            };
            row.push(val);
        }
        mat.push(row);
    }
    mat
}

/// Generate a 12, 16, 20, or 24-run Plackett-Burman screening design for up to `N - 1` factors
/// (numeric and/or 2-level categoric), with optional replication, center points, and randomization.
pub fn generate_plackett_burman(config: &PlackettBurmanConfig) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 1, true, false, false)?;
    let k = factors.len();
    if config.replicates == 0 {
        return Err(DoeError::InvalidInput(
            "replicates must be at least 1".to_string(),
        ));
    }

    let num_runs = if config.num_runs == 0 {
        [12usize, 16, 20, 24]
            .into_iter()
            .find(|&n| k < n)
            .ok_or_else(|| {
                DoeError::InvalidInput(format!(
                    "Plackett-Burman supports at most 23 factors (for N=24), got {}",
                    k
                ))
            })?
    } else {
        config.num_runs
    };

    let matrix = match num_runs {
        12 => build_cyclic_pb_matrix(&PB12_GEN),
        16 => build_hadamard16_matrix(),
        20 => build_cyclic_pb_matrix(&PB20_GEN),
        24 => build_cyclic_pb_matrix(&PB24_GEN),
        other => {
            return Err(DoeError::InvalidInput(format!(
                "Plackett-Burman num_runs must be 12, 16, 20, or 24 (or 0 for auto), got {}",
                other
            )));
        }
    };

    if k >= num_runs {
        return Err(DoeError::InvalidInput(format!(
            "{}-run Plackett-Burman design supports at most {} factors, got {}",
            num_runs,
            num_runs - 1,
            k
        )));
    }

    let mut block_rows = Vec::with_capacity(num_runs * config.replicates + config.center_points);
    for _ in 0..config.replicates {
        for pb_row in &matrix {
            let mut vals = Vec::with_capacity(k);
            for (j, f) in factors.iter().enumerate() {
                vals.push(decode_coded_level(f, pb_row[j] as f64)?);
            }
            block_rows.push(RunRow {
                std_order: 0,
                run_order: 0,
                block: 1,
                point_type: PointType::Factorial,
                factors: vals,
                responses: vec![None; config.responses.len()],
                ignored: false,
                note: String::new(),
            });
        }
    }

    let centers = build_center_rows_for_block(
        &factors,
        config.responses.len(),
        1,
        &block_rows,
        config.center_points,
    )?;
    block_rows.extend(centers);

    let rows = finalize_rows(vec![block_rows], config.randomize, config.seed);
    let dummy_cols = (num_runs - 1) - k;
    let notes = format!(
        "{}-run Plackett-Burman Screening Design ({} factor(s), {} dummy column(s), {} replicate(s), {} center point(s))",
        num_runs, k, dummy_cols, config.replicates, config.center_points
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("Plackett-Burman ({}-run)", num_runs)
        } else {
            config.name.clone()
        },
        kind: DesignKind::PlackettBurman,
        factors,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

// ============================================================================
// 4. General Multi-Level Factorial (One-Way, Two-Way, Multi-Way ANOVA)
// ============================================================================

/// Factor specification for a General (Multi-Level) Factorial design.
#[derive(Debug, Clone, PartialEq)]
pub enum GeneralFactorSpec {
    /// Numeric factor with explicit discrete levels (min and max become `low` and `high` in `FactorDef`).
    Numeric {
        id: String,
        name: String,
        units: String,
        levels: Vec<f64>,
    },
    /// Categoric factor with explicit level names.
    Categoric {
        id: String,
        name: String,
        units: String,
        levels: Vec<String>,
    },
}

impl GeneralFactorSpec {
    pub fn numeric(
        id: impl Into<String>,
        name: impl Into<String>,
        units: impl Into<String>,
        levels: Vec<f64>,
    ) -> Self {
        Self::Numeric {
            id: id.into(),
            name: name.into(),
            units: units.into(),
            levels,
        }
    }

    pub fn categoric(
        id: impl Into<String>,
        name: impl Into<String>,
        units: impl Into<String>,
        levels: Vec<String>,
    ) -> Self {
        Self::Categoric {
            id: id.into(),
            name: name.into(),
            units: units.into(),
            levels,
        }
    }

    pub fn num_levels(&self) -> usize {
        match self {
            GeneralFactorSpec::Numeric { levels, .. } => levels.len(),
            GeneralFactorSpec::Categoric { levels, .. } => levels.len(),
        }
    }
}

/// Configuration for a General Multi-Level Factorial design (Cartesian product across all factor levels).
#[derive(Debug, Clone, PartialEq)]
pub struct GeneralFactorialConfig {
    pub name: String,
    pub factors: Vec<GeneralFactorSpec>,
    pub responses: Vec<ResponseDef>,
    pub replicates: usize,
    pub num_blocks: usize,
    pub randomize: bool,
    pub seed: u64,
}

impl GeneralFactorialConfig {
    pub fn new(factors: Vec<GeneralFactorSpec>, responses: Vec<ResponseDef>) -> Self {
        Self {
            name: "General Factorial".to_string(),
            factors,
            responses,
            replicates: 1,
            num_blocks: 1,
            randomize: false,
            seed: 42,
        }
    }
}

/// Generate a full General Factorial design (Cartesian product over arbitrary discrete numeric
/// level vectors and/or categoric factor levels), covering One-Way, Two-Way, and Multi-Way ANOVA
/// with replication, blocking, and randomization.
pub fn generate_general_factorial(config: &GeneralFactorialConfig) -> DoeResult<DesignTable> {
    if config.factors.is_empty() {
        return Err(DoeError::InvalidInput(
            "General factorial requires at least 1 factor".to_string(),
        ));
    }
    if config.replicates == 0 {
        return Err(DoeError::InvalidInput(
            "replicates must be at least 1".to_string(),
        ));
    }
    if config.num_blocks == 0 {
        return Err(DoeError::InvalidInput(
            "num_blocks must be at least 1".to_string(),
        ));
    }

    let mut factor_defs = Vec::with_capacity(config.factors.len());
    let mut level_values: Vec<Vec<FactorValue>> = Vec::with_capacity(config.factors.len());
    let mut seen_ids = BTreeSet::new();

    for (idx, spec) in config.factors.iter().enumerate() {
        match spec {
            GeneralFactorSpec::Numeric {
                id,
                name,
                units,
                levels,
            } => {
                let norm_id = if id.trim().is_empty() {
                    factor_symbol(idx)
                } else {
                    id.clone()
                };
                if !seen_ids.insert(norm_id.clone()) {
                    return Err(DoeError::InvalidInput(format!(
                        "Duplicate factor ID '{}'",
                        norm_id
                    )));
                }
                if levels.len() < 2 {
                    return Err(DoeError::InvalidInput(format!(
                        "Numeric factor '{}' must have at least 2 levels",
                        norm_id
                    )));
                }
                for &v in levels {
                    if !v.is_finite() {
                        return Err(DoeError::InvalidInput(format!(
                            "Numeric factor '{}' contains non-finite level {}",
                            norm_id, v
                        )));
                    }
                }
                // Reject duplicate numeric levels
                for i in 0..levels.len() {
                    for j in (i + 1)..levels.len() {
                        if (levels[i] - levels[j]).abs() < 1e-15 {
                            return Err(DoeError::InvalidInput(format!(
                                "Numeric factor '{}' contains duplicate level {}",
                                norm_id, levels[i]
                            )));
                        }
                    }
                }
                let low = levels.iter().copied().fold(f64::INFINITY, f64::min);
                let high = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                factor_defs.push(FactorDef::numeric(norm_id, name.clone(), units.clone(), low, high));
                level_values.push(levels.iter().map(|&v| FactorValue::Numeric(v)).collect());
            }
            GeneralFactorSpec::Categoric {
                id,
                name,
                units,
                levels,
            } => {
                let norm_id = if id.trim().is_empty() {
                    factor_symbol(idx)
                } else {
                    id.clone()
                };
                if !seen_ids.insert(norm_id.clone()) {
                    return Err(DoeError::InvalidInput(format!(
                        "Duplicate factor ID '{}'",
                        norm_id
                    )));
                }
                if levels.len() < 2 {
                    return Err(DoeError::InvalidInput(format!(
                        "Categoric factor '{}' must have at least 2 levels",
                        norm_id
                    )));
                }
                let mut seen_lvl = BTreeSet::new();
                for lvl in levels {
                    if lvl.trim().is_empty() {
                        return Err(DoeError::InvalidInput(format!(
                            "Categoric factor '{}' contains an empty level label",
                            norm_id
                        )));
                    }
                    if !seen_lvl.insert(lvl.clone()) {
                        return Err(DoeError::InvalidInput(format!(
                            "Categoric factor '{}' has duplicate level '{}'",
                            norm_id, lvl
                        )));
                    }
                }
                factor_defs.push(FactorDef::categoric(
                    norm_id,
                    name.clone(),
                    units.clone(),
                    levels.clone(),
                ));
                level_values.push(
                    levels
                        .iter()
                        .map(|s| FactorValue::Categoric(s.clone()))
                        .collect(),
                );
            }
        }
    }

    let level_counts: Vec<usize> = level_values.iter().map(|v| v.len()).collect();
    let mut base_runs = 1usize;
    for &c in &level_counts {
        base_runs = base_runs.checked_mul(c).ok_or_else(|| {
            DoeError::InvalidInput("General factorial run count overflowed".to_string())
        })?;
        if base_runs > MAX_GENERATED_RUNS {
            return Err(DoeError::InvalidInput(format!(
                "General factorial treatment count exceeds safety limit ({})",
                MAX_GENERATED_RUNS
            )));
        }
    }
    let total_runs = base_runs.checked_mul(config.replicates).ok_or_else(|| {
        DoeError::InvalidInput("General factorial run count overflowed".to_string())
    })?;
    if total_runs > MAX_GENERATED_RUNS {
        return Err(DoeError::InvalidInput(format!(
            "Total runs ({}) exceeds safety limit ({})",
            total_runs, MAX_GENERATED_RUNS
        )));
    }
    if total_runs % config.num_blocks != 0 {
        return Err(DoeError::InvalidInput(format!(
            "Total runs ({}) must be divisible by num_blocks ({})",
            total_runs, config.num_blocks
        )));
    }

    let rep_blocks = gcd(config.replicates, config.num_blocks);
    let sub_blocks = config.num_blocks / rep_blocks;
    let reps_per_rep_block = config.replicates / rep_blocks;

    // Factors whose level counts are divisible by `sub_blocks` provide balanced modular confounding.
    let mod_factors: Vec<usize> = if sub_blocks > 1 {
        level_counts
            .iter()
            .enumerate()
            .filter_map(|(i, &c)| if c % sub_blocks == 0 { Some(i) } else { None })
            .collect()
    } else {
        Vec::new()
    };

    let mut rows_by_block: Vec<Vec<RunRow>> = vec![Vec::new(); config.num_blocks];

    for rb in 0..rep_blocks {
        for _ in 0..reps_per_rep_block {
            for idx in 0..base_runs {
                // Mixed-radix decoding with factor 0 varying fastest (consistent with Yates order).
                let mut rem = idx;
                let mut coords = Vec::with_capacity(level_counts.len());
                let mut vals = Vec::with_capacity(level_counts.len());
                for (f_idx, &cnt) in level_counts.iter().enumerate() {
                    let level_i = rem % cnt;
                    rem /= cnt;
                    coords.push(level_i);
                    vals.push(level_values[f_idx][level_i].clone());
                }

                let sub_blk = if sub_blocks == 1 {
                    0
                } else if !mod_factors.is_empty() {
                    mod_factors.iter().map(|&f_idx| coords[f_idx]).sum::<usize>() % sub_blocks
                } else {
                    idx % sub_blocks
                };

                let blk_idx = rb * sub_blocks + sub_blk;
                rows_by_block[blk_idx].push(RunRow {
                    std_order: 0,
                    run_order: 0,
                    block: blk_idx + 1,
                    point_type: PointType::Factorial,
                    factors: vals,
                    responses: vec![None; config.responses.len()],
                    ignored: false,
                    note: String::new(),
                });
            }
        }
    }

    let rows = finalize_rows(rows_by_block, config.randomize, config.seed);
    let dims_str: Vec<String> = level_counts.iter().map(|c| c.to_string()).collect();
    let notes = format!(
        "General Factorial ({}) ({} replicate(s), {} block(s), {} total runs)",
        dims_str.join(" × "),
        config.replicates,
        config.num_blocks,
        rows.len()
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("General Factorial ({})", dims_str.join("x"))
        } else {
            config.name.clone()
        },
        kind: DesignKind::GeneralFactorial,
        factors: factor_defs,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

// ============================================================================
// 5. Central Composite Design (CCD)
// ============================================================================

/// Axial distance (alpha) selection rule for Central Composite Designs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CcdAlpha {
    /// Rotatable CCD: `alpha = n_f^(1/4)`.
    Rotatable,
    /// Face-Centered CCD (CCF): `alpha = 1.0`.
    FaceCentered,
    /// Spherical CCD: `alpha = sqrt(k)`.
    Spherical,
    /// Orthogonal Quadratic CCD: `alpha = sqrt((sqrt(n_f * N) - n_f) / 2)` where `N = n_f + 2k + n_c`.
    OrthogonalQuadratic,
    /// Custom positive axial distance `alpha > 0`.
    Custom(f64),
}

impl CcdAlpha {
    pub fn as_str(&self) -> &'static str {
        match self {
            CcdAlpha::Rotatable => "Rotatable",
            CcdAlpha::FaceCentered => "Face-Centered",
            CcdAlpha::Spherical => "Spherical",
            CcdAlpha::OrthogonalQuadratic => "Orthogonal Quadratic",
            CcdAlpha::Custom(_) => "Custom",
        }
    }
}

/// Compute the exact numeric axial distance `alpha` for a CCD with `k` factors,
/// `n_f` factorial points, and `n_c` total center points.
pub fn compute_ccd_alpha(alpha: CcdAlpha, k: usize, n_f: usize, n_c: usize) -> DoeResult<f64> {
    if k < 2 || n_f == 0 {
        return Err(DoeError::InvalidInput(
            "CCD alpha calculation requires k >= 2 and n_f >= 1".to_string(),
        ));
    }
    match alpha {
        CcdAlpha::Rotatable => Ok((n_f as f64).powf(0.25)),
        CcdAlpha::FaceCentered => Ok(1.0),
        CcdAlpha::Spherical => Ok((k as f64).sqrt()),
        CcdAlpha::OrthogonalQuadratic => {
            let nf = n_f as f64;
            let n_total = (n_f + 2 * k + n_c) as f64;
            let val = (((nf * n_total).sqrt() - nf) / 2.0).sqrt();
            Ok(val)
        }
        CcdAlpha::Custom(a) => {
            if !a.is_finite() || a <= 0.0 {
                return Err(DoeError::InvalidInput(format!(
                    "Custom CCD alpha must be finite and > 0, got {}",
                    a
                )));
            }
            Ok(a)
        }
    }
}

/// Configuration for a Central Composite Design (CCD).
#[derive(Debug, Clone, PartialEq)]
pub struct CcdConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    pub alpha: CcdAlpha,
    /// Use the Resolution >= V half-fraction 2^(k-1) for the cube portion (requires k >= 5).
    pub half_fraction: bool,
    /// Center points in the factorial (cube) block. When `blocks == 1`, total center points
    /// is `center_points_factorial + center_points_axial`.
    pub center_points_factorial: usize,
    /// Center points in the axial (star) block (added to total center points when `blocks == 1`).
    pub center_points_axial: usize,
    /// Number of blocks: 1 (single block) or 2 (Block 1 = cube + factorial centers, Block 2 = star + axial centers).
    pub blocks: usize,
    pub randomize: bool,
    pub seed: u64,
}

impl CcdConfig {
    /// Create a single-block CCD configuration with `center_points` total center points.
    pub fn new(
        factors: Vec<FactorDef>,
        responses: Vec<ResponseDef>,
        alpha: CcdAlpha,
        center_points: usize,
    ) -> Self {
        let name = format!("Central Composite Design (k={})", factors.len());
        Self {
            name,
            factors,
            responses,
            alpha,
            half_fraction: false,
            center_points_factorial: center_points,
            center_points_axial: 0,
            blocks: 1,
            randomize: false,
            seed: 42,
        }
    }

    /// Create a Design-Expert 2-block (Cube vs. Star) CCD configuration.
    pub fn blocked(
        factors: Vec<FactorDef>,
        responses: Vec<ResponseDef>,
        alpha: CcdAlpha,
        center_points_factorial: usize,
        center_points_axial: usize,
    ) -> Self {
        let name = format!("Central Composite Design (k={}, 2 blocks)", factors.len());
        Self {
            name,
            factors,
            responses,
            alpha,
            half_fraction: false,
            center_points_factorial,
            center_points_axial,
            blocks: 2,
            randomize: false,
            seed: 42,
        }
    }
}

/// Generate a Central Composite Design (CCD) for `k >= 2` numeric factors supporting full or
/// half-fraction (k >= 5) factorial cubes, all 5 `CcdAlpha` modes, 1-block or Design-Expert
/// 2-block cube/star splits, and within-block randomization.
pub fn generate_ccd(config: &CcdConfig) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 2, false, true, false)?;
    let k = factors.len();

    if config.half_fraction && k < 5 {
        return Err(DoeError::InvalidInput(format!(
            "Half-fraction CCD requires at least 5 numeric factors (Resolution V), got {}",
            k
        )));
    }
    let cube_exp = if config.half_fraction { k - 1 } else { k };
    if cube_exp > 12 {
        return Err(DoeError::InvalidInput(format!(
            "CCD cube size 2^{} exceeds supported limit (max 2^12 = 4096 factorial runs)",
            cube_exp
        )));
    }
    if config.blocks != 1 && config.blocks != 2 {
        return Err(DoeError::InvalidInput(format!(
            "CCD supports 1 block or 2 blocks (cube vs star), got {}",
            config.blocks
        )));
    }

    let n_f = 1usize << cube_exp;
    let n_c = config
        .center_points_factorial
        .checked_add(config.center_points_axial)
        .ok_or_else(|| DoeError::InvalidInput("Center point count overflowed".to_string()))?;

    let alpha_val = compute_ccd_alpha(config.alpha, k, n_f, n_c)?;

    // Build factorial (cube) points in Yates order.
    let mut cube_rows = Vec::with_capacity(n_f);
    for i in 0..n_f {
        let mut coded = vec![0.0_f64; k];
        if config.half_fraction {
            let mut prod = 1.0_f64;
            for j in 0..(k - 1) {
                let c = if ((i >> j) & 1) == 1 { 1.0 } else { -1.0 };
                coded[j] = c;
                prod *= c;
            }
            coded[k - 1] = prod; // Principal half-fraction I = +AB...K
        } else {
            for j in 0..k {
                coded[j] = if ((i >> j) & 1) == 1 { 1.0 } else { -1.0 };
            }
        }
        let vals = factors
            .iter()
            .enumerate()
            .map(|(j, f)| decode_coded_level(f, coded[j]))
            .collect::<DoeResult<Vec<_>>>()?;
        cube_rows.push(RunRow {
            std_order: 0,
            run_order: 0,
            block: 1,
            point_type: PointType::Factorial,
            factors: vals,
            responses: vec![None; config.responses.len()],
            ignored: false,
            note: String::new(),
        });
    }

    // Build axial (star) points: for each factor j, (-alpha) then (+alpha).
    let axial_block = if config.blocks == 2 { 2 } else { 1 };
    let mut axial_rows = Vec::with_capacity(2 * k);
    for j in 0..k {
        for &sign in &[-1.0_f64, 1.0_f64] {
            let mut vals = Vec::with_capacity(k);
            for (idx, f) in factors.iter().enumerate() {
                let c = if idx == j { sign * alpha_val } else { 0.0 };
                vals.push(decode_coded_level(f, c)?);
            }
            axial_rows.push(RunRow {
                std_order: 0,
                run_order: 0,
                block: axial_block,
                point_type: PointType::Axial,
                factors: vals,
                responses: vec![None; config.responses.len()],
                ignored: false,
                note: String::new(),
            });
        }
    }

    let make_centers = |count: usize, blk: usize| -> DoeResult<Vec<RunRow>> {
        let center_vals = factors
            .iter()
            .map(|f| decode_coded_level(f, 0.0))
            .collect::<DoeResult<Vec<_>>>()?;
        Ok((0..count)
            .map(|_| RunRow {
                std_order: 0,
                run_order: 0,
                block: blk,
                point_type: PointType::Center,
                factors: center_vals.clone(),
                responses: vec![None; config.responses.len()],
                ignored: false,
                note: String::new(),
            })
            .collect())
    };

    let rows_by_block = if config.blocks == 1 {
        let mut blk1 = Vec::with_capacity(n_f + 2 * k + n_c);
        blk1.extend(cube_rows);
        blk1.extend(axial_rows);
        blk1.extend(make_centers(n_c, 1)?);
        vec![blk1]
    } else {
        let mut blk1 = Vec::with_capacity(n_f + config.center_points_factorial);
        blk1.extend(cube_rows);
        blk1.extend(make_centers(config.center_points_factorial, 1)?);

        let mut blk2 = Vec::with_capacity(2 * k + config.center_points_axial);
        blk2.extend(axial_rows);
        blk2.extend(make_centers(config.center_points_axial, 2)?);

        vec![blk1, blk2]
    };

    let rows = finalize_rows(rows_by_block, config.randomize, config.seed);
    let cube_desc = if config.half_fraction {
        format!("2^({}-1) half-fraction", k)
    } else {
        format!("2^{} full cube", k)
    };
    let notes = format!(
        "Central Composite Design (k={}, {}, n_f={}, n_a={}, n_c={}, alpha={:.6} [{}], {} block(s))",
        k,
        cube_desc,
        n_f,
        2 * k,
        n_c,
        alpha_val,
        config.alpha.as_str(),
        config.blocks
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("Central Composite Design (k={})", k)
        } else {
            config.name.clone()
        },
        kind: DesignKind::CentralComposite,
        factors,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

// ============================================================================
// 6. Box-Behnken Design (BBD) for k = 3..=7
// ============================================================================

/// Configuration for a Box-Behnken Response Surface Design (k = 3, 4, 5, 6, or 7 numeric factors).
#[derive(Debug, Clone, PartialEq)]
pub struct BoxBehnkenConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    /// Total number of center points (distributed evenly across blocks when `blocks > 1`).
    pub center_points: usize,
    /// Number of blocks: 1 (unblocked) for any k=3..=7, or standard orthogonal blocking
    /// (k=4: 3 blocks; k=5, 6, 7: 2 blocks).
    pub blocks: usize,
    pub randomize: bool,
    pub seed: u64,
}

impl BoxBehnkenConfig {
    pub fn new(
        factors: Vec<FactorDef>,
        responses: Vec<ResponseDef>,
        center_points: usize,
    ) -> Self {
        let name = format!("Box-Behnken Design (k={})", factors.len());
        Self {
            name,
            factors,
            responses,
            center_points,
            blocks: 1,
            randomize: false,
            seed: 42,
        }
    }
}

/// Generate a standard Box & Behnken (1960) response surface design for `k = 3, 4, 5, 6, or 7`
/// numeric factors with optional orthogonal blocking, center points, and randomization.
pub fn generate_box_behnken(config: &BoxBehnkenConfig) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 3, false, true, false)?;
    let k = factors.len();
    if k > 7 {
        return Err(DoeError::InvalidInput(format!(
            "Box-Behnken generator supports k = 3..=7 numeric factors, got {}",
            k
        )));
    }

    let valid_blocks: &[usize] = match k {
        3 => &[1],
        4 => &[1, 3],
        5 | 6 | 7 => &[1, 2],
        _ => unreachable!(),
    };
    if !valid_blocks.contains(&config.blocks) {
        return Err(DoeError::InvalidInput(format!(
            "Box-Behnken for k={} supports blocks in {:?}, got {}",
            k, valid_blocks, config.blocks
        )));
    }

    let mut rows_by_block: Vec<Vec<RunRow>> = vec![Vec::new(); config.blocks];

    let mut push_edge = |blk_idx: usize, coded: &[f64]| -> DoeResult<()> {
        let vals = factors
            .iter()
            .enumerate()
            .map(|(j, f)| decode_coded_level(f, coded[j]))
            .collect::<DoeResult<Vec<_>>>()?;
        rows_by_block[blk_idx].push(RunRow {
            std_order: 0,
            run_order: 0,
            block: blk_idx + 1,
            point_type: PointType::Edge,
            factors: vals,
            responses: vec![None; config.responses.len()],
            ignored: false,
            note: String::new(),
        });
        Ok(())
    };

    match k {
        3 => {
            // 3 pairs x 2^2 = 12 edge points
            let pairs = [(0usize, 1usize), (0, 2), (1, 2)];
            for &(a, b) in &pairs {
                for i in 0..4usize {
                    let mut coded = [0.0_f64; 3];
                    coded[a] = if (i & 1) == 1 { 1.0 } else { -1.0 };
                    coded[b] = if (i & 2) == 2 { 1.0 } else { -1.0 };
                    push_edge(0, &coded)?;
                }
            }
        }
        4 => {
            // 6 pairs x 2^2 = 24 edge points, partitioned into 3 orthogonal matchings
            let groups: [&[(usize, usize)]; 3] = [
                &[(0, 1), (2, 3)],
                &[(0, 2), (1, 3)],
                &[(0, 3), (1, 2)],
            ];
            for (g_idx, pairs) in groups.iter().enumerate() {
                let blk = if config.blocks == 3 { g_idx } else { 0 };
                for &(a, b) in *pairs {
                    for i in 0..4usize {
                        let mut coded = [0.0_f64; 4];
                        coded[a] = if (i & 1) == 1 { 1.0 } else { -1.0 };
                        coded[b] = if (i & 2) == 2 { 1.0 } else { -1.0 };
                        push_edge(blk, &coded)?;
                    }
                }
            }
        }
        5 => {
            // 10 pairs x 2^2 = 40 edge points, partitioned into 2 orthogonal 5-cycles
            let groups: [&[(usize, usize)]; 2] = [
                &[(0, 1), (1, 2), (2, 3), (3, 4), (0, 4)],
                &[(0, 2), (2, 4), (1, 4), (1, 3), (0, 3)],
            ];
            for (g_idx, pairs) in groups.iter().enumerate() {
                let blk = if config.blocks == 2 { g_idx } else { 0 };
                for &(a, b) in *pairs {
                    for i in 0..4usize {
                        let mut coded = [0.0_f64; 5];
                        coded[a] = if (i & 1) == 1 { 1.0 } else { -1.0 };
                        coded[b] = if (i & 2) == 2 { 1.0 } else { -1.0 };
                        push_edge(blk, &coded)?;
                    }
                }
            }
        }
        6 => {
            // Standard Box-Behnken (1960) PBIBD(2): 6 triples x 2^3 = 48 edge points.
            // Splitting each 2^3 by a*b*c = -1 vs +1 yields 2 strictly orthogonal blocks of 24.
            let triples = [
                (0usize, 1usize, 3usize),
                (1, 2, 4),
                (2, 3, 5),
                (0, 3, 4),
                (1, 4, 5),
                (0, 2, 5),
            ];
            for &(a, b, c) in &triples {
                for i in 0..8usize {
                    let mut coded = [0.0_f64; 6];
                    let va = if (i & 1) == 1 { 1.0 } else { -1.0 };
                    let vb = if (i & 2) == 2 { 1.0 } else { -1.0 };
                    let vc = if (i & 4) == 4 { 1.0 } else { -1.0 };
                    coded[a] = va;
                    coded[b] = vb;
                    coded[c] = vc;
                    let blk = if config.blocks == 2 {
                        if va * vb * vc < 0.0 { 0 } else { 1 }
                    } else {
                        0
                    };
                    push_edge(blk, &coded)?;
                }
            }
        }
        7 => {
            // Standard Box-Behnken (1960) BIBD (Fano plane): 7 triples x 2^3 = 56 edge points.
            // Splitting each 2^3 by a*b*c = -1 vs +1 yields 2 strictly orthogonal blocks of 28.
            let triples = [
                (0usize, 1usize, 3usize),
                (1, 2, 4),
                (2, 3, 5),
                (3, 4, 6),
                (0, 4, 5),
                (1, 5, 6),
                (0, 2, 6),
            ];
            for &(a, b, c) in &triples {
                for i in 0..8usize {
                    let mut coded = [0.0_f64; 7];
                    let va = if (i & 1) == 1 { 1.0 } else { -1.0 };
                    let vb = if (i & 2) == 2 { 1.0 } else { -1.0 };
                    let vc = if (i & 4) == 4 { 1.0 } else { -1.0 };
                    coded[a] = va;
                    coded[b] = vb;
                    coded[c] = vc;
                    let blk = if config.blocks == 2 {
                        if va * vb * vc < 0.0 { 0 } else { 1 }
                    } else {
                        0
                    };
                    push_edge(blk, &coded)?;
                }
            }
        }
        _ => unreachable!(),
    }

    // Distribute center points evenly across blocks.
    let center_vals = factors
        .iter()
        .map(|f| decode_coded_level(f, 0.0))
        .collect::<DoeResult<Vec<_>>>()?;
    let base_centers = config.center_points / config.blocks;
    let rem_centers = config.center_points % config.blocks;
    for (blk_idx, blk_rows) in rows_by_block.iter_mut().enumerate() {
        let count = base_centers + usize::from(blk_idx < rem_centers);
        for _ in 0..count {
            blk_rows.push(RunRow {
                std_order: 0,
                run_order: 0,
                block: blk_idx + 1,
                point_type: PointType::Center,
                factors: center_vals.clone(),
                responses: vec![None; config.responses.len()],
                ignored: false,
                note: String::new(),
            });
        }
    }

    let edge_count: usize = rows_by_block
        .iter()
        .flatten()
        .filter(|r| r.point_type == PointType::Edge)
        .count();
    let rows = finalize_rows(rows_by_block, config.randomize, config.seed);
    let notes = format!(
        "Box-Behnken Design (k={}, {} edge + {} center = {} runs, {} block(s))",
        k,
        edge_count,
        config.center_points,
        rows.len(),
        config.blocks
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("Box-Behnken Design (k={})", k)
        } else {
            config.name.clone()
        },
        kind: DesignKind::BoxBehnken,
        factors,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

// ============================================================================
// 7. Historical Data Design
// ============================================================================

/// Create a validated [`DesignTable`] with [`DesignKind::HistoricalData`] from arbitrary
/// user-provided factors, responses, and run rows.
pub fn generate_historical_data(
    name: impl Into<String>,
    factors: Vec<FactorDef>,
    responses: Vec<ResponseDef>,
    mut rows: Vec<RunRow>,
    notes: impl Into<String>,
) -> DoeResult<DesignTable> {
    let norm_factors = validate_and_normalize_factors(&factors, 1, false, false, true)?;
    if rows.is_empty() {
        return Err(DoeError::InsufficientData(
            "Historical data design requires at least one run row".to_string(),
        ));
    }

    let mut seen_resp_ids = BTreeSet::new();
    for r in &responses {
        if !r.id.trim().is_empty() && !seen_resp_ids.insert(r.id.clone()) {
            return Err(DoeError::InvalidInput(format!(
                "Duplicate response ID '{}'",
                r.id
            )));
        }
    }

    for (row_idx, row) in rows.iter_mut().enumerate() {
        if row.factors.len() != norm_factors.len() {
            return Err(DoeError::InvalidInput(format!(
                "Row {} has {} factor value(s), expected {}",
                row_idx + 1,
                row.factors.len(),
                norm_factors.len()
            )));
        }
        if row.responses.len() != responses.len() {
            return Err(DoeError::InvalidInput(format!(
                "Row {} has {} response slot(s), expected {}",
                row_idx + 1,
                row.responses.len(),
                responses.len()
            )));
        }

        for (f_idx, (val, def)) in row.factors.iter().zip(norm_factors.iter()).enumerate() {
            match (&def.kind, val) {
                (FactorType::Numeric { .. }, FactorValue::Numeric(v)) => {
                    if !v.is_finite() {
                        return Err(DoeError::InvalidInput(format!(
                            "Row {} factor '{}' has non-finite numeric value {}",
                            row_idx + 1,
                            def.id,
                            v
                        )));
                    }
                }
                (FactorType::Categoric { levels }, FactorValue::Categoric(s)) => {
                    if !levels.iter().any(|l| l == s) {
                        return Err(DoeError::InvalidInput(format!(
                            "Row {} factor '{}' has unknown categoric level '{}' (allowed: {:?})",
                            row_idx + 1,
                            def.id,
                            s,
                            levels
                        )));
                    }
                }
                _ => {
                    return Err(DoeError::InvalidInput(format!(
                        "Row {} factor {} ('{}') value type does not match factor definition",
                        row_idx + 1,
                        f_idx + 1,
                        def.id
                    )));
                }
            }
        }

        for (r_idx, resp) in row.responses.iter().enumerate() {
            if let Some(y) = resp {
                if !y.is_finite() {
                    return Err(DoeError::InvalidInput(format!(
                        "Row {} response {} has non-finite value {}",
                        row_idx + 1,
                        r_idx + 1,
                        y
                    )));
                }
            }
        }

        if row.std_order == 0 {
            row.std_order = row_idx + 1;
        }
        if row.run_order == 0 {
            row.run_order = row_idx + 1;
        }
        if row.block == 0 {
            row.block = 1;
        }
    }

    let name_str = name.into();
    let notes_str = notes.into();

    Ok(DesignTable {
        name: if name_str.trim().is_empty() {
            "Historical Data".to_string()
        } else {
            name_str
        },
        kind: DesignKind::HistoricalData,
        factors: norm_factors,
        responses,
        rows,
        notes: if notes_str.trim().is_empty() {
            "User-supplied Historical Data design".to_string()
        } else {
            notes_str
        },
    })
}

// ============================================================================
// 8. Definitive Screening Design (DSD — Jones & Nachtsheim 2011 / Xiao et al. 2012)
// ============================================================================

/// Configuration for a Definitive Screening Design (DSD) with `k = 3..=12` numeric factors.
#[derive(Debug, Clone, PartialEq)]
pub struct DefinitiveScreeningConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    /// Extra center points beyond the 1 required base center run (total centers = `1 + extra_center_points`).
    pub extra_center_points: usize,
    /// Number of blocks: 1 (default) or 2 (foldover pairs split evenly across blocks).
    pub blocks: usize,
    pub randomize: bool,
    pub seed: Option<u64>,
}

impl DefinitiveScreeningConfig {
    pub fn new(factors: Vec<FactorDef>, responses: Vec<ResponseDef>) -> Self {
        let name = format!("Definitive Screening Design (k={})", factors.len());
        Self {
            name,
            factors,
            responses,
            extra_center_points: 0,
            blocks: 1,
            randomize: false,
            seed: None,
        }
    }
}

/// Construct an exact Conference Matrix `C` of even order `m` (`m in {4, 6, 8, 10, 12}`)
/// via the Paley quadratic-residue construction over `GF(q)` where `q = m - 1`:
/// - `C[i][i] = 0` for all `i`,
/// - `C[i][j] in {-1, +1}` for all `i != j`,
/// - `C^T * C = (m - 1) * I_m`.
fn build_conference_matrix(m: usize) -> DoeResult<Vec<Vec<i8>>> {
    let q = m.saturating_sub(1);
    if !matches!(m, 4 | 6 | 8 | 10 | 12) {
        return Err(DoeError::InvalidInput(format!(
            "Conference matrix construction supports even orders m in {{4, 6, 8, 10, 12}}, got {}",
            m
        )));
    }

    let mut c = vec![vec![0i8; m]; m];
    // Border row 0: [0, +1, +1, ..., +1]
    // Border col 0: [0, s, s, ..., s]^T where s = +1 if q == 1 (mod 4) else -1
    let border_sign: i8 = if q % 4 == 1 { 1 } else { -1 };
    for idx in 1..m {
        c[0][idx] = 1;
        c[idx][0] = border_sign;
    }

    if q == 9 {
        // GF(9) = GF(3)[t] / (t^2 + 1).
        // Elements encoded as (a, b) with a, b in {0, 1, 2} representing a + b*t.
        // Non-zero squares in GF(9)* are precisely {(1,0), (2,0), (0,1), (0,2)},
        // i.e., elements where (a == 0) ^ (b == 0).
        let elems: [(u8, u8); 9] = [
            (0, 0),
            (1, 0),
            (2, 0),
            (0, 1),
            (1, 1),
            (2, 1),
            (0, 2),
            (1, 2),
            (2, 2),
        ];
        for i in 0..9 {
            for j in 0..9 {
                if i == j {
                    c[i + 1][j + 1] = 0;
                } else {
                    let da = (elems[j].0 + 3 - elems[i].0) % 3;
                    let db = (elems[j].1 + 3 - elems[i].1) % 3;
                    c[i + 1][j + 1] = if da == 0 || db == 0 { 1 } else { -1 };
                }
            }
        }
    } else {
        // Prime q in {3, 5, 7, 11}: Legendre symbol chi(d) = +1 if d is a non-zero square mod q else -1.
        let mut is_quad_res = vec![false; q];
        for x in 1..q {
            is_quad_res[(x * x) % q] = true;
        }
        for i in 0..q {
            for j in 0..q {
                if i == j {
                    c[i + 1][j + 1] = 0;
                } else {
                    let diff = (j + q - i) % q;
                    c[i + 1][j + 1] = if is_quad_res[diff] { 1 } else { -1 };
                }
            }
        }
    }

    Ok(c)
}

/// Generate a Definitive Screening Design (DSD, Jones & Nachtsheim 2011 / Xiao, Lin & Bai 2012)
/// for `k = 3..=12` numeric factors from an exact conference matrix `C_m` (`m = max(4, even >= k)`).
///
/// Properties guaranteed by construction:
/// - Main effects are mutually orthogonal (`X_i^T X_j = 0`).
/// - Main effects are strictly orthogonal to every 2FI (`X_i^T (X_a X_b) = 0`) and every pure
///   quadratic term (`X_i^T X_a^2 = 0`).
/// - All `k` main effects and `k` pure quadratic terms are simultaneously estimable (`rank = 1 + 2k`).
pub fn generate_definitive_screening(config: &DefinitiveScreeningConfig) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 3, false, true, false)?;
    let k = factors.len();
    if k > 12 {
        return Err(DoeError::InvalidInput(format!(
            "Definitive Screening Design supports k = 3..=12 numeric factors, got {}",
            k
        )));
    }
    if config.blocks != 1 && config.blocks != 2 {
        return Err(DoeError::InvalidInput(format!(
            "Definitive Screening Design supports 1 or 2 blocks, got {}",
            config.blocks
        )));
    }

    let m = if k % 2 == 0 { k } else { k + 1 }.max(4);
    let conf = build_conference_matrix(m)?;
    let total_centers = 1usize
        .checked_add(config.extra_center_points)
        .ok_or_else(|| DoeError::InvalidInput("Center point count overflowed".to_string()))?;

    let mut rows_by_block: Vec<Vec<RunRow>> = vec![Vec::new(); config.blocks];

    let make_edge_row = |blk_idx: usize, row_idx: usize, sign: f64| -> DoeResult<RunRow> {
        let mut vals = Vec::with_capacity(k);
        for (j, f) in factors.iter().enumerate() {
            let coded = sign * (conf[row_idx][j] as f64);
            vals.push(decode_coded_level(f, coded)?);
        }
        Ok(RunRow {
            std_order: 0,
            run_order: 0,
            block: blk_idx + 1,
            point_type: PointType::Edge,
            factors: vals,
            responses: vec![None; config.responses.len()],
            ignored: false,
            note: String::new(),
        })
    };

    if config.blocks == 1 {
        // Emit +C[0..m][0..k], then -C[0..m][0..k]
        for i in 0..m {
            rows_by_block[0].push(make_edge_row(0, i, 1.0)?);
        }
        for i in 0..m {
            rows_by_block[0].push(make_edge_row(0, i, -1.0)?);
        }
    } else {
        // Split m foldover pairs evenly across the 2 blocks so every main effect stays strictly
        // orthogonal to the block contrast.
        let half = m / 2;
        for i in 0..half {
            rows_by_block[0].push(make_edge_row(0, i, 1.0)?);
        }
        for i in 0..half {
            rows_by_block[0].push(make_edge_row(0, i, -1.0)?);
        }
        for i in half..m {
            rows_by_block[1].push(make_edge_row(1, i, 1.0)?);
        }
        for i in half..m {
            rows_by_block[1].push(make_edge_row(1, i, -1.0)?);
        }
    }

    let center_vals = factors
        .iter()
        .map(|f| decode_coded_level(f, 0.0))
        .collect::<DoeResult<Vec<_>>>()?;
    let base_centers = total_centers / config.blocks;
    let rem_centers = total_centers % config.blocks;
    for (blk_idx, blk_rows) in rows_by_block.iter_mut().enumerate() {
        let count = base_centers + usize::from(blk_idx < rem_centers);
        for _ in 0..count {
            blk_rows.push(RunRow {
                std_order: 0,
                run_order: 0,
                block: blk_idx + 1,
                point_type: PointType::Center,
                factors: center_vals.clone(),
                responses: vec![None; config.responses.len()],
                ignored: false,
                note: String::new(),
            });
        }
    }

    let seed = config.seed.unwrap_or(42);
    let rows = finalize_rows(rows_by_block, config.randomize, seed);
    let notes = format!(
        "Definitive Screening Design (k={}, C_{} conference matrix, {} foldover edge + {} center = {} runs, {} block(s))",
        k,
        m,
        2 * m,
        total_centers,
        rows.len(),
        config.blocks
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("Definitive Screening Design (k={})", k)
        } else {
            config.name.clone()
        },
        kind: DesignKind::DefinitiveScreening,
        factors,
        responses: config.responses.clone(),
        rows,
        notes,
    })
}

// ============================================================================
// 9. D-Optimal Custom Design (Meyer-Nachtsheim Coordinate Exchange)
// ============================================================================

/// Configuration for a D-Optimal custom experimental design using multi-start
/// Fedorov / Meyer-Nachtsheim coordinate exchange.
#[derive(Debug, Clone, PartialEq)]
pub struct DOptimalConfig {
    pub name: String,
    pub factors: Vec<FactorDef>,
    pub responses: Vec<ResponseDef>,
    pub model_order: ModelOrder,
    /// Total number of runs `N >= p` (if 0, defaults to `p + 5`). Maximum 500.
    pub num_runs: usize,
    /// Optional forced center runs (default 0).
    pub center_points: usize,
    /// Number of random multi-start coordinate-exchange restarts (if 0, defaults to 16).
    pub num_starts: usize,
    pub randomize: bool,
    pub seed: Option<u64>,
}

impl DOptimalConfig {
    pub fn new(
        factors: Vec<FactorDef>,
        responses: Vec<ResponseDef>,
        model_order: ModelOrder,
        num_runs: usize,
    ) -> Self {
        let name = format!("D-Optimal {} Design (k={})", model_order.as_str(), factors.len());
        Self {
            name,
            factors,
            responses,
            model_order,
            num_runs,
            center_points: 0,
            num_starts: 16,
            randomize: false,
            seed: None,
        }
    }
}

/// Invert a symmetric positive-definite `p x p` row-major matrix via Cholesky factorization
/// `A = L * L^T`, returning `(A^-1, ln|A|)` or `None` if `A` is not numerically SPD.
fn cholesky_invert_spd(a: &[f64], p: usize) -> Option<(Vec<f64>, f64)> {
    let mut l = vec![0.0_f64; p * p];
    let mut log_det = 0.0_f64;
    for i in 0..p {
        let row_i = i * p;
        for j in 0..=i {
            let row_j = j * p;
            let mut sum = a[row_i + j];
            for k in 0..j {
                sum -= l[row_i + k] * l[row_j + k];
            }
            if i == j {
                if sum <= 1e-14 || !sum.is_finite() {
                    return None;
                }
                let diag = sum.sqrt();
                l[row_i + i] = diag;
                log_det += 2.0 * diag.ln();
            } else {
                l[row_i + j] = sum / l[row_j + j];
            }
        }
    }

    let mut l_inv = vec![0.0_f64; p * p];
    for i in 0..p {
        let row_i = i * p;
        let inv_d = 1.0 / l[row_i + i];
        if !inv_d.is_finite() {
            return None;
        }
        l_inv[row_i + i] = inv_d;
        for j in 0..i {
            let mut sum = 0.0_f64;
            for k in j..i {
                sum += l[row_i + k] * l_inv[k * p + j];
            }
            l_inv[row_i + j] = -sum * inv_d;
        }
    }

    let mut inv = vec![0.0_f64; p * p];
    for i in 0..p {
        for j in i..p {
            let mut sum = 0.0_f64;
            for k in j..p {
                sum += l_inv[k * p + i] * l_inv[k * p + j];
            }
            inv[i * p + j] = sum;
            inv[j * p + i] = sum;
        }
    }

    Some((inv, log_det))
}

#[inline]
fn dot_slice(a: &[f64], b: &[f64]) -> f64 {
    let mut sum = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        sum += x * y;
    }
    sum
}

#[inline]
fn mat_vec_flat(m: &[f64], x: &[f64], out: &mut [f64], p: usize) {
    for i in 0..p {
        let row = &m[i * p..(i + 1) * p];
        let mut s = 0.0_f64;
        for j in 0..p {
            s += row[j] * x[j];
        }
        out[i] = s;
    }
}

fn build_xtx_flat(design_x: &[Vec<f64>], p: usize, ridge: f64) -> Vec<f64> {
    let mut xtx = vec![0.0_f64; p * p];
    for row in design_x {
        for i in 0..p {
            let xi = row[i];
            if xi == 0.0 {
                continue;
            }
            let out_row = &mut xtx[i * p..(i + 1) * p];
            for j in i..p {
                out_row[j] += xi * row[j];
            }
        }
    }
    for i in 0..p {
        xtx[i * p + i] += ridge;
        for j in (i + 1)..p {
            xtx[j * p + i] = xtx[i * p + j];
        }
    }
    xtx
}

/// Generate a D-Optimal custom experimental design maximizing `|X^T X|` for arbitrary
/// numeric and/or categoric factors and any `ModelOrder` (`Linear`, `TwoFI`, `Quadratic`, etc.)
/// using multi-start Meyer-Nachtsheim coordinate exchange with exact Sherman-Morrison updates.
pub fn generate_d_optimal(config: &DOptimalConfig) -> DoeResult<DesignTable> {
    let factors = validate_and_normalize_factors(&config.factors, 1, false, false, false)?;
    let k = factors.len();
    for f in &factors {
        if let FactorType::Categoric { levels } = &f.kind {
            if levels.len() < 2 {
                return Err(DoeError::InvalidInput(format!(
                    "Categoric factor '{}' must have at least 2 levels for a D-Optimal design",
                    f.id
                )));
            }
        }
    }

    let terms = generate_terms_for_order(&factors, config.model_order);
    let encoder = PredictionRowEncoder::new(&factors, &terms, 0, false)?;
    let p = encoder.num_cols();

    let num_runs = if config.num_runs == 0 {
        p + 5
    } else {
        config.num_runs
    };
    if num_runs < p {
        return Err(DoeError::InvalidInput(format!(
            "D-Optimal design requires num_runs ({}) >= number of model parameters p ({})",
            num_runs, p
        )));
    }
    if num_runs > 500 {
        return Err(DoeError::InvalidInput(format!(
            "D-Optimal design supports at most 500 runs, got {}",
            num_runs
        )));
    }
    if config.center_points > num_runs {
        return Err(DoeError::InvalidInput(format!(
            "center_points ({}) cannot exceed num_runs ({})",
            config.center_points, num_runs
        )));
    }
    let has_numeric = factors.iter().any(|f| f.is_numeric());
    if config.center_points > 0 && !has_numeric {
        return Err(DoeError::InvalidInput(
            "Forced center points require at least one numeric factor".to_string(),
        ));
    }

    let num_starts = if config.num_starts == 0 {
        16
    } else {
        config.num_starts
    };
    let seed = config.seed.unwrap_or(20270101);
    let mut rng = Rng::new(seed);

    // Candidate coordinate grid per factor (textbook Meyer-Nachtsheim)
    let numeric_candidates: Vec<f64> = match config.model_order {
        ModelOrder::Quadratic => vec![-1.0, 0.0, 1.0],
        ModelOrder::Cubic => vec![-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0],
        ModelOrder::Mean | ModelOrder::Linear | ModelOrder::TwoFI => vec![-1.0, 1.0],
    };

    let factor_cand_counts: Vec<usize> = factors
        .iter()
        .map(|f| match &f.kind {
            FactorType::Numeric { .. } => numeric_candidates.len(),
            FactorType::Categoric { levels } => levels.len(),
        })
        .collect();

    // Prepare forced center rows (if any): numeric factors at coded 0.0; categoric factors cycled
    // evenly in mixed-radix order across forced center runs.
    let n_fixed = config.center_points;
    let mut fixed_num: Vec<Vec<f64>> = Vec::with_capacity(n_fixed);
    let mut fixed_cat: Vec<Vec<usize>> = Vec::with_capacity(n_fixed);
    for c_idx in 0..n_fixed {
        let mut rem = c_idx;
        let mut cn = vec![0.0_f64; k];
        let mut cc = vec![0usize; k];
        for (fi, f) in factors.iter().enumerate() {
            match &f.kind {
                FactorType::Numeric { .. } => {
                    cn[fi] = 0.0;
                }
                FactorType::Categoric { levels } => {
                    let lvls = levels.len();
                    cc[fi] = rem % lvls;
                    rem /= lvls;
                }
            }
        }
        fixed_num.push(cn);
        fixed_cat.push(cc);
    }

    // Reusable scratch buffers (zero allocations inside coordinate exchange sweeps)
    let mut cand_x = vec![0.0_f64; p];
    let mut best_cand_x = vec![0.0_f64; p];
    let mut u_old = vec![0.0_f64; p];
    let mut u_new = vec![0.0_f64; p];
    let mut best_u_new = vec![0.0_f64; p];
    let mut w_vec = vec![0.0_f64; p];

    let mut best_overall: Option<(f64, Vec<Vec<f64>>, Vec<Vec<usize>>)> = None;

    for start_idx in 0..num_starts {
        let mut cur_num: Vec<Vec<f64>> = Vec::with_capacity(num_runs);
        let mut cur_cat: Vec<Vec<usize>> = Vec::with_capacity(num_runs);
        let mut design_x: Vec<Vec<f64>> = Vec::with_capacity(num_runs);

        // Insert fixed center rows first
        for i in 0..n_fixed {
            cur_num.push(fixed_num[i].clone());
            cur_cat.push(fixed_cat[i].clone());
            let mut row_x = vec![0.0_f64; p];
            encoder.encode_coded_into(&fixed_num[i], &fixed_cat[i], &mut row_x)?;
            design_x.push(row_x);
        }

        if start_idx == 0 {
            // Start 0: Sequential D-augmentation initialization guarantees a non-singular
            // full-rank starting design even when num_runs == p (saturated).
            let init_ridge = 1e-6_f64;
            let mut m_seq = vec![0.0_f64; p * p];
            for d in 0..p {
                m_seq[d * p + d] = 1.0 / init_ridge;
            }
            for row_x in &design_x {
                mat_vec_flat(&m_seq, row_x, &mut u_new, p);
                let denom = 1.0 + dot_slice(row_x, &u_new);
                let inv_denom = 1.0 / denom;
                for r in 0..p {
                    let ur = u_new[r] * inv_denom;
                    for c in 0..p {
                        m_seq[r * p + c] -= ur * u_new[c];
                    }
                }
            }

            let n_trials = (4 * p).clamp(32, 128);
            let mut trial_num = vec![0.0_f64; k];
            let mut trial_cat = vec![0usize; k];
            let mut best_row_num = vec![0.0_f64; k];
            let mut best_row_cat = vec![0usize; k];
            for _ in n_fixed..num_runs {
                let mut best_var = f64::NEG_INFINITY;
                for _ in 0..n_trials {
                    for fi in 0..k {
                        let idx = (rng.next_u64() as usize) % factor_cand_counts[fi];
                        if factors[fi].is_numeric() {
                            trial_num[fi] = numeric_candidates[idx];
                            trial_cat[fi] = 0;
                        } else {
                            trial_num[fi] = 0.0;
                            trial_cat[fi] = idx;
                        }
                    }
                    encoder.encode_coded_into(&trial_num, &trial_cat, &mut cand_x)?;
                    mat_vec_flat(&m_seq, &cand_x, &mut u_new, p);
                    let var = dot_slice(&cand_x, &u_new);
                    if var > best_var {
                        best_var = var;
                        best_row_num.copy_from_slice(&trial_num);
                        best_row_cat.copy_from_slice(&trial_cat);
                        best_cand_x.copy_from_slice(&cand_x);
                        best_u_new.copy_from_slice(&u_new);
                    }
                }
                let denom = 1.0 + best_var;
                let inv_denom = 1.0 / denom;
                for r in 0..p {
                    let ur = best_u_new[r] * inv_denom;
                    for c in 0..p {
                        m_seq[r * p + c] -= ur * best_u_new[c];
                    }
                }
                cur_num.push(best_row_num.clone());
                cur_cat.push(best_row_cat.clone());
                design_x.push(best_cand_x.clone());
            }
        } else {
            // Random multi-start initialization
            for _ in n_fixed..num_runs {
                let mut cn = vec![0.0_f64; k];
                let mut cc = vec![0usize; k];
                for fi in 0..k {
                    let idx = (rng.next_u64() as usize) % factor_cand_counts[fi];
                    if factors[fi].is_numeric() {
                        cn[fi] = numeric_candidates[idx];
                    } else {
                        cc[fi] = idx;
                    }
                }
                let mut row_x = vec![0.0_f64; p];
                encoder.encode_coded_into(&cn, &cc, &mut row_x)?;
                cur_num.push(cn);
                cur_cat.push(cc);
                design_x.push(row_x);
            }
        }

        // Coordinate exchange helper closure-style loop:
        // Phase 1: if initial matrix is rank-deficient, run up to 3 ridge=1e-6 sweeps to reach full rank.
        // Phase 2: run up to 15 exact (ridge=1e-12) coordinate exchange sweeps until convergence.
        let run_exchange_phase = |ridge: f64,
                                  max_sweeps: usize,
                                  cur_num: &mut [Vec<f64>],
                                  cur_cat: &mut [Vec<usize>],
                                  design_x: &mut [Vec<f64>],
                                  cand_x: &mut [f64],
                                  best_cand_x: &mut [f64],
                                  u_old: &mut [f64],
                                  u_new: &mut [f64],
                                  best_u_new: &mut [f64],
                                  w_vec: &mut [f64]|
         -> DoeResult<bool> {
            let xtx0 = build_xtx_flat(design_x, p, ridge);
            let Some((mut m_inv, _)) = cholesky_invert_spd(&xtx0, p) else {
                return Ok(false);
            };

            for _sweep in 0..max_sweeps {
                let mut improved = false;
                for i in n_fixed..num_runs {
                    mat_vec_flat(&m_inv, &design_x[i], u_old, p);
                    let mut d_old = dot_slice(&design_x[i], u_old);

                    for fi in 0..k {
                        let is_num = factors[fi].is_numeric();
                        let n_cands = factor_cand_counts[fi];
                        if n_cands <= 1 {
                            continue;
                        }
                        let orig_num = cur_num[i][fi];
                        let orig_cat = cur_cat[i][fi];

                        let mut best_ratio = 1.0 + 1e-9;
                        let mut best_cand_idx: Option<usize> = None;
                        let mut best_d_new = 0.0_f64;
                        let mut best_d_cross = 0.0_f64;

                        for c_idx in 0..n_cands {
                            if is_num {
                                let val = numeric_candidates[c_idx];
                                if (val - orig_num).abs() < 1e-14 {
                                    continue;
                                }
                                cur_num[i][fi] = val;
                            } else {
                                if c_idx == orig_cat {
                                    continue;
                                }
                                cur_cat[i][fi] = c_idx;
                            }

                            encoder.encode_coded_into(&cur_num[i], &cur_cat[i], cand_x)?;
                            mat_vec_flat(&m_inv, cand_x, u_new, p);
                            let d_new = dot_slice(cand_x, u_new);
                            let d_cross = dot_slice(&design_x[i], u_new);
                            let det_ratio = (1.0 + d_new) * (1.0 - d_old) + d_cross * d_cross;

                            if det_ratio > best_ratio {
                                best_ratio = det_ratio;
                                best_cand_idx = Some(c_idx);
                                best_d_new = d_new;
                                best_d_cross = d_cross;
                                best_cand_x.copy_from_slice(cand_x);
                                best_u_new.copy_from_slice(u_new);
                            }
                        }

                        if let Some(chosen) = best_cand_idx {
                            if is_num {
                                cur_num[i][fi] = numeric_candidates[chosen];
                            } else {
                                cur_cat[i][fi] = chosen;
                            }

                            // Two-step Sherman-Morrison rank-2 update:
                            // Step 1: Add x_new first (denom1 = 1 + d_new >= 1, always safe)
                            // Step 2: Remove x_old second (denom2 = det_ratio / denom1 > 0)
                            let denom1 = 1.0 + best_d_new;
                            let inv_denom1 = 1.0 / denom1;
                            let cross_over_d1 = best_d_cross * inv_denom1;
                            for r in 0..p {
                                w_vec[r] = u_old[r] - cross_over_d1 * best_u_new[r];
                            }
                            let denom2 = best_ratio * inv_denom1;

                            design_x[i].copy_from_slice(best_cand_x);

                            if denom2 > 1e-9 && denom2.is_finite() {
                                let inv_denom2 = 1.0 / denom2;
                                for r in 0..p {
                                    let ur = best_u_new[r] * inv_denom1;
                                    let wr = w_vec[r] * inv_denom2;
                                    let row_m = &mut m_inv[r * p..(r + 1) * p];
                                    for c in 0..p {
                                        row_m[c] += wr * w_vec[c] - ur * best_u_new[c];
                                    }
                                }
                            } else {
                                let xtx = build_xtx_flat(design_x, p, ridge);
                                if let Some((fresh_m, _)) = cholesky_invert_spd(&xtx, p) {
                                    m_inv = fresh_m;
                                } else {
                                    return Ok(false);
                                }
                            }

                            mat_vec_flat(&m_inv, &design_x[i], u_old, p);
                            d_old = dot_slice(&design_x[i], u_old);
                            improved = true;
                        } else {
                            // Restore original coordinate
                            if is_num {
                                cur_num[i][fi] = orig_num;
                            } else {
                                cur_cat[i][fi] = orig_cat;
                            }
                        }
                    }
                }

                // Refresh M = (X^T X + ridge I)^-1 at end of sweep to eliminate drift
                let xtx = build_xtx_flat(design_x, p, ridge);
                if let Some((fresh_m, _)) = cholesky_invert_spd(&xtx, p) {
                    m_inv = fresh_m;
                } else {
                    return Ok(false);
                }

                if !improved {
                    break;
                }
            }
            Ok(true)
        };

        // Check if already full rank; if not, run ridge-regularized sweeps first
        let xtx_init = build_xtx_flat(&design_x, p, 0.0);
        if cholesky_invert_spd(&xtx_init, p).is_none() {
            let _ = run_exchange_phase(
                1e-6,
                4,
                &mut cur_num,
                &mut cur_cat,
                &mut design_x,
                &mut cand_x,
                &mut best_cand_x,
                &mut u_old,
                &mut u_new,
                &mut best_u_new,
                &mut w_vec,
            )?;
        }

        // Exact coordinate exchange phase
        let _ = run_exchange_phase(
            1e-12,
            15,
            &mut cur_num,
            &mut cur_cat,
            &mut design_x,
            &mut cand_x,
            &mut best_cand_x,
            &mut u_old,
            &mut u_new,
            &mut best_u_new,
            &mut w_vec,
        )?;

        // Score final design via exact unregularized Cholesky log|X^T X|
        let xtx_final = build_xtx_flat(&design_x, p, 0.0);
        if let Some((_, log_det)) = cholesky_invert_spd(&xtx_final, p) {
            let is_better = match &best_overall {
                None => true,
                Some((best_ld, _, _)) => log_det > *best_ld,
            };
            if is_better {
                best_overall = Some((log_det, cur_num, cur_cat));
            }
        }
    }

    let (_, best_num, best_cat) = best_overall.ok_or_else(|| {
        DoeError::SingularMatrix(format!(
            "Failed to find a full-rank D-Optimal design for Model={} (p={}, N={}, center_points={})",
            config.model_order.as_str(),
            p,
            num_runs,
            config.center_points
        ))
    })?;

    // Final exact SVD verification of rank and log|X^T X| = sum(2 * ln(s_i))
    let mut best_x_rows = Vec::with_capacity(num_runs);
    for i in 0..num_runs {
        let mut rx = vec![0.0_f64; p];
        encoder.encode_coded_into(&best_num[i], &best_cat[i], &mut rx)?;
        best_x_rows.push(rx);
    }
    let x_mat = Matrix::from_rows(&best_x_rows)?;
    let svd = Svd::decompose(&x_mat);
    let rank = svd.rank(DEFAULT_RANK_TOL);
    if rank < p {
        return Err(DoeError::SingularMatrix(format!(
            "D-Optimal design is rank-deficient (rank {} < p = {})",
            rank, p
        )));
    }
    let exact_log_det: f64 = svd.s.iter().take(p).map(|&s| 2.0 * s.ln()).sum();
    let d_eff_pct = 100.0 * (exact_log_det / (p as f64)).exp() / (num_runs as f64);

    // Build DesignTable rows
    let mut rows = Vec::with_capacity(num_runs);
    for i in 0..num_runs {
        let mut vals = Vec::with_capacity(k);
        let mut all_numeric_center = has_numeric;
        for (fi, f) in factors.iter().enumerate() {
            match &f.kind {
                FactorType::Numeric { .. } => {
                    let coded = best_num[i][fi];
                    if coded.abs() > 1e-12 {
                        all_numeric_center = false;
                    }
                    vals.push(decode_coded_level(f, coded)?);
                }
                FactorType::Categoric { levels } => {
                    vals.push(FactorValue::Categoric(levels[best_cat[i][fi]].clone()));
                }
            }
        }
        let point_type = if i < n_fixed || all_numeric_center {
            PointType::Center
        } else {
            PointType::Custom
        };
        rows.push(RunRow {
            std_order: 0,
            run_order: 0,
            block: 1,
            point_type,
            factors: vals,
            responses: vec![None; config.responses.len()],
            ignored: false,
            note: String::new(),
        });
    }

    let final_rows = finalize_rows(vec![rows], config.randomize, seed);
    let notes = format!(
        "D-Optimal design (Model: {}, p={}, N={}, log|X'X|={:.4}, D-eff={:.2}%, starts={})",
        config.model_order.as_str(),
        p,
        num_runs,
        exact_log_det,
        d_eff_pct,
        num_starts
    );

    Ok(DesignTable {
        name: if config.name.trim().is_empty() {
            format!("D-Optimal {} Design (k={}, N={})", config.model_order.as_str(), k, num_runs)
        } else {
            config.name.clone()
        },
        kind: DesignKind::DOptimal,
        factors,
        responses: config.responses.clone(),
        rows: final_rows,
        notes,
    })
}

// ============================================================================
// 10. Design Augmentation (Fold-Over, Axial/CCD Upgrade, Center Points, Replicates)
// ============================================================================

/// Augmentation strategy for sequential experimentation on an existing [`DesignTable`].
#[derive(Debug, Clone, PartialEq)]
pub enum AugmentMode {
    /// Flip signs of all numeric (and 2-level categoric) factors into a new block.
    FoldOverAll,
    /// Flip sign of a single factor index into a new block.
    FoldOverSingle { factor_index: usize },
    /// Append 2k axial (star) points + optional center points in a new block, upgrading to CentralComposite.
    AddAxialToCcd { alpha: CcdAlpha, center_points: usize },
    /// Append center points (in current or new block).
    AddCenterPoints { count: usize, new_block: bool },
    /// Replicate all active runs `copies` time(s) (in current or new block).
    ReplicateRuns { copies: usize, new_block: bool },
}

/// Configuration for [`augment_design`].
#[derive(Debug, Clone, PartialEq)]
pub struct AugmentConfig {
    pub mode: AugmentMode,
    pub randomize_new_runs: bool,
    pub seed: Option<u64>,
}

fn reflect_factor_value(def: &FactorDef, val: &FactorValue, strict_categoric: bool) -> DoeResult<FactorValue> {
    match (&def.kind, val) {
        (FactorType::Numeric { low, high }, FactorValue::Numeric(v)) => {
            let reflected = low + high - v;
            let mid = 0.5 * (low + high);
            let snapped = if (reflected - *low).abs() < 1e-12 {
                *low
            } else if (reflected - *high).abs() < 1e-12 {
                *high
            } else if (reflected - mid).abs() < 1e-12 {
                mid
            } else if reflected == 0.0 {
                0.0
            } else {
                reflected
            };
            Ok(FactorValue::Numeric(snapped))
        }
        (FactorType::Categoric { levels }, FactorValue::Categoric(s)) => {
            if levels.len() == 2 {
                if s == &levels[0] {
                    Ok(FactorValue::Categoric(levels[1].clone()))
                } else if s == &levels[1] {
                    Ok(FactorValue::Categoric(levels[0].clone()))
                } else {
                    Err(DoeError::InvalidInput(format!(
                        "Unknown categoric level '{}' for factor '{}'",
                        s, def.id
                    )))
                }
            } else if strict_categoric {
                Err(DoeError::InvalidInput(format!(
                    "Cannot fold over categoric factor '{}' with {} levels (requires 2 levels)",
                    def.id,
                    levels.len()
                )))
            } else {
                Ok(val.clone())
            }
        }
        _ => Err(DoeError::InvalidInput(format!(
            "Factor value type mismatch for factor '{}'",
            def.id
        ))),
    }
}

/// Sequentially augment an existing [`DesignTable`] while preserving 100% of original rows
/// (`std_order`, `run_order`, `block`, measured `responses`, `ignored`, `note`) untouched.
pub fn augment_design(table: &DesignTable, config: &AugmentConfig) -> DoeResult<DesignTable> {
    if table.factors.is_empty() {
        return Err(DoeError::InvalidInput(
            "Cannot augment a design with no factors".to_string(),
        ));
    }
    if table.rows.is_empty() {
        return Err(DoeError::InsufficientData(
            "Cannot augment a design with no existing rows".to_string(),
        ));
    }

    let active_rows: Vec<&RunRow> = table.rows.iter().filter(|r| !r.ignored).collect();
    if active_rows.is_empty() {
        return Err(DoeError::InsufficientData(
            "Cannot augment a design with no active (non-ignored) rows".to_string(),
        ));
    }

    let max_block = table
        .rows
        .iter()
        .map(|r| r.block)
        .max()
        .unwrap_or(1)
        .max(1);
    let next_block = max_block + 1;
    let max_std = table
        .rows
        .iter()
        .map(|r| r.std_order)
        .max()
        .unwrap_or(table.rows.len());
    let max_run = table
        .rows
        .iter()
        .map(|r| r.run_order)
        .max()
        .unwrap_or(table.rows.len());
    let n_resp = table.responses.len();

    let mut out = table.clone();
    let mut new_row_groups: Vec<Vec<RunRow>> = Vec::new();
    let aug_summary: String;

    match &config.mode {
        AugmentMode::FoldOverAll => {
            let non_centers: Vec<&RunRow> = active_rows
                .iter()
                .copied()
                .filter(|r| r.point_type != PointType::Center)
                .collect();
            if non_centers.is_empty() {
                return Err(DoeError::InvalidInput(
                    "FoldOverAll requires at least one non-center active run".to_string(),
                ));
            }
            let mut group = Vec::with_capacity(non_centers.len());
            for row in non_centers {
                if row.factors.len() != table.factors.len() {
                    return Err(DoeError::InvalidInput(
                        "Row factor length does not match design factor definitions".to_string(),
                    ));
                }
                let reflected = table
                    .factors
                    .iter()
                    .zip(row.factors.iter())
                    .map(|(def, val)| reflect_factor_value(def, val, false))
                    .collect::<DoeResult<Vec<_>>>()?;
                group.push(RunRow {
                    std_order: 0,
                    run_order: 0,
                    block: next_block,
                    point_type: row.point_type,
                    factors: reflected,
                    responses: vec![None; n_resp],
                    ignored: false,
                    note: "Augmented (Fold-Over)".to_string(),
                });
            }
            aug_summary = format!("Fold-Over All (+{} runs in Block {})", group.len(), next_block);
            new_row_groups.push(group);
        }

        AugmentMode::FoldOverSingle { factor_index } => {
            let f_idx = *factor_index;
            if f_idx >= table.factors.len() {
                return Err(DoeError::InvalidInput(format!(
                    "FoldOverSingle factor_index {} out of range ({} factors)",
                    f_idx,
                    table.factors.len()
                )));
            }
            if let FactorType::Categoric { levels } = &table.factors[f_idx].kind {
                if levels.len() != 2 {
                    return Err(DoeError::InvalidInput(format!(
                        "FoldOverSingle requires a numeric or 2-level categoric factor, but '{}' has {} levels",
                        table.factors[f_idx].id,
                        levels.len()
                    )));
                }
            }
            let non_centers: Vec<&RunRow> = active_rows
                .iter()
                .copied()
                .filter(|r| r.point_type != PointType::Center)
                .collect();
            if non_centers.is_empty() {
                return Err(DoeError::InvalidInput(
                    "FoldOverSingle requires at least one non-center active run".to_string(),
                ));
            }
            let mut group = Vec::with_capacity(non_centers.len());
            let note_str = format!("Augmented (Fold-Over {})", table.factors[f_idx].id);
            for row in non_centers {
                if row.factors.len() != table.factors.len() {
                    return Err(DoeError::InvalidInput(
                        "Row factor length does not match design factor definitions".to_string(),
                    ));
                }
                let mut new_vals = row.factors.clone();
                new_vals[f_idx] =
                    reflect_factor_value(&table.factors[f_idx], &row.factors[f_idx], true)?;
                group.push(RunRow {
                    std_order: 0,
                    run_order: 0,
                    block: next_block,
                    point_type: row.point_type,
                    factors: new_vals,
                    responses: vec![None; n_resp],
                    ignored: false,
                    note: note_str.clone(),
                });
            }
            aug_summary = format!(
                "Fold-Over {} (+{} runs in Block {})",
                table.factors[f_idx].id,
                group.len(),
                next_block
            );
            new_row_groups.push(group);
        }

        AugmentMode::AddAxialToCcd {
            alpha,
            center_points,
        } => {
            let numeric_indices: Vec<usize> = table
                .factors
                .iter()
                .enumerate()
                .filter_map(|(i, f)| if f.is_numeric() { Some(i) } else { None })
                .collect();
            let k_num = numeric_indices.len();
            if k_num < 2 {
                return Err(DoeError::InvalidInput(format!(
                    "AddAxialToCcd requires at least 2 numeric factors, found {}",
                    k_num
                )));
            }

            let fact_count = active_rows
                .iter()
                .filter(|r| r.point_type == PointType::Factorial)
                .count();
            let n_f = if fact_count > 0 {
                fact_count
            } else {
                active_rows
                    .iter()
                    .filter(|r| r.point_type != PointType::Center)
                    .count()
            };
            if n_f == 0 {
                return Err(DoeError::InvalidInput(
                    "AddAxialToCcd requires at least one non-center active run".to_string(),
                ));
            }
            let existing_centers = active_rows
                .iter()
                .filter(|r| r.point_type == PointType::Center)
                .count();
            let total_centers = existing_centers
                .checked_add(*center_points)
                .ok_or_else(|| DoeError::InvalidInput("Center point count overflowed".to_string()))?;

            let alpha_val = compute_ccd_alpha(*alpha, k_num, n_f, total_centers)?;

            let mut group = Vec::with_capacity(2 * k_num + *center_points);
            for &target_idx in &numeric_indices {
                for &sign in &[-1.0_f64, 1.0_f64] {
                    let mut vals = Vec::with_capacity(table.factors.len());
                    for (idx, f) in table.factors.iter().enumerate() {
                        match &f.kind {
                            FactorType::Numeric { .. } => {
                                let coded = if idx == target_idx {
                                    sign * alpha_val
                                } else {
                                    0.0
                                };
                                vals.push(decode_coded_level(f, coded)?);
                            }
                            FactorType::Categoric { levels } => {
                                let first = levels.first().ok_or_else(|| {
                                    DoeError::InvalidInput(format!(
                                        "Categoric factor '{}' has no levels",
                                        f.id
                                    ))
                                })?;
                                vals.push(FactorValue::Categoric(first.clone()));
                            }
                        }
                    }
                    group.push(RunRow {
                        std_order: 0,
                        run_order: 0,
                        block: next_block,
                        point_type: PointType::Axial,
                        factors: vals,
                        responses: vec![None; n_resp],
                        ignored: false,
                        note: "Augmented (Axial)".to_string(),
                    });
                }
            }

            if *center_points > 0 {
                let mut center_vals = Vec::with_capacity(table.factors.len());
                for f in &table.factors {
                    match &f.kind {
                        FactorType::Numeric { .. } => {
                            center_vals.push(decode_coded_level(f, 0.0)?);
                        }
                        FactorType::Categoric { levels } => {
                            let first = levels.first().ok_or_else(|| {
                                DoeError::InvalidInput(format!(
                                    "Categoric factor '{}' has no levels",
                                    f.id
                                ))
                            })?;
                            center_vals.push(FactorValue::Categoric(first.clone()));
                        }
                    }
                }
                for _ in 0..*center_points {
                    group.push(RunRow {
                        std_order: 0,
                        run_order: 0,
                        block: next_block,
                        point_type: PointType::Center,
                        factors: center_vals.clone(),
                        responses: vec![None; n_resp],
                        ignored: false,
                        note: "Augmented (Center)".to_string(),
                    });
                }
            }

            if k_num == table.factors.len() {
                out.kind = DesignKind::CentralComposite;
            }
            aug_summary = format!(
                "Axial CCD Upgrade (+{} axial, +{} center in Block {}, alpha={:.6} [{}])",
                2 * k_num,
                center_points,
                next_block,
                alpha_val,
                alpha.as_str()
            );
            new_row_groups.push(group);
        }

        AugmentMode::AddCenterPoints { count, new_block } => {
            if *count == 0 {
                return Err(DoeError::InvalidInput(
                    "AddCenterPoints count must be at least 1".to_string(),
                ));
            }
            let has_numeric = table.factors.iter().any(|f| f.is_numeric());
            if !has_numeric {
                return Err(DoeError::InvalidInput(
                    "Center points require at least one numeric factor".to_string(),
                ));
            }
            let target_block = if *new_block { next_block } else { max_block };

            let cat_indices: Vec<usize> = table
                .factors
                .iter()
                .enumerate()
                .filter_map(|(i, f)| if f.is_categoric() { Some(i) } else { None })
                .collect();

            let mut cat_combos: Vec<Vec<String>> = Vec::new();
            if !cat_indices.is_empty() {
                for row in &active_rows {
                    let combo: Vec<String> = cat_indices
                        .iter()
                        .map(|&idx| row.factors[idx].as_str().unwrap_or("").to_string())
                        .collect();
                    if !cat_combos.contains(&combo) {
                        cat_combos.push(combo);
                    }
                }
            }

            let mut group = Vec::with_capacity(*count);
            for c_idx in 0..*count {
                let mut vals = Vec::with_capacity(table.factors.len());
                let mut cat_pos = 0usize;
                for f in &table.factors {
                    match &f.kind {
                        FactorType::Numeric { .. } => {
                            vals.push(decode_coded_level(f, 0.0)?);
                        }
                        FactorType::Categoric { levels } => {
                            let lvl = if !cat_combos.is_empty() {
                                cat_combos[c_idx % cat_combos.len()][cat_pos].clone()
                            } else {
                                levels[c_idx % levels.len()].clone()
                            };
                            cat_pos += 1;
                            vals.push(FactorValue::Categoric(lvl));
                        }
                    }
                }
                group.push(RunRow {
                    std_order: 0,
                    run_order: 0,
                    block: target_block,
                    point_type: PointType::Center,
                    factors: vals,
                    responses: vec![None; n_resp],
                    ignored: false,
                    note: "Augmented (Center)".to_string(),
                });
            }
            aug_summary = format!("Add Center Points (+{} runs in Block {})", count, target_block);
            new_row_groups.push(group);
        }

        AugmentMode::ReplicateRuns { copies, new_block } => {
            if *copies == 0 {
                return Err(DoeError::InvalidInput(
                    "ReplicateRuns copies must be at least 1".to_string(),
                ));
            }
            let total_added = active_rows
                .len()
                .checked_mul(*copies)
                .ok_or_else(|| DoeError::InvalidInput("Replicated run count overflowed".to_string()))?;
            if total_added > MAX_GENERATED_RUNS {
                return Err(DoeError::InvalidInput(format!(
                    "Augmented run count ({}) exceeds safety limit ({})",
                    total_added, MAX_GENERATED_RUNS
                )));
            }
            for copy_idx in 0..*copies {
                let mut group = Vec::with_capacity(active_rows.len());
                for row in &active_rows {
                    let blk = if *new_block {
                        next_block + copy_idx
                    } else {
                        row.block
                    };
                    group.push(RunRow {
                        std_order: 0,
                        run_order: 0,
                        block: blk,
                        point_type: row.point_type,
                        factors: row.factors.clone(),
                        responses: vec![None; n_resp],
                        ignored: false,
                        note: "Augmented (Replicate)".to_string(),
                    });
                }
                new_row_groups.push(group);
            }
            aug_summary = format!(
                "Replicate Runs (+{} runs, {} cop{})",
                total_added,
                copies,
                if *copies == 1 { "y" } else { "ies" }
            );
        }
    }

    // Assign sequential std_order and optional within-group randomized run_order to new runs only.
    let mut std_counter = max_std + 1;
    let mut run_counter = max_run + 1;
    let mut rng = Rng::new(config.seed.unwrap_or(42));
    for mut group in new_row_groups {
        for row in &mut group {
            row.std_order = std_counter;
            row.run_order = std_counter;
            std_counter += 1;
        }
        if config.randomize_new_runs {
            rng.shuffle(&mut group);
        }
        for row in &mut group {
            row.run_order = run_counter;
            run_counter += 1;
        }
        out.rows.extend(group);
    }

    if out.notes.trim().is_empty() {
        out.notes = format!("Augmented: {}", aug_summary);
    } else {
        out.notes = format!("{} | Augmented: {}", out.notes, aug_summary);
    }

    Ok(out)
}

// ============================================================================
// 11. Classic Benchmark & Demo Datasets
// ============================================================================

/// Built-in textbook and benchmark DOE datasets for demos, tutorials, and statistical verification.
pub mod samples {
    use super::*;

    /// Classic Montgomery Ch. 11 Example 11.1 / 11.2 (Table 11.1 & Table 11.6):
    /// 2-factor rotatable Central Composite Design (Time [80, 90] min, Temperature [170, 180] °F,
    /// alpha = sqrt(2), 5 center points, 13 runs) with 3 responses: Yield, Viscosity, and
    /// Molecular Weight.
    pub fn montgomery_ccd_chemical() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
            FactorDef::numeric("B", "Temperature", "°F", 170.0, 180.0),
        ];
        let responses = vec![
            ResponseDef::new("R1", "Yield", "%"),
            ResponseDef::new("R2", "Viscosity", "cP"),
            ResponseDef::new("R3", "Molecular Weight", "g/mol"),
        ];
        let mut cfg = CcdConfig::new(factors, responses, CcdAlpha::Rotatable, 5);
        cfg.name = "Montgomery Ex. 11.1 Chemical Process CCD".to_string();
        cfg.randomize = false;

        let mut table = generate_ccd(&cfg).expect("built-in Montgomery CCD config must be valid");
        // Exact Montgomery Table 11.1 / 11.6 responses in standard CCD order:
        // (-1,-1), (+1,-1), (-1,+1), (+1,+1), (-sqrt2,0), (+sqrt2,0), (0,-sqrt2), (0,+sqrt2), 5x(0,0)
        let data: [(f64, f64, f64); 13] = [
            (76.5, 62.0, 2940.0),
            (78.0, 66.0, 3680.0),
            (77.0, 60.0, 3470.0),
            (79.5, 59.0, 3890.0),
            (75.6, 71.0, 3020.0),
            (78.4, 68.0, 3360.0),
            (77.0, 57.0, 3150.0),
            (78.5, 58.0, 3630.0),
            (79.9, 72.0, 3480.0),
            (80.3, 69.0, 3200.0),
            (80.0, 68.0, 3410.0),
            (79.7, 70.0, 3290.0),
            (79.8, 71.0, 3500.0),
        ];
        for (row, &(y1, y2, y3)) in table.rows.iter_mut().zip(data.iter()) {
            row.responses = vec![Some(y1), Some(y2), Some(y3)];
        }
        table.notes =
            "Montgomery Ch. 11 Example 11.1/11.2: 2-factor rotatable CCD (alpha = sqrt(2), 5 center points)"
                .to_string();
        table
    }

    /// Classic Montgomery Ch. 6 Example 6.2 (Table 6.10):
    /// Unreplicated 2^4 full factorial (16 runs) studying Temperature, Pressure, Concentration,
    /// and Stirring Rate on pilot-plant Filtration Rate (gal/h). Active effects: A, C, D, AC, AD.
    pub fn montgomery_2k_filtration() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "Temperature", "coded", -1.0, 1.0),
            FactorDef::numeric("B", "Pressure", "coded", -1.0, 1.0),
            FactorDef::numeric("C", "Concentration", "coded", -1.0, 1.0),
            FactorDef::numeric("D", "Stirring Rate", "coded", -1.0, 1.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Filtration Rate", "gal/h")];
        let mut cfg = TwoLevelFactorialConfig::new(factors, responses);
        cfg.name = "Montgomery Ex. 6.2 Filtration Rate 2^4".to_string();
        cfg.randomize = false;

        let mut table =
            generate_two_level_factorial(&cfg).expect("built-in filtration 2^4 config must be valid");
        // Exact Yates standard order: (1), a, b, ab, c, ac, bc, abc, d, ad, bd, abd, cd, acd, bcd, abcd
        let filtration_rates: [f64; 16] = [
            45.0, 71.0, 48.0, 65.0, 68.0, 60.0, 80.0, 65.0, 43.0, 100.0, 45.0, 104.0, 75.0, 86.0,
            70.0, 96.0,
        ];
        for (row, &y) in table.rows.iter_mut().zip(filtration_rates.iter()) {
            row.responses = vec![Some(y)];
        }
        table.notes =
            "Montgomery Ch. 6 Example 6.2 (Table 6.10): Unreplicated 2^4 pilot plant filtration rate"
                .to_string();
        table
    }

    /// Classic Montgomery Ch. 6 / Ch. 11 2^2 factorial with 5 center points (9 runs total):
    /// Time [80, 90] min, Temperature [170, 180] °F -> Yield (%). Displays strong significant
    /// curvature (F_curvature ≈ 201.1, p < 0.0002; factorial mean 77.75 vs center mean 79.94).
    pub fn montgomery_2k_center_yield() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "Time", "min", 80.0, 90.0),
            FactorDef::numeric("B", "Temperature", "°F", 170.0, 180.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Yield", "%")];
        let mut cfg = TwoLevelFactorialConfig::new(factors, responses);
        cfg.name = "Montgomery 2^2 + 5 Center Points (Curvature Test)".to_string();
        cfg.center_points_per_block = 5;
        cfg.randomize = false;

        let mut table =
            generate_two_level_factorial(&cfg).expect("built-in 2^2 center config must be valid");
        let yields: [f64; 9] = [76.5, 78.0, 77.0, 79.5, 79.9, 80.3, 80.0, 79.7, 79.8];
        for (row, &y) in table.rows.iter_mut().zip(yields.iter()) {
            row.responses = vec![Some(y)];
        }
        table.notes =
            "Montgomery 2^2 factorial with 5 center points near the optimum demonstrating significant curvature (F = 201.1)"
                .to_string();
        table
    }

    /// Classic Montgomery Ch. 3 Example 3.1 (Table 3.1):
    /// Plasma Etching One-Way ANOVA — RF Power categoric 4 levels (160, 180, 200, 220 W) x 5
    /// replicates = 20 runs -> Etch Rate (Å/min). Exact textbook numbers (SS_Treat = 66870.55,
    /// SS_E = 5339.20, F = 66.80) for One-Way ANOVA and Tukey HSD verification.
    pub fn one_way_etch_rate() -> DesignTable {
        let factors = vec![GeneralFactorSpec::categoric(
            "A",
            "RF Power",
            "W",
            vec![
                "160".to_string(),
                "180".to_string(),
                "200".to_string(),
                "220".to_string(),
            ],
        )];
        let responses = vec![ResponseDef::new("R1", "Etch Rate", "Å/min")];
        let mut cfg = GeneralFactorialConfig::new(factors, responses);
        cfg.name = "Montgomery Ex. 3.1 Plasma Etch Rate (One-Way ANOVA)".to_string();
        cfg.replicates = 5;
        cfg.randomize = false;

        let mut table =
            generate_general_factorial(&cfg).expect("built-in etch rate config must be valid");
        // Replicates 1..=5 across levels [160, 180, 200, 220] matching Table 3.1:
        // 160 W: 575, 542, 530, 539, 570
        // 180 W: 565, 593, 590, 579, 610
        // 200 W: 600, 651, 610, 637, 629
        // 220 W: 725, 700, 715, 685, 710
        let rates: [f64; 20] = [
            575.0, 565.0, 600.0, 725.0, // rep 1
            542.0, 593.0, 651.0, 700.0, // rep 2
            530.0, 590.0, 610.0, 715.0, // rep 3
            539.0, 579.0, 637.0, 685.0, // rep 4
            570.0, 610.0, 629.0, 710.0, // rep 5
        ];
        for (row, &y) in table.rows.iter_mut().zip(rates.iter()) {
            row.responses = vec![Some(y)];
        }
        table.notes =
            "Montgomery Ch. 3 Example 3.1 (Table 3.1): Single-factor plasma etching (4 RF power levels x 5 replicates)"
                .to_string();
        table
    }

    /// Clean 3-factor Box-Behnken benchmark dataset (15 runs: 12 edge + 3 center) with a known
    /// concave quadratic response surface (`Conversion %`) having a well-conditioned interior
    /// maximum near coded `(0.53, 0.54, -0.39)` and non-significant lack of fit (`F_LOF = 1.0`).
    pub fn box_behnken_3factor() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "Temperature", "°C", 60.0, 80.0),
            FactorDef::numeric("B", "Reaction Time", "min", 20.0, 40.0),
            FactorDef::numeric("C", "Catalyst Loading", "wt%", 1.0, 3.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Conversion", "%")];
        let mut cfg = BoxBehnkenConfig::new(factors, responses, 3);
        cfg.name = "3-Factor Box-Behnken Chemical Conversion".to_string();
        cfg.randomize = false;

        let mut table =
            generate_box_behnken(&cfg).expect("built-in 3-factor Box-Behnken config must be valid");
        // True surface: y = 88.5 + 3.2A + 2.4B - 1.5C + 1.8AB - 1.2AC + 0.6BC - 4.5A^2 - 3.0B^2 - 2.5C^2 + eps
        let conversions: [f64; 15] = [
            77.4, 79.7, 78.5, 88.6, // (A, B) edge points
            78.4, 87.7, 77.9, 81.8, // (A, C) edge points
            82.9, 86.2, 78.6, 84.3, // (B, C) edge points
            88.8, 88.3, 88.4, // 3 center points
        ];
        for (row, &y) in table.rows.iter_mut().zip(conversions.iter()) {
            row.responses = vec![Some(y)];
        }
        table.notes =
            "3-Factor Box-Behnken benchmark (12 edge + 3 center = 15 runs; true quadratic peak near 75.3 °C, 35.4 min, 1.61 wt%)"
                .to_string();
        table
    }

    /// 5-factor Definitive Screening Design (DSD) bioprocess screening benchmark (15 runs:
    /// 12 conference-matrix foldover runs + 3 center runs).
    ///
    /// Factors: A: pH [6.0..7.5], B: Temp [30..42 °C], C: Agitation [150..350 rpm],
    /// D: Feed Rate [2..10 mL/h], E: Inoculum [2..8 %].
    /// Response: R1: Titer (g/L) generated from strong active linear effects A & B,
    /// interaction AB, and concave quadratic peak B² with small replicate noise so DSD
    /// identifies both active linear and quadratic effects in only 15 runs.
    pub fn dsd_bioprocess_screening() -> DesignTable {
        let factors = vec![
            FactorDef::numeric("A", "pH", "", 6.0, 7.5),
            FactorDef::numeric("B", "Temp", "°C", 30.0, 42.0),
            FactorDef::numeric("C", "Agitation", "rpm", 150.0, 350.0),
            FactorDef::numeric("D", "Feed Rate", "mL/h", 2.0, 10.0),
            FactorDef::numeric("E", "Inoculum", "%", 2.0, 8.0),
        ];
        let responses = vec![ResponseDef::new("R1", "Titer", "g/L")];
        let cfg = DefinitiveScreeningConfig {
            name: "Bioprocess Titer Definitive Screening (5-Factor DSD)".to_string(),
            factors,
            responses,
            extra_center_points: 2,
            blocks: 1,
            randomize: false,
            seed: None,
        };

        let mut table = generate_definitive_screening(&cfg)
            .expect("built-in DSD bioprocess screening config must be valid");

        // True surface: y = 8.40 + 1.15*A + 0.85*B + 0.65*AB - 1.60*B^2 + eps
        // Balanced small experimental noise (~0.05 g/L) uncorrelated with inactive factors C, D, E.
        let noise: [f64; 15] = [
            -0.04, 0.05, -0.03, 0.04, -0.05, 0.03, -0.03, 0.04, -0.04, 0.05, -0.02, 0.03, 0.05,
            -0.06, 0.01,
        ];
        for (i, row) in table.rows.iter_mut().enumerate() {
            let xa = table.factors[0]
                .encode_numeric(row.factors[0].as_f64().unwrap())
                .unwrap();
            let xb = table.factors[1]
                .encode_numeric(row.factors[1].as_f64().unwrap())
                .unwrap();
            let y_raw = 8.40 + 1.15 * xa + 0.85 * xb + 0.65 * xa * xb - 1.60 * xb * xb + noise[i];
            let y_rounded = (y_raw * 100.0).round() / 100.0;
            row.responses = vec![Some(y_rounded)];
        }
        table.notes =
            "5-Factor Definitive Screening Design (12 foldover + 3 center = 15 runs; active effects: A, B, AB, B²)"
                .to_string();
        table
    }

    /// Return all built-in benchmark/demo datasets.
    pub fn all_samples() -> Vec<DesignTable> {
        vec![
            montgomery_ccd_chemical(),
            montgomery_2k_filtration(),
            montgomery_2k_center_yield(),
            one_way_etch_rate(),
            box_behnken_3factor(),
        ]
    }
}

// ============================================================================
// Unit tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn numeric_factors(k: usize) -> Vec<FactorDef> {
        (0..k)
            .map(|i| {
                let sym = factor_symbol(i);
                FactorDef::numeric(sym.clone(), format!("Factor {}", sym), "", -1.0, 1.0)
            })
            .collect()
    }

    fn one_response() -> Vec<ResponseDef> {
        vec![ResponseDef::new("R1", "Y", "")]
    }

    fn coded_matrix(table: &DesignTable) -> Vec<Vec<f64>> {
        table
            .rows
            .iter()
            .map(|row| {
                row.factors
                    .iter()
                    .enumerate()
                    .map(|(j, fv)| match (&table.factors[j].kind, fv) {
                        (FactorType::Numeric { .. }, FactorValue::Numeric(v)) => {
                            table.factors[j].encode_numeric(*v).unwrap()
                        }
                        (FactorType::Categoric { levels }, FactorValue::Categoric(s)) => {
                            if s == &levels[0] {
                                -1.0
                            } else {
                                1.0
                            }
                        }
                        _ => panic!("Mismatched factor value"),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn two_level_factorial_full_and_blocked() {
        // 2^3 with 3 center points in 2 blocks (confounds ABC)
        let mut cfg = TwoLevelFactorialConfig::new(numeric_factors(3), one_response());
        cfg.center_points_per_block = 3;
        cfg.num_blocks = 2;
        cfg.randomize = true;
        cfg.seed = 12345;

        let table = generate_two_level_factorial(&cfg).unwrap();
        assert_eq!(table.kind, DesignKind::TwoLevelFactorial);
        assert_eq!(table.rows.len(), 8 + 6);
        assert_eq!(table.num_blocks(), 2);

        // Verify block 1 runs all have ABC == -1 (principal block) and block 2 all have ABC == +1
        let mat = coded_matrix(&table);
        let mut b1_fact = 0;
        let mut b2_fact = 0;
        let mut b1_ctr = 0;
        let mut b2_ctr = 0;
        for (i, row) in table.rows.iter().enumerate() {
            assert_eq!(row.run_order, i + 1);
            match (row.block, row.point_type) {
                (1, PointType::Factorial) => {
                    assert!((mat[i][0] * mat[i][1] * mat[i][2] + 1.0).abs() < 1e-12);
                    b1_fact += 1;
                }
                (2, PointType::Factorial) => {
                    assert!((mat[i][0] * mat[i][1] * mat[i][2] - 1.0).abs() < 1e-12);
                    b2_fact += 1;
                }
                (1, PointType::Center) => b1_ctr += 1,
                (2, PointType::Center) => b2_ctr += 1,
                _ => panic!("Unexpected block or point type"),
            }
        }
        assert_eq!((b1_fact, b2_fact, b1_ctr, b2_ctr), (4, 4, 3, 3));

        // 2^4 in 4 blocks: each block has 4 runs and all main effects are orthogonal to blocks
        let mut cfg4 = TwoLevelFactorialConfig::new(numeric_factors(4), one_response());
        cfg4.num_blocks = 4;
        let t4 = generate_two_level_factorial(&cfg4).unwrap();
        assert_eq!(t4.rows.len(), 16);
        assert_eq!(t4.num_blocks(), 4);
        let m4 = coded_matrix(&t4);
        for blk in 1..=4 {
            let sub: Vec<&Vec<f64>> = t4
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.block == blk)
                .map(|(i, _)| &m4[i])
                .collect();
            assert_eq!(sub.len(), 4);
            for col in 0..4 {
                let sum: f64 = sub.iter().map(|r| r[col]).sum();
                assert!(sum.abs() < 1e-12, "Main effect {} confounded with block {}", col, blk);
            }
        }
    }

    #[test]
    fn two_level_factorial_mixed_numeric_categoric() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::categoric("B", "Catalyst", "", vec!["Cat1".into(), "Cat2".into()]),
        ];
        let mut cfg = TwoLevelFactorialConfig::new(factors, one_response());
        cfg.center_points_per_block = 2;
        let table = generate_two_level_factorial(&cfg).unwrap();
        // 4 factorial + 2 center points per categoric level = 8 runs
        assert_eq!(table.rows.len(), 8);
        let centers: Vec<&RunRow> = table
            .rows
            .iter()
            .filter(|r| r.point_type == PointType::Center)
            .collect();
        assert_eq!(centers.len(), 4);
        let cat1_ctrs = centers
            .iter()
            .filter(|r| r.factors[1] == FactorValue::Categoric("Cat1".into()))
            .count();
        let cat2_ctrs = centers
            .iter()
            .filter(|r| r.factors[1] == FactorValue::Categoric("Cat2".into()))
            .count();
        assert_eq!((cat1_ctrs, cat2_ctrs), (2, 2));
        for c in centers {
            assert_eq!(c.factors[0], FactorValue::Numeric(150.0));
        }
    }

    #[test]
    fn fractional_factorial_standard_catalog_orthogonality_and_resolution() {
        // Test every standard (k, p) design from k=3..=10
        let cases: &[(usize, usize, usize)] = &[
            (3, 1, 3),
            (4, 1, 4),
            (5, 1, 5),
            (5, 2, 3),
            (6, 1, 6),
            (6, 2, 4),
            (6, 3, 3),
            (7, 1, 7),
            (7, 2, 4),
            (7, 3, 4),
            (7, 4, 3),
            (8, 1, 8),
            (8, 2, 5),
            (8, 3, 4),
            (8, 4, 4),
            (9, 1, 9),
            (9, 2, 6),
            (9, 3, 4),
            (9, 4, 4),
            (9, 5, 3),
            (10, 1, 10),
            (10, 2, 6),
            (10, 3, 5),
            (10, 4, 4),
            (10, 5, 4),
            (10, 6, 3),
        ];

        for &(k, p, expected_res) in cases {
            let factors = numeric_factors(k);
            let meta = fractional_defining_relation(&factors, p, None).unwrap();
            assert_eq!(meta.resolution, expected_res, "2^({}-{}) resolution mismatch", k, p);
            assert_eq!(meta.defining_relation.len(), (1usize << p) - 1);

            let cfg = FractionalFactorialConfig::new(factors, one_response(), p);
            let table = generate_fractional_factorial(&cfg).unwrap();
            let n = 1usize << (k - p);
            assert_eq!(table.rows.len(), n);

            // Verify every main effect column sums to 0 and all pairs of main effects are orthogonal
            let mat = coded_matrix(&table);
            for c1 in 0..k {
                let sum: f64 = mat.iter().map(|r| r[c1]).sum();
                assert!(sum.abs() < 1e-12, "2^({}-{}) col {} not balanced", k, p, c1);
                for c2 in (c1 + 1)..k {
                    let dot: f64 = mat.iter().map(|r| r[c1] * r[c2]).sum();
                    assert!(
                        dot.abs() < 1e-12,
                        "2^({}-{}) cols {},{} not orthogonal",
                        k,
                        p,
                        c1,
                        c2
                    );
                }
            }
        }
    }

    #[test]
    fn fractional_factorial_custom_generators() {
        let factors = numeric_factors(4);
        let mut cfg = FractionalFactorialConfig::new(factors.clone(), one_response(), 1);
        cfg.custom_generators = Some(vec!["D = -ABC".to_string()]);
        cfg.center_points = 2;
        let table = generate_fractional_factorial(&cfg).unwrap();
        assert_eq!(table.rows.len(), 10);

        let mat = coded_matrix(&table);
        for (i, row) in table.rows.iter().enumerate() {
            if row.point_type == PointType::Factorial {
                let prod = mat[i][0] * mat[i][1] * mat[i][2] * mat[i][3];
                assert!((prod + 1.0).abs() < 1e-12);
            }
        }

        let meta = fractional_defining_relation(&factors, 0, Some(&["D=-ABC".to_string()])).unwrap();
        assert_eq!(meta.resolution, 4);
        assert_eq!(meta.defining_relation, vec!["-ABCD".to_string()]);
    }

    #[test]
    fn plackett_burman_all_sizes_strictly_orthogonal() {
        for &n in &[12usize, 16, 20, 24] {
            let k = n - 1;
            let mut cfg = PlackettBurmanConfig::new(numeric_factors(k), one_response(), n);
            cfg.center_points = 3;
            let table = generate_plackett_burman(&cfg).unwrap();
            assert_eq!(table.kind, DesignKind::PlackettBurman);
            assert_eq!(table.rows.len(), n + 3);

            let mat = coded_matrix(&table);
            let pb_only = &mat[..n];
            for c1 in 0..k {
                let sum: f64 = pb_only.iter().map(|r| r[c1]).sum();
                assert!(sum.abs() < 1e-12, "PB{} col {} sum = {}", n, c1, sum);
                for c2 in (c1 + 1)..k {
                    let dot: f64 = pb_only.iter().map(|r| r[c1] * r[c2]).sum();
                    assert!(dot.abs() < 1e-12, "PB{} cols {},{} dot = {}", n, c1, c2, dot);
                }
            }
        }
    }

    #[test]
    fn general_factorial_cartesian_and_blocking() {
        let specs = vec![
            GeneralFactorSpec::numeric("A", "Speed", "rpm", vec![100.0, 200.0, 300.0]),
            GeneralFactorSpec::categoric(
                "B",
                "Material",
                "",
                vec!["Steel".into(), "Alloy".into(), "Ceramic".into()],
            ),
        ];
        let mut cfg = GeneralFactorialConfig::new(specs, one_response());
        cfg.num_blocks = 3;
        let table = generate_general_factorial(&cfg).unwrap();
        assert_eq!(table.kind, DesignKind::GeneralFactorial);
        assert_eq!(table.rows.len(), 9);
        assert_eq!(table.num_blocks(), 3);
        // Each block must contain all 3 levels of A and all 3 levels of B once each
        for blk in 1..=3 {
            let mut a_vals = Vec::new();
            let mut b_vals = Vec::new();
            for r in table.rows.iter().filter(|r| r.block == blk) {
                a_vals.push(r.factors[0].as_f64().unwrap() as i64);
                b_vals.push(r.factors[1].as_str().unwrap().to_string());
            }
            a_vals.sort_unstable();
            b_vals.sort();
            assert_eq!(a_vals, vec![100, 200, 300]);
            assert_eq!(b_vals, vec!["Alloy", "Ceramic", "Steel"]);
        }
    }

    #[test]
    fn ccd_alpha_formulas_blocking_and_half_fraction() {
        // Exact alpha formulas
        assert!((compute_ccd_alpha(CcdAlpha::Rotatable, 2, 4, 5).unwrap() - 2.0_f64.sqrt()).abs() < 1e-12);
        assert!((compute_ccd_alpha(CcdAlpha::FaceCentered, 3, 8, 6).unwrap() - 1.0).abs() < 1e-12);
        assert!((compute_ccd_alpha(CcdAlpha::Spherical, 3, 8, 6).unwrap() - 3.0_f64.sqrt()).abs() < 1e-12);
        // For k=2, n_f=4, n_c=8 -> N=16 -> orthogonal quadratic alpha == sqrt(2)
        assert!(
            (compute_ccd_alpha(CcdAlpha::OrthogonalQuadratic, 2, 4, 8).unwrap() - 2.0_f64.sqrt()).abs()
                < 1e-12
        );
        assert!((compute_ccd_alpha(CcdAlpha::Custom(1.5), 2, 4, 4).unwrap() - 1.5).abs() < 1e-12);

        // 2-block cube vs star split for k=5 half-fraction
        let mut cfg = CcdConfig::blocked(numeric_factors(5), one_response(), CcdAlpha::Rotatable, 4, 2);
        cfg.half_fraction = true;
        cfg.randomize = true;
        cfg.seed = 99;
        let table = generate_ccd(&cfg).unwrap();
        // n_f = 16, n_a = 10, n_c = 6 -> 32 runs
        assert_eq!(table.rows.len(), 32);
        assert_eq!(table.num_blocks(), 2);
        let b1_fact = table.rows.iter().filter(|r| r.block == 1 && r.point_type == PointType::Factorial).count();
        let b1_ctr = table.rows.iter().filter(|r| r.block == 1 && r.point_type == PointType::Center).count();
        let b2_ax = table.rows.iter().filter(|r| r.block == 2 && r.point_type == PointType::Axial).count();
        let b2_ctr = table.rows.iter().filter(|r| r.block == 2 && r.point_type == PointType::Center).count();
        assert_eq!((b1_fact, b1_ctr, b2_ax, b2_ctr), (16, 4, 10, 2));

        // Half-fraction for k=4 must be rejected
        let mut bad = CcdConfig::new(numeric_factors(4), one_response(), CcdAlpha::Rotatable, 4);
        bad.half_fraction = true;
        assert!(generate_ccd(&bad).is_err());
    }

    #[test]
    fn box_behnken_all_k_and_orthogonal_blocking() {
        let expected: &[(usize, usize, usize, usize)] = &[
            // (k, edge_runs, blocks, center_points)
            (3, 12, 1, 3),
            (4, 24, 3, 6),
            (5, 40, 2, 6),
            (6, 48, 2, 6),
            (7, 56, 2, 6),
        ];

        for &(k, edge_runs, blocks, n_c) in expected {
            let mut cfg = BoxBehnkenConfig::new(numeric_factors(k), one_response(), n_c);
            cfg.blocks = blocks;
            let table = generate_box_behnken(&cfg).unwrap();
            assert_eq!(table.kind, DesignKind::BoxBehnken);
            assert_eq!(table.rows.len(), edge_runs + n_c);
            assert_eq!(table.num_blocks(), blocks);

            let mat = coded_matrix(&table);
            let mut ref_quad_mean: Option<f64> = None;
            for blk in 1..=blocks {
                let sub: Vec<&Vec<f64>> = table
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.block == blk)
                    .map(|(i, _)| &mat[i])
                    .collect();
                let nb = sub.len() as f64;
                for i in 0..k {
                    let mean_x: f64 = sub.iter().map(|r| r[i]).sum::<f64>() / nb;
                    assert!(mean_x.abs() < 1e-12, "BBD k={} blk {} linear non-zero", k, blk);
                    let mean_x2: f64 = sub.iter().map(|r| r[i] * r[i]).sum::<f64>() / nb;
                    if let Some(rm) = ref_quad_mean {
                        assert!(
                            (mean_x2 - rm).abs() < 1e-12,
                            "BBD k={} blk {} quad mean mismatch",
                            k,
                            blk
                        );
                    } else {
                        ref_quad_mean = Some(mean_x2);
                    }
                    for j in (i + 1)..k {
                        let mean_xij: f64 = sub.iter().map(|r| r[i] * r[j]).sum::<f64>() / nb;
                        assert!(mean_xij.abs() < 1e-12, "BBD k={} blk {} 2FI non-zero", k, blk);
                    }
                }
            }
        }
    }

    #[test]
    fn historical_data_validation() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 10.0, 50.0),
            FactorDef::categoric("B", "Batch", "", vec!["L1".into(), "L2".into()]),
        ];
        let responses = one_response();
        let rows = vec![RunRow {
            std_order: 0,
            run_order: 0,
            block: 0,
            point_type: PointType::Custom,
            factors: vec![FactorValue::Numeric(25.0), FactorValue::Categoric("L1".into())],
            responses: vec![Some(99.5)],
            ignored: false,
            note: "pilot".to_string(),
        }];

        let table = generate_historical_data("Pilot", factors.clone(), responses.clone(), rows, "").unwrap();
        assert_eq!(table.kind, DesignKind::HistoricalData);
        assert_eq!(table.rows[0].std_order, 1);
        assert_eq!(table.rows[0].run_order, 1);
        assert_eq!(table.rows[0].block, 1);

        // Unknown categoric level must fail
        let bad_rows = vec![RunRow {
            std_order: 1,
            run_order: 1,
            block: 1,
            point_type: PointType::Custom,
            factors: vec![FactorValue::Numeric(25.0), FactorValue::Categoric("Unknown".into())],
            responses: vec![Some(10.0)],
            ignored: false,
            note: String::new(),
        }];
        assert!(generate_historical_data("Bad", factors, responses, bad_rows, "").is_err());
    }

    #[test]
    fn samples_integrity_and_textbook_benchmarks() {
        // 1. Montgomery Ch. 11 CCD
        let ccd = samples::montgomery_ccd_chemical();
        assert_eq!(ccd.rows.len(), 13);
        assert_eq!(ccd.responses.len(), 3);
        let center_yield_mean: f64 = ccd
            .rows
            .iter()
            .filter(|r| r.point_type == PointType::Center)
            .map(|r| r.responses[0].unwrap())
            .sum::<f64>()
            / 5.0;
        assert!((center_yield_mean - 79.94).abs() < 1e-12);

        // 2. Montgomery Ch. 6 Filtration Rate 2^4
        let filt = samples::montgomery_2k_filtration();
        assert_eq!(filt.rows.len(), 16);
        let m = coded_matrix(&filt);
        let eff_a: f64 = filt
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| m[i][0] * r.responses[0].unwrap())
            .sum::<f64>()
            / 8.0;
        let eff_ac: f64 = filt
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| m[i][0] * m[i][2] * r.responses[0].unwrap())
            .sum::<f64>()
            / 8.0;
        assert!((eff_a - 21.625).abs() < 1e-12);
        assert!((eff_ac - (-18.125)).abs() < 1e-12);

        // 3. Montgomery 2^2 + center points curvature
        let curv = samples::montgomery_2k_center_yield();
        assert_eq!(curv.rows.len(), 9);
        let yf: f64 = curv
            .rows
            .iter()
            .filter(|r| r.point_type == PointType::Factorial)
            .map(|r| r.responses[0].unwrap())
            .sum::<f64>()
            / 4.0;
        let yc: f64 = curv
            .rows
            .iter()
            .filter(|r| r.point_type == PointType::Center)
            .map(|r| r.responses[0].unwrap())
            .sum::<f64>()
            / 5.0;
        let ss_curv = (4.0 * 5.0 / 9.0) * (yf - yc).powi(2);
        assert!((ss_curv - 10.658).abs() < 1e-10);

        // 4. Montgomery Ch. 3 Etch Rate One-Way ANOVA
        let etch = samples::one_way_etch_rate();
        assert_eq!(etch.rows.len(), 20);
        let grand_mean: f64 = etch
            .rows
            .iter()
            .map(|r| r.responses[0].unwrap())
            .sum::<f64>()
            / 20.0;
        let mut ss_treat = 0.0;
        let mut ss_err = 0.0;
        for lvl in ["160", "180", "200", "220"] {
            let ys: Vec<f64> = etch
                .rows
                .iter()
                .filter(|r| r.factors[0].as_str() == Some(lvl))
                .map(|r| r.responses[0].unwrap())
                .collect();
            assert_eq!(ys.len(), 5);
            let mean = ys.iter().sum::<f64>() / 5.0;
            ss_treat += 5.0 * (mean - grand_mean).powi(2);
            ss_err += ys.iter().map(|&y| (y - mean).powi(2)).sum::<f64>();
        }
        assert!((ss_treat - 66870.55).abs() < 1e-6);
        assert!((ss_err - 5339.20).abs() < 1e-6);

        // 5. Box-Behnken 3-factor sample
        let bbd = samples::box_behnken_3factor();
        assert_eq!(bbd.rows.len(), 15);
        assert_eq!(
            bbd.rows.iter().filter(|r| r.point_type == PointType::Edge).count(),
            12
        );
        assert_eq!(
            bbd.rows.iter().filter(|r| r.point_type == PointType::Center).count(),
            3
        );
        assert_eq!(samples::all_samples().len(), 5);
    }

    #[test]
    fn ccd_orthogonal_quadratic_columns_are_mutually_orthogonal() {
        for &(k, half_fraction, n_c) in &[(2usize, false, 5usize), (3, false, 6), (5, true, 6)] {
            let mut cfg = CcdConfig::new(
                numeric_factors(k),
                one_response(),
                CcdAlpha::OrthogonalQuadratic,
                n_c,
            );
            cfg.half_fraction = half_fraction;
            let table = generate_ccd(&cfg).unwrap();
            let mat = coded_matrix(&table);
            let n = mat.len() as f64;
            let means_sq: Vec<f64> = (0..k)
                .map(|c| mat.iter().map(|r| r[c] * r[c]).sum::<f64>() / n)
                .collect();
            for i in 0..k {
                for j in (i + 1)..k {
                    let dot: f64 = mat
                        .iter()
                        .map(|r| (r[i] * r[i] - means_sq[i]) * (r[j] * r[j] - means_sq[j]))
                        .sum();
                    assert!(
                        dot.abs() < 1e-10,
                        "OrthogonalQuadratic CCD k={} cols {},{} centered x^2 dot = {}",
                        k,
                        i,
                        j,
                        dot
                    );
                }
            }
        }
    }

    #[test]
    fn randomization_determinism_and_error_paths() {
        let mut cfg1 = TwoLevelFactorialConfig::new(numeric_factors(3), one_response());
        cfg1.randomize = true;
        cfg1.seed = 777;
        let t1 = generate_two_level_factorial(&cfg1).unwrap();
        let t2 = generate_two_level_factorial(&cfg1).unwrap();
        assert_eq!(t1, t2);

        let mut cfg2 = cfg1.clone();
        cfg2.seed = 888;
        let t3 = generate_two_level_factorial(&cfg2).unwrap();
        assert_ne!(
            t1.rows.iter().map(|r| r.std_order).collect::<Vec<_>>(),
            t3.rows.iter().map(|r| r.std_order).collect::<Vec<_>>()
        );

        // Error checks
        let bad_bounds = vec![FactorDef::numeric("A", "Bad", "", 10.0, 5.0)];
        assert!(generate_two_level_factorial(&TwoLevelFactorialConfig::new(bad_bounds, vec![])).is_err());

        let three_lvl_cat = vec![FactorDef::categoric(
            "A",
            "Cat",
            "",
            vec!["1".into(), "2".into(), "3".into()],
        )];
        assert!(generate_two_level_factorial(&TwoLevelFactorialConfig::new(three_lvl_cat, vec![])).is_err());

        // Center points with only categoric factors
        let two_lvl_cat = vec![FactorDef::categoric("A", "Cat", "", vec!["L".into(), "H".into()])];
        let mut cat_ctr = TwoLevelFactorialConfig::new(two_lvl_cat, vec![]);
        cat_ctr.center_points_per_block = 2;
        assert!(generate_two_level_factorial(&cat_ctr).is_err());

        // Invalid PB run count and too many factors
        assert!(generate_plackett_burman(&PlackettBurmanConfig::new(numeric_factors(5), vec![], 14)).is_err());
        assert!(generate_plackett_burman(&PlackettBurmanConfig::new(numeric_factors(12), vec![], 12)).is_err());

        // Auto PB size selection
        let pb_auto = generate_plackett_burman(&PlackettBurmanConfig::new(numeric_factors(13), vec![], 0)).unwrap();
        assert_eq!(pb_auto.rows.len(), 16);

        // Invalid BBD k=8 and invalid blocks
        assert!(generate_box_behnken(&BoxBehnkenConfig::new(numeric_factors(8), vec![], 3)).is_err());
        let mut bad_bbd = BoxBehnkenConfig::new(numeric_factors(3), vec![], 3);
        bad_bbd.blocks = 2;
        assert!(generate_box_behnken(&bad_bbd).is_err());

        // Invalid CCD custom alpha
        assert!(generate_ccd(&CcdConfig::new(numeric_factors(2), vec![], CcdAlpha::Custom(0.0), 3)).is_err());

        // Malformed / aliased / cyclic custom fractional generators
        let f4 = numeric_factors(4);
        assert!(fractional_defining_relation(&f4, 0, Some(&["D_ABC".into()])).is_err());
        assert!(fractional_defining_relation(&f4, 0, Some(&["D=A".into()])).is_err());
        assert!(fractional_defining_relation(&f4, 0, Some(&["C=D".into(), "D=C".into()])).is_err());
    }

    #[test]
    fn conference_matrices_exact_orthogonality_all_even_orders() {
        for &m in &[4usize, 6, 8, 10, 12] {
            let c = build_conference_matrix(m).expect("valid conference matrix order");
            assert_eq!(c.len(), m);
            for i in 0..m {
                assert_eq!(c[i].len(), m);
                assert_eq!(c[i][i], 0, "C_{} diagonal [{},{}] must be 0", m, i, i);
                for j in 0..m {
                    if i != j {
                        assert!(
                            c[i][j] == 1 || c[i][j] == -1,
                            "C_{} off-diagonal [{},{}] must be +/-1, got {}",
                            m,
                            i,
                            j,
                            c[i][j]
                        );
                    }
                    let mut dot: i32 = 0;
                    for r in 0..m {
                        dot += (c[r][i] as i32) * (c[r][j] as i32);
                    }
                    let expected = if i == j { (m - 1) as i32 } else { 0 };
                    assert_eq!(
                        dot, expected,
                        "C_{}^T C_{}[{},{}] = {}, expected {}",
                        m, m, i, j, dot, expected
                    );
                }
            }
        }
        assert!(build_conference_matrix(2).is_err());
        assert!(build_conference_matrix(5).is_err());
    }

    #[test]
    fn definitive_screening_all_k_orthogonality_and_quadratic_estimability() {
        let expected_runs: &[(usize, usize)] = &[
            (3, 9),
            (4, 9),
            (5, 13),
            (6, 13),
            (7, 17),
            (8, 17),
            (9, 21),
            (10, 21),
            (11, 25),
            (12, 25),
        ];

        for &(k, n_expected) in expected_runs {
            let cfg = DefinitiveScreeningConfig::new(numeric_factors(k), one_response());
            let table = generate_definitive_screening(&cfg).unwrap();
            assert_eq!(table.kind, DesignKind::DefinitiveScreening);
            assert_eq!(table.rows.len(), n_expected, "DSD k={} run count mismatch", k);
            assert_eq!(
                table.rows.iter().filter(|r| r.point_type == PointType::Edge).count(),
                n_expected - 1
            );
            assert_eq!(
                table.rows.iter().filter(|r| r.point_type == PointType::Center).count(),
                1
            );

            let mat = coded_matrix(&table);
            // 1. Main effects sum to 0 and are mutually orthogonal
            for i in 0..k {
                let sum: f64 = mat.iter().map(|r| r[i]).sum();
                assert!(sum.abs() < 1e-12, "DSD k={} main {} sum = {}", k, i, sum);
                for j in (i + 1)..k {
                    let dot: f64 = mat.iter().map(|r| r[i] * r[j]).sum();
                    assert!(dot.abs() < 1e-12, "DSD k={} main {},{} dot = {}", k, i, j, dot);
                }
                // 2. Main effect i strictly orthogonal to EVERY 2FI (a < b)
                for a in 0..k {
                    for b in (a + 1)..k {
                        let dot: f64 = mat.iter().map(|r| r[i] * r[a] * r[b]).sum();
                        assert!(
                            dot.abs() < 1e-12,
                            "DSD k={} main {} vs 2FI ({},{}) dot = {}",
                            k,
                            i,
                            a,
                            b,
                            dot
                        );
                    }
                    // 3. Main effect i strictly orthogonal to EVERY pure quadratic (a^2)
                    let dot_q: f64 = mat.iter().map(|r| r[i] * r[a] * r[a]).sum();
                    assert!(
                        dot_q.abs() < 1e-12,
                        "DSD k={} main {} vs quad {}^2 dot = {}",
                        k,
                        i,
                        a,
                        dot_q
                    );
                }
            }

            // 4. Intercept + all k main effects + all k pure quadratic terms simultaneously estimable
            let mut rows_mq = Vec::with_capacity(mat.len());
            for r in &mat {
                let mut v = Vec::with_capacity(1 + 2 * k);
                v.push(1.0);
                for j in 0..k {
                    v.push(r[j]);
                }
                for j in 0..k {
                    v.push(r[j] * r[j]);
                }
                rows_mq.push(v);
            }
            let x_mq = Matrix::from_rows(&rows_mq).unwrap();
            let svd = Svd::decompose(&x_mq);
            let rank = svd.rank(DEFAULT_RANK_TOL);
            assert_eq!(
                rank,
                1 + 2 * k,
                "DSD k={} main+quadratic rank = {}, expected {}",
                k,
                rank,
                1 + 2 * k
            );
        }
    }

    #[test]
    fn definitive_screening_blocking_sample_and_validation() {
        // 2-block DSD with extra center point: main effects strictly orthogonal to blocks
        let mut cfg = DefinitiveScreeningConfig::new(numeric_factors(6), one_response());
        cfg.extra_center_points = 1;
        cfg.blocks = 2;
        cfg.randomize = true;
        cfg.seed = Some(77);
        let table = generate_definitive_screening(&cfg).unwrap();
        assert_eq!(table.rows.len(), 14);
        assert_eq!(table.num_blocks(), 2);

        let mat = coded_matrix(&table);
        for blk in 1..=2 {
            for col in 0..6 {
                let sum: f64 = table
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.block == blk)
                    .map(|(i, _)| mat[i][col])
                    .sum();
                assert!(sum.abs() < 1e-12, "Blocked DSD main {} not orthogonal to block {}", col, blk);
            }
        }

        // Built-in textbook sample: dsd_bioprocess_screening
        let bio = samples::dsd_bioprocess_screening();
        assert_eq!(bio.kind, DesignKind::DefinitiveScreening);
        assert_eq!(bio.factors.len(), 5);
        assert_eq!(bio.responses.len(), 1);
        assert_eq!(bio.rows.len(), 15);
        assert_eq!(
            bio.rows.iter().filter(|r| r.point_type == PointType::Edge).count(),
            12
        );
        assert_eq!(
            bio.rows.iter().filter(|r| r.point_type == PointType::Center).count(),
            3
        );

        // Verify ANOVA detects true active linear (A, B), interaction (AB), and quadratic (B^2)
        let terms = vec![
            crate::types::ModelTerm::main(0),
            crate::types::ModelTerm::main(1),
            crate::types::ModelTerm::main(2),
            crate::types::ModelTerm::main(3),
            crate::types::ModelTerm::main(4),
            crate::types::ModelTerm::interaction2(0, 1),
            crate::types::ModelTerm::quadratic(1),
        ];
        let acfg = crate::types::AnalysisConfig::new(0, terms);
        let report = crate::anova::analyze_anova(&bio, &acfg).unwrap();
        for active in ["A", "B", "AB", "B²"] {
            let row = report
                .term_rows
                .iter()
                .find(|r| r.source == active)
                .unwrap_or_else(|| panic!("Missing ANOVA row for {}", active));
            assert!(
                row.p_value.unwrap() < 0.001,
                "Expected active DSD term {} to be highly significant, got p = {:?}",
                active,
                row.p_value
            );
        }
        for inactive in ["C", "D", "E"] {
            let row = report
                .term_rows
                .iter()
                .find(|r| r.source == inactive)
                .unwrap_or_else(|| panic!("Missing ANOVA row for {}", inactive));
            assert!(
                row.p_value.unwrap() > 0.1,
                "Expected inactive DSD term {} to be non-significant, got p = {:?}",
                inactive,
                row.p_value
            );
        }

        // Validation error paths
        assert!(generate_definitive_screening(&DefinitiveScreeningConfig::new(
            numeric_factors(2),
            one_response()
        ))
        .is_err());
        assert!(generate_definitive_screening(&DefinitiveScreeningConfig::new(
            numeric_factors(13),
            one_response()
        ))
        .is_err());
        let mut mixed = numeric_factors(3);
        mixed.push(FactorDef::categoric("D", "Cat", "", vec!["L".into(), "H".into()]));
        assert!(generate_definitive_screening(&DefinitiveScreeningConfig::new(
            mixed,
            one_response()
        ))
        .is_err());
        let mut bad_blk = DefinitiveScreeningConfig::new(numeric_factors(4), one_response());
        bad_blk.blocks = 3;
        assert!(generate_definitive_screening(&bad_blk).is_err());
    }

    #[test]
    fn d_optimal_quadratic_rank_efficiency_and_determinism() {
        let factors = numeric_factors(4);
        let cfg = DOptimalConfig {
            name: "4-Factor Quadratic D-Optimal".to_string(),
            factors: factors.clone(),
            responses: one_response(),
            model_order: ModelOrder::Quadratic,
            num_runs: 20,
            center_points: 0,
            num_starts: 16,
            randomize: false,
            seed: Some(20270101),
        };

        let t0 = std::time::Instant::now();
        let table = generate_d_optimal(&cfg).unwrap();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(table.kind, DesignKind::DOptimal);
        assert_eq!(table.rows.len(), 20);
        assert!(table.notes.contains("D-Optimal design"));
        assert!(table.notes.contains("log|X'X|="));

        // Verify exact full column rank (p = 15 for 4-factor Quadratic) and compute log|X'X|
        let terms = generate_terms_for_order(&factors, ModelOrder::Quadratic);
        let encoded =
            crate::coding::build_design_matrix(&table, &terms, None, false, false).unwrap();
        let p = encoded.x.cols;
        assert_eq!(p, 15);
        let svd_opt = Svd::decompose(&encoded.x);
        assert_eq!(svd_opt.rank(DEFAULT_RANK_TOL), p);
        let opt_log_det: f64 = svd_opt.s.iter().take(p).map(|&s| 2.0 * s.ln()).sum();

        // Compare against random 20-run designs on the same {-1, 0, +1}^4 candidate grid
        let encoder = PredictionRowEncoder::new(&factors, &terms, 0, false).unwrap();
        let cands = [-1.0_f64, 0.0, 1.0];
        let mut rng = Rng::new(98765);
        let mut best_rand_log_det = f64::NEG_INFINITY;
        for _ in 0..20 {
            let mut rows_x = Vec::with_capacity(20);
            for _ in 0..20 {
                let cn: Vec<f64> = (0..4).map(|_| cands[(rng.next_u64() as usize) % 3]).collect();
                let mut rx = vec![0.0_f64; p];
                encoder.encode_coded_into(&cn, &[0; 4], &mut rx).unwrap();
                rows_x.push(rx);
            }
            let x_rand = Matrix::from_rows(&rows_x).unwrap();
            let svd_r = Svd::decompose(&x_rand);
            if svd_r.rank(DEFAULT_RANK_TOL) == p {
                let ld: f64 = svd_r.s.iter().take(p).map(|&s| 2.0 * s.ln()).sum();
                if ld > best_rand_log_det {
                    best_rand_log_det = ld;
                }
            }
        }
        assert!(
            opt_log_det > best_rand_log_det + 5.0,
            "D-Optimal log|X'X| ({:.3}) should significantly exceed random ({:.3}); elapsed={:.2}ms",
            opt_log_det,
            best_rand_log_det,
            elapsed_ms
        );
        #[cfg(not(debug_assertions))]
        assert!(
            elapsed_ms < 50.0,
            "4-factor Quadratic 20-run D-Optimal took {:.2}ms (budget < 50ms)",
            elapsed_ms
        );
        eprintln!(
            "[D-Optimal 4f Quad N=20] elapsed={:.2}ms | {} | best_random_log_det={:.4}",
            elapsed_ms, table.notes, best_rand_log_det
        );

        // Deterministic reproducibility
        let table2 = generate_d_optimal(&cfg).unwrap();
        assert_eq!(table, table2);
    }

    #[test]
    fn d_optimal_mixed_categoric_centers_saturated_and_errors() {
        let mixed_factors = vec![
            FactorDef::numeric("A", "Temp", "°C", 50.0, 100.0),
            FactorDef::numeric("B", "Pressure", "bar", 1.0, 5.0),
            FactorDef::categoric(
                "C",
                "Catalyst",
                "",
                vec!["Alpha".into(), "Beta".into(), "Gamma".into()],
            ),
        ];

        for &order in &[ModelOrder::Linear, ModelOrder::TwoFI, ModelOrder::Quadratic] {
            let cfg = DOptimalConfig {
                name: String::new(),
                factors: mixed_factors.clone(),
                responses: one_response(),
                model_order: order,
                num_runs: 0, // default p + 5
                center_points: 2,
                num_starts: 12,
                randomize: true,
                seed: Some(1234),
            };
            let table = generate_d_optimal(&cfg).unwrap();
            let terms = generate_terms_for_order(&mixed_factors, order);
            let encoded =
                crate::coding::build_design_matrix(&table, &terms, None, false, false).unwrap();
            let p = encoded.x.cols;
            assert_eq!(table.rows.len(), p + 5);
            assert!(
                table
                    .rows
                    .iter()
                    .filter(|r| r.point_type == PointType::Center)
                    .count()
                    >= 2
            );
            let svd = Svd::decompose(&encoded.x);
            assert_eq!(
                svd.rank(DEFAULT_RANK_TOL),
                p,
                "Mixed D-Optimal ({}) failed full rank",
                order.as_str()
            );
        }

        // Saturated N == p (3-factor Quadratic -> p = 10, N = 10)
        let f3 = numeric_factors(3);
        let sat_cfg = DOptimalConfig::new(f3.clone(), one_response(), ModelOrder::Quadratic, 10);
        let sat_table = generate_d_optimal(&sat_cfg).unwrap();
        let terms3 = generate_terms_for_order(&f3, ModelOrder::Quadratic);
        let enc3 =
            crate::coding::build_design_matrix(&sat_table, &terms3, None, false, false).unwrap();
        assert_eq!(Svd::decompose(&enc3.x).rank(DEFAULT_RANK_TOL), 10);

        // Error paths
        assert!(generate_d_optimal(&DOptimalConfig::new(
            f3.clone(),
            one_response(),
            ModelOrder::Quadratic,
            9 // < p = 10
        ))
        .is_err());
        assert!(generate_d_optimal(&DOptimalConfig::new(
            f3.clone(),
            one_response(),
            ModelOrder::Linear,
            501
        ))
        .is_err());
        let mut too_many_centers =
            DOptimalConfig::new(f3, one_response(), ModelOrder::Linear, 6);
        too_many_centers.center_points = 7;
        assert!(generate_d_optimal(&too_many_centers).is_err());

        let cat_only = vec![FactorDef::categoric("A", "Cat", "", vec!["X".into(), "Y".into()])];
        let mut cat_ctr = DOptimalConfig::new(cat_only, one_response(), ModelOrder::Linear, 4);
        cat_ctr.center_points = 1;
        assert!(generate_d_optimal(&cat_ctr).is_err());
    }

    #[test]
    fn augment_design_foldover_resolves_fractional_aliases() {
        // 2^(4-1) Resolution IV fractional factorial (D = ABC, 8 runs) with measured responses
        let f4 = numeric_factors(4);
        let mut frac = generate_fractional_factorial(&FractionalFactorialConfig::new(
            f4.clone(),
            one_response(),
            1,
        ))
        .unwrap();
        for (i, row) in frac.rows.iter_mut().enumerate() {
            row.responses = vec![Some(50.0 + (i as f64) * 2.5)];
            row.note = format!("orig-{}", i + 1);
        }

        let aug = augment_design(
            &frac,
            &AugmentConfig {
                mode: AugmentMode::FoldOverAll,
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();

        assert_eq!(aug.rows.len(), 16);
        assert_eq!(aug.num_blocks(), 2);

        // Original 8 rows preserved 100% untouched
        for i in 0..8 {
            assert_eq!(aug.rows[i], frac.rows[i]);
        }
        // New 8 rows in Block 2 with empty responses and exact sign-flipped coordinates
        let mat = coded_matrix(&aug);
        for i in 8..16 {
            assert_eq!(aug.rows[i].block, 2);
            assert_eq!(aug.rows[i].std_order, i + 1);
            assert_eq!(aug.rows[i].run_order, i + 1);
            assert_eq!(aug.rows[i].responses, vec![None]);
            assert!(!aug.rows[i].ignored);
            assert_eq!(aug.rows[i].note, "Augmented (Fold-Over)");
            for col in 0..4 {
                assert!(
                    (mat[i][col] + mat[i - 8][col]).abs() < 1e-12,
                    "Fold-over row {} col {} must be sign-flipped",
                    i,
                    col
                );
            }
        }

        // Single-factor fold-over (flip D) on 2^(4-1) Res IV yields D = -ABC in Block 2,
        // de-aliasing ALL 6 2FIs: rank([1, Block, 4 main, 6 2FI]) == 12
        let aug_single_d = augment_design(
            &frac,
            &AugmentConfig {
                mode: AugmentMode::FoldOverSingle { factor_index: 3 },
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();
        let mat_sd = coded_matrix(&aug_single_d);
        for i in 8..16 {
            let prod = mat_sd[i][0] * mat_sd[i][1] * mat_sd[i][2] * mat_sd[i][3];
            assert!((prod + 1.0).abs() < 1e-12, "Single-D fold-over row {} must satisfy D = -ABC", i);
        }
        let two_fi_terms = generate_terms_for_order(&f4, ModelOrder::TwoFI);
        let enc = crate::coding::build_design_matrix(&aug_single_d, &two_fi_terms, None, true, false)
            .unwrap();
        assert_eq!(enc.x.cols, 12);
        assert_eq!(Svd::decompose(&enc.x).rank(DEFAULT_RANK_TOL), 12);

        // Full fold-over on a 2^(5-2) Res III fractional factorial upgrades it to Res IV:
        // every main effect becomes strictly orthogonal to every 2FI and to Block!
        let f5 = numeric_factors(5);
        let frac_res3 = generate_fractional_factorial(&FractionalFactorialConfig::new(
            f5,
            one_response(),
            2,
        ))
        .unwrap();
        let aug_res4 = augment_design(
            &frac_res3,
            &AugmentConfig {
                mode: AugmentMode::FoldOverAll,
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();
        assert_eq!(aug_res4.rows.len(), 16);
        let m5 = coded_matrix(&aug_res4);
        for i in 0..5 {
            for a in 0..5 {
                for b in (a + 1)..5 {
                    let dot: f64 = m5.iter().map(|r| r[i] * r[a] * r[b]).sum();
                    assert!(
                        dot.abs() < 1e-12,
                        "Res III FoldOverAll main {} still aliased with ({},{}): dot={}",
                        i,
                        a,
                        b,
                        dot
                    );
                }
            }
        }

        // FoldOverSingle on factor 1 with mixed numeric + 2-level categoric
        let mixed = vec![
            FactorDef::numeric("A", "Temp", "°C", 10.0, 30.0),
            FactorDef::categoric("B", "Cat", "", vec!["Low".into(), "High".into()]),
        ];
        let base_mixed =
            generate_two_level_factorial(&TwoLevelFactorialConfig::new(mixed, one_response()))
                .unwrap();
        let single_fo = augment_design(
            &base_mixed,
            &AugmentConfig {
                mode: AugmentMode::FoldOverSingle { factor_index: 1 },
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();
        assert_eq!(single_fo.rows.len(), 8);
        for i in 0..4 {
            // Factor 0 unchanged, Factor 1 flipped
            assert_eq!(single_fo.rows[4 + i].factors[0], base_mixed.rows[i].factors[0]);
            assert_ne!(single_fo.rows[4 + i].factors[1], base_mixed.rows[i].factors[1]);
            assert_eq!(single_fo.rows[4 + i].block, 2);
        }
    }

    #[test]
    fn augment_design_axial_to_ccd_centers_replicates_and_errors() {
        // Augment Montgomery 2^2 + 5 center points into a rotatable CCD in Block 2
        let base = samples::montgomery_2k_center_yield();
        assert_eq!(base.rows.len(), 9);

        let ccd_aug = augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::AddAxialToCcd {
                    alpha: CcdAlpha::Rotatable,
                    center_points: 2,
                },
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();

        assert_eq!(ccd_aug.kind, DesignKind::CentralComposite);
        assert_eq!(ccd_aug.rows.len(), 9 + 4 + 2);
        assert_eq!(ccd_aug.num_blocks(), 2);

        // Original 9 runs + measured Yield responses in Block 1 preserved 100% untouched
        for i in 0..9 {
            assert_eq!(ccd_aug.rows[i], base.rows[i]);
        }
        assert_eq!(
            ccd_aug.rows[9..]
                .iter()
                .filter(|r| r.block == 2 && r.point_type == PointType::Axial)
                .count(),
            4
        );
        assert_eq!(
            ccd_aug.rows[9..]
                .iter()
                .filter(|r| r.block == 2 && r.point_type == PointType::Center)
                .count(),
            2
        );

        // Verify full quadratic estimability: rank([1, Block, A, B, AB, A^2, B^2]) == 7
        let quad_terms = generate_terms_for_order(&ccd_aug.factors, ModelOrder::Quadratic);
        let enc =
            crate::coding::build_design_matrix(&ccd_aug, &quad_terms, None, true, false).unwrap();
        assert_eq!(enc.x.cols, 7);
        assert_eq!(Svd::decompose(&enc.x).rank(DEFAULT_RANK_TOL), 7);

        // Also check with center_points: 0 still achieves rank == 7
        let ccd_aug0 = augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::AddAxialToCcd {
                    alpha: CcdAlpha::Rotatable,
                    center_points: 0,
                },
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();
        assert_eq!(ccd_aug0.rows.len(), 13);
        let enc0 =
            crate::coding::build_design_matrix(&ccd_aug0, &quad_terms, None, true, false).unwrap();
        assert_eq!(Svd::decompose(&enc0.x).rank(DEFAULT_RANK_TOL), 7);

        // AddCenterPoints (same block and new block)
        let ctr_same = augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::AddCenterPoints {
                    count: 3,
                    new_block: false,
                },
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();
        assert_eq!(ctr_same.rows.len(), 12);
        assert_eq!(ctr_same.num_blocks(), 1);
        assert!(ctr_same.rows[9..].iter().all(|r| r.block == 1 && r.point_type == PointType::Center));

        let ctr_new = augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::AddCenterPoints {
                    count: 2,
                    new_block: true,
                },
                randomize_new_runs: false,
                seed: None,
            },
        )
        .unwrap();
        assert_eq!(ctr_new.rows.len(), 11);
        assert_eq!(ctr_new.num_blocks(), 2);
        assert!(ctr_new.rows[9..].iter().all(|r| r.block == 2 && r.point_type == PointType::Center));

        // ReplicateRuns with an ignored row and randomized new runs
        let mut with_ignored = base.clone();
        with_ignored.rows[0].ignored = true;
        let rep = augment_design(
            &with_ignored,
            &AugmentConfig {
                mode: AugmentMode::ReplicateRuns {
                    copies: 2,
                    new_block: true,
                },
                randomize_new_runs: true,
                seed: Some(99),
            },
        )
        .unwrap();
        // 9 original + 2 * 8 active = 25 rows; blocks 1, 2, 3
        assert_eq!(rep.rows.len(), 25);
        for i in 0..9 {
            assert_eq!(rep.rows[i], with_ignored.rows[i]);
        }
        assert_eq!(rep.rows[9..17].iter().filter(|r| r.block == 2).count(), 8);
        assert_eq!(rep.rows[17..25].iter().filter(|r| r.block == 3).count(), 8);

        // Error paths
        assert!(augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::FoldOverSingle { factor_index: 5 },
                randomize_new_runs: false,
                seed: None,
            }
        )
        .is_err());
        assert!(augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::AddCenterPoints {
                    count: 0,
                    new_block: false,
                },
                randomize_new_runs: false,
                seed: None,
            }
        )
        .is_err());
        assert!(augment_design(
            &base,
            &AugmentConfig {
                mode: AugmentMode::ReplicateRuns {
                    copies: 0,
                    new_block: false,
                },
                randomize_new_runs: false,
                seed: None,
            }
        )
        .is_err());
    }
}

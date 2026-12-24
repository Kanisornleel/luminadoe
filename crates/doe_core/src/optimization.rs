use std::cell::Cell;

use crate::error::{DoeError, DoeResult};
use crate::math::optim;
use crate::prediction::FittedResponseModel;
use crate::types::{FactorDef, FactorType, FactorValue};

/// Derringer & Suich optimization goal type for a factor or response.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GoalKind {
    InRange,
    Maximize,
    Minimize,
    Target(f64),
    EqualTo(f64),
    None,
}

/// Optimization goal & constraints for a single factor.
#[derive(Debug, Clone, PartialEq)]
pub struct FactorGoal {
    pub factor_index: usize,
    pub goal: GoalKind,
    pub lower: f64,
    pub upper: f64,
    /// Lower-side Derringer-Suich weight `s` (default 1.0).
    pub weight_low: f64,
    /// Upper-side Derringer-Suich weight `t` (default 1.0).
    pub weight_high: f64,
    /// Relative importance in `1..=5` (default 3).
    pub importance: u8,
    /// Optional fixed level for categoric factors (`None` allows all levels).
    pub fixed_categoric: Option<String>,
}

impl FactorGoal {
    pub fn in_range(factor_index: usize, lower: f64, upper: f64) -> Self {
        Self {
            factor_index,
            goal: GoalKind::InRange,
            lower,
            upper,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
            fixed_categoric: None,
        }
    }

    pub fn maximize(factor_index: usize, lower: f64, upper: f64) -> Self {
        Self {
            goal: GoalKind::Maximize,
            ..Self::in_range(factor_index, lower, upper)
        }
    }

    pub fn minimize(factor_index: usize, lower: f64, upper: f64) -> Self {
        Self {
            goal: GoalKind::Minimize,
            ..Self::in_range(factor_index, lower, upper)
        }
    }

    pub fn target(factor_index: usize, target: f64, lower: f64, upper: f64) -> Self {
        Self {
            goal: GoalKind::Target(target),
            ..Self::in_range(factor_index, lower, upper)
        }
    }

    pub fn equal_to(factor_index: usize, value: f64) -> Self {
        Self {
            goal: GoalKind::EqualTo(value),
            ..Self::in_range(factor_index, value, value)
        }
    }

    pub fn categoric_any(factor_index: usize) -> Self {
        Self {
            factor_index,
            goal: GoalKind::InRange,
            lower: 0.0,
            upper: 0.0,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
            fixed_categoric: None,
        }
    }

    pub fn categoric_fixed(factor_index: usize, level: impl Into<String>) -> Self {
        Self {
            fixed_categoric: Some(level.into()),
            ..Self::categoric_any(factor_index)
        }
    }
}

/// Optimization goal & desirability parameters for a single response.
#[derive(Debug, Clone, PartialEq)]
pub struct ResponseGoal {
    pub response_index: usize,
    pub goal: GoalKind,
    pub lower: f64,
    pub upper: f64,
    /// Lower-side Derringer-Suich weight `s` (default 1.0).
    pub weight_low: f64,
    /// Upper-side Derringer-Suich weight `t` (default 1.0).
    pub weight_high: f64,
    /// Relative importance in `1..=5` (default 3).
    pub importance: u8,
}

impl ResponseGoal {
    pub fn maximize(response_index: usize, lower: f64, upper: f64) -> Self {
        Self {
            response_index,
            goal: GoalKind::Maximize,
            lower,
            upper,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
        }
    }

    pub fn minimize(response_index: usize, lower: f64, upper: f64) -> Self {
        Self {
            response_index,
            goal: GoalKind::Minimize,
            lower,
            upper,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
        }
    }

    pub fn target(response_index: usize, target: f64, lower: f64, upper: f64) -> Self {
        Self {
            response_index,
            goal: GoalKind::Target(target),
            lower,
            upper,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
        }
    }

    pub fn in_range(response_index: usize, lower: f64, upper: f64) -> Self {
        Self {
            response_index,
            goal: GoalKind::InRange,
            lower,
            upper,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
        }
    }

    pub fn none(response_index: usize) -> Self {
        Self {
            response_index,
            goal: GoalKind::None,
            lower: 0.0,
            upper: 0.0,
            weight_low: 1.0,
            weight_high: 1.0,
            importance: 3,
        }
    }
}

/// Configuration for multi-start Derringer-Suich Numerical Optimization.
#[derive(Debug, Clone, PartialEq)]
pub struct NumericalOptRequest {
    pub factor_goals: Vec<FactorGoal>,
    pub response_goals: Vec<ResponseGoal>,
    /// Number of Halton quasi-random starting points per categoric combination (default 40).
    pub num_starts: usize,
    /// Maximum number of distinct ranked solutions to return (default 20).
    pub max_solutions: usize,
    /// Maximum Nelder-Mead iterations per start (default 500).
    pub max_iter: usize,
    /// Nelder-Mead convergence tolerance in normalized `[0, 1]` coordinates (default 1e-8).
    pub tol: f64,
}

impl NumericalOptRequest {
    pub fn new(factor_goals: Vec<FactorGoal>, response_goals: Vec<ResponseGoal>) -> Self {
        Self {
            factor_goals,
            response_goals,
            num_starts: 40,
            max_solutions: 20,
            max_iter: 500,
            tol: 1e-8,
        }
    }
}

/// Desirability contribution of a single active factor or response goal.
#[derive(Debug, Clone, PartialEq)]
pub struct IndividualDesirability {
    pub name: String,
    pub is_factor: bool,
    pub index: usize,
    pub value: f64,
    pub desirability: f64,
    pub goal: GoalKind,
    pub importance: u8,
}

/// One ranked optimal solution returned by `run_numerical_optimization`.
#[derive(Debug, Clone, PartialEq)]
pub struct OptimizationSolution {
    pub rank: usize,
    pub factor_values: Vec<FactorValue>,
    /// Back-transformed predicted response values aligned with the `models` slice order.
    pub predicted_responses: Vec<f64>,
    pub individual_desirabilities: Vec<IndividualDesirability>,
    pub overall_desirability: f64,
    pub selected: bool,
}

/// Complete output of multi-response Derringer-Suich Numerical Optimization.
#[derive(Debug, Clone, PartialEq)]
pub struct NumericalOptResult {
    pub factor_names: Vec<String>,
    pub response_names: Vec<String>,
    pub solutions: Vec<OptimizationSolution>,
    pub num_evaluations: usize,
}

/// 2D grid of overall Desirability `D` for Contour and 3D Desirability Surface plots.
#[derive(Debug, Clone, PartialEq)]
pub struct DesirabilityGrid {
    pub factor_x_index: usize,
    pub factor_x_id: String,
    pub factor_x_name: String,
    pub factor_x_units: String,
    pub factor_y_index: usize,
    pub factor_y_id: String,
    pub factor_y_name: String,
    pub factor_y_units: String,
    pub x_values: Vec<f64>,
    pub y_values: Vec<f64>,
    /// Row-major grid `d_grid[iy][ix]` evaluated at `(x_values[ix], y_values[iy])`.
    pub d_grid: Vec<Vec<f64>>,
    pub d_min: f64,
    pub d_max: f64,
    pub best_x: f64,
    pub best_y: f64,
}

impl DesirabilityGrid {
    /// Convenience accessor for `(ix, iy)` -> `d_grid[iy][ix]`.
    #[inline]
    pub fn get(&self, ix: usize, iy: usize) -> f64 {
        self.d_grid[iy][ix]
    }
}

/// Lower and/or upper feasibility specification for one response in Graphical Overlay Optimization.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayCriterion {
    pub response_index: usize,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
}

/// Request for Design-Expert Graphical Optimization (Overlay / Sweet Spot plot).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayRequest {
    pub factor_x: usize,
    pub factor_y: usize,
    pub held_values: Vec<FactorValue>,
    pub res_x: usize,
    pub res_y: usize,
    pub criteria: Vec<OverlayCriterion>,
}

/// Output of Design-Expert Graphical Optimization (Overlay Sweet Spot grid).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayGridResult {
    pub factor_x_index: usize,
    pub factor_x_id: String,
    pub factor_x_name: String,
    pub factor_x_units: String,
    pub factor_y_index: usize,
    pub factor_y_id: String,
    pub factor_y_name: String,
    pub factor_y_units: String,
    pub response_indices: Vec<usize>,
    pub response_names: Vec<String>,
    pub response_units: Vec<String>,
    pub x_values: Vec<f64>,
    pub y_values: Vec<f64>,
    /// `feasible[iy][ix]` is `true` iff EVERY overlay criterion is satisfied at `(x_values[ix], y_values[iy])`.
    pub feasible: Vec<Vec<bool>>,
    /// `response_grids[m][iy][ix]` is the predicted value of `models[m]` at `(x_values[ix], y_values[iy])`.
    pub response_grids: Vec<Vec<Vec<f64>>>,
    /// Fraction of evaluated grid cells inside the feasible Sweet Spot (in `[0.0, 1.0]`).
    pub feasible_fraction: f64,
}

/// Exact Derringer & Suich (1980) individual desirability function `d_i(y)` in `[0.0, 1.0]`.
pub fn individual_desirability(
    y: f64,
    goal: GoalKind,
    lower: f64,
    upper: f64,
    weight_low: f64,
    weight_high: f64,
) -> f64 {
    if !y.is_finite() {
        return 0.0;
    }
    let s = weight_low.max(1e-6);
    let t = weight_high.max(1e-6);

    match goal {
        GoalKind::None => 1.0,
        GoalKind::Maximize => {
            if upper <= lower {
                if y >= upper { 1.0 } else { 0.0 }
            } else if y <= lower {
                0.0
            } else if y >= upper {
                1.0
            } else {
                ((y - lower) / (upper - lower)).powf(s).clamp(0.0, 1.0)
            }
        }
        GoalKind::Minimize => {
            if upper <= lower {
                if y <= lower { 1.0 } else { 0.0 }
            } else if y <= lower {
                1.0
            } else if y >= upper {
                0.0
            } else {
                ((upper - y) / (upper - lower)).powf(t).clamp(0.0, 1.0)
            }
        }
        GoalKind::Target(target) => {
            if y < lower || y > upper {
                0.0
            } else if (y - target).abs() <= 1e-15 * target.abs().max(1.0) {
                1.0
            } else if y < target {
                if target <= lower {
                    0.0
                } else {
                    ((y - lower) / (target - lower)).powf(s).clamp(0.0, 1.0)
                }
            } else if upper <= target {
                0.0
            } else {
                ((upper - y) / (upper - target)).powf(t).clamp(0.0, 1.0)
            }
        }
        GoalKind::InRange => {
            if y >= lower && y <= upper {
                1.0
            } else {
                0.0
            }
        }
        GoalKind::EqualTo(val) => {
            let tol = 1e-9 * (upper - lower).abs().max(val.abs()).max(1.0);
            if (y - val).abs() <= tol {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// Weighted geometric mean Overall Desirability:
/// `D = (prod_i d_i^{r_i})^(1 / sum_i r_i)`, strictly `0.0` if any active `d_i <= 0.0`.
pub fn overall_desirability(desirabilities_and_importances: &[(f64, u8)]) -> f64 {
    if desirabilities_and_importances.is_empty() {
        return 1.0;
    }
    let mut log_sum = 0.0;
    let mut weight_sum = 0.0;
    for &(d, imp) in desirabilities_and_importances {
        if !d.is_finite() || d <= 0.0 {
            return 0.0;
        }
        let r = imp.clamp(1, 5) as f64;
        log_sum += r * d.min(1.0).ln();
        weight_sum += r;
    }
    if weight_sum <= 0.0 {
        1.0
    } else {
        (log_sum / weight_sum).exp().clamp(0.0, 1.0)
    }
}

/// Smooth normalized constraint violation (>= 0) for guiding Nelder-Mead into the feasible region
/// whenever exact desirability is `0.0`.
fn goal_violation(y: f64, goal: GoalKind, lower: f64, upper: f64) -> f64 {
    if !y.is_finite() {
        return 1e6;
    }
    let span = (upper - lower).abs().max(lower.abs()).max(upper.abs()).max(1.0);
    match goal {
        GoalKind::None => 0.0,
        GoalKind::Maximize => {
            if y <= lower {
                (lower - y) / span + 1e-6
            } else {
                0.0
            }
        }
        GoalKind::Minimize => {
            if y >= upper {
                (y - upper) / span + 1e-6
            } else {
                0.0
            }
        }
        GoalKind::Target(_) | GoalKind::InRange => {
            if y < lower {
                (lower - y) / span + 1e-6
            } else if y > upper {
                (y - upper) / span + 1e-6
            } else {
                0.0
            }
        }
        GoalKind::EqualTo(val) => {
            let tol = 1e-9 * span;
            let diff = (y - val).abs();
            if diff > tol {
                diff / span + 1e-6
            } else {
                0.0
            }
        }
    }
}

/// Run multi-response, multi-start Derringer-Suich Numerical Optimization.
pub fn run_numerical_optimization(
    models: &[FittedResponseModel],
    request: &NumericalOptRequest,
) -> DoeResult<NumericalOptResult> {
    validate_models_compatible(models)?;
    let factors = &models[0].factors;
    let resolved_factor_goals = resolve_factor_goals(factors, &request.factor_goals)?;
    let resolved_response_goals = resolve_response_goals(models, &request.response_goals)?;

    let num_starts = if request.num_starts == 0 {
        40
    } else {
        request.num_starts
    };
    let max_solutions = if request.max_solutions == 0 {
        20
    } else {
        request.max_solutions
    };
    let max_iter = if request.max_iter == 0 {
        500
    } else {
        request.max_iter
    };
    let tol = if request.tol.is_finite() && request.tol > 0.0 {
        request.tol
    } else {
        1e-8
    };

    // Partition factors into:
    // - categoric factors with their allowed level sets
    // - fixed numeric factors (EqualTo or zero-span bounds)
    // - free numeric factors to optimize with Nelder-Mead in normalized [0, 1] space
    let mut cat_indices: Vec<usize> = Vec::new();
    let mut cat_level_lists: Vec<Vec<String>> = Vec::new();
    let mut fixed_numeric: Vec<(usize, f64)> = Vec::new();
    let mut free_numeric: Vec<(usize, f64, f64)> = Vec::new();

    for (fi, f) in factors.iter().enumerate() {
        let fg = &resolved_factor_goals[fi];
        match &f.kind {
            FactorType::Categoric { levels } => {
                cat_indices.push(fi);
                if let Some(fixed_lvl) = &fg.fixed_categoric {
                    cat_level_lists.push(vec![fixed_lvl.clone()]);
                } else {
                    cat_level_lists.push(levels.clone());
                }
            }
            FactorType::Numeric { low, high } => match fg.goal {
                GoalKind::EqualTo(v) => fixed_numeric.push((fi, v)),
                GoalKind::None => {
                    let (lb, ub) = if fg.lower.is_finite() && fg.upper.is_finite() && fg.lower < fg.upper {
                        (fg.lower, fg.upper)
                    } else {
                        (*low, *high)
                    };
                    if (ub - lb).abs() <= 1e-15 {
                        fixed_numeric.push((fi, lb));
                    } else {
                        free_numeric.push((fi, lb, ub));
                    }
                }
                _ => {
                    if (fg.upper - fg.lower).abs() <= 1e-15 {
                        fixed_numeric.push((fi, fg.lower));
                    } else {
                        free_numeric.push((fi, fg.lower, fg.upper));
                    }
                }
            },
        }
    }

    let cat_combos = cartesian_categoric_combinations(&cat_level_lists)?;
    let free_dim = free_numeric.len();
    let eval_count = Cell::new(0usize);

    // Pre-generate deterministic Halton starts in [0, 1]^free_dim
    let halton_starts = if free_dim > 0 {
        optim::halton_points(num_starts, free_dim)
    } else {
        Vec::new()
    };

    let lower_u = vec![0.0_f64; free_dim];
    let upper_u = vec![1.0_f64; free_dim];

    let mut raw_candidates: Vec<(Vec<FactorValue>, EvalOutcome)> = Vec::new();

    for combo in &cat_combos {
        // Build template factor vector with categoric + fixed numeric values populated
        let mut base_factors: Vec<FactorValue> = factors
            .iter()
            .map(|f| match &f.kind {
                FactorType::Numeric { low, high } => FactorValue::Numeric(0.5 * (low + high)),
                FactorType::Categoric { levels } => {
                    FactorValue::Categoric(levels.first().cloned().unwrap_or_default())
                }
            })
            .collect();
        for (&ci, lvl) in cat_indices.iter().zip(combo.iter()) {
            base_factors[ci] = FactorValue::Categoric(lvl.clone());
        }
        for &(fi, val) in &fixed_numeric {
            base_factors[fi] = FactorValue::Numeric(val);
        }

        if free_dim == 0 {
            let outcome = evaluate_point(
                models,
                &resolved_factor_goals,
                &resolved_response_goals,
                &base_factors,
            );
            eval_count.set(eval_count.get() + 1);
            raw_candidates.push((base_factors, outcome));
            continue;
        }

        // Gather starting points in normalized [0, 1]^free_dim:
        // 1. Halton sequence
        // 2. Center point [0.5; free_dim]
        // 3. Corners for small dimension (<= 3) to capture boundary optima cleanly
        // 4. Actual design points matching this categoric combination
        let mut starts: Vec<Vec<f64>> = Vec::with_capacity(
            halton_starts.len() + 1 + models[0].active_rows_summary.len() + 8,
        );
        starts.extend(halton_starts.iter().cloned());
        starts.push(vec![0.5; free_dim]);

        if free_dim <= 3 {
            let n_corners = 1usize << free_dim;
            for mask in 0..n_corners {
                let mut corner = Vec::with_capacity(free_dim);
                for d in 0..free_dim {
                    corner.push(if (mask >> d) & 1 == 0 { 0.0 } else { 1.0 });
                }
                starts.push(corner);
            }
        }

        for row in &models[0].active_rows_summary {
            let cat_matches = cat_indices.iter().zip(combo.iter()).all(|(&ci, lvl)| {
                row.factors.get(ci).and_then(|v| v.as_str()) == Some(lvl.as_str())
            });
            if !cat_matches {
                continue;
            }
            let mut u = Vec::with_capacity(free_dim);
            let mut valid = true;
            for &(fi, lb, ub) in &free_numeric {
                if let Some(v) = row.factors.get(fi).and_then(|fv| fv.as_f64()) {
                    u.push(((v - lb) / (ub - lb)).clamp(0.0, 1.0));
                } else {
                    valid = false;
                    break;
                }
            }
            if valid {
                starts.push(u);
            }
        }

        let objective = |u: &[f64]| -> f64 {
            let mut pt = base_factors.clone();
            for (d, &(fi, lb, ub)) in free_numeric.iter().enumerate() {
                pt[fi] = FactorValue::Numeric(lb + u[d].clamp(0.0, 1.0) * (ub - lb));
            }
            eval_count.set(eval_count.get() + 1);
            let out = evaluate_point(
                models,
                &resolved_factor_goals,
                &resolved_response_goals,
                &pt,
            );
            -out.smooth_score
        };

        for x0 in &starts {
            let (u_best, _) =
                optim::nelder_mead_bounded(&objective, x0, &lower_u, &upper_u, max_iter, tol);
            let mut pt = base_factors.clone();
            for (d, &(fi, lb, ub)) in free_numeric.iter().enumerate() {
                pt[fi] = FactorValue::Numeric(lb + u_best[d].clamp(0.0, 1.0) * (ub - lb));
            }
            let out = evaluate_point(
                models,
                &resolved_factor_goals,
                &resolved_response_goals,
                &pt,
            );
            raw_candidates.push((pt, out));
        }
    }

    // Sort candidates descending by (exact overall_desirability, smooth_score)
    raw_candidates.sort_by(|a, b| {
        b.1.overall_desirability
            .partial_cmp(&a.1.overall_desirability)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.1.smooth_score
                    .partial_cmp(&a.1.smooth_score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    // Deduplicate within coded Euclidean distance 1e-2 (with matching categoric levels)
    const DEDUP_CODED_DIST: f64 = 1e-2;
    let mut kept: Vec<(Vec<FactorValue>, EvalOutcome)> = Vec::new();
    for cand in raw_candidates {
        let is_dup = kept
            .iter()
            .any(|existing| solutions_are_close(factors, &existing.0, &cand.0, DEDUP_CODED_DIST));
        if !is_dup {
            kept.push(cand);
            if kept.len() >= max_solutions {
                break;
            }
        }
    }

    let solutions: Vec<OptimizationSolution> = kept
        .into_iter()
        .enumerate()
        .map(|(idx, (factor_values, out))| OptimizationSolution {
            rank: idx + 1,
            factor_values,
            predicted_responses: out.predicted_responses,
            individual_desirabilities: out.individual_desirabilities,
            overall_desirability: out.overall_desirability,
            selected: idx == 0,
        })
        .collect();

    Ok(NumericalOptResult {
        factor_names: factors.iter().map(|f| f.name.clone()).collect(),
        response_names: models.iter().map(|m| m.response_name.clone()).collect(),
        solutions,
        num_evaluations: eval_count.get(),
    })
}

/// Evaluate overall Desirability `D` on a `res_x x res_y` grid over two numeric factors
/// with remaining factors held at `held_values` (for Desirability Contour & 3D Surface plots).
pub fn desirability_surface_grid(
    models: &[FittedResponseModel],
    request: &NumericalOptRequest,
    factor_x: usize,
    factor_y: usize,
    held_values: &[FactorValue],
    res_x: usize,
    res_y: usize,
) -> DoeResult<DesirabilityGrid> {
    validate_models_compatible(models)?;
    let factors = &models[0].factors;
    let resolved_factor_goals = resolve_factor_goals(factors, &request.factor_goals)?;
    let resolved_response_goals = resolve_response_goals(models, &request.response_goals)?;

    let (fx, fy, def_low_x, def_high_x, def_low_y, def_high_y) =
        validate_two_numeric_factors(factors, factor_x, factor_y)?;
    validate_factor_vector(factors, held_values)?;

    let (low_x, high_x) = grid_range_with_goal(def_low_x, def_high_x, &resolved_factor_goals[factor_x]);
    let (low_y, high_y) = grid_range_with_goal(def_low_y, def_high_y, &resolved_factor_goals[factor_y]);

    let nx = res_x.max(2);
    let ny = res_y.max(2);
    let x_values: Vec<f64> = (0..nx)
        .map(|ix| low_x + (high_x - low_x) * (ix as f64) / ((nx - 1) as f64))
        .collect();
    let y_values: Vec<f64> = (0..ny)
        .map(|iy| low_y + (high_y - low_y) * (iy as f64) / ((ny - 1) as f64))
        .collect();

    let mut d_grid = Vec::with_capacity(ny);
    let mut d_min = f64::INFINITY;
    let mut d_max = f64::NEG_INFINITY;
    let mut best_x = x_values[0];
    let mut best_y = y_values[0];
    let mut pt = held_values.to_vec();

    for &yv in &y_values {
        pt[factor_y] = FactorValue::Numeric(yv);
        let mut row = Vec::with_capacity(nx);
        for &xv in &x_values {
            pt[factor_x] = FactorValue::Numeric(xv);
            let out = evaluate_point(
                models,
                &resolved_factor_goals,
                &resolved_response_goals,
                &pt,
            );
            let d = out.overall_desirability;
            if d < d_min {
                d_min = d;
            }
            if d > d_max {
                d_max = d;
                best_x = xv;
                best_y = yv;
            }
            row.push(d);
        }
        d_grid.push(row);
    }

    Ok(DesirabilityGrid {
        factor_x_index: factor_x,
        factor_x_id: fx.id.clone(),
        factor_x_name: fx.name.clone(),
        factor_x_units: fx.units.clone(),
        factor_y_index: factor_y,
        factor_y_id: fy.id.clone(),
        factor_y_name: fy.name.clone(),
        factor_y_units: fy.units.clone(),
        x_values,
        y_values,
        d_grid,
        d_min,
        d_max,
        best_x,
        best_y,
    })
}

/// Evaluate Graphical Optimization / Overlay Sweet Spot grid across multiple modeled responses.
pub fn compute_overlay_grid(
    models: &[FittedResponseModel],
    request: &OverlayRequest,
) -> DoeResult<OverlayGridResult> {
    validate_models_compatible(models)?;
    let factors = &models[0].factors;
    let (fx, fy, low_x, high_x, low_y, high_y) =
        validate_two_numeric_factors(factors, request.factor_x, request.factor_y)?;
    validate_factor_vector(factors, &request.held_values)?;

    // Validate overlay criteria and resolve each criterion's model index
    let mut resolved_criteria: Vec<(usize, Option<f64>, Option<f64>)> =
        Vec::with_capacity(request.criteria.len());
    for c in &request.criteria {
        if let (Some(lo), Some(hi)) = (c.lower, c.upper) {
            if !lo.is_finite() || !hi.is_finite() || lo > hi {
                return Err(DoeError::InvalidInput(format!(
                    "Invalid overlay bounds [{}, {}] for response index {}",
                    lo, hi, c.response_index
                )));
            }
        }
        if let Some(lo) = c.lower {
            if !lo.is_finite() {
                return Err(DoeError::InvalidInput(
                    "Overlay lower bound must be finite".into(),
                ));
            }
        }
        if let Some(hi) = c.upper {
            if !hi.is_finite() {
                return Err(DoeError::InvalidInput(
                    "Overlay upper bound must be finite".into(),
                ));
            }
        }
        let model_idx = models
            .iter()
            .position(|m| m.config.response_index == c.response_index)
            .ok_or_else(|| {
                DoeError::InvalidInput(format!(
                    "Overlay criterion references response index {} which has no fitted model",
                    c.response_index
                ))
            })?;
        resolved_criteria.push((model_idx, c.lower, c.upper));
    }

    let nx = request.res_x.max(2);
    let ny = request.res_y.max(2);
    let x_values: Vec<f64> = (0..nx)
        .map(|ix| low_x + (high_x - low_x) * (ix as f64) / ((nx - 1) as f64))
        .collect();
    let y_values: Vec<f64> = (0..ny)
        .map(|iy| low_y + (high_y - low_y) * (iy as f64) / ((ny - 1) as f64))
        .collect();

    let n_models = models.len();
    let mut response_grids: Vec<Vec<Vec<f64>>> = vec![vec![vec![0.0; nx]; ny]; n_models];
    let mut feasible: Vec<Vec<bool>> = vec![vec![true; nx]; ny];
    let mut feasible_count = 0usize;
    let mut pt = request.held_values.clone();

    for (iy, &yv) in y_values.iter().enumerate() {
        pt[request.factor_y] = FactorValue::Numeric(yv);
        for (ix, &xv) in x_values.iter().enumerate() {
            pt[request.factor_x] = FactorValue::Numeric(xv);
            for (mi, model) in models.iter().enumerate() {
                let pred = model.predict_raw(&pt).unwrap_or(f64::NAN);
                response_grids[mi][iy][ix] = pred;
            }
            let mut ok = true;
            for &(mi, lo_opt, hi_opt) in &resolved_criteria {
                let val = response_grids[mi][iy][ix];
                if !val.is_finite() {
                    ok = false;
                    break;
                }
                if let Some(lo) = lo_opt {
                    if val < lo {
                        ok = false;
                        break;
                    }
                }
                if let Some(hi) = hi_opt {
                    if val > hi {
                        ok = false;
                        break;
                    }
                }
            }
            feasible[iy][ix] = ok;
            if ok {
                feasible_count += 1;
            }
        }
    }

    let feasible_fraction = (feasible_count as f64) / ((nx * ny) as f64);

    Ok(OverlayGridResult {
        factor_x_index: request.factor_x,
        factor_x_id: fx.id.clone(),
        factor_x_name: fx.name.clone(),
        factor_x_units: fx.units.clone(),
        factor_y_index: request.factor_y,
        factor_y_id: fy.id.clone(),
        factor_y_name: fy.name.clone(),
        factor_y_units: fy.units.clone(),
        response_indices: models.iter().map(|m| m.config.response_index).collect(),
        response_names: models.iter().map(|m| m.response_name.clone()).collect(),
        response_units: models.iter().map(|m| m.response_units.clone()).collect(),
        x_values,
        y_values,
        feasible,
        response_grids,
        feasible_fraction,
    })
}

struct ResolvedResponseGoal {
    model_idx: usize,
    goal: ResponseGoal,
}

struct EvalOutcome {
    predicted_responses: Vec<f64>,
    individual_desirabilities: Vec<IndividualDesirability>,
    overall_desirability: f64,
    smooth_score: f64,
}

fn evaluate_point(
    models: &[FittedResponseModel],
    factor_goals: &[FactorGoal],
    response_goals: &[ResolvedResponseGoal],
    factor_values: &[FactorValue],
) -> EvalOutcome {
    let factors = &models[0].factors;
    let mut predicted_responses = Vec::with_capacity(models.len());
    for m in models {
        predicted_responses.push(m.predict_raw(factor_values).unwrap_or(f64::NAN));
    }

    let mut indiv = Vec::with_capacity(factor_goals.len() + response_goals.len());
    let mut geom_items: Vec<(f64, u8)> = Vec::new();
    let mut all_feasible = true;
    let mut total_violation = 0.0;

    // Evaluate factor goals
    for fg in factor_goals {
        if fg.goal == GoalKind::None {
            continue;
        }
        let f = &factors[fg.factor_index];
        match (&f.kind, &factor_values[fg.factor_index]) {
            (FactorType::Numeric { .. }, FactorValue::Numeric(val)) => {
                let d = individual_desirability(
                    *val,
                    fg.goal,
                    fg.lower,
                    fg.upper,
                    fg.weight_low,
                    fg.weight_high,
                );
                indiv.push(IndividualDesirability {
                    name: f.name.clone(),
                    is_factor: true,
                    index: fg.factor_index,
                    value: *val,
                    desirability: d,
                    goal: fg.goal,
                    importance: fg.importance.clamp(1, 5),
                });
                if d <= 0.0 || !d.is_finite() {
                    all_feasible = false;
                    let r = fg.importance.clamp(1, 5) as f64;
                    total_violation += r * goal_violation(*val, fg.goal, fg.lower, fg.upper);
                }
                if is_varying_goal(fg.goal) {
                    geom_items.push((d, fg.importance.clamp(1, 5)));
                }
            }
            (FactorType::Categoric { levels }, FactorValue::Categoric(lvl)) => {
                let valid_level = match &fg.fixed_categoric {
                    Some(req) => lvl == req,
                    None => levels.iter().any(|l| l == lvl),
                };
                let d = if valid_level { 1.0 } else { 0.0 };
                let level_idx = levels.iter().position(|l| l == lvl).unwrap_or(0) as f64;
                indiv.push(IndividualDesirability {
                    name: f.name.clone(),
                    is_factor: true,
                    index: fg.factor_index,
                    value: level_idx,
                    desirability: d,
                    goal: fg.goal,
                    importance: fg.importance.clamp(1, 5),
                });
                if d <= 0.0 {
                    all_feasible = false;
                    total_violation += fg.importance.clamp(1, 5) as f64;
                }
            }
            _ => {
                all_feasible = false;
                total_violation += 1e6;
            }
        }
    }

    // Evaluate response goals
    for rg in response_goals {
        if rg.goal.goal == GoalKind::None {
            continue;
        }
        let val = predicted_responses[rg.model_idx];
        let d = individual_desirability(
            val,
            rg.goal.goal,
            rg.goal.lower,
            rg.goal.upper,
            rg.goal.weight_low,
            rg.goal.weight_high,
        );
        indiv.push(IndividualDesirability {
            name: models[rg.model_idx].response_name.clone(),
            is_factor: false,
            index: rg.goal.response_index,
            value: val,
            desirability: d,
            goal: rg.goal.goal,
            importance: rg.goal.importance.clamp(1, 5),
        });
        if d <= 0.0 || !d.is_finite() {
            all_feasible = false;
            let r = rg.goal.importance.clamp(1, 5) as f64;
            total_violation += r * goal_violation(val, rg.goal.goal, rg.goal.lower, rg.goal.upper);
        }
        if is_varying_goal(rg.goal.goal) {
            geom_items.push((d, rg.goal.importance.clamp(1, 5)));
        }
    }

    // Overall desirability strictly 0 if any active constraint/goal has d_i == 0.
    // InRange and EqualTo act as multiplicative 0/1 constraints without diluting sum(r_i),
    // matching Stat-Ease Design-Expert and Montgomery RSM conventions.
    let d_overall = if !all_feasible {
        0.0
    } else if geom_items.is_empty() {
        1.0
    } else {
        overall_desirability(&geom_items)
    };

    let smooth_score = if d_overall > 0.0 {
        d_overall
    } else {
        -(total_violation.max(1e-9))
    };

    EvalOutcome {
        predicted_responses,
        individual_desirabilities: indiv,
        overall_desirability: d_overall,
        smooth_score,
    }
}

fn is_varying_goal(goal: GoalKind) -> bool {
    matches!(
        goal,
        GoalKind::Maximize | GoalKind::Minimize | GoalKind::Target(_)
    )
}

fn validate_models_compatible(models: &[FittedResponseModel]) -> DoeResult<()> {
    if models.is_empty() {
        return Err(DoeError::InsufficientData(
            "At least one fitted response model is required for optimization".into(),
        ));
    }
    let base_factors = &models[0].factors;
    if base_factors.is_empty() {
        return Err(DoeError::InvalidInput(
            "Models must define at least one factor".into(),
        ));
    }
    for (idx, m) in models.iter().enumerate().skip(1) {
        if m.factors != *base_factors {
            return Err(DoeError::InvalidInput(format!(
                "Model {} has factor definitions that do not match model 0",
                idx
            )));
        }
    }
    Ok(())
}

fn resolve_factor_goals(
    factors: &[FactorDef],
    provided: &[FactorGoal],
) -> DoeResult<Vec<FactorGoal>> {
    // Initialize defaults for every factor
    let mut resolved: Vec<FactorGoal> = factors
        .iter()
        .enumerate()
        .map(|(fi, f)| match &f.kind {
            FactorType::Numeric { low, high } => FactorGoal::in_range(fi, *low, *high),
            FactorType::Categoric { .. } => FactorGoal::categoric_any(fi),
        })
        .collect();

    for fg in provided {
        let f = factors.get(fg.factor_index).ok_or_else(|| {
            DoeError::InvalidInput(format!(
                "FactorGoal references out-of-range factor index {}",
                fg.factor_index
            ))
        })?;
        validate_goal_params(fg.goal, fg.lower, fg.upper, fg.weight_low, fg.weight_high, f.is_categoric())?;
        if let FactorType::Categoric { levels } = &f.kind {
            if let Some(fixed) = &fg.fixed_categoric {
                if !levels.iter().any(|l| l == fixed) {
                    return Err(DoeError::InvalidInput(format!(
                        "Unknown fixed level '{}' for categoric factor '{}'",
                        fixed, f.name
                    )));
                }
            }
        }
        resolved[fg.factor_index] = fg.clone();
    }

    Ok(resolved)
}

fn resolve_response_goals(
    models: &[FittedResponseModel],
    provided: &[ResponseGoal],
) -> DoeResult<Vec<ResolvedResponseGoal>> {
    let mut out = Vec::with_capacity(provided.len());
    for rg in provided {
        let model_idx = models
            .iter()
            .position(|m| m.config.response_index == rg.response_index)
            .ok_or_else(|| {
                DoeError::InvalidInput(format!(
                    "ResponseGoal references response index {} which has no fitted model",
                    rg.response_index
                ))
            })?;
        validate_goal_params(
            rg.goal,
            rg.lower,
            rg.upper,
            rg.weight_low,
            rg.weight_high,
            false,
        )?;
        out.push(ResolvedResponseGoal {
            model_idx,
            goal: rg.clone(),
        });
    }
    Ok(out)
}

fn validate_goal_params(
    goal: GoalKind,
    lower: f64,
    upper: f64,
    weight_low: f64,
    weight_high: f64,
    is_categoric: bool,
) -> DoeResult<()> {
    if !weight_low.is_finite() || weight_low <= 0.0 || !weight_high.is_finite() || weight_high <= 0.0
    {
        return Err(DoeError::InvalidInput(format!(
            "Desirability weights must be positive finite numbers (got {}, {})",
            weight_low, weight_high
        )));
    }
    if is_categoric {
        return Ok(());
    }
    match goal {
        GoalKind::None => Ok(()),
        GoalKind::EqualTo(v) => {
            if !v.is_finite() {
                return Err(DoeError::InvalidInput(
                    "EqualTo goal value must be finite".into(),
                ));
            }
            Ok(())
        }
        GoalKind::Target(t) => {
            if !lower.is_finite() || !upper.is_finite() || !t.is_finite() {
                return Err(DoeError::InvalidInput(
                    "Target goal bounds and target value must be finite".into(),
                ));
            }
            if lower > upper || t < lower || t > upper {
                return Err(DoeError::InvalidInput(format!(
                    "Target {} must satisfy lower ({}) <= target <= upper ({})",
                    t, lower, upper
                )));
            }
            Ok(())
        }
        GoalKind::InRange | GoalKind::Maximize | GoalKind::Minimize => {
            if !lower.is_finite() || !upper.is_finite() || lower > upper {
                return Err(DoeError::InvalidInput(format!(
                    "Goal bounds must be finite with lower <= upper (got [{}, {}])",
                    lower, upper
                )));
            }
            Ok(())
        }
    }
}

fn cartesian_categoric_combinations(level_lists: &[Vec<String>]) -> DoeResult<Vec<Vec<String>>> {
    const MAX_COMBOS: usize = 10_000;
    let mut combos: Vec<Vec<String>> = vec![Vec::new()];
    for levels in level_lists {
        if levels.is_empty() {
            return Err(DoeError::InvalidInput(
                "Categoric factor has no allowed levels".into(),
            ));
        }
        if combos.len().saturating_mul(levels.len()) > MAX_COMBOS {
            return Err(DoeError::InvalidInput(
                "Too many categoric factor level combinations (> 10,000); fix some categoric factors".into(),
            ));
        }
        let mut next = Vec::with_capacity(combos.len() * levels.len());
        for prefix in &combos {
            for lvl in levels {
                let mut row = prefix.clone();
                row.push(lvl.clone());
                next.push(row);
            }
        }
        combos = next;
    }
    Ok(combos)
}

fn solutions_are_close(
    factors: &[FactorDef],
    a: &[FactorValue],
    b: &[FactorValue],
    coded_tol: f64,
) -> bool {
    let mut sq_dist = 0.0;
    for (f, (va, vb)) in factors.iter().zip(a.iter().zip(b.iter())) {
        match (&f.kind, va, vb) {
            (FactorType::Categoric { .. }, FactorValue::Categoric(sa), FactorValue::Categoric(sb)) => {
                if sa != sb {
                    return false;
                }
            }
            (FactorType::Numeric { .. }, FactorValue::Numeric(xa), FactorValue::Numeric(xb)) => {
                let ca = f.encode_numeric(*xa).unwrap_or(0.0);
                let cb = f.encode_numeric(*xb).unwrap_or(0.0);
                let d = ca - cb;
                sq_dist += d * d;
            }
            _ => return false,
        }
    }
    sq_dist.sqrt() < coded_tol
}

fn validate_two_numeric_factors<'a>(
    factors: &'a [FactorDef],
    factor_x: usize,
    factor_y: usize,
) -> DoeResult<(&'a FactorDef, &'a FactorDef, f64, f64, f64, f64)> {
    if factor_x == factor_y {
        return Err(DoeError::InvalidInput(
            "factor_x and factor_y must be distinct".into(),
        ));
    }
    let fx = factors.get(factor_x).ok_or_else(|| {
        DoeError::InvalidInput(format!("factor_x index {} out of range", factor_x))
    })?;
    let fy = factors.get(factor_y).ok_or_else(|| {
        DoeError::InvalidInput(format!("factor_y index {} out of range", factor_y))
    })?;
    let (low_x, high_x) = match fx.kind {
        FactorType::Numeric { low, high } => (low, high),
        FactorType::Categoric { .. } => {
            return Err(DoeError::InvalidInput(format!(
                "Expected numeric factor_x, got categoric '{}'",
                fx.name
            )));
        }
    };
    let (low_y, high_y) = match fy.kind {
        FactorType::Numeric { low, high } => (low, high),
        FactorType::Categoric { .. } => {
            return Err(DoeError::InvalidInput(format!(
                "Expected numeric factor_y, got categoric '{}'",
                fy.name
            )));
        }
    };
    Ok((fx, fy, low_x, high_x, low_y, high_y))
}

fn validate_factor_vector(factors: &[FactorDef], values: &[FactorValue]) -> DoeResult<()> {
    if values.len() != factors.len() {
        return Err(DoeError::InvalidInput(format!(
            "Expected {} factor values, got {}",
            factors.len(),
            values.len()
        )));
    }
    for (f, fv) in factors.iter().zip(values.iter()) {
        let _ = crate::coding::encode_factor_value(f, fv)?;
    }
    Ok(())
}

fn grid_range_with_goal(def_low: f64, def_high: f64, fg: &FactorGoal) -> (f64, f64) {
    match fg.goal {
        GoalKind::EqualTo(_) | GoalKind::None => (def_low, def_high),
        _ => {
            if fg.lower.is_finite() && fg.upper.is_finite() && fg.lower < fg.upper {
                (def_low.min(fg.lower), def_high.max(fg.upper))
            } else {
                (def_low, def_high)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::generate_terms_for_order;
    use crate::types::{
        AnalysisConfig, DesignKind, DesignTable, ModelOrder, PointType, ResponseDef, RunRow,
        TransformSpec,
    };

    fn montgomery_ccd_models() -> Vec<FittedResponseModel> {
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
        let rows: Vec<RunRow> = raw_runs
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
        let table = DesignTable {
            name: "Montgomery CCD".into(),
            kind: DesignKind::CentralComposite,
            factors: vec![f_time, f_temp],
            responses,
            rows,
            notes: String::new(),
        };
        let terms_q = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let terms_l = generate_terms_for_order(&table.factors, ModelOrder::Linear);
        vec![
            FittedResponseModel::fit(&table, &AnalysisConfig::new(0, terms_q.clone())).unwrap(),
            FittedResponseModel::fit(&table, &AnalysisConfig::new(1, terms_q)).unwrap(),
            FittedResponseModel::fit(&table, &AnalysisConfig::new(2, terms_l)).unwrap(),
        ]
    }

    #[test]
    fn derringer_suich_exact_formulas() {
        // Maximize
        assert_eq!(individual_desirability(10.0, GoalKind::Maximize, 10.0, 20.0, 1.0, 1.0), 0.0);
        assert_eq!(individual_desirability(20.0, GoalKind::Maximize, 10.0, 20.0, 1.0, 1.0), 1.0);
        assert!((individual_desirability(15.0, GoalKind::Maximize, 10.0, 20.0, 1.0, 1.0) - 0.5).abs() < 1e-12);
        assert!((individual_desirability(15.0, GoalKind::Maximize, 10.0, 20.0, 2.0, 1.0) - 0.25).abs() < 1e-12);

        // Minimize
        assert_eq!(individual_desirability(10.0, GoalKind::Minimize, 10.0, 20.0, 1.0, 1.0), 1.0);
        assert_eq!(individual_desirability(20.0, GoalKind::Minimize, 10.0, 20.0, 1.0, 1.0), 0.0);
        assert!((individual_desirability(15.0, GoalKind::Minimize, 10.0, 20.0, 1.0, 2.0) - 0.25).abs() < 1e-12);

        // Target
        assert_eq!(individual_desirability(9.9, GoalKind::Target(15.0), 10.0, 20.0, 1.0, 1.0), 0.0);
        assert_eq!(individual_desirability(20.1, GoalKind::Target(15.0), 10.0, 20.0, 1.0, 1.0), 0.0);
        assert_eq!(individual_desirability(15.0, GoalKind::Target(15.0), 10.0, 20.0, 2.0, 3.0), 1.0);
        assert!((individual_desirability(12.5, GoalKind::Target(15.0), 10.0, 20.0, 2.0, 3.0) - 0.25).abs() < 1e-12);
        assert!((individual_desirability(17.5, GoalKind::Target(15.0), 10.0, 20.0, 2.0, 3.0) - 0.125).abs() < 1e-12);

        // InRange & None
        assert_eq!(individual_desirability(15.0, GoalKind::InRange, 10.0, 20.0, 1.0, 1.0), 1.0);
        assert_eq!(individual_desirability(25.0, GoalKind::InRange, 10.0, 20.0, 1.0, 1.0), 0.0);
        assert_eq!(individual_desirability(-999.0, GoalKind::None, 10.0, 20.0, 1.0, 1.0), 1.0);

        // Overall desirability weighted geometric mean
        let d = overall_desirability(&[(0.25, 1), (0.81, 3)]);
        let expected = (0.25_f64.powi(1) * 0.81_f64.powi(3)).powf(0.25);
        assert!((d - expected).abs() < 1e-12);
        assert_eq!(overall_desirability(&[(0.0, 3), (0.99, 5)]), 0.0);
    }

    #[test]
    fn multi_response_numerical_and_overlay_montgomery() {
        let models = montgomery_ccd_models();
        let req = NumericalOptRequest::new(
            vec![
                FactorGoal::in_range(0, 80.0, 90.0),
                FactorGoal::in_range(1, 170.0, 180.0),
            ],
            vec![
                ResponseGoal::maximize(0, 75.0, 80.0),
                ResponseGoal::target(1, 65.0, 62.0, 68.0),
                ResponseGoal::in_range(2, 3000.0, 3400.0),
            ],
        );

        let opt = run_numerical_optimization(&models, &req).unwrap();
        assert!(!opt.solutions.is_empty());
        assert!(opt.num_evaluations > 0);
        assert_eq!(opt.solutions[0].rank, 1);
        assert!(opt.solutions[0].selected);
        for s in opt.solutions.iter().skip(1) {
            assert!(!s.selected);
        }
        // Sorted descending
        for w in opt.solutions.windows(2) {
            assert!(w[0].overall_desirability >= w[1].overall_desirability - 1e-12);
        }
        // Best solution satisfies all goals with high desirability
        let best = &opt.solutions[0];
        assert!(best.overall_desirability > 0.85, "D = {}", best.overall_desirability);
        assert!(best.predicted_responses[0] > 78.5);
        assert!((best.predicted_responses[1] - 65.0).abs() < 1.0);
        assert!(best.predicted_responses[2] >= 3000.0 && best.predicted_responses[2] <= 3400.0);

        // Desirability 2D grid matches optimum
        let held = models[0].default_held_values();
        let dgrid = desirability_surface_grid(&models, &req, 0, 1, &held, 25, 25).unwrap();
        assert_eq!(dgrid.d_grid.len(), 25);
        assert_eq!(dgrid.d_grid[0].len(), 25);
        assert!((dgrid.get(3, 4) - dgrid.d_grid[4][3]).abs() < 1e-15);
        assert!(best.overall_desirability + 1e-4 >= dgrid.d_max);

        // Overlay Sweet Spot grid
        let overlay = compute_overlay_grid(
            &models,
            &OverlayRequest {
                factor_x: 0,
                factor_y: 1,
                held_values: held.clone(),
                res_x: 31,
                res_y: 31,
                criteria: vec![
                    OverlayCriterion { response_index: 0, lower: Some(78.5), upper: None },
                    OverlayCriterion { response_index: 1, lower: Some(62.0), upper: Some(68.0) },
                    OverlayCriterion { response_index: 2, lower: Some(3000.0), upper: Some(3400.0) },
                ],
            },
        )
        .unwrap();
        assert_eq!(overlay.feasible.len(), 31);
        assert_eq!(overlay.response_grids.len(), 3);
        assert!(overlay.feasible_fraction > 0.0 && overlay.feasible_fraction < 1.0);
        // Contradictory overlay criteria -> feasible_fraction == 0.0
        let impossible = compute_overlay_grid(
            &models,
            &OverlayRequest {
                factor_x: 0,
                factor_y: 1,
                held_values: held,
                res_x: 11,
                res_y: 11,
                criteria: vec![OverlayCriterion {
                    response_index: 0,
                    lower: Some(95.0),
                    upper: None,
                }],
            },
        )
        .unwrap();
        assert_eq!(impossible.feasible_fraction, 0.0);
    }

    #[test]
    fn smooth_penalty_finds_tiny_feasible_region_and_equal_to_constraint() {
        // Synthetic quadratic peak: y = 100 - 20*(a - 0.7)^2 - 20*(b + 0.6)^2
        // Peak at coded (0.7, -0.6) -> actual (7.0, -6.0), y = 100.
        // Require y >= 99.5 (tiny circle of radius ~0.158 inside [-1, 1]^2!)
        let factors = vec![
            FactorDef::numeric("A", "X1", "", -10.0, 10.0),
            FactorDef::numeric("B", "X2", "", -10.0, 10.0),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        for &a in &[-10.0_f64, 0.0, 10.0] {
            for &b in &[-10.0_f64, 0.0, 10.0] {
                let ca: f64 = a / 10.0;
                let cb: f64 = b / 10.0;
                let y = 100.0 - 20.0 * (ca - 0.7).powi(2) - 20.0 * (cb + 0.6).powi(2);
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Numeric(a), FactorValue::Numeric(b)],
                    responses: vec![Some(y)],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
        }
        let table = DesignTable {
            name: "Needle".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Score", "")],
            rows,
            notes: String::new(),
        };
        let model = FittedResponseModel::fit(
            &table,
            &AnalysisConfig::new(0, generate_terms_for_order(&table.factors, ModelOrder::Quadratic)),
        )
        .unwrap();

        let req = NumericalOptRequest::new(
            vec![
                FactorGoal::in_range(0, -10.0, 10.0),
                FactorGoal::in_range(1, -10.0, 10.0),
            ],
            vec![ResponseGoal::maximize(0, 99.5, 100.0)],
        );
        let opt = run_numerical_optimization(&[model.clone()], &req).unwrap();
        let best = &opt.solutions[0];
        assert!(best.overall_desirability > 0.99, "D = {}", best.overall_desirability);
        assert!((best.factor_values[0].as_f64().unwrap() - 7.0).abs() < 0.05);
        assert!((best.factor_values[1].as_f64().unwrap() - (-6.0)).abs() < 0.05);

        // Now fix Factor A EqualTo(0.0): optimal B should still be -6.0 where y = 100 - 20*0.49 = 90.2
        let req_fixed = NumericalOptRequest::new(
            vec![
                FactorGoal::equal_to(0, 0.0),
                FactorGoal::in_range(1, -10.0, 10.0),
            ],
            vec![ResponseGoal::maximize(0, 80.0, 95.0)],
        );
        let opt_fixed = run_numerical_optimization(&[model], &req_fixed).unwrap();
        let best_fixed = &opt_fixed.solutions[0];
        assert!((best_fixed.factor_values[0].as_f64().unwrap() - 0.0).abs() < 1e-12);
        assert!((best_fixed.factor_values[1].as_f64().unwrap() - (-6.0)).abs() < 0.05);
        assert!((best_fixed.predicted_responses[0] - 90.2).abs() < 0.05);
    }

    #[test]
    fn categoric_enumeration_fixed_level_and_transformed_response() {
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::categoric("B", "Catalyst", "", vec!["C1".into(), "C2".into(), "C3".into()]),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        for &a in &[100.0, 150.0, 200.0] {
            for (ci, cat) in ["C1", "C2", "C3"].iter().enumerate() {
                let ca = (a - 150.0) / 50.0;
                let bonus = match ci { 0 => 0.0, 1 => 0.25, _ => 0.6 };
                let ln_y = 3.0 + 0.4 * ca - 0.3 * ca * ca + bonus;
                rows.push(RunRow {
                    std_order: ord,
                    run_order: ord,
                    block: 1,
                    point_type: PointType::Factorial,
                    factors: vec![FactorValue::Numeric(a), FactorValue::Categoric((*cat).into())],
                    responses: vec![Some(ln_y.exp())],
                    ignored: false,
                    note: String::new(),
                });
                ord += 1;
            }
        }
        let table = DesignTable {
            name: "Mixed Transform".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Rate", "mol/s")],
            rows,
            notes: String::new(),
        };
        let mut cfg =
            AnalysisConfig::new(0, generate_terms_for_order(&table.factors, ModelOrder::Quadratic));
        cfg.transform = TransformSpec::NaturalLog { k: 0.0 };
        let model = FittedResponseModel::fit(&table, &cfg).unwrap();

        // Free categoric: C3 must win at coded ca = 0.4 / 0.6 = 2/3 -> Temp = 183.333
        let req_free = NumericalOptRequest::new(
            vec![
                FactorGoal::in_range(0, 100.0, 200.0),
                FactorGoal::categoric_any(1),
            ],
            vec![ResponseGoal::maximize(0, 10.0, 60.0)],
        );
        let opt_free = run_numerical_optimization(&[model.clone()], &req_free).unwrap();
        assert_eq!(opt_free.solutions[0].factor_values[1].as_str(), Some("C3"));
        assert!((opt_free.solutions[0].factor_values[0].as_f64().unwrap() - 183.3333).abs() < 0.2);

        // Fixed categoric to C1: all solutions must use C1
        let req_c1 = NumericalOptRequest::new(
            vec![
                FactorGoal::in_range(0, 100.0, 200.0),
                FactorGoal::categoric_fixed(1, "C1"),
            ],
            vec![ResponseGoal::maximize(0, 10.0, 60.0)],
        );
        let opt_c1 = run_numerical_optimization(&[model.clone()], &req_c1).unwrap();
        assert!(!opt_c1.solutions.is_empty());
        for s in &opt_c1.solutions {
            assert_eq!(s.factor_values[1].as_str(), Some("C1"));
        }

        // Validation errors
        assert!(run_numerical_optimization(&[], &req_free).is_err());
        let bad_target = NumericalOptRequest::new(
            vec![],
            vec![ResponseGoal::target(0, 100.0, 10.0, 50.0)],
        );
        assert!(run_numerical_optimization(&[model.clone()], &bad_target).is_err());
        let bad_cat = NumericalOptRequest::new(
            vec![FactorGoal::categoric_fixed(1, "NoSuchLevel")],
            vec![ResponseGoal::maximize(0, 10.0, 60.0)],
        );
        assert!(run_numerical_optimization(&[model], &bad_cat).is_err());
    }
}

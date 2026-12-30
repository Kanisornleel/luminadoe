use std::collections::BTreeMap;

use crate::error::{DoeError, DoeResult};
use crate::math::optim;
use crate::prediction::FittedResponseModel;
use crate::types::{FactorDef, FactorType, FactorValue, TransformSpec};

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
#[inline]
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
                let frac = (y - lower) / (upper - lower);
                let val = if s == 1.0 { frac } else { frac.powf(s) };
                val.clamp(0.0, 1.0)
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
                let frac = (upper - y) / (upper - lower);
                let val = if t == 1.0 { frac } else { frac.powf(t) };
                val.clamp(0.0, 1.0)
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
                    let frac = (y - lower) / (target - lower);
                    let val = if s == 1.0 { frac } else { frac.powf(s) };
                    val.clamp(0.0, 1.0)
                }
            } else if upper <= target {
                0.0
            } else {
                let frac = (upper - y) / (upper - target);
                let val = if t == 1.0 { frac } else { frac.powf(t) };
                val.clamp(0.0, 1.0)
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
#[inline]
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
    let mut total_evals = 0usize;

    // Pre-generate deterministic Halton starts in [0, 1]^free_dim
    let halton_starts = if free_dim > 0 {
        optim::halton_points(num_starts, free_dim)
    } else {
        Vec::new()
    };

    let lower_u = vec![0.0_f64; free_dim];
    let upper_u = vec![1.0_f64; free_dim];

    // Compile zero-allocation model evaluators & goal descriptors once before all combos/starts
    let fast_evaluators: Vec<FastModelEvaluator> = if free_dim > 0 {
        models.iter().map(FastModelEvaluator::compile).collect()
    } else {
        Vec::new()
    };
    let fast_factor_goals = compile_fast_factor_goals(factors, &resolved_factor_goals);
    let (fast_response_goals, active_model_indices) =
        compile_fast_response_goals(&resolved_response_goals);

    // Precompute free-factor affine maps (fi, lb, span, mid, inv_half) and fixed numeric base buffers
    let mut free_specs: Vec<(usize, f64, f64, f64, f64)> = Vec::with_capacity(free_dim);
    let mut base_actual = vec![0.0_f64; factors.len()];
    let mut base_coded = vec![0.0_f64; factors.len()];
    let mut fixed_all_finite = true;
    if free_dim > 0 {
        let factor_meta = &fast_evaluators[0].factor_meta;
        for (fi, f) in factors.iter().enumerate() {
            if let FactorType::Numeric { low, high } = f.kind {
                let mid = 0.5 * (low + high);
                base_actual[fi] = mid;
                base_coded[fi] = 0.0;
            }
        }
        for &(fi, val) in &fixed_numeric {
            base_actual[fi] = val;
            if val.is_finite() {
                if let FastFactorMeta::Numeric { mid, inv_half } = factor_meta[fi] {
                    base_coded[fi] = (val - mid) * inv_half;
                }
            } else {
                base_coded[fi] = f64::NAN;
                fixed_all_finite = false;
            }
        }
        for &(fi, lb, ub) in &free_numeric {
            let (mid, inv_half) = match factor_meta[fi] {
                FastFactorMeta::Numeric { mid, inv_half } => (mid, inv_half),
                FastFactorMeta::Categoric { .. } => (0.0, 0.0),
            };
            free_specs.push((fi, lb, ub - lb, mid, inv_half));
        }
    }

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
            total_evals += 1;
            raw_candidates.push((base_factors, outcome));
            continue;
        }

        // Map this combo's categoric levels to integer indices once and bake all response models
        let mut cat_levels = vec![0usize; factors.len()];
        for (&ci, lvl) in cat_indices.iter().zip(combo.iter()) {
            if let FactorType::Categoric { levels } = &factors[ci].kind {
                cat_levels[ci] = levels.iter().position(|l| l == lvl).unwrap_or(usize::MAX);
            }
        }
        let baked_models: Vec<BakedNumericModel> = fast_evaluators
            .iter()
            .map(|ev| ev.bake_categoric(&cat_levels))
            .collect();
        let (cat_all_feasible, cat_violation) =
            precompute_categoric_goal_status(factors, &resolved_factor_goals, &cat_levels);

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

        let ctx = FastOptContext {
            baked_models: &baked_models,
            active_model_indices: &active_model_indices,
            factor_goals: &fast_factor_goals,
            response_goals: &fast_response_goals,
            free_specs: &free_specs,
            base_actual: &base_actual,
            base_coded: &base_coded,
            fixed_all_finite,
            cat_all_feasible,
            cat_violation,
        };

        let n_starts = starts.len();
        let n_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(n_starts);

        let mut best_us: Vec<Vec<f64>> = vec![Vec::new(); n_starts];

        if n_threads > 1 && n_starts >= 8 {
            let ctx_ref = &ctx;
            let starts_ref = &starts;
            let lower_ref = &lower_u;
            let upper_ref = &upper_u;
            let n_factors = factors.len();
            let n_models = models.len();

            let thread_outputs: Vec<(Vec<(usize, Vec<f64>)>, usize)> = std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(n_threads);
                for tid in 0..n_threads {
                    handles.push(s.spawn(move || {
                        let mut eval_scratch = FastEvalScratch::from_base(
                            ctx_ref.base_actual,
                            ctx_ref.base_coded,
                            n_factors,
                            n_models,
                        );
                        let mut nm_scratch = NelderMeadScratch::new(free_dim);
                        let mut local_evals = 0usize;
                        let mut local_out =
                            Vec::with_capacity(n_starts.div_ceil(n_threads));

                        for start_idx in (tid..n_starts).step_by(n_threads) {
                            let mut objective = |u: &[f64]| -> f64 {
                                local_evals += 1;
                                -ctx_ref.evaluate_u(u, &mut eval_scratch).1
                            };
                            let (u_best, _) = nelder_mead_bounded_fast(
                                &mut objective,
                                &starts_ref[start_idx],
                                lower_ref,
                                upper_ref,
                                max_iter,
                                tol,
                                &mut nm_scratch,
                            );
                            local_out.push((start_idx, u_best));
                        }
                        (local_out, local_evals)
                    }));
                }
                handles
                    .into_iter()
                    .map(|h| h.join().expect("optimization worker thread panicked"))
                    .collect()
            });

            for (local_out, local_evals) in thread_outputs {
                total_evals += local_evals;
                for (start_idx, u_best) in local_out {
                    best_us[start_idx] = u_best;
                }
            }
        } else {
            let mut eval_scratch = FastEvalScratch::from_base(
                ctx.base_actual,
                ctx.base_coded,
                factors.len(),
                models.len(),
            );
            let mut nm_scratch = NelderMeadScratch::new(free_dim);
            for (start_idx, x0) in starts.iter().enumerate() {
                let mut objective = |u: &[f64]| -> f64 {
                    total_evals += 1;
                    -ctx.evaluate_u(u, &mut eval_scratch).1
                };
                let (u_best, _) = nelder_mead_bounded_fast(
                    &mut objective,
                    x0,
                    &lower_u,
                    &upper_u,
                    max_iter,
                    tol,
                    &mut nm_scratch,
                );
                best_us[start_idx] = u_best;
            }
        }

        // Re-assemble converged points in deterministic start order and run full evaluate_point once per start
        for u_best in best_us {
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
        num_evaluations: total_evals,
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

    // Compile and bake categoric levels once for zero-allocation inner grid evaluation
    let fast_evaluators: Vec<FastModelEvaluator> =
        models.iter().map(FastModelEvaluator::compile).collect();
    let factor_meta = &fast_evaluators[0].factor_meta;
    let (mut actual_buf, mut coded_buf, cat_levels) =
        extract_held_buffers(factors, factor_meta, held_values);
    let baked_models: Vec<BakedNumericModel> = fast_evaluators
        .iter()
        .map(|ev| ev.bake_categoric(&cat_levels))
        .collect();
    let fast_factor_goals = compile_fast_factor_goals(factors, &resolved_factor_goals);
    let (fast_response_goals, active_model_indices) =
        compile_fast_response_goals(&resolved_response_goals);
    let (cat_all_feasible, cat_violation) =
        precompute_categoric_goal_status(factors, &resolved_factor_goals, &cat_levels);

    let (mid_x, inv_half_x) = match factor_meta[factor_x] {
        FastFactorMeta::Numeric { mid, inv_half } => (mid, inv_half),
        FastFactorMeta::Categoric { .. } => (0.0, 0.0),
    };
    let (mid_y, inv_half_y) = match factor_meta[factor_y] {
        FastFactorMeta::Numeric { mid, inv_half } => (mid, inv_half),
        FastFactorMeta::Categoric { .. } => (0.0, 0.0),
    };
    let x_coded: Vec<f64> = x_values.iter().map(|&xv| (xv - mid_x) * inv_half_x).collect();
    let y_coded: Vec<f64> = y_values.iter().map(|&yv| (yv - mid_y) * inv_half_y).collect();
    let mut pred_buf = vec![0.0_f64; models.len()];

    let mut d_grid = Vec::with_capacity(ny);
    let mut d_min = f64::INFINITY;
    let mut d_max = f64::NEG_INFINITY;
    let mut best_x = x_values[0];
    let mut best_y = y_values[0];

    for (iy, &yv) in y_values.iter().enumerate() {
        actual_buf[factor_y] = yv;
        coded_buf[factor_y] = y_coded[iy];
        let mut row = Vec::with_capacity(nx);
        for (ix, &xv) in x_values.iter().enumerate() {
            actual_buf[factor_x] = xv;
            coded_buf[factor_x] = x_coded[ix];
            let (d, _) = evaluate_score_fast(
                &baked_models,
                &active_model_indices,
                &fast_factor_goals,
                &fast_response_goals,
                cat_all_feasible,
                cat_violation,
                &actual_buf,
                &coded_buf,
                true,
                &mut pred_buf,
            );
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

    // Compile and bake categoric levels once for zero-allocation inner overlay grid evaluation
    let fast_evaluators: Vec<FastModelEvaluator> =
        models.iter().map(FastModelEvaluator::compile).collect();
    let factor_meta = &fast_evaluators[0].factor_meta;
    let (_actual_buf, mut coded_buf, cat_levels) =
        extract_held_buffers(factors, factor_meta, &request.held_values);
    let baked_models: Vec<BakedNumericModel> = fast_evaluators
        .iter()
        .map(|ev| ev.bake_categoric(&cat_levels))
        .collect();

    let (mid_x, inv_half_x) = match factor_meta[request.factor_x] {
        FastFactorMeta::Numeric { mid, inv_half } => (mid, inv_half),
        FastFactorMeta::Categoric { .. } => (0.0, 0.0),
    };
    let (mid_y, inv_half_y) = match factor_meta[request.factor_y] {
        FastFactorMeta::Numeric { mid, inv_half } => (mid, inv_half),
        FastFactorMeta::Categoric { .. } => (0.0, 0.0),
    };
    let x_coded: Vec<f64> = x_values.iter().map(|&xv| (xv - mid_x) * inv_half_x).collect();
    let y_coded: Vec<f64> = y_values.iter().map(|&yv| (yv - mid_y) * inv_half_y).collect();

    let n_models = models.len();
    let mut response_grids: Vec<Vec<Vec<f64>>> = vec![vec![vec![0.0; nx]; ny]; n_models];
    let mut feasible: Vec<Vec<bool>> = vec![vec![true; nx]; ny];
    let mut feasible_count = 0usize;

    for (iy, &yc) in y_coded.iter().enumerate() {
        coded_buf[request.factor_y] = yc;
        for (ix, &xc) in x_coded.iter().enumerate() {
            coded_buf[request.factor_x] = xc;
            for (mi, baked) in baked_models.iter().enumerate() {
                response_grids[mi][iy][ix] = baked.eval_coded(&coded_buf);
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

#[derive(Debug, Clone, Copy)]
enum FastFactorMeta {
    Numeric { mid: f64, inv_half: f64 },
    Categoric { num_levels: usize },
}

/// Compiled `ModelTerm` storing numeric factor exponents and flattened categoric contrast weights.
#[derive(Debug, Clone)]
struct CompiledTerm {
    /// Sorted `(factor_index, exponent)` pairs for numeric factors in this term.
    numeric_powers: Vec<(usize, u8)>,
    /// Number of categoric factors participating in this term (`0` for pure numeric terms).
    n_cat: usize,
    /// Flattened `(cat_factor_idx, contrast_idx)` entries: column `c` occupies
    /// `[c * n_cat .. (c + 1) * n_cat]`, matching `coding::expand_term_row` Cartesian order.
    cat_contrasts: Vec<(usize, usize)>,
    /// OLS `beta` weight for each expanded column of this term.
    betas: Vec<f64>,
}

impl CompiledTerm {
    #[inline]
    fn eval_cat_weight(&self, factor_meta: &[FastFactorMeta], cat_levels: &[usize]) -> f64 {
        if self.n_cat == 0 {
            return self.betas.first().copied().unwrap_or(0.0);
        }
        if self.n_cat == 1 {
            let (cf, _) = self.cat_contrasts[0];
            let k = match factor_meta[cf] {
                FastFactorMeta::Categoric { num_levels } => num_levels,
                FastFactorMeta::Numeric { .. } => return f64::NAN,
            };
            let lvl = cat_levels[cf];
            if k < 2 || lvl >= k {
                return f64::NAN;
            }
            if lvl < k - 1 {
                return self.betas.get(lvl).copied().unwrap_or(0.0);
            } else {
                let mut sum = 0.0;
                for &b in &self.betas {
                    sum += b;
                }
                return -sum;
            }
        }
        let n_cat = self.n_cat;
        let mut sum = 0.0;
        for (col_idx, &beta) in self.betas.iter().enumerate() {
            let base = col_idx * n_cat;
            let mut prod = 1.0_f64;
            for &(cf, ci) in &self.cat_contrasts[base..base + n_cat] {
                let k = match factor_meta[cf] {
                    FastFactorMeta::Categoric { num_levels } => num_levels,
                    FastFactorMeta::Numeric { .. } => return f64::NAN,
                };
                let lvl = cat_levels[cf];
                if k < 2 || lvl >= k {
                    return f64::NAN;
                }
                if lvl < k - 1 {
                    if lvl != ci {
                        prod = 0.0;
                        break;
                    }
                } else {
                    prod = -prod;
                }
            }
            if prod != 0.0 {
                sum += beta * prod;
            }
        }
        sum
    }
}

/// Zero-allocation compiled evaluator for a `FittedResponseModel`.
///
/// Precomputes numeric `(mid, inv_half_range)`, categoric level counts, and exact term column
/// `beta` weights once per model (skipping block & curvature columns which are 0 at prediction).
#[derive(Debug, Clone)]
struct FastModelEvaluator {
    factor_meta: Vec<FastFactorMeta>,
    intercept: f64,
    terms: Vec<CompiledTerm>,
    transform: TransformSpec,
    has_invalid_factor: bool,
}

impl FastModelEvaluator {
    fn compile(model: &FittedResponseModel) -> Self {
        let mut has_invalid_factor = false;
        let mut factor_meta = Vec::with_capacity(model.factors.len());
        for f in &model.factors {
            match &f.kind {
                FactorType::Numeric { low, high } => {
                    let mid = 0.5 * (high + low);
                    let half = 0.5 * (high - low);
                    let inv_half = if half.abs() < 1e-15 { 0.0 } else { 1.0 / half };
                    factor_meta.push(FastFactorMeta::Numeric { mid, inv_half });
                }
                FactorType::Categoric { levels } => {
                    if levels.len() < 2 {
                        has_invalid_factor = true;
                    }
                    factor_meta.push(FastFactorMeta::Categoric {
                        num_levels: levels.len(),
                    });
                }
            }
        }

        let intercept = model.ols.beta.first().copied().unwrap_or(0.0);
        // Column 0 = Intercept, columns 1..1+num_block_cols = Block effects (0 at prediction)
        let mut col_idx = 1 + model.num_block_cols;
        let mut terms = Vec::with_capacity(model.config.terms.len());

        for term in &model.config.terms {
            let mut numeric_powers: Vec<(usize, u8)> = Vec::new();
            let mut cat_factors: Vec<usize> = Vec::new();

            for &(fidx, exp) in &term.powers {
                if exp == 0 {
                    continue;
                }
                match factor_meta.get(fidx) {
                    Some(FastFactorMeta::Numeric { .. }) => {
                        if let Some(entry) = numeric_powers.iter_mut().find(|(i, _)| *i == fidx) {
                            entry.1 = entry.1.saturating_add(exp);
                        } else {
                            numeric_powers.push((fidx, exp));
                        }
                    }
                    Some(FastFactorMeta::Categoric { .. }) => {
                        cat_factors.push(fidx);
                    }
                    None => {
                        has_invalid_factor = true;
                    }
                }
            }
            numeric_powers.sort_by_key(|&(i, _)| i);

            let n_cat = cat_factors.len();
            if n_cat == 0 {
                let beta = model.ols.beta.get(col_idx).copied().unwrap_or(0.0);
                col_idx += 1;
                terms.push(CompiledTerm {
                    numeric_powers,
                    n_cat: 0,
                    cat_contrasts: Vec::new(),
                    betas: vec![beta],
                });
            } else {
                let mut combos: Vec<Vec<(usize, usize)>> = vec![Vec::with_capacity(n_cat)];
                for &cf in &cat_factors {
                    let m = match factor_meta[cf] {
                        FastFactorMeta::Categoric { num_levels } => num_levels.saturating_sub(1),
                        FastFactorMeta::Numeric { .. } => 0,
                    };
                    let mut next = Vec::with_capacity(combos.len() * m);
                    for prev in &combos {
                        for ci in 0..m {
                            let mut row = prev.clone();
                            row.push((cf, ci));
                            next.push(row);
                        }
                    }
                    combos = next;
                }
                let num_cols = combos.len();
                let mut cat_contrasts = Vec::with_capacity(num_cols * n_cat);
                let mut betas = Vec::with_capacity(num_cols);
                for combo in combos {
                    cat_contrasts.extend_from_slice(&combo);
                    betas.push(model.ols.beta.get(col_idx).copied().unwrap_or(0.0));
                    col_idx += 1;
                }
                terms.push(CompiledTerm {
                    numeric_powers,
                    n_cat,
                    cat_contrasts,
                    betas,
                });
            }
        }

        Self {
            factor_meta,
            intercept,
            terms,
            transform: model.config.transform,
            has_invalid_factor,
        }
    }

    /// Pre-bake a fixed categoric level combination into flat contiguous numeric monomial arrays
    /// for maximum throughput inside Nelder-Mead and 2D grid loops.
    fn bake_categoric(&self, cat_levels: &[usize]) -> BakedNumericModel {
        let mut always_nan = self.has_invalid_factor;
        if !always_nan {
            for (fi, meta) in self.factor_meta.iter().enumerate() {
                if let FastFactorMeta::Categoric { num_levels } = *meta {
                    if num_levels < 2
                        || cat_levels.get(fi).copied().unwrap_or(usize::MAX) >= num_levels
                    {
                        always_nan = true;
                        break;
                    }
                }
            }
        }
        if always_nan {
            return BakedNumericModel {
                always_nan: true,
                intercept: f64::NAN,
                linear: Vec::new(),
                quadratic: Vec::new(),
                two_fi: Vec::new(),
                higher_terms: Vec::new(),
                higher_powers: Vec::new(),
                transform: self.transform,
            };
        }

        let mut intercept = self.intercept;
        let mut monomials: BTreeMap<Vec<(usize, u8)>, f64> = BTreeMap::new();
        for term in &self.terms {
            let w = term.eval_cat_weight(&self.factor_meta, cat_levels);
            if w == 0.0 {
                continue;
            }
            if term.numeric_powers.is_empty() {
                intercept += w;
            } else {
                *monomials.entry(term.numeric_powers.clone()).or_insert(0.0) += w;
            }
        }

        let mut linear = Vec::new();
        let mut quadratic = Vec::new();
        let mut two_fi = Vec::new();
        let mut higher_terms = Vec::new();
        let mut higher_powers = Vec::new();

        for (powers, coeff) in monomials {
            if coeff == 0.0 {
                continue;
            }
            match powers.as_slice() {
                [(i, 1)] => linear.push((*i, coeff)),
                [(i, 2)] => quadratic.push((*i, coeff)),
                [(i, 1), (j, 1)] => two_fi.push((*i, *j, coeff)),
                other => {
                    let start = higher_powers.len();
                    higher_powers.extend_from_slice(other);
                    higher_terms.push((coeff, start, other.len()));
                }
            }
        }

        BakedNumericModel {
            always_nan: false,
            intercept,
            linear,
            quadratic,
            two_fi,
            higher_terms,
            higher_powers,
            transform: self.transform,
        }
    }

    /// Direct zero-allocation evaluation from coded numeric values and categoric level indices.
    #[cfg(test)]
    fn eval_coded(&self, coded_numeric: &[f64], cat_levels: &[usize]) -> f64 {
        if self.has_invalid_factor {
            return f64::NAN;
        }
        for (fi, meta) in self.factor_meta.iter().enumerate() {
            if let FastFactorMeta::Categoric { num_levels } = *meta {
                if num_levels < 2
                    || cat_levels.get(fi).copied().unwrap_or(usize::MAX) >= num_levels
                {
                    return f64::NAN;
                }
            }
        }
        let mut yt = self.intercept;
        for term in &self.terms {
            let w = term.eval_cat_weight(&self.factor_meta, cat_levels);
            if w == 0.0 {
                continue;
            }
            let mut prod = w;
            for &(fi, exp) in &term.numeric_powers {
                let x = coded_numeric[fi];
                prod *= match exp {
                    1 => x,
                    2 => x * x,
                    3 => x * x * x,
                    _ => x.powi(exp as i32),
                };
            }
            yt += prod;
        }
        fast_invert_transform(yt, self.transform)
    }

    /// Direct zero-allocation evaluation from actual numeric values and categoric level indices.
    #[cfg(test)]
    fn eval_actual(
        &self,
        actual_numeric: &[f64],
        cat_levels: &[usize],
        coded_scratch: &mut [f64],
    ) -> f64 {
        for (fi, meta) in self.factor_meta.iter().enumerate() {
            if let FastFactorMeta::Numeric { mid, inv_half } = *meta {
                let v = actual_numeric[fi];
                if !v.is_finite() {
                    return f64::NAN;
                }
                coded_scratch[fi] = (v - mid) * inv_half;
            }
        }
        self.eval_coded(coded_scratch, cat_levels)
    }
}

/// Categoric-baked polynomial evaluator: evaluates `y_hat` from coded numeric slice `&[f64]`
/// with zero heap allocations and zero indirect pointer chasing for Linear/2FI/Quadratic terms.
#[derive(Debug, Clone)]
struct BakedNumericModel {
    always_nan: bool,
    intercept: f64,
    linear: Vec<(usize, f64)>,
    quadratic: Vec<(usize, f64)>,
    two_fi: Vec<(usize, usize, f64)>,
    higher_terms: Vec<(f64, usize, usize)>,
    higher_powers: Vec<(usize, u8)>,
    transform: TransformSpec,
}

impl BakedNumericModel {
    #[inline]
    fn eval_coded(&self, coded: &[f64]) -> f64 {
        if self.always_nan {
            return f64::NAN;
        }
        let mut yt = self.intercept;
        for &(i, c) in &self.linear {
            yt += c * coded[i];
        }
        for &(i, c) in &self.quadratic {
            let x = coded[i];
            yt += c * (x * x);
        }
        for &(i, j, c) in &self.two_fi {
            yt += c * (coded[i] * coded[j]);
        }
        if !self.higher_terms.is_empty() {
            for &(c, start, len) in &self.higher_terms {
                let mut prod = c;
                for &(fi, exp) in &self.higher_powers[start..start + len] {
                    let x = coded[fi];
                    prod *= match exp {
                        1 => x,
                        2 => x * x,
                        3 => x * x * x,
                        _ => x.powi(exp as i32),
                    };
                }
                yt += prod;
            }
        }
        fast_invert_transform(yt, self.transform)
    }
}

/// Zero-allocation back-transform matching `prediction::safe_invert_transform(yt, spec).unwrap_or(f64::NAN)`.
#[inline]
fn fast_invert_transform(yt: f64, spec: TransformSpec) -> f64 {
    match spec {
        TransformSpec::None => yt,
        TransformSpec::Sqrt { k } => yt * yt - k,
        TransformSpec::NaturalLog { k } => yt.exp() - k,
        TransformSpec::Log10 { k } => 10.0_f64.powf(yt) - k,
        TransformSpec::InverseSqrt { k } => {
            if yt.abs() < 1e-15 {
                f64::NAN
            } else {
                1.0 / (yt * yt) - k
            }
        }
        TransformSpec::Inverse { k } => {
            if yt.abs() < 1e-15 {
                f64::NAN
            } else {
                1.0 / yt - k
            }
        }
        TransformSpec::Power { lambda, k } => {
            if lambda.abs() < 1e-12 {
                yt.exp() - k
            } else {
                yt.powf(1.0 / lambda) - k
            }
        }
        TransformSpec::Logit { lower, upper } => {
            if yt > 700.0 {
                upper
            } else if yt < -700.0 {
                lower
            } else {
                let e = yt.exp();
                (lower + upper * e) / (1.0 + e)
            }
        }
        TransformSpec::ArcSinSqrt { k } => {
            let s = yt.sin();
            s * s - k
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct FastGoalParams {
    target_idx: usize,
    goal: GoalKind,
    lower: f64,
    upper: f64,
    weight_low: f64,
    weight_high: f64,
    importance_f64: f64,
    varying: bool,
}

fn compile_fast_factor_goals(
    factors: &[FactorDef],
    resolved_factor_goals: &[FactorGoal],
) -> Vec<FastGoalParams> {
    let mut out = Vec::with_capacity(resolved_factor_goals.len());
    for fg in resolved_factor_goals {
        if fg.goal == GoalKind::None {
            continue;
        }
        if factors[fg.factor_index].is_numeric() {
            out.push(FastGoalParams {
                target_idx: fg.factor_index,
                goal: fg.goal,
                lower: fg.lower,
                upper: fg.upper,
                weight_low: fg.weight_low,
                weight_high: fg.weight_high,
                importance_f64: fg.importance.clamp(1, 5) as f64,
                varying: is_varying_goal(fg.goal),
            });
        }
    }
    out
}

fn compile_fast_response_goals(
    resolved_response_goals: &[ResolvedResponseGoal],
) -> (Vec<FastGoalParams>, Vec<usize>) {
    let mut goals = Vec::with_capacity(resolved_response_goals.len());
    let mut active_models = Vec::with_capacity(resolved_response_goals.len());
    for rg in resolved_response_goals {
        if rg.goal.goal == GoalKind::None {
            continue;
        }
        if !active_models.contains(&rg.model_idx) {
            active_models.push(rg.model_idx);
        }
        goals.push(FastGoalParams {
            target_idx: rg.model_idx,
            goal: rg.goal.goal,
            lower: rg.goal.lower,
            upper: rg.goal.upper,
            weight_low: rg.goal.weight_low,
            weight_high: rg.goal.weight_high,
            importance_f64: rg.goal.importance.clamp(1, 5) as f64,
            varying: is_varying_goal(rg.goal.goal),
        });
    }
    (goals, active_models)
}

fn precompute_categoric_goal_status(
    factors: &[FactorDef],
    resolved_factor_goals: &[FactorGoal],
    cat_levels: &[usize],
) -> (bool, f64) {
    let mut all_feasible = true;
    let mut violation = 0.0;
    for fg in resolved_factor_goals {
        if fg.goal == GoalKind::None {
            continue;
        }
        if let FactorType::Categoric { levels } = &factors[fg.factor_index].kind {
            let lvl_idx = cat_levels[fg.factor_index];
            let valid_level = match &fg.fixed_categoric {
                Some(req) => levels.get(lvl_idx).map(|s| s == req).unwrap_or(false),
                None => lvl_idx < levels.len(),
            };
            if !valid_level {
                all_feasible = false;
                violation += fg.importance.clamp(1, 5) as f64;
            }
        }
    }
    (all_feasible, violation)
}

fn extract_held_buffers(
    factors: &[FactorDef],
    factor_meta: &[FastFactorMeta],
    held_values: &[FactorValue],
) -> (Vec<f64>, Vec<f64>, Vec<usize>) {
    let n = factors.len();
    let mut actual = vec![0.0_f64; n];
    let mut coded = vec![0.0_f64; n];
    let mut cat_levels = vec![0usize; n];
    for (fi, (f, fv)) in factors.iter().zip(held_values.iter()).enumerate() {
        match (&f.kind, fv) {
            (FactorType::Numeric { .. }, FactorValue::Numeric(v)) => {
                actual[fi] = *v;
                if let FastFactorMeta::Numeric { mid, inv_half } = factor_meta[fi] {
                    coded[fi] = (*v - mid) * inv_half;
                }
            }
            (FactorType::Categoric { levels }, FactorValue::Categoric(s)) => {
                cat_levels[fi] = levels.iter().position(|l| l == s).unwrap_or(usize::MAX);
            }
            _ => {
                cat_levels[fi] = usize::MAX;
            }
        }
    }
    (actual, coded, cat_levels)
}

/// Zero-allocation fast desirability & smooth penalty evaluator matching `evaluate_point`.
/// Returns `(overall_desirability, smooth_score)`.
#[inline]
#[allow(clippy::too_many_arguments)]
fn evaluate_score_fast(
    baked_models: &[BakedNumericModel],
    active_model_indices: &[usize],
    factor_goals: &[FastGoalParams],
    response_goals: &[FastGoalParams],
    cat_all_feasible: bool,
    cat_violation: f64,
    actual_numeric: &[f64],
    coded_numeric: &[f64],
    all_numeric_finite: bool,
    pred_buf: &mut [f64],
) -> (f64, f64) {
    if all_numeric_finite {
        for &mi in active_model_indices {
            pred_buf[mi] = baked_models[mi].eval_coded(coded_numeric);
        }
    } else {
        for &mi in active_model_indices {
            pred_buf[mi] = f64::NAN;
        }
    }

    let mut all_feasible = cat_all_feasible;
    let mut total_violation = cat_violation;
    let mut log_sum = 0.0_f64;
    let mut weight_sum = 0.0_f64;

    for g in factor_goals {
        let val = actual_numeric[g.target_idx];
        let d = individual_desirability(
            val,
            g.goal,
            g.lower,
            g.upper,
            g.weight_low,
            g.weight_high,
        );
        if d <= 0.0 || !d.is_finite() {
            all_feasible = false;
            total_violation += g.importance_f64 * goal_violation(val, g.goal, g.lower, g.upper);
        } else if g.varying && all_feasible {
            log_sum += g.importance_f64 * d.min(1.0).ln();
            weight_sum += g.importance_f64;
        }
    }

    for g in response_goals {
        let val = pred_buf[g.target_idx];
        let d = individual_desirability(
            val,
            g.goal,
            g.lower,
            g.upper,
            g.weight_low,
            g.weight_high,
        );
        if d <= 0.0 || !d.is_finite() {
            all_feasible = false;
            total_violation += g.importance_f64 * goal_violation(val, g.goal, g.lower, g.upper);
        } else if g.varying && all_feasible {
            log_sum += g.importance_f64 * d.min(1.0).ln();
            weight_sum += g.importance_f64;
        }
    }

    let d_overall = if !all_feasible {
        0.0
    } else if weight_sum <= 0.0 {
        1.0
    } else {
        (log_sum / weight_sum).exp().clamp(0.0, 1.0)
    };

    let smooth_score = if d_overall > 0.0 {
        d_overall
    } else {
        -(total_violation.max(1e-9))
    };

    (d_overall, smooth_score)
}

struct FastEvalScratch {
    actual: Vec<f64>,
    coded: Vec<f64>,
    preds: Vec<f64>,
}

impl FastEvalScratch {
    fn from_base(
        base_actual: &[f64],
        base_coded: &[f64],
        n_factors: usize,
        n_models: usize,
    ) -> Self {
        debug_assert_eq!(base_actual.len(), n_factors);
        debug_assert_eq!(base_coded.len(), n_factors);
        Self {
            actual: base_actual.to_vec(),
            coded: base_coded.to_vec(),
            preds: vec![0.0; n_models],
        }
    }
}

struct FastOptContext<'a> {
    baked_models: &'a [BakedNumericModel],
    active_model_indices: &'a [usize],
    factor_goals: &'a [FastGoalParams],
    response_goals: &'a [FastGoalParams],
    free_specs: &'a [(usize, f64, f64, f64, f64)],
    base_actual: &'a [f64],
    base_coded: &'a [f64],
    fixed_all_finite: bool,
    cat_all_feasible: bool,
    cat_violation: f64,
}

impl<'a> FastOptContext<'a> {
    #[inline]
    fn evaluate_u(&self, u: &[f64], scratch: &mut FastEvalScratch) -> (f64, f64) {
        let mut all_finite = self.fixed_all_finite;
        for (d, &(fi, lb, span, mid, inv_half)) in self.free_specs.iter().enumerate() {
            let val = lb + u[d].clamp(0.0, 1.0) * span;
            scratch.actual[fi] = val;
            if val.is_finite() {
                scratch.coded[fi] = (val - mid) * inv_half;
            } else {
                scratch.coded[fi] = f64::NAN;
                all_finite = false;
            }
        }
        evaluate_score_fast(
            self.baked_models,
            self.active_model_indices,
            self.factor_goals,
            self.response_goals,
            self.cat_all_feasible,
            self.cat_violation,
            &scratch.actual,
            &scratch.coded,
            all_finite,
            &mut scratch.preds,
        )
    }
}

/// Per-thread reusable scratch buffers for zero-allocation bounded Nelder-Mead simplex optimization.
struct NelderMeadScratch {
    pts: Vec<f64>,
    vals: Vec<f64>,
    order: Vec<usize>,
    centroid: Vec<f64>,
    xr: Vec<f64>,
    xe: Vec<f64>,
    xc: Vec<f64>,
}

impl NelderMeadScratch {
    fn new(d: usize) -> Self {
        Self {
            pts: vec![0.0; (d + 1) * d],
            vals: vec![0.0; d + 1],
            order: (0..=d).collect(),
            centroid: vec![0.0; d],
            xr: vec![0.0; d],
            xe: vec![0.0; d],
            xc: vec![0.0; d],
        }
    }
}

#[inline]
fn stable_sort_order(order: &mut [usize], vals: &[f64]) {
    for i in 1..order.len() {
        let key = order[i];
        let key_val = vals[key];
        let mut j = i;
        while j > 0 {
            let prev = order[j - 1];
            if key_val
                .partial_cmp(&vals[prev])
                .unwrap_or(std::cmp::Ordering::Equal)
                == std::cmp::Ordering::Less
            {
                order[j] = prev;
                j -= 1;
            } else {
                break;
            }
        }
        order[j] = key;
    }
}

/// Zero-allocation bounded Nelder-Mead simplex minimization matching `math::optim::nelder_mead_bounded`.
fn nelder_mead_bounded_fast<F: FnMut(&[f64]) -> f64>(
    f: &mut F,
    x0: &[f64],
    lower: &[f64],
    upper: &[f64],
    max_iter: usize,
    tol: f64,
    scratch: &mut NelderMeadScratch,
) -> (Vec<f64>, f64) {
    let d = x0.len();
    if d == 0 {
        return (Vec::new(), f(&[]));
    }

    // Vertex 0: clamped starting point
    for j in 0..d {
        scratch.pts[j] = x0[j].clamp(lower[j], upper[j]);
    }
    scratch.vals[0] = f(&scratch.pts[0..d]);
    scratch.order[0] = 0;

    // Vertices 1..=d: coordinate perturbations
    for i in 0..d {
        let base_off = (i + 1) * d;
        for j in 0..d {
            scratch.pts[base_off + j] = scratch.pts[j];
        }
        let span = (upper[i] - lower[i]).max(1e-6);
        let step = 0.15 * span;
        let cur = scratch.pts[base_off + i];
        scratch.pts[base_off + i] = if cur + step <= upper[i] {
            cur + step
        } else {
            (cur - step).max(lower[i])
        };
        scratch.vals[i + 1] = f(&scratch.pts[base_off..base_off + d]);
        scratch.order[i + 1] = i + 1;
    }

    const ALPHA: f64 = 1.0;
    const GAMMA: f64 = 2.0;
    const RHO: f64 = 0.5;
    const SIGMA: f64 = 0.5;

    for _ in 0..max_iter {
        stable_sort_order(&mut scratch.order, &scratch.vals);

        let best_slot = scratch.order[0];
        let second_worst_slot = scratch.order[d - 1];
        let worst_slot = scratch.order[d];
        let f_best = scratch.vals[best_slot];
        let f_second_worst = scratch.vals[second_worst_slot];
        let f_worst = scratch.vals[worst_slot];

        let best_off = best_slot * d;
        let mut max_dist = 0.0_f64;
        for k in 1..=d {
            let off = scratch.order[k] * d;
            for j in 0..d {
                let diff = (scratch.pts[off + j] - scratch.pts[best_off + j]).abs();
                if diff > max_dist {
                    max_dist = diff;
                }
            }
        }
        if (f_worst - f_best).abs() < tol && max_dist < tol {
            break;
        }

        // Centroid of best d vertices
        for j in 0..d {
            scratch.centroid[j] = 0.0;
        }
        for k in 0..d {
            let off = scratch.order[k] * d;
            for j in 0..d {
                scratch.centroid[j] += scratch.pts[off + j];
            }
        }
        let d_f64 = d as f64;
        for j in 0..d {
            scratch.centroid[j] /= d_f64;
        }

        // Reflection
        let worst_off = worst_slot * d;
        for j in 0..d {
            let c = scratch.centroid[j];
            scratch.xr[j] =
                (c + ALPHA * (c - scratch.pts[worst_off + j])).clamp(lower[j], upper[j]);
        }
        let fr = f(&scratch.xr);

        if fr < f_second_worst && fr >= f_best {
            scratch.pts[worst_off..worst_off + d].copy_from_slice(&scratch.xr);
            scratch.vals[worst_slot] = fr;
            continue;
        }
        if fr < f_best {
            for j in 0..d {
                let c = scratch.centroid[j];
                scratch.xe[j] = (c + GAMMA * (scratch.xr[j] - c)).clamp(lower[j], upper[j]);
            }
            let fe = f(&scratch.xe);
            if fe < fr {
                scratch.pts[worst_off..worst_off + d].copy_from_slice(&scratch.xe);
                scratch.vals[worst_slot] = fe;
            } else {
                scratch.pts[worst_off..worst_off + d].copy_from_slice(&scratch.xr);
                scratch.vals[worst_slot] = fr;
            }
            continue;
        }

        // Contraction
        if fr < f_worst {
            for j in 0..d {
                let c = scratch.centroid[j];
                scratch.xc[j] = (c + RHO * (scratch.xr[j] - c)).clamp(lower[j], upper[j]);
            }
        } else {
            for j in 0..d {
                let c = scratch.centroid[j];
                scratch.xc[j] =
                    (c + RHO * (scratch.pts[worst_off + j] - c)).clamp(lower[j], upper[j]);
            }
        }
        let fc = f(&scratch.xc);
        if fc < fr.min(f_worst) {
            scratch.pts[worst_off..worst_off + d].copy_from_slice(&scratch.xc);
            scratch.vals[worst_slot] = fc;
            continue;
        }

        // Shrink
        for k in 1..=d {
            let slot = scratch.order[k];
            let off = slot * d;
            for j in 0..d {
                let b = scratch.pts[best_off + j];
                scratch.pts[off + j] =
                    (b + SIGMA * (scratch.pts[off + j] - b)).clamp(lower[j], upper[j]);
            }
            scratch.vals[slot] = f(&scratch.pts[off..off + d]);
        }
    }

    stable_sort_order(&mut scratch.order, &scratch.vals);
    let best_slot = scratch.order[0];
    let best_off = best_slot * d;
    (
        scratch.pts[best_off..best_off + d].to_vec(),
        scratch.vals[best_slot],
    )
}

#[inline]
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

    fn six_factor_half_ccd_models() -> Vec<FittedResponseModel> {
        use crate::designs::{generate_ccd, CcdAlpha, CcdConfig};

        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::numeric("B", "Pressure", "bar", 1.0, 5.0),
            FactorDef::numeric("C", "Time", "min", 10.0, 50.0),
            FactorDef::numeric("D", "Catalyst", "%", 0.5, 2.5),
            FactorDef::numeric("E", "Stirring", "rpm", 200.0, 600.0),
            FactorDef::numeric("F", "Flow", "mL/min", 5.0, 25.0),
        ];
        let responses = vec![
            ResponseDef::new("R1", "Yield", "%"),
            ResponseDef::new("R2", "Impurity", "ppm"),
        ];
        let mut ccd_cfg = CcdConfig::new(factors, responses, CcdAlpha::Rotatable, 6);
        ccd_cfg.half_fraction = true;
        let mut table = generate_ccd(&ccd_cfg).expect("6-factor Half-CCD should generate");
        assert_eq!(table.rows.len(), 50);

        for (i, row) in table.rows.iter_mut().enumerate() {
            let c: Vec<f64> = table
                .factors
                .iter()
                .zip(row.factors.iter())
                .map(|(f, fv)| f.encode_numeric(fv.as_f64().unwrap()).unwrap())
                .collect();
            let noise1 = 0.35 * ((i as f64 * 1.913 + 0.37).sin());
            let noise2 = 0.25 * ((i as f64 * 2.719 + 0.81).cos());
            let y1 = 82.0
                + 4.5 * c[0]
                - 3.2 * c[1]
                + 1.8 * c[2]
                + 2.8 * c[3]
                - 1.1 * c[4]
                + 1.4 * c[5]
                + 2.1 * c[0] * c[1]
                - 1.3 * c[2] * c[3]
                + 0.9 * c[4] * c[5]
                - 2.4 * c[0] * c[0]
                - 1.8 * c[1] * c[1]
                - 1.5 * c[3] * c[3]
                - 1.2 * c[5] * c[5]
                + noise1;
            let y2 = 14.0
                + 2.2 * c[0]
                + 1.9 * c[1]
                - 1.4 * c[2]
                + 1.7 * c[3]
                + 0.8 * c[4]
                - 0.9 * c[5]
                + 1.1 * c[0] * c[3]
                + 1.3 * c[0] * c[0]
                + 0.9 * c[1] * c[1]
                + 0.7 * c[2] * c[2]
                + noise2;
            row.responses[0] = Some(y1);
            row.responses[1] = Some(y2);
        }

        let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        vec![
            FittedResponseModel::fit(&table, &AnalysisConfig::new(0, quad_terms.clone())).unwrap(),
            FittedResponseModel::fit(&table, &AnalysisConfig::new(1, quad_terms)).unwrap(),
        ]
    }

    #[test]
    fn six_factor_half_ccd_and_montgomery_timing_and_parity() {
        use std::time::Instant;

        // 1. 6-factor Half-CCD (2 responses, 40 starts)
        let models_6f = six_factor_half_ccd_models();
        let req_6f = NumericalOptRequest::new(
            vec![
                FactorGoal::in_range(0, 100.0, 200.0),
                FactorGoal::in_range(1, 1.0, 5.0),
                FactorGoal::in_range(2, 10.0, 50.0),
                FactorGoal::in_range(3, 0.5, 2.5),
                FactorGoal::in_range(4, 200.0, 600.0),
                FactorGoal::in_range(5, 5.0, 25.0),
            ],
            vec![
                ResponseGoal::maximize(0, 75.0, 92.0),
                ResponseGoal::minimize(1, 8.0, 20.0),
            ],
        );
        let t0 = Instant::now();
        let opt_6f = run_numerical_optimization(&models_6f, &req_6f).unwrap();
        let dt_6f_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let held_6f = models_6f[0].default_held_values();
        let t1 = Instant::now();
        let dgrid_6f = desirability_surface_grid(&models_6f, &req_6f, 0, 1, &held_6f, 35, 35).unwrap();
        let dt_dgrid_6f_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let t2 = Instant::now();
        let ogrid_6f = compute_overlay_grid(
            &models_6f,
            &OverlayRequest {
                factor_x: 0,
                factor_y: 1,
                held_values: held_6f,
                res_x: 51,
                res_y: 51,
                criteria: vec![
                    OverlayCriterion { response_index: 0, lower: Some(80.0), upper: None },
                    OverlayCriterion { response_index: 1, lower: None, upper: Some(16.0) },
                ],
            },
        )
        .unwrap();
        let dt_ogrid_6f_ms = t2.elapsed().as_secs_f64() * 1000.0;

        let best_6f = &opt_6f.solutions[0];
        println!(
            "[6F-Half-CCD 2-resp 40-starts] NumOpt={:.2} ms (evals={}, sols={}, D={:.10}, Y1={:.6}, Y2={:.6}) | DGrid(35x35)={:.2} ms (d_max={:.8}) | Overlay(51x51)={:.2} ms (feas={:.6})",
            dt_6f_ms,
            opt_6f.num_evaluations,
            opt_6f.solutions.len(),
            best_6f.overall_desirability,
            best_6f.predicted_responses[0],
            best_6f.predicted_responses[1],
            dt_dgrid_6f_ms,
            dgrid_6f.d_max,
            dt_ogrid_6f_ms,
            ogrid_6f.feasible_fraction,
        );

        // Verify parity against baseline & bit-for-bit determinism across repeated parallel runs
        assert!((best_6f.overall_desirability - 0.7129723076).abs() < 1e-6);
        assert!((dgrid_6f.d_max - 0.53592640).abs() < 1e-6);
        assert!((ogrid_6f.feasible_fraction - 0.440984).abs() < 1e-5);
        let opt_6f_repeat = run_numerical_optimization(&models_6f, &req_6f).unwrap();
        assert_eq!(opt_6f.num_evaluations, opt_6f_repeat.num_evaluations);
        assert_eq!(opt_6f.solutions, opt_6f_repeat.solutions);

        #[cfg(not(debug_assertions))]
        assert!(
            dt_6f_ms < 40.0,
            "6-factor Half-CCD NumOpt took {:.2} ms in release mode (target < 40 ms)",
            dt_6f_ms
        );

        // 2. Montgomery CCD (3 responses, 40 starts)
        let models_m = montgomery_ccd_models();
        let req_m = NumericalOptRequest::new(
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
        let tm0 = Instant::now();
        let opt_m = run_numerical_optimization(&models_m, &req_m).unwrap();
        let dt_m_ms = tm0.elapsed().as_secs_f64() * 1000.0;

        let held_m = models_m[0].default_held_values();
        let tm1 = Instant::now();
        let dgrid_m = desirability_surface_grid(&models_m, &req_m, 0, 1, &held_m, 35, 35).unwrap();
        let dt_dgrid_m_ms = tm1.elapsed().as_secs_f64() * 1000.0;

        let tm2 = Instant::now();
        let ogrid_m = compute_overlay_grid(
            &models_m,
            &OverlayRequest {
                factor_x: 0,
                factor_y: 1,
                held_values: held_m,
                res_x: 51,
                res_y: 51,
                criteria: vec![
                    OverlayCriterion { response_index: 0, lower: Some(78.5), upper: None },
                    OverlayCriterion { response_index: 1, lower: Some(62.0), upper: Some(68.0) },
                    OverlayCriterion { response_index: 2, lower: Some(3000.0), upper: Some(3400.0) },
                ],
            },
        )
        .unwrap();
        let dt_ogrid_m_ms = tm2.elapsed().as_secs_f64() * 1000.0;

        let best_m = &opt_m.solutions[0];
        println!(
            "[Montgomery-CCD 3-resp 40-starts] NumOpt={:.2} ms (evals={}, sols={}, D={:.10}, x=({:.8}, {:.8}), R=({:.6}, {:.6}, {:.4})) | DGrid(35x35)={:.2} ms (d_max={:.8}) | Overlay(51x51)={:.2} ms (feas={:.6})",
            dt_m_ms,
            opt_m.num_evaluations,
            opt_m.solutions.len(),
            best_m.overall_desirability,
            best_m.factor_values[0].as_f64().unwrap(),
            best_m.factor_values[1].as_f64().unwrap(),
            best_m.predicted_responses[0],
            best_m.predicted_responses[1],
            best_m.predicted_responses[2],
            dt_dgrid_m_ms,
            dgrid_m.d_max,
            dt_ogrid_m_ms,
            ogrid_m.feasible_fraction,
        );

        // Montgomery CCD exact parity vs pre-optimization reference baseline
        assert_eq!(opt_m.solutions.len(), 7);
        assert!((best_m.overall_desirability - 0.8525689764).abs() < 1e-8);
        assert!((best_m.factor_values[0].as_f64().unwrap() - 86.08504654).abs() < 1e-5);
        assert!((best_m.factor_values[1].as_f64().unwrap() - 170.22575309).abs() < 1e-5);
        assert!((best_m.predicted_responses[0] - 78.634369).abs() < 1e-5);
        assert!((best_m.predicted_responses[1] - 65.0).abs() < 1e-5);
        assert!((best_m.predicted_responses[2] - 3261.3095).abs() < 1e-3);
        assert!((dgrid_m.d_max - 0.84589606).abs() < 1e-7);
        assert!((ogrid_m.feasible_fraction - 0.099962).abs() < 1e-5);
        let opt_m_repeat = run_numerical_optimization(&models_m, &req_m).unwrap();
        assert_eq!(opt_m.num_evaluations, opt_m_repeat.num_evaluations);
        assert_eq!(opt_m.solutions, opt_m_repeat.solutions);
    }

    #[test]
    fn fast_model_evaluator_matches_predict_raw_numeric_rsm_and_transforms() {
        // Build a 2-block CCD table with center points so both block & curvature columns are active
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 80.0, 90.0),
            FactorDef::numeric("B", "Time", "min", 170.0, 180.0),
        ];
        let raw_runs: &[(usize, f64, f64, PointType, f64)] = &[
            (1, 80.0, 170.0, PointType::Factorial, 0.32),
            (1, 80.0, 180.0, PointType::Factorial, 0.41),
            (1, 90.0, 170.0, PointType::Factorial, 0.48),
            (1, 90.0, 180.0, PointType::Factorial, 0.59),
            (1, 85.0, 175.0, PointType::Center, 0.64),
            (1, 85.0, 175.0, PointType::Center, 0.66),
            (2, 92.07, 175.0, PointType::Axial, 0.55),
            (2, 77.93, 175.0, PointType::Axial, 0.29),
            (2, 85.0, 182.07, PointType::Axial, 0.52),
            (2, 85.0, 167.93, PointType::Axial, 0.37),
            (2, 85.0, 175.0, PointType::Center, 0.62),
            (2, 85.0, 175.0, PointType::Center, 0.65),
        ];
        let rows: Vec<RunRow> = raw_runs
            .iter()
            .enumerate()
            .map(|(i, &(blk, a, b, pt, y))| RunRow {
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
            name: "Blocked CCD Transforms".into(),
            kind: DesignKind::CentralComposite,
            factors,
            responses: vec![ResponseDef::new("R1", "Frac", "")],
            rows,
            notes: String::new(),
        };
        let quad_terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        let linear_2fi = generate_terms_for_order(&table.factors, ModelOrder::TwoFI);

        let specs: &[(TransformSpec, bool, bool)] = &[
            (TransformSpec::None, true, false),
            (TransformSpec::Sqrt { k: 0.1 }, true, false),
            (TransformSpec::NaturalLog { k: 0.05 }, true, false),
            (TransformSpec::Log10 { k: 0.0 }, true, false),
            (TransformSpec::InverseSqrt { k: 0.05 }, true, false),
            (TransformSpec::Inverse { k: 0.05 }, true, false),
            (TransformSpec::Power { lambda: 0.35, k: 0.05 }, true, false),
            (TransformSpec::Power { lambda: 0.0, k: 0.05 }, true, false),
            (TransformSpec::Logit { lower: 0.0, upper: 1.0 }, true, false),
            (TransformSpec::ArcSinSqrt { k: 0.0 }, true, false),
            // Also test curvature column active (2FI + curvature + blocks)
            (TransformSpec::NaturalLog { k: 0.0 }, true, true),
        ];

        let test_pts: &[(f64, f64)] = &[
            (80.0, 170.0),
            (90.0, 180.0),
            (85.0, 175.0),
            (82.3, 177.9),
            (88.4, 171.2),
            (77.93, 175.0),
            (92.07, 175.0),
        ];

        let mut coded_scratch = vec![0.0_f64; 2];
        for &(spec, include_blocks, include_curvature) in specs {
            let terms = if include_curvature {
                linear_2fi.clone()
            } else {
                quad_terms.clone()
            };
            let mut cfg = AnalysisConfig::new(0, terms);
            cfg.transform = spec;
            cfg.include_blocks = include_blocks;
            cfg.include_curvature = include_curvature;
            let model = FittedResponseModel::fit(&table, &cfg).unwrap();
            let ev = FastModelEvaluator::compile(&model);
            let baked = ev.bake_categoric(&[0, 0]);

            for &(a, b) in test_pts {
                let fvs = [FactorValue::Numeric(a), FactorValue::Numeric(b)];
                let expected = model.predict_raw(&fvs).unwrap();
                let pred_pt = model.point_prediction(&fvs, 1, 0.05, 0.99).unwrap();
                assert!((expected - pred_pt.predicted_median).abs() < 1e-14);

                let actual = [a, b];
                let got_direct = ev.eval_actual(&actual, &[0, 0], &mut coded_scratch);
                let got_baked = baked.eval_coded(&coded_scratch);
                assert!(
                    (got_direct - expected).abs() < 1e-12,
                    "Direct mismatch for {:?} at ({}, {}): got={}, expected={}",
                    spec, a, b, got_direct, expected
                );
                assert!(
                    (got_baked - expected).abs() < 1e-12,
                    "Baked mismatch for {:?} at ({}, {}): got={}, expected={}",
                    spec, a, b, got_baked, expected
                );
            }
        }
    }

    #[test]
    fn fast_model_evaluator_matches_predict_raw_mixed_numeric_categoric_interactions() {
        // 2 numeric + 2 multi-level categoric (3 levels & 4 levels) with blocks, transform,
        // 2FI (Num*Cat, Cat*Cat), quadratic, AND cubic (Num^2*Cat, Num*Cat1*Cat2) terms!
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::categoric("B", "Catalyst", "", vec!["C1".into(), "C2".into(), "C3".into()]),
            FactorDef::numeric("C", "Pressure", "bar", 1.0, 9.0),
            FactorDef::categoric(
                "D",
                "Solvent",
                "",
                vec!["S1".into(), "S2".into(), "S3".into(), "S4".into()],
            ),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        let b_levels = ["C1", "C2", "C3"];
        let d_levels = ["S1", "S2", "S3", "S4"];
        for &a in &[100.0, 150.0, 200.0] {
            for &c in &[1.0, 5.0, 9.0] {
                for (bi, &bl) in b_levels.iter().enumerate() {
                    for (di, &dl) in d_levels.iter().enumerate() {
                        let ca = (a - 150.0) / 50.0;
                        let cc = (c - 5.0) / 4.0;
                        let b_eff = [-0.3, 0.1, 0.5][bi];
                        let d_eff = [-0.4, -0.1, 0.2, 0.6][di];
                        let blk = if (ord % 2) == 0 { 1 } else { 2 };
                        let blk_eff = if blk == 1 { 0.08 } else { -0.08 };
                        let ln_y = 2.5
                            + 0.45 * ca
                            - 0.25 * cc
                            + b_eff
                            + d_eff
                            + 0.18 * ca * cc
                            + 0.22 * ca * b_eff
                            - 0.15 * cc * d_eff
                            + 0.30 * b_eff * d_eff
                            - 0.28 * ca * ca
                            + 0.12 * cc * cc
                            + 0.14 * ca * ca * b_eff
                            - 0.19 * ca * b_eff * d_eff
                            + blk_eff
                            + 0.02 * ((ord as f64 * 1.37).sin());
                        rows.push(RunRow {
                            std_order: ord,
                            run_order: ord,
                            block: blk,
                            point_type: PointType::Factorial,
                            factors: vec![
                                FactorValue::Numeric(a),
                                FactorValue::Categoric(bl.into()),
                                FactorValue::Numeric(c),
                                FactorValue::Categoric(dl.into()),
                            ],
                            responses: vec![Some(ln_y.exp())],
                            ignored: false,
                            note: String::new(),
                        });
                        ord += 1;
                    }
                }
            }
        }
        let table = DesignTable {
            name: "Mixed Cubic Interactions".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Rate", "mol/s")],
            rows,
            notes: String::new(),
        };

        let mut terms = generate_terms_for_order(&table.factors, ModelOrder::Quadratic);
        terms.push(crate::types::ModelTerm::new(vec![(0, 2), (1, 1)])); // A^2 * B
        terms.push(crate::types::ModelTerm::new(vec![(0, 1), (1, 1), (3, 1)])); // A * B * D
        let mut cfg = AnalysisConfig::new(0, terms);
        cfg.transform = TransformSpec::NaturalLog { k: 0.0 };
        cfg.include_blocks = true;

        let model = FittedResponseModel::fit(&table, &cfg).unwrap();
        let ev = FastModelEvaluator::compile(&model);
        let mut coded_scratch = vec![0.0_f64; 4];

        for (bi, &bl) in b_levels.iter().enumerate() {
            for (di, &dl) in d_levels.iter().enumerate() {
                let cat_levels = [0, bi, 0, di];
                let baked = ev.bake_categoric(&cat_levels);
                for &(a, c) in &[(105.0, 2.2), (150.0, 5.0), (187.5, 8.3), (122.0, 6.7)] {
                    let fvs = [
                        FactorValue::Numeric(a),
                        FactorValue::Categoric(bl.into()),
                        FactorValue::Numeric(c),
                        FactorValue::Categoric(dl.into()),
                    ];
                    let expected = model.predict_raw(&fvs).unwrap();
                    let actual = [a, 0.0, c, 0.0];
                    let got_direct = ev.eval_actual(&actual, &cat_levels, &mut coded_scratch);
                    let got_baked = baked.eval_coded(&coded_scratch);
                    assert!(
                        (got_direct - expected).abs() < 1e-12,
                        "Mixed direct mismatch at ({}, {}, {}, {}): got={}, expected={}",
                        a, bl, c, dl, got_direct, expected
                    );
                    assert!(
                        (got_baked - expected).abs() < 1e-12,
                        "Mixed baked mismatch at ({}, {}, {}, {}): got={}, expected={}",
                        a, bl, c, dl, got_baked, expected
                    );
                }
            }
        }
    }

    #[test]
    fn evaluate_score_fast_and_grids_match_evaluate_point_exact() {
        let models = montgomery_ccd_models();
        let mut fg0 = FactorGoal::maximize(0, 81.0, 89.0);
        fg0.weight_low = 1.7;
        fg0.importance = 2;
        let mut rg0 = ResponseGoal::maximize(0, 76.0, 80.0);
        rg0.weight_low = 1.5;
        rg0.importance = 5;
        let mut rg1 = ResponseGoal::target(1, 65.0, 62.0, 68.0);
        rg1.weight_low = 2.0;
        rg1.weight_high = 0.6;
        rg1.importance = 4;
        let rg2 = ResponseGoal::in_range(2, 3050.0, 3450.0);

        let req = NumericalOptRequest::new(
            vec![fg0, FactorGoal::in_range(1, 171.0, 179.0)],
            vec![rg0, rg1, rg2],
        );

        let factors = &models[0].factors;
        let resolved_fg = resolve_factor_goals(factors, &req.factor_goals).unwrap();
        let resolved_rg = resolve_response_goals(&models, &req.response_goals).unwrap();

        let evaluators: Vec<FastModelEvaluator> =
            models.iter().map(FastModelEvaluator::compile).collect();
        let factor_meta = &evaluators[0].factor_meta;
        let baked: Vec<BakedNumericModel> = evaluators
            .iter()
            .map(|ev| ev.bake_categoric(&[0, 0]))
            .collect();
        let fast_fg = compile_fast_factor_goals(factors, &resolved_fg);
        let (fast_rg, active_models) = compile_fast_response_goals(&resolved_rg);
        let mut pred_buf = vec![0.0_f64; models.len()];

        // Test grid spanning infeasible, boundary, and feasible points across the full box + outside
        for ix in 0..=10 {
            for iy in 0..=10 {
                let a = 78.0 + (ix as f64) * 1.4;
                let b = 168.0 + (iy as f64) * 1.4;
                let fvs = [FactorValue::Numeric(a), FactorValue::Numeric(b)];
                let ref_out = evaluate_point(&models, &resolved_fg, &resolved_rg, &fvs);

                let (actual, coded, _) = extract_held_buffers(factors, factor_meta, &fvs);
                let (fast_d, fast_smooth) = evaluate_score_fast(
                    &baked,
                    &active_models,
                    &fast_fg,
                    &fast_rg,
                    true,
                    0.0,
                    &actual,
                    &coded,
                    true,
                    &mut pred_buf,
                );
                assert!(
                    (fast_d - ref_out.overall_desirability).abs() < 1e-12,
                    "D mismatch at ({}, {}): fast={}, ref={}",
                    a, b, fast_d, ref_out.overall_desirability
                );
                assert!(
                    (fast_smooth - ref_out.smooth_score).abs() < 1e-12,
                    "smooth_score mismatch at ({}, {}): fast={}, ref={}",
                    a, b, fast_smooth, ref_out.smooth_score
                );
            }
        }

        // Verify desirability_surface_grid & compute_overlay_grid cell-by-cell against reference
        let held = models[0].default_held_values();
        let dgrid = desirability_surface_grid(&models, &req, 0, 1, &held, 11, 11).unwrap();
        for (iy, &yv) in dgrid.y_values.iter().enumerate() {
            for (ix, &xv) in dgrid.x_values.iter().enumerate() {
                let fvs = [FactorValue::Numeric(xv), FactorValue::Numeric(yv)];
                let ref_d = evaluate_point(&models, &resolved_fg, &resolved_rg, &fvs).overall_desirability;
                assert!(
                    (dgrid.d_grid[iy][ix] - ref_d).abs() < 1e-12,
                    "d_grid[{}, {}] mismatch: fast={}, ref={}",
                    iy, ix, dgrid.d_grid[iy][ix], ref_d
                );
            }
        }

        let ogrid = compute_overlay_grid(
            &models,
            &OverlayRequest {
                factor_x: 0,
                factor_y: 1,
                held_values: held,
                res_x: 11,
                res_y: 11,
                criteria: vec![
                    OverlayCriterion { response_index: 0, lower: Some(78.5), upper: None },
                    OverlayCriterion { response_index: 1, lower: Some(62.0), upper: Some(68.0) },
                    OverlayCriterion { response_index: 2, lower: Some(3000.0), upper: Some(3400.0) },
                ],
            },
        )
        .unwrap();
        for (iy, &yv) in ogrid.y_values.iter().enumerate() {
            for (ix, &xv) in ogrid.x_values.iter().enumerate() {
                let fvs = [FactorValue::Numeric(xv), FactorValue::Numeric(yv)];
                for (mi, m) in models.iter().enumerate() {
                    let ref_y = m.predict_raw(&fvs).unwrap();
                    assert!(
                        (ogrid.response_grids[mi][iy][ix] - ref_y).abs() < 1e-12,
                        "overlay response_grid mismatch at ({}, {}, m={})",
                        iy, ix, mi
                    );
                }
            }
        }
    }

    #[test]
    fn mixed_categoric_grids_and_fast_nelder_mead_parity() {
        // Verify nelder_mead_bounded_fast matches optim::nelder_mead_bounded bit-for-bit
        let f_ref = |x: &[f64]| -> f64 {
            (x[0] - 0.37).powi(2) + 2.5 * (x[1] - 0.81).powi(2) + 0.4 * x[0] * x[1]
                + 1.3 * (x[2] - 0.22).powi(2)
        };
        let x0 = [0.6, 0.2, 0.9];
        let lo = [0.0, 0.0, 0.0];
        let hi = [1.0, 1.0, 1.0];
        let (u_ref, v_ref) = optim::nelder_mead_bounded(&f_ref, &x0, &lo, &hi, 500, 1e-8);
        let mut nm_scratch = NelderMeadScratch::new(3);
        let mut f_fast = |x: &[f64]| -> f64 { f_ref(x) };
        let (u_fast, v_fast) =
            nelder_mead_bounded_fast(&mut f_fast, &x0, &lo, &hi, 500, 1e-8, &mut nm_scratch);
        assert!((v_fast - v_ref).abs() < 1e-14);
        for (a, b) in u_fast.iter().zip(u_ref.iter()) {
            assert!((a - b).abs() < 1e-14);
        }

        // Verify desirability_surface_grid & compute_overlay_grid on mixed numeric + categoric model
        let factors = vec![
            FactorDef::numeric("A", "Temp", "C", 100.0, 200.0),
            FactorDef::numeric("B", "Time", "min", 10.0, 30.0),
            FactorDef::categoric("C", "Cat", "", vec!["L1".into(), "L2".into(), "L3".into()]),
        ];
        let mut rows = Vec::new();
        let mut ord = 1;
        for &a in &[100.0, 150.0, 200.0] {
            for &b in &[10.0, 20.0, 30.0] {
                for (ci, &lvl) in ["L1", "L2", "L3"].iter().enumerate() {
                    let ca = (a - 150.0) / 50.0;
                    let cb = (b - 20.0) / 10.0;
                    let c_eff = [-0.2, 0.1, 0.4][ci];
                    let y = 50.0 + 6.0 * ca - 4.0 * cb + 5.0 * c_eff + 2.5 * ca * c_eff
                        - 3.0 * ca * ca
                        - 2.0 * cb * cb;
                    rows.push(RunRow {
                        std_order: ord,
                        run_order: ord,
                        block: 1,
                        point_type: PointType::Factorial,
                        factors: vec![
                            FactorValue::Numeric(a),
                            FactorValue::Numeric(b),
                            FactorValue::Categoric(lvl.into()),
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
            name: "Mixed Grid".into(),
            kind: DesignKind::GeneralFactorial,
            factors,
            responses: vec![ResponseDef::new("R1", "Y", "")],
            rows,
            notes: String::new(),
        };
        let model = FittedResponseModel::fit(
            &table,
            &AnalysisConfig::new(0, generate_terms_for_order(&table.factors, ModelOrder::Quadratic)),
        )
        .unwrap();

        // Matching fixed categoric level -> positive desirability
        let req_l3 = NumericalOptRequest::new(
            vec![
                FactorGoal::in_range(0, 100.0, 200.0),
                FactorGoal::in_range(1, 10.0, 30.0),
                FactorGoal::categoric_fixed(2, "L3"),
            ],
            vec![ResponseGoal::maximize(0, 45.0, 60.0)],
        );
        let held_l3 = vec![
            FactorValue::Numeric(150.0),
            FactorValue::Numeric(20.0),
            FactorValue::Categoric("L3".into()),
        ];
        let dgrid_l3 = desirability_surface_grid(&[model.clone()], &req_l3, 0, 1, &held_l3, 9, 9).unwrap();
        let resolved_fg = resolve_factor_goals(&model.factors, &req_l3.factor_goals).unwrap();
        let resolved_rg = resolve_response_goals(&[model.clone()], &req_l3.response_goals).unwrap();
        for (iy, &yv) in dgrid_l3.y_values.iter().enumerate() {
            for (ix, &xv) in dgrid_l3.x_values.iter().enumerate() {
                let pt = [
                    FactorValue::Numeric(xv),
                    FactorValue::Numeric(yv),
                    FactorValue::Categoric("L3".into()),
                ];
                let ref_d = evaluate_point(&[model.clone()], &resolved_fg, &resolved_rg, &pt)
                    .overall_desirability;
                assert!((dgrid_l3.d_grid[iy][ix] - ref_d).abs() < 1e-12);
            }
        }
        assert!(dgrid_l3.d_max > 0.5);

        // Non-matching fixed categoric level (held=L1 while fixed_categoric=L3) -> all cells 0.0
        let held_l1 = vec![
            FactorValue::Numeric(150.0),
            FactorValue::Numeric(20.0),
            FactorValue::Categoric("L1".into()),
        ];
        let dgrid_mismatch =
            desirability_surface_grid(&[model.clone()], &req_l3, 0, 1, &held_l1, 7, 7).unwrap();
        assert_eq!(dgrid_mismatch.d_max, 0.0);
        assert_eq!(dgrid_mismatch.d_min, 0.0);

        // Overlay grid at L3 matches predict_raw
        let ogrid = compute_overlay_grid(
            &[model.clone()],
            &OverlayRequest {
                factor_x: 0,
                factor_y: 1,
                held_values: held_l3,
                res_x: 9,
                res_y: 9,
                criteria: vec![OverlayCriterion {
                    response_index: 0,
                    lower: Some(50.0),
                    upper: None,
                }],
            },
        )
        .unwrap();
        for (iy, &yv) in ogrid.y_values.iter().enumerate() {
            for (ix, &xv) in ogrid.x_values.iter().enumerate() {
                let pt = [
                    FactorValue::Numeric(xv),
                    FactorValue::Numeric(yv),
                    FactorValue::Categoric("L3".into()),
                ];
                let ref_y = model.predict_raw(&pt).unwrap();
                assert!((ogrid.response_grids[0][iy][ix] - ref_y).abs() < 1e-12);
            }
        }
    }
}

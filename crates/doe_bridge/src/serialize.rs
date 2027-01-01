use doe_core::anova::{
    ActualEquation, AlertSeverity, AnovaReport, AnovaRow, CoefficientRow, FactorialEffectRow,
    FactorialEffectsReport, FitStatistics, FitSummary, FitSummaryStatus, InterpretationAlert,
    LackOfFitOrderRow, ModelReductionResult, ModelSummaryOrderRow, PostHocLevelSummary,
    PostHocMethod, PostHocPairRow, PostHocReport, ReductionAction, ReductionStep,
    SequentialOrderRow, VarianceHomogeneityReport,
};
use doe_core::coding::ColumnGroup;
use doe_core::designs::{
    AugmentConfig, AugmentMode, BoxBehnkenConfig, CcdAlpha, CcdConfig, DOptimalConfig,
    DefinitiveScreeningConfig, FractionalFactorialConfig, GeneralFactorSpec,
    GeneralFactorialConfig, PlackettBurmanConfig, TwoLevelFactorialConfig,
};
use doe_core::diagnostics::{
    DiagnosticRow, DiagnosticThresholds, DiagnosticsReport, NormalPlotPoint,
};
use doe_core::error::{DoeError, DoeResult};
use doe_core::evaluation::{
    AliasEntry, CorrelationMap, DesignEvaluationReport, EvaluationDfSummary, FdsCurve,
    SeSurfaceGrid, TermEvalRow,
};
use doe_core::io::docx::{ReportChartImage, ReportOptions};
use doe_core::io::json::{
    analysis_config_to_json as core_analysis_config_to_json,
    design_table_from_json as core_design_table_from_json,
    design_table_to_json as core_design_table_to_json, to_json_string,
    transform_spec_from_json as core_transform_spec_from_json,
    transform_spec_to_json as core_transform_spec_to_json, JsonValue,
};
use doe_core::io::zip::base64_decode;
use doe_core::optimization::{
    DesirabilityGrid, FactorGoal, GoalKind, IndividualDesirability, NumericalOptResult,
    OptimizationSolution, OverlayCriterion, OverlayGridResult, ResponseGoal,
};
use doe_core::prediction::{
    ConfirmationResult, CubeCorner, CubePlotData, DesignPoint1D, InteractionGraph,
    InteractionSeries, OneFactorCategoricPoint, OneFactorGraph, OneFactorNumericPoint,
    PerturbationCurve, PerturbationGraph, PointPredictionResult, ProjectedDesignPoint,
    SurfaceGridData,
};
use doe_core::transform::BoxCoxResult;
use doe_core::types::{
    factor_symbol, AnalysisConfig, DesignKind, DesignTable, FactorDef, FactorType, FactorValue,
    ModelOrder, ModelTerm, PointType, ResponseDef, RunRow, SelectionCriterion, SelectionMethod,
    SumOfSquaresType, TransformSpec,
};

// ============================================================================
// Response Envelopes & JSON Builders
// ============================================================================

/// Wrap a JSON payload in `{"ok":true,"data":...}`.
pub fn ok_envelope(data: JsonValue) -> String {
    let envelope = JsonValue::Object(vec![
        ("ok".to_string(), JsonValue::Bool(true)),
        ("data".to_string(), data),
    ]);
    to_json_string(&envelope)
}

/// Wrap an error message in `{"ok":false,"error":"..."}`.
pub fn err_envelope(msg: &str) -> String {
    let envelope = JsonValue::Object(vec![
        ("ok".to_string(), JsonValue::Bool(false)),
        ("error".to_string(), JsonValue::from(msg)),
    ]);
    to_json_string(&envelope)
}

#[inline]
pub fn obj(entries: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

#[inline]
pub fn f64_json(v: f64) -> JsonValue {
    JsonValue::from(v)
}

#[inline]
pub fn opt_f64_json(v: Option<f64>) -> JsonValue {
    match v {
        Some(x) => JsonValue::from(x),
        None => JsonValue::Null,
    }
}

#[inline]
pub fn opt_usize_json(v: Option<usize>) -> JsonValue {
    match v {
        Some(x) => JsonValue::from(x),
        None => JsonValue::Null,
    }
}

#[inline]
pub fn opt_str_json(v: Option<&str>) -> JsonValue {
    match v {
        Some(s) => JsonValue::from(s),
        None => JsonValue::Null,
    }
}

pub fn f64_vec_json(xs: &[f64]) -> JsonValue {
    JsonValue::Array(xs.iter().map(|&x| f64_json(x)).collect())
}

pub fn f64_grid_json(grid: &[Vec<f64>]) -> JsonValue {
    JsonValue::Array(grid.iter().map(|row| f64_vec_json(row)).collect())
}

pub fn bool_grid_json(grid: &[Vec<bool>]) -> JsonValue {
    JsonValue::Array(
        grid.iter()
            .map(|row| JsonValue::Array(row.iter().map(|&b| JsonValue::Bool(b)).collect()))
            .collect(),
    )
}

pub fn string_vec_json(xs: &[String]) -> JsonValue {
    JsonValue::Array(xs.iter().map(|s| JsonValue::from(s.as_str())).collect())
}

// ============================================================================
// Primitive Extraction Helpers
// ============================================================================

pub(crate) fn req_field<'a>(val: &'a JsonValue, key: &str, ctx: &str) -> DoeResult<&'a JsonValue> {
    val.get(key)
        .filter(|v| !v.is_null())
        .ok_or_else(|| DoeError::ParseError(format!("Missing required field '{}' in {}", key, ctx)))
}

pub(crate) fn req_str<'a>(val: &'a JsonValue, key: &str, ctx: &str) -> DoeResult<&'a str> {
    req_field(val, key, ctx)?.as_str().ok_or_else(|| {
        DoeError::ParseError(format!("Field '{}' in {} must be a string", key, ctx))
    })
}

pub(crate) fn opt_str(val: &JsonValue, key: &str, default: &str) -> DoeResult<String> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(default.to_string()),
        Some(v) => v
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a string", key))),
    }
}

pub(crate) fn opt_str_some(val: &JsonValue, key: &str) -> DoeResult<Option<String>> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a string or null", key))),
    }
}

fn parse_flexible_f64(v: &JsonValue) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if let Ok(n) = trimmed.parse::<f64>() {
            if n.is_finite() {
                return Some(n);
            }
        }
    }
    None
}

pub(crate) fn req_f64(val: &JsonValue, key: &str, ctx: &str) -> DoeResult<f64> {
    let field = req_field(val, key, ctx)?;
    parse_flexible_f64(field).ok_or_else(|| {
        DoeError::ParseError(format!(
            "Field '{}' in {} must be a finite number",
            key, ctx
        ))
    })
}

pub(crate) fn opt_f64(val: &JsonValue, key: &str, default: f64) -> DoeResult<f64> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => parse_flexible_f64(v).ok_or_else(|| {
            DoeError::ParseError(format!("Field '{}' must be a finite number", key))
        }),
    }
}

pub(crate) fn opt_f64_some(val: &JsonValue, key: &str) -> DoeResult<Option<f64>> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(s)) if s.trim().is_empty() => Ok(None),
        Some(v) => parse_flexible_f64(v).map(Some).ok_or_else(|| {
            DoeError::ParseError(format!("Field '{}' must be a finite number or null", key))
        }),
    }
}

pub(crate) fn opt_usize(val: &JsonValue, key: &str, default: usize) -> DoeResult<usize> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v.as_usize().ok_or_else(|| {
            DoeError::ParseError(format!("Field '{}' must be a non-negative integer", key))
        }),
    }
}

pub(crate) fn opt_u64(val: &JsonValue, key: &str, default: u64) -> DoeResult<u64> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v.as_u64().ok_or_else(|| {
            DoeError::ParseError(format!("Field '{}' must be a non-negative integer", key))
        }),
    }
}

pub(crate) fn opt_u64_some(val: &JsonValue, key: &str) -> DoeResult<Option<u64>> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::String(s)) if s.trim().is_empty() => Ok(None),
        Some(v) => v.as_u64().map(Some).ok_or_else(|| {
            DoeError::ParseError(format!(
                "Field '{}' must be a non-negative integer or null",
                key
            ))
        }),
    }
}

pub(crate) fn opt_bool(val: &JsonValue, key: &str, default: bool) -> DoeResult<bool> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(default),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| DoeError::ParseError(format!("Field '{}' must be a boolean", key))),
    }
}

pub(crate) fn opt_usize_vec(val: &JsonValue, key: &str) -> DoeResult<Option<Vec<usize>>> {
    match val.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("Field '{}' must be an array of integers", key))
            })?;
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                let n = item.as_usize().ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "Field '{}'[{}] must be a non-negative integer",
                        key, i
                    ))
                })?;
                out.push(n);
            }
            Ok(Some(out))
        }
    }
}

pub(crate) fn req_f64_vec(val: &JsonValue, key: &str, ctx: &str) -> DoeResult<Vec<f64>> {
    let arr = req_field(val, key, ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError(format!(
            "Field '{}' in {} must be an array of numbers",
            key, ctx
        ))
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let n = parse_flexible_f64(item).ok_or_else(|| {
            DoeError::ParseError(format!(
                "Field '{}'[{}] in {} must be a finite number",
                key, i, ctx
            ))
        })?;
        out.push(n);
    }
    Ok(out)
}

// ============================================================================
// Enum Conversions
// ============================================================================

pub fn design_kind_from_str(s: &str) -> DoeResult<DesignKind> {
    match s {
        "TwoLevelFactorial" | "two_level_factorial" => Ok(DesignKind::TwoLevelFactorial),
        "FractionalFactorial" | "fractional_factorial" => Ok(DesignKind::FractionalFactorial),
        "PlackettBurman" | "plackett_burman" => Ok(DesignKind::PlackettBurman),
        "GeneralFactorial" | "general_factorial" => Ok(DesignKind::GeneralFactorial),
        "CentralComposite" | "central_composite" | "CCD" => Ok(DesignKind::CentralComposite),
        "BoxBehnken" | "box_behnken" | "BBD" => Ok(DesignKind::BoxBehnken),
        "DefinitiveScreening" | "definitive_screening" | "DSD" | "dsd" => {
            Ok(DesignKind::DefinitiveScreening)
        }
        "DOptimal" | "d_optimal" | "d-optimal" => Ok(DesignKind::DOptimal),
        "HistoricalData" | "historical_data" => Ok(DesignKind::HistoricalData),
        _ => Err(DoeError::ParseError(format!("Unknown DesignKind '{}'", s))),
    }
}

pub fn point_type_from_str(s: &str) -> DoeResult<PointType> {
    match s {
        "Factorial" | "factorial" => Ok(PointType::Factorial),
        "Axial" | "axial" => Ok(PointType::Axial),
        "Center" | "center" => Ok(PointType::Center),
        "Vertex" | "vertex" => Ok(PointType::Vertex),
        "Edge" | "edge" => Ok(PointType::Edge),
        "Custom" | "custom" => Ok(PointType::Custom),
        _ => Err(DoeError::ParseError(format!("Unknown PointType '{}'", s))),
    }
}

pub fn model_order_from_str(s: &str) -> DoeResult<ModelOrder> {
    match s.to_ascii_lowercase().as_str() {
        "mean" | "intercept" => Ok(ModelOrder::Mean),
        "linear" | "main" => Ok(ModelOrder::Linear),
        "2fi" | "twofi" | "two_fi" => Ok(ModelOrder::TwoFI),
        "quadratic" | "quad" => Ok(ModelOrder::Quadratic),
        "cubic" => Ok(ModelOrder::Cubic),
        _ => Err(DoeError::ParseError(format!("Unknown ModelOrder '{}'", s))),
    }
}

pub fn ss_type_to_str(ss: SumOfSquaresType) -> &'static str {
    match ss {
        SumOfSquaresType::TypeI => "TypeI",
        SumOfSquaresType::TypeII => "TypeII",
        SumOfSquaresType::TypeIII => "TypeIII",
    }
}

pub fn ss_type_from_str(s: &str) -> DoeResult<SumOfSquaresType> {
    match s.to_ascii_lowercase().as_str() {
        "typei" | "type1" | "type_i" | "i" => Ok(SumOfSquaresType::TypeI),
        "typeii" | "type2" | "type_ii" | "ii" => Ok(SumOfSquaresType::TypeII),
        "typeiii" | "type3" | "type_iii" | "iii" => Ok(SumOfSquaresType::TypeIII),
        _ => Err(DoeError::ParseError(format!(
            "Unknown SumOfSquaresType '{}'",
            s
        ))),
    }
}

pub fn selection_method_to_str(m: SelectionMethod) -> &'static str {
    match m {
        SelectionMethod::Manual => "Manual",
        SelectionMethod::Backward => "Backward",
        SelectionMethod::Forward => "Forward",
        SelectionMethod::Stepwise => "Stepwise",
    }
}

pub fn selection_method_from_str(s: &str) -> DoeResult<SelectionMethod> {
    match s.to_ascii_lowercase().as_str() {
        "manual" => Ok(SelectionMethod::Manual),
        "backward" => Ok(SelectionMethod::Backward),
        "forward" => Ok(SelectionMethod::Forward),
        "stepwise" => Ok(SelectionMethod::Stepwise),
        _ => Err(DoeError::ParseError(format!(
            "Unknown SelectionMethod '{}'",
            s
        ))),
    }
}

pub fn selection_criterion_to_str(c: SelectionCriterion) -> &'static str {
    match c {
        SelectionCriterion::PValue => "PValue",
        SelectionCriterion::AICc => "AICc",
        SelectionCriterion::BIC => "BIC",
    }
}

pub fn selection_criterion_from_str(s: &str) -> DoeResult<SelectionCriterion> {
    match s.to_ascii_lowercase().as_str() {
        "pvalue" | "p_value" | "p-value" => Ok(SelectionCriterion::PValue),
        "aicc" => Ok(SelectionCriterion::AICc),
        "bic" => Ok(SelectionCriterion::BIC),
        _ => Err(DoeError::ParseError(format!(
            "Unknown SelectionCriterion '{}'",
            s
        ))),
    }
}

pub fn post_hoc_method_to_str(m: PostHocMethod) -> &'static str {
    match m {
        PostHocMethod::TukeyHsd => "TukeyHsd",
        PostHocMethod::FisherLsd => "FisherLsd",
        PostHocMethod::Bonferroni => "Bonferroni",
        PostHocMethod::Dunnett => "Dunnett",
        PostHocMethod::GamesHowell => "GamesHowell",
    }
}

pub fn post_hoc_method_from_str(s: &str) -> DoeResult<PostHocMethod> {
    match s.to_ascii_lowercase().as_str() {
        "tukeyhsd" | "tukey_hsd" | "tukey" | "hsd" => Ok(PostHocMethod::TukeyHsd),
        "fisherlsd" | "fisher_lsd" | "fisher" | "lsd" => Ok(PostHocMethod::FisherLsd),
        "bonferroni" | "bonf" => Ok(PostHocMethod::Bonferroni),
        "dunnett" => Ok(PostHocMethod::Dunnett),
        "gameshowell" | "games_howell" | "games-howell" => Ok(PostHocMethod::GamesHowell),
        _ => Err(DoeError::ParseError(format!(
            "Unknown PostHocMethod '{}'",
            s
        ))),
    }
}

// ============================================================================
// Core Schema Serializers & Flexible Deserializers
// ============================================================================

pub fn transform_spec_to_json(spec: &TransformSpec) -> JsonValue {
    core_transform_spec_to_json(spec)
}

pub fn transform_spec_from_json_flex(val: &JsonValue) -> DoeResult<TransformSpec> {
    if val.is_null() {
        return Ok(TransformSpec::None);
    }
    if let Some(s) = val.as_str() {
        return match s.to_ascii_lowercase().as_str() {
            "none" => Ok(TransformSpec::None),
            "sqrt" => Ok(TransformSpec::Sqrt { k: 0.0 }),
            "naturallog" | "natural_log" | "ln" => Ok(TransformSpec::NaturalLog { k: 0.0 }),
            "log10" | "base10log" => Ok(TransformSpec::Log10 { k: 0.0 }),
            "inversesqrt" | "inverse_sqrt" => Ok(TransformSpec::InverseSqrt { k: 0.0 }),
            "inverse" => Ok(TransformSpec::Inverse { k: 0.0 }),
            "arcsinsqrt" | "arcsin_sqrt" => Ok(TransformSpec::ArcSinSqrt { k: 0.0 }),
            _ => Err(DoeError::ParseError(format!(
                "Unknown TransformSpec string '{}'",
                s
            ))),
        };
    }
    if let Ok(spec) = core_transform_spec_from_json(val) {
        return Ok(spec);
    }
    // Fallback with case-insensitive `type` or `kind` key
    let kind_str = val
        .get("type")
        .or_else(|| val.get("kind"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| DoeError::ParseError("TransformSpec must have a string 'type' field".into()))?;
    match kind_str.to_ascii_lowercase().as_str() {
        "none" => Ok(TransformSpec::None),
        "sqrt" => Ok(TransformSpec::Sqrt {
            k: opt_f64(val, "k", 0.0)?,
        }),
        "naturallog" | "natural_log" | "ln" => Ok(TransformSpec::NaturalLog {
            k: opt_f64(val, "k", 0.0)?,
        }),
        "log10" | "base10log" => Ok(TransformSpec::Log10 {
            k: opt_f64(val, "k", 0.0)?,
        }),
        "inversesqrt" | "inverse_sqrt" => Ok(TransformSpec::InverseSqrt {
            k: opt_f64(val, "k", 0.0)?,
        }),
        "inverse" => Ok(TransformSpec::Inverse {
            k: opt_f64(val, "k", 0.0)?,
        }),
        "power" => Ok(TransformSpec::Power {
            lambda: req_f64(val, "lambda", "TransformSpec")?,
            k: opt_f64(val, "k", 0.0)?,
        }),
        "logit" => Ok(TransformSpec::Logit {
            lower: req_f64(val, "lower", "TransformSpec")?,
            upper: req_f64(val, "upper", "TransformSpec")?,
        }),
        "arcsinsqrt" | "arcsin_sqrt" => Ok(TransformSpec::ArcSinSqrt {
            k: opt_f64(val, "k", 0.0)?,
        }),
        _ => Err(DoeError::ParseError(format!(
            "Unknown TransformSpec type '{}'",
            kind_str
        ))),
    }
}

pub fn factor_def_to_json(f: &FactorDef) -> JsonValue {
    let mut entries = vec![
        ("id".to_string(), JsonValue::from(f.id.as_str())),
        ("name".to_string(), JsonValue::from(f.name.as_str())),
        ("units".to_string(), JsonValue::from(f.units.as_str())),
    ];
    match &f.kind {
        FactorType::Numeric { low, high } => {
            entries.push(("type".to_string(), JsonValue::from("Numeric")));
            entries.push(("low".to_string(), f64_json(*low)));
            entries.push(("high".to_string(), f64_json(*high)));
        }
        FactorType::Categoric { levels } => {
            entries.push(("type".to_string(), JsonValue::from("Categoric")));
            entries.push(("levels".to_string(), string_vec_json(levels)));
        }
    }
    JsonValue::Object(entries)
}

fn json_val_to_level_string(v: &JsonValue, ctx: &str) -> DoeResult<String> {
    match v {
        JsonValue::String(s) => Ok(s.clone()),
        JsonValue::Number(n) if n.is_finite() => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                Ok(format!("{}", *n as i64))
            } else {
                Ok(format!("{}", n))
            }
        }
        _ => Err(DoeError::ParseError(format!(
            "{} level must be a string or number",
            ctx
        ))),
    }
}

pub fn factor_def_from_json(val: &JsonValue, idx: usize) -> DoeResult<FactorDef> {
    let ctx = format!("factors[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let default_id = factor_symbol(idx);
    let id = match val.get("id").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => default_id,
    };
    let name = match val.get("name").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => format!("Factor {}", id),
    };
    let units = opt_str(val, "units", "")?;

    // Accept nested `kind: { Numeric: { low, high } }` or `kind: { Categoric: { levels } }`
    if let Some(kind_obj) = val.get("kind").filter(|v| v.as_object().is_some()) {
        if let Some(num) = kind_obj.get("Numeric") {
            let low = req_f64(num, "low", &ctx)?;
            let high = req_f64(num, "high", &ctx)?;
            return Ok(FactorDef {
                id,
                name,
                units,
                kind: FactorType::Numeric { low, high },
            });
        }
        if let Some(cat) = kind_obj.get("Categoric") {
            let arr = req_field(cat, "levels", &ctx)?.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'levels' in {} must be an array", ctx))
            })?;
            let levels = arr
                .iter()
                .map(|lv| json_val_to_level_string(lv, &ctx))
                .collect::<DoeResult<Vec<_>>>()?;
            if levels.is_empty() {
                return Err(DoeError::ParseError(format!(
                    "Categoric factor '{}' must have at least one level",
                    name
                )));
            }
            return Ok(FactorDef {
                id,
                name,
                units,
                kind: FactorType::Categoric { levels },
            });
        }
    }

    // Flat API_CONTRACT.md format: `"type": "Numeric"|"Categoric"` (or inferred)
    let ftype_raw = val
        .get("type")
        .or_else(|| val.get("kind"))
        .and_then(|v| v.as_str());

    let is_categoric = match ftype_raw {
        Some(s) => match s.to_ascii_lowercase().as_str() {
            "numeric" | "continuous" => false,
            "categoric" | "categorical" | "nominal" => true,
            _ => {
                return Err(DoeError::ParseError(format!(
                    "Unknown factor type '{}' in {}",
                    s, ctx
                )));
            }
        },
        None => val.get("levels").map(|v| !v.is_null()).unwrap_or(false)
            && val.get("low").is_none()
            && val.get("high").is_none(),
    };

    let kind = if is_categoric {
        let arr = req_field(val, "levels", &ctx)?.as_array().ok_or_else(|| {
            DoeError::ParseError(format!("Field 'levels' in {} must be an array", ctx))
        })?;
        let levels = arr
            .iter()
            .map(|lv| json_val_to_level_string(lv, &ctx))
            .collect::<DoeResult<Vec<_>>>()?;
        if levels.is_empty() {
            return Err(DoeError::ParseError(format!(
                "Categoric factor '{}' must have at least one level",
                name
            )));
        }
        FactorType::Categoric { levels }
    } else {
        let low = req_f64(val, "low", &ctx)?;
        let high = req_f64(val, "high", &ctx)?;
        FactorType::Numeric { low, high }
    };

    Ok(FactorDef {
        id,
        name,
        units,
        kind,
    })
}

pub fn factor_defs_from_json(val: &JsonValue, ctx: &str) -> DoeResult<Vec<FactorDef>> {
    let arr = val
        .as_array()
        .ok_or_else(|| DoeError::ParseError(format!("'factors' in {} must be an array", ctx)))?;
    arr.iter()
        .enumerate()
        .map(|(i, fv)| factor_def_from_json(fv, i))
        .collect()
}

pub fn response_def_to_json(r: &ResponseDef) -> JsonValue {
    obj(vec![
        ("id", JsonValue::from(r.id.as_str())),
        ("name", JsonValue::from(r.name.as_str())),
        ("units", JsonValue::from(r.units.as_str())),
    ])
}

pub fn response_def_from_json(val: &JsonValue, idx: usize) -> DoeResult<ResponseDef> {
    let ctx = format!("responses[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let id = match val.get("id").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => format!("R{}", idx + 1),
    };
    let name = match val.get("name").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => format!("Response {}", idx + 1),
    };
    let units = opt_str(val, "units", "")?;
    Ok(ResponseDef { id, name, units })
}

pub fn response_defs_from_json(opt_val: Option<&JsonValue>, ctx: &str) -> DoeResult<Vec<ResponseDef>> {
    match opt_val {
        None | Some(JsonValue::Null) => Ok(Vec::new()),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("'responses' in {} must be an array", ctx))
            })?;
            arr.iter()
                .enumerate()
                .map(|(i, rv)| response_def_from_json(rv, i))
                .collect()
        }
    }
}

pub fn factor_value_to_json(fv: &FactorValue) -> JsonValue {
    match fv {
        FactorValue::Numeric(v) => f64_json(*v),
        FactorValue::Categoric(s) => JsonValue::from(s.as_str()),
    }
}

pub fn factor_values_to_json(fvs: &[FactorValue]) -> JsonValue {
    JsonValue::Array(fvs.iter().map(factor_value_to_json).collect())
}

pub fn factor_value_from_json(
    val: &JsonValue,
    factor_def: Option<&FactorDef>,
    ctx: &str,
) -> DoeResult<FactorValue> {
    // Support tagged object forms: `{"Numeric": 80.0}`, `{"Categoric": "Cat1"}`, or `{"type": "...", "value": ...}`
    if val.as_object().is_some() {
        if let Some(num) = val.get("Numeric") {
            let n = parse_flexible_f64(num).ok_or_else(|| {
                DoeError::ParseError(format!("{} Numeric value must be finite", ctx))
            })?;
            return Ok(FactorValue::Numeric(n));
        }
        if let Some(cat) = val.get("Categoric") {
            return Ok(FactorValue::Categoric(json_val_to_level_string(cat, ctx)?));
        }
        if let Some(inner) = val.get("value") {
            return factor_value_from_json(inner, factor_def, ctx);
        }
    }

    match factor_def.map(|f| &f.kind) {
        Some(FactorType::Numeric { .. }) => {
            let n = parse_flexible_f64(val).ok_or_else(|| {
                DoeError::ParseError(format!("{} must be a finite numeric value", ctx))
            })?;
            Ok(FactorValue::Numeric(n))
        }
        Some(FactorType::Categoric { .. }) => {
            let s = json_val_to_level_string(val, ctx)?;
            Ok(FactorValue::Categoric(s))
        }
        None => match val {
            JsonValue::Number(n) if n.is_finite() => Ok(FactorValue::Numeric(*n)),
            JsonValue::String(s) => Ok(FactorValue::Categoric(s.clone())),
            _ => Err(DoeError::ParseError(format!(
                "{} must be a number or string",
                ctx
            ))),
        },
    }
}

pub fn default_held_values_for_factors(factors: &[FactorDef]) -> Vec<FactorValue> {
    factors
        .iter()
        .map(|f| match &f.kind {
            FactorType::Numeric { low, high } => FactorValue::Numeric(0.5 * (low + high)),
            FactorType::Categoric { levels } => {
                FactorValue::Categoric(levels.first().cloned().unwrap_or_default())
            }
        })
        .collect()
}

pub fn factor_values_from_json(
    val: &JsonValue,
    factors: &[FactorDef],
    ctx: &str,
) -> DoeResult<Vec<FactorValue>> {
    let arr = val
        .as_array()
        .ok_or_else(|| DoeError::ParseError(format!("{} must be an array", ctx)))?;
    if arr.len() != factors.len() {
        return Err(DoeError::ParseError(format!(
            "{} has {} values, expected {} (matching factors)",
            ctx,
            arr.len(),
            factors.len()
        )));
    }
    let mut out = Vec::with_capacity(factors.len());
    for (i, (item, fdef)) in arr.iter().zip(factors.iter()).enumerate() {
        let item_ctx = format!("{}[{}]", ctx, i);
        out.push(factor_value_from_json(item, Some(fdef), &item_ctx)?);
    }
    Ok(out)
}

/// Parse optional `held_values`: returns factor defaults when absent/null/empty,
/// and substitutes factor defaults for any individual `null` element.
pub fn held_values_from_json(
    opt_val: Option<&JsonValue>,
    factors: &[FactorDef],
    ctx: &str,
) -> DoeResult<Vec<FactorValue>> {
    let defaults = default_held_values_for_factors(factors);
    match opt_val {
        None | Some(JsonValue::Null) => Ok(defaults),
        Some(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| DoeError::ParseError(format!("{} must be an array", ctx)))?;
            if arr.is_empty() {
                return Ok(defaults);
            }
            if arr.len() != factors.len() {
                return Err(DoeError::ParseError(format!(
                    "{} has {} values, expected {}",
                    ctx,
                    arr.len(),
                    factors.len()
                )));
            }
            let mut out = Vec::with_capacity(factors.len());
            for (i, (item, fdef)) in arr.iter().zip(factors.iter()).enumerate() {
                if item.is_null() {
                    out.push(defaults[i].clone());
                } else {
                    let item_ctx = format!("{}[{}]", ctx, i);
                    out.push(factor_value_from_json(item, Some(fdef), &item_ctx)?);
                }
            }
            Ok(out)
        }
    }
}

pub fn run_row_from_json(
    val: &JsonValue,
    idx: usize,
    factor_defs: &[FactorDef],
    num_responses: usize,
) -> DoeResult<RunRow> {
    let ctx = format!("rows[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let std_order = opt_usize(val, "std_order", idx + 1)?;
    let run_order = opt_usize(val, "run_order", std_order)?;
    let block = opt_usize(val, "block", 1)?.max(1);
    let point_type = match val.get("point_type") {
        None | Some(JsonValue::Null) => PointType::Custom,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'point_type' in {} must be a string", ctx))
            })?;
            point_type_from_str(s)?
        }
    };

    let raw_factors = req_field(val, "factors", &ctx)?;
    let factors = factor_values_from_json(raw_factors, factor_defs, &format!("{}.factors", ctx))?;

    let mut responses = Vec::with_capacity(num_responses);
    match val.get("responses") {
        None | Some(JsonValue::Null) => {
            responses.resize(num_responses, None);
        }
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("Field 'responses' in {} must be an array", ctx))
            })?;
            if arr.len() > num_responses {
                return Err(DoeError::ParseError(format!(
                    "{} has {} response values, expected at most {}",
                    ctx,
                    arr.len(),
                    num_responses
                )));
            }
            for (ri, rv_json) in arr.iter().enumerate() {
                match rv_json {
                    JsonValue::Null => responses.push(None),
                    JsonValue::Number(n) if n.is_finite() => responses.push(Some(*n)),
                    JsonValue::String(s) => {
                        let t = s.trim();
                        if t.is_empty()
                            || t.eq_ignore_ascii_case("na")
                            || t.eq_ignore_ascii_case("n/a")
                            || t.eq_ignore_ascii_case("null")
                            || t.eq_ignore_ascii_case("nan")
                            || t == "-"
                        {
                            responses.push(None);
                        } else {
                            let parsed = t.parse::<f64>().map_err(|_| {
                                DoeError::ParseError(format!(
                                    "{}.responses[{}] invalid numeric string '{}'",
                                    ctx, ri, s
                                ))
                            })?;
                            if !parsed.is_finite() {
                                responses.push(None);
                            } else {
                                responses.push(Some(parsed));
                            }
                        }
                    }
                    _ => {
                        return Err(DoeError::ParseError(format!(
                            "{}.responses[{}] must be a finite number or null",
                            ctx, ri
                        )));
                    }
                }
            }
            while responses.len() < num_responses {
                responses.push(None);
            }
        }
    }

    let ignored = opt_bool(val, "ignored", false)?;
    let note = opt_str(val, "note", "")?;

    Ok(RunRow {
        std_order,
        run_order,
        block,
        point_type,
        factors,
        responses,
        ignored,
        note,
    })
}

pub fn design_table_to_json(table: &DesignTable) -> JsonValue {
    core_design_table_to_json(table)
}

/// Flexible `DesignTable` deserializer accepting both strict `doe_core::io::json::design_table_from_json`
/// and relaxed/simplified `API_CONTRACT.md` payloads (e.g., optional `notes`, `std_order`, `kind`,
/// string numbers, or nested `kind` on factors).
pub fn design_table_from_json_flex(val: &JsonValue) -> DoeResult<DesignTable> {
    if let Ok(table) = core_design_table_from_json(val) {
        return Ok(table);
    }
    let ctx = "DesignTable";
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "DesignTable must be a JSON object".into(),
        ));
    }
    let name = opt_str(val, "name", "Untitled Design")?;
    let kind = match val.get("kind") {
        None | Some(JsonValue::Null) => DesignKind::HistoricalData,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("Field 'kind' in DesignTable must be a string".into())
            })?;
            design_kind_from_str(s)?
        }
    };
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let raw_rows = req_field(val, "rows", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError("Field 'rows' in DesignTable must be an array".into())
    })?;
    let mut rows = Vec::with_capacity(raw_rows.len());
    for (i, row_val) in raw_rows.iter().enumerate() {
        rows.push(run_row_from_json(row_val, i, &factors, responses.len())?);
    }
    let notes = opt_str(val, "notes", "")?;
    Ok(DesignTable {
        name,
        kind,
        factors,
        responses,
        rows,
        notes,
    })
}

pub fn model_term_to_json(term: &ModelTerm) -> JsonValue {
    JsonValue::Array(
        term.powers
            .iter()
            .map(|&(idx, exp)| {
                JsonValue::Array(vec![JsonValue::from(idx), JsonValue::from(exp as usize)])
            })
            .collect(),
    )
}

pub fn model_term_from_json(val: &JsonValue, idx: usize) -> DoeResult<ModelTerm> {
    // Support both `[[0, 1], [1, 1]]` and `{ "powers": [[0, 1], [1, 1]] }`
    let arr = if let Some(a) = val.as_array() {
        a
    } else if let Some(p) = val.get("powers").and_then(|v| v.as_array()) {
        p
    } else {
        return Err(DoeError::ParseError(format!(
            "terms[{}] must be an array of [factor_idx, exp] pairs",
            idx
        )));
    };

    let mut powers = Vec::with_capacity(arr.len());
    for (pi, pair_val) in arr.iter().enumerate() {
        let pair = pair_val.as_array().ok_or_else(|| {
            DoeError::ParseError(format!("terms[{}][{}] must be a 2-element array", idx, pi))
        })?;
        if pair.len() != 2 {
            return Err(DoeError::ParseError(format!(
                "terms[{}][{}] must have 2 elements [factor_idx, exponent]",
                idx, pi
            )));
        }
        let factor_idx = pair[0].as_usize().ok_or_else(|| {
            DoeError::ParseError(format!(
                "terms[{}][{}][0] must be a non-negative integer",
                idx, pi
            ))
        })?;
        let exp_u64 = pair[1].as_u64().ok_or_else(|| {
            DoeError::ParseError(format!(
                "terms[{}][{}][1] must be a non-negative integer",
                idx, pi
            ))
        })?;
        let exp = u8::try_from(exp_u64).map_err(|_| {
            DoeError::ParseError(format!(
                "terms[{}][{}][1] exponent {} exceeds u8 range",
                idx, pi, exp_u64
            ))
        })?;
        powers.push((factor_idx, exp));
    }
    Ok(ModelTerm::new(powers))
}

pub fn model_terms_from_json(val: &JsonValue, ctx: &str) -> DoeResult<Vec<ModelTerm>> {
    let arr = val
        .as_array()
        .ok_or_else(|| DoeError::ParseError(format!("'terms' in {} must be an array", ctx)))?;
    arr.iter()
        .enumerate()
        .map(|(i, tv)| model_term_from_json(tv, i))
        .collect()
}

pub fn analysis_config_to_json(config: &AnalysisConfig) -> JsonValue {
    core_analysis_config_to_json(config)
}

pub fn analysis_config_from_json_flex(val: &JsonValue) -> DoeResult<AnalysisConfig> {
    let ctx = "AnalysisConfig";
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "AnalysisConfig must be a JSON object".into(),
        ));
    }
    let response_index = opt_usize(val, "response_index", 0)?;
    let transform = match val.get("transform") {
        None | Some(JsonValue::Null) => TransformSpec::None,
        Some(tv) => transform_spec_from_json_flex(tv)?,
    };
    let terms = match val.get("terms") {
        None | Some(JsonValue::Null) => Vec::new(),
        Some(tv) => model_terms_from_json(tv, ctx)?,
    };
    let include_blocks = opt_bool(val, "include_blocks", true)?;
    let include_curvature = opt_bool(val, "include_curvature", false)?;
    let ss_type = match val.get("ss_type") {
        None | Some(JsonValue::Null) => SumOfSquaresType::TypeIII,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                DoeError::ParseError("Field 'ss_type' in AnalysisConfig must be a string".into())
            })?;
            ss_type_from_str(s)?
        }
    };
    let alpha = opt_f64(val, "alpha", 0.05)?;
    if !(alpha > 0.0 && alpha < 1.0) {
        return Err(DoeError::ParseError(format!(
            "AnalysisConfig alpha ({}) must be in (0, 1)",
            alpha
        )));
    }
    Ok(AnalysisConfig {
        response_index,
        transform,
        terms,
        include_blocks,
        include_curvature,
        ss_type,
        alpha,
    })
}

// ============================================================================
// Design Generator Config Deserializers
// ============================================================================

pub fn two_level_factorial_config_from_json(val: &JsonValue) -> DoeResult<TwoLevelFactorialConfig> {
    let ctx = "TwoLevelFactorial params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let center_points_per_block = if val.get("center_points_per_block").is_some() {
        opt_usize(val, "center_points_per_block", 0)?
    } else {
        opt_usize(val, "center_points", 0)?
    };
    let replicates = opt_usize(val, "replicates", 1)?;
    let num_blocks = if val.get("num_blocks").is_some() {
        opt_usize(val, "num_blocks", 1)?
    } else {
        opt_usize(val, "blocks", 1)?
    };
    let randomize = opt_bool(val, "randomize", false)?;
    let seed = opt_u64(val, "seed", 42)?;

    Ok(TwoLevelFactorialConfig {
        name,
        factors,
        responses,
        replicates,
        center_points_per_block,
        num_blocks,
        randomize,
        seed,
    })
}

pub fn fractional_factorial_config_from_json(
    val: &JsonValue,
) -> DoeResult<FractionalFactorialConfig> {
    let ctx = "FractionalFactorial params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let custom_generators = match val.get("custom_generators") {
        None | Some(JsonValue::Null) => None,
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError(format!(
                    "'custom_generators' in {} must be an array of strings",
                    ctx
                ))
            })?;
            if arr.is_empty() {
                None
            } else {
                let mut gens = Vec::with_capacity(arr.len());
                for (i, g) in arr.iter().enumerate() {
                    let s = g.as_str().ok_or_else(|| {
                        DoeError::ParseError(format!(
                            "custom_generators[{}] in {} must be a string",
                            i, ctx
                        ))
                    })?;
                    gens.push(s.to_string());
                }
                Some(gens)
            }
        }
    };
    let default_p = if custom_generators.is_some() { 0 } else { 1 };
    let fraction_p = opt_usize(val, "fraction_p", default_p)?;
    let center_points = opt_usize(val, "center_points", 0)?;
    let replicates = opt_usize(val, "replicates", 1)?;
    let randomize = opt_bool(val, "randomize", false)?;
    let seed = opt_u64(val, "seed", 42)?;

    Ok(FractionalFactorialConfig {
        name,
        factors,
        responses,
        fraction_p,
        custom_generators,
        replicates,
        center_points,
        randomize,
        seed,
    })
}

pub fn plackett_burman_config_from_json(val: &JsonValue) -> DoeResult<PlackettBurmanConfig> {
    let ctx = "PlackettBurman params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let num_runs = opt_usize(val, "num_runs", 0)?;
    let center_points = opt_usize(val, "center_points", 0)?;
    let replicates = opt_usize(val, "replicates", 1)?;
    let randomize = opt_bool(val, "randomize", false)?;
    let seed = opt_u64(val, "seed", 42)?;

    Ok(PlackettBurmanConfig {
        name,
        factors,
        responses,
        num_runs,
        replicates,
        center_points,
        randomize,
        seed,
    })
}

pub fn general_factor_spec_from_json(val: &JsonValue, idx: usize) -> DoeResult<GeneralFactorSpec> {
    let ctx = format!("GeneralFactorial.factors[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let default_id = factor_symbol(idx);
    let id = match val.get("id").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => default_id,
    };
    let name = match val.get("name").and_then(|v| v.as_str()) {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => format!("Factor {}", id),
    };
    let units = opt_str(val, "units", "")?;
    let ftype = val
        .get("type")
        .or_else(|| val.get("kind"))
        .and_then(|v| v.as_str())
        .unwrap_or("Categoric");

    match ftype.to_ascii_lowercase().as_str() {
        "numeric" | "continuous" => {
            let levels = if let Some(lv_val) = val.get("levels").filter(|v| !v.is_null()) {
                let arr = lv_val.as_array().ok_or_else(|| {
                    DoeError::ParseError(format!("'levels' in {} must be an array", ctx))
                })?;
                let mut nums = Vec::with_capacity(arr.len());
                for (li, item) in arr.iter().enumerate() {
                    let n = parse_flexible_f64(item).ok_or_else(|| {
                        DoeError::ParseError(format!(
                            "levels[{}] in {} must be a finite number",
                            li, ctx
                        ))
                    })?;
                    nums.push(n);
                }
                nums
            } else {
                let low = req_f64(val, "low", &ctx)?;
                let high = req_f64(val, "high", &ctx)?;
                vec![low, high]
            };
            Ok(GeneralFactorSpec::Numeric {
                id,
                name,
                units,
                levels,
            })
        }
        "categoric" | "categorical" | "nominal" => {
            let arr = req_field(val, "levels", &ctx)?.as_array().ok_or_else(|| {
                DoeError::ParseError(format!("'levels' in {} must be an array", ctx))
            })?;
            let levels = arr
                .iter()
                .map(|lv| json_val_to_level_string(lv, &ctx))
                .collect::<DoeResult<Vec<_>>>()?;
            Ok(GeneralFactorSpec::Categoric {
                id,
                name,
                units,
                levels,
            })
        }
        _ => Err(DoeError::ParseError(format!(
            "Unknown GeneralFactorSpec type '{}' in {}",
            ftype, ctx
        ))),
    }
}

pub fn general_factorial_config_from_json(val: &JsonValue) -> DoeResult<GeneralFactorialConfig> {
    let ctx = "GeneralFactorial params";
    let raw_factors = req_field(val, "factors", ctx)?.as_array().ok_or_else(|| {
        DoeError::ParseError(format!("'factors' in {} must be an array", ctx))
    })?;
    let mut factors = Vec::with_capacity(raw_factors.len());
    for (i, fv) in raw_factors.iter().enumerate() {
        factors.push(general_factor_spec_from_json(fv, i)?);
    }
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let replicates = opt_usize(val, "replicates", 1)?;
    let num_blocks = if val.get("num_blocks").is_some() {
        opt_usize(val, "num_blocks", 1)?
    } else {
        opt_usize(val, "blocks", 1)?
    };
    let randomize = opt_bool(val, "randomize", false)?;
    let seed = opt_u64(val, "seed", 42)?;

    Ok(GeneralFactorialConfig {
        name,
        factors,
        responses,
        replicates,
        num_blocks,
        randomize,
        seed,
    })
}

pub fn ccd_alpha_from_json(val: &JsonValue) -> DoeResult<CcdAlpha> {
    let mode_val = val.get("alpha_mode").or_else(|| val.get("alpha"));
    let mode = match mode_val {
        None | Some(JsonValue::Null) => "Rotatable",
        Some(JsonValue::String(s)) => s.as_str(),
        Some(JsonValue::Number(a)) if a.is_finite() => return Ok(CcdAlpha::Custom(*a)),
        Some(obj_val) if obj_val.as_object().is_some() => {
            if let Some(a) = obj_val.get("Custom").and_then(parse_flexible_f64) {
                return Ok(CcdAlpha::Custom(a));
            }
            obj_val
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("Rotatable")
        }
        _ => {
            return Err(DoeError::ParseError(
                "Invalid 'alpha_mode' in CentralComposite params".into(),
            ));
        }
    };

    match mode.to_ascii_lowercase().as_str() {
        "rotatable" => Ok(CcdAlpha::Rotatable),
        "facecentered" | "face_centered" | "face-centered" | "ccf" => Ok(CcdAlpha::FaceCentered),
        "spherical" => Ok(CcdAlpha::Spherical),
        "orthogonalquadratic" | "orthogonal_quadratic" | "orthogonal quadratic" => {
            Ok(CcdAlpha::OrthogonalQuadratic)
        }
        "custom" => {
            let a = val
                .get("custom_alpha")
                .and_then(parse_flexible_f64)
                .or_else(|| val.get("alpha_value").and_then(parse_flexible_f64))
                .or_else(|| {
                    val.get("alpha")
                        .and_then(|v| v.get("value").or(Some(v)))
                        .and_then(parse_flexible_f64)
                })
                .ok_or_else(|| {
                    DoeError::ParseError(
                        "alpha_mode='Custom' requires finite 'custom_alpha' or 'alpha_value'"
                            .into(),
                    )
                })?;
            Ok(CcdAlpha::Custom(a))
        }
        _ => Err(DoeError::ParseError(format!(
            "Unknown CCD alpha_mode '{}'",
            mode
        ))),
    }
}

pub fn ccd_config_from_json(val: &JsonValue) -> DoeResult<CcdConfig> {
    let ctx = "CentralComposite params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let alpha = ccd_alpha_from_json(val)?;
    let half_fraction = opt_bool(val, "half_fraction", false)?;
    let center_points_factorial = if val.get("center_points_factorial").is_some() {
        opt_usize(val, "center_points_factorial", 5)?
    } else {
        opt_usize(val, "center_points", 5)?
    };
    let center_points_axial = opt_usize(val, "center_points_axial", 0)?;
    let blocks = if val.get("blocks").is_some() {
        opt_usize(val, "blocks", 1)?
    } else {
        opt_usize(val, "num_blocks", 1)?
    };
    let randomize = opt_bool(val, "randomize", false)?;
    let seed = opt_u64(val, "seed", 42)?;

    Ok(CcdConfig {
        name,
        factors,
        responses,
        alpha,
        half_fraction,
        center_points_factorial,
        center_points_axial,
        blocks,
        randomize,
        seed,
    })
}

pub fn box_behnken_config_from_json(val: &JsonValue) -> DoeResult<BoxBehnkenConfig> {
    let ctx = "BoxBehnken params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let center_points = opt_usize(val, "center_points", 3)?;
    let blocks = if val.get("blocks").is_some() {
        opt_usize(val, "blocks", 1)?
    } else {
        opt_usize(val, "num_blocks", 1)?
    };
    let randomize = opt_bool(val, "randomize", false)?;
    let seed = opt_u64(val, "seed", 42)?;

    Ok(BoxBehnkenConfig {
        name,
        factors,
        responses,
        center_points,
        blocks,
        randomize,
        seed,
    })
}

pub fn definitive_screening_config_from_json(
    val: &JsonValue,
) -> DoeResult<DefinitiveScreeningConfig> {
    let ctx = "DefinitiveScreening params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let extra_center_points = if val.get("extra_center_points").is_some() {
        opt_usize(val, "extra_center_points", 0)?
    } else {
        opt_usize(val, "center_points", 0)?
    };
    let blocks = if val.get("blocks").is_some() {
        opt_usize(val, "blocks", 1)?
    } else {
        opt_usize(val, "num_blocks", 1)?
    };
    let randomize = opt_bool(val, "randomize", true)?;
    let seed = opt_u64_some(val, "seed")?;

    Ok(DefinitiveScreeningConfig {
        name,
        factors,
        responses,
        extra_center_points,
        blocks,
        randomize,
        seed,
    })
}

pub fn d_optimal_config_from_json(val: &JsonValue) -> DoeResult<DOptimalConfig> {
    let ctx = "DOptimal params";
    let factors = factor_defs_from_json(req_field(val, "factors", ctx)?, ctx)?;
    let responses = response_defs_from_json(val.get("responses"), ctx)?;
    let name = opt_str(val, "name", "")?;
    let model_order_str = opt_str(val, "model_order", "Quadratic")?;
    let model_order = model_order_from_str(&model_order_str)?;
    let num_runs = opt_usize(val, "num_runs", 0)?;
    let center_points = opt_usize(val, "center_points", 0)?;
    let num_starts = opt_usize(val, "num_starts", 16)?;
    let randomize = opt_bool(val, "randomize", true)?;
    let seed = opt_u64_some(val, "seed")?;

    Ok(DOptimalConfig {
        name,
        factors,
        responses,
        model_order,
        num_runs,
        center_points,
        num_starts,
        randomize,
        seed,
    })
}

pub fn augment_config_from_json(val: &JsonValue) -> DoeResult<AugmentConfig> {
    let ctx = "augment_design";
    let mode_raw = req_str(val, "mode", ctx)?;
    let mode = match mode_raw.to_ascii_lowercase().as_str() {
        "foldoverall" | "fold_over_all" | "fold-over-all" => AugmentMode::FoldOverAll,
        "foldoversingle" | "fold_over_single" | "fold-over-single" => AugmentMode::FoldOverSingle {
            factor_index: opt_usize(val, "factor_index", 0)?,
        },
        "addaxialtoccd" | "add_axial_to_ccd" | "add-axial-to-ccd" => {
            let alpha = ccd_alpha_from_json(val)?;
            let center_points = opt_usize(val, "center_points", 2)?;
            AugmentMode::AddAxialToCcd {
                alpha,
                center_points,
            }
        }
        "addcenterpoints" | "add_center_points" | "add-center-points" => {
            AugmentMode::AddCenterPoints {
                count: opt_usize(val, "count", 3)?,
                new_block: opt_bool(val, "new_block", true)?,
            }
        }
        "replicateruns" | "replicate_runs" | "replicate-runs" => AugmentMode::ReplicateRuns {
            copies: opt_usize(val, "copies", 1)?,
            new_block: opt_bool(val, "new_block", true)?,
        },
        _ => {
            return Err(DoeError::ParseError(format!(
                "Unknown AugmentMode '{}'. Expected FoldOverAll, FoldOverSingle, AddAxialToCcd, AddCenterPoints, or ReplicateRuns",
                mode_raw
            )));
        }
    };

    let randomize_new_runs = opt_bool(val, "randomize_new_runs", true)?;
    let seed = opt_u64_some(val, "seed")?;

    Ok(AugmentConfig {
        mode,
        randomize_new_runs,
        seed,
    })
}

pub fn report_options_from_json(opt_val: Option<&JsonValue>) -> DoeResult<ReportOptions> {
    let Some(val) = opt_val.filter(|v| !v.is_null()) else {
        return Ok(ReportOptions::default());
    };
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(
            "'report_options' must be a JSON object".into(),
        ));
    }

    let author = opt_str(val, "author", "")?;
    let organization = opt_str(val, "organization", "")?;
    let include_summary = opt_bool(val, "include_summary", true)?;
    let include_run_table = opt_bool(val, "include_run_table", true)?;
    let include_anova = opt_bool(val, "include_anova", true)?;
    let include_equations = opt_bool(val, "include_equations", true)?;
    let include_alerts = opt_bool(val, "include_alerts", true)?;
    let include_charts = opt_bool(val, "include_charts", true)?;

    let mut charts = Vec::new();
    if let Some(charts_val) = val.get("charts").filter(|v| !v.is_null()) {
        let arr = charts_val.as_array().ok_or_else(|| {
            DoeError::ParseError("'report_options.charts' must be an array".into())
        })?;
        charts.reserve(arr.len());
        for (i, item) in arr.iter().enumerate() {
            let item_ctx = format!("report_options.charts[{}]", i);
            if item.as_object().is_none() {
                return Err(DoeError::ParseError(format!(
                    "{} must be a JSON object",
                    item_ctx
                )));
            }
            let title = opt_str(item, "title", "")?;
            let caption = opt_str(item, "caption", "")?;
            let raw_b64 = req_str(item, "png_base64", &item_ctx)?;
            let cleaned_b64 = match raw_b64.split_once(";base64,") {
                Some((_, tail)) => tail,
                None => raw_b64,
            };
            let png_bytes = base64_decode(cleaned_b64).map_err(|e| {
                DoeError::ParseError(format!(
                    "Invalid base64 in {}.png_base64: {}",
                    item_ctx, e
                ))
            })?;
            charts.push(ReportChartImage {
                title,
                caption,
                png_bytes,
            });
        }
    }

    Ok(ReportOptions {
        author,
        organization,
        include_summary,
        include_run_table,
        include_anova,
        include_equations,
        include_alerts,
        include_charts,
        charts,
    })
}

// ============================================================================
// Optimization Input Deserializers
// ============================================================================

pub fn goal_kind_from_json(parent: &JsonValue, ctx: &str) -> DoeResult<GoalKind> {
    let goal_val = parent.get("goal").unwrap_or(&JsonValue::Null);
    if goal_val.is_null() {
        return Ok(GoalKind::InRange);
    }

    // Object form: `{"Target": 80.0}`, `{"EqualTo": 80.0}`, or `{"type": "Target", "value": 80.0}`
    if goal_val.as_object().is_some() {
        if let Some(t) = goal_val.get("Target").and_then(parse_flexible_f64) {
            return Ok(GoalKind::Target(t));
        }
        if let Some(v) = goal_val.get("EqualTo").and_then(parse_flexible_f64) {
            return Ok(GoalKind::EqualTo(v));
        }
        let kind_str = goal_val
            .get("type")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                DoeError::ParseError(format!("Invalid goal object in {}", ctx))
            })?;
        return parse_goal_kind_str(kind_str, goal_val, parent, ctx);
    }

    let kind_str = goal_val
        .as_str()
        .ok_or_else(|| DoeError::ParseError(format!("'goal' in {} must be a string or object", ctx)))?;
    parse_goal_kind_str(kind_str, parent, parent, ctx)
}

fn parse_goal_kind_str(
    kind_str: &str,
    primary: &JsonValue,
    fallback: &JsonValue,
    ctx: &str,
) -> DoeResult<GoalKind> {
    let find_target = || {
        primary
            .get("target")
            .or_else(|| primary.get("value"))
            .or_else(|| fallback.get("target"))
            .or_else(|| fallback.get("value"))
            .and_then(parse_flexible_f64)
    };
    match kind_str.to_ascii_lowercase().as_str() {
        "inrange" | "in_range" | "in range" => Ok(GoalKind::InRange),
        "maximize" | "max" => Ok(GoalKind::Maximize),
        "minimize" | "min" => Ok(GoalKind::Minimize),
        "none" => Ok(GoalKind::None),
        "target" => {
            let t = find_target().ok_or_else(|| {
                DoeError::ParseError(format!("Goal 'Target' in {} requires 'target' (or 'value')", ctx))
            })?;
            Ok(GoalKind::Target(t))
        }
        "equalto" | "equal_to" | "equal to" | "equal" => {
            let v = find_target()
                .or_else(|| fallback.get("lower").and_then(parse_flexible_f64))
                .ok_or_else(|| {
                    DoeError::ParseError(format!(
                        "Goal 'EqualTo' in {} requires 'target' or 'value'",
                        ctx
                    ))
                })?;
            Ok(GoalKind::EqualTo(v))
        }
        _ => Err(DoeError::ParseError(format!(
            "Unknown GoalKind '{}' in {}",
            kind_str, ctx
        ))),
    }
}

pub fn factor_goal_from_json(
    val: &JsonValue,
    idx: usize,
    factors: &[FactorDef],
) -> DoeResult<FactorGoal> {
    let ctx = format!("factor_goals[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let factor_index = opt_usize(val, "factor_index", idx)?;
    let goal = goal_kind_from_json(val, &ctx)?;
    let (def_low, def_high) = match factors.get(factor_index).map(|f| &f.kind) {
        Some(FactorType::Numeric { low, high }) => (*low, *high),
        _ => (0.0, 0.0),
    };
    let (default_low, default_high) = match goal {
        GoalKind::EqualTo(v) => (v, v),
        _ => (def_low, def_high),
    };
    let lower = opt_f64(val, "lower", default_low)?;
    let upper = opt_f64(val, "upper", default_high)?;
    let weight_low = opt_f64(val, "weight_low", 1.0)?;
    let weight_high = opt_f64(val, "weight_high", 1.0)?;
    let importance = opt_usize(val, "importance", 3)?.clamp(1, 5) as u8;
    let fixed_categoric = opt_str_some(val, "fixed_categoric")?
        .filter(|s| !s.is_empty());

    Ok(FactorGoal {
        factor_index,
        goal,
        lower,
        upper,
        weight_low,
        weight_high,
        importance,
        fixed_categoric,
    })
}

pub fn factor_goals_from_json(
    opt_val: Option<&JsonValue>,
    factors: &[FactorDef],
) -> DoeResult<Vec<FactorGoal>> {
    match opt_val {
        None | Some(JsonValue::Null) => Ok(Vec::new()),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError("'factor_goals' must be an array".into())
            })?;
            arr.iter()
                .enumerate()
                .map(|(i, fg)| factor_goal_from_json(fg, i, factors))
                .collect()
        }
    }
}

pub fn response_goal_from_json(val: &JsonValue, idx: usize) -> DoeResult<ResponseGoal> {
    let ctx = format!("response_goals[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let response_index = opt_usize(val, "response_index", idx)?;
    let goal = goal_kind_from_json(val, &ctx)?;
    let (lower, upper) = match goal {
        GoalKind::None => (opt_f64(val, "lower", 0.0)?, opt_f64(val, "upper", 0.0)?),
        GoalKind::EqualTo(v) => (opt_f64(val, "lower", v)?, opt_f64(val, "upper", v)?),
        _ => (req_f64(val, "lower", &ctx)?, req_f64(val, "upper", &ctx)?),
    };
    let weight_low = opt_f64(val, "weight_low", 1.0)?;
    let weight_high = opt_f64(val, "weight_high", 1.0)?;
    let importance = opt_usize(val, "importance", 3)?.clamp(1, 5) as u8;

    Ok(ResponseGoal {
        response_index,
        goal,
        lower,
        upper,
        weight_low,
        weight_high,
        importance,
    })
}

pub fn response_goals_from_json(opt_val: Option<&JsonValue>) -> DoeResult<Vec<ResponseGoal>> {
    match opt_val {
        None | Some(JsonValue::Null) => Ok(Vec::new()),
        Some(v) => {
            let arr = v.as_array().ok_or_else(|| {
                DoeError::ParseError("'response_goals' must be an array".into())
            })?;
            arr.iter()
                .enumerate()
                .map(|(i, rg)| response_goal_from_json(rg, i))
                .collect()
        }
    }
}

pub fn overlay_criterion_from_json(val: &JsonValue, idx: usize) -> DoeResult<OverlayCriterion> {
    let ctx = format!("criteria[{}]", idx);
    if val.as_object().is_none() {
        return Err(DoeError::ParseError(format!("{} must be a JSON object", ctx)));
    }
    let response_index = opt_usize(val, "response_index", idx)?;
    let lower = opt_f64_some(val, "lower")?;
    let upper = opt_f64_some(val, "upper")?;
    Ok(OverlayCriterion {
        response_index,
        lower,
        upper,
    })
}

pub fn overlay_criteria_from_json(val: &JsonValue) -> DoeResult<Vec<OverlayCriterion>> {
    let arr = val
        .as_array()
        .ok_or_else(|| DoeError::ParseError("'criteria' must be an array".into()))?;
    arr.iter()
        .enumerate()
        .map(|(i, c)| overlay_criterion_from_json(c, i))
        .collect()
}

// ============================================================================
// Evaluation Output Serializers
// ============================================================================

pub fn evaluation_df_summary_to_json(s: &EvaluationDfSummary) -> JsonValue {
    obj(vec![
        ("total_runs", JsonValue::from(s.total_runs)),
        ("total_df", JsonValue::from(s.total_df)),
        ("model_df", JsonValue::from(s.model_df)),
        ("block_df", JsonValue::from(s.block_df)),
        ("residual_df", JsonValue::from(s.residual_df)),
        ("lack_of_fit_df", JsonValue::from(s.lack_of_fit_df)),
        ("pure_error_df", JsonValue::from(s.pure_error_df)),
        ("replicate_groups", JsonValue::from(s.replicate_groups)),
        ("aliased_terms_count", JsonValue::from(s.aliased_terms_count)),
    ])
}

pub fn alias_entry_to_json(a: &AliasEntry) -> JsonValue {
    let aliased_with = JsonValue::Array(
        a.aliased_with
            .iter()
            .map(|(lbl, coeff)| {
                JsonValue::Array(vec![JsonValue::from(lbl.as_str()), f64_json(*coeff)])
            })
            .collect(),
    );
    obj(vec![
        ("term_label", JsonValue::from(a.term_label.as_str())),
        ("aliased_with", aliased_with),
        ("expression", JsonValue::from(a.expression.as_str())),
        ("is_in_model", JsonValue::Bool(a.is_in_model)),
    ])
}

pub fn term_eval_row_to_json(r: &TermEvalRow) -> JsonValue {
    obj(vec![
        ("label", JsonValue::from(r.label.as_str())),
        ("term_index", JsonValue::from(r.term_index)),
        ("std_error_beta", f64_json(r.std_error_beta)),
        ("vif", f64_json(r.vif)),
        ("r_squared_i", f64_json(r.r_squared_i)),
        ("power", f64_json(r.power)),
        ("ncp", f64_json(r.ncp)),
        ("is_aliased", JsonValue::Bool(r.is_aliased)),
    ])
}

pub fn correlation_map_to_json(c: &CorrelationMap) -> JsonValue {
    obj(vec![
        ("labels", string_vec_json(&c.labels)),
        ("matrix", f64_grid_json(&c.matrix)),
        ("abs_matrix", f64_grid_json(&c.abs_matrix)),
    ])
}

pub fn fds_curve_to_json(f: &FdsCurve) -> JsonValue {
    obj(vec![
        ("fraction", f64_vec_json(&f.fraction)),
        ("se_values", f64_vec_json(&f.se_values)),
        ("min_se", f64_json(f.min_se)),
        ("median_se", f64_json(f.median_se)),
        ("se_at_80pct", f64_json(f.se_at_80pct)),
        ("max_se", f64_json(f.max_se)),
        ("mean_se", f64_json(f.mean_se)),
    ])
}

pub fn se_surface_grid_to_json(g: &SeSurfaceGrid) -> JsonValue {
    obj(vec![
        ("factor_x_idx", JsonValue::from(g.factor_x_idx)),
        ("factor_y_idx", JsonValue::from(g.factor_y_idx)),
        ("x_values", f64_vec_json(&g.x_values)),
        ("y_values", f64_vec_json(&g.y_values)),
        ("se_grid", f64_grid_json(&g.se_grid)),
        ("se_min", f64_json(g.se_min)),
        ("se_max", f64_json(g.se_max)),
    ])
}

pub fn design_evaluation_report_to_json(r: &DesignEvaluationReport) -> JsonValue {
    obj(vec![
        ("df_summary", evaluation_df_summary_to_json(&r.df_summary)),
        (
            "aliases",
            JsonValue::Array(r.aliases.iter().map(alias_entry_to_json).collect()),
        ),
        (
            "term_evaluations",
            JsonValue::Array(r.term_evaluations.iter().map(term_eval_row_to_json).collect()),
        ),
        ("correlation_map", correlation_map_to_json(&r.correlation_map)),
        ("fds", fds_curve_to_json(&r.fds)),
        (
            "se_grid",
            match &r.se_grid {
                Some(g) => se_surface_grid_to_json(g),
                None => JsonValue::Null,
            },
        ),
        ("alpha", f64_json(r.alpha)),
        ("signal_to_noise", f64_json(r.signal_to_noise)),
        ("condition_number", f64_json(r.condition_number)),
        ("d_efficiency_log_det", f64_json(r.d_efficiency_log_det)),
        ("average_leverage", f64_json(r.average_leverage)),
        ("max_leverage", f64_json(r.max_leverage)),
    ])
}

// ============================================================================
// ANOVA, Fit Summary, Factorial Effects, Reduction & Post-Hoc Serializers
// ============================================================================

pub fn anova_row_to_json(r: &AnovaRow) -> JsonValue {
    obj(vec![
        ("source", JsonValue::from(r.source.as_str())),
        ("term_index", opt_usize_json(r.term_index)),
        ("ss", f64_json(r.ss)),
        ("df", JsonValue::from(r.df)),
        ("ms", f64_json(r.ms)),
        ("f_value", opt_f64_json(r.f_value)),
        ("p_value", opt_f64_json(r.p_value)),
        ("significant", JsonValue::Bool(r.significant)),
        ("is_aliased", JsonValue::Bool(r.is_aliased)),
    ])
}

pub fn fit_statistics_to_json(f: &FitStatistics) -> JsonValue {
    obj(vec![
        ("std_dev", f64_json(f.std_dev)),
        ("mean", f64_json(f.mean)),
        ("cv_percent", f64_json(f.cv_percent)),
        ("r_squared", f64_json(f.r_squared)),
        ("adj_r_squared", f64_json(f.adj_r_squared)),
        ("pred_r_squared", f64_json(f.pred_r_squared)),
        ("press", f64_json(f.press)),
        ("adeq_precision", f64_json(f.adeq_precision)),
        ("log_likelihood", f64_json(f.log_likelihood)),
        ("aic", f64_json(f.aic)),
        ("aicc", f64_json(f.aicc)),
        ("bic", f64_json(f.bic)),
    ])
}

pub fn column_group_to_str(g: &ColumnGroup) -> &'static str {
    match g {
        ColumnGroup::Intercept => "Intercept",
        ColumnGroup::Block => "Block",
        ColumnGroup::Term(_) => "Term",
        ColumnGroup::Curvature => "Curvature",
    }
}

pub fn coefficient_row_to_json(c: &CoefficientRow) -> JsonValue {
    obj(vec![
        ("label", JsonValue::from(c.label.as_str())),
        ("group", JsonValue::from(column_group_to_str(&c.group))),
        ("term_index", opt_usize_json(c.term_index)),
        ("estimate", f64_json(c.estimate)),
        ("df", JsonValue::from(c.df)),
        ("std_error", f64_json(c.std_error)),
        ("t_value", f64_json(c.t_value)),
        ("p_value", f64_json(c.p_value)),
        ("ci_low", f64_json(c.ci_low)),
        ("ci_high", f64_json(c.ci_high)),
        ("vif", opt_f64_json(c.vif)),
        ("is_aliased", JsonValue::Bool(c.is_aliased)),
    ])
}

pub fn actual_equation_to_json(e: &ActualEquation) -> JsonValue {
    let categoric_levels = JsonValue::Array(
        e.categoric_levels
            .iter()
            .map(|(fi, lvl)| {
                JsonValue::Array(vec![JsonValue::from(*fi), JsonValue::from(lvl.as_str())])
            })
            .collect(),
    );
    let terms = JsonValue::Array(
        e.terms
            .iter()
            .map(|(lbl, coeff)| {
                JsonValue::Array(vec![JsonValue::from(lbl.as_str()), f64_json(*coeff)])
            })
            .collect(),
    );
    obj(vec![
        (
            "categoric_condition",
            JsonValue::from(e.categoric_condition.as_str()),
        ),
        ("categoric_levels", categoric_levels),
        ("intercept", f64_json(e.intercept)),
        ("terms", terms),
        ("equation", JsonValue::from(e.equation.as_str())),
    ])
}

pub fn alert_severity_to_str(s: AlertSeverity) -> &'static str {
    match s {
        AlertSeverity::Info => "Info",
        AlertSeverity::Good => "Good",
        AlertSeverity::Warning => "Warning",
        AlertSeverity::Critical => "Critical",
    }
}

pub fn interpretation_alert_to_json(a: &InterpretationAlert) -> JsonValue {
    obj(vec![
        ("severity", JsonValue::from(alert_severity_to_str(a.severity))),
        ("code", JsonValue::from(a.code.as_str())),
        ("message_en", JsonValue::from(a.message_en.as_str())),
        ("message_th", JsonValue::from(a.message_th.as_str())),
    ])
}

pub fn anova_report_to_json(r: &AnovaReport) -> JsonValue {
    obj(vec![
        ("response_name", JsonValue::from(r.response_name.as_str())),
        ("response_units", JsonValue::from(r.response_units.as_str())),
        ("transform", transform_spec_to_json(&r.transform)),
        ("ss_type", JsonValue::from(ss_type_to_str(r.ss_type))),
        ("alpha", f64_json(r.alpha)),
        ("n_obs", JsonValue::from(r.n_obs)),
        (
            "block_row",
            r.block_row
                .as_ref()
                .map(anova_row_to_json)
                .unwrap_or(JsonValue::Null),
        ),
        ("model_row", anova_row_to_json(&r.model_row)),
        (
            "term_rows",
            JsonValue::Array(r.term_rows.iter().map(anova_row_to_json).collect()),
        ),
        (
            "curvature_row",
            r.curvature_row
                .as_ref()
                .map(anova_row_to_json)
                .unwrap_or(JsonValue::Null),
        ),
        ("residual_row", anova_row_to_json(&r.residual_row)),
        (
            "lack_of_fit_row",
            r.lack_of_fit_row
                .as_ref()
                .map(anova_row_to_json)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "pure_error_row",
            r.pure_error_row
                .as_ref()
                .map(anova_row_to_json)
                .unwrap_or(JsonValue::Null),
        ),
        ("total_row", anova_row_to_json(&r.total_row)),
        ("fit_stats", fit_statistics_to_json(&r.fit_stats)),
        (
            "coefficients",
            JsonValue::Array(r.coefficients.iter().map(coefficient_row_to_json).collect()),
        ),
        ("coded_equation", JsonValue::from(r.coded_equation.as_str())),
        (
            "actual_equations",
            JsonValue::Array(
                r.actual_equations
                    .iter()
                    .map(actual_equation_to_json)
                    .collect(),
            ),
        ),
        ("aliased_terms", string_vec_json(&r.aliased_terms)),
        ("alias_relations", string_vec_json(&r.alias_relations)),
        (
            "alerts",
            JsonValue::Array(r.alerts.iter().map(interpretation_alert_to_json).collect()),
        ),
    ])
}

pub fn fit_summary_status_to_str(s: FitSummaryStatus) -> &'static str {
    match s {
        FitSummaryStatus::Suggested => "Suggested",
        FitSummaryStatus::Aliased => "Aliased",
        FitSummaryStatus::None => "None",
    }
}

pub fn sequential_order_row_to_json(r: &SequentialOrderRow) -> JsonValue {
    obj(vec![
        ("order", JsonValue::from(r.order.as_str())),
        ("source", JsonValue::from(r.source.as_str())),
        ("ss", f64_json(r.ss)),
        ("df", JsonValue::from(r.df)),
        ("ms", f64_json(r.ms)),
        ("f_value", opt_f64_json(r.f_value)),
        ("p_value", opt_f64_json(r.p_value)),
        ("status", JsonValue::from(fit_summary_status_to_str(r.status))),
    ])
}

pub fn lack_of_fit_order_row_to_json(r: &LackOfFitOrderRow) -> JsonValue {
    obj(vec![
        ("order", JsonValue::from(r.order.as_str())),
        ("ss", f64_json(r.ss)),
        ("df", JsonValue::from(r.df)),
        ("ms", f64_json(r.ms)),
        ("f_value", opt_f64_json(r.f_value)),
        ("p_value", opt_f64_json(r.p_value)),
        ("status", JsonValue::from(fit_summary_status_to_str(r.status))),
    ])
}

pub fn model_summary_order_row_to_json(r: &ModelSummaryOrderRow) -> JsonValue {
    obj(vec![
        ("order", JsonValue::from(r.order.as_str())),
        ("std_dev", f64_json(r.std_dev)),
        ("r_squared", f64_json(r.r_squared)),
        ("adj_r_squared", f64_json(r.adj_r_squared)),
        ("pred_r_squared", f64_json(r.pred_r_squared)),
        ("press", f64_json(r.press)),
        ("status", JsonValue::from(fit_summary_status_to_str(r.status))),
    ])
}

pub fn fit_summary_to_json(f: &FitSummary) -> JsonValue {
    obj(vec![
        ("response_name", JsonValue::from(f.response_name.as_str())),
        ("transform", transform_spec_to_json(&f.transform)),
        ("block_ss", opt_f64_json(f.block_ss)),
        ("block_df", JsonValue::from(f.block_df)),
        ("pure_error_ss", f64_json(f.pure_error_ss)),
        ("pure_error_df", JsonValue::from(f.pure_error_df)),
        ("pure_error_ms", f64_json(f.pure_error_ms)),
        (
            "sequential_ss",
            JsonValue::Array(
                f.sequential_ss
                    .iter()
                    .map(sequential_order_row_to_json)
                    .collect(),
            ),
        ),
        (
            "lack_of_fit",
            JsonValue::Array(
                f.lack_of_fit
                    .iter()
                    .map(lack_of_fit_order_row_to_json)
                    .collect(),
            ),
        ),
        (
            "model_summary",
            JsonValue::Array(
                f.model_summary
                    .iter()
                    .map(model_summary_order_row_to_json)
                    .collect(),
            ),
        ),
        (
            "suggested_order",
            JsonValue::from(f.suggested_order.as_str()),
        ),
    ])
}

pub fn factorial_effect_row_to_json(r: &FactorialEffectRow) -> JsonValue {
    obj(vec![
        ("term", model_term_to_json(&r.term)),
        ("label", JsonValue::from(r.label.as_str())),
        ("effect", f64_json(r.effect)),
        ("abs_effect", f64_json(r.abs_effect)),
        ("std_effect", f64_json(r.std_effect)),
        ("ss", f64_json(r.ss)),
        ("percent_contribution", f64_json(r.percent_contribution)),
        ("half_normal_prob", f64_json(r.half_normal_prob)),
        ("half_normal_z", f64_json(r.half_normal_z)),
        ("normal_prob", f64_json(r.normal_prob)),
        ("normal_z", f64_json(r.normal_z)),
        ("is_positive", JsonValue::Bool(r.is_positive)),
        ("exceeds_t_limit", JsonValue::Bool(r.exceeds_t_limit)),
        ("exceeds_bonferroni", JsonValue::Bool(r.exceeds_bonferroni)),
        ("is_aliased", JsonValue::Bool(r.is_aliased)),
    ])
}

pub fn factorial_effects_report_to_json(r: &FactorialEffectsReport) -> JsonValue {
    obj(vec![
        ("response_name", JsonValue::from(r.response_name.as_str())),
        ("transform", transform_spec_to_json(&r.transform)),
        ("alpha", f64_json(r.alpha)),
        ("n_obs", JsonValue::from(r.n_obs)),
        (
            "effects",
            JsonValue::Array(r.effects.iter().map(factorial_effect_row_to_json).collect()),
        ),
        ("pse", f64_json(r.pse)),
        ("me", f64_json(r.me)),
        ("sme", f64_json(r.sme)),
        ("t_limit", f64_json(r.t_limit)),
        ("bonferroni_limit", f64_json(r.bonferroni_limit)),
        ("error_df", f64_json(r.error_df)),
        ("using_lenth", JsonValue::Bool(r.using_lenth)),
        ("aliased_terms", string_vec_json(&r.aliased_terms)),
    ])
}

pub fn reduction_action_to_str(a: ReductionAction) -> &'static str {
    match a {
        ReductionAction::Added => "Added",
        ReductionAction::Removed => "Removed",
    }
}

pub fn reduction_step_to_json(s: &ReductionStep) -> JsonValue {
    obj(vec![
        ("step", JsonValue::from(s.step)),
        ("action", JsonValue::from(reduction_action_to_str(s.action))),
        ("terms_affected", string_vec_json(&s.terms_affected)),
        ("criterion_value", f64_json(s.criterion_value)),
        ("r_squared", f64_json(s.r_squared)),
        ("adj_r_squared", f64_json(s.adj_r_squared)),
        ("aicc", f64_json(s.aicc)),
        ("bic", f64_json(s.bic)),
    ])
}

pub fn model_reduction_result_to_json(r: &ModelReductionResult) -> JsonValue {
    obj(vec![
        ("method", JsonValue::from(selection_method_to_str(r.method))),
        (
            "criterion",
            JsonValue::from(selection_criterion_to_str(r.criterion)),
        ),
        (
            "maintain_hierarchy",
            JsonValue::Bool(r.maintain_hierarchy),
        ),
        (
            "selected_terms",
            JsonValue::Array(r.selected_terms.iter().map(model_term_to_json).collect()),
        ),
        (
            "steps",
            JsonValue::Array(r.steps.iter().map(reduction_step_to_json).collect()),
        ),
        ("report", anova_report_to_json(&r.report)),
    ])
}

pub fn post_hoc_level_summary_to_json(l: &PostHocLevelSummary) -> JsonValue {
    obj(vec![
        ("level", JsonValue::from(l.level.as_str())),
        ("n", JsonValue::from(l.n)),
        ("ls_mean", f64_json(l.ls_mean)),
        ("observed_mean", f64_json(l.observed_mean)),
        ("std_error", f64_json(l.std_error)),
        ("ci_low", f64_json(l.ci_low)),
        ("ci_high", f64_json(l.ci_high)),
        (
            "grouping_letters",
            JsonValue::from(l.grouping_letters.as_str()),
        ),
    ])
}

pub fn post_hoc_pair_row_to_json(p: &PostHocPairRow) -> JsonValue {
    obj(vec![
        ("level_a", JsonValue::from(p.level_a.as_str())),
        ("level_b", JsonValue::from(p.level_b.as_str())),
        ("diff", f64_json(p.diff)),
        ("std_error", f64_json(p.std_error)),
        ("t_stat", f64_json(p.t_stat)),
        ("q_stat", opt_f64_json(p.q_stat)),
        ("critical_diff", f64_json(p.critical_diff)),
        ("p_value", f64_json(p.p_value)),
        ("ci_low", f64_json(p.ci_low)),
        ("ci_high", f64_json(p.ci_high)),
        ("significant", JsonValue::Bool(p.significant)),
    ])
}

pub fn variance_homogeneity_report_to_json(v: &VarianceHomogeneityReport) -> JsonValue {
    obj(vec![
        ("num_groups", JsonValue::from(v.num_groups)),
        ("levene_bf_f", f64_json(v.levene_bf_f)),
        ("levene_bf_df1", f64_json(v.levene_bf_df1)),
        ("levene_bf_df2", f64_json(v.levene_bf_df2)),
        ("levene_bf_p", f64_json(v.levene_bf_p)),
        ("bartlett_chi2", f64_json(v.bartlett_chi2)),
        ("bartlett_df", f64_json(v.bartlett_df)),
        ("bartlett_p", f64_json(v.bartlett_p)),
        (
            "equal_variances_assumed",
            JsonValue::Bool(v.equal_variances_assumed),
        ),
        ("message_en", JsonValue::from(v.message_en.as_str())),
        ("message_th", JsonValue::from(v.message_th.as_str())),
    ])
}

pub fn post_hoc_report_to_json(r: &PostHocReport) -> JsonValue {
    obj(vec![
        ("factor_index", JsonValue::from(r.factor_index)),
        ("factor_name", JsonValue::from(r.factor_name.as_str())),
        ("response_name", JsonValue::from(r.response_name.as_str())),
        ("method", JsonValue::from(post_hoc_method_to_str(r.method))),
        ("alpha", f64_json(r.alpha)),
        ("df_res", JsonValue::from(r.df_res)),
        ("ms_res", f64_json(r.ms_res)),
        ("critical_value", f64_json(r.critical_value)),
        ("control_level", opt_str_json(r.control_level.as_deref())),
        (
            "variance_test",
            r.variance_test
                .as_ref()
                .map(variance_homogeneity_report_to_json)
                .unwrap_or(JsonValue::Null),
        ),
        (
            "levels",
            JsonValue::Array(
                r.levels
                    .iter()
                    .map(post_hoc_level_summary_to_json)
                    .collect(),
            ),
        ),
        (
            "pairs",
            JsonValue::Array(r.pairs.iter().map(post_hoc_pair_row_to_json).collect()),
        ),
    ])
}

// ============================================================================
// Box-Cox & Diagnostics Serializers
// ============================================================================

pub fn box_cox_result_to_json(b: &BoxCoxResult) -> JsonValue {
    obj(vec![
        ("lambdas", f64_vec_json(&b.lambdas)),
        ("ln_residuals", f64_vec_json(&b.ln_residuals)),
        ("current_lambda", f64_json(b.current_lambda)),
        ("best_lambda", f64_json(b.best_lambda)),
        ("min_ln_residual", f64_json(b.min_ln_residual)),
        ("ci_low", f64_json(b.ci_low)),
        ("ci_high", f64_json(b.ci_high)),
        ("ci_threshold_ln_ss", f64_json(b.ci_threshold_ln_ss)),
        ("constant_k", f64_json(b.constant_k)),
        (
            "recommended_transform",
            transform_spec_to_json(&b.recommended_transform),
        ),
        ("ratio_max_min", f64_json(b.ratio_max_min)),
    ])
}

pub fn diagnostic_row_to_json(r: &DiagnosticRow) -> JsonValue {
    obj(vec![
        ("std_order", JsonValue::from(r.std_order)),
        ("run_order", JsonValue::from(r.run_order)),
        ("block", JsonValue::from(r.block)),
        ("actual_raw", f64_json(r.actual_raw)),
        ("actual_transformed", f64_json(r.actual_transformed)),
        ("predicted_transformed", f64_json(r.predicted_transformed)),
        ("predicted_raw", f64_json(r.predicted_raw)),
        ("residual", f64_json(r.residual)),
        ("leverage", f64_json(r.leverage)),
        ("internally_studentized", f64_json(r.internally_studentized)),
        ("externally_studentized", f64_json(r.externally_studentized)),
        ("cooks_distance", f64_json(r.cooks_distance)),
        ("dffits", f64_json(r.dffits)),
        ("dfbetas", f64_vec_json(&r.dfbetas)),
        ("is_outlier_t", JsonValue::Bool(r.is_outlier_t)),
        ("is_warning_t_95", JsonValue::Bool(r.is_warning_t_95)),
        ("is_high_leverage", JsonValue::Bool(r.is_high_leverage)),
        ("is_influential_cook", JsonValue::Bool(r.is_influential_cook)),
        (
            "is_influential_dffits",
            JsonValue::Bool(r.is_influential_dffits),
        ),
    ])
}

pub fn normal_plot_point_to_json(p: &NormalPlotPoint) -> JsonValue {
    obj(vec![
        ("std_order", JsonValue::from(p.std_order)),
        ("run_order", JsonValue::from(p.run_order)),
        ("residual", f64_json(p.residual)),
        ("normal_percent", f64_json(p.normal_percent)),
        ("normal_quantile", f64_json(p.normal_quantile)),
    ])
}

pub fn diagnostic_thresholds_to_json(t: &DiagnosticThresholds) -> JsonValue {
    obj(vec![
        ("alpha", f64_json(t.alpha)),
        ("t_limit_95", f64_json(t.t_limit_95)),
        ("t_limit_bonferroni", f64_json(t.t_limit_bonferroni)),
        ("leverage_limit", f64_json(t.leverage_limit)),
        ("average_leverage", f64_json(t.average_leverage)),
        ("cooks_limit", f64_json(t.cooks_limit)),
        ("cooks_soft_limit", f64_json(t.cooks_soft_limit)),
        ("dffits_limit", f64_json(t.dffits_limit)),
        ("dfbetas_limit", f64_json(t.dfbetas_limit)),
    ])
}

pub fn diagnostics_report_to_json(r: &DiagnosticsReport) -> JsonValue {
    obj(vec![
        ("n", JsonValue::from(r.n)),
        ("rank", JsonValue::from(r.rank)),
        ("df_res", JsonValue::from(r.df_res)),
        ("std_dev", f64_json(r.std_dev)),
        ("column_labels", string_vec_json(&r.column_labels)),
        (
            "rows",
            JsonValue::Array(r.rows.iter().map(diagnostic_row_to_json).collect()),
        ),
        (
            "normal_plot",
            JsonValue::Array(
                r.normal_plot
                    .iter()
                    .map(normal_plot_point_to_json)
                    .collect(),
            ),
        ),
        (
            "normal_plot_uses_external",
            JsonValue::Bool(r.normal_plot_uses_external),
        ),
        ("thresholds", diagnostic_thresholds_to_json(&r.thresholds)),
        (
            "box_cox",
            r.box_cox
                .as_ref()
                .map(box_cox_result_to_json)
                .unwrap_or(JsonValue::Null),
        ),
    ])
}

// ============================================================================
// Prediction, Confirmation & Model Graphs Serializers
// ============================================================================

pub fn point_prediction_result_to_json(p: &PointPredictionResult) -> JsonValue {
    obj(vec![
        ("factor_values", factor_values_to_json(&p.factor_values)),
        ("predicted_mean", f64_json(p.predicted_mean)),
        ("predicted_median", f64_json(p.predicted_median)),
        ("predicted_transformed", f64_json(p.predicted_transformed)),
        ("std_dev", f64_json(p.std_dev)),
        ("se_mean", f64_json(p.se_mean)),
        ("se_pred", f64_json(p.se_pred)),
        ("ci_low", f64_json(p.ci_low)),
        ("ci_high", f64_json(p.ci_high)),
        ("pi_low", f64_json(p.pi_low)),
        ("pi_high", f64_json(p.pi_high)),
        ("ti_low", f64_json(p.ti_low)),
        ("ti_high", f64_json(p.ti_high)),
        ("n_confirm", JsonValue::from(p.n_confirm)),
        ("alpha", f64_json(p.alpha)),
        ("ti_proportion", f64_json(p.ti_proportion)),
    ])
}

pub fn confirmation_result_to_json(c: &ConfirmationResult) -> JsonValue {
    obj(vec![
        ("prediction", point_prediction_result_to_json(&c.prediction)),
        ("observed_runs", f64_vec_json(&c.observed_runs)),
        ("data_mean", f64_json(c.data_mean)),
        ("data_median", f64_json(c.data_median)),
        ("data_std_dev", f64_json(c.data_std_dev)),
        ("n_runs", JsonValue::from(c.n_runs)),
        ("passed", JsonValue::Bool(c.passed)),
        ("message_en", JsonValue::from(c.message_en.as_str())),
        ("message_th", JsonValue::from(c.message_th.as_str())),
    ])
}

pub fn one_factor_numeric_point_to_json(p: &OneFactorNumericPoint) -> JsonValue {
    obj(vec![
        ("x_actual", f64_json(p.x_actual)),
        ("x_coded", f64_json(p.x_coded)),
        ("predicted", f64_json(p.predicted)),
        ("ci_low", f64_json(p.ci_low)),
        ("ci_high", f64_json(p.ci_high)),
    ])
}

pub fn one_factor_categoric_point_to_json(p: &OneFactorCategoricPoint) -> JsonValue {
    obj(vec![
        ("level", JsonValue::from(p.level.as_str())),
        ("predicted", f64_json(p.predicted)),
        ("ci_low", f64_json(p.ci_low)),
        ("ci_high", f64_json(p.ci_high)),
        ("lsd_low", f64_json(p.lsd_low)),
        ("lsd_high", f64_json(p.lsd_high)),
        ("n_level", JsonValue::from(p.n_level)),
    ])
}

pub fn design_point_1d_to_json(p: &DesignPoint1D) -> JsonValue {
    obj(vec![
        ("std_order", JsonValue::from(p.std_order)),
        ("x_actual", opt_f64_json(p.x_actual)),
        ("level", opt_str_json(p.level.as_deref())),
        ("y_actual", f64_json(p.y_actual)),
        ("y_predicted", f64_json(p.y_predicted)),
    ])
}

pub fn one_factor_graph_to_json(g: &OneFactorGraph) -> JsonValue {
    obj(vec![
        ("factor_index", JsonValue::from(g.factor_index)),
        ("factor_id", JsonValue::from(g.factor_id.as_str())),
        ("factor_name", JsonValue::from(g.factor_name.as_str())),
        ("factor_units", JsonValue::from(g.factor_units.as_str())),
        ("response_name", JsonValue::from(g.response_name.as_str())),
        ("response_units", JsonValue::from(g.response_units.as_str())),
        ("is_categoric", JsonValue::Bool(g.is_categoric)),
        ("alpha", f64_json(g.alpha)),
        (
            "numeric_points",
            JsonValue::Array(
                g.numeric_points
                    .iter()
                    .map(one_factor_numeric_point_to_json)
                    .collect(),
            ),
        ),
        (
            "categoric_points",
            JsonValue::Array(
                g.categoric_points
                    .iter()
                    .map(one_factor_categoric_point_to_json)
                    .collect(),
            ),
        ),
        ("lsd_half_width", opt_f64_json(g.lsd_half_width)),
        (
            "design_points",
            JsonValue::Array(
                g.design_points
                    .iter()
                    .map(design_point_1d_to_json)
                    .collect(),
            ),
        ),
    ])
}

pub fn interaction_series_to_json(s: &InteractionSeries) -> JsonValue {
    obj(vec![
        ("trace_label", JsonValue::from(s.trace_label.as_str())),
        ("trace_value", factor_value_to_json(&s.trace_value)),
        ("predicted", f64_vec_json(&s.predicted)),
        ("ci_low", f64_vec_json(&s.ci_low)),
        ("ci_high", f64_vec_json(&s.ci_high)),
    ])
}

pub fn interaction_graph_to_json(g: &InteractionGraph) -> JsonValue {
    obj(vec![
        ("factor_x_index", JsonValue::from(g.factor_x_index)),
        ("factor_x_id", JsonValue::from(g.factor_x_id.as_str())),
        ("factor_x_name", JsonValue::from(g.factor_x_name.as_str())),
        ("factor_x_units", JsonValue::from(g.factor_x_units.as_str())),
        ("factor_trace_index", JsonValue::from(g.factor_trace_index)),
        (
            "factor_trace_id",
            JsonValue::from(g.factor_trace_id.as_str()),
        ),
        (
            "factor_trace_name",
            JsonValue::from(g.factor_trace_name.as_str()),
        ),
        (
            "factor_trace_units",
            JsonValue::from(g.factor_trace_units.as_str()),
        ),
        ("response_name", JsonValue::from(g.response_name.as_str())),
        ("response_units", JsonValue::from(g.response_units.as_str())),
        ("x_is_categoric", JsonValue::Bool(g.x_is_categoric)),
        ("x_numeric", f64_vec_json(&g.x_numeric)),
        ("x_labels", string_vec_json(&g.x_labels)),
        ("alpha", f64_json(g.alpha)),
        (
            "series",
            JsonValue::Array(g.series.iter().map(interaction_series_to_json).collect()),
        ),
        ("lsd_half_width", opt_f64_json(g.lsd_half_width)),
    ])
}

pub fn perturbation_curve_to_json(c: &PerturbationCurve) -> JsonValue {
    obj(vec![
        ("factor_index", JsonValue::from(c.factor_index)),
        ("factor_id", JsonValue::from(c.factor_id.as_str())),
        ("factor_name", JsonValue::from(c.factor_name.as_str())),
        ("coded_values", f64_vec_json(&c.coded_values)),
        ("deviations", f64_vec_json(&c.deviations)),
        ("actual_values", f64_vec_json(&c.actual_values)),
        ("predicted", f64_vec_json(&c.predicted)),
    ])
}

pub fn perturbation_graph_to_json(g: &PerturbationGraph) -> JsonValue {
    obj(vec![
        ("response_name", JsonValue::from(g.response_name.as_str())),
        ("response_units", JsonValue::from(g.response_units.as_str())),
        ("ref_point", factor_values_to_json(&g.ref_point)),
        ("ref_predicted", f64_json(g.ref_predicted)),
        (
            "curves",
            JsonValue::Array(g.curves.iter().map(perturbation_curve_to_json).collect()),
        ),
    ])
}

pub fn cube_corner_to_json(c: &CubeCorner) -> JsonValue {
    obj(vec![
        (
            "coded",
            JsonValue::Array(c.coded.iter().map(|&v| JsonValue::Number(v as f64)).collect()),
        ),
        ("factor_values", factor_values_to_json(&c.factor_values)),
        ("predicted", f64_json(c.predicted)),
    ])
}

pub fn cube_plot_data_to_json(c: &CubePlotData) -> JsonValue {
    obj(vec![
        (
            "factor_indices",
            JsonValue::Array(c.factor_indices.iter().map(|&i| JsonValue::from(i)).collect()),
        ),
        ("factor_ids", string_vec_json(&c.factor_ids)),
        ("factor_names", string_vec_json(&c.factor_names)),
        ("response_name", JsonValue::from(c.response_name.as_str())),
        ("response_units", JsonValue::from(c.response_units.as_str())),
        (
            "corners",
            JsonValue::Array(c.corners.iter().map(cube_corner_to_json).collect()),
        ),
    ])
}

pub fn projected_design_point_to_json(p: &ProjectedDesignPoint) -> JsonValue {
    obj(vec![
        ("x", f64_json(p.x)),
        ("y", f64_json(p.y)),
        ("z_actual", f64_json(p.z_actual)),
        ("z_predicted", f64_json(p.z_predicted)),
        ("above_surface", JsonValue::Bool(p.above_surface)),
        ("std_order", JsonValue::from(p.std_order)),
    ])
}

pub fn surface_grid_data_to_json(g: &SurfaceGridData) -> JsonValue {
    obj(vec![
        ("factor_x_index", JsonValue::from(g.factor_x_index)),
        ("factor_x_id", JsonValue::from(g.factor_x_id.as_str())),
        ("factor_x_name", JsonValue::from(g.factor_x_name.as_str())),
        ("factor_x_units", JsonValue::from(g.factor_x_units.as_str())),
        ("factor_y_index", JsonValue::from(g.factor_y_index)),
        ("factor_y_id", JsonValue::from(g.factor_y_id.as_str())),
        ("factor_y_name", JsonValue::from(g.factor_y_name.as_str())),
        ("factor_y_units", JsonValue::from(g.factor_y_units.as_str())),
        ("response_name", JsonValue::from(g.response_name.as_str())),
        ("response_units", JsonValue::from(g.response_units.as_str())),
        ("x_values", f64_vec_json(&g.x_values)),
        ("y_values", f64_vec_json(&g.y_values)),
        ("z_grid", f64_grid_json(&g.z_grid)),
        ("z_min", f64_json(g.z_min)),
        ("z_max", f64_json(g.z_max)),
        (
            "design_points",
            JsonValue::Array(
                g.design_points
                    .iter()
                    .map(projected_design_point_to_json)
                    .collect(),
            ),
        ),
    ])
}

// ============================================================================
// Optimization Output Serializers
// ============================================================================

pub fn goal_kind_parts(goal: GoalKind) -> (&'static str, Option<f64>) {
    match goal {
        GoalKind::InRange => ("InRange", None),
        GoalKind::Maximize => ("Maximize", None),
        GoalKind::Minimize => ("Minimize", None),
        GoalKind::Target(t) => ("Target", Some(t)),
        GoalKind::EqualTo(v) => ("EqualTo", Some(v)),
        GoalKind::None => ("None", None),
    }
}

pub fn individual_desirability_to_json(d: &IndividualDesirability) -> JsonValue {
    let (goal_str, target_val) = goal_kind_parts(d.goal);
    obj(vec![
        ("name", JsonValue::from(d.name.as_str())),
        ("is_factor", JsonValue::Bool(d.is_factor)),
        ("index", JsonValue::from(d.index)),
        ("value", f64_json(d.value)),
        ("desirability", f64_json(d.desirability)),
        ("goal", JsonValue::from(goal_str)),
        ("target", opt_f64_json(target_val)),
        ("importance", JsonValue::from(d.importance as usize)),
    ])
}

pub fn optimization_solution_to_json(s: &OptimizationSolution) -> JsonValue {
    obj(vec![
        ("rank", JsonValue::from(s.rank)),
        ("factor_values", factor_values_to_json(&s.factor_values)),
        ("predicted_responses", f64_vec_json(&s.predicted_responses)),
        (
            "individual_desirabilities",
            JsonValue::Array(
                s.individual_desirabilities
                    .iter()
                    .map(individual_desirability_to_json)
                    .collect(),
            ),
        ),
        ("overall_desirability", f64_json(s.overall_desirability)),
        ("selected", JsonValue::Bool(s.selected)),
    ])
}

pub fn numerical_opt_result_to_json(r: &NumericalOptResult) -> JsonValue {
    obj(vec![
        ("factor_names", string_vec_json(&r.factor_names)),
        ("response_names", string_vec_json(&r.response_names)),
        (
            "solutions",
            JsonValue::Array(
                r.solutions
                    .iter()
                    .map(optimization_solution_to_json)
                    .collect(),
            ),
        ),
        ("num_evaluations", JsonValue::from(r.num_evaluations)),
    ])
}

pub fn desirability_grid_to_json(g: &DesirabilityGrid) -> JsonValue {
    obj(vec![
        ("factor_x_index", JsonValue::from(g.factor_x_index)),
        ("factor_x_id", JsonValue::from(g.factor_x_id.as_str())),
        ("factor_x_name", JsonValue::from(g.factor_x_name.as_str())),
        ("factor_x_units", JsonValue::from(g.factor_x_units.as_str())),
        ("factor_y_index", JsonValue::from(g.factor_y_index)),
        ("factor_y_id", JsonValue::from(g.factor_y_id.as_str())),
        ("factor_y_name", JsonValue::from(g.factor_y_name.as_str())),
        ("factor_y_units", JsonValue::from(g.factor_y_units.as_str())),
        ("x_values", f64_vec_json(&g.x_values)),
        ("y_values", f64_vec_json(&g.y_values)),
        ("d_grid", f64_grid_json(&g.d_grid)),
        ("d_min", f64_json(g.d_min)),
        ("d_max", f64_json(g.d_max)),
        ("best_x", f64_json(g.best_x)),
        ("best_y", f64_json(g.best_y)),
    ])
}

pub fn overlay_grid_result_to_json(g: &OverlayGridResult) -> JsonValue {
    obj(vec![
        ("factor_x_index", JsonValue::from(g.factor_x_index)),
        ("factor_x_id", JsonValue::from(g.factor_x_id.as_str())),
        ("factor_x_name", JsonValue::from(g.factor_x_name.as_str())),
        ("factor_x_units", JsonValue::from(g.factor_x_units.as_str())),
        ("factor_y_index", JsonValue::from(g.factor_y_index)),
        ("factor_y_id", JsonValue::from(g.factor_y_id.as_str())),
        ("factor_y_name", JsonValue::from(g.factor_y_name.as_str())),
        ("factor_y_units", JsonValue::from(g.factor_y_units.as_str())),
        (
            "response_indices",
            JsonValue::Array(
                g.response_indices
                    .iter()
                    .map(|&i| JsonValue::from(i))
                    .collect(),
            ),
        ),
        ("response_names", string_vec_json(&g.response_names)),
        ("response_units", string_vec_json(&g.response_units)),
        ("x_values", f64_vec_json(&g.x_values)),
        ("y_values", f64_vec_json(&g.y_values)),
        ("feasible", bool_grid_json(&g.feasible)),
        (
            "response_grids",
            JsonValue::Array(g.response_grids.iter().map(|rg| f64_grid_json(rg)).collect()),
        ),
        ("feasible_fraction", f64_json(g.feasible_fraction)),
    ])
}
